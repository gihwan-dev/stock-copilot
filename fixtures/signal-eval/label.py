"""케이스와 유니버스 격자 시점을 Rust 라벨러(signal-eval-label)로 판정하고 보조 지표를 붙인다."""

import argparse
import subprocess

import numpy as np
import pandas as pd

import common
import panel

GRID_START = "2018-03-01"
GRID_END = "2026-09-25"
GRID_STEP = 10
HORIZONS = (40, 5)
HOLD_DAYS = 20
MIN_VALUE = {"KR": 3e8, "US": 5e6}
COLUMNS = [
    "code",
    "date",
    "horizon",
    "outcome",
    "target",
    "stop",
    "p0",
    "cost",
    "breakeven",
    "buy_threshold",
    "sell_threshold",
    "decision",
    "resolved",
    "daily_vol",
]


def grid_days(market):
    calendar = market.calendar
    days = calendar[(calendar >= GRID_START) & (calendar <= GRID_END)]
    return days[::GRID_STEP]


def eligible_mask(market, found):
    return (
        market.traded
        & found["clean"]
        & (found["history"] >= 252)
        & (found["value60"] >= MIN_VALUE[market.name])
        & ((market.close >= 1000) if market.name == "KR" else True)
    )


def universe_points(market, found):
    mask = eligible_mask(market, found).loc[grid_days(market)]
    stacked = mask.stack()
    points = stacked[stacked].reset_index()
    points.columns = ["date", "code", "flag"]
    points["source"] = "universe"
    return points[["code", "date", "source"]]


def case_points(market_name):
    rows = []
    for case in common.load_cases()["cases"]:
        if case["market"] != market_name:
            continue
        rows.append({"code": case["code"], "date": pd.Timestamp(case["date"]), "source": "case"})
        if case["entry_date"]:
            rows.append({"code": case["code"], "date": pd.Timestamp(case["entry_date"]), "source": "case"})
    return pd.DataFrame(rows)


def bar_lines(market, code):
    alive = market.close[code].notna()
    frame = pd.DataFrame(
        {column: getattr(market, column)[code][alive] for column in ("open", "high", "low", "close")}
    )
    if market.name == "KR":
        text = frame.round().astype("int64").astype(str)
    else:
        text = frame.map(lambda value: f"{value:.4f}")
    line = "B\t" + pd.Series(frame.index.strftime("%Y%m%d"), index=frame.index)
    for column in ("open", "high", "low", "close"):
        line = line + "\t" + text[column]
    return "".join(line + "\n")


def write_input(handle, market, points):
    for day in market.calendar:
        open_at, close_at = panel.SESSION[market.name]
        handle.write(
            f"C\t{market.name}\t{day.strftime('%Y%m%d')}\t{panel.utc_offset_seconds(market.name, day)}\t{open_at}\t{close_at}\n"
        )
    grouped = points.groupby("code")
    for code, group in grouped:
        handle.write(f"I\t{code}\t{market.name}\n")
        handle.write(bar_lines(market, code))
        for row in group.drop_duplicates(["date", "horizon", "probability"]).itertuples():
            handle.write(f"Q\t{row.date.strftime('%Y%m%d')}\t{row.horizon}\t{row.probability}\n")


def run_labeler(market, points, name):
    common.WORK_DIR.mkdir(parents=True, exist_ok=True)
    source = common.WORK_DIR / f"{name}-{market.name}.tsv"
    target = common.WORK_DIR / f"{name}-{market.name}.out"
    with open(source, "w") as handle:
        write_input(handle, market, points)
    with open(source) as stdin, open(target, "w") as stdout:
        subprocess.run([str(common.LABEL_BIN)], stdin=stdin, stdout=stdout, check=True)
    frame = pd.read_csv(target, sep="\t", names=COLUMNS, dtype={"code": str}, na_values=["-"], keep_default_na=False)
    frame["date"] = pd.to_datetime(frame["date"], format="%Y%m%d")
    for column in ("breakeven", "buy_threshold", "sell_threshold"):
        frame[column] = frame[column].str.strip("≈%").astype(float) / 100
    source.unlink()
    target.unlink()
    return frame


def expand(points, probability="-"):
    rows = []
    for horizon in HORIZONS:
        copy = points.copy()
        copy["horizon"] = horizon
        copy["probability"] = probability
        rows.append(copy)
    return pd.concat(rows, ignore_index=True)


def auxiliary(market, labels):
    position = {day: index for index, day in enumerate(market.calendar)}
    open_values = market.open.to_numpy()
    close_values = market.close.to_numpy()
    low_values = market.low.to_numpy()
    column = {code: index for index, code in enumerate(market.close.columns)}
    entries, returns, adverse, exits = [], [], [], []
    for row in labels.itertuples():
        t = position[row.date]
        j = column[row.code]
        entry_index = t + 1
        end_index = t + 1 + HOLD_DAYS
        entry = open_values[entry_index, j] if entry_index < len(market.calendar) else np.nan
        if np.isnan(entry) or end_index > len(market.calendar):
            entries.append(entry)
            returns.append(np.nan)
            adverse.append(np.nan)
            exits.append("pending" if not np.isnan(entry) else "none")
            continue
        window_close = close_values[entry_index:end_index, j]
        window_low = low_values[entry_index:end_index, j]
        alive = ~np.isnan(window_close)
        exits.append("hold" if alive.all() else "delisted")
        cost = row.cost if not np.isnan(row.cost) else 0.0
        entries.append(entry)
        returns.append(window_close[alive][-1] / entry - 1 - cost)
        adverse.append(max(0.0, 1 - np.nanmin(window_low[alive]) / entry))
    labels = labels.copy()
    labels["entry"] = entries
    labels["ret20"] = returns
    labels["mae20"] = adverse
    labels["exit20"] = exits
    return labels


def success(labels, market):
    delisted = market.listing["status"].reindex(labels["code"]).to_numpy() == "delisted"
    outcome = labels["outcome"]
    value = pd.Series(np.nan, index=labels.index)
    value[outcome == "success"] = 1.0
    value[outcome.isin(["stop", "expired", "ambiguous"])] = 0.0
    value[(outcome == "missing-candles") & delisted] = 0.0
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    frames = []
    for name in ("KR", "US"):
        market = panel.load_market(name)
        found = panel.features(market)
        points = pd.concat([universe_points(market, found), case_points(name)], ignore_index=True)
        points = points.drop_duplicates(["code", "date"])
        labels = run_labeler(market, expand(points), "label")
        labels["market"] = name
        labels["success"] = success(labels, market)
        labels = auxiliary(market, labels)
        frames.append(labels)
        print(name, len(labels), labels["outcome"].value_counts().to_dict())
    result = pd.concat(frames, ignore_index=True)
    result.to_parquet(common.WORK_DIR / "labels.parquet", index=False)


if __name__ == "__main__":
    main()
