"""앱 규칙 함수(B1·S2)와 eval 정의의 일치를 보는 합성 사례를 만든다.

실제 시세는 쓰지 않는다. 결정적 생성기로 만든 합성 일봉을 eval의 `panel.features`와
`methods.Trades`에 넣어 기대값을 뽑고, 입력과 기대값을 Rust 시험 자료로 쓴다.

    python parity.py            # crates/domain/src/rule_signal/parity_tests/cases.rs 를 다시 쓴다
    python parity.py --check    # 파일이 생성 결과와 같은지만 본다
"""

import sys

import numpy as np
import pandas as pd

import common
import methods
import panel

SEED = 20261206
BARS = 260
OUT = common.ROOT / "crates" / "domain" / "src" / "rule_signal" / "parity_tests" / "cases.rs"


class Case:
    def __init__(self, name, market, open_, high, low, close, volume, index, entry=None, halted=()):
        self.name = name
        self.market = market
        self.open = np.asarray(open_, dtype=float)
        self.high = np.asarray(high, dtype=float)
        self.low = np.asarray(low, dtype=float)
        self.close = np.asarray(close, dtype=float)
        self.volume = np.asarray(volume, dtype=float)
        self.index = np.asarray(index, dtype=float)
        self.entry = entry
        self.halted = tuple(halted)


def tick(market, values):
    values = np.asarray(values, dtype=float)
    if market == "KR":
        return np.maximum(np.round(values), 1.0)
    return np.maximum(np.round(values, 2), 0.01)


def bars_from_close(market, close, random, spread=0.01):
    close = tick(market, close)
    previous = np.concatenate([[close[0]], close[:-1]])
    open_ = tick(market, previous * (1 + random.normal(0, spread / 3, len(close))))
    top = np.maximum(open_, close)
    bottom = np.minimum(open_, close)
    high = tick(market, top * (1 + np.abs(random.normal(0, spread, len(close)))))
    low = tick(market, bottom * (1 - np.abs(random.normal(0, spread, len(close)))))
    high = np.maximum(high, top)
    low = np.minimum(low, bottom)
    return open_, high, low, close


def walk(random, start, drift, scale, count=BARS):
    return start * np.exp(np.cumsum(random.normal(drift, scale, count)))


def volumes(random, count=BARS, base=5_000):
    return np.round(base * np.exp(random.normal(0, 0.2, count)))


def index_walk(random, drift=0.0003, count=BARS):
    return np.round(walk(random, 2500.0, drift, 0.008, count), 2)


def random_case(name, market, random, drift, scale, start, entry=None, index_drift=0.0003):
    close = walk(random, start, drift, scale)
    open_, high, low, close = bars_from_close(market, close, random, spread=scale / 2)
    return Case(name, market, open_, high, low, close, volumes(random), index_walk(random, index_drift), entry)


def breakout_close(market, random, start, squeeze_days=15, final_jump=0.04):
    rise = walk(random, start, 0.004, 0.012, BARS - squeeze_days - 1)
    flat = rise[-1] * np.exp(np.cumsum(random.normal(0, 0.002, squeeze_days)))
    top = max(rise[-21:].max(), flat.max()) * 1.03
    last = max(flat[-1] * (1 + final_jump), top * 1.02)
    return np.concatenate([rise, flat, [last]])


def breakout_case(name, market, random, start, volume=None, index_drift=0.0):
    close = breakout_close(market, random, start)
    open_, high, low, close = bars_from_close(market, close, random, spread=0.006)
    high[-1] = close[-1]
    shown = volumes(random) if volume is None else volume
    return Case(name, market, open_, high, low, close, shown, index_walk(random, index_drift), BARS - 60)


def flat_case(name, market, level, count=BARS):
    values = np.full(count, level, dtype=float)
    return Case(
        name,
        market,
        values.copy(),
        values.copy(),
        values.copy(),
        values.copy(),
        np.full(count, 1000.0),
        np.full(count, 2500.0),
        count - 30,
    )


def near_high_case(name, market, peak, last):
    case = flat_case(name, market, peak * 0.95)
    case.high[100] = peak
    case.close[-1] = last
    case.open[-1] = last
    case.high[-1] = last
    case.low[-1] = last
    return case


def volume_case(name, market, last5):
    case = flat_case(name, market, 1000.0 if market == "KR" else 100.0)
    case.volume[:] = 9.0
    case.volume[-5:] = last5
    return case


def relative_case(name, market, stock_then, stock_now, index_then, index_now):
    case = flat_case(name, market, stock_then)
    case.open[-1] = case.high[-1] = case.low[-1] = case.close[-1] = stock_now
    case.index[-21:] = index_then
    case.index[-1] = index_now
    return case


def breakout_tie_case(name, market, level, prior_high):
    case = flat_case(name, market, level)
    random = np.random.default_rng(SEED + 7)
    wiggle = tick(market, level * (1 + random.normal(0, 0.02, BARS)))
    case.close[: BARS - 20] = wiggle[: BARS - 20]
    case.open[:] = case.close
    case.high[:] = case.close
    case.low[:] = case.close
    case.high[-10] = prior_high
    case.close[-1] = case.high[-1] = case.open[-1] = case.low[-1] = prior_high
    return case


def stop_tie_case(name, market, last_close):
    count = BARS
    close = np.full(count, 100.0)
    high = np.full(count, 106.0)
    low = np.full(count, 95.0)
    open_ = np.full(count, 100.0)
    open_[-1] = 100.0
    high[-1] = 100.0
    low[-1] = last_close
    close[-1] = last_close
    return Case(name, market, open_, high, low, close, np.full(count, 1000.0), np.full(count, 2500.0), count - 40)


def halted_case(name, market, random):
    case = random_case(name, market, random, 0.003, 0.015, 3_000 if market == "KR" else 80.0, BARS - 50)
    case.halted = (BARS - 30, BARS - 29, BARS - 28)
    return case


def split_case(name, market, random):
    case = breakout_case(name, market, random, 500.0 if market == "KR" else 5.0)
    cut = BARS - 40
    for series in (case.open, case.high, case.low, case.close):
        series[cut:] = tick(market, series[cut:] * 150)
    case.entry = BARS - 20
    return case


def short_case(name, market, random, count):
    close = walk(random, 10_000 if market == "KR" else 50.0, 0.001, 0.01, count)
    open_, high, low, close = bars_from_close(market, close, random)
    return Case(name, market, open_, high, low, close, volumes(random, count), index_walk(random, count=count), count - 10)


def squeeze_ratios(close):
    returns = pd.Series(close).pct_change()
    return (returns.rolling(10).std() / returns.rolling(60).std()).to_numpy()


SQUEEZE_SHAPES = {
    "above_boundary": lambda last: 0.800 < last[1:].min() < 0.810,
    "below_boundary": lambda last: 0.790 < last[1:].min() < 0.800,
    "fifth_day": lambda last: last[1] < 0.78 and last[2:].min() > 0.82,
    "sixth_day": lambda last: last[0] < 0.78 and last[1:].min() > 0.82,
}


def squeeze_case(name, market, shape, seed):
    random = np.random.default_rng(seed)
    start = 50_000.0 if market == "KR" else 500.0
    wanted = SQUEEZE_SHAPES[shape]
    for _ in range(50_000):
        quiet = int(random.integers(10, 25))
        loud = int(random.integers(0, 8))
        returns = np.concatenate(
            [
                random.normal(0.001, 0.02, BARS - 1 - quiet - loud),
                random.normal(0, random.uniform(0.002, 0.02), quiet),
                random.normal(0, random.uniform(0.01, 0.04), loud),
            ]
        )
        open_, high, low, close = bars_from_close(market, start * np.exp(np.cumsum(returns)), random, spread=0.004)
        final = tick(market, [high[-20:].max() * random.uniform(1.005, 1.03)])[0]
        open_ = np.append(open_, close[-1])
        high = np.append(high, final)
        low = np.append(low, min(close[-1], final))
        close = np.append(close, final)
        if not wanted(squeeze_ratios(close)[-6:]):
            continue
        index = index_walk(random, 0.0)
        return Case(name, market, open_, high, low, close, volumes(random), index, BARS - 30)
    raise RuntimeError(f"{name}: 모양을 찾지 못했다")


def length_case(name, market, random, count):
    case = short_case(name, market, random, count)
    case.entry = max(count - 10, 0)
    return case


def cases():
    random = np.random.default_rng(SEED)
    found = []
    for market, start in (("KR", 3_000.0), ("US", 120.0)):
        tag = market.lower()
        for number in range(8):
            drift = random.uniform(-0.002, 0.004)
            scale = random.uniform(0.008, 0.03)
            entry = int(random.integers(200, BARS - 2))
            found.append(random_case(f"{tag}_walk_{number}", market, random, drift, scale, start, entry))
        for number in range(4):
            found.append(breakout_case(f"{tag}_breakout_{number}", market, random, start))
        spike = volumes(random)
        spike[-5:] = spike[-5:] * 5
        found.append(breakout_case(f"{tag}_breakout_volume_spike", market, random, start, volume=spike))
        found.append(breakout_case(f"{tag}_breakout_strong_index", market, random, start, index_drift=0.004))
        found.append(random_case(f"{tag}_crash", market, random, -0.006, 0.035, start, BARS - 60))
        found.append(halted_case(f"{tag}_halted", market, random))
        recent = halted_case(f"{tag}_halted_recent", market, random)
        recent.halted = (BARS - 6, BARS - 5, BARS - 4)
        found.append(recent)
        found.append(split_case(f"{tag}_reverse_split", market, random))
        found.append(short_case(f"{tag}_short_150", market, random, 150))
        found.append(short_case(f"{tag}_short_62", market, random, 62))
    for market in ("KR", "US"):
        tag = market.lower()
        for number, shape in enumerate(SQUEEZE_SHAPES):
            found.append(squeeze_case(f"{tag}_squeeze_{shape}", market, shape, SEED + 100 * (market == "US") + number))
    for count in (14, 15, 20, 21, 59, 60, 64, 65, 199, 200):
        found.append(length_case(f"kr_length_{count}", "KR", random, count))
    found += [
        flat_case("kr_flat", "KR", 1000.0),
        flat_case("us_flat", "US", 25.5),
        near_high_case("kr_near_high_exact", "KR", 1000.0, 900.0),
        near_high_case("kr_near_high_below", "KR", 1000.0, 899.0),
        near_high_case("us_near_high_exact", "US", 100.0, 90.0),
        near_high_case("us_near_high_below", "US", 100.0, 89.99),
        near_high_case("us_near_high_odd", "US", 33.33, 29.997),
        volume_case("kr_volume_exact_three", "KR", 33.0),
        volume_case("kr_volume_above_three", "KR", 34.0),
        volume_case("us_volume_exact_three", "US", 33.0),
        relative_case("kr_relative_tie", "KR", 100.0, 110.0, 200.0, 220.0),
        relative_case("kr_relative_above", "KR", 100.0, 111.0, 200.0, 220.0),
        relative_case("us_relative_tie_odd", "US", 3.0, 3.3, 7.0, 7.7),
        relative_case("us_relative_tie_cents", "US", 0.7, 0.77, 1.1, 1.21),
        breakout_tie_case("kr_breakout_tie", "KR", 1000.0, 1100.0),
        stop_tie_case("kr_stop_tie", "KR", 61.0),
        stop_tie_case("kr_stop_breach", "KR", 60.0),
        stop_tie_case("us_stop_tie", "US", 61.0),
    ]
    return found


def market_of(case):
    calendar = pd.bdate_range("2024-01-01", periods=len(case.close))
    raw = {
        "open": case.open.copy(),
        "high": case.high.copy(),
        "low": case.low.copy(),
        "close": case.close.copy(),
        "volume": case.volume.copy(),
    }
    for day in case.halted:
        for values in raw.values():
            values[day] = np.nan
    frames = {name: pd.DataFrame({"X": values}, index=calendar) for name, values in raw.items()}
    frames = panel._fill_halts(frames)
    index = pd.DataFrame({"close": case.index}, index=calendar)
    listing = pd.DataFrame({"market": ["KOSPI"], "status": ["active"], "name": ["X"]}, index=["X"])
    return panel.Market(case.market, calendar, frames, listing, index)


def present(case):
    random = np.random.default_rng(SEED + len(case.close))
    count = len(case.close)
    close = 100 * np.exp(np.cumsum(random.normal(0, 0.02, count)))
    probe = Case(
        case.name,
        case.market,
        close,
        close * 1.01,
        close * 0.99,
        close,
        random.uniform(1, 2, count),
        100 * np.exp(np.cumsum(random.normal(0, 0.01, count))),
        case.entry,
        case.halted,
    )
    market = market_of(probe)
    found = panel.features(market)
    last = market.calendar[-1]
    high = market.high["X"]

    def defined(name):
        return not np.isnan(found[name].loc[last, "X"])

    squeeze = squeeze_ratios(market.close["X"].to_numpy())
    prior_high = high.shift(1).rolling(20).max().iloc[-1]
    return {
        "trend": defined("ma60_gap") and defined("ma20_gap"),
        "near_high": defined("high_ratio"),
        "relative": defined("relative"),
        "breakout": not np.isnan(pd.Series(squeeze).rolling(5).min().iloc[-1]) and not np.isnan(prior_high),
        "volume": defined("volume_ratio"),
    }


def flag(value, present):
    if not present:
        return "none"
    return "met" if bool(value) else "unmet"


def expectations(case):
    market = market_of(case)
    found = panel.features(market)
    last = market.calendar[-1]

    def at(name):
        return found[name].loc[last, "X"]

    probe = present(case)
    relative = at("relative")
    volume_ratio = at("volume_ratio")
    outcome = {
        "trend_close": flag(at("trend_close"), probe["trend"]),
        "trend_ma": flag(at("trend_ma"), probe["trend"]),
        "near_high": flag(at("near_high"), probe["near_high"]),
        "relative": flag(relative > 0, probe["relative"]),
        "breakout": flag(at("breakout"), probe["breakout"]),
    }
    if not probe["volume"]:
        outcome["volume"] = "none"
    else:
        outcome["volume"] = "spike" if volume_ratio > methods.VOLUME_SPIKE else "normal"
    every = all(outcome[name] == "met" for name in ("trend_close", "trend_ma", "near_high", "relative", "breakout"))
    outcome["verdict"] = "met" if every and not volume_ratio > methods.VOLUME_SPIKE else "unmet"
    outcome["stop_line"] = ""
    outcome["stop"] = "none"
    if case.entry is not None:
        trades = methods.Trades(market)
        t = len(market.calendar) - 1
        e = case.entry
        atr = trades.atr[t, 0]
        if not np.isnan(atr):
            entry_price = trades.open[e + 1, 0]
            peak = np.nanmax(np.maximum(trades.close[e + 1 : t + 1, 0], entry_price))
            line = peak - methods.ATR_MULTIPLE * atr
            breached = trades.holding_decision("X", market.calendar[e], last, "S2", 0.0, 0.0)
            outcome["stop_line"] = f"{line:.10f}"
            outcome["stop"] = "breached" if breached else "holding"
    return outcome


def number_text(value, market):
    if market == "KR":
        return str(int(round(value)))
    text = f"{value:.2f}"
    return text


def series_text(values, market):
    return " ".join(number_text(value, market) for value in values)


def volume_text(values):
    return " ".join(str(int(value)) for value in values)


def render(found):
    lines = [
        "use super::ParityCase;",
        "",
        "pub(super) const CASES: &[ParityCase] = &[",
    ]
    for case in found:
        expect = expectations(case)
        entry = "None" if case.entry is None else f"Some({case.entry})"
        halted = ", ".join(str(day) for day in case.halted)
        lines += [
            "    ParityCase {",
            f'        name: "{case.name}",',
            f'        market: "{case.market.lower()}",',
            f'        open: "{series_text(case.open, case.market)}",',
            f'        high: "{series_text(case.high, case.market)}",',
            f'        low: "{series_text(case.low, case.market)}",',
            f'        close: "{series_text(case.close, case.market)}",',
            f'        volume: "{volume_text(case.volume)}",',
            f'        index: "{" ".join(f"{value:.2f}" for value in case.index)}",',
            f"        halted: &[{halted}],",
            f"        entry: {entry},",
            f'        trend_close: "{expect["trend_close"]}",',
            f'        trend_ma: "{expect["trend_ma"]}",',
            f'        near_high: "{expect["near_high"]}",',
            f'        relative: "{expect["relative"]}",',
            f'        breakout: "{expect["breakout"]}",',
            f'        volume_state: "{expect["volume"]}",',
            f'        verdict: "{expect["verdict"]}",',
            f'        stop: "{expect["stop"]}",',
            f'        stop_line: "{expect["stop_line"]}",',
            "    },",
        ]
    lines += ["];", ""]
    return "\n".join(lines)


def normalized(found):
    for case in found:
        for name in ("open", "high", "low", "close"):
            setattr(case, name, tick(case.market, getattr(case, name)))
        case.high = np.maximum.reduce([case.high, case.open, case.close])
        case.low = np.minimum.reduce([case.low, case.open, case.close])
    return found


def main():
    text = render(normalized(cases()))
    if "--check" in sys.argv:
        if OUT.read_text() != text:
            print("parity_tests/cases.rs가 생성 결과와 다르다", file=sys.stderr)
            return 1
        return 0
    OUT.write_text(text)
    print(f"{OUT} 사례 {text.count('ParityCase {')}개")
    return 0


if __name__ == "__main__":
    sys.exit(main())
