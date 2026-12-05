"""DART 공시 조건의 시점 규칙·앱 등급표 일치·정정 처리·매도 재현을 합성 자료로 고정하는 시험."""

import re
import unittest

import numpy as np
import pandas as pd

import common
import dart_eval
import disclosures
import methods
import panel
import test_methods

CALENDAR = pd.bdate_range("2021-01-04", periods=80)


def raw(rows):
    return pd.DataFrame(
        [
            {
                "corp_code": "00000001",
                "corp_name": corp,
                "report_nm": report,
                "rcept_no": f"{date}{index:06d}",
                "rcept_dt": date,
                "rm": "",
                "eval_code": "000010",
            }
            for index, (corp, report, date) in enumerate(rows)
        ]
    )


def flags_at(classified, days, timing):
    points = pd.DataFrame({"code": ["000010"] * len(days), "date": pd.to_datetime(days)})
    return disclosures.risky_flags(points, disclosures.events(classified, "risk"), CALENDAR, timing).tolist()


class DisclosureRules(unittest.TestCase):
    def test_urgent_words_match_domain_grade_table(self):
        source = (common.ROOT / "crates" / "domain" / "src" / "ai_wake.rs").read_text()
        found = re.search(r'let urgent = "([^"]+)";', source)
        self.assertIsNotNone(found)
        self.assertEqual(found.group(1), disclosures.URGENT_WORDS)

    def test_title_includes_corp_name_like_the_app(self):
        classified = disclosures.classify(raw([("회생테크", "주주총회소집결의", "20210105")]))
        self.assertTrue(classified["urgent"].iloc[0])
        self.assertEqual(classified["title"].iloc[0], "회생테크 - 주주총회소집결의")

    def test_strict_timing_uses_disclosure_from_next_trading_day(self):
        classified = disclosures.classify(raw([("가", "관리종목지정", "20210108")]))
        self.assertEqual(flags_at(classified, ["2021-01-08", "2021-01-11"], disclosures.STRICT), [False, True])
        self.assertEqual(flags_at(classified, ["2021-01-07", "2021-01-08"], disclosures.SAME_DAY), [False, True])

    def test_weekend_filing_is_known_on_next_trading_day(self):
        classified = disclosures.classify(raw([("가", "횡령ㆍ배임혐의발생", "20210109")]))
        self.assertEqual(flags_at(classified, ["2021-01-08", "2021-01-11"], disclosures.STRICT), [False, True])
        self.assertEqual(flags_at(classified, ["2021-01-08", "2021-01-11"], disclosures.SAME_DAY), [False, True])

    def test_risk_window_is_thirty_calendar_days(self):
        classified = disclosures.classify(raw([("가", "불성실공시법인지정", "20210105")]))
        self.assertEqual(flags_at(classified, ["2021-02-04", "2021-02-05"], disclosures.STRICT), [True, False])

    def test_amendment_does_not_move_original_disclosure(self):
        classified = disclosures.classify(
            raw([("가", "관리종목지정", "20210105"), ("가", "[기재정정] 관리종목지정", "20210201")])
        )
        self.assertEqual(classified["superseding_amendment"].tolist(), [False, True])
        self.assertEqual(flags_at(classified, ["2021-02-05", "2021-02-08"], disclosures.STRICT), [False, False])

    def test_amendment_without_original_counts_from_its_own_date(self):
        classified = disclosures.classify(raw([("가", "[기재정정]주요사항보고서(부도발생)", "20210201")]))
        self.assertEqual(flags_at(classified, ["2021-02-01", "2021-02-02"], disclosures.STRICT), [False, True])

    def test_later_disclosures_do_not_change_earlier_flags(self):
        early = raw([("가", "관리종목지정", "20210105")])
        late = raw([("가", "관리종목지정", "20210105"), ("가", "상장폐지사유발생", "20210215"), ("가", "투자경고종목지정", "20210301")])
        days = [str(day.date()) for day in CALENDAR[:30]]
        self.assertEqual(
            flags_at(disclosures.classify(early), days, disclosures.STRICT),
            flags_at(disclosures.classify(late), days, disclosures.STRICT),
        )

    def test_leak_audit_finds_no_violation_on_constructed_flags(self):
        classified = disclosures.classify(raw([("가", "관리종목지정", "20210105"), ("가", "감사의견거절", "20210301")]))
        points = pd.DataFrame({"code": ["000010"] * len(CALENDAR), "date": CALENDAR})
        risk = disclosures.events(classified, "risk")
        flags = disclosures.risky_flags(points, risk, CALENDAR, disclosures.STRICT)
        audit = disclosures.leak_audit(points, risk, CALENDAR, disclosures.STRICT, flags, ["2021-02-15", "2021-03-15"])
        self.assertEqual(audit["violations"], 0)
        self.assertTrue(all(row["mismatch"] == 0 for row in audit["cutoffs"]))

    def test_earnings_definition(self):
        classified = disclosures.classify(
            raw(
                [
                    ("가", "연결재무제표기준영업(잠정)실적(공정공시)", "20210105"),
                    ("가", "분기보고서 (2021.03)", "20210514"),
                    ("가", "[기재정정]사업보고서 (2020.12)", "20210520"),
                    ("가", "매출액또는손익구조30%(대규모법인은15%)이상변동", "20210210"),
                    ("가", "주주총회소집결의", "20210210"),
                ]
            )
        )
        self.assertEqual(classified["earnings"].tolist(), [True, True, False, True, False])


class SellReplay(unittest.TestCase):
    def test_s2_replay_matches_existing_rule_without_forced_exit(self):
        market = test_methods.synthetic()
        trades = methods.Trades(market)
        for offset in range(250, 360, 7):
            day = market.calendar[offset]
            for code in test_methods.CODES:
                expected = trades.simulate(code, day, "S2", 0.2, 0.1, 0.001)
                self.assertEqual(dart_eval.simulate_s2(trades, code, day, 0.001, None), expected)

    def test_forced_exit_sells_at_that_open(self):
        market = test_methods.synthetic()
        trades = methods.Trades(market)
        day = market.calendar[300]
        result = dart_eval.simulate_s2(trades, test_methods.CODES[0], day, 0.0, 303)
        entry = market.open.iloc[301, 0]
        if result["reason"] == "disclosure":
            self.assertAlmostEqual(result["net"], market.open.iloc[303, 0] / entry - 1)
            self.assertEqual(result["days"], 3)
        else:
            self.assertLess(result["days"], 3)


class BuySignal(unittest.TestCase):
    def test_price_only_rank_variant_is_previous_b1(self):
        random = np.random.default_rng(3)
        n = 500
        table = pd.DataFrame({name: random.integers(0, 2, n).astype(float) for name in ("trend_close", "trend_ma", "near_high", "breakout", "mom_top")})
        table["no_risk_disclosure"] = 1.0
        table["relative"] = random.normal(0, 1, n)
        table["volume_ratio"] = random.uniform(0, 5, n)
        table["condition_count"] = table[list(methods.CONDITIONS)].sum(axis=1)
        table["risky_next_day"] = random.integers(0, 2, n).astype(bool)
        expected = methods.b1(table, 6, True).to_numpy()
        self.assertTrue((dart_eval.buy_signal(table, "rank") == expected).all())
        with_disclosure = dart_eval.buy_signal(table, "rank", disclosures.STRICT)
        self.assertTrue((with_disclosure == (expected & ~table["risky_next_day"].to_numpy())).all())


def rising_market():
    calendar = pd.bdate_range("2020-01-01", periods=test_methods.DAYS)
    steps = np.arange(test_methods.DAYS, dtype=float)[:, None] + np.zeros((1, len(test_methods.CODES)))
    close = pd.DataFrame(1000 * 1.01**steps, index=calendar, columns=test_methods.CODES)
    open_ = close.shift(1).fillna(close.iloc[0]) * 1.001
    frames = {
        "open": open_,
        "high": close * 1.002,
        "low": open_ * 0.999,
        "close": close,
        "volume": close * 0 + 5000.0,
        "foreign_rate": close * 0 + 10.0,
        "traded": close.notna(),
    }
    index = pd.DataFrame({"close": close.mean(axis=1)}, index=calendar)
    listing = pd.DataFrame({"market": "KOSPI", "status": "active", "name": test_methods.CODES}, index=test_methods.CODES)
    return panel.Market("KR", calendar, frames, listing, index)


class ReviewFollowUp(unittest.TestCase):
    def exit_for(self, report, filed, judged, lag):
        classified = disclosures.classify(raw([("가", report, filed)]))
        start = CALENDAR.get_loc(pd.Timestamp(judged)) + 1
        return start, disclosures.exit_position("000010", start, start + 20, disclosures.events(classified, "risk"), CALENDAR, lag)

    def test_filing_on_judgment_day_forces_exit_on_day_after_entry(self):
        start, position = self.exit_for("관리종목지정", "20210112", "2021-01-12", disclosures.FIRST_OPEN)
        self.assertEqual(position, start + 1)

    def test_weekend_filing_after_friday_judgment_forces_exit_on_day_after_entry(self):
        start, position = self.exit_for("관리종목지정", "20210109", "2021-01-08", disclosures.FIRST_OPEN)
        self.assertEqual(position, start + 1)

    def test_filing_on_entry_day_sells_at_next_open_or_one_day_later(self):
        start, first = self.exit_for("관리종목지정", "20210113", "2021-01-12", disclosures.FIRST_OPEN)
        _, later = self.exit_for("관리종목지정", "20210113", "2021-01-12", disclosures.NEXT_JUDGMENT)
        self.assertEqual((first, later), (start + 1, start + 2))

    def test_filing_known_before_judgment_is_not_an_exit(self):
        _, position = self.exit_for("관리종목지정", "20210111", "2021-01-12", disclosures.FIRST_OPEN)
        self.assertIsNone(position)

    def test_exit_beyond_window_is_ignored(self):
        classified = disclosures.classify(raw([("가", "관리종목지정", "20210112")]))
        start = CALENDAR.get_loc(pd.Timestamp("2021-01-12")) + 1
        self.assertIsNone(disclosures.exit_position("000010", start, start + 1, disclosures.events(classified, "risk"), CALENDAR, disclosures.FIRST_OPEN))

    def test_app_variant_counts_amendment_as_new_event(self):
        classified = disclosures.classify(
            raw([("가", "관리종목지정", "20210105"), ("가", "[기재정정] 관리종목지정", "20210201")])
        )
        points = pd.DataFrame({"code": ["000010"] * 2, "date": pd.to_datetime(["2021-02-05", "2021-02-08"])})
        flags = disclosures.risky_flags(points, disclosures.events(classified, "risk_app"), CALENDAR, disclosures.STRICT)
        self.assertEqual(flags.tolist(), [True, True])

    def test_leak_audit_counts_injected_violations(self):
        classified = disclosures.classify(raw([("가", "관리종목지정", "20210111")]))
        risk = disclosures.events(classified, "risk")
        points = pd.DataFrame({"code": ["000010", "000010", "000020"], "date": pd.to_datetime(["2021-01-08", "2021-01-11", "2021-01-12"])})
        flags = np.array([True, True, True])
        audit = disclosures.leak_audit(points, risk, CALENDAR, disclosures.STRICT, flags, [])
        self.assertEqual(audit["violations"], 3)
        self.assertEqual(audit["recompute_mismatch"], 3)

    def test_recompute_matches_vectorized_flags(self):
        classified = disclosures.classify(
            raw([("가", "관리종목지정", "20210105"), ("가", "감사의견거절", "20210301"), ("가", "횡령ㆍ배임혐의발생", "20210109")])
        )
        risk = disclosures.events(classified, "risk")
        points = pd.DataFrame({"code": ["000010"] * len(CALENDAR), "date": CALENDAR})
        for timing in (disclosures.STRICT, disclosures.SAME_DAY):
            flags = disclosures.risky_flags(points, risk, CALENDAR, timing)
            self.assertTrue(flags.any())
            self.assertEqual(disclosures.recompute_flags(points, risk, timing).tolist(), flags.tolist())

    def test_risk_days_match_domain_seconds(self):
        source = (common.ROOT / "crates" / "domain" / "src" / "rule_signal.rs").read_text()
        found = re.search(r"const RISK_SECONDS: Seconds = Seconds\(([0-9_]+)\);", source)
        self.assertIsNotNone(found)
        self.assertEqual(int(found.group(1).replace("_", "")), disclosures.RISK_DAYS * 86_400)

    def test_forced_exit_sells_at_that_open_when_trail_cannot_fire(self):
        market = rising_market()
        trades = methods.Trades(market)
        day = market.calendar[300]
        result = dart_eval.simulate_s2(trades, test_methods.CODES[0], day, 0.0, 303)
        self.assertEqual(result["reason"], "disclosure")
        self.assertEqual(result["days"], 3)
        self.assertAlmostEqual(result["net"], market.open.iloc[303, 0] / market.open.iloc[301, 0] - 1)
        self.assertEqual(dart_eval.simulate_s2(trades, test_methods.CODES[0], day, 0.0, None)["reason"], "time")


if __name__ == "__main__":
    unittest.main()
