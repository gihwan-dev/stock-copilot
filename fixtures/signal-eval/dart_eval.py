"""DART 위험 공시 조건을 넣은 B1·B3를 가격 조건만 쓴 B1과 같은 walk-forward로 비교하고, S2 매도에 실적 공시가 끼는 영향을 본다."""

import argparse
import datetime
import json
import math
import os
from pathlib import Path

import numpy as np
import pandas as pd

import common
import disclosures
import evaluate
import methods
import panel

PERIODS = ("dev", "test", "clean")
PRICE = ("trend_close", "trend_ma", "near_high", "breakout")
LEAK_CUTOFFS = ("2019-06-28", "2021-03-31", "2022-10-31", "2024-05-31", "2026-08-31")
AMENDED = "amended"
SELL_RULES = ("S2", "S4", "S2E", "S4A", "S4L", "S2EL")
DART_DIR = Path(os.environ.get("SIGNAL_EVAL_DART_CACHE", common.CACHE_DIR / "dart"))


def load_disclosures():
    raw = pd.read_parquet(DART_DIR / "disclosures_kr.parquet")
    return disclosures.classify(raw)


def attach_flags(table, classified, calendar):
    risk = disclosures.events(classified, "risk")
    kr = (table["market"] == "KR").to_numpy()
    points = table.loc[kr, ["code", "date"]].reset_index(drop=True)
    flags = {}
    for timing in (disclosures.STRICT, disclosures.SAME_DAY):
        flag = disclosures.risky_flags(points, risk, calendar, timing)
        column = np.zeros(len(table), dtype=bool)
        column[kr] = flag
        table[f"risky_{timing}"] = column
        flags[timing] = flag
    risk_app = disclosures.events(classified, "risk_app")
    flag = disclosures.risky_flags(points, risk_app, calendar, disclosures.STRICT)
    column = np.zeros(len(table), dtype=bool)
    column[kr] = flag
    table[f"risky_{AMENDED}"] = column
    flags[AMENDED] = flag
    return points, risk, flags


def momentum(table, variant):
    return (table["mom_top"] > 0) if variant == "rank" else (table["relative"] > 0)


def buy_signal(table, variant, timing=None, regime=False):
    met = table[list(PRICE)].astype(float).sum(axis=1) + momentum(table, variant).astype(float)
    signal = (met >= 5) & ~(table["volume_ratio"] > methods.VOLUME_SPIKE)
    if timing is not None:
        signal &= ~table[f"risky_{timing}"]
    if regime:
        signal &= table["regime_ok"] > 0
    return signal.to_numpy()


def signal_set(frame):
    return {
        "B1순위·가격만": buy_signal(frame, "rank"),
        "B1순위·공시": buy_signal(frame, "rank", disclosures.STRICT),
        "B1앱·가격만": buy_signal(frame, "app"),
        "B1앱·공시": buy_signal(frame, "app", disclosures.STRICT),
        "B1앱·공시(당일)": buy_signal(frame, "app", disclosures.SAME_DAY),
        "B1앱·공시(정정 포함)": buy_signal(frame, "app", AMENDED),
        "B3앱·가격만": buy_signal(frame, "app", regime=True),
        "B3앱·공시": buy_signal(frame, "app", disclosures.STRICT, regime=True),
    }


def paired_metric_diff(frame, left, right, random):
    a = evaluate.date_aggregates(frame, left)
    b = evaluate.date_aggregates(frame, right)
    values_a = a[["k", "hits", "resolved", "ret", "util"]].to_numpy()
    values_b = b[["k", "hits", "resolved", "ret", "util"]].to_numpy()
    days = len(values_a)
    hits, rets, utils = [], [], []
    for _ in range(evaluate.BLOCK_BOOTSTRAP):
        sample = evaluate.moving_blocks(days, random)
        sa = values_a[sample].sum(axis=0)
        sb = values_b[sample].sum(axis=0)
        if sa[0] > 0 and sb[0] > 0:
            hits.append(sa[1] / max(sa[2], 1) - sb[1] / max(sb[2], 1))
            rets.append(sa[3] / sa[0] - sb[3] / sb[0])
        utils.append(sa[4] - sb[4])
    interval = lambda values: [float(np.percentile(values, 2.5)), float(np.percentile(values, 97.5))] if values else [math.nan, math.nan]
    utils = np.array(utils)
    return {
        "hit_diff_ci": interval(hits),
        "ret_diff_ci": interval(rets),
        "utility_diff_ci": interval(list(utils)),
        "p_utility": float(min(1.0, 2 * min((utils <= 0).mean(), (utils >= 0).mean()))),
    }


def removed_summary(frame, kept, base):
    removed = np.asarray(base, dtype=bool) & ~np.asarray(kept, dtype=bool)
    chosen = frame[removed]
    return {
        "removed": int(removed.sum()),
        "hit": float(chosen["success"].mean()) if len(chosen) else math.nan,
        "ret": float(chosen["ret20"].mean()) if len(chosen) else math.nan,
        "codes": sorted(chosen["code"].unique().tolist()),
    }


def simulate_s2(trades, code, day, cost, forced):
    t = trades.position[day]
    j = trades.column[code]
    start = t + 1
    if start >= len(trades.market.calendar) or np.isnan(trades.open[start, j]):
        return None
    entry = trades.open[start, j]
    peak = entry
    worst = entry
    last_close = entry
    end = min(start + methods.SELL_HORIZON, len(trades.market.calendar))
    if end - start < methods.SELL_HORIZON and not np.isnan(trades.close[end - 1, j]):
        return None
    for index in range(start, end):
        if forced is not None and index == forced and index > start and not np.isnan(trades.open[index, j]):
            worst = min(worst, trades.open[index, j])
            return trades.result(entry, trades.open[index, j], worst, index - start + 1, cost, "disclosure")
        if np.isnan(trades.close[index, j]):
            return trades.result(entry, last_close, worst, index - start, cost, "delisted")
        close = trades.close[index, j]
        worst = min(worst, trades.low[index, j])
        peak = max(peak, close)
        trail = peak - methods.ATR_MULTIPLE * trades.atr[index, j]
        if close < trail and index + 1 < end and not np.isnan(trades.open[index + 1, j]):
            exit_price = trades.open[index + 1, j]
            worst = min(worst, trades.low[index + 1, j])
            return trades.result(entry, exit_price, worst, index - start + 2, cost, "trail")
        last_close = close
    return trades.result(entry, last_close, worst, end - start, cost, "time")


def sell_rows(table, signal, trades, risk, risk_app, earnings, calendar):
    entries = table[signal & table["ret20"].notna()]
    rows = []
    for row in entries.itertuples():
        market = trades[row.market]
        base = simulate_s2(market, row.code, row.date, row.cost, None)
        if base is None:
            continue
        start = market.position[row.date] + 1
        exit_index = start + base["days"]
        record = {
            "period": row.period,
            "market": row.market,
            "code": row.code,
            "date": row.date,
            "stop": row.stop,
            "S2": base,
            "earnings_inside": False,
            "earnings_recent": False,
        }
        if row.market == "KR":
            inside = disclosures.exit_position(row.code, start, exit_index, earnings, calendar, disclosures.FIRST_OPEN)
            record["earnings_inside"] = inside is not None
            recent = earnings[(earnings["eval_code"] == row.code) & (earnings["date"] < row.date) & ((row.date - earnings["date"]).dt.days <= 7)]
            record["earnings_recent"] = not recent.empty
            variants = (
                ("S4", risk, disclosures.FIRST_OPEN),
                ("S2E", earnings, disclosures.FIRST_OPEN),
                ("S4A", risk_app, disclosures.FIRST_OPEN),
                ("S4L", risk, disclosures.NEXT_JUDGMENT),
                ("S2EL", earnings, disclosures.NEXT_JUDGMENT),
            )
            for name, chosen, lag in variants:
                forced = disclosures.exit_position(row.code, start, start + methods.SELL_HORIZON, chosen, calendar, lag)
                record[name] = simulate_s2(market, row.code, row.date, row.cost, forced)
        else:
            for name in SELL_RULES[1:]:
                record[name] = base
        rows.append(record)
    flat = []
    for record in rows:
        for rule in SELL_RULES:
            result = record[rule]
            if result is None:
                continue
            flat.append(
                {
                    "period": record["period"],
                    "market": record["market"],
                    "code": record["code"],
                    "date": record["date"],
                    "rule": rule,
                    "net": result["net"],
                    "mae": result["mae"],
                    "days": result["days"],
                    "reason": result["reason"],
                    "utility": result["net"] - evaluate.MAE_WEIGHT * max(0.0, result["mae"] - record["stop"]),
                    "earnings_inside": record["earnings_inside"],
                    "earnings_recent": record["earnings_recent"],
                }
            )
    return pd.DataFrame(flat)


def group_diff(frame, column, random):
    data = frame.assign(flag=frame[column].astype(int))
    per_date = data.groupby("date").apply(
        lambda group: pd.Series(
            {
                "n1": group["flag"].sum(),
                "u1": group.loc[group["flag"] == 1, "utility"].sum(),
                "r1": group.loc[group["flag"] == 1, "net"].sum(),
                "n0": (1 - group["flag"]).sum(),
                "u0": group.loc[group["flag"] == 0, "utility"].sum(),
                "r0": group.loc[group["flag"] == 0, "net"].sum(),
            }
        ),
        include_groups=False,
    )
    values = per_date.to_numpy()
    days = len(values)
    diffs = []
    for _ in range(evaluate.BLOCK_BOOTSTRAP):
        total = values[evaluate.moving_blocks(days, random)].sum(axis=0)
        if total[0] > 0 and total[3] > 0:
            diffs.append(total[1] / total[0] - total[4] / total[3])
    total = values.sum(axis=0)
    return {
        "with": int(total[0]),
        "without": int(total[3]),
        "utility_with": float(total[1] / total[0]) if total[0] else math.nan,
        "utility_without": float(total[4] / total[3]) if total[3] else math.nan,
        "net_with": float(total[2] / total[0]) if total[0] else math.nan,
        "net_without": float(total[5] / total[3]) if total[3] else math.nan,
        "diff_ci": [float(np.percentile(diffs, 2.5)), float(np.percentile(diffs, 97.5))] if diffs else [math.nan, math.nan],
    }


def rule_diff(frame, left, right, random):
    wide = frame.pivot_table(index=["code", "date"], columns="rule", values="utility").dropna(subset=[left, right])
    per_date = wide.groupby(level="date")[[left, right]].sum()
    counts = wide.groupby(level="date").size().to_numpy()
    values = per_date.to_numpy()
    days = len(values)
    diffs = []
    for _ in range(evaluate.BLOCK_BOOTSTRAP):
        sample = evaluate.moving_blocks(days, random)
        total = values[sample].sum(axis=0) / counts[sample].sum()
        diffs.append(total[0] - total[1])
    point = values.sum(axis=0) / counts.sum()
    diffs = np.array(diffs)
    return {
        "trades": int(counts.sum()),
        "changed": int((wide[left] != wide[right]).sum()),
        "diff_per_trade": float(point[0] - point[1]),
        "diff_ci": [float(np.percentile(diffs, 2.5)), float(np.percentile(diffs, 97.5))],
        "p": float(min(1.0, 2 * min((diffs <= 0).mean(), (diffs >= 0).mean()))),
    }


def sell_section(rows, random):
    result = {}
    for period, group in rows.groupby("period"):
        summary = group.groupby("rule").agg(trades=("net", "size"), mean_net=("net", "mean"), utility_per_trade=("utility", "mean")).reset_index()
        s2 = group[group["rule"] == "S2"]
        kr = s2[s2["market"] == "KR"]
        result[period] = {
            "rules": summary.to_dict(orient="records"),
            "earnings_inside_kr": group_diff(kr, "earnings_inside", random) if len(kr) else None,
            "earnings_recent_kr": group_diff(kr, "earnings_recent", random) if len(kr) else None,
            **{f"{rule}_vs_S2": rule_diff(group, rule, "S2", random) for rule in SELL_RULES[1:]},
        }
    return result


def disclosure_stats(classified):
    risk = disclosures.events(classified, "risk")
    earnings = disclosures.events(classified, "earnings")
    urgent_all = classified[classified["urgent"]]
    by_report = urgent_all["report_clean"].map(disclosures.urgent)
    words = {}
    for word in disclosures.URGENT_WORDS.split("|"):
        words[word] = int(risk["report_clean"].str.contains(word, regex=False).sum())
    return {
        "rows": int(len(classified)),
        "unique_receipts": int(classified["rcept_no"].nunique()),
        "codes_with_rows": int(classified["eval_code"].nunique()),
        "krx_receipts": int(classified["rcept_no"].str[8:10].eq("80").sum()),
        "amended_rows": int(classified["amended"].sum()),
        "urgent_rows": int(len(urgent_all)),
        "urgent_dropped_as_amendment": int(urgent_all["superseding_amendment"].sum()),
        "urgent_by_corp_name_only": int((~by_report).sum()),
        "urgent_by_corp_name_only_names": sorted(urgent_all.loc[~by_report, "corp_name"].unique().tolist()),
        "risk_app_events": int(len(disclosures.events(classified, "risk_app"))),
        "risk_events": int(len(risk)),
        "risk_codes": int(risk["eval_code"].nunique()),
        "risk_by_word": words,
        "risk_top_titles": risk["report_clean"].str.replace(r"\(.*", "", regex=True).value_counts().head(15).to_dict(),
        "earnings_events": int(len(earnings)),
        "earnings_top_titles": earnings["report_clean"].str.replace(r" \(.*|\(.*", "", regex=True).value_counts().head(10).to_dict(),
        "date_range": [str(classified["date"].min().date()), str(classified["date"].max().date())],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=str(common.WORK_DIR / "results-dart"))
    arguments = parser.parse_args()
    out = Path(arguments.out)
    out.mkdir(parents=True, exist_ok=True)
    random = np.random.default_rng(evaluate.SEED)
    evaluate.guard_test(True, by="dart_eval")
    table = evaluate.build_table(False)
    kr_market = panel.load_market("KR")
    calendar = kr_market.calendar
    classified = load_disclosures()
    points, risk, flags = attach_flags(table, classified, calendar)
    earnings = disclosures.events(classified, "earnings")
    risk_app = disclosures.events(classified, "risk_app")
    audit = {timing: disclosures.leak_audit(points, risk, calendar, timing, flags[timing], LEAK_CUTOFFS) for timing in (disclosures.STRICT, disclosures.SAME_DAY)}
    audit[AMENDED] = disclosures.leak_audit(points, risk_app, calendar, disclosures.STRICT, flags[AMENDED], LEAK_CUTOFFS)
    report = {
        "generated_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "head": evaluate.git_head(),
        "disclosures": disclosure_stats(classified),
        "leak_audit": audit,
        "universe": {},
        "universe_kr": {},
        "pairs": {},
        "removed": {},
    }
    pairs = (
        ("B1앱·공시", "B1앱·가격만"),
        ("B1순위·공시", "B1순위·가격만"),
        ("B1앱·공시(당일)", "B1앱·가격만"),
        ("B1앱·공시(정정 포함)", "B1앱·가격만"),
        ("B1앱·공시(정정 포함)", "B1앱·공시"),
        ("B3앱·공시", "B1앱·공시"),
        ("B3앱·공시", "B3앱·가격만"),
    )
    for period in PERIODS:
        for scope, mask in (("universe", table["grid"]), ("universe_kr", table["grid"] & (table["market"] == "KR"))):
            frame = table[mask & (table["period"] == period)].reset_index(drop=True)
            signals = signal_set(frame)
            stats = {}
            for name, signal in signals.items():
                stats[name] = evaluate.summarize(frame, signal)
                stats[name].update(evaluate.block_bootstrap(evaluate.date_aggregates(frame, signal), random))
            report[scope][period] = stats
            if scope == "universe":
                report["pairs"][period] = {f"{left} − {right}": paired_metric_diff(frame, signals[left], signals[right], random) for left, right in pairs}
                report["removed"][period] = {
                    "앱": removed_summary(frame, signals["B1앱·공시"], signals["B1앱·가격만"]),
                    "앱(당일)": removed_summary(frame, signals["B1앱·공시(당일)"], signals["B1앱·가격만"]),
                    "앱(정정 포함)": removed_summary(frame, signals["B1앱·공시(정정 포함)"], signals["B1앱·가격만"]),
                    "순위": removed_summary(frame, signals["B1순위·공시"], signals["B1순위·가격만"]),
                }
    in_scope = table["grid"] & table["period"].isin(PERIODS)
    trades = {name: methods.Trades(panel.load_market(name) if name == "US" else kr_market) for name in ("KR", "US")}
    sells = {}
    for name, signal in (("B1앱·공시", buy_signal(table, "app", disclosures.STRICT)), ("B1앱·가격만", buy_signal(table, "app"))):
        rows = sell_rows(table, signal & in_scope.to_numpy(), trades, risk, risk_app, earnings, calendar)
        sells[name] = sell_section(rows, random)
        rows.to_parquet(out / f"sell-{'disc' if '공시' in name else 'price'}.parquet", index=False)
    report["sell"] = sells
    (out / "results.json").write_text(json.dumps(report, ensure_ascii=False, indent=1, default=float))
    print(json.dumps({"leak": {key: [value["violations"], value["recompute_mismatch"]] for key, value in audit.items()}, "out": str(out)}, ensure_ascii=False))


if __name__ == "__main__":
    main()
