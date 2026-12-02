"""설계 3장의 층화 표본 100개를 시드로 뽑아 cases.json에 고정한다."""

import argparse
import json

import numpy as np
import pandas as pd

import common
import panel

SEED = 20261202
SPLITS = {
    "dev": ("2018-03-01", "2022-10-31", {"kr_large": 15, "kr_small": 15, "us": 12, "event": 9, "holding": 9}),
    "test": ("2023-01-02", "2025-06-30", {"kr_large": 6, "kr_small": 6, "us": 5, "event": 4, "holding": 4}),
    "clean": ("2026-07-01", "2026-09-25", {"kr_large": 4, "kr_small": 4, "us": 3, "event": 2, "holding": 2}),
}
FORCED_DELISTED = {"dev": 2, "test": 1}
REGIMES = ("bull", "bear", "sideways")
PER_INSTRUMENT = 3
MIN_GAP = 40
MIN_HISTORY = 252
LARGE_RANK = 100


class Pool:
    def __init__(self, market):
        self.market = market
        found = panel.features(market)
        self.history = found["history"]
        self.clean = panel.clean_window(market, panel.FORWARD_WINDOW)
        self.ret1 = found["ret1"]
        self.rank = panel.size_rank(market, found["value60"])
        self.regime = panel.regime(market)
        self.position = {day: index for index, day in enumerate(market.calendar)}
        self.codes = market.codes()
        self.last_traded = market.traded[market.traded].apply(lambda column: column.last_valid_index())

    def eligible(self, code, day):
        if not self.market.traded.at[day, code]:
            return False
        if self.history.at[day, code] < MIN_HISTORY or not self.clean.at[day, code]:
            return False
        if self.market.name == "KR" and self.market.close.at[day, code] < 1000:
            return False
        last = self.last_traded.get(code)
        return last is not None and self.position[last] - self.position[day] >= 5

    def large(self, code, day):
        rank = self.rank.at[day, code]
        return bool(pd.notna(rank) and rank <= LARGE_RANK)

    def event(self, code, day):
        move = self.ret1.at[day, code]
        if pd.notna(move) and abs(move) >= 0.05:
            return "jump" if move > 0 else "drop"
        dividend = self.market.dividend
        if dividend is not None and pd.notna(dividend.at[day, code]) and dividend.at[day, code] > 0:
            return "ex-dividend"
        return None


class Sampler:
    def __init__(self, pools, seed):
        self.pools = pools
        self.random = np.random.default_rng(seed)
        self.taken = {}
        self.cases = []

    def gap_ok(self, market, code, day):
        pool = self.pools[market]
        previous = self.taken.get((market, code), [])
        if len(previous) >= PER_INSTRUMENT:
            return False
        return all(abs(pool.position[day] - pool.position[other]) >= MIN_GAP for other in previous)

    def window(self, market, start, end):
        calendar = self.pools[market].market.calendar
        return calendar[(calendar >= start) & (calendar <= end)]

    def draw(self, split, stratum, start, end, wanted, delisted):
        for attempt in range(20000):
            relax = attempt >= 8000
            market = self.market_for(stratum)
            pool = self.pools[market]
            days = self.window(market, start, end)
            if delisted:
                codes = [code for code in pool.codes if pool.market.listing.loc[code, "status"] == "delisted"]
            else:
                codes = pool.codes
            code = codes[self.random.integers(len(codes))]
            day = days[self.random.integers(len(days))]
            entry = None
            if stratum == "holding":
                entry_index = pool.position[day] - int(self.random.integers(5, 31))
                entry = pool.market.calendar[entry_index]
                if not pool.eligible(code, entry) or not pool.market.traded.at[day, code]:
                    continue
            elif not pool.eligible(code, day):
                continue
            if delisted:
                remaining = pool.position[pool.last_traded[code]] - pool.position[day]
                if not 10 <= remaining <= 80:
                    continue
            if not self.gap_ok(market, code, day):
                continue
            state = pool.regime.get(day)
            if state is None or (not relax and state != wanted):
                continue
            kind = None
            if stratum == "kr_large" and not pool.large(code, day):
                continue
            if stratum == "kr_small" and pool.large(code, day):
                continue
            if stratum == "event":
                kind = pool.event(code, day)
                if kind is None:
                    continue
            self.taken.setdefault((market, code), []).append(day)
            listing = pool.market.listing.loc[code]
            return {
                "split": split,
                "stratum": stratum,
                "market": market,
                "code": code,
                "name": str(listing["name"]),
                "date": day.strftime("%Y-%m-%d"),
                "entry_date": entry.strftime("%Y-%m-%d") if entry is not None else None,
                "regime": state,
                "event": kind,
                "delisted": listing["status"] == "delisted",
                "regime_relaxed": relax and state != wanted,
            }
        raise RuntimeError(f"{split}/{stratum}: 조건에 맞는 표본을 찾지 못했다")

    def market_for(self, stratum):
        if stratum in ("kr_large", "kr_small"):
            return "KR"
        if stratum == "us":
            return "US"
        return "KR" if self.random.random() < 0.6 else "US"

    def run(self):
        for split, (start, end, quotas) in SPLITS.items():
            for stratum, quota in quotas.items():
                order = list(REGIMES)
                self.random.shuffle(order)
                forced = FORCED_DELISTED.get(split, 0) if stratum == "kr_small" else 0
                for slot in range(quota):
                    wanted = order[slot % len(order)]
                    self.cases.append(self.draw(split, stratum, start, end, wanted, slot < forced))
        for number, case in enumerate(self.cases, start=1):
            case["id"] = f"c{number:03d}"
        return self.cases


def summary(cases):
    frame = pd.DataFrame(cases)
    return {
        "split": frame["split"].value_counts().to_dict(),
        "stratum": frame["stratum"].value_counts().to_dict(),
        "regime": frame["regime"].value_counts().to_dict(),
        "delisted": int(frame["delisted"].sum()),
        "regime_relaxed": int(frame["regime_relaxed"].sum()),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=SEED)
    arguments = parser.parse_args()
    pools = {name: Pool(panel.load_market(name)) for name in ("KR", "US")}
    cases = Sampler(pools, arguments.seed).run()
    ordered = [{key: case[key] for key in ("id", "split", "stratum", "market", "code", "name", "date", "entry_date", "regime", "event", "delisted", "regime_relaxed")} for case in cases]
    document = {
        "seed": arguments.seed,
        "generator": "fixtures/signal-eval/cases.py",
        "data_manifest_sha256": {name: entry["sha256"] for name, entry in common.manifest()["files"].items()},
        "splits": {name: {"start": start, "end": end, "quotas": quotas} for name, (start, end, quotas) in SPLITS.items()},
        "summary": summary(cases),
        "cases": ordered,
    }
    common.CASES_PATH.write_text(json.dumps(document, ensure_ascii=False, indent=1) + "\n")
    print(json.dumps(document["summary"], ensure_ascii=False))


if __name__ == "__main__":
    main()
