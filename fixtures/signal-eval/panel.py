"""시점 고정 패널과 특징. 모든 특징은 신호일 종가까지의 값만 쓴다."""

import datetime
import zoneinfo

import numpy as np
import pandas as pd

import common

INDEX_OF = {"KR": "KS11", "US": "US500"}
SESSION = {"KR": ("0900", "1530"), "US": ("0930", "1600")}
NEW_YORK = zoneinfo.ZoneInfo("America/New_York")


class Market:
    def __init__(self, name, calendar, frames, listing, index):
        self.name = name
        self.calendar = calendar
        self.open = frames["open"]
        self.high = frames["high"]
        self.low = frames["low"]
        self.close = frames["close"]
        self.volume = frames["volume"]
        self.foreign = frames.get("foreign_rate")
        self.dividend = frames.get("dividends")
        self.traded = frames["traded"]
        self.listing = listing
        self.index = index

    def codes(self):
        return list(self.close.columns)


def _wide(daily, calendar, column):
    return daily.pivot(index="date", columns="code", values=column).reindex(calendar)


def _fill_halts(frames):
    close = frames["close"]
    alive = close.ffill().notna() & close.bfill().notna()
    traded = close.notna()
    filled_close = close.ffill().where(alive)
    for column in ("open", "high", "low"):
        frames[column] = frames[column].where(traded, filled_close)
    frames["close"] = filled_close
    frames["volume"] = frames["volume"].where(traded, 0.0).where(alive)
    frames["traded"] = traded
    return frames


def load_market(name):
    indices = common.load_table("indices")
    index = indices[indices["symbol"] == INDEX_OF[name]].set_index("date").sort_index()
    calendar = pd.DatetimeIndex(index.index.unique()).sort_values()
    if name == "KR":
        daily = common.load_table("kr_daily")
        listing = common.load_table("kr_listing").set_index("code")
        columns = ("open", "high", "low", "close", "volume", "foreign_rate")
    else:
        daily = common.load_table("us_daily")
        ratio = daily["adj_close"] / daily["close"]
        for column in ("open", "high", "low"):
            daily[column] = daily[column] * ratio
        daily["close"] = daily["adj_close"]
        listing = common.load_table("us_listing").set_index("code")
        columns = ("open", "high", "low", "close", "volume", "dividends")
    daily = daily[daily["date"].isin(calendar)].copy()
    prices = daily[["open", "high", "low", "close"]]
    daily["high"] = prices.max(axis=1)
    daily["low"] = prices.min(axis=1)
    frames = {column: _wide(daily, calendar, column) for column in columns}
    frames = _fill_halts(frames)
    return Market(name, calendar, frames, listing, index)


def utc_offset_seconds(market, day):
    if market == "KR":
        return 32_400
    moment = datetime.datetime(day.year, day.month, day.day, 12, tzinfo=NEW_YORK)
    return int(moment.utcoffset().total_seconds())


def price_text(value, market):
    if market == "KR":
        return str(int(round(value)))
    return f"{value:.4f}"


def regime(market):
    close = market.index["close"].reindex(market.calendar).ffill()
    returns = close.pct_change()
    ret60 = close / close.shift(60) - 1
    vol60 = returns.rolling(60).std() * np.sqrt(252)
    state = pd.Series("sideways", index=market.calendar)
    state[(ret60 > 0.05) & (vol60 < 0.35)] = "bull"
    state[ret60 < -0.05] = "bear"
    state[ret60.isna()] = None
    return state


def market_filter(market):
    close = market.index["close"].reindex(market.calendar).ffill()
    returns = close.pct_change()
    vol20 = returns.rolling(20).std()
    normal = vol20 <= vol20.rolling(252, min_periods=120).median() * 1.5
    return (close > close.rolling(200).mean()) & normal


def features(market):
    close = market.close
    high = market.high
    low = market.low
    returns = close.pct_change(fill_method=None)
    value = (close * market.volume).rolling(60, min_periods=40).mean()
    ma20 = close.rolling(20).mean()
    ma60 = close.rolling(60).mean()
    high252 = high.rolling(252, min_periods=200).max()
    mom20 = close / close.shift(20) - 1
    mom_rank = mom20.rank(axis=1, pct=True)
    vol10 = returns.rolling(10).std()
    vol60 = returns.rolling(60).std()
    squeeze = (vol10 / vol60).rolling(5).min() < 0.8
    prior_high = high.shift(1).rolling(20).max()
    breakout = squeeze & (close > prior_high)
    volume_ratio = market.volume.rolling(5).mean() / market.volume.rolling(60).mean()
    index_close = market.index["close"].reindex(market.calendar).ffill()
    index_mom20 = index_close / index_close.shift(20) - 1
    relative = mom20.sub(index_mom20, axis=0)
    hl = high - low
    hc = (high - close.shift(1)).abs()
    lc = (low - close.shift(1)).abs()
    atr14 = np.maximum(np.maximum(hl, hc), lc).rolling(14).mean()
    if market.foreign is not None:
        flow5 = market.foreign - market.foreign.shift(5)
    else:
        flow5 = close * 0.0
    return {
        "trend_close": (close > ma60),
        "trend_ma": (ma20 > ma60),
        "near_high": (close / high252 >= 0.9),
        "high_ratio": close / high252,
        "mom20": mom20,
        "mom_top": (mom_rank >= 0.7),
        "breakout": breakout,
        "volume_ratio": volume_ratio,
        "relative": relative,
        "flow5": flow5,
        "vol60": vol60,
        "value60": value,
        "atr14": atr14,
        "ma20_gap": close / ma20 - 1,
        "ma60_gap": close / ma60 - 1,
        "ret1": returns,
        "history": close.notna().cumsum(),
        "clean": clean_window(market),
    }


BREAK_LIMIT = {"KR": 0.31, "US": 0.6}
LIQUIDATION_DAYS = 10
BACK_WINDOW = 252
FORWARD_WINDOW = 45


def price_breaks(market):
    returns = market.close.pct_change(fill_method=None).abs()
    breaks = returns > BREAK_LIMIT[market.name]
    delisted = market.listing["status"].reindex(market.close.columns).eq("delisted")
    remaining = market.close.notna()[::-1].cumsum()[::-1]
    in_liquidation = (remaining <= LIQUIDATION_DAYS) & delisted.to_numpy()[None, :]
    return breaks & ~in_liquidation


def clean_window(market, forward_window=0):
    counts = price_breaks(market).astype(int)
    back = counts.rolling(BACK_WINDOW + 1, min_periods=1).sum()
    if not forward_window:
        return back == 0
    forward = counts[::-1].rolling(forward_window + 1, min_periods=1).sum()[::-1]
    return (back + forward - counts) == 0


def size_rank(market, value60):
    listing = market.listing
    if market.name != "KR":
        return value60.rank(axis=1, ascending=False)
    kospi = [code for code in value60.columns if listing.loc[code, "market"] == "KOSPI"]
    return value60[kospi].rank(axis=1, ascending=False).reindex(columns=value60.columns)
