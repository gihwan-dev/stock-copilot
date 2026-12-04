"""미래 정보 누출 방지와 체결 규칙을 고정하는 시험. 실제 시세 없이 합성 자료로 돈다."""

import unittest

import numpy as np
import pandas as pd

import evaluate
import methods
import panel

DAYS = 420
CODES = ["000010", "000020", "000030", "000040", "000050"]


def synthetic(seed=7):
    random = np.random.default_rng(seed)
    calendar = pd.bdate_range("2020-01-01", periods=DAYS)
    returns = random.normal(0.0005, 0.02, size=(DAYS, len(CODES)))
    close = pd.DataFrame(1000 * np.exp(np.cumsum(returns, axis=0)), index=calendar, columns=CODES)
    open_ = close.shift(1).fillna(close.iloc[0]) * (1 + random.normal(0, 0.003, size=close.shape))
    high = np.maximum(open_, close) * (1 + np.abs(random.normal(0, 0.005, size=close.shape)))
    low = np.minimum(open_, close) * (1 - np.abs(random.normal(0, 0.005, size=close.shape)))
    volume = pd.DataFrame(random.integers(1_000, 10_000, size=close.shape), index=calendar, columns=CODES).astype(float)
    frames = {
        "open": open_,
        "high": high,
        "low": low,
        "close": close,
        "volume": volume,
        "foreign_rate": close * 0 + 10.0,
        "traded": close.notna(),
    }
    index = pd.DataFrame({"close": close.mean(axis=1)}, index=calendar)
    listing = pd.DataFrame({"market": "KOSPI", "status": "active", "name": CODES}, index=CODES)
    return panel.Market("KR", calendar, frames, listing, index)


def perturb_after(market, day):
    future = market.calendar > day
    changed = synthetic()
    for name in ("open", "high", "low", "close", "volume"):
        frame = getattr(changed, name)
        frame.loc[future] = frame.loc[future] * 3.0
    changed.index.loc[future, "close"] = changed.index.loc[future, "close"] * 0.2
    return changed


class NoLookAhead(unittest.TestCase):
    def test_features_at_signal_day_ignore_later_bars(self):
        day = synthetic().calendar[300]
        points = pd.DataFrame({"code": CODES, "date": [day] * len(CODES)})
        before = synthetic()
        after = perturb_after(before, day)
        left = methods.point_features(before, panel.features(before), points)
        right = methods.point_features(after, panel.features(after), points)
        pd.testing.assert_frame_equal(left, right)

    def test_regime_and_filter_ignore_later_index(self):
        before = synthetic()
        day = before.calendar[300]
        after = perturb_after(before, day)
        pd.testing.assert_series_equal(panel.market_filter(before)[:day], panel.market_filter(after)[:day])
        pd.testing.assert_series_equal(panel.regime(before)[:day], panel.regime(after)[:day])

    def test_entry_is_next_open(self):
        market = synthetic()
        day = market.calendar[300]
        trades = methods.Trades(market)
        result = trades.simulate(CODES[0], day, "S3", 0.2, 0.1, 0.0)
        entry = market.open.iloc[301, 0]
        exit_close = market.close.iloc[300 + methods.SELL_HORIZON, 0]
        self.assertAlmostEqual(result["net"], exit_close / entry - 1)
        self.assertEqual(result["days"], methods.SELL_HORIZON)

    def test_stop_and_target_use_entry_price(self):
        market = synthetic()
        day = market.calendar[300]
        trades = methods.Trades(market)
        entry = market.open.iloc[301, 0]
        market.low.iloc[303, 0] = entry * 0.5
        market.high.iloc[303, 0] = entry * 1.01
        market.open.iloc[303, 0] = entry * 0.98
        trades = methods.Trades(market)
        result = trades.simulate(CODES[0], day, "S1", 0.5, 0.1, 0.0)
        self.assertEqual(result["reason"], "stop")
        self.assertAlmostEqual(result["net"], 0.9 - 1)

    def test_walk_forward_training_rows_precede_each_year(self):
        dates = pd.to_datetime(["2018-06-01", "2018-10-01", "2018-12-20", "2019-03-01"] * 400)
        table = pd.DataFrame({"date": dates, "success": [1.0, 0.0, 1.0, 0.0] * 400})
        cutoff = pd.Timestamp("2019-01-01") - pd.Timedelta(days=70)
        used = table[methods.trainable(table, cutoff)]
        self.assertTrue((used["date"] <= cutoff).all())
        self.assertFalse((used["date"] == pd.Timestamp("2018-12-20")).any())

    def test_price_breaks_exclude_windows_but_keep_liquidation(self):
        market = synthetic()
        market.close.iloc[100:, 0] = market.close.iloc[100:, 0] * 5
        market.close.iloc[-3, 1] = market.close.iloc[-4, 1] * 0.05
        market.close.iloc[-2:, 1] = np.nan
        market.listing.loc[CODES[1], "status"] = "delisted"
        clean = panel.clean_window(market)
        self.assertTrue(clean.iloc[99, 0])
        self.assertFalse(clean.iloc[100, 0])
        self.assertFalse(clean.iloc[100 + panel.BACK_WINDOW, 0])
        self.assertTrue(clean.iloc[100 + panel.BACK_WINDOW + 1, 0])
        self.assertTrue(clean.iloc[-10, 1])
        selection = panel.clean_window(market, panel.FORWARD_WINDOW)
        self.assertTrue(selection.iloc[100 - panel.FORWARD_WINDOW - 1, 0])
        self.assertFalse(selection.iloc[100 - panel.FORWARD_WINDOW, 0])

    def test_clean_window_ignores_later_breaks(self):
        before = synthetic()
        day = before.calendar[300]
        after = synthetic()
        after.close.iloc[310:, 0] = after.close.iloc[310:, 0] * 5
        pd.testing.assert_frame_equal(panel.clean_window(before)[:day], panel.clean_window(after)[:day])

    def test_moving_blocks_keep_neighbouring_days_together(self):
        random = np.random.default_rng(1)
        picks = evaluate.moving_blocks(100, random, 8)
        self.assertEqual(len(picks), 100)
        self.assertTrue((np.diff(picks[:96].reshape(-1, 8), axis=1) == 1).all())
        self.assertTrue((picks >= 0).all() and (picks < 100).all())

    def test_dev_model_uses_dev_rows_only(self):
        self.assertLess(methods.DEV_END, pd.Timestamp("2023-01-02") - pd.Timedelta(days=60))


if __name__ == "__main__":
    unittest.main()
