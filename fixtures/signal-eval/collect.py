"""매수·매도 제안 eval용 공개 시세를 저장소 밖 캐시에 Parquet으로 받는다."""

import argparse
import concurrent.futures
import datetime
import hashlib
import html
import importlib.metadata
import json
import re
import time
import urllib.parse
import urllib.request

import pandas as pd

import common

USER_AGENT = "Mozilla/5.0 (compatible; signal-eval-research-client/1.0)"
NAVER_CHART = "https://api.stock.naver.com/chart/domestic/item/{code}/day?startDateTime={start}0000&endDateTime={end}2359"
NAVER_RANK = "https://m.stock.naver.com/api/stocks/marketValue/{market}?page={page}&pageSize=100"
KIND_DELISTED = "https://kind.krx.co.kr/investwarn/delcompany.do"
US_SAMPLE_SIZE = 150
US_SAMPLE_SEED = 20261202


def fetch(url, data=None, attempts=4):
    for attempt in range(attempts):
        try:
            request = urllib.request.Request(url, data=data, headers={"User-Agent": USER_AGENT})
            with urllib.request.urlopen(request, timeout=60) as response:
                return response.read()
        except Exception:
            if attempt == attempts - 1:
                raise
            time.sleep(2 ** attempt)
    raise RuntimeError(url)


def naver_listing():
    rows = []
    for market, label in (("KOSPI", "KOSPI"), ("KOSDAQ", "KOSDAQ")):
        page = 1
        while True:
            body = json.loads(fetch(NAVER_RANK.format(market=market, page=page)))
            stocks = body.get("stocks", [])
            if not stocks:
                break
            for item in stocks:
                rows.append(
                    {
                        "code": item["itemCode"],
                        "name": item["stockName"],
                        "market": label,
                        "end_type": item.get("stockEndType", ""),
                        "market_value_eok": float(str(item.get("marketValue", "0")).replace(",", "") or 0),
                        "status": "active",
                        "delisted_on": None,
                        "delist_reason": None,
                    }
                )
            page += 1
            time.sleep(0.2)
    return pd.DataFrame(rows)


KIND_ROW = re.compile(
    r"alt='(코스닥|유가증권|코넥스)'.*?companysummary_open\('(\w+)'\).*?title='([^']*)'.*?"
    r"<td class=\"txc\">([\d-]+)</td>\s*<td>([^<]*)</td>",
    re.S,
)


def kind_delisted(start, end):
    form = urllib.parse.urlencode(
        {
            "method": "searchDelCompanySub",
            "currentPageSize": "5000",
            "pageIndex": "1",
            "orderMode": "",
            "orderStat": "",
            "searchCorpName": "",
            "marketType": "",
            "fromDate": start,
            "toDate": end,
            "searchMode": "",
        }
    ).encode()
    page = fetch(KIND_DELISTED, form).decode("utf-8", "replace")
    markets = {"코스닥": "KOSDAQ", "유가증권": "KOSPI", "코넥스": "KONEX"}
    rows = []
    for market, issuer, name, day, reason in KIND_ROW.findall(page):
        rows.append(
            {
                "code": f"{issuer}0" if len(issuer) == 5 else issuer,
                "name": html.unescape(name).strip(),
                "market": markets[market],
                "end_type": "stock",
                "market_value_eok": float("nan"),
                "status": "delisted",
                "delisted_on": day,
                "delist_reason": html.unescape(reason).strip(),
            }
        )
    return pd.DataFrame(rows)


def eligible_common_stock(frame):
    name = frame["name"].fillna("")
    spac = name.str.contains("스팩|기업인수목적")
    preferred = name.str.contains(r"\d?우[BC]?$|\(전환\)$", regex=True)
    return frame[(frame["end_type"] == "stock") & ~spac & ~preferred & (frame["market"] != "KONEX")]


def naver_daily(code, start, end, raw_dir):
    cache = raw_dir / f"{code}.json"
    if cache.exists():
        payload = cache.read_bytes()
    else:
        payload = fetch(NAVER_CHART.format(code=code, start=start.replace("-", ""), end=end.replace("-", "")))
        cache.write_bytes(payload)
        time.sleep(0.15)
    rows = json.loads(payload)
    if not rows:
        return None
    frame = pd.DataFrame(rows)
    frame = frame.rename(
        columns={
            "localDate": "date",
            "openPrice": "open",
            "highPrice": "high",
            "lowPrice": "low",
            "closePrice": "close",
            "accumulatedTradingVolume": "volume",
            "foreignRetentionRate": "foreign_rate",
        }
    )
    frame["date"] = pd.to_datetime(frame["date"], format="%Y%m%d")
    frame["code"] = code
    if "foreign_rate" not in frame:
        frame["foreign_rate"] = float("nan")
    return frame[["code", "date", "open", "high", "low", "close", "volume", "foreign_rate"]]


def collect_kr(start, end, out):
    raw_dir = out / "raw" / "kr"
    raw_dir.mkdir(parents=True, exist_ok=True)
    listing = pd.concat([naver_listing(), kind_delisted(start, end)], ignore_index=True)
    listing = eligible_common_stock(listing).drop_duplicates("code", keep="first")
    frames = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        for frame in pool.map(lambda code: naver_daily(code, start, end, raw_dir), listing["code"].tolist()):
            if frame is not None:
                frames.append(frame)
    daily = pd.concat(frames, ignore_index=True)
    daily = daily[(daily[["open", "high", "low", "close"]] > 0).all(axis=1)]
    listing = listing[listing["code"].isin(daily["code"].unique())]
    return listing.reset_index(drop=True), daily.sort_values(["code", "date"]).reset_index(drop=True)


def probe_investor_flow():
    try:
        from pykrx import stock

        frame = stock.get_market_trading_value_by_date("20240102", "20240110", "005930")
        if frame is None or frame.empty:
            return {"status": "unavailable", "reason": "pykrx 응답이 비었다(KRX 로그인 KRX_ID/KRX_PW 필요)"}
        return {"status": "available", "reason": ""}
    except Exception as error:
        return {"status": "unavailable", "reason": f"pykrx 호출 실패: {type(error).__name__}"}


def collect_indices(start, end):
    import FinanceDataReader as fdr

    frames = []
    for symbol in ("KS11", "KQ11", "US500", "USD/KRW"):
        frame = fdr.DataReader(symbol, start, end)
        frame.index.name = "date"
        frame = frame.reset_index().rename(columns={"Open": "open", "High": "high", "Low": "low", "Close": "close"})
        frame["symbol"] = symbol
        frames.append(frame[["symbol", "date", "open", "high", "low", "close"]])
    return pd.concat(frames, ignore_index=True)


def collect_us(start, end):
    import FinanceDataReader as fdr
    import yfinance as yf

    listing = fdr.StockListing("S&P500")
    listing = listing.sort_values("Symbol").reset_index(drop=True)
    sample = listing.sample(n=US_SAMPLE_SIZE, random_state=US_SAMPLE_SEED).sort_values("Symbol")
    tickers = [symbol.replace(".", "-") for symbol in sample["Symbol"]]
    raw = yf.download(
        tickers,
        start=start,
        end=end,
        auto_adjust=False,
        actions=True,
        group_by="ticker",
        progress=False,
        threads=True,
    )
    frames = []
    for ticker in tickers:
        if ticker not in raw.columns.get_level_values(0):
            continue
        frame = raw[ticker].dropna(subset=["Open", "High", "Low", "Close"]).reset_index()
        frame = frame.rename(
            columns={
                "Date": "date",
                "Open": "open",
                "High": "high",
                "Low": "low",
                "Close": "close",
                "Adj Close": "adj_close",
                "Volume": "volume",
                "Dividends": "dividends",
                "Stock Splits": "splits",
            }
        )
        frame["code"] = ticker
        frames.append(frame[["code", "date", "open", "high", "low", "close", "adj_close", "volume", "dividends", "splits"]])
    daily = pd.concat(frames, ignore_index=True)
    daily["date"] = pd.to_datetime(daily["date"]).dt.tz_localize(None)
    listing = sample.rename(columns={"Symbol": "code", "Name": "name", "Sector": "sector", "Industry": "industry"})
    listing["code"] = listing["code"].str.replace(".", "-", regex=False)
    listing["market"] = "US"
    listing["status"] = "active"
    return listing.reset_index(drop=True), daily


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--start", default="2016-10-01")
    parser.add_argument("--end", default="2026-11-30")
    parser.add_argument("--out", default=str(common.DATA_DIR))
    arguments = parser.parse_args()
    out = common.Path(arguments.out)
    out.mkdir(parents=True, exist_ok=True)
    started = datetime.datetime.now(datetime.timezone.utc).isoformat()
    kr_listing, kr_daily = collect_kr(arguments.start, arguments.end, out)
    us_listing, us_daily = collect_us(arguments.start, arguments.end)
    indices = collect_indices(arguments.start, arguments.end)
    tables = {
        "kr_listing": kr_listing,
        "kr_daily": kr_daily,
        "us_listing": us_listing,
        "us_daily": us_daily,
        "indices": indices,
    }
    files = {}
    for name, frame in tables.items():
        path = out / f"{name}.parquet"
        frame.to_parquet(path, index=False)
        files[name] = {"file": path.name, "rows": int(len(frame)), "sha256": sha256(path)}
    libraries = {}
    for package in ("finance-datareader", "pykrx", "yfinance", "pandas", "pyarrow"):
        try:
            libraries[package] = importlib.metadata.version(package)
        except importlib.metadata.PackageNotFoundError:
            libraries[package] = None
    manifest = {
        "format": 1,
        "collected_at": started,
        "finished_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "period": {"start": arguments.start, "end": arguments.end},
        "libraries": libraries,
        "sources": {
            "kr_daily": "네이버 증권 일봉(수정주가, 외국인 보유율 포함), 현재 상장 + KIND 상장폐지 목록",
            "kr_listing": "네이버 시가총액 순위(현재) + KIND 상장폐지 목록. 보통주만(스팩·우선주·코넥스 제외)",
            "us_daily": f"yfinance, S&P500 현재 구성 종목 중 {US_SAMPLE_SIZE}개(시드 {US_SAMPLE_SEED}). 생존 종목 한정",
            "indices": "FinanceDataReader KS11, KQ11, US500, USD/KRW",
            "investor_flow": probe_investor_flow(),
            "disclosures": {"status": "unavailable", "reason": "DART 키 발급 대기. 공시 특징은 '공시 없음'으로 동작"},
        },
        "files": files,
    }
    (out / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2))
    print(json.dumps({name: entry["rows"] for name, entry in files.items()}))


if __name__ == "__main__":
    main()
