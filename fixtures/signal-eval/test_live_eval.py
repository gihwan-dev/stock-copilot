"""rule-signal-export-v1 오프라인 실전 검증·비교기(live_eval.py) 단위 테스트."""

import datetime
import json
from pathlib import Path
import tempfile
import unittest

import live_eval


def make_outcome(status, stock=None, bench=None, excess=None, mae=None, unavailable_reason=None):
    if status == "resolved":
        return {
            "status": "resolved",
            "unavailable_reason": None,
            "entry_date": "2026-10-02",
            "exit_date": "2026-10-12",
            "entry_basis": "next_trading_day_open",
            "exit_kind": "matured",
            "stock_return": str(stock),
            "benchmark_return": str(bench),
            "excess_return": str(excess),
            "mae": str(mae),
        }
    return {
        "status": status,
        "unavailable_reason": unavailable_reason,
        "entry_date": None,
        "exit_date": None,
        "entry_basis": None,
        "exit_kind": None,
        "stock_return": None,
        "benchmark_return": None,
        "excess_return": None,
        "mae": None,
    }


def _stock_for_direction(signal_kind, bench, excess):
    if signal_kind.startswith("B"):
        return round(bench + excess, 6)
    return round(bench - excess, 6)


def make_entry(
    day_index,
    symbol="005930",
    market="kr",
    signal_kind="B1",
    response="executed",
    excess_5=0.02,
    excess_20=0.03,
    excess_60=0.04,
    volume_ratio="1.2",
    close_to_year_high="0.95",
    status_20="resolved",
    status_60="resolved",
):
    signal_day = (datetime.date(2026, 1, 2) + datetime.timedelta(days=day_index)).isoformat()
    return {
        "symbol": symbol,
        "market": market,
        "signal_kind": signal_kind,
        "rule_version": "0123456789abcdef",
        "signal_date": signal_day,
        "raised_at": f"{signal_day}T15:40:00+09:00",
        "evidence": {
            "buy_verdict": "met",
            "checks": [
                {"kind": "close_above_long_average", "outcome": "met", "shortfall": None},
                {"kind": "short_average_above_long", "outcome": "met", "shortfall": None},
                {"kind": "near_year_high", "outcome": "met", "shortfall": None},
                {"kind": "index_outperformance", "outcome": "met", "shortfall": None},
                {"kind": "squeeze_breakout", "outcome": "met", "shortfall": None},
                {"kind": "no_risk_disclosure", "outcome": "met", "shortfall": None},
            ],
            "volume": {"status": "normal", "shortfall": None},
            "stop_state": "holding",
            "measurements": {
                "close_to_ma60": "1.05",
                "ma20_to_ma60": "1.02",
                "close_to_year_high": close_to_year_high,
                "relative_strength_20d": "0.04",
                "close_to_prior_20d_high": "1.01",
                "volume_ratio_5_to_60": volume_ratio,
                "stop_to_close": "0.91",
            },
        },
        "response": response,
        "outcomes": {
            "5": make_outcome(
                "resolved",
                _stock_for_direction(signal_kind, 0.005, excess_5),
                0.005,
                excess_5,
                0.015,
            ),
            "20": (
                make_outcome(
                    "resolved",
                    _stock_for_direction(signal_kind, 0.01, excess_20),
                    0.01,
                    excess_20,
                    0.025,
                )
                if status_20 == "resolved"
                else make_outcome(status_20, unavailable_reason="missing_bars" if status_20 == "unavailable" else None)
            ),
            "60": (
                make_outcome(
                    "resolved",
                    _stock_for_direction(signal_kind, 0.015, excess_60),
                    0.015,
                    excess_60,
                    0.04,
                )
                if status_60 == "resolved"
                else make_outcome(status_60)
            ),
        },
    }


def make_bundle(entries):
    return {
        "schema_version": "rule-signal-export-v1",
        "generated_at": "2026-12-06T21:00:00+09:00",
        "entry_count": len(entries),
        "entries": entries,
    }


class LiveEvalValidationTests(unittest.TestCase):
    def test_valid_bundle_passes_and_sensitive_fields_are_rejected(self):
        bundle = make_bundle([make_entry(0)])
        live_eval.validate_export_bundle(bundle)

        for forbidden_key in ("amount", "quantity", "account_id", "proposal_id", "instrument_id"):
            tampered = make_bundle([make_entry(0)])
            tampered["entries"][0][forbidden_key] = "secret"
            with self.assertRaises(live_eval.ExportValidationError):
                live_eval.validate_export_bundle(tampered)

        nested_tampered = make_bundle([make_entry(0)])
        nested_tampered["entries"][0]["evidence"]["proposal_id"] = "p-1"
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(nested_tampered)

    def test_invalid_schema_version_or_entry_count_raises(self):
        bad_schema = make_bundle([make_entry(0)])
        bad_schema["schema_version"] = "rule-signal-export-v0"
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(bad_schema)

        bad_count = make_bundle([make_entry(0)])
        bad_count["entry_count"] = 2
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(bad_count)

    def test_strict_key_allowlist_rejects_unknown_keys_at_every_level(self):
        root_extra = make_bundle([make_entry(0)])
        root_extra["extra_meta"] = "unexpected"
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(root_extra)

        entry_extra = make_bundle([make_entry(0)])
        entry_extra["entries"][0]["user_note"] = "unexpected"
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(entry_extra)

        evidence_extra = make_bundle([make_entry(0)])
        evidence_extra["entries"][0]["evidence"]["extra_flag"] = "unexpected"
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(evidence_extra)

        outcome_extra = make_bundle([make_entry(0)])
        outcome_extra["entries"][0]["outcomes"]["5"]["debug_tag"] = "unexpected"
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(outcome_extra)

        horizon_extra = make_bundle([make_entry(0)])
        horizon_extra["entries"][0]["outcomes"]["10"] = make_outcome("pending")
        with self.assertRaises(live_eval.ExportValidationError):
            live_eval.validate_export_bundle(horizon_extra)

    def test_directional_excess_return_consistency_for_buy_and_sell(self):
        buy_entry = make_entry(0, signal_kind="B1")
        buy_entry["outcomes"]["5"] = make_outcome("resolved", 0.04, 0.01, 0.03, 0.01)
        live_eval.validate_export_bundle(make_bundle([buy_entry]))

        sell_entry = make_entry(1, symbol="AAPL", market="us", signal_kind="S2")
        sell_entry["outcomes"]["5"] = make_outcome("resolved", -0.04, 0.01, 0.05, 0.02)
        live_eval.validate_export_bundle(make_bundle([sell_entry]))

        bad_buy = make_entry(0, signal_kind="B1")
        bad_buy["outcomes"]["5"] = make_outcome("resolved", 0.04, 0.01, -0.03, 0.01)
        with self.assertRaises(ValueError):
            live_eval.validate_export_bundle(make_bundle([bad_buy]))

        bad_sell_negated_stock = make_entry(1, symbol="AAPL", market="us", signal_kind="S2")
        bad_sell_negated_stock["outcomes"]["5"] = make_outcome("resolved", 0.04, 0.01, 0.05, 0.02)
        with self.assertRaises(ValueError):
            live_eval.validate_export_bundle(make_bundle([bad_sell_negated_stock]))

    def test_candidate_spec_bounds_reject_bool_nan_inf_and_non_numeric(self):
        entries = [make_entry(0)]
        invalid_bounds = (True, False, float("nan"), float("inf"), float("-inf"), "2.0")
        for bad_bound in invalid_bounds:
            with self.assertRaises(ValueError):
                live_eval.filter_entries_by_candidate_spec(
                    entries,
                    {"min_measurements": {"volume_ratio_5_to_60": bad_bound}},
                )
            with self.assertRaises(ValueError):
                live_eval.filter_entries_by_candidate_spec(
                    [],
                    {"max_measurements": {"volume_ratio_5_to_60": bad_bound}},
                )
        with self.assertRaises(ValueError):
            live_eval.filter_entries_by_candidate_spec(entries, {"min_met_conditions": True})
        with self.assertRaises(ValueError):
            live_eval.filter_entries_by_candidate_spec(entries, {"unknown_option": 1})


class LiveEvalSummaryAndPromotionTests(unittest.TestCase):
    def test_summary_aggregates_by_rule_horizon_and_response_with_block_bootstrap(self):
        entries = []
        responses = ("executed", "skipped", "unanswered")
        for idx in range(36):
            entries.append(
                make_entry(
                    idx,
                    signal_kind="B1",
                    response=responses[idx % 3],
                    excess_5=0.015 + (idx % 3) * 0.005,
                    status_20="pending" if idx >= 30 else "resolved",
                    status_60="unavailable" if idx >= 33 else "resolved",
                )
            )
        entries.append(make_entry(40, symbol="AAPL", market="us", signal_kind="S2", response="executed"))

        report = live_eval.summarize_live_export(make_bundle(entries), replicates=200, seed=42)
        b1_5 = report["rules"]["B1"]["horizons"]["5"]["all"]
        self.assertEqual(b1_5["total_signals"], 36)
        self.assertEqual(b1_5["resolved"], 36)
        self.assertEqual(b1_5["pending"], 0)
        self.assertAlmostEqual(b1_5["mean_excess_return"], 0.02, places=6)
        self.assertIsNotNone(b1_5["excess_return_ci_95"])
        self.assertGreater(b1_5["excess_return_ci_95"][0], 0.0)
        self.assertLessEqual(b1_5["excess_return_ci_95"][0], b1_5["excess_return_ci_95"][1])

        b1_20 = report["rules"]["B1"]["horizons"]["20"]["all"]
        self.assertEqual(b1_20["resolved"], 30)
        self.assertEqual(b1_20["pending"], 6)

        b1_60 = report["rules"]["B1"]["horizons"]["60"]["all"]
        self.assertEqual(b1_60["resolved"], 33)
        self.assertEqual(b1_60["unavailable"], 3)

        by_resp = report["rules"]["B1"]["horizons"]["5"]["by_response"]
        self.assertEqual(by_resp["executed"]["resolved"], 12)
        self.assertEqual(by_resp["skipped"]["resolved"], 12)
        self.assertEqual(by_resp["unanswered"]["resolved"], 12)

        s2_5 = report["rules"]["S2"]["horizons"]["5"]["all"]
        self.assertEqual(s2_5["resolved"], 1)

    def test_promotion_verdicts_promote_hold_and_insufficient_sample(self):
        base_entries = []
        for idx in range(40):
            noisy = idx < 10
            base_entries.append(
                make_entry(
                    idx,
                    signal_kind="B1",
                    excess_20=-0.04 if noisy else 0.03,
                    volume_ratio="2.8" if noisy else "1.1",
                )
            )
        baseline_bundle = make_bundle(base_entries)

        tight_spec = {
            "name": "tight-volume-filter",
            "max_measurements": {"volume_ratio_5_to_60": 2.0},
        }
        filtered = live_eval.filter_entries_by_candidate_spec(baseline_bundle["entries"], tight_spec)
        self.assertEqual(len(filtered), 30)
        cand_bundle = make_bundle(filtered)
        compared = live_eval.compare_rules(
            baseline_bundle, cand_bundle, candidate_label="tight-volume-filter", replicates=200, seed=7
        )
        self.assertEqual(compared["comparison"]["B1"]["20"]["verdict"], "promote")
        self.assertGreater(compared["comparison"]["B1"]["20"]["delta_excess_return"], 0.0)

        worse_entries = [make_entry(idx, signal_kind="B1", excess_20=-0.02) for idx in range(35)]
        hold_cmp = live_eval.compare_rules(
            baseline_bundle, make_bundle(worse_entries), candidate_label="worse-rule", replicates=200, seed=7
        )
        self.assertEqual(hold_cmp["comparison"]["B1"]["20"]["verdict"], "hold")

        small_entries = [make_entry(idx, signal_kind="B1", excess_20=0.05) for idx in range(12)]
        insuff_cmp = live_eval.compare_rules(
            baseline_bundle, make_bundle(small_entries), candidate_label="small-sample", replicates=200, seed=7
        )
        self.assertEqual(insuff_cmp["comparison"]["B1"]["20"]["verdict"], "insufficient_sample")

        single_day_entries = [
            make_entry(0, symbol=f"00{idx:04d}", signal_kind="B1", excess_20=0.05)
            for idx in range(35)
        ]
        single_day_cmp = live_eval.compare_rules(
            baseline_bundle,
            make_bundle(single_day_entries),
            candidate_label="single-day-cluster",
            replicates=200,
            seed=7,
        )
        self.assertEqual(single_day_cmp["comparison"]["B1"]["20"]["candidate"]["unique_days"], 1)
        self.assertEqual(single_day_cmp["comparison"]["B1"]["20"]["verdict"], "insufficient_sample")

        four_day_entries = [
            make_entry(idx % 4, symbol=f"01{idx:04d}", signal_kind="B1", excess_20=0.05)
            for idx in range(32)
        ]
        four_day_cmp = live_eval.compare_rules(
            baseline_bundle,
            make_bundle(four_day_entries),
            candidate_label="four-day-cluster",
            replicates=200,
            seed=7,
        )
        self.assertEqual(four_day_cmp["comparison"]["B1"]["20"]["candidate"]["unique_days"], 4)
        self.assertEqual(four_day_cmp["comparison"]["B1"]["20"]["verdict"], "insufficient_sample")

        five_day_entries = [
            make_entry(idx % 5, symbol=f"02{idx:04d}", signal_kind="B1", excess_20=0.05)
            for idx in range(30)
        ]
        five_day_cmp = live_eval.compare_rules(
            baseline_bundle,
            make_bundle(five_day_entries),
            candidate_label="five-day-cluster",
            replicates=200,
            seed=7,
        )
        self.assertEqual(five_day_cmp["comparison"]["B1"]["20"]["candidate"]["unique_days"], 5)
        self.assertEqual(five_day_cmp["comparison"]["B1"]["20"]["verdict"], "promote")

    def test_cli_writes_json_and_markdown_reports(self):
        entries = [make_entry(idx, excess_20=0.03, volume_ratio="1.1") for idx in range(32)]
        entries.extend([make_entry(40 + idx, excess_20=-0.05, volume_ratio="2.9") for idx in range(5)])
        bundle = make_bundle(entries)
        spec = {"name": "vol-cap-2", "max_measurements": {"volume_ratio_5_to_60": 2.0}}

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            export_file = root / "rule-signals-latest.json"
            spec_file = root / "candidate.json"
            out_json = root / "report.json"
            out_md = root / "report.md"
            export_file.write_text(json.dumps(bundle), encoding="utf-8")
            spec_file.write_text(json.dumps(spec), encoding="utf-8")

            exit_code = live_eval.main(
                [
                    "--export",
                    str(export_file),
                    "--candidate-spec",
                    str(spec_file),
                    "--out-json",
                    str(out_json),
                    "--out-md",
                    str(out_md),
                    "--bootstrap",
                    "150",
                ]
            )
            self.assertEqual(exit_code, 0)
            saved_json = json.loads(out_json.read_text(encoding="utf-8"))
            self.assertEqual(saved_json["comparison"]["B1"]["20"]["verdict"], "promote")
            saved_md = out_md.read_text(encoding="utf-8")
            self.assertIn("# 실전 규칙 신호 성과 평가 보고서", saved_md)
            self.assertIn("`promote`", saved_md)
            self.assertIn("vol-cap-2", saved_md)


if __name__ == "__main__":
    unittest.main()
