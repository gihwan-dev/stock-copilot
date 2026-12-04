"""방식별 지표·효용·부트스트랩 CI·Holm 비교표와 위험-커버리지 곡선을 만든다."""

import argparse
import datetime
import json
import math
import subprocess

import numpy as np
import pandas as pd

import common
import label
import methods
import panel

PERIODS = {
    "dev": ("2018-03-01", "2022-10-31"),
    "test": ("2023-01-02", "2025-06-30"),
    "clean": ("2026-07-01", "2026-09-25"),
}
K_CHOICES = (2, 3, 4, 5, 6)
QUANTILES = (0.7, 0.8, 0.9, 0.95)
HIT_MARGIN = 0.10
MAE_WEIGHT = 0.5
BOOTSTRAP = 2000
BLOCK_BOOTSTRAP = 500
BLOCK_LENGTH = 8
SEED = 20261202
SELL_RULES = ("S1", "S2", "S3", "S4")
SELL_SAMPLE = 4000
CURVE_START = 50


def period_of(dates):
    result = pd.Series("gap", index=dates.index)
    for name, (start, end) in PERIODS.items():
        result[(dates >= start) & (dates <= end)] = name
    return result


def build_table(rebuild):
    path = common.WORK_DIR / "table.parquet"
    if path.exists() and not rebuild:
        return pd.read_parquet(path)
    labels = pd.read_parquet(common.WORK_DIR / "labels.parquet")
    frames = []
    for name in ("KR", "US"):
        market = panel.load_market(name)
        found = panel.features(market)
        rows = labels[(labels["market"] == name) & (labels["horizon"] == 40)].reset_index(drop=True)
        features = methods.point_features(market, found, rows[["code", "date"]])
        table = rows.merge(features, on=["code", "date"], how="left")
        score, eligible = methods.b2_score_wide(found, label.eligible_mask(market, found))
        table["b2_rank"] = methods.b2_percentile(score, eligible, table[["code", "date"]])
        table["grid"] = table["date"].isin(label.grid_days(market))
        frames.append(table)
    table = pd.concat(frames, ignore_index=True)
    table["period"] = period_of(table["date"])
    cases = pd.DataFrame(common.load_cases()["cases"])
    cases["date"] = pd.to_datetime(cases["date"])
    keys = cases[["market", "code", "date", "id"]].rename(columns={"id": "case_id"})
    table = table.merge(keys, on=["market", "code", "date"], how="left")
    table.to_parquet(path, index=False)
    return table


def utility(frame, signal):
    penalty = np.maximum(0.0, frame["mae20"] - frame["stop"])
    value = frame["ret20"] - MAE_WEIGHT * penalty
    return np.where(signal, value.fillna(0.0), 0.0)


def summarize(frame, signal, probability=None):
    signal = np.asarray(signal, dtype=bool)
    chosen = frame[signal]
    returns = chosen["ret20"].dropna()
    wins = returns[returns > 0]
    losses = returns[returns < 0]
    result = {
        "n": int(len(frame)),
        "signals": int(signal.sum()),
        "coverage": float(signal.mean()) if len(frame) else math.nan,
        "hit": float(chosen["success"].mean()) if len(chosen) else math.nan,
        "base_hit": float(frame["success"].mean()),
        "p0": float(frame["p0"].mean()),
        "ret": float(returns.mean()) if len(returns) else math.nan,
        "payoff": float(wins.mean() / -losses.mean()) if len(wins) and len(losses) else math.nan,
        "mae": float(chosen["mae20"].mean()) if len(chosen) else math.nan,
        "utility": float(utility(frame, signal).sum()),
    }
    if probability is not None:
        valid = frame["success"].notna() & pd.Series(probability, index=frame.index).notna()
        p = pd.Series(probability, index=frame.index)[valid]
        result["brier"] = float(((p - frame.loc[valid, "success"]) ** 2).mean())
        result["brier_p0"] = float(((frame.loc[valid, "p0"] - frame.loc[valid, "success"]) ** 2).mean())
    return result


def case_bootstrap(frame, signal, random):
    signal = np.asarray(signal, dtype=bool)
    success = frame["success"].to_numpy()
    returns = frame["ret20"].to_numpy()
    values = utility(frame, signal)
    n = len(frame)
    hits, rets, utils = [], [], []
    for _ in range(BOOTSTRAP):
        sample = random.integers(0, n, n)
        chosen = signal[sample]
        if chosen.any():
            hits.append(np.nanmean(success[sample][chosen]))
            rets.append(np.nanmean(returns[sample][chosen]))
        utils.append(values[sample].sum())
    interval = lambda values: [float(np.nanpercentile(values, 2.5)), float(np.nanpercentile(values, 97.5))] if values else [math.nan, math.nan]
    return {"hit_ci": interval(hits), "ret_ci": interval(rets), "utility_ci": interval(utils)}


def date_aggregates(frame, signal):
    signal = np.asarray(signal, dtype=bool)
    data = pd.DataFrame(
        {
            "date": frame["date"].to_numpy(),
            "n": 1,
            "k": signal.astype(int),
            "hits": np.where(signal, frame["success"].fillna(0).to_numpy(), 0),
            "resolved": np.where(signal, frame["success"].notna().to_numpy(), 0),
            "ret": np.where(signal, frame["ret20"].fillna(0).to_numpy(), 0),
            "util": utility(frame, signal),
            "base_hits": frame["success"].fillna(0).to_numpy(),
            "base_resolved": frame["success"].notna().to_numpy().astype(int),
        }
    )
    return data.groupby("date").sum()


def moving_blocks(days, random, length=None):
    length = min(length or BLOCK_LENGTH, days)
    starts = random.integers(0, days - length + 1, -(-days // length))
    return (starts[:, None] + np.arange(length)[None, :]).ravel()[:days]


def block_bootstrap(aggregates, random):
    values = aggregates.to_numpy()
    columns = {name: index for index, name in enumerate(aggregates.columns)}
    days = len(values)
    hits, rets, coverage, utils, excess = [], [], [], [], []
    for _ in range(BLOCK_BOOTSTRAP):
        total = values[moving_blocks(days, random)].sum(axis=0)
        if total[columns["k"]] > 0:
            hits.append(total[columns["hits"]] / max(total[columns["resolved"]], 1))
            rets.append(total[columns["ret"]] / total[columns["k"]])
            excess.append(hits[-1] - total[columns["base_hits"]] / max(total[columns["base_resolved"]], 1))
        coverage.append(total[columns["k"]] / total[columns["n"]])
        utils.append(total[columns["util"]] / total[columns["n"]])
    interval = lambda values: [float(np.percentile(values, 2.5)), float(np.percentile(values, 97.5))] if values else [math.nan, math.nan]
    return {
        "hit_ci": interval(hits),
        "hit_minus_base_ci": interval(excess),
        "ret_ci": interval(rets),
        "coverage_ci": interval(coverage),
        "utility_per_point_ci": interval(utils),
    }


def holm(p_values):
    order = sorted(range(len(p_values)), key=lambda index: p_values[index])
    adjusted = [0.0] * len(p_values)
    running = 0.0
    for rank, index in enumerate(order):
        running = max(running, min(1.0, (len(p_values) - rank) * p_values[index]))
        adjusted[index] = running
    return adjusted


def mcnemar_exact(left, right):
    b = int(np.sum(left & ~right))
    c = int(np.sum(~left & right))
    n = b + c
    if n == 0:
        return 1.0, b, c
    tail = sum(math.comb(n, i) for i in range(0, min(b, c) + 1)) / 2**n
    return min(1.0, 2 * tail), b, c


def paired_case_comparisons(frame, signals, random):
    names = list(signals)
    correct = {}
    utilities = {}
    for name in names:
        signal = np.asarray(signals[name], dtype=bool)
        success = frame["success"].fillna(0).to_numpy() > 0
        correct[name] = np.where(signal, success, ~success)
        utilities[name] = utility(frame, signal)
    rows = []
    n = len(frame)
    samples = [random.integers(0, n, n) for _ in range(BOOTSTRAP)]
    for left_index, left in enumerate(names):
        for right in names[left_index + 1 :]:
            diff = utilities[left] - utilities[right]
            means = np.array([diff[sample].mean() for sample in samples])
            p_boot = min(1.0, 2 * min((means <= 0).mean(), (means >= 0).mean()))
            p_mcnemar, b, c = mcnemar_exact(correct[left], correct[right])
            rows.append(
                {
                    "pair": f"{left} vs {right}",
                    "utility_diff": float(diff.sum()),
                    "diff_ci": [float(np.percentile(means * n, 2.5)), float(np.percentile(means * n, 97.5))],
                    "p_bootstrap": float(p_boot),
                    "mcnemar_b": b,
                    "mcnemar_c": c,
                    "p_mcnemar": float(p_mcnemar),
                }
            )
    for key in ("p_bootstrap", "p_mcnemar"):
        adjusted = holm([row[key] for row in rows])
        for row, value in zip(rows, adjusted):
            row[f"{key}_holm"] = value
    return rows


def paired_universe_comparisons(frame, signals, random):
    names = list(signals)
    per_date = {name: date_aggregates(frame, signals[name])["util"] for name in names}
    days = len(next(iter(per_date.values())))
    samples = [moving_blocks(days, random) for _ in range(BLOCK_BOOTSTRAP)]
    rows = []
    for left_index, left in enumerate(names):
        for right in names[left_index + 1 :]:
            diff = (per_date[left] - per_date[right]).to_numpy()
            sums = np.array([diff[sample].sum() for sample in samples])
            p_value = min(1.0, 2 * min((sums <= 0).mean(), (sums >= 0).mean()))
            rows.append(
                {
                    "pair": f"{left} vs {right}",
                    "utility_diff": float(diff.sum()),
                    "diff_ci": [float(np.percentile(sums, 2.5)), float(np.percentile(sums, 97.5))],
                    "p_bootstrap": float(p_value),
                }
            )
    adjusted = holm([row["p_bootstrap"] for row in rows])
    for row, value in zip(rows, adjusted):
        row["p_bootstrap_holm"] = value
    return rows


def choose_parameters(dev):
    target = dev["p0"].mean() + HIT_MARGIN
    candidates = []
    for k in K_CHOICES:
        for volume_filter in (False, True):
            signal = methods.b1(dev, k, volume_filter)
            candidates.append(("B1", {"k": k, "volume_filter": volume_filter}, summarize(dev, signal)))
    for quantile in QUANTILES:
        candidates.append(("B2", {"quantile": quantile}, summarize(dev, methods.b2(dev, quantile))))

    def pick(name):
        rows = [row for row in candidates if row[0] == name]
        passing = [row for row in rows if row[2]["hit"] >= target and row[2]["signals"] > 0]
        if passing:
            return max(passing, key=lambda row: (row[2]["utility"], -row[2]["signals"]))
        return max(rows, key=lambda row: (row[2]["hit"], row[2]["utility"]))

    return {
        "hit_target": float(target),
        "B1": pick("B1")[1],
        "B2": pick("B2")[1],
        "grid": [{"method": name, "params": params, **stats} for name, params, stats in candidates],
    }


def signals_for(frame, chosen, b4_probability):
    return {
        "P0": np.zeros(len(frame), dtype=bool),
        "B1": methods.b1(frame, chosen["B1"]["k"], chosen["B1"]["volume_filter"]).to_numpy(),
        "B2": methods.b2(frame, chosen["B2"]["quantile"]).to_numpy(),
        "B3": methods.b3(frame, chosen["B1"]["k"], chosen["B1"]["volume_filter"]).to_numpy(),
        "B4": methods.b4(pd.Series(b4_probability, index=frame.index), frame).to_numpy(),
    }


def risk_coverage(frame, scores):
    curves = {}
    for name, score in scores.items():
        data = pd.DataFrame({"score": score, "success": frame["success"].to_numpy(), "util": utility(frame, np.ones(len(frame), dtype=bool))})
        data = data.dropna(subset=["score", "success"]).sort_values("score", ascending=False, kind="mergesort")
        if data.empty:
            continue
        count = np.arange(1, len(data) + 1)
        curve = pd.DataFrame(
            {
                "coverage": count / len(data),
                "hit": data["success"].cumsum().to_numpy() / count,
                "utility_per_signal": data["util"].cumsum().to_numpy() / count,
            }
        )
        start = min(CURVE_START, len(curve)) - 1
        picks = np.unique(np.geomspace(start + 1, len(curve), 200).astype(int) - 1)
        curves[name] = curve.iloc[picks].to_dict(orient="list")
    return curves


def plot_curves(curves, base, path, title):
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    plt.rcParams["font.family"] = ["AppleGothic", "DejaVu Sans"]
    plt.rcParams["axes.unicode_minus"] = False
    figure, axes = plt.subplots(1, 2, figsize=(11, 4.2))
    for name, curve in curves.items():
        axes[0].plot(curve["coverage"], curve["hit"], label=name, linewidth=1.6)
        axes[1].plot(curve["coverage"], curve["utility_per_signal"], label=name, linewidth=1.6)
    axes[0].axhline(base, color="#888888", linestyle="--", linewidth=1, label="기저율")
    axes[0].set_xscale("log")
    axes[1].set_xscale("log")
    axes[0].set_xlabel("커버리지(상위 점수부터 제안한 비율)")
    axes[0].set_ylabel("적중률(목표 선도달)")
    axes[1].set_xlabel("커버리지")
    axes[1].set_ylabel("제안당 효용(20일 비용 후 수익 − MAE 벌점)")
    axes[1].axhline(0, color="#888888", linewidth=0.8)
    from matplotlib.ticker import FuncFormatter

    for axis in axes:
        axis.xaxis.set_major_formatter(FuncFormatter(lambda value, _: f"{value * 100:g}%"))
        axis.grid(alpha=0.3)
        axis.legend(fontsize=8)
    figure.suptitle(title)
    figure.tight_layout()
    figure.savefig(path, dpi=140)
    plt.close(figure)


def sell_holding_cases(table, cases, trades, rules):
    rows = []
    for case in cases:
        if case["stratum"] != "holding":
            continue
        market = case["market"]
        day = pd.Timestamp(case["date"])
        entry_day = pd.Timestamp(case["entry_date"])
        entry_row = table[(table["market"] == market) & (table["code"] == case["code"]) & (table["date"] == entry_day)]
        now_row = table[(table["market"] == market) & (table["code"] == case["code"]) & (table["date"] == day)]
        if entry_row.empty or now_row.empty:
            continue
        entry_row = entry_row.iloc[0]
        now_row = now_row.iloc[0]
        record = {"id": case["id"], "split": case["split"], "forward": float(now_row["ret20"]) + float(now_row["cost"])}
        for rule in rules:
            record[rule] = trades[market].holding_decision(case["code"], entry_day, day, rule, entry_row["target"], entry_row["stop"])
        rows.append(record)
    return pd.DataFrame(rows)


def sell_summary(frame, rules):
    result = {}
    for rule in rules + ("HOLD",):
        sold = frame[rule] if rule != "HOLD" else pd.Series(False, index=frame.index)
        correct = np.where(sold, frame["forward"] < 0, frame["forward"] >= 0)
        result[rule] = {
            "n": int(len(frame)),
            "sells": int(sold.sum()),
            "correct_rate": float(correct.mean()) if len(frame) else math.nan,
            "avoided": float((-frame.loc[sold, "forward"]).sum()),
        }
    return result


def sell_walk_forward(table, signal, trades, random):
    entries = table[signal & table["period"].isin(["dev", "test", "clean"])]
    entries = entries[entries["ret20"].notna()]
    groups = []
    for period, group in entries.groupby("period"):
        size = min(len(group), SELL_SAMPLE)
        groups.append(group.iloc[random.choice(len(group), size, replace=False)])
    entries = pd.concat(groups) if groups else entries
    rows = []
    for row in entries.itertuples():
        for rule in SELL_RULES:
            result = trades[row.market].simulate(row.code, row.date, rule, row.target, row.stop, row.cost)
            if result is None:
                continue
            rows.append(
                {
                    "period": row.period,
                    "rule": rule,
                    "net": result["net"],
                    "mae": result["mae"],
                    "days": result["days"],
                    "reason": result["reason"],
                    "stop": row.stop,
                    "date": row.date,
                    "entry": row.Index,
                }
            )
        rows.append({"period": row.period, "rule": "HOLD20", "net": row.ret20, "mae": row.mae20, "days": 20, "reason": "time", "stop": row.stop, "date": row.date, "entry": row.Index})
    frame = pd.DataFrame(rows)
    frame["utility"] = frame["net"] - MAE_WEIGHT * np.maximum(0.0, frame["mae"] - frame["stop"])
    summary = frame.groupby(["period", "rule"]).agg(
        trades=("net", "size"),
        mean_net=("net", "mean"),
        win_rate=("net", lambda values: float((values > 0).mean())),
        mean_mae=("mae", "mean"),
        mean_days=("days", "mean"),
        utility_per_trade=("utility", "mean"),
    )
    return summary.reset_index().to_dict(orient="records"), sell_comparisons(frame, random)


SELL_COMPARED = ("HOLD20", "S1", "S2", "S3")


def sell_comparisons(frame, random):
    result = {}
    for period, group in frame.groupby("period"):
        wide = group.pivot_table(index=["entry", "date"], columns="rule", values="utility").dropna(subset=list(SELL_COMPARED))
        per_date = wide.groupby(level="date")[list(SELL_COMPARED)].sum()
        counts = wide.groupby(level="date").size().to_numpy()
        values = per_date.to_numpy()
        days = len(values)
        samples = [moving_blocks(days, random) for _ in range(BLOCK_BOOTSTRAP)]
        means = np.array([values[sample].sum(axis=0) / counts[sample].sum() for sample in samples])
        point = values.sum(axis=0) / counts.sum()
        rows = []
        for left_index, left in enumerate(SELL_COMPARED):
            for right_index in range(left_index + 1, len(SELL_COMPARED)):
                diff = means[:, left_index] - means[:, right_index]
                rows.append(
                    {
                        "pair": f"{left} vs {SELL_COMPARED[right_index]}",
                        "diff_per_trade": float(point[left_index] - point[right_index]),
                        "diff_ci": [float(np.percentile(diff, 2.5)), float(np.percentile(diff, 97.5))],
                        "p_bootstrap": float(min(1.0, 2 * min((diff <= 0).mean(), (diff >= 0).mean()))),
                    }
                )
        for row, value in zip(rows, holm([row["p_bootstrap"] for row in rows])):
            row["p_bootstrap_holm"] = value
        result[period] = {
            "trades": int(counts.sum()),
            "utility_ci": {rule: [float(np.percentile(means[:, index], 2.5)), float(np.percentile(means[:, index], 97.5))] for index, rule in enumerate(SELL_COMPARED)},
            "pairs": rows,
        }
    return result


def llm_section(buy_cases):
    path = common.WORK_DIR / "llm" / "decisions.json"
    if not path.exists():
        return None
    decisions = pd.DataFrame(json.loads(path.read_text()))
    result = {}
    arms = {
        "B0": lambda frame: (frame["decision"] == "buy") & (frame["source_gate"] == "passed"),
        "B0-출처관문제외": lambda frame: frame["decision"] == "buy",
        "B5": lambda frame: frame["decision"] == "buy",
        "B6": lambda frame: frame["decision"] == "buy",
    }
    for arm, rule in arms.items():
        method = arm.split("-")[0]
        for variant in ("original", "masked"):
            subset = decisions[(decisions["method"] == method) & (decisions["variant"] == variant)]
            if subset.empty:
                continue
            frame = buy_cases.merge(subset, left_on="case_id", right_on="id", how="inner", suffixes=("", "_llm"))
            if frame.empty:
                continue
            for split, group in frame.groupby("split"):
                group = group.reset_index(drop=True)
                probability = group["p"] / 100 if "p" in group and group["p"].notna().any() else None
                result[f"{arm}/{variant}/{split}"] = summarize(group, rule(group).to_numpy(), probability)
    return result


def git_head():
    try:
        return subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True, cwd=common.ROOT, check=True).stdout.strip()
    except Exception:
        return None


def guard_test(open_test, by="evaluate"):
    marker = common.WORK_DIR / "test-opened.json"
    if not open_test:
        return ["dev"]
    history = json.loads(marker.read_text()) if marker.exists() else []
    history.append({"at": datetime.datetime.now(datetime.timezone.utc).isoformat(), "head": git_head(), "by": by})
    marker.write_text(json.dumps(history, indent=1))
    if len(history) > 1:
        print(f"경고: test 분할을 {len(history)}번째로 열었다. 보고서에 적는다")
    return ["dev", "test", "clean"]


def replot(out):
    curves = json.loads((out / "curves.json").read_text())
    report = json.loads((out / "results.json").read_text())
    for period, named in curves.items():
        trimmed = {}
        for name, curve in named.items():
            frame = pd.DataFrame(curve)
            total = 1 / frame["coverage"].iloc[0]
            trimmed[name] = frame[frame["coverage"] * total >= CURVE_START].to_dict(orient="list")
        base = report["universe"][period]["B1"]["base_hit"]
        plot_curves(trimmed, base, out / f"risk-coverage-universe-{period}.png", f"유니버스 walk-forward ({period}, H=40)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--open-test", action="store_true", help="test·clean 분할을 연다. 한 번만 쓴다")
    parser.add_argument("--rebuild", action="store_true")
    parser.add_argument("--replot", action="store_true", help="저장된 곡선으로 그림만 다시 그린다")
    parser.add_argument("--out", default=str(common.WORK_DIR / "results"))
    arguments = parser.parse_args()
    out = common.Path(arguments.out)
    out.mkdir(parents=True, exist_ok=True)
    if arguments.replot:
        replot(out)
        return
    random = np.random.default_rng(SEED)
    periods = guard_test(arguments.open_test)
    table = build_table(arguments.rebuild)
    grid = table[table["grid"]]
    dev = grid[grid["period"] == "dev"].reset_index(drop=True)
    chosen = choose_parameters(dev)
    dev_model = methods.b4_dev_model(grid)
    table["b4_walk"] = methods.b4_walk_forward(grid).reindex(table.index)
    table["b4_dev"] = dev_model.predict(table)
    cases = common.load_cases()["cases"]
    case_ids = {case["id"]: case for case in cases}
    report = {
        "generated_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "head": git_head(),
        "periods_opened": periods,
        "parameters": chosen,
        "universe": {},
        "cases": {},
        "comparisons": {},
    }
    buy_cases = table[table["case_id"].notna()].copy()
    buy_cases["split"] = buy_cases["case_id"].map(lambda value: case_ids[value]["split"])
    buy_cases["stratum"] = buy_cases["case_id"].map(lambda value: case_ids[value]["stratum"])
    buy_cases = buy_cases[(buy_cases["stratum"] != "holding") & buy_cases["split"].isin(periods)].reset_index(drop=True)
    curves = {}
    for period in periods:
        frame = table[table["grid"] & (table["period"] == period)].reset_index(drop=True)
        signals = signals_for(frame, chosen, frame["b4_walk"])
        stats = {}
        for name, signal in signals.items():
            probability = frame["b4_walk"] if name == "B4" else (frame["p0"] if name == "P0" else None)
            stats[name] = summarize(frame, signal, probability)
            stats[name].update(block_bootstrap(date_aggregates(frame, signal), random))
        report["universe"][period] = stats
        report["comparisons"][f"universe-{period}"] = paired_universe_comparisons(
            frame, {name: signals[name] for name in ("B1", "B2", "B3", "B4")}, random
        )
        curves[period] = risk_coverage(
            frame,
            {
                "B1 조건 수": frame["condition_count"] + frame["b2_rank"].fillna(0) * 0.01,
                "B2 점수 분위": frame["b2_rank"],
                "B4 로지스틱": frame["b4_walk"],
                "p₀": frame["p0"],
            },
        )
        plot_curves(curves[period], float(frame["success"].mean()), out / f"risk-coverage-universe-{period}.png", f"유니버스 walk-forward ({period}, H=40)")
    for split in periods:
        frame = buy_cases[buy_cases["split"] == split].reset_index(drop=True)
        if frame.empty:
            continue
        signals = signals_for(frame, chosen, frame["b4_dev"])
        stats = {}
        for name, signal in signals.items():
            probability = frame["b4_dev"] if name == "B4" else (frame["p0"] if name == "P0" else None)
            stats[name] = summarize(frame, signal, probability)
            stats[name].update(case_bootstrap(frame, signal, random))
        report["cases"][split] = stats
        report["comparisons"][f"cases-{split}"] = paired_case_comparisons(
            frame, {name: signals[name] for name in ("B1", "B2", "B3", "B4")}, random
        )
    report["llm"] = llm_section(buy_cases)
    markets = {name: panel.load_market(name) for name in ("KR", "US")}
    trades = {name: methods.Trades(market) for name, market in markets.items()}
    holding = sell_holding_cases(table, [case for case in cases if case["split"] in periods], trades, SELL_RULES)
    report["sell_cases"] = {split: sell_summary(group, SELL_RULES) for split, group in holding.groupby("split")}
    b1_signal = methods.b1(table, chosen["B1"]["k"], chosen["B1"]["volume_filter"])
    b1_signal &= table["period"].isin(periods) & table["grid"]
    report["sell_walk_forward"], report["sell_comparisons"] = sell_walk_forward(table, b1_signal, trades, random)
    report["counts"] = {
        "universe_points": {period: int((table["grid"] & (table["period"] == period)).sum()) for period in periods},
        "instruments": {name: int(table[table["market"] == name]["code"].nunique()) for name in ("KR", "US")},
    }
    (out / "results.json").write_text(json.dumps(report, ensure_ascii=False, indent=1, default=float))
    (out / "curves.json").write_text(json.dumps(curves, default=float))
    print(json.dumps({"chosen": {key: chosen[key] for key in ("B1", "B2", "hit_target")}, "periods": periods}, ensure_ascii=False))


if __name__ == "__main__":
    main()
