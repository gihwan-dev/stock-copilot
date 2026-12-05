"""eval 스크립트가 함께 쓰는 경로와 적재 함수."""

import json
import os
from pathlib import Path

import pandas as pd

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
CACHE_DIR = Path(os.environ.get("SIGNAL_EVAL_CACHE", Path.home() / ".cache" / "stock-copilot-signal-eval"))
DATA_DIR = CACHE_DIR / "data"
WORK_DIR = CACHE_DIR / "work"
CASES_PATH = HERE / "cases.json"
LABEL_BIN = ROOT / "target" / "release" / "signal-eval-label"


def load_table(name):
    return pd.read_parquet(DATA_DIR / f"{name}.parquet")


def manifest():
    return json.loads((DATA_DIR / "manifest.json").read_text())


def load_cases():
    return json.loads(CASES_PATH.read_text())
