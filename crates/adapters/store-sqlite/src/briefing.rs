use crate::estimates::codec::{
    Decoder, Encoder, invalid, put_date, put_money, put_ratio, put_timestamp, take_date,
    take_money, take_ratio, take_timestamp,
};
use crate::wake::{put_information_source, take_information_source};
use crate::{Database, sql::briefing as sql};
use application::{
    AccountNotice, BriefingEntry, BriefingFailure, BriefingOutcome, BriefingRecord,
    BriefingRepository, BriefingSource, EvidenceCoverage, EvidenceNumber, MarketFigures,
    MarketNote, ReplyCause, ReplyConflict, StructuredBriefing, StructuredBriefingRepository,
    SystemPortError, WriteCompleted,
};
use domain::{
    BriefingCauseKind, BriefingId, BriefingImportance, BriefingKind, BriefingRate, CauseCertainty,
    DisplayInstrumentName, FigureGap, HoldingFigures, ImportanceReason, KnownMarket, NormalizedUrl,
    RiskDisclosureKind, Symbol, TotalScope, UntrustedText,
};
use rusqlite::OptionalExtension;
use std::future::Future;

fn put_id(out: &mut Encoder, id: BriefingId) {
    out.push(match id.kind() {
        BriefingKind::Morning => "morning",
        BriefingKind::ClosingReview => "closing_review",
        BriefingKind::PreUsMarket => "pre_us_market",
    });
    put_date(out, id.date());
}

fn take_id(input: &mut Decoder<'_>) -> rusqlite::Result<BriefingId> {
    let kind = match input.next()? {
        "morning" => BriefingKind::Morning,
        "closing_review" => BriefingKind::ClosingReview,
        "pre_us_market" => BriefingKind::PreUsMarket,
        _ => return Err(invalid(())),
    };
    Ok(BriefingId::new(kind, take_date(input)?))
}

fn id_key(id: BriefingId) -> String {
    let mut out = Encoder::new();
    put_id(&mut out, id);
    out.finish()
}

const fn failure_tag(failure: BriefingFailure) -> &'static str {
    match failure {
        BriefingFailure::ProviderUnavailable => "provider_unavailable",
        BriefingFailure::IsolationRejected => "isolation_rejected",
        BriefingFailure::RateLimited => "rate_limited",
        BriefingFailure::EmptyResult => "empty_result",
        BriefingFailure::PromptRejected => "prompt_rejected",
        BriefingFailure::FormatRejected => "format_rejected",
    }
}

fn parse_failure(raw: &str) -> rusqlite::Result<BriefingFailure> {
    match raw {
        "provider_unavailable" => Ok(BriefingFailure::ProviderUnavailable),
        "isolation_rejected" => Ok(BriefingFailure::IsolationRejected),
        "rate_limited" => Ok(BriefingFailure::RateLimited),
        "empty_result" => Ok(BriefingFailure::EmptyResult),
        "prompt_rejected" => Ok(BriefingFailure::PromptRejected),
        "format_rejected" => Ok(BriefingFailure::FormatRejected),
        _ => Err(invalid(())),
    }
}

fn encode(record: &BriefingRecord) -> String {
    let mut out = Encoder::new();
    put_id(&mut out, record.id);
    put_timestamp(&mut out, record.finished_at);
    match &record.outcome {
        BriefingOutcome::Completed { body, sources } => {
            out.push("completed");
            out.push(body.as_untrusted_str());
            out.push_usize(sources.len());
            for source in sources {
                out.push(source.title.as_untrusted_str());
                match &source.url {
                    Some(url) => {
                        out.push("some");
                        out.push(url.as_str());
                    }
                    None => out.push("none"),
                }
                put_information_source(&mut out, &source.origin);
                put_timestamp(&mut out, source.observed_at);
            }
        }
        BriefingOutcome::Failed(failure) => {
            out.push("failed");
            out.push(failure_tag(*failure));
        }
    }
    out.finish()
}

fn text(raw: &str) -> rusqlite::Result<UntrustedText> {
    UntrustedText::try_new(raw).map_err(invalid)
}

fn take_source(input: &mut Decoder<'_>) -> rusqlite::Result<BriefingSource> {
    let title = text(input.next()?)?;
    let url = match input.next()? {
        "some" => Some(NormalizedUrl::try_new(input.next()?).map_err(invalid)?),
        "none" => None,
        _ => return Err(invalid(())),
    };
    let origin = take_information_source(input)?;
    let observed_at = take_timestamp(input)?;
    Ok(BriefingSource {
        title,
        url,
        origin,
        observed_at,
    })
}

const fn gap_tag(gap: FigureGap) -> &'static str {
    match gap {
        FigureGap::DailyChange => "daily_change",
        FigureGap::ExchangeRate => "exchange_rate",
        FigureGap::Valuation => "valuation",
        FigureGap::StaleAccount => "stale_account",
        FigureGap::MarketClosed => "market_closed",
        FigureGap::SessionUnknown => "session_unknown",
    }
}

fn take_gap(input: &mut Decoder<'_>) -> rusqlite::Result<FigureGap> {
    match input.next()? {
        "daily_change" => Ok(FigureGap::DailyChange),
        "exchange_rate" => Ok(FigureGap::ExchangeRate),
        "valuation" => Ok(FigureGap::Valuation),
        "stale_account" => Ok(FigureGap::StaleAccount),
        "market_closed" => Ok(FigureGap::MarketClosed),
        "session_unknown" => Ok(FigureGap::SessionUnknown),
        _ => Err(invalid(())),
    }
}

fn put_rate(out: &mut Encoder, rate: Result<BriefingRate, FigureGap>) {
    match rate {
        Ok(value) => {
            out.push("known");
            put_ratio(out, value.as_ratio());
        }
        Err(gap) => {
            out.push("gap");
            out.push(gap_tag(gap));
        }
    }
}

fn take_rate(input: &mut Decoder<'_>) -> rusqlite::Result<Result<BriefingRate, FigureGap>> {
    match input.next()? {
        "known" => Ok(Ok(BriefingRate::from_ratio(take_ratio(input)?))),
        "gap" => Ok(Err(take_gap(input)?)),
        _ => Err(invalid(())),
    }
}

const fn importance_tag(importance: BriefingImportance) -> &'static str {
    match importance {
        BriefingImportance::Warning => "warning",
        BriefingImportance::Caution => "caution",
        BriefingImportance::Reference => "reference",
    }
}

fn take_importance(input: &mut Decoder<'_>) -> rusqlite::Result<BriefingImportance> {
    match input.next()? {
        "warning" => Ok(BriefingImportance::Warning),
        "caution" => Ok(BriefingImportance::Caution),
        "reference" => Ok(BriefingImportance::Reference),
        _ => Err(invalid(())),
    }
}

const fn reason_tag(reason: ImportanceReason) -> &'static str {
    match reason {
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::RightsOffering) => "rights_offering",
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::CapitalReduction) => {
            "capital_reduction"
        }
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::Inquiry) => "inquiry",
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::TradingHalt) => "trading_halt",
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::Administrative) => "administrative",
        ImportanceReason::RiskDisclosure(RiskDisclosureKind::MaterialCorrection) => {
            "material_correction"
        }
        ImportanceReason::LargeContribution => "large_contribution",
        ImportanceReason::LargeMoveAndWeight => "large_move_and_weight",
        ImportanceReason::UnconfirmedMove => "unconfirmed_move",
        ImportanceReason::ExRights => "ex_rights",
        ImportanceReason::ConflictingReports => "conflicting_reports",
        ImportanceReason::NotableContribution => "notable_contribution",
        ImportanceReason::Routine => "routine",
    }
}

fn take_reason(input: &mut Decoder<'_>) -> rusqlite::Result<ImportanceReason> {
    Ok(match input.next()? {
        "rights_offering" => ImportanceReason::RiskDisclosure(RiskDisclosureKind::RightsOffering),
        "capital_reduction" => {
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::CapitalReduction)
        }
        "inquiry" => ImportanceReason::RiskDisclosure(RiskDisclosureKind::Inquiry),
        "trading_halt" => ImportanceReason::RiskDisclosure(RiskDisclosureKind::TradingHalt),
        "administrative" => ImportanceReason::RiskDisclosure(RiskDisclosureKind::Administrative),
        "material_correction" => {
            ImportanceReason::RiskDisclosure(RiskDisclosureKind::MaterialCorrection)
        }
        "large_contribution" => ImportanceReason::LargeContribution,
        "large_move_and_weight" => ImportanceReason::LargeMoveAndWeight,
        "unconfirmed_move" => ImportanceReason::UnconfirmedMove,
        "ex_rights" => ImportanceReason::ExRights,
        "conflicting_reports" => ImportanceReason::ConflictingReports,
        "notable_contribution" => ImportanceReason::NotableContribution,
        "routine" => ImportanceReason::Routine,
        _ => return Err(invalid(())),
    })
}

const fn cause_tag(kind: BriefingCauseKind) -> &'static str {
    match kind {
        BriefingCauseKind::Disclosure => "disclosure",
        BriefingCauseKind::Inquiry => "inquiry",
        BriefingCauseKind::ExDividend => "ex_dividend",
        BriefingCauseKind::News => "news",
        BriefingCauseKind::Supply => "supply",
        BriefingCauseKind::Market => "market",
    }
}

fn take_cause_kind(input: &mut Decoder<'_>) -> rusqlite::Result<BriefingCauseKind> {
    match input.next()? {
        "disclosure" => Ok(BriefingCauseKind::Disclosure),
        "inquiry" => Ok(BriefingCauseKind::Inquiry),
        "ex_dividend" => Ok(BriefingCauseKind::ExDividend),
        "news" => Ok(BriefingCauseKind::News),
        "supply" => Ok(BriefingCauseKind::Supply),
        "market" => Ok(BriefingCauseKind::Market),
        _ => Err(invalid(())),
    }
}

fn put_numbers(out: &mut Encoder, numbers: &[EvidenceNumber]) {
    out.push_usize(numbers.len());
    for number in numbers {
        out.push_usize(number.as_usize());
    }
}

fn take_number(input: &mut Decoder<'_>) -> rusqlite::Result<EvidenceNumber> {
    EvidenceNumber::try_new(input.next_usize()?).map_err(invalid)
}

fn take_numbers(input: &mut Decoder<'_>) -> rusqlite::Result<Vec<EvidenceNumber>> {
    let count = input.next_usize()?;
    let mut numbers = Vec::new();
    for _ in 0..count {
        numbers.push(take_number(input)?);
    }
    Ok(numbers)
}

fn put_optional(out: &mut Encoder, value: Option<&str>) {
    match value {
        Some(raw) => {
            out.push("some");
            out.push(raw);
        }
        None => out.push("none"),
    }
}

fn put_entry(out: &mut Encoder, entry: &BriefingEntry) {
    out.push(entry.symbol.as_str());
    put_optional(out, entry.name.as_ref().map(DisplayInstrumentName::as_str));
    put_optional(
        out,
        entry.summary.as_ref().map(UntrustedText::as_untrusted_str),
    );
    out.push(importance_tag(entry.importance));
    out.push(reason_tag(entry.reason));
    put_rate(out, entry.figures.change());
    put_rate(out, entry.figures.contribution());
    put_rate(out, entry.figures.weight());
    out.push(match entry.market {
        Some(KnownMarket::Kr) => "kr",
        Some(KnownMarket::Us) => "us",
        None => "other",
    });
    out.push(match entry.coverage {
        EvidenceCoverage::Collected => "collected",
        EvidenceCoverage::Skipped => "skipped",
    });
    out.push_usize(entry.causes.len());
    for cause in &entry.causes {
        out.push(cause_tag(cause.kind));
        out.push(cause.text.as_untrusted_str());
        out.push(match cause.certainty {
            CauseCertainty::Confirmed => "confirmed",
            CauseCertainty::Candidate => "candidate",
        });
        put_numbers(out, &cause.evidence);
    }
    out.push_usize(entry.conflicts.len());
    for conflict in &entry.conflicts {
        out.push_usize(conflict.first.as_usize());
        out.push_usize(conflict.second.as_usize());
    }
}

fn take_cause(input: &mut Decoder<'_>) -> rusqlite::Result<ReplyCause> {
    let kind = take_cause_kind(input)?;
    let body = text(input.next()?)?;
    let certainty = match input.next()? {
        "confirmed" => CauseCertainty::Confirmed,
        "candidate" => CauseCertainty::Candidate,
        _ => return Err(invalid(())),
    };
    Ok(ReplyCause {
        kind,
        text: body,
        certainty,
        evidence: take_numbers(input)?,
    })
}

fn take_entry(input: &mut Decoder<'_>) -> rusqlite::Result<BriefingEntry> {
    let symbol = Symbol::try_new(input.next()?).map_err(invalid)?;
    let name = match input.next()? {
        "some" => Some(DisplayInstrumentName::try_new(input.next()?).map_err(invalid)?),
        "none" => None,
        _ => return Err(invalid(())),
    };
    let summary = match input.next()? {
        "some" => Some(text(input.next()?)?),
        "none" => None,
        _ => return Err(invalid(())),
    };
    let importance = take_importance(input)?;
    let reason = take_reason(input)?;
    let change = take_rate(input)?;
    let contribution = take_rate(input)?;
    let weight = take_rate(input)?;
    let market = match input.next()? {
        "kr" => Some(KnownMarket::Kr),
        "us" => Some(KnownMarket::Us),
        "other" => None,
        _ => return Err(invalid(())),
    };
    let coverage = match input.next()? {
        "collected" => EvidenceCoverage::Collected,
        "skipped" => EvidenceCoverage::Skipped,
        _ => return Err(invalid(())),
    };
    let cause_count = input.next_usize()?;
    let mut causes = Vec::new();
    for _ in 0..cause_count {
        causes.push(take_cause(input)?);
    }
    let conflict_count = input.next_usize()?;
    let mut conflicts = Vec::new();
    for _ in 0..conflict_count {
        conflicts.push(ReplyConflict {
            first: take_number(input)?,
            second: take_number(input)?,
        });
    }
    Ok(BriefingEntry {
        figures: HoldingFigures::restore(symbol.clone(), change, contribution, weight),
        symbol,
        name,
        summary,
        causes,
        conflicts,
        importance,
        reason,
        market,
        coverage,
    })
}

fn put_sources(out: &mut Encoder, sources: &[BriefingSource]) {
    out.push_usize(sources.len());
    for source in sources {
        out.push(source.title.as_untrusted_str());
        put_optional(out, source.url.as_ref().map(NormalizedUrl::as_str));
        put_information_source(out, &source.origin);
        put_timestamp(out, source.observed_at);
    }
}

fn encode_structured(briefing: &StructuredBriefing) -> String {
    let mut out = Encoder::new();
    put_id(&mut out, briefing.id);
    put_timestamp(&mut out, briefing.finished_at);
    out.push("structured");
    out.push_usize(briefing.entries.len());
    for entry in &briefing.entries {
        put_entry(&mut out, entry);
    }
    out.push_usize(briefing.market.len());
    for note in &briefing.market {
        out.push(note.text.as_untrusted_str());
        put_numbers(&mut out, &note.evidence);
    }
    match briefing.total_daily {
        Ok(money) => {
            out.push("known");
            put_money(&mut out, money);
        }
        Err(gap) => {
            out.push("gap");
            out.push(gap_tag(gap));
        }
    }
    put_sources(&mut out, &briefing.sources);
    out.push(match briefing.scope {
        TotalScope::Whole => "whole",
        TotalScope::Partial => "partial",
    });
    match &briefing.market_figures {
        MarketFigures::Listed(lines) => {
            out.push("listed");
            out.push_usize(lines.len());
            for line in lines {
                out.push(line.as_untrusted_str());
            }
        }
        MarketFigures::Unavailable => out.push("unavailable"),
        MarketFigures::NotIncluded => out.push("not_included"),
    }
    out.push(match briefing.account {
        AccountNotice::Ready => "ready",
        AccountNotice::NotReceived => "not_received",
        AccountNotice::SyncFailed => "sync_failed",
        AccountNotice::AccessBlocked => "access_blocked",
        AccountNotice::NotConnected => "not_connected",
    });
    out.finish()
}

fn take_market_figures(input: &mut Decoder<'_>) -> rusqlite::Result<MarketFigures> {
    match input.next()? {
        "listed" => {
            let count = input.next_usize()?;
            let mut lines = Vec::new();
            for _ in 0..count {
                lines.push(text(input.next()?)?);
            }
            Ok(MarketFigures::Listed(lines))
        }
        "unavailable" => Ok(MarketFigures::Unavailable),
        "not_included" => Ok(MarketFigures::NotIncluded),
        _ => Err(invalid(())),
    }
}

fn take_structured(
    input: &mut Decoder<'_>,
    id: BriefingId,
    finished_at: domain::Timestamp,
) -> rusqlite::Result<StructuredBriefing> {
    let entry_count = input.next_usize()?;
    let mut entries = Vec::new();
    for _ in 0..entry_count {
        entries.push(take_entry(input)?);
    }
    let note_count = input.next_usize()?;
    let mut market = Vec::new();
    for _ in 0..note_count {
        market.push(MarketNote {
            text: text(input.next()?)?,
            evidence: take_numbers(input)?,
        });
    }
    let total_daily = match input.next()? {
        "known" => Ok(take_money(input)?),
        "gap" => Err(take_gap(input)?),
        _ => return Err(invalid(())),
    };
    let source_count = input.next_usize()?;
    let mut sources = Vec::new();
    for _ in 0..source_count {
        sources.push(take_source(input)?);
    }
    let scope = match input.next()? {
        "whole" => TotalScope::Whole,
        "partial" => TotalScope::Partial,
        _ => return Err(invalid(())),
    };
    let market_figures = take_market_figures(input)?;
    let account = match input.next()? {
        "ready" => AccountNotice::Ready,
        "not_received" => AccountNotice::NotReceived,
        "sync_failed" => AccountNotice::SyncFailed,
        "access_blocked" => AccountNotice::AccessBlocked,
        "not_connected" => AccountNotice::NotConnected,
        _ => return Err(invalid(())),
    };
    Ok(StructuredBriefing {
        id,
        finished_at,
        account,
        entries,
        market,
        market_figures,
        total_daily,
        scope,
        sources,
    })
}

enum Stored {
    Narrative(BriefingRecord),
    Structured(StructuredBriefing),
}

fn decode(payload: &str) -> rusqlite::Result<Stored> {
    let mut input = Decoder::new(payload);
    let id = take_id(&mut input)?;
    let finished_at = take_timestamp(&mut input)?;
    let outcome = match input.next()? {
        "structured" => {
            let briefing = take_structured(&mut input, id, finished_at)?;
            input.finish()?;
            return Ok(Stored::Structured(briefing));
        }
        "completed" => {
            let body = text(input.next()?)?;
            let count = input.next_usize()?;
            let mut sources = Vec::new();
            for _ in 0..count {
                sources.push(take_source(&mut input)?);
            }
            BriefingOutcome::Completed { body, sources }
        }
        "failed" => BriefingOutcome::Failed(parse_failure(input.next()?)?),
        _ => return Err(invalid(())),
    };
    input.finish()?;
    Ok(Stored::Narrative(BriefingRecord {
        id,
        finished_at,
        outcome,
    }))
}

fn load(connection: &rusqlite::Connection) -> rusqlite::Result<Vec<Stored>> {
    let mut statement = connection.prepare(sql::RECENT)?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut stored = Vec::new();
    for payload in rows {
        stored.push(decode(&payload?)?);
    }
    Ok(stored)
}

#[derive(Debug)]
pub struct BriefingStore<'database> {
    database: &'database Database,
}

impl<'database> BriefingStore<'database> {
    #[must_use]
    pub const fn new(database: &'database Database) -> Self {
        Self { database }
    }
}

impl BriefingRepository for BriefingStore<'_> {
    fn save(
        &self,
        record: &BriefingRecord,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let key = id_key(record.id);
        let payload = encode(record);
        self.database.write(move |transaction| {
            match transaction.execute(sql::UPSERT, rusqlite::params![key, payload])? {
                1 => Ok(WriteCompleted),
                _ => Err(invalid(())),
            }
        })
    }

    fn find(
        &self,
        id: &BriefingId,
    ) -> impl Future<Output = Result<Option<BriefingRecord>, SystemPortError>> + Send {
        let key = id_key(*id);
        let expected = *id;
        self.database.read(move |connection| {
            let found = connection
                .query_row(sql::FIND, [key], |row| row.get::<_, String>(0))
                .optional()?
                .map(|payload| decode(&payload))
                .transpose()?;
            match found {
                Some(Stored::Narrative(record)) if record.id != expected => Err(invalid(())),
                Some(Stored::Narrative(record)) => Ok(Some(record)),
                Some(Stored::Structured(_)) | None => Ok(None),
            }
        })
    }

    fn recent(&self) -> impl Future<Output = Result<Vec<BriefingRecord>, SystemPortError>> + Send {
        self.database.read(|connection| {
            Ok(load(connection)?
                .into_iter()
                .filter_map(|stored| match stored {
                    Stored::Narrative(record) => Some(record),
                    Stored::Structured(_) => None,
                })
                .collect())
        })
    }
}

impl StructuredBriefingRepository for BriefingStore<'_> {
    fn save_structured(
        &self,
        briefing: &StructuredBriefing,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
        let key = id_key(briefing.id);
        let payload = encode_structured(briefing);
        self.database.write(move |transaction| {
            match transaction.execute(sql::UPSERT, rusqlite::params![key, payload])? {
                1 => Ok(WriteCompleted),
                _ => Err(invalid(())),
            }
        })
    }

    fn recent_structured(
        &self,
    ) -> impl Future<Output = Result<Vec<StructuredBriefing>, SystemPortError>> + Send {
        self.database.read(|connection| {
            Ok(load(connection)?
                .into_iter()
                .filter_map(|stored| match stored {
                    Stored::Structured(briefing) => Some(briefing),
                    Stored::Narrative(_) => None,
                })
                .collect())
        })
    }
}
