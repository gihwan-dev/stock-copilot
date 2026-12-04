"""LLM 방식(B0·B5·B6)의 입력 묶음을 만들고, 응답을 도메인 임계값으로 판정한다."""

import argparse
import json

import numpy as np
import pandas as pd

import common
import evaluate
import label
import methods
import panel

LLM_DIR = common.WORK_DIR / "llm"
BARS = 60
B5_LIMIT = 10
DATA_HANDLES = ("data:price", "data:volume", "data:flow", "data:index")
NEWS_PREFIXES = ("n-", "d-")


def base_rate_table(table):
    dev = table[table["grid"] & (table["period"] == "dev") & table["success"].notna()]
    grouped = dev.groupby(["market", "condition_count", "regime_ok"])["success"].agg(["mean", "size"])
    return grouped


def base_rate(rates, row):
    key = (row["market"], row["condition_count"], row["regime_ok"])
    if key in rates.index and rates.loc[key, "size"] >= 200:
        return float(rates.loc[key, "mean"])
    fallback = rates.xs(row["market"], level="market")
    return float((fallback["mean"] * fallback["size"]).sum() / fallback["size"].sum())


def bars_for(market, code, day, masked):
    position = market.calendar.get_loc(day)
    window = slice(max(0, position - BARS + 1), position + 1)
    frame = pd.DataFrame(
        {
            "open": market.open[code].iloc[window],
            "high": market.high[code].iloc[window],
            "low": market.low[code].iloc[window],
            "close": market.close[code].iloc[window],
            "volume": market.volume[code].iloc[window],
        }
    )
    if masked:
        scale = 100 / frame["close"].iloc[-1]
        volume_scale = 100 / max(frame["volume"].mean(), 1)
        rows = []
        for offset, (_, row) in enumerate(frame.iterrows()):
            rows.append(
                [f"D{offset - len(frame) + 1}"]
                + [round(row[name] * scale, 2) for name in ("open", "high", "low", "close")]
                + [round(row["volume"] * volume_scale, 1)]
            )
        return rows
    return [
        [day.strftime("%Y-%m-%d")] + [round(float(row[name]), 4) for name in ("open", "high", "low", "close")] + [float(row["volume"])]
        for day, row in frame.iterrows()
    ]


def index_summary(market, day):
    close = market.index["close"].reindex(market.calendar).ffill()
    position = market.calendar.get_loc(day)
    return {
        "return_20d_pct": round(float(close.iloc[position] / close.iloc[position - 20] - 1) * 100, 2),
        "return_60d_pct": round(float(close.iloc[position] / close.iloc[position - 60] - 1) * 100, 2),
        "above_200d_average": bool(close.iloc[position] > close.iloc[position - 199 : position + 1].mean()),
    }


def bundle(arguments):
    table = evaluate.build_table(False)
    chosen = json.loads((common.WORK_DIR / "results" / "results.json").read_text())["parameters"]
    rates = base_rate_table(table)
    markets = {name: panel.load_market(name) for name in ("KR", "US")}
    items = []
    for case in common.load_cases()["cases"]:
        market = markets[case["market"]]
        day = pd.Timestamp(case["date"])
        rows = table[(table["market"] == case["market"]) & (table["code"] == case["code"]) & (table["date"] == day)]
        if rows.empty or pd.isna(rows.iloc[0]["p0"]):
            continue
        row = rows.iloc[0]
        holding = None
        if case["entry_date"]:
            entry_day = pd.Timestamp(case["entry_date"])
            entry = float(market.open[case["code"]].iloc[market.calendar.get_loc(entry_day) + 1])
            holding = {
                "entry_offset_days": int(market.calendar.get_loc(day) - market.calendar.get_loc(entry_day) - 1),
                "unrealized_pct": round((float(row_close(market, case["code"], day)) / entry - 1) * 100, 2),
            }
        features = {
            "close_above_60d_average": bool(row["trend_close"]),
            "average_20d_above_60d": bool(row["trend_ma"]),
            "close_to_52w_high_pct": round(float(row["high_ratio"]) * 100, 1),
            "return_20d_pct": round(float(row["mom20"]) * 100, 2),
            "return_20d_market_percentile_top30": bool(row["mom_top"]),
            "volatility_squeeze_breakout": bool(row["breakout"]),
            "volume_5d_vs_60d": round(float(row["volume_ratio"]), 2),
            "daily_volatility_60d_pct": round(float(row["vol60"]) * 100, 2),
        }
        if case["market"] == "KR":
            features["foreign_ownership_change_5d_pp"] = round(float(row["flow5"]), 2)
        b1_pass = bool(methods.b1(rows, chosen["B1"]["k"], chosen["B1"]["volume_filter"]).iloc[0])
        for variant in ("original", "masked"):
            masked = variant == "masked"
            items.append(
                {
                    "id": case["id"],
                    "split": case["split"],
                    "stratum": case["stratum"],
                    "variant": variant,
                    "subject": {"market": case["market"]}
                    if masked
                    else {"market": case["market"], "code": case["code"], "name": case["name"], "date": case["date"]},
                    "task": {
                        "horizon_trading_days": 40,
                        "target_pct": round(float(row["target"]) * 100, 2),
                        "stop_pct": round(float(row["stop"]) * 100, 2),
                        "base_probability_pct": round(float(row["p0"]) * 100, 1),
                    },
                    "features": features,
                    "index": index_summary(market, day),
                    "bars": bars_for(market, case["code"], day, masked),
                    "holding": holding,
                    "b5_base_rate_pct": round(base_rate(rates, row) * 100, 1),
                    "b6_candidate": b1_pass,
                    "news": [],
                    "disclosures": [],
                }
            )
    LLM_DIR.mkdir(parents=True, exist_ok=True)
    (LLM_DIR / "inputs.json").write_text(json.dumps(items, ensure_ascii=False))
    print(f"inputs {len(items)}")


def row_close(market, code, day):
    return market.close.at[day, code]


def aggregate(raw):
    frame = pd.DataFrame(raw)
    frame = frame[frame["status"] == "ok"]
    result = []
    for (case_id, variant, method), group in frame.groupby(["id", "variant", "method"]):
        answers = list(group["answer"])
        record = {"id": case_id, "variant": variant, "method": method, "runs": len(answers)}
        if method == "B0":
            record["p"] = float(np.median([answer["p"] for answer in answers]))
            cited = [any(str(source).startswith(NEWS_PREFIXES) for source in answer.get("sources", [])) for answer in answers]
            record["news_cited"] = sum(cited) * 2 > len(cited)
        elif method == "B5":
            adjustments = []
            for answer in answers:
                sources = [source for source in answer.get("sources", []) if source in DATA_HANDLES]
                adjustments.append(int(np.clip(answer["adjustment_pp"], -B5_LIMIT, B5_LIMIT)) if sources else 0)
            record["adjustment_pp"] = float(np.median(adjustments))
        elif method == "B6":
            vetoes = [answer["veto"] == "yes" for answer in answers]
            record["veto"] = sum(vetoes) * 2 > len(vetoes)
        result.append(record)
    return pd.DataFrame(result)


def decide(arguments):
    raw = json.loads((LLM_DIR / "raw.json").read_text())
    inputs = {(item["id"], item["variant"]): item for item in json.loads((LLM_DIR / "inputs.json").read_text())}
    cases = {case["id"]: case for case in common.load_cases()["cases"]}
    answers = aggregate(raw)
    probabilities = []
    for row in answers.itertuples():
        item = inputs[(row.id, row.variant)]
        if row.method == "B0":
            p = int(np.clip(round(row.p), 1, 99))
        elif row.method == "B5":
            p = int(np.clip(round(item["b5_base_rate_pct"] + row.adjustment_pp), 1, 99))
        else:
            continue
        case = cases[row.id]
        probabilities.append({"code": case["code"], "date": pd.Timestamp(case["date"]), "market": case["market"], "horizon": 40, "probability": str(p), "id": row.id, "variant": row.variant, "method": row.method, "p": p})
    probability_frame = pd.DataFrame(probabilities)
    decisions = []
    for name in ("KR", "US"):
        subset = probability_frame[probability_frame["market"] == name] if len(probability_frame) else probability_frame
        if subset.empty:
            continue
        market = panel.load_market(name)
        queries = subset[["code", "date", "horizon", "probability"]]
        judged = label.run_labeler(market, queries, "decide")
        ordered = queries.drop_duplicates().sort_values("code", kind="stable").reset_index(drop=True)
        judged["probability"] = ordered["probability"].to_numpy()
        merged = subset.merge(judged[["code", "date", "probability", "decision"]], on=["code", "date", "probability"], how="left")
        decisions.extend(merged.to_dict(orient="records"))
    for row in answers[answers["method"] == "B6"].itertuples():
        item = inputs[(row.id, row.variant)]
        decisions.append({"id": row.id, "variant": row.variant, "method": "B6", "decision": "buy" if item["b6_candidate"] and not row.veto else "hold"})
    for record in decisions:
        if record["method"] == "B0":
            match = answers[(answers["id"] == record["id"]) & (answers["variant"] == record["variant"]) & (answers["method"] == "B0")]
            record["source_gate"] = "passed" if bool(match["news_cited"].iloc[0]) else "missing_source"
        if "date" in record:
            record["date"] = pd.Timestamp(record["date"]).strftime("%Y-%m-%d")
    (LLM_DIR / "decisions.json").write_text(json.dumps(decisions, ensure_ascii=False, indent=1, default=str))
    print(f"decisions {len(decisions)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("bundle", "decide"))
    arguments = parser.parse_args()
    {"bundle": bundle, "decide": decide}[arguments.command](arguments)


if __name__ == "__main__":
    main()
