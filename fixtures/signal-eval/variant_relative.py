import json
import sys

import numpy as np
import pandas as pd

import common
import evaluate
import label
import methods
import panel

TABLE = common.WORK_DIR / "variant-relative-table.parquet"


def build():
    if TABLE.exists():
        return pd.read_parquet(TABLE)
    labels = pd.read_parquet(common.WORK_DIR / "labels.parquet")
    frames = []
    for name in ("KR", "US"):
        market = panel.load_market(name)
        found = panel.features(market)
        rows = labels[(labels["market"] == name) & (labels["horizon"] == 40)].reset_index(drop=True)
        features = methods.point_features(market, found, rows[["code", "date"]])
        table = rows.merge(features, on=["code", "date"], how="left")
        table["grid"] = table["date"].isin(label.grid_days(market))
        frames.append(table)
    table = pd.concat(frames, ignore_index=True)
    table["period"] = evaluate.period_of(table["date"])
    table.to_parquet(TABLE, index=False)
    return table


def signal(table, mom):
    others = ["trend_close", "trend_ma", "near_high", "breakout", "no_risk_disclosure"]
    met = table[others].sum(axis=1) + mom.astype(float)
    return (met >= 6) & ~(table["volume_ratio"] > methods.VOLUME_SPIKE)


def main():
    table = build()
    variants = {
        "B1_rank": table["mom_top"] > 0,
        "B1_rel0": table["relative"] > 0,
        "B1_rel5": table["relative"] > 0.05,
    }
    out = {}
    random = np.random.default_rng(evaluate.SEED)
    for period in ("dev", "test", "clean"):
        rows = table["grid"] & (table["period"] == period)
        frame = table[rows].reset_index(drop=True)
        signals = {}
        for name, mom in variants.items():
            s = signal(table, mom)[rows].to_numpy()
            signals[name] = s
            out[f"{period}:{name}"] = evaluate.summarize(frame, s)
            if period != "clean":
                out[f"{period}:{name}"].update(evaluate.block_bootstrap(evaluate.date_aggregates(frame, s), random))
            both = (signal(table, variants["B1_rank"]) & signal(table, mom))[rows].sum()
            out[f"{period}:{name}"]["overlap_with_rank"] = int(both)
        if period != "clean":
            out[f"{period}:pairs"] = evaluate.paired_universe_comparisons(frame, signals, random)
    json.dump(out, sys.stdout, indent=1, ensure_ascii=False)


main()
