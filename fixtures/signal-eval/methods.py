"""코드 방식 B1~B4(매수)와 S1~S4(매도). 신호일 종가까지의 값만 쓰고 체결은 다음 거래일 시가다."""

import numpy as np
import pandas as pd

import panel

CONDITIONS = ("trend_close", "trend_ma", "near_high", "mom_top", "breakout", "no_risk_disclosure")
SCORE_FEATURES = ("ma60_gap", "ma_spread", "high_ratio", "mom20", "breakout", "relative")
LOGIT_FEATURES = (
    "trend_close",
    "trend_ma",
    "near_high",
    "mom_top",
    "breakout",
    "ma60_gap",
    "high_ratio",
    "mom20",
    "relative",
    "flow5",
    "log_volume_ratio",
    "vol60",
    "regime_ok",
)
DEV_END = pd.Timestamp("2022-10-31")
VOLUME_SPIKE = 3.0
ATR_MULTIPLE = 3.0
SELL_HORIZON = 40


class NoDisclosures:
    def risky(self, market, code, day):
        return False


def point_features(market, found, points, disclosures=None):
    disclosures = disclosures or NoDisclosures()
    index = pd.MultiIndex.from_arrays([points["date"], points["code"]])
    table = pd.DataFrame(index=index)
    for name in (
        "trend_close",
        "trend_ma",
        "near_high",
        "mom_top",
        "breakout",
        "high_ratio",
        "mom20",
        "relative",
        "flow5",
        "volume_ratio",
        "vol60",
        "ma60_gap",
        "ma20_gap",
        "atr14",
    ):
        table[name] = found[name].stack(future_stack=True).reindex(index).to_numpy()
    for name in ("trend_close", "trend_ma", "near_high", "mom_top", "breakout"):
        table[name] = table[name].astype(float).fillna(0.0)
    table["no_risk_disclosure"] = [
        0.0 if disclosures.risky(market.name, code, day) else 1.0 for day, code in index
    ]
    table["ma_spread"] = (1 + table["ma60_gap"]) / (1 + table["ma20_gap"]) - 1
    table["log_volume_ratio"] = np.log(table["volume_ratio"].clip(lower=1e-3))
    table["flow5"] = table["flow5"].fillna(0.0)
    regime_ok = panel.market_filter(market)
    table["regime_ok"] = regime_ok.reindex(points["date"]).fillna(False).astype(float).to_numpy()
    table["condition_count"] = table[list(CONDITIONS)].sum(axis=1)
    return table.reset_index().rename(columns={"level_0": "date", "level_1": "code"})


def b1(table, k, volume_filter):
    signal = table["condition_count"] >= k
    if volume_filter:
        signal &= ~(table["volume_ratio"] > VOLUME_SPIKE)
    return signal


def b2_score_wide(found, eligible):
    frames = {
        "ma60_gap": found["ma60_gap"],
        "ma_spread": (1 + found["ma60_gap"]) / (1 + found["ma20_gap"]) - 1,
        "high_ratio": found["high_ratio"],
        "mom20": found["mom20"],
        "breakout": found["breakout"].astype(float),
        "relative": found["relative"],
    }
    total = None
    count = None
    for name in SCORE_FEATURES:
        frame = frames[name].astype(float)
        reference = frame.where(eligible)
        z = frame.sub(reference.mean(axis=1), axis=0).div(reference.std(axis=1).replace(0, np.nan), axis=0)
        present = z.notna().astype(float)
        z = z.fillna(0.0)
        total = z if total is None else total + z
        count = present if count is None else count + present
    return (total / count.replace(0, np.nan)), eligible


def b2_percentile(score, eligible, points):
    result = np.full(len(points), np.nan)
    for day, rows in points.groupby("date").groups.items():
        reference = np.sort(score.loc[day][eligible.loc[day]].dropna().to_numpy())
        if len(reference) == 0:
            continue
        values = score.loc[day].reindex(points.loc[rows, "code"]).to_numpy()
        ranks = np.searchsorted(reference, values, side="right") / len(reference)
        ranks[np.isnan(values)] = np.nan
        result[points.index.get_indexer(rows)] = ranks
    return result


def b2(table, quantile):
    return table["b2_rank"] >= quantile


def b3(table, k, volume_filter):
    return b1(table, k, volume_filter) & (table["regime_ok"] > 0)


class Logistic:
    def __init__(self, features=LOGIT_FEATURES, penalty=1.0, steps=400):
        self.features = list(features)
        self.penalty = penalty
        self.steps = steps

    def matrix(self, table):
        values = table[self.features].astype(float).to_numpy()
        values = np.where(np.isnan(values), self.mean, values)
        return np.column_stack([np.ones(len(values)), (values - self.mean) / self.scale])

    def fit(self, table, target):
        values = table[self.features].astype(float).to_numpy()
        self.mean = np.nanmean(values, axis=0)
        self.scale = np.nanstd(values, axis=0)
        self.scale[self.scale == 0] = 1.0
        x = self.matrix(table)
        y = target.to_numpy(dtype=float)
        weights = np.zeros(x.shape[1])
        for _ in range(self.steps):
            p = 1 / (1 + np.exp(-x @ weights))
            gradient = x.T @ (p - y) / len(y)
            gradient[1:] += self.penalty * weights[1:] / len(y)
            hessian = (x * (p * (1 - p))[:, None]).T @ x / len(y)
            hessian[1:, 1:] += np.eye(len(weights) - 1) * self.penalty / len(y)
            step = np.linalg.solve(hessian + np.eye(len(weights)) * 1e-9, gradient)
            weights -= step
            if np.abs(step).max() < 1e-8:
                break
        self.weights = weights
        return self

    def predict(self, table):
        return 1 / (1 + np.exp(-self.matrix(table) @ self.weights))


def trainable(table, cutoff):
    return (table["date"] <= cutoff) & table["success"].notna()


def b4_walk_forward(table, first_year=2019, last_year=2026):
    probability = pd.Series(np.nan, index=table.index)
    years = table["date"].dt.year
    for year in range(first_year, last_year + 1):
        start = pd.Timestamp(f"{year}-01-01")
        cutoff = start - pd.Timedelta(days=70)
        train = trainable(table, cutoff)
        if train.sum() < 1000:
            continue
        model = Logistic().fit(table[train], table.loc[train, "success"])
        rows = years == year
        probability[rows] = model.predict(table[rows])
    return probability


def b4_dev_model(table):
    train = trainable(table, DEV_END)
    return Logistic().fit(table[train], table.loc[train, "success"])


def b4(probability, table):
    return probability >= table["buy_threshold"]


class Trades:
    def __init__(self, market):
        self.market = market
        self.position = {day: index for index, day in enumerate(market.calendar)}
        self.column = {code: index for index, code in enumerate(market.close.columns)}
        self.open = market.open.to_numpy()
        self.high = market.high.to_numpy()
        self.low = market.low.to_numpy()
        self.close = market.close.to_numpy()
        found = panel.features(market)
        self.atr = found["atr14"].to_numpy()

    def simulate(self, code, day, rule, target, stop, cost):
        t = self.position[day]
        j = self.column[code]
        start = t + 1
        if start >= len(self.market.calendar) or np.isnan(self.open[start, j]):
            return None
        entry = self.open[start, j]
        upper = entry * (1 + target)
        lower = entry * (1 - stop)
        peak = entry
        worst = entry
        last_close = entry
        end = min(start + SELL_HORIZON, len(self.market.calendar))
        if end - start < SELL_HORIZON and not np.isnan(self.close[end - 1, j]):
            return None
        for index in range(start, end):
            if np.isnan(self.close[index, j]):
                return self.result(entry, last_close, worst, index - start, cost, "delisted")
            high = self.high[index, j]
            low = self.low[index, j]
            close = self.close[index, j]
            worst = min(worst, low)
            if rule == "S1":
                hit_stop = low <= lower
                hit_target = high >= upper
                if hit_stop:
                    exit_price = min(self.open[index, j], lower) if index > start else lower
                    return self.result(entry, exit_price, worst, index - start + 1, cost, "stop")
                if hit_target:
                    exit_price = max(self.open[index, j], upper) if index > start else upper
                    return self.result(entry, exit_price, worst, index - start + 1, cost, "target")
            if rule in ("S2", "S4"):
                peak = max(peak, close)
                trail = peak - ATR_MULTIPLE * self.atr[index, j]
                if close < trail and index + 1 < end and not np.isnan(self.open[index + 1, j]):
                    exit_price = self.open[index + 1, j]
                    worst = min(worst, self.low[index + 1, j])
                    return self.result(entry, exit_price, worst, index - start + 2, cost, "trail")
            last_close = close
        return self.result(entry, last_close, worst, end - start, cost, "time")

    @staticmethod
    def result(entry, exit_price, worst, days, cost, reason):
        return {
            "net": exit_price / entry - 1 - cost,
            "mae": max(0.0, 1 - worst / entry),
            "days": days,
            "reason": reason,
        }

    def holding_decision(self, code, entry_day, day, rule, target, stop):
        e = self.position[entry_day]
        t = self.position[day]
        j = self.column[code]
        entry = self.open[e + 1, j]
        close = self.close[t, j]
        if rule == "S1":
            touched_up = np.nanmax(self.high[e + 1 : t + 1, j]) >= entry * (1 + target)
            touched_down = np.nanmin(self.low[e + 1 : t + 1, j]) <= entry * (1 - stop)
            return bool(touched_up or touched_down)
        if rule in ("S2", "S4"):
            peak = np.nanmax(np.maximum(self.close[e + 1 : t + 1, j], entry))
            return bool(close < peak - ATR_MULTIPLE * self.atr[t, j])
        if rule == "S3":
            return t - (e + 1) >= SELL_HORIZON
        raise ValueError(rule)
