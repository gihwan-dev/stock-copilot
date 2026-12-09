"""앱이 내보낸 rule-signal-export-v1 실전 규칙 신호 성과를 검증·비교하고 승격 여부를 판정한다."""

import argparse
from collections import defaultdict
import datetime
import json
import math
from pathlib import Path
import random
import re

SCHEMA_VERSION = "rule-signal-export-v1"
HORIZONS = ("5", "20", "60")
SIGNAL_KINDS = ("B1", "S2")
MARKETS = ("kr", "us")
RESPONSES = ("executed", "skipped", "unanswered")
OUTCOME_STATUSES = ("resolved", "pending", "unavailable")
BLOCK_LENGTH = 8
BLOCK_BOOTSTRAP = 500
SEED = 20261202
PROMOTE_MIN_SAMPLES = 30
HEX16_RE = re.compile(r"^[0-9a-f]{16}$")
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

FORBIDDEN_KEYS = frozenset(
    {
        "amount",
        "quantity",
        "account",
        "account_id",
        "account_number",
        "proposal_id",
        "instrument_id",
        "snapshot_id",
        "occurrence_id",
        "cash",
        "balance",
        "weight",
        "order_id",
        "client_order_id",
    }
)


class ExportValidationError(ValueError):
    """rule-signal-export-v1 스키마 또는 민감 정보 격리 위반."""


def _scan_forbidden_keys(node, path="root"):
    if isinstance(node, dict):
        for key, value in node.items():
            lowered = str(key).lower()
            if lowered in FORBIDDEN_KEYS:
                raise ExportValidationError(f"forbidden sensitive field at {path}.{key}")
            _scan_forbidden_keys(value, f"{path}.{key}")
    elif isinstance(node, list):
        for index, item in enumerate(node):
            _scan_forbidden_keys(item, f"{path}[{index}]")


def _parse_optional_float(value, field_name):
    if value is None:
        return None
    if isinstance(value, bool):
        raise ExportValidationError(f"boolean is not numeric for {field_name}")
    try:
        parsed = float(value)
    except (TypeError, ValueError) as exc:
        raise ExportValidationError(f"invalid numeric value for {field_name}: {value!r}") from exc
    if not math.isfinite(parsed):
        raise ExportValidationError(f"non-finite numeric value for {field_name}: {value!r}")
    return parsed


def validate_export_bundle(payload):
    if not isinstance(payload, dict):
        raise ExportValidationError("export payload must be a JSON object")
    _scan_forbidden_keys(payload)
    if payload.get("schema_version") != SCHEMA_VERSION:
        raise ExportValidationError(
            f"unsupported schema_version: {payload.get('schema_version')!r}"
        )
    if not isinstance(payload.get("generated_at"), str) or not payload["generated_at"]:
        raise ExportValidationError("generated_at must be a non-empty ISO-8601 string")
    entries = payload.get("entries")
    if not isinstance(entries, list):
        raise ExportValidationError("entries must be a list")
    entry_count = payload.get("entry_count")
    if isinstance(entry_count, bool) or not isinstance(entry_count, int) or entry_count != len(entries):
        raise ExportValidationError("entry_count must match len(entries)")

    for idx, entry in enumerate(entries):
        prefix = f"entries[{idx}]"
        if not isinstance(entry, dict):
            raise ExportValidationError(f"{prefix} must be an object")
        if not isinstance(entry.get("symbol"), str) or not entry["symbol"]:
            raise ExportValidationError(f"{prefix}.symbol must be a non-empty string")
        if entry.get("market") not in MARKETS:
            raise ExportValidationError(f"{prefix}.market invalid: {entry.get('market')!r}")
        if entry.get("signal_kind") not in SIGNAL_KINDS:
            raise ExportValidationError(
                f"{prefix}.signal_kind invalid: {entry.get('signal_kind')!r}"
            )
        rule_version = entry.get("rule_version")
        if not isinstance(rule_version, str) or not HEX16_RE.match(rule_version):
            raise ExportValidationError(f"{prefix}.rule_version must be 16 lowercase hex chars")
        signal_date = entry.get("signal_date")
        if not isinstance(signal_date, str) or not DATE_RE.match(signal_date):
            raise ExportValidationError(f"{prefix}.signal_date must be YYYY-MM-DD")
        if not isinstance(entry.get("raised_at"), str) or not entry["raised_at"]:
            raise ExportValidationError(f"{prefix}.raised_at must be a non-empty string")
        if entry.get("response") not in RESPONSES:
            raise ExportValidationError(f"{prefix}.response invalid: {entry.get('response')!r}")
        evidence = entry.get("evidence")
        if not isinstance(evidence, dict) or not isinstance(evidence.get("measurements"), dict):
            raise ExportValidationError(f"{prefix}.evidence must include measurements object")
        for key, raw in evidence["measurements"].items():
            _parse_optional_float(raw, f"{prefix}.evidence.measurements.{key}")
        outcomes = entry.get("outcomes")
        if not isinstance(outcomes, dict):
            raise ExportValidationError(f"{prefix}.outcomes must be an object")
        for horizon in HORIZONS:
            outcome = outcomes.get(horizon)
            if not isinstance(outcome, dict):
                raise ExportValidationError(f"{prefix}.outcomes.{horizon} missing")
            status = outcome.get("status")
            if status not in OUTCOME_STATUSES:
                raise ExportValidationError(
                    f"{prefix}.outcomes.{horizon}.status invalid: {status!r}"
                )
            if status == "resolved":
                for metric in ("stock_return", "benchmark_return", "excess_return", "mae"):
                    parsed = _parse_optional_float(
                        outcome.get(metric), f"{prefix}.outcomes.{horizon}.{metric}"
                    )
                    if parsed is None:
                        raise ExportValidationError(
                            f"{prefix}.outcomes.{horizon}.{metric} required when resolved"
                        )
    return payload


def load_export(path):
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    return validate_export_bundle(data)


def _percentile(sorted_values, q):
    if not sorted_values:
        return None
    if len(sorted_values) == 1:
        return float(sorted_values[0])
    pos = (len(sorted_values) - 1) * (q / 100.0)
    low = math.floor(pos)
    high = math.ceil(pos)
    if low == high:
        return float(sorted_values[low])
    weight = pos - low
    return float(sorted_values[low] * (1.0 - weight) + sorted_values[high] * weight)


def moving_block_indices(num_days, rng, block_length=BLOCK_LENGTH):
    if num_days <= 0:
        return []
    length = min(max(1, int(block_length)), num_days)
    blocks_needed = -(-num_days // length)
    max_start = num_days - length
    picked = []
    for _ in range(blocks_needed):
        start = rng.randint(0, max_start)
        picked.extend(range(start, start + length))
    return picked[:num_days]


def date_clustered_block_bootstrap(
    dated_values,
    replicates=BLOCK_BOOTSTRAP,
    block_length=BLOCK_LENGTH,
    seed=SEED,
):
    if not dated_values:
        return None
    by_day = defaultdict(list)
    for signal_date, value in dated_values:
        by_day[signal_date].append(float(value))
    ordered_days = sorted(by_day.keys())
    daily_totals = [(len(by_day[day]), sum(by_day[day])) for day in ordered_days]
    num_days = len(daily_totals)
    rng = random.Random(seed)
    means = []
    for _ in range(replicates):
        indices = moving_block_indices(num_days, rng, block_length=block_length)
        total_count = 0
        total_value = 0.0
        for idx in indices:
            day_count, day_sum = daily_totals[idx]
            total_count += day_count
            total_value += day_sum
        if total_count > 0:
            means.append(total_value / total_count)
    if not means:
        return None
    means.sort()
    return [
        round(_percentile(means, 2.5), 6),
        round(_percentile(means, 97.5), 6),
    ]


def _summarize_entries_for_horizon(
    entries,
    horizon,
    replicates=BLOCK_BOOTSTRAP,
    block_length=BLOCK_LENGTH,
    seed=SEED,
):
    resolved_rows = []
    pending = 0
    unavailable = 0
    for entry in entries:
        outcome = entry["outcomes"][horizon]
        status = outcome["status"]
        if status == "resolved":
            resolved_rows.append(
                (
                    entry["signal_date"],
                    float(outcome["stock_return"]),
                    float(outcome["benchmark_return"]),
                    float(outcome["excess_return"]),
                    float(outcome["mae"]),
                )
            )
        elif status == "pending":
            pending += 1
        else:
            unavailable += 1

    resolved = len(resolved_rows)
    if resolved == 0:
        return {
            "total_signals": len(entries),
            "resolved": 0,
            "pending": pending,
            "unavailable": unavailable,
            "unique_days": 0,
            "mean_stock_return": None,
            "mean_benchmark_return": None,
            "mean_excess_return": None,
            "mean_mae": None,
            "excess_return_ci_95": None,
        }

    unique_days = len({row[0] for row in resolved_rows})
    mean_stock = sum(row[1] for row in resolved_rows) / resolved
    mean_bench = sum(row[2] for row in resolved_rows) / resolved
    mean_excess = sum(row[3] for row in resolved_rows) / resolved
    mean_mae = sum(row[4] for row in resolved_rows) / resolved
    ci_95 = date_clustered_block_bootstrap(
        [(row[0], row[3]) for row in resolved_rows],
        replicates=replicates,
        block_length=block_length,
        seed=seed,
    )
    return {
        "total_signals": len(entries),
        "resolved": resolved,
        "pending": pending,
        "unavailable": unavailable,
        "unique_days": unique_days,
        "mean_stock_return": round(mean_stock, 6),
        "mean_benchmark_return": round(mean_bench, 6),
        "mean_excess_return": round(mean_excess, 6),
        "mean_mae": round(mean_mae, 6),
        "excess_return_ci_95": ci_95,
    }


def summarize_live_export(
    bundle,
    replicates=BLOCK_BOOTSTRAP,
    block_length=BLOCK_LENGTH,
    seed=SEED,
):
    validate_export_bundle(bundle)
    entries = bundle["entries"]
    rules = {}
    for kind in SIGNAL_KINDS:
        kind_entries = [entry for entry in entries if entry["signal_kind"] == kind]
        horizons = {}
        for horizon in HORIZONS:
            overall = _summarize_entries_for_horizon(
                kind_entries,
                horizon,
                replicates=replicates,
                block_length=block_length,
                seed=seed,
            )
            by_response = {}
            for response in RESPONSES:
                resp_entries = [entry for entry in kind_entries if entry["response"] == response]
                by_response[response] = _summarize_entries_for_horizon(
                    resp_entries,
                    horizon,
                    replicates=replicates,
                    block_length=block_length,
                    seed=seed,
                )
            horizons[horizon] = {
                "all": overall,
                "by_response": by_response,
            }
        rules[kind] = {
            "total_signals": len(kind_entries),
            "horizons": horizons,
        }
    return {
        "schema_version": bundle["schema_version"],
        "generated_at": bundle["generated_at"],
        "entry_count": bundle["entry_count"],
        "rules": rules,
    }


def filter_entries_by_candidate_spec(entries, spec):
    if not isinstance(spec, dict):
        raise ValueError("candidate spec must be a JSON object")
    markets = set(spec["markets"]) if "markets" in spec else None
    signal_kinds = set(spec["signal_kinds"]) if "signal_kinds" in spec else None
    rule_versions = set(spec["rule_versions"]) if "rule_versions" in spec else None
    min_met = spec.get("min_met_conditions")
    require_volume_normal = spec.get("require_volume_normal")
    min_thresholds = spec.get("min_measurements", {})
    max_thresholds = spec.get("max_measurements", {})

    kept = []
    for entry in entries:
        if markets is not None and entry["market"] not in markets:
            continue
        if signal_kinds is not None and entry["signal_kind"] not in signal_kinds:
            continue
        if rule_versions is not None and entry["rule_version"] not in rule_versions:
            continue
        evidence = entry["evidence"]
        if min_met is not None:
            met_count = sum(
                1 for check in evidence.get("checks", []) if check.get("outcome") == "met"
            )
            if met_count < int(min_met):
                continue
        if require_volume_normal is True:
            volume_info = evidence.get("volume", {})
            if volume_info.get("status") != "normal":
                continue
        measurements = evidence.get("measurements", {})
        passed = True
        for key, bound in min_thresholds.items():
            raw = measurements.get(key)
            val = _parse_optional_float(raw, f"measurements.{key}")
            if val is None or val < float(bound):
                passed = False
                break
        if not passed:
            continue
        for key, bound in max_thresholds.items():
            raw = measurements.get(key)
            val = _parse_optional_float(raw, f"measurements.{key}")
            if val is None or val > float(bound):
                passed = False
                break
        if passed:
            kept.append(entry)
    return kept


def judge_promotion(baseline_summary, candidate_summary, min_samples=PROMOTE_MIN_SAMPLES):
    resolved = candidate_summary["resolved"]
    if resolved < min_samples:
        return {
            "decision": "insufficient_sample",
            "reason": f"resolved_samples ({resolved}) < minimum ({min_samples})",
        }
    ci = candidate_summary["excess_return_ci_95"]
    cand_excess = candidate_summary["mean_excess_return"]
    base_excess = baseline_summary["mean_excess_return"]
    if ci is None or cand_excess is None:
        return {
            "decision": "insufficient_sample",
            "reason": "missing_excess_return_or_ci",
        }
    ci_low = ci[0]
    improved = True if base_excess is None else cand_excess > base_excess
    if ci_low >= 0.0 and improved:
        return {
            "decision": "promote",
            "reason": (
                f"resolved={resolved} >= {min_samples}, "
                f"ci_low={ci_low:.6f} >= 0, improved={improved}"
            ),
        }
    reasons = []
    if ci_low < 0.0:
        reasons.append(f"ci_low={ci_low:.6f} < 0")
    if not improved:
        reasons.append(f"candidate_excess={cand_excess:.6f} <= baseline_excess={base_excess:.6f}")
    return {
        "decision": "hold",
        "reason": "; ".join(reasons),
    }


def compare_rules(
    baseline_bundle,
    candidate_bundle,
    candidate_label="candidate",
    replicates=BLOCK_BOOTSTRAP,
    block_length=BLOCK_LENGTH,
    seed=SEED,
    min_samples=PROMOTE_MIN_SAMPLES,
):
    baseline_report = summarize_live_export(
        baseline_bundle,
        replicates=replicates,
        block_length=block_length,
        seed=seed,
    )
    candidate_report = summarize_live_export(
        candidate_bundle,
        replicates=replicates,
        block_length=block_length,
        seed=seed,
    )
    comparisons = {}
    for kind in SIGNAL_KINDS:
        kind_cmp = {}
        for horizon in HORIZONS:
            base = baseline_report["rules"][kind]["horizons"][horizon]["all"]
            cand = candidate_report["rules"][kind]["horizons"][horizon]["all"]
            delta_excess = (
                round(cand["mean_excess_return"] - base["mean_excess_return"], 6)
                if cand["mean_excess_return"] is not None
                and base["mean_excess_return"] is not None
                else None
            )
            delta_mae = (
                round(cand["mean_mae"] - base["mean_mae"], 6)
                if cand["mean_mae"] is not None and base["mean_mae"] is not None
                else None
            )
            verdict = judge_promotion(base, cand, min_samples=min_samples)
            kind_cmp[horizon] = {
                "baseline": base,
                "candidate": cand,
                "delta_excess_return": delta_excess,
                "delta_mae": delta_mae,
                "verdict": verdict["decision"],
                "verdict_reason": verdict["reason"],
            }
        comparisons[kind] = kind_cmp

    return {
        "schema_version": SCHEMA_VERSION,
        "evaluated_at": datetime.datetime.now(datetime.timezone.utc).strftime(
            "%Y-%m-%dT%H:%M:%SZ"
        ),
        "candidate_label": candidate_label,
        "promotion_min_samples": min_samples,
        "bootstrap": {
            "method": "date_clustered_moving_block",
            "block_length": block_length,
            "replicates": replicates,
            "seed": seed,
        },
        "baseline": baseline_report,
        "candidate": candidate_report,
        "comparison": comparisons,
    }


def _fmt_pct(value):
    if value is None:
        return "-"
    return f"{value * 100.0:+.2f}%"


def _fmt_ci(ci):
    if ci is None:
        return "-"
    return f"[{ci[0] * 100.0:+.2f}%, {ci[1] * 100.0:+.2f}%]"


def render_markdown(report):
    lines = [
        "# 실전 규칙 신호 성과 평가 보고서",
        "",
        f"- 스키마: `{report['schema_version']}`",
        f"- 기준 번들 시각: `{report['baseline']['generated_at']}` (총 {report['baseline']['entry_count']}건)",
        f"- 부트스트랩: 날짜 클러스터 이동 블록 (블록={report['bootstrap']['block_length']}, 반복={report['bootstrap']['replicates']}, 시드={report['bootstrap']['seed']})",
        f"- 승격 기준: 판정 표본 >= {report['promotion_min_samples']}건 & 95% CI 하한 >= 0 & 현행 대비 초과수익률 개선",
        "",
        "## 현행 규칙 성과 요약 (규칙별 · 기간별)",
        "",
        "| 규칙 | 기간 | 신호 | 판정 | 대기 | 불가 | 종목 평균 | 벤치마크 | 초과수익률 | MAE | 95% CI |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|",
    ]
    for kind in SIGNAL_KINDS:
        for horizon in HORIZONS:
            s = report["baseline"]["rules"][kind]["horizons"][horizon]["all"]
            lines.append(
                f"| {kind} | {horizon}거래일 | {s['total_signals']} | {s['resolved']} | "
                f"{s['pending']} | {s['unavailable']} | {_fmt_pct(s['mean_stock_return'])} | "
                f"{_fmt_pct(s['mean_benchmark_return'])} | {_fmt_pct(s['mean_excess_return'])} | "
                f"{_fmt_pct(s['mean_mae'])} | {_fmt_ci(s['excess_return_ci_95'])} |"
            )

    lines.extend(
        [
            "",
            "## 사용자 반응별 요약",
            "",
            "| 규칙 | 기간 | 반응 | 판정 | 초과수익률 | MAE | 95% CI |",
            "|---|---|---|---:|---:|---:|---|",
        ]
    )
    for kind in SIGNAL_KINDS:
        for horizon in HORIZONS:
            by_resp = report["baseline"]["rules"][kind]["horizons"][horizon]["by_response"]
            for resp in RESPONSES:
                s = by_resp[resp]
                lines.append(
                    f"| {kind} | {horizon}거래일 | {resp} | {s['resolved']} | "
                    f"{_fmt_pct(s['mean_excess_return'])} | {_fmt_pct(s['mean_mae'])} | "
                    f"{_fmt_ci(s['excess_return_ci_95'])} |"
                )

    lines.extend(
        [
            "",
            f"## 전후 비교 및 승격 판정 (`{report['candidate_label']}`)",
            "",
            "| 규칙 | 기간 | 현행 표본 | 후보 표본 | 현행 초과수익 | 후보 초과수익 | 변화폭 | 후보 95% CI | 판정 |",
            "|---|---|---:|---:|---:|---:|---:|---|---|",
        ]
    )
    for kind in SIGNAL_KINDS:
        for horizon in HORIZONS:
            c = report["comparison"][kind][horizon]
            base = c["baseline"]
            cand = c["candidate"]
            lines.append(
                f"| {kind} | {horizon}거래일 | {base['resolved']} | {cand['resolved']} | "
                f"{_fmt_pct(base['mean_excess_return'])} | {_fmt_pct(cand['mean_excess_return'])} | "
                f"{_fmt_pct(c['delta_excess_return'])} | {_fmt_ci(cand['excess_return_ci_95'])} | "
                f"`{c['verdict']}` |"
            )
    lines.append("")
    return "\n".join(lines)


def build_report(
    export_path,
    candidate_spec_path=None,
    candidate_export_path=None,
    replicates=BLOCK_BOOTSTRAP,
    block_length=BLOCK_LENGTH,
    seed=SEED,
    min_samples=PROMOTE_MIN_SAMPLES,
):
    baseline_bundle = load_export(export_path)
    if candidate_spec_path and candidate_export_path:
        raise ValueError("specify at most one of --candidate-spec or --candidate-export")
    if candidate_export_path:
        candidate_bundle = load_export(candidate_export_path)
        label = Path(candidate_export_path).name
    elif candidate_spec_path:
        spec = json.loads(Path(candidate_spec_path).read_text(encoding="utf-8"))
        filtered = filter_entries_by_candidate_spec(baseline_bundle["entries"], spec)
        candidate_bundle = {
            "schema_version": baseline_bundle["schema_version"],
            "generated_at": baseline_bundle["generated_at"],
            "entry_count": len(filtered),
            "entries": filtered,
        }
        label = spec.get("name") or Path(candidate_spec_path).name
    else:
        candidate_bundle = baseline_bundle
        label = "baseline-self-check"

    return compare_rules(
        baseline_bundle,
        candidate_bundle,
        candidate_label=label,
        replicates=replicates,
        block_length=block_length,
        seed=seed,
        min_samples=min_samples,
    )


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Evaluate exported rule-signal-export-v1 live outcomes and judge rule promotion."
    )
    parser.add_argument("--export", required=True, help="Path to rule-signal-export-v1 JSON file")
    parser.add_argument("--candidate-spec", help="Optional JSON file with candidate threshold/filter spec")
    parser.add_argument("--candidate-export", help="Optional candidate rule-signal-export-v1 JSON file")
    parser.add_argument("--out-json", help="Write JSON report to this path")
    parser.add_argument("--out-md", help="Write Markdown report to this path")
    parser.add_argument("--bootstrap", type=int, default=BLOCK_BOOTSTRAP)
    parser.add_argument("--block-length", type=int, default=BLOCK_LENGTH)
    parser.add_argument("--seed", type=int, default=SEED)
    parser.add_argument("--min-samples", type=int, default=PROMOTE_MIN_SAMPLES)
    args = parser.parse_args(argv)

    report = build_report(
        args.export,
        candidate_spec_path=args.candidate_spec,
        candidate_export_path=args.candidate_export,
        replicates=args.bootstrap,
        block_length=args.block_length,
        seed=args.seed,
        min_samples=args.min_samples,
    )
    markdown = render_markdown(report)
    if args.out_json:
        Path(args.out_json).write_text(
            json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
    if args.out_md:
        Path(args.out_md).write_text(markdown, encoding="utf-8")
    if not args.out_json and not args.out_md:
        print(markdown)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
