"""표본 100건에서 LLM 방식(B0·B5·B6)과 코드 방식(B1~B4)을 나란히 비교한다. 매개변수는 dev에서 고른 값을 results.json에서 읽고 새로 고르지 않는다."""

import argparse
import json

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np
import pandas as pd

import common
import evaluate
import methods

LLM_DIR = common.WORK_DIR / "llm"
SPLITS = ("dev", "test", "clean")
VARIANTS = ("original", "masked")
SEED = 20261203


def load_cases_frame(table):
    cases = {case["id"]: case for case in common.load_cases()["cases"]}
    frame = table[table["case_id"].notna()].copy()
    frame["split"] = frame["case_id"].map(lambda value: cases[value]["split"])
    frame["stratum"] = frame["case_id"].map(lambda value: cases[value]["stratum"])
    return frame[frame["stratum"] != "holding"].reset_index(drop=True)


def llm_columns(frame):
    decisions = pd.DataFrame(json.loads((LLM_DIR / "decisions.json").read_text()))
    for (method, variant), group in decisions.groupby(["method", "variant"]):
        indexed = group.set_index("id")
        key = f"{method}/{variant}"
        frame[f"{key}/buy"] = frame["case_id"].map(indexed["decision"]).eq("buy")
        if method == "B0":
            gate = frame["case_id"].map(indexed["source_gate"]).eq("passed")
            frame[f"B0-출처관문제외/{variant}/buy"] = frame[f"{key}/buy"]
            frame[f"{key}/buy"] = frame[f"{key}/buy"] & gate
        if "p" in indexed and indexed["p"].notna().any():
            frame[f"{key}/p"] = frame["case_id"].map(indexed["p"]) / 100
    return frame


def signals(frame, chosen):
    code = evaluate.signals_for(frame, chosen, frame["b4_dev"])
    result = {name: code[name] for name in ("B1", "B2", "B3", "B4")}
    for arm in ("B0", "B0-출처관문제외", "B5", "B6"):
        for variant in VARIANTS:
            result[f"{arm}/{variant}"] = frame[f"{arm}/{variant}/buy"].to_numpy()
    return result


def probabilities(frame):
    result = {"B4": frame["b4_dev"]}
    for arm in ("B0", "B5"):
        for variant in VARIANTS:
            result[f"{arm}/{variant}"] = frame[f"{arm}/{variant}/p"]
    return result


def auc(score, success):
    data = pd.DataFrame({"score": score, "success": success}).dropna()
    positive = data[data["success"] > 0]["score"].to_numpy()
    negative = data[data["success"] == 0]["score"].to_numpy()
    if not len(positive) or not len(negative):
        return float("nan")
    wins = (positive[:, None] > negative[None, :]).sum() + 0.5 * (positive[:, None] == negative[None, :]).sum()
    return float(wins / (len(positive) * len(negative)))


def brier_against_p0(frame, probability, random):
    valid = frame["success"].notna() & probability.notna()
    success = frame.loc[valid, "success"].to_numpy()
    model = (probability[valid].to_numpy() - success) ** 2
    base = (frame.loc[valid, "p0"].to_numpy() - success) ** 2
    diff = model - base
    n = len(diff)
    means = np.array([diff[random.integers(0, n, n)].mean() for _ in range(evaluate.BOOTSTRAP)]) if n else np.array([np.nan])
    p_value = min(1.0, 2 * min((means <= 0).mean(), (means >= 0).mean())) if n else float("nan")
    return {
        "n": int(n),
        "brier": float(model.mean()) if n else float("nan"),
        "brier_p0": float(base.mean()) if n else float("nan"),
        "diff": float(diff.mean()) if n else float("nan"),
        "diff_ci": [float(np.percentile(means, 2.5)), float(np.percentile(means, 97.5))],
        "p_bootstrap": float(p_value),
        "auc": auc(probability[valid], success),
        "auc_p0": auc(frame.loc[valid, "p0"], success),
    }


def variant_gap(frame, arm):
    original = frame[f"{arm}/original/p"]
    masked = frame[f"{arm}/masked/p"]
    valid = original.notna() & masked.notna()
    gap = (original[valid] - masked[valid]) * 100
    flips = (frame[f"{arm}/original/buy"] != frame[f"{arm}/masked/buy"]).sum()
    return {
        "n": int(valid.sum()),
        "mean_gap_pp": float(gap.mean()),
        "mean_abs_gap_pp": float(gap.abs().mean()),
        "correlation": float(np.corrcoef(original[valid], masked[valid])[0, 1]) if valid.sum() > 2 else float("nan"),
        "decision_flips": int(flips),
    }


def format_errors():
    raw = pd.DataFrame(json.loads((LLM_DIR / "raw.json").read_text()))
    cases = {case["id"]: case["split"] for case in common.load_cases()["cases"]}
    raw["split"] = raw["id"].map(cases)
    bad = raw[raw["status"] != "ok"]
    reasons = bad["answer"].map(lambda answer: "p가 정수가 아님" if isinstance(answer, dict) and isinstance(answer.get("p"), float) else "기타")
    lost = bad.groupby(["id", "variant", "method"]).size()
    valid_runs = raw[raw["status"] == "ok"].groupby(["id", "variant", "method"]).size()
    return {
        "total": int(len(bad)),
        "calls": int(len(raw)),
        "by_method_variant": {f"{method}/{variant}": int(count) for (method, variant), count in bad.groupby(["method", "variant"]).size().items()},
        "by_split": {split: int(count) for split, count in bad.groupby("split").size().items()},
        "reasons": {reason: int(count) for reason, count in reasons.value_counts().items()},
        "cases_with_errors": int(bad["id"].nunique()),
        "groups_left_with_one_run": int((valid_runs.reindex(lost.index).fillna(0) <= 1).sum()),
        "groups_left_empty": int((valid_runs.reindex(lost.index).fillna(0) == 0).sum()),
    }


def b6_detail(frame):
    inputs = json.loads((LLM_DIR / "inputs.json").read_text())
    candidates = {(item["id"], item["variant"]) for item in inputs if item["b6_candidate"]}
    decisions = pd.DataFrame(json.loads((LLM_DIR / "decisions.json").read_text()))
    b6 = decisions[decisions["method"] == "B6"]
    result = {}
    for variant in VARIANTS:
        ids = {case_id for case_id, name in candidates if name == variant}
        chosen = b6[(b6["variant"] == variant) & b6["id"].isin(ids)]
        result[variant] = {"candidates": len(ids), "kept": int((chosen["decision"] == "buy").sum()), "vetoed": int((chosen["decision"] != "buy").sum())}
    return result


def plot_brier(report, path):
    plt.rcParams["font.family"] = "AppleGothic"
    plt.rcParams["axes.unicode_minus"] = False
    arms = ["B0/original", "B0/masked", "B5/original", "B5/masked", "B4"]
    figure, axes = plt.subplots(figsize=(9, 4))
    width = 0.25
    for offset, split in enumerate(SPLITS):
        values = [report["brier"][split][arm]["diff"] for arm in arms]
        lows = [report["brier"][split][arm]["diff_ci"][0] for arm in arms]
        highs = [report["brier"][split][arm]["diff_ci"][1] for arm in arms]
        x = np.arange(len(arms)) + (offset - 1) * width
        errors = [np.subtract(values, lows), np.subtract(highs, values)]
        axes.bar(x, values, width, yerr=errors, capsize=3, label=split)
    axes.axhline(0, color="gray", linewidth=0.8)
    axes.set_xticks(np.arange(len(arms)), ["B0 원본", "B0 가림", "B5 원본", "B5 가림", "B4"])
    axes.set_ylabel("Brier 차이 (p0 대비, 음수가 좋음)")
    axes.set_title("표본 100건: 확률 방식의 Brier 차이와 95% 부트스트랩 CI")
    axes.legend()
    figure.tight_layout()
    figure.savefig(path, dpi=150)
    plt.close(figure)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=str(common.WORK_DIR / "results"))
    arguments = parser.parse_args()
    out = common.Path(arguments.out)
    random = np.random.default_rng(SEED)
    evaluate.guard_test(True, by="llm_compare")
    chosen = json.loads((out / "results.json").read_text())["parameters"]
    table = evaluate.build_table(False)
    grid = table[table["grid"]]
    table["b4_dev"] = methods.b4_dev_model(grid).predict(table)
    frame = llm_columns(load_cases_frame(table))
    report = {"parameters": {key: chosen[key] for key in ("B1", "B2", "hit_target")}, "cases": {}, "comparisons": {}, "brier": {}, "variant_gap": {}}
    for split in SPLITS:
        part = frame[frame["split"] == split].reset_index(drop=True)
        found = signals(part, chosen)
        report["cases"][split] = {}
        for name, signal in found.items():
            stats = evaluate.summarize(part, signal)
            stats.update(evaluate.case_bootstrap(part, signal, random))
            report["cases"][split][name] = stats
        compared = {name: found[name] for name in ("B1", "B3", "B4", "B5/original", "B5/masked", "B6/original", "B6/masked")}
        report["comparisons"][split] = evaluate.paired_case_comparisons(part, compared, random)
        rows = {name: brier_against_p0(part, probability, random) for name, probability in probabilities(part).items()}
        adjusted = evaluate.holm([row["p_bootstrap"] for row in rows.values()])
        for row, value in zip(rows.values(), adjusted):
            row["p_bootstrap_holm"] = value
        report["brier"][split] = rows
        report["variant_gap"][split] = {arm: variant_gap(part, arm) for arm in ("B0", "B5")}
    report["format_errors"] = format_errors()
    report["b6"] = b6_detail(frame)
    report["llm_run"] = json.loads((LLM_DIR / "summary.json").read_text())
    (out / "llm-compare.json").write_text(json.dumps(report, ensure_ascii=False, indent=1, default=float))
    plot_brier(report, out / "llm-brier.png")
    print(json.dumps({"cases": {split: len(frame[frame["split"] == split]) for split in SPLITS}}, ensure_ascii=False))


if __name__ == "__main__":
    main()
