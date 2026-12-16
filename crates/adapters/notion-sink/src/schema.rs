use application::SinkTable;
use serde_json::{Map, Value};

use crate::properties::PropertyKind::{self, Date, Number, RichText, Select, Title, Url, Won};

pub const KEY_PROPERTY: &str = "키";
pub const TRADE_TIME_PROPERTY: &str = "결제 처리 시각";
pub const LEGACY_TRADE_TIME_PROPERTY: &str = "체결 시각";
pub(crate) const ACCOUNT_PROPERTY: &str = "계좌";
pub const CASH_PROPERTY: &str = "주문 가능 현금(원)";
pub const LEGACY_CASH_PROPERTY: &str = "예수금(원)";
pub const WEIGHT_PROPERTY: &str = "총자산 대비 비중(%)";
pub const LEGACY_WEIGHT_PROPERTY: &str = "비중(%)";
pub(crate) const MAX_HOLDING_PROPERTY: &str = "최대 종목 비중(보유 대비, %)";
pub(crate) const TOP3_PROPERTY: &str = "상위 3종목 합(보유 대비, %)";
pub(crate) const MAX_SECTOR_PROPERTY: &str = "최대 섹터 비중(보유 대비, %)";

const HOLDING_RENAMED: [(&str, &str); 1] = [(LEGACY_WEIGHT_PROPERTY, WEIGHT_PROPERTY)];

const SUMMARY_RENAMED: [(&str, &str); 4] = [
    (LEGACY_CASH_PROPERTY, CASH_PROPERTY),
    ("최대 종목 비중(%)", MAX_HOLDING_PROPERTY),
    ("상위 3종목 합(%)", TOP3_PROPERTY),
    ("최대 섹터 비중(%)", MAX_SECTOR_PROPERTY),
];

const HOLDING_COLUMNS: [(&str, PropertyKind); 16] = [
    (KEY_PROPERTY, Title),
    (ACCOUNT_PROPERTY, Select),
    ("종목명", RichText),
    ("종목코드", RichText),
    ("시장", Select),
    ("섹터", Select),
    ("수량", Number),
    ("평균 매입가", Number),
    ("현재가", Number),
    ("평가금액(원)", Won),
    ("매입금액(원)", Won),
    ("원화 손익", Won),
    ("손익률(%)", Number),
    (WEIGHT_PROPERTY, Number),
    ("종목", Select),
    ("쏠림", Select),
];

const HOLDING_ADDED: [(&str, PropertyKind); 2] = [("종목", Select), ("쏠림", Select)];

const SUMMARY_COLUMNS: [(&str, PropertyKind); 18] = [
    (KEY_PROPERTY, Title),
    ("날짜", Date),
    (ACCOUNT_PROPERTY, Select),
    ("총평가금액(원)", Won),
    (CASH_PROPERTY, Won),
    ("총자산(원)", Won),
    ("평가 손익(원)", Won),
    ("실현 손익(원)", Won),
    ("수익률(%)", Number),
    (MAX_HOLDING_PROPERTY, Number),
    (TOP3_PROPERTY, Number),
    (MAX_SECTOR_PROPERTY, Number),
    ("HHI", Number),
    ("실효 종목 수", Number),
    ("쏠림 상태", Select),
    ("환율", Number),
    ("환율 기준 시각", Date),
    ("오늘 손익(원)", Won),
];

const SUMMARY_ADDED: [(&str, PropertyKind); 3] = [
    ("환율", Number),
    ("환율 기준 시각", Date),
    ("오늘 손익(원)", Won),
];

const TRANSACTION_COLUMNS: [(&str, PropertyKind); 13] = [
    (KEY_PROPERTY, Title),
    (TRADE_TIME_PROPERTY, Date),
    (ACCOUNT_PROPERTY, Select),
    ("체결 ID", RichText),
    ("종목명", RichText),
    ("종목코드", RichText),
    ("시장", Select),
    ("방향", Select),
    ("수량", Number),
    ("단가", Number),
    ("거래 금액", Number),
    ("수수료·세금", Number),
    ("통화", Select),
];

const DISCLOSURE_COLUMNS: [(&str, PropertyKind); 8] = [
    (KEY_PROPERTY, Title),
    ("공시 시각", Date),
    ("출처", Select),
    ("공시 ID", RichText),
    ("회사", RichText),
    ("종목코드", RichText),
    ("제목", RichText),
    ("주소", Url),
];

const NEWS_COLUMNS: [(&str, PropertyKind); 7] = [
    (KEY_PROPERTY, Title),
    ("게시 시각", Date),
    ("출처", Select),
    ("기사 ID", RichText),
    ("제목", RichText),
    ("주소", Url),
    ("관련 종목", RichText),
];

const PRICE_COLUMNS: [(&str, PropertyKind); 11] = [
    (KEY_PROPERTY, Title),
    ("날짜", Date),
    ("시장", Select),
    ("종목코드", RichText),
    ("종목명", RichText),
    ("시가", Number),
    ("고가", Number),
    ("저가", Number),
    ("종가", Number),
    ("거래량", Number),
    ("통화", Select),
];

const RUN_COLUMNS: [(&str, PropertyKind); 11] = [
    (KEY_PROPERTY, Title),
    ("실행 시각", Date),
    ("대상", Select),
    ("결과", Select),
    ("추가", Number),
    ("갱신", Number),
    ("건너뜀", Number),
    ("실패", Number),
    ("보관", Number),
    ("중복 정리", Number),
    ("종류별 결과", RichText),
];

pub(crate) fn columns(table: SinkTable) -> Vec<(&'static str, PropertyKind)> {
    match table {
        SinkTable::CurrentHoldings => {
            let mut columns = HOLDING_COLUMNS.to_vec();
            columns.push(("기준 시각", Date));
            columns
        }
        SinkTable::HoldingSnapshots => {
            let mut columns = HOLDING_COLUMNS.to_vec();
            columns.push(("날짜", Date));
            columns
        }
        SinkTable::AccountSummaries => SUMMARY_COLUMNS.to_vec(),
        SinkTable::Transactions => TRANSACTION_COLUMNS.to_vec(),
        SinkTable::Disclosures => DISCLOSURE_COLUMNS.to_vec(),
        SinkTable::News => NEWS_COLUMNS.to_vec(),
        SinkTable::DailyPrices => PRICE_COLUMNS.to_vec(),
        SinkTable::RunLog => RUN_COLUMNS.to_vec(),
    }
}

pub(crate) const fn renamed_columns(table: SinkTable) -> &'static [(&'static str, &'static str)] {
    match table {
        SinkTable::Transactions => &[(LEGACY_TRADE_TIME_PROPERTY, TRADE_TIME_PROPERTY)],
        SinkTable::AccountSummaries => &SUMMARY_RENAMED,
        SinkTable::CurrentHoldings | SinkTable::HoldingSnapshots => &HOLDING_RENAMED,
        SinkTable::Disclosures | SinkTable::News | SinkTable::DailyPrices | SinkTable::RunLog => {
            &[]
        }
    }
}

pub(crate) const fn added_columns(table: SinkTable) -> &'static [(&'static str, PropertyKind)] {
    match table {
        SinkTable::CurrentHoldings | SinkTable::HoldingSnapshots => &HOLDING_ADDED,
        SinkTable::AccountSummaries => &SUMMARY_ADDED,
        SinkTable::Transactions
        | SinkTable::Disclosures
        | SinkTable::News
        | SinkTable::DailyPrices
        | SinkTable::RunLog => &[],
    }
}

pub(crate) fn schema(table: SinkTable) -> Value {
    Value::Object(
        columns(table)
            .into_iter()
            .map(|(name, kind)| (String::from(name), kind.schema()))
            .collect::<Map<String, Value>>(),
    )
}

#[must_use]
pub fn column_names(table: SinkTable) -> Vec<&'static str> {
    columns(table)
        .into_iter()
        .map(|(name, _kind)| name)
        .collect()
}

pub(crate) fn column_kinds(table: SinkTable) -> Vec<(&'static str, PropertyKind)> {
    let mut kinds = columns(table);
    for (old, new) in renamed_columns(table) {
        let found = kinds
            .iter()
            .find(|(name, _kind)| name == new)
            .map(|(_name, kind)| *kind);
        if let Some(kind) = found {
            kinds.push((old, kind));
        }
    }
    kinds
}

#[must_use]
pub fn column_schema(table: SinkTable, name: &str) -> Option<Value> {
    column_kinds(table)
        .into_iter()
        .find(|(column, _kind)| *column == name)
        .map(|(_column, kind)| kind.schema())
}
