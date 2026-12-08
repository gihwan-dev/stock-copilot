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
    let mut key = String::from(KEY_PREFIX);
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
    use super::{
        FundamentalsCacheRepository, SHARE_COUNT_TAG, STATEMENTS_TAG, decode_share_count,
        decode_statements, encode_share_count, encode_statements, infer_market_from_symbol,
        push_padded_two, push_padded_year, section_key, section_matches_market,
    };
    use crate::{
        Database, DatabasePath, SharedDatabase, SqliteRepositories,
        estimates::codec::Encoder,
        tests::{Fixture, clock, key, runtime},
    };
    use application::{
        CachedFundamentals, DashboardCache, DashboardCacheDocument, DashboardCacheKey,
        FinancialFact, FinancialLine, FinancialSource, FinancialStatement, FinancialUnit,
        MetricValue, RetryDelay, SystemFailure, SystemPort, SystemPortError,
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

    #[test]
    fn date_padding_and_section_keys_handle_boundary_values() {
        let format_year = |year: i32| {
            let mut buf = String::new();
            push_padded_year(&mut buf, year);
            buf
        };
        assert_eq!(format_year(-45_i32), "-0045");
        assert_eq!(format_year(0_i32), "0000");
        assert_eq!(format_year(99_i32), "0099");
        assert_eq!(format_year(999_i32), "0999");
        assert_eq!(format_year(1_000_i32), "1000");
        assert_eq!(format_year(2_025_i32), "2025");

        let format_two = |value: u8| {
            let mut buf = String::new();
            push_padded_two(&mut buf, value);
            buf
        };
        assert_eq!(format_two(1_u8), "01");
        assert_eq!(format_two(9_u8), "09");
        assert_eq!(format_two(10_u8), "10");
        assert_eq!(format_two(31_u8), "31");

        let sym = Symbol::try_new("005930").expect("종목");
        assert_eq!(
            section_key(&sym, date(99_i32, 9_u8, 9_u8), "statements"),
            "fundamentals:v1:005930:0099-09-09:statements"
        );
        assert_eq!(
            section_key(&sym, date(1_000_i32, 10_u8, 10_u8), "share_count"),
            "fundamentals:v1:005930:1000-10-10:share_count"
        );
        assert_eq!(
            section_key(&sym, date(2_025_i32, 1_u8, 9_u8), "statements"),
            "fundamentals:v1:005930:2025-01-09:statements"
        );
        assert_eq!(
            section_key(&sym, date(2_025_i32, 10_u8, 1_u8), "statements"),
            "fundamentals:v1:005930:2025-10-01:statements"
        );
    }

    #[test]
    fn market_inference_and_section_matching_cover_all_symbol_shapes() {
        assert_eq!(infer_market_from_symbol("005930"), KnownMarket::Kr);
        assert_eq!(infer_market_from_symbol(" 005930 "), KnownMarket::Kr);
        assert_eq!(infer_market_from_symbol("00593K"), KnownMarket::Kr);
        assert_eq!(infer_market_from_symbol("12345"), KnownMarket::Kr);
        assert_eq!(infer_market_from_symbol("1234567"), KnownMarket::Kr);
        assert_eq!(infer_market_from_symbol("1234A"), KnownMarket::Us);
        assert_eq!(infer_market_from_symbol("123456A"), KnownMarket::Us);
        assert_eq!(infer_market_from_symbol("A05930"), KnownMarket::Us);
        assert_eq!(infer_market_from_symbol("AAPL"), KnownMarket::Us);
        assert_eq!(infer_market_from_symbol("BRK.B"), KnownMarket::Us);

        assert!(section_matches_market(
            "fundamentals:v1:005930:2025-12-31:statements",
            KnownMarket::Kr
        ));
        assert!(!section_matches_market(
            "fundamentals:v1:005930:2025-12-31:statements",
            KnownMarket::Us
        ));
        assert!(section_matches_market(
            "fundamentals:v1:AAPL:2025-12-31:share_count",
            KnownMarket::Us
        ));
        assert!(!section_matches_market(
            "fundamentals:v1:AAPL:2025-12-31:share_count",
            KnownMarket::Kr
        ));
        assert!(!section_matches_market("Holdings", KnownMarket::Kr));
        assert!(!section_matches_market("Holdings", KnownMarket::Us));
        assert!(!section_matches_market(
            "fundamentals:v1:005930",
            KnownMarket::Kr
        ));
        assert!(!section_matches_market(
            "fundamentals:v1:AAPL",
            KnownMarket::Us
        ));
    }

    async fn assert_no_data_roundtrips(
        repo: &SqliteRepositories,
        kr_b: &Symbol,
        period: CalendarDate,
    ) {
        let stmt_some = CachedFundamentals::NoData {
            recorded_at: Some(stamp(1_700_000_555)),
        };
        let stmt_none: CachedFundamentals<Vec<FinancialStatement>> =
            CachedFundamentals::NoData { recorded_at: None };
        let share_none = CachedFundamentals::NoData { recorded_at: None };

        repo.save_statements(kr_b, period, &stmt_some)
            .await
            .expect("저장");
        assert_eq!(
            repo.load_statements(kr_b, period).await.expect("조회"),
            Some(stmt_some)
        );
        repo.save_statements(kr_b, period, &stmt_none)
            .await
            .expect("none 저장");
        assert_eq!(
            repo.load_statements(kr_b, period).await.expect("none 조회"),
            Some(stmt_none)
        );
        repo.save_share_count(kr_b, period, &share_none)
            .await
            .expect("저장");
        assert_eq!(
            repo.load_share_count(kr_b, period).await.expect("조회"),
            Some(share_none)
        );
    }

    #[test]
    fn delete_statements_and_share_count_are_scoped_and_no_data_roundtrips_for_both() {
        let fixture = Fixture::new();
        let path = DatabasePath::new(fixture.path());
        let kr_a = Symbol::try_new("005930").expect("삼성");
        let kr_b = Symbol::try_new("000660").expect("하이닉스");
        let period = date(2_025_i32, 12_u8, 31_u8);
        runtime().block_on(async {
            let shared = SharedDatabase::new();
            let repo = SqliteRepositories::new(shared.clone());
            shared
                .install(Database::open(&path, &key(), &clock()).expect("열기"))
                .await;

            let stmt_a = sample_kr_statements(&kr_a, period);
            let share_a = sample_us_share();
            repo.save_statements(&kr_a, period, &stmt_a)
                .await
                .expect("저장");
            repo.save_share_count(&kr_a, period, &share_a)
                .await
                .expect("저장");
            assert_no_data_roundtrips(&repo, &kr_b, period).await;

            repo.delete_statements(&kr_a, period)
                .await
                .expect("재무 삭제");
            assert_eq!(
                repo.load_statements(&kr_a, period).await.expect("삭제됨"),
                None
            );
            assert_eq!(
                repo.load_share_count(&kr_a, period).await.expect("유지됨"),
                Some(share_a)
            );
            assert_eq!(
                repo.load_statements(&kr_b, period)
                    .await
                    .expect("타종목 유지"),
                Some(CachedFundamentals::NoData { recorded_at: None })
            );

            repo.delete_share_count(&kr_a, period)
                .await
                .expect("주식수 삭제");
            assert_eq!(
                repo.load_share_count(&kr_a, period).await.expect("삭제됨"),
                None
            );
            assert_eq!(
                repo.load_share_count(&kr_b, period).await.expect("유지됨"),
                Some(CachedFundamentals::NoData { recorded_at: None })
            );
        });
    }

    #[test]
    fn decoder_rejects_corrupt_tags_variants_units_sources_and_trailing_bytes() {
        let mut bad_tag = Encoder::new();
        bad_tag.push("wrong-tag");
        decode_statements(&bad_tag.finish()).expect_err("잘못된 태그");

        let mut bad_share_tag = Encoder::new();
        bad_share_tag.push("wrong-tag");
        decode_share_count(&bad_share_tag.finish()).expect_err("잘못된 태그");

        let mut bad_stmt_variant = Encoder::new();
        bad_stmt_variant.push(STATEMENTS_TAG);
        bad_stmt_variant.push("unknown");
        decode_statements(&bad_stmt_variant.finish()).expect_err("미지 variant");

        let mut bad_share_variant = Encoder::new();
        bad_share_variant.push(SHARE_COUNT_TAG);
        bad_share_variant.push("unknown");
        decode_share_count(&bad_share_variant.finish()).expect_err("미지 variant");

        let mut bad_stmt_nodata = Encoder::new();
        bad_stmt_nodata.push(STATEMENTS_TAG);
        bad_stmt_nodata.push("no_data");
        bad_stmt_nodata.push("maybe");
        decode_statements(&bad_stmt_nodata.finish()).expect_err("미지 no_data");

        let mut bad_share_nodata = Encoder::new();
        bad_share_nodata.push(SHARE_COUNT_TAG);
        bad_share_nodata.push("no_data");
        bad_share_nodata.push("maybe");
        decode_share_count(&bad_share_nodata.finish()).expect_err("미지 no_data");

        let mut bad_unit = Encoder::new();
        bad_unit.push(SHARE_COUNT_TAG);
        bad_unit.push("available");
        bad_unit.push("100");
        bad_unit.push("bad_unit");
        decode_share_count(&bad_unit.finish()).expect_err("미지 unit");

        let mut bad_source = Encoder::new();
        bad_source.push(SHARE_COUNT_TAG);
        bad_source.push("available");
        bad_source.push("100");
        bad_source.push("count");
        bad_source.push("2025");
        bad_source.push("12");
        bad_source.push("31");
        bad_source.push("unknown_source");
        decode_share_count(&bad_source.finish()).expect_err("미지 source");

        let mut trailing_share = encode_share_count(&sample_us_share());
        trailing_share.push_str("1:x");
        decode_share_count(&trailing_share).expect_err("후행 바이트");
        let mut trailing_stmt =
            encode_statements(&CachedFundamentals::NoData { recorded_at: None });
        trailing_stmt.push_str("1:x");
        decode_statements(&trailing_stmt).expect_err("후행 바이트");
    }

    #[test]
    fn decoder_enforces_exact_statement_and_line_count_limits() {
        let sym = Symbol::try_new("005930").expect("종목");
        let period = date(2_025_i32, 12_u8, 31_u8);
        let max_stmts = CachedFundamentals::Available(vec![
            FinancialStatement::new(
                sym.clone(),
                period,
                Vec::new()
            );
            256_usize
        ]);
        let encoded_256 = encode_statements(&max_stmts);
        assert_eq!(
            decode_statements(&encoded_256).expect("256 허용"),
            max_stmts
        );

        let mut over_stmts = Encoder::new();
        over_stmts.push(STATEMENTS_TAG);
        over_stmts.push("available");
        over_stmts.push_usize(257_usize);
        decode_statements(&over_stmts.finish()).expect_err("257 거부");

        let single_line = FinancialLine::new(
            UntrustedText::try_new("매출액").expect("항목"),
            fact("1", FinancialUnit::Count, FinancialSource::Dart),
        );
        let max_lines = CachedFundamentals::Available(vec![FinancialStatement::new(
            sym,
            period,
            vec![single_line; 4_096_usize],
        )]);
        let encoded_4096 = encode_statements(&max_lines);
        assert_eq!(
            decode_statements(&encoded_4096).expect("4096 허용"),
            max_lines
        );

        let mut over_lines = Encoder::new();
        over_lines.push(STATEMENTS_TAG);
        over_lines.push("available");
        over_lines.push_usize(1_usize);
        over_lines.push("005930");
        over_lines.push("2025");
        over_lines.push("12");
        over_lines.push("31");
        over_lines.push_usize(4_097_usize);
        decode_statements(&over_lines.finish()).expect_err("4097 거부");
    }

    #[test]
    fn unopened_database_returns_unavailable_for_all_fundamentals_cache_methods() {
        let expected = SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::Unavailable(RetryDelay::Unknown),
        );
        let sym = Symbol::try_new("005930").expect("종목");
        let period = date(2025, 12, 31);
        runtime().block_on(async {
            let repo = SqliteRepositories::new(SharedDatabase::new());
            assert_eq!(repo.load_statements(&sym, period).await, Err(expected));
            assert_eq!(
                repo.save_statements(&sym, period, &sample_kr_statements(&sym, period))
                    .await,
                Err(expected)
            );
            assert_eq!(repo.delete_statements(&sym, period).await, Err(expected));
            assert_eq!(repo.load_share_count(&sym, period).await, Err(expected));
            assert_eq!(
                repo.save_share_count(&sym, period, &sample_us_share())
                    .await,
                Err(expected)
            );
            assert_eq!(repo.delete_share_count(&sym, period).await, Err(expected));
            assert_eq!(repo.clear_all().await, Err(expected));
            assert_eq!(repo.clear_market(KnownMarket::Kr).await, Err(expected));
        });
    }
}
