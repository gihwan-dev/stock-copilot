use crate::{
    SqliteRepositories,
    estimates::codec::{
        Decoder, Encoder, invalid, put_currency, put_date, put_timestamp, take_currency, take_date,
        take_timestamp,
    },
    shared::opened,
    sql::dashboard_research as sql,
};
use application::{
    CachedFundamentals, FinancialFact, FinancialLine, FinancialSource, FinancialStatement,
    FinancialUnit, FundamentalsCacheRepository, MetricValue, SystemPort, SystemPortError,
    WriteCompleted,
};
use domain::{Amount, AmountInput, CalendarDate, KnownMarket, Symbol, UntrustedText};
use rusqlite::OptionalExtension;

const KEY_PREFIX: &str = "fundamentals:v1:";
const STATEMENTS_TAG: &str = "fundamentals-statements-v1";
const SHARE_COUNT_TAG: &str = "fundamentals-share-count-v1";

fn push_padded_year(out: &mut String, year: i32) {
    if year < 0_i32 {
        out.push('-');
    }
    let digits = year.unsigned_abs().to_string();
    for _ in digits.len()..4_usize {
        out.push('0');
    }
    out.push_str(&digits);
}

fn push_padded_two(out: &mut String, value: u8) {
    if value < 10_u8 {
        out.push('0');
    }
    out.push_str(&value.to_string());
}

fn section_key(symbol: &Symbol, period_end: CalendarDate, suffix: &str) -> String {
    let capacity = KEY_PREFIX
        .len()
        .saturating_add(symbol.as_str().len())
        .saturating_add(12_usize)
        .saturating_add(suffix.len());
    let mut key = String::with_capacity(capacity);
    key.push_str(KEY_PREFIX);
    key.push_str(symbol.as_str());
    key.push(':');
    push_padded_year(&mut key, *period_end.year().as_i32());
    key.push('-');
    push_padded_two(&mut key, *period_end.month().as_u8());
    key.push('-');
    push_padded_two(&mut key, *period_end.day().as_u8());
    key.push(':');
    key.push_str(suffix);
    key
}

fn infer_market_from_symbol(symbol: &str) -> KnownMarket {
    let trimmed = symbol.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() == 6_usize && bytes.first().is_some_and(u8::is_ascii_digit) {
        return KnownMarket::Kr;
    }
    if bytes.iter().any(u8::is_ascii_alphabetic) {
        return KnownMarket::Us;
    }
    KnownMarket::Kr
}

fn section_matches_market(section: &str, market: KnownMarket) -> bool {
    let Some(rest) = section.strip_prefix(KEY_PREFIX) else {
        return false;
    };
    let Some((symbol, _tail)) = rest.split_once(':') else {
        return false;
    };
    infer_market_from_symbol(symbol) == market
}

fn put_source(out: &mut Encoder, source: FinancialSource) {
    out.push(match source {
        FinancialSource::Dart => "dart",
        FinancialSource::SecEdgar => "sec_edgar",
    });
}

fn take_source(input: &mut Decoder<'_>) -> rusqlite::Result<FinancialSource> {
    match input.next()? {
        "dart" => Ok(FinancialSource::Dart),
        "sec_edgar" => Ok(FinancialSource::SecEdgar),
        _ => Err(invalid(())),
    }
}

fn put_unit(out: &mut Encoder, unit: FinancialUnit) {
    match unit {
        FinancialUnit::Currency(currency) => {
            out.push("currency");
            put_currency(out, currency);
        }
        FinancialUnit::Percent => out.push("percent"),
        FinancialUnit::Multiple => out.push("multiple"),
        FinancialUnit::Count => out.push("count"),
    }
}

fn take_unit(input: &mut Decoder<'_>) -> rusqlite::Result<FinancialUnit> {
    match input.next()? {
        "currency" => Ok(FinancialUnit::Currency(take_currency(input)?)),
        "percent" => Ok(FinancialUnit::Percent),
        "multiple" => Ok(FinancialUnit::Multiple),
        "count" => Ok(FinancialUnit::Count),
        _ => Err(invalid(())),
    }
}

fn put_fact(out: &mut Encoder, fact: &FinancialFact) {
    out.push(&fact.value().amount().as_decimal().to_string());
    put_unit(out, fact.unit());
    put_date(out, fact.as_of());
    put_source(out, fact.source());
}

fn take_fact(input: &mut Decoder<'_>) -> rusqlite::Result<FinancialFact> {
    let amount = Amount::parse(&AmountInput::new(input.next()?)).map_err(invalid)?;
    let unit = take_unit(input)?;
    let as_of = take_date(input)?;
    let source = take_source(input)?;
    Ok(FinancialFact::new(
        MetricValue::new(amount),
        unit,
        as_of,
        source,
    ))
}

fn put_statement(out: &mut Encoder, statement: &FinancialStatement) {
    out.push(statement.symbol().as_str());
    put_date(out, statement.period_end());
    out.push_usize(statement.lines().len());
    for line in statement.lines() {
        out.push(line.label().as_untrusted_str());
        put_fact(out, line.fact());
    }
}

fn take_statement(input: &mut Decoder<'_>) -> rusqlite::Result<FinancialStatement> {
    let symbol = Symbol::try_new(input.next()?).map_err(invalid)?;
    let period_end = take_date(input)?;
    let count = input.next_usize()?;
    if count > 4_096_usize {
        return Err(invalid(()));
    }
    let mut lines = Vec::with_capacity(count);
    for _ in 0..count {
        let label = UntrustedText::try_new(input.next()?).map_err(invalid)?;
        let fact = take_fact(input)?;
        lines.push(FinancialLine::new(label, fact));
    }
    Ok(FinancialStatement::new(symbol, period_end, lines))
}

fn encode_statements(entry: &CachedFundamentals<Vec<FinancialStatement>>) -> String {
    let mut out = Encoder::new();
    out.push(STATEMENTS_TAG);
    match entry {
        CachedFundamentals::Available(statements) => {
            out.push("available");
            out.push_usize(statements.len());
            for statement in statements {
                put_statement(&mut out, statement);
            }
        }
        CachedFundamentals::NoData { recorded_at } => {
            out.push("no_data");
            match recorded_at {
                Some(at) => {
                    out.push("some");
                    put_timestamp(&mut out, *at);
                }
                None => out.push("none"),
            }
        }
    }
    out.finish()
}

fn decode_statements(
    payload: &str,
) -> rusqlite::Result<CachedFundamentals<Vec<FinancialStatement>>> {
    let mut input = Decoder::new(payload);
    if input.next()? != STATEMENTS_TAG {
        return Err(invalid(()));
    }
    let entry = match input.next()? {
        "available" => {
            let count = input.next_usize()?;
            if count > 256_usize {
                return Err(invalid(()));
            }
            let mut statements = Vec::with_capacity(count);
            for _ in 0..count {
                statements.push(take_statement(&mut input)?);
            }
            CachedFundamentals::Available(statements)
        }
        "no_data" => {
            let recorded_at = match input.next()? {
                "some" => Some(take_timestamp(&mut input)?),
                "none" => None,
                _ => return Err(invalid(())),
            };
            CachedFundamentals::NoData { recorded_at }
        }
        _ => return Err(invalid(())),
    };
    input.finish()?;
    Ok(entry)
}

fn encode_share_count(entry: &CachedFundamentals<FinancialFact>) -> String {
    let mut out = Encoder::new();
    out.push(SHARE_COUNT_TAG);
    match entry {
        CachedFundamentals::Available(fact) => {
            out.push("available");
            put_fact(&mut out, fact);
        }
        CachedFundamentals::NoData { recorded_at } => {
            out.push("no_data");
            match recorded_at {
                Some(at) => {
                    out.push("some");
                    put_timestamp(&mut out, *at);
                }
                None => out.push("none"),
            }
        }
    }
    out.finish()
}

fn decode_share_count(payload: &str) -> rusqlite::Result<CachedFundamentals<FinancialFact>> {
    let mut input = Decoder::new(payload);
    if input.next()? != SHARE_COUNT_TAG {
        return Err(invalid(()));
    }
    let entry = match input.next()? {
        "available" => CachedFundamentals::Available(take_fact(&mut input)?),
        "no_data" => {
            let recorded_at = match input.next()? {
                "some" => Some(take_timestamp(&mut input)?),
                "none" => None,
                _ => return Err(invalid(())),
            };
            CachedFundamentals::NoData { recorded_at }
        }
        _ => return Err(invalid(())),
    };
    input.finish()?;
    Ok(entry)
}

fn list_fundamentals_sections(db: &rusqlite::Transaction<'_>) -> rusqlite::Result<Vec<String>> {
    let mut stmt = db.prepare(sql::LIST_FUNDAMENTALS_SECTIONS)?;
    stmt.query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()
}

fn delete_market_sections(
    db: &rusqlite::Transaction<'_>,
    market: KnownMarket,
) -> rusqlite::Result<WriteCompleted> {
    let keys = list_fundamentals_sections(db)?;
    for key in keys
        .into_iter()
        .filter(|key| section_matches_market(key, market))
    {
        db.execute(sql::DELETE_SECTION, [&key])?;
    }
    Ok(WriteCompleted)
}

impl FundamentalsCacheRepository for SqliteRepositories {
    async fn load_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<Option<CachedFundamentals<Vec<FinancialStatement>>>, SystemPortError> {
        let key = section_key(symbol, period_end, "statements");
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .read(move |db| {
                let raw: Option<String> = db
                    .query_row(sql::LOAD, [&key], |row| row.get(0))
                    .optional()?;
                raw.as_deref().map(decode_statements).transpose()
            })
            .await
    }

    async fn save_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<Vec<FinancialStatement>>,
    ) -> Result<WriteCompleted, SystemPortError> {
        let key = section_key(symbol, period_end, "statements");
        let encoded = encode_statements(entry);
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .write(move |db| {
                db.execute(sql::SAVE, rusqlite::params![key, encoded])?;
                Ok(WriteCompleted)
            })
            .await
    }

    async fn delete_statements(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<WriteCompleted, SystemPortError> {
        let key = section_key(symbol, period_end, "statements");
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .write(move |db| {
                db.execute(sql::DELETE_SECTION, [&key])?;
                Ok(WriteCompleted)
            })
            .await
    }

    async fn load_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<Option<CachedFundamentals<FinancialFact>>, SystemPortError> {
        let key = section_key(symbol, period_end, "share_count");
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .read(move |db| {
                let raw: Option<String> = db
                    .query_row(sql::LOAD, [&key], |row| row.get(0))
                    .optional()?;
                raw.as_deref().map(decode_share_count).transpose()
            })
            .await
    }

    async fn save_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
        entry: &CachedFundamentals<FinancialFact>,
    ) -> Result<WriteCompleted, SystemPortError> {
        let key = section_key(symbol, period_end, "share_count");
        let encoded = encode_share_count(entry);
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .write(move |db| {
                db.execute(sql::SAVE, rusqlite::params![key, encoded])?;
                Ok(WriteCompleted)
            })
            .await
    }

    async fn delete_share_count(
        &self,
        symbol: &Symbol,
        period_end: CalendarDate,
    ) -> Result<WriteCompleted, SystemPortError> {
        let key = section_key(symbol, period_end, "share_count");
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .write(move |db| {
                db.execute(sql::DELETE_SECTION, [&key])?;
                Ok(WriteCompleted)
            })
            .await
    }

    async fn clear_all(&self) -> Result<WriteCompleted, SystemPortError> {
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .write(|db| {
                db.execute(sql::CLEAR_FUNDAMENTALS, [])?;
                Ok(WriteCompleted)
            })
            .await
    }

    async fn clear_market(&self, market: KnownMarket) -> Result<WriteCompleted, SystemPortError> {
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .write(move |db| delete_market_sections(db, market))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::FundamentalsCacheRepository;
    use crate::{
        Database, DatabasePath, SharedDatabase, SqliteRepositories,
        tests::{Fixture, clock, key, runtime},
    };
    use application::{
        CachedFundamentals, DashboardCache, DashboardCacheDocument, DashboardCacheKey,
        FinancialFact, FinancialLine, FinancialSource, FinancialStatement, FinancialUnit,
        MetricValue,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, Currency, DayNumber, KnownMarket,
        MonthNumber, Nanosecond, OffsetSeconds, Symbol, Timestamp, UnixSeconds, UntrustedText,
    };

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn stamp(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }

    fn fact(raw: &str, unit: FinancialUnit, source: FinancialSource) -> FinancialFact {
        FinancialFact::new(
            MetricValue::new(Amount::parse(&AmountInput::new(raw)).expect("수")),
            unit,
            date(2025, 12, 31),
            source,
        )
    }

    fn sample_kr_statements(
        kr_sym: &Symbol,
        period: CalendarDate,
    ) -> CachedFundamentals<Vec<FinancialStatement>> {
        CachedFundamentals::Available(vec![FinancialStatement::new(
            kr_sym.clone(),
            period,
            vec![
                FinancialLine::new(
                    UntrustedText::try_new("매출액").expect("항목"),
                    fact(
                        "300000000000000",
                        FinancialUnit::Currency(Currency::Krw),
                        FinancialSource::Dart,
                    ),
                ),
                FinancialLine::new(
                    UntrustedText::try_new("영업손실").expect("항목"),
                    fact("-12345.67", FinancialUnit::Percent, FinancialSource::Dart),
                ),
                FinancialLine::new(
                    UntrustedText::try_new("배수").expect("항목"),
                    fact("12.5", FinancialUnit::Multiple, FinancialSource::Dart),
                ),
            ],
        )])
    }

    fn sample_us_statements(
        us_sym: &Symbol,
        period: CalendarDate,
    ) -> CachedFundamentals<Vec<FinancialStatement>> {
        CachedFundamentals::Available(vec![FinancialStatement::new(
            us_sym.clone(),
            period,
            vec![FinancialLine::new(
                UntrustedText::try_new("Revenue").expect("항목"),
                fact(
                    "391035000000",
                    FinancialUnit::Currency(Currency::Usd),
                    FinancialSource::SecEdgar,
                ),
            )],
        )])
    }

    fn sample_us_share() -> CachedFundamentals<FinancialFact> {
        CachedFundamentals::Available(fact(
            "15400000000",
            FinancialUnit::Count,
            FinancialSource::SecEdgar,
        ))
    }

    fn sample_no_data() -> CachedFundamentals<FinancialFact> {
        CachedFundamentals::NoData {
            recorded_at: Some(stamp(1_700_000_123)),
        }
    }

    async fn seed_and_reopen(
        repo: &SqliteRepositories,
        shared: &SharedDatabase,
        path: &DatabasePath,
    ) {
        let kr_sym = Symbol::try_new("005930").expect("국내");
        let us_sym = Symbol::try_new("AAPL").expect("미국");
        let period = date(2025, 12, 31);
        shared
            .install(Database::open(path, &key(), &clock()).expect("열기"))
            .await;
        repo.save_dashboard_section(
            DashboardCacheKey::Holdings,
            DashboardCacheDocument::new(String::from("keep-holdings")),
        )
        .await
        .expect("리서치 저장");
        repo.save_statements(&kr_sym, period, &sample_kr_statements(&kr_sym, period))
            .await
            .expect("국내 재무 저장");
        repo.save_statements(&us_sym, period, &sample_us_statements(&us_sym, period))
            .await
            .expect("미국 재무 저장");
        repo.save_share_count(&us_sym, period, &sample_us_share())
            .await
            .expect("미국 주식수 저장");
        repo.save_share_count(&kr_sym, period, &sample_no_data())
            .await
            .expect("국내 미존재 저장");
        shared.close().await.expect("닫기");
        shared
            .install(Database::open(path, &key(), &clock()).expect("재오픈"))
            .await;
    }

    async fn assert_reopened_reads(repo: &SqliteRepositories) {
        let kr_sym = Symbol::try_new("005930").expect("국내");
        let us_sym = Symbol::try_new("AAPL").expect("미국");
        let period = date(2025, 12, 31);
        assert_eq!(
            repo.load_statements(&kr_sym, period).await.expect("국내"),
            Some(sample_kr_statements(&kr_sym, period))
        );
        assert_eq!(
            repo.load_statements(&us_sym, period).await.expect("미국"),
            Some(sample_us_statements(&us_sym, period))
        );
        assert_eq!(
            repo.load_share_count(&us_sym, period)
                .await
                .expect("주식수"),
            Some(sample_us_share())
        );
        assert_eq!(
            repo.load_share_count(&kr_sym, period)
                .await
                .expect("미존재"),
            Some(sample_no_data())
        );
    }

    async fn assert_market_and_full_clear(repo: &SqliteRepositories) {
        let kr_sym = Symbol::try_new("005930").expect("국내");
        let us_sym = Symbol::try_new("AAPL").expect("미국");
        let period = date(2025, 12, 31);
        repo.clear_market(KnownMarket::Kr)
            .await
            .expect("국내만 비우기");
        assert_eq!(
            repo.load_statements(&kr_sym, period).await.expect("삭제"),
            None
        );
        assert_eq!(
            repo.load_share_count(&kr_sym, period).await.expect("삭제"),
            None
        );
        assert_eq!(
            repo.load_statements(&us_sym, period).await.expect("유지"),
            Some(sample_us_statements(&us_sym, period))
        );
        assert_eq!(
            repo.load_share_count(&us_sym, period).await.expect("유지"),
            Some(sample_us_share())
        );
        repo.clear_all().await.expect("전체 비우기");
        assert_eq!(
            repo.load_statements(&us_sym, period).await.expect("삭제"),
            None
        );
        assert_eq!(
            repo.dashboard_section(DashboardCacheKey::Holdings)
                .await
                .expect("리서치 보존")
                .as_ref()
                .map(DashboardCacheDocument::as_str),
            Some("keep-holdings")
        );
    }

    #[test]
    fn fundamentals_cache_roundtrips_all_variants_across_reopen_and_clears_without_touching_research()
     {
        let fixture = Fixture::new();
        let path = DatabasePath::new(fixture.path());
        runtime().block_on(async {
            let shared = SharedDatabase::new();
            let repo = SqliteRepositories::new(shared.clone());
            seed_and_reopen(&repo, &shared, &path).await;
            assert_reopened_reads(&repo).await;
            assert_market_and_full_clear(&repo).await;
        });
    }
}
