"""DART 공시를 앱 규칙(grade_disclosure 긴급 낱말, 30일 창)으로 분류하고, 판정 시점까지 알 수 있었던 공시만으로 위험 공시 여부를 낸다."""

import re

import numpy as np
import pandas as pd

URGENT_WORDS = "매매거래정지|거래정지|관리종목|상장폐지|불성실공시|투자주의|투자경고|투자위험|조회공시|감사의견|횡령|배임|회생|부도"
EARNINGS_WORDS = ("잠정실적", "(잠정)실적", "영업실적", "매출액또는손익구조")
PERIODIC_PREFIXES = ("분기보고서", "반기보고서", "사업보고서")
AMENDMENT_PREFIXES = ("[기재정정]", "[첨부정정]", "[첨부추가]", "[변경등록]", "[발행조건확정]", "[정정]")
RISK_DAYS = 30
STRICT = "next_day"
SAME_DAY = "same_day"
FIRST_OPEN = 0
NEXT_JUDGMENT = 1


def collapse(text):
    return re.sub(r"\s+", " ", text or "").strip()


def base_name(report_name):
    remainder = collapse(report_name)
    amended = False
    changed = True
    while changed:
        changed = False
        for prefix in AMENDMENT_PREFIXES:
            if remainder.startswith(prefix):
                remainder = remainder[len(prefix) :].strip()
                amended = True
                changed = True
    return collapse(remainder), amended


def urgent(title):
    return any(word in title for word in URGENT_WORDS.split("|"))


def earnings(base):
    return any(word in base for word in EARNINGS_WORDS) or base.startswith(PERIODIC_PREFIXES)


def classify(raw):
    frame = raw.copy()
    frame["report_clean"] = frame["report_nm"].map(collapse)
    parsed = frame["report_clean"].map(base_name)
    frame["base"] = parsed.map(lambda value: value[0])
    frame["amended"] = parsed.map(lambda value: value[1])
    frame["title"] = frame["corp_name"].map(collapse) + " - " + frame["report_clean"]
    frame["date"] = pd.to_datetime(frame["rcept_dt"], format="%Y%m%d")
    frame["urgent"] = frame["title"].map(urgent)
    frame["earnings"] = frame["base"].map(earnings) & ~frame["amended"]
    originals = frame[~frame["amended"]].groupby(["corp_code", "base"])["date"].min()
    first_original = frame.set_index(["corp_code", "base"]).index.map(originals.to_dict().get)
    first_original = pd.to_datetime(pd.Series(first_original, index=frame.index))
    frame["superseding_amendment"] = frame["amended"] & first_original.notna() & (first_original <= frame["date"])
    frame = frame.drop_duplicates(subset=["rcept_no", "eval_code"]).reset_index(drop=True)
    return frame


def known_position(calendar, dates, timing):
    side = "right" if timing == STRICT else "left"
    return np.searchsorted(calendar.values, dates.values.astype("datetime64[ns]"), side=side)


def events(classified, kind):
    if kind == "risk":
        chosen = classified[classified["urgent"] & ~classified["superseding_amendment"]]
    elif kind == "risk_app":
        chosen = classified[classified["urgent"]]
    elif kind == "earnings":
        chosen = classified[classified["earnings"]]
    else:
        raise ValueError(kind)
    return chosen[["eval_code", "date", "rcept_no", "report_clean"]].sort_values(["eval_code", "date"]).reset_index(drop=True)


def risky_flags(points, risk_events, calendar, timing):
    result = np.zeros(len(points), dtype=bool)
    position = pd.Series(np.arange(len(calendar)), index=calendar)
    point_position = position.reindex(points["date"]).to_numpy()
    if np.isnan(point_position.astype(float)).any():
        raise ValueError("판정일이 달력에 없다")
    grouped = {code: group for code, group in risk_events.groupby("eval_code")}
    for code, rows in points.groupby("code").groups.items():
        group = grouped.get(code)
        if group is None:
            continue
        known = known_position(calendar, group["date"], timing)
        filed = group["date"].to_numpy(dtype="datetime64[ns]")
        indices = points.index.get_indexer(rows)
        days = points.loc[rows, "date"].to_numpy(dtype="datetime64[ns]")
        at = point_position[indices].astype(int)
        visible = known[None, :] <= at[:, None]
        fresh = (days[:, None] - filed[None, :]) <= np.timedelta64(RISK_DAYS, "D")
        result[indices] = (visible & fresh).any(axis=1)
    return result


def exit_position(code, start, end, chosen_events, calendar, lag):
    group = chosen_events[chosen_events["eval_code"] == code]
    if group.empty:
        return None
    known = known_position(calendar, group["date"], STRICT)
    after_entry = known[known >= start]
    if not len(after_entry):
        return None
    position = max(int(after_entry.min()) + lag, start + 1)
    return position if position < end else None


def recompute_flags(points, risk_events, timing):
    result = np.zeros(len(points), dtype=bool)
    side = "left" if timing == STRICT else "right"
    grouped = {code: np.sort(group["date"].to_numpy(dtype="datetime64[ns]")) for code, group in risk_events.groupby("eval_code")}
    for code, rows in points.groupby("code").groups.items():
        filed = grouped.get(code)
        if filed is None:
            continue
        indices = points.index.get_indexer(rows)
        days = points.loc[rows, "date"].to_numpy(dtype="datetime64[ns]")
        lower = np.searchsorted(filed, days - np.timedelta64(RISK_DAYS, "D"), side="left")
        upper = np.searchsorted(filed, days, side=side)
        result[indices] = upper > lower
    return result


def leak_audit(points, risk_events, calendar, timing, flags, cutoffs):
    report = {"cutoffs": [], "violations": 0}
    position = pd.Series(np.arange(len(calendar)), index=calendar)
    flagged = points[flags]
    by_code = {code: group for code, group in risk_events.groupby("eval_code")}
    for row in flagged.itertuples():
        group = by_code.get(row.code)
        if group is None:
            report["violations"] += 1
            continue
        known = known_position(calendar, group["date"], timing)
        ok = (known <= position[row.date]) & ((row.date - group["date"]).dt.days <= RISK_DAYS)
        if timing == STRICT:
            ok &= group["date"] < row.date
        if not ok.any():
            report["violations"] += 1
    for cutoff in cutoffs:
        cutoff = pd.Timestamp(cutoff)
        kept = risk_events[risk_events["date"] <= cutoff]
        before = (points["date"] <= cutoff).to_numpy()
        if timing == STRICT:
            kept = risk_events[risk_events["date"] < cutoff]
        truncated = risky_flags(points, kept, calendar, timing)
        report["cutoffs"].append(
            {"cutoff": str(cutoff.date()), "points": int(before.sum()), "mismatch": int((truncated[before] != flags[before]).sum())}
        )
    report["recompute_mismatch"] = int((recompute_flags(points, risk_events, timing) != np.asarray(flags, dtype=bool)).sum())
    return report
