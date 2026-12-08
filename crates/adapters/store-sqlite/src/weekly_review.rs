use crate::estimates::codec::{Decoder, Encoder, invalid};
use crate::{SqliteRepositories, shared::opened, sql::dashboard_research as sql};
use application::{
    AnalysisFailure, StoredScorecardUpdate, StoredWeeklyFinding, StoredWeeklyFindings,
    StoredWeeklyNarrative, StoredWeeklyReview, SystemPort, SystemPortError, WeeklyHoldingCount,
    WeeklyReviewCard, WeeklyReviewCards, WeeklyReviewReader, WriteCompleted,
};
use domain::{
    CalendarDate, CalendarYear, DayNumber, ExcludedSecurityType, MonthNumber, SectorId, Symbol,
    UntrustedText,
};
use rusqlite::OptionalExtension;

const SECTION_KEY: &str = "weekly_review";
const SCHEMA_VERSION: &str = "v1";

const fn encode_security_type(kind: ExcludedSecurityType) -> &'static str {
    match kind {
        ExcludedSecurityType::Stock => "stock",
        ExcludedSecurityType::ForeignStock => "foreign_stock",
        ExcludedSecurityType::DepositaryReceipt => "depositary_receipt",
        ExcludedSecurityType::InfrastructureFund => "infrastructure_fund",
        ExcludedSecurityType::Reit => "reit",
        ExcludedSecurityType::Etf => "etf",
        ExcludedSecurityType::ForeignEtf => "foreign_etf",
        ExcludedSecurityType::Etn => "etn",
        ExcludedSecurityType::StockWarrants => "stock_warrants",
    }
}

fn decode_security_type(raw: &str) -> rusqlite::Result<ExcludedSecurityType> {
    match raw {
        "stock" => Ok(ExcludedSecurityType::Stock),
        "foreign_stock" => Ok(ExcludedSecurityType::ForeignStock),
        "depositary_receipt" => Ok(ExcludedSecurityType::DepositaryReceipt),
        "infrastructure_fund" => Ok(ExcludedSecurityType::InfrastructureFund),
        "reit" => Ok(ExcludedSecurityType::Reit),
        "etf" => Ok(ExcludedSecurityType::Etf),
        "foreign_etf" => Ok(ExcludedSecurityType::ForeignEtf),
        "etn" => Ok(ExcludedSecurityType::Etn),
        "stock_warrants" => Ok(ExcludedSecurityType::StockWarrants),
        _ => Err(invalid(())),
    }
}

const fn encode_failure(failure: AnalysisFailure) -> &'static str {
    match failure {
        AnalysisFailure::Interrupted => "interrupted",
        AnalysisFailure::Unavailable => "unavailable",
        AnalysisFailure::Rejected => "rejected",
    }
}

fn decode_failure(raw: &str) -> rusqlite::Result<AnalysisFailure> {
    match raw {
        "interrupted" => Ok(AnalysisFailure::Interrupted),
        "unavailable" => Ok(AnalysisFailure::Unavailable),
        "rejected" => Ok(AnalysisFailure::Rejected),
        _ => Err(invalid(())),
    }
}

fn encode_finding(out: &mut Encoder, finding: &StoredWeeklyFinding) {
    match finding {
        StoredWeeklyFinding::InstrumentCap(symbol) => {
            out.push("instrument_cap");
            out.push(symbol.as_str());
        }
        StoredWeeklyFinding::InstrumentWarning(symbol) => {
            out.push("instrument_warning");
            out.push(symbol.as_str());
        }
        StoredWeeklyFinding::SectorCap(sector) => {
            out.push("sector_cap");
            out.push(sector.as_str());
        }
        StoredWeeklyFinding::ExcludedSector(sector) => {
            out.push("excluded_sector");
            out.push(sector.as_str());
        }
        StoredWeeklyFinding::ExcludedType(kind) => {
            out.push("excluded_type");
            out.push(encode_security_type(*kind));
        }
        StoredWeeklyFinding::ExcludedNonCommonShare => out.push("excluded_non_common_share"),
        StoredWeeklyFinding::SectorUnassignedHoldings(count) => {
            out.push("sector_unassigned_holdings");
            out.push_u32(*count.as_u32());
        }
        StoredWeeklyFinding::MinimumCash => out.push("minimum_cash"),
        StoredWeeklyFinding::ConcentrationWarning => out.push("concentration_warning"),
        StoredWeeklyFinding::ConcentrationUnavailable => out.push("concentration_unavailable"),
        StoredWeeklyFinding::UnresolvedPrinciples => out.push("unresolved_principles"),
        StoredWeeklyFinding::ValuationUnavailable => out.push("valuation_unavailable"),
    }
}

fn decode_finding(input: &mut Decoder<'_>) -> rusqlite::Result<StoredWeeklyFinding> {
    match input.next()? {
        "instrument_cap" => Ok(StoredWeeklyFinding::InstrumentCap(
            Symbol::try_new(input.next()?).map_err(invalid)?,
        )),
        "instrument_warning" => Ok(StoredWeeklyFinding::InstrumentWarning(
            Symbol::try_new(input.next()?).map_err(invalid)?,
        )),
        "sector_cap" => Ok(StoredWeeklyFinding::SectorCap(
            SectorId::try_new(input.next()?).map_err(invalid)?,
        )),
        "excluded_sector" => Ok(StoredWeeklyFinding::ExcludedSector(
            SectorId::try_new(input.next()?).map_err(invalid)?,
        )),
        "excluded_type" => Ok(StoredWeeklyFinding::ExcludedType(decode_security_type(
            input.next()?,
        )?)),
        "excluded_non_common_share" => Ok(StoredWeeklyFinding::ExcludedNonCommonShare),
        "sector_unassigned_holdings" => Ok(StoredWeeklyFinding::SectorUnassignedHoldings(
            WeeklyHoldingCount::new(input.next_u32()?),
        )),
        "minimum_cash" => Ok(StoredWeeklyFinding::MinimumCash),
        "concentration_warning" => Ok(StoredWeeklyFinding::ConcentrationWarning),
        "concentration_unavailable" => Ok(StoredWeeklyFinding::ConcentrationUnavailable),
        "unresolved_principles" => Ok(StoredWeeklyFinding::UnresolvedPrinciples),
        "valuation_unavailable" => Ok(StoredWeeklyFinding::ValuationUnavailable),
        _ => Err(invalid(())),
    }
}

fn encode_review(review: &StoredWeeklyReview) -> String {
    let mut out = Encoder::new();
    out.push(SCHEMA_VERSION);
    out.push_i32(*review.week.year().as_i32());
    out.push_u8(*review.week.month().as_u8());
    out.push_u8(*review.week.day().as_u8());
    match &review.findings {
        StoredWeeklyFindings::Checked(items) => {
            out.push("checked");
            out.push_usize(items.len());
            for item in items {
                encode_finding(&mut out, item);
            }
        }
        StoredWeeklyFindings::Unavailable(reason) => {
            out.push("unavailable");
            encode_finding(&mut out, reason);
        }
    }
    out.push(match review.scorecard {
        StoredScorecardUpdate::Refreshed => "refreshed",
        StoredScorecardUpdate::Failed => "failed",
    });
    match &review.narrative {
        StoredWeeklyNarrative::Written(text) => {
            out.push("written");
            out.push(text.as_untrusted_str());
        }
        StoredWeeklyNarrative::Missing(failure) => {
            out.push("missing");
            out.push(encode_failure(*failure));
        }
    }
    out.finish()
}

fn decode_review(payload: &str) -> rusqlite::Result<StoredWeeklyReview> {
    let mut input = Decoder::new(payload);
    if input.next()? != SCHEMA_VERSION {
        return Err(invalid(()));
    }
    let year = CalendarYear::new(input.next_i32()?);
    let month = MonthNumber::new(input.next_u8()?);
    let day = DayNumber::new(input.next_u8()?);
    let week = CalendarDate::from_parts(year, month, day).map_err(invalid)?;
    let findings = match input.next()? {
        "checked" => {
            let count = input.next_usize()?;
            let mut items = Vec::with_capacity(count.min(256));
            for _ in 0..count {
                items.push(decode_finding(&mut input)?);
            }
            StoredWeeklyFindings::Checked(items)
        }
        "unavailable" => StoredWeeklyFindings::Unavailable(decode_finding(&mut input)?),
        _ => return Err(invalid(())),
    };
    let scorecard = match input.next()? {
        "refreshed" => StoredScorecardUpdate::Refreshed,
        "failed" => StoredScorecardUpdate::Failed,
        _ => return Err(invalid(())),
    };
    let narrative = match input.next()? {
        "written" => {
            StoredWeeklyNarrative::Written(UntrustedText::try_new(input.next()?).map_err(invalid)?)
        }
        "missing" => StoredWeeklyNarrative::Missing(decode_failure(input.next()?)?),
        _ => return Err(invalid(())),
    };
    input.finish()?;
    Ok(StoredWeeklyReview {
        week,
        findings,
        scorecard,
        narrative,
    })
}

impl WeeklyReviewReader for SqliteRepositories {
    async fn latest_weekly_review(&self) -> Result<Option<StoredWeeklyReview>, SystemPortError> {
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .read(|db| {
                db.query_row(sql::LOAD, [SECTION_KEY], |row| row.get::<_, String>(0))
                    .optional()?
                    .map(|payload| decode_review(&payload))
                    .transpose()
            })
            .await
    }
}

impl WeeklyReviewCards for SqliteRepositories {
    async fn last_week(&self) -> Result<Option<CalendarDate>, SystemPortError> {
        Ok(self.latest_weekly_review().await?.map(|review| review.week))
    }

    async fn save(&self, card: &WeeklyReviewCard) -> Result<WriteCompleted, SystemPortError> {
        let stored = StoredWeeklyReview::from(card);
        let payload = encode_review(&stored);
        let guard = self.shared().read().await;
        opened(guard.as_ref(), SystemPort::Repository)?
            .write(move |db| {
                db.execute(sql::SAVE, rusqlite::params![SECTION_KEY, payload])?;
                Ok(WriteCompleted)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SqliteRepositories, StoredScorecardUpdate, StoredWeeklyFinding, StoredWeeklyFindings,
        StoredWeeklyNarrative, StoredWeeklyReview, WeeklyReviewCards, WeeklyReviewReader,
    };
    use crate::{
        Database, DatabasePath, SharedDatabase,
        tests::{Fixture, clock, key, runtime},
    };
    use application::{
        AnalysisFailure, RetryDelay, ScorecardUpdate, SystemFailure, SystemPort, SystemPortError,
        WeeklyFindings, WeeklyNarrative, WeeklyReviewCard,
    };
    use domain::{
        AllocationInstrument, CalendarDate, CalendarYear, DayNumber, ExcludedSecurityType,
        KnownMarket, MonthNumber, PolicyViolation, ResolvedOrderInstrument, SectorId, Symbol,
        UntrustedText,
    };

    fn date(day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(2026),
            MonthNumber::new(11),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn alloc_instrument(code: &str) -> AllocationInstrument {
        let symbol = Symbol::try_new(code).expect("종목");
        let resolved =
            ResolvedOrderInstrument::reported_by_broker(symbol, KnownMarket::Kr).expect("주문종목");
        AllocationInstrument::new(&resolved)
    }

    fn sample_checked_card() -> WeeklyReviewCard {
        WeeklyReviewCard {
            week: date(28),
            findings: WeeklyFindings::Checked(vec![
                PolicyViolation::InstrumentCap(alloc_instrument("005930")),
                PolicyViolation::SectorCap(SectorId::try_new("semis").expect("섹터")),
                PolicyViolation::ExcludedType(ExcludedSecurityType::Etf),
                PolicyViolation::ExcludedNonCommonShare,
                PolicyViolation::MinimumCash,
                PolicyViolation::ConcentrationWarning,
            ]),
            scorecard: ScorecardUpdate::Refreshed,
            narrative: WeeklyNarrative::Written(
                UntrustedText::try_new("한 종목 비중이 상한을 넘었습니다.").expect("문구"),
            ),
        }
    }

    fn expected_checked_review() -> StoredWeeklyReview {
        StoredWeeklyReview {
            week: date(28),
            findings: StoredWeeklyFindings::Checked(vec![
                StoredWeeklyFinding::InstrumentCap(Symbol::try_new("005930").expect("종목")),
                StoredWeeklyFinding::SectorCap(SectorId::try_new("semis").expect("섹터")),
                StoredWeeklyFinding::ExcludedType(ExcludedSecurityType::Etf),
                StoredWeeklyFinding::ExcludedNonCommonShare,
                StoredWeeklyFinding::MinimumCash,
                StoredWeeklyFinding::ConcentrationWarning,
            ]),
            scorecard: StoredScorecardUpdate::Refreshed,
            narrative: StoredWeeklyNarrative::Written(
                UntrustedText::try_new("한 종목 비중이 상한을 넘었습니다.").expect("문구"),
            ),
        }
    }

    #[test]
    fn weekly_review_card_persists_across_reopen_and_tracks_last_week() {
        let fixture = Fixture::new();
        let path = DatabasePath::new(fixture.path());
        runtime().block_on(async {
            let shared = SharedDatabase::new();
            let rows = SqliteRepositories::new(shared.clone());
            shared
                .install(Database::open(&path, &key(), &clock()).expect("열기"))
                .await;
            assert_eq!(rows.last_week().await.expect("비어 있음"), None);
            assert_eq!(rows.latest_weekly_review().await.expect("비어 있음"), None);

            rows.save(&sample_checked_card()).await.expect("저장");
            shared.close().await.expect("닫기");
            shared
                .install(Database::open(&path, &key(), &clock()).expect("재시작"))
                .await;

            assert_eq!(rows.last_week().await.expect("주차"), Some(date(28)));
            assert_eq!(
                rows.latest_weekly_review().await.expect("조회"),
                Some(expected_checked_review())
            );

            let unavailable = WeeklyReviewCard {
                week: date(29),
                findings: WeeklyFindings::Unavailable(PolicyViolation::UnresolvedPrinciples),
                scorecard: ScorecardUpdate::Failed(SystemPortError::new(
                    SystemPort::Repository,
                    SystemFailure::Unavailable(RetryDelay::Unknown),
                )),
                narrative: WeeklyNarrative::Missing(AnalysisFailure::Unavailable),
            };
            rows.save(&unavailable).await.expect("덮어쓰기");
            assert_eq!(
                rows.latest_weekly_review().await.expect("조회"),
                Some(StoredWeeklyReview {
                    week: date(29),
                    findings: StoredWeeklyFindings::Unavailable(
                        StoredWeeklyFinding::UnresolvedPrinciples
                    ),
                    scorecard: StoredScorecardUpdate::Failed,
                    narrative: StoredWeeklyNarrative::Missing(AnalysisFailure::Unavailable),
                })
            );
        });
    }
}
