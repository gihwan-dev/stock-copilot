"""DART OpenAPI에서 고유번호(corpCode)와 종목별 공시 목록(list.json)을 받아 저장소 밖 캐시에 쓴다. 키는 환경 변수 DART_API_KEY에서만 읽고 어디에도 남기지 않는다."""

import argparse
import io
import json
import os
import time
import xml.etree.ElementTree as ElementTree
import zipfile
from pathlib import Path

import pandas as pd
import requests

import common

BASE = "https://opendart.fss.or.kr/api"
DART_DIR = Path(os.environ.get("SIGNAL_EVAL_DART_CACHE", common.CACHE_DIR / "dart"))
BEGIN = "20171201"
END = "20261130"
PAGE_COUNT = 100
PAUSE = 0.12
RETRIES = 4


class DartError(Exception):
    pass


def api_key():
    key = os.environ.get("DART_API_KEY", "").strip()
    if not key:
        raise DartError("DART_API_KEY가 없다")
    return key


def masked(text, key):
    return text.replace(key, "***") if key else text


def fetch(session, path, params, key):
    query = dict(params, crtfc_key=key)
    for attempt in range(RETRIES):
        try:
            response = session.get(f"{BASE}/{path}", params=query, timeout=30)
        except requests.RequestException as error:
            if attempt == RETRIES - 1:
                raise DartError(masked(str(error), key)) from None
            time.sleep(2 ** attempt)
            continue
        if response.status_code == 200:
            return response
        if attempt == RETRIES - 1:
            raise DartError(f"{path} HTTP {response.status_code}")
        time.sleep(2 ** attempt)
    raise DartError(path)


def corp_codes(session, key):
    path = DART_DIR / "corp_codes.parquet"
    if path.exists():
        return pd.read_parquet(path)
    response = fetch(session, "corpCode.xml", {}, key)
    with zipfile.ZipFile(io.BytesIO(response.content)) as archive:
        root = ElementTree.fromstring(archive.read(archive.namelist()[0]))
    rows = [
        {
            "corp_code": node.findtext("corp_code", "").strip(),
            "corp_name": node.findtext("corp_name", "").strip(),
            "stock_code": node.findtext("stock_code", "").strip(),
            "modify_date": node.findtext("modify_date", "").strip(),
        }
        for node in root.iter("list")
    ]
    table = pd.DataFrame(rows)
    table = table[table["stock_code"] != ""].reset_index(drop=True)
    DART_DIR.mkdir(parents=True, exist_ok=True)
    table.to_parquet(path, index=False)
    return table


def corp_disclosures(session, key, corp_code):
    path = DART_DIR / "list" / f"{corp_code}.json"
    if path.exists():
        return json.loads(path.read_text())
    rows = []
    page = 1
    while True:
        params = {"corp_code": corp_code, "bgn_de": BEGIN, "end_de": END, "page_no": page, "page_count": PAGE_COUNT}
        body = fetch(session, "list.json", params, key).json()
        status = body.get("status")
        if status == "013":
            break
        if status == "020":
            raise DartError("요청 한도 초과(020)")
        if status != "000":
            raise DartError(f"list.json 상태 {status}")
        rows.extend(body.get("list", []))
        if page >= int(body.get("total_page", 1)):
            break
        page += 1
        time.sleep(PAUSE)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(rows, ensure_ascii=False))
    time.sleep(PAUSE)
    return rows


def collect(stock_codes):
    key = api_key()
    session = requests.Session()
    session.headers["User-Agent"] = "signal-eval"
    mapping = corp_codes(session, key)
    by_stock = mapping.sort_values("modify_date").groupby("stock_code")["corp_code"].apply(list).to_dict()
    missing = []
    fetched = 0
    for index, code in enumerate(sorted(set(stock_codes))):
        corps = by_stock.get(code)
        if not corps:
            missing.append(code)
            continue
        for corp in corps:
            corp_disclosures(session, key, corp)
            fetched += 1
        if index % 50 == 0:
            print(f"{index}/{len(stock_codes)} 종목, 법인 {fetched}", flush=True)
    rows = []
    for code in sorted(set(stock_codes)):
        for corp in by_stock.get(code, []):
            for row in corp_disclosures(session, key, corp):
                rows.append(dict(row, eval_code=code))
    table = pd.DataFrame(rows)
    table.to_parquet(DART_DIR / "disclosures_kr.parquet", index=False)
    summary = {
        "collected_at": pd.Timestamp.now(tz="UTC").isoformat(),
        "range": [BEGIN, END],
        "stock_codes": len(set(stock_codes)),
        "missing_corp_code": missing,
        "corps": fetched,
        "rows": int(len(table)),
    }
    (DART_DIR / "manifest.json").write_text(json.dumps(summary, ensure_ascii=False, indent=1))
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("codes", help="종목 코드를 한 줄에 하나씩 적은 파일")
    arguments = parser.parse_args()
    codes = [line.strip() for line in Path(arguments.codes).read_text().splitlines() if line.strip()]
    print(json.dumps({key: value for key, value in collect(codes).items() if key != "missing_corp_code"}, ensure_ascii=False))


if __name__ == "__main__":
    main()
