use super::{
    AppHandle, DashboardCacheKey, PortTypes, Ports, ResearchEntry, ResearchNotice, ResearchReason,
    ResearchSection, ResearchSource, ResearchStatus, Runtime, UiResearchLayerCard, deterministic,
    inputs, kst_iso,
};
use application::{
    AuditedResearchRequest, AuditedResearchText, BriefingOutcome, BriefingSource, Clock,
    CollectedCount, DashboardSubject, DiagnosticEvent, DiagnosticText, DiagnosticsSink,
    ParseDropDiagnosis, ParseDropReason, ParseDropSource, ParseDropStage,
    research_dashboard_subject, research_dashboard_subject_audited,
};
use domain::{AllowedDisplayToken, KnownMarket, Timestamp};
use tauri::Manager;

fn comparison_only_section(as_of: Option<String>) -> ResearchSection {
    ResearchSection {
        status: ResearchStatus::Ready,
        reason: None,
        as_of,
        entries: Vec::new(),
        sources: Vec::new(),
        notices: Vec::new(),
        comparison_rows: Vec::new(),
        layer_cards: Vec::new(),
    }
}

const fn collect_failure_reason(failure: inputs::CollectFailure) -> ResearchReason {
    match failure {
        inputs::CollectFailure::MarketDataUnavailable => ResearchReason::MarketDataUnavailable,
        inputs::CollectFailure::StorageUnavailable => ResearchReason::StorageUnavailable,
    }
}

fn empty_reason(key: DashboardCacheKey, book: Option<&inputs::Book>) -> ResearchReason {
    match (key, book) {
        (DashboardCacheKey::Holdings | DashboardCacheKey::Candidates, None) => {
            ResearchReason::NoConnectorOrAccount
        }
        (DashboardCacheKey::Holdings, Some(current)) if !current.has_holdings() => {
            ResearchReason::NoHoldings
        }
        (DashboardCacheKey::Holdings | DashboardCacheKey::Economy, _) => ResearchReason::NotRunYet,
        (DashboardCacheKey::Candidates, Some(_)) => ResearchReason::NoQualifiedCandidates,
    }
}

fn attach_notices(
    section: &mut ResearchSection,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
    unread: Vec<KnownMarket>,
) {
    let account_scoped = match key {
        DashboardCacheKey::Holdings | DashboardCacheKey::Candidates => true,
        DashboardCacheKey::Economy => false,
    };
    if account_scoped
        && book.is_some_and(|current| match current.coverage {
            inputs::AccountSyncCoverage::Partial => true,
            inputs::AccountSyncCoverage::Complete => false,
        })
    {
        section.push_notice(ResearchNotice::PartialAccountSync);
    }
    for market in unread {
        section.push_notice(match market {
            KnownMarket::Kr => ResearchNotice::KrWarningsUnread,
            KnownMarket::Us => ResearchNotice::UsWarningsUnread,
        });
    }
}

fn has_candidate_comparison_row(rows: &[super::UiQuantComparisonRow]) -> bool {
    rows.iter().any(|row| match row.role {
        super::UiQuantRole::Candidate => true,
        super::UiQuantRole::Held => false,
    })
}

fn finalize_section(
    composed: Option<(ResearchSection, Vec<inputs::Route>)>,
    comparison_rows: Vec<super::UiQuantComparisonRow>,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
    as_of: Option<String>,
) -> (ResearchSection, Vec<inputs::Route>) {
    let qualified_rows = if has_candidate_comparison_row(&comparison_rows) {
        comparison_rows
    } else {
        Vec::new()
    };
    let has_rows = !qualified_rows.is_empty();
    let (mut section, routes) = match composed {
        Some((mut written, routes)) => match written.status {
            ResearchStatus::Failed if has_rows => {
                written.status = ResearchStatus::Ready;
                written.reason = None;
                written.as_of = as_of;
                written.push_notice(ResearchNotice::AiSummaryUnavailable);
                (written, Vec::new())
            }
            ResearchStatus::Ready
            | ResearchStatus::Empty
            | ResearchStatus::Failed
            | ResearchStatus::Refreshing => (written, routes),
        },
        None if has_rows => (comparison_only_section(as_of), Vec::new()),
        None => (
            ResearchSection::with_reason(ResearchStatus::Empty, empty_reason(key, book)),
            Vec::new(),
        ),
    };
    section.comparison_rows = qualified_rows;
    (section, routes)
}

pub(super) struct GenerateRequest<'a, Store> {
    pub(super) database: Option<&'a Store>,
    pub(super) key: DashboardCacheKey,
    pub(super) book: Option<&'a inputs::Book>,
    pub(super) now: Timestamp,
}

pub(super) async fn generate<R: Runtime, P: PortTypes>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
    now: Timestamp,
) -> (ResearchSection, Vec<inputs::Route>) {
    let store = handle.try_state::<std::sync::Arc<store_sqlite::SqliteRepositories>>();
    generate_with_store(
        handle,
        ports,
        GenerateRequest {
            database: store.as_deref().map(std::sync::Arc::as_ref),
            key,
            book,
            now,
        },
    )
    .await
}

async fn gather_inputs<R: Runtime, P: PortTypes, Store>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    request: &GenerateRequest<'_, Store>,
) -> Result<(inputs::Collected, Vec<domain::Symbol>), inputs::CollectFailure>
where
    Store: application::CollectedItemReads
        + application::NewsDataSettingsRepository
        + application::DashboardCache
        + application::CandidateNewsRepository
        + Sync,
{
    match request.key {
        DashboardCacheKey::Candidates => {
            inputs::candidates_with_store(
                handle,
                ports,
                request.database,
                request.book,
                request.now,
            )
            .await
        }
        DashboardCacheKey::Holdings | DashboardCacheKey::Economy => {
            inputs::collect(handle, ports, request.key, request.book, request.now)
                .await
                .map(|gathered| (inputs::Collected::plain(gathered), Vec::new()))
        }
    }
}

pub(super) async fn generate_with_store<R: Runtime, P: PortTypes, Store>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    request: GenerateRequest<'_, Store>,
) -> (ResearchSection, Vec<inputs::Route>)
where
    Store: application::CollectedItemReads
        + application::NewsDataSettingsRepository
        + application::DashboardCache
        + application::CandidateNewsRepository
        + Sync,
{
    let (collected, candidate_pool) = match gather_inputs(handle, ports, &request).await {
        Ok(pair) => pair,
        Err(failure) => {
            return (
                ResearchSection::with_reason(
                    ResearchStatus::Failed,
                    collect_failure_reason(failure),
                ),
                Vec::new(),
            );
        }
    };
    let GenerateRequest { key, book, now, .. } = request;
    let inputs::Collected { gathered, unread } = collected;
    let comparison = async {
        match key {
            DashboardCacheKey::Candidates if !candidate_pool.is_empty() => {
                deterministic::build_candidate_comparison_rows(
                    handle,
                    ports,
                    book,
                    &candidate_pool,
                    now,
                )
                .await
            }
            DashboardCacheKey::Candidates
            | DashboardCacheKey::Holdings
            | DashboardCacheKey::Economy => Vec::new(),
        }
    };
    let summary = async {
        match gathered {
            Some(report) => {
                let support = prepare_deterministic(handle, ports, book, &report, now).await;
                Some((
                    compose(ports, &report.subject, &report.evidence, support, now).await,
                    report.routes,
                ))
            }
            None => None,
        }
    };
    let (comparison_rows, composed) = tokio::join!(comparison, summary);
    let (mut section, routes) = finalize_section(
        composed,
        comparison_rows,
        key,
        book,
        kst_iso(ports.clock.now()),
    );
    attach_notices(&mut section, key, book, unread);
    (section, routes)
}

fn map_sources(cited: Vec<BriefingSource>) -> Vec<ResearchSource> {
    cited
        .into_iter()
        .map(|source| ResearchSource {
            title: source.title.as_untrusted_str().to_owned(),
            url: source.url.map(|url| url.as_str().to_owned()),
            observed_at: kst_iso(source.observed_at),
        })
        .collect()
}

pub(super) enum DeterministicSupport {
    Audited {
        cards: Vec<UiResearchLayerCard>,
        tokens: Vec<AllowedDisplayToken>,
    },
    Plain,
}

async fn prepare_deterministic<R: Runtime, P: PortTypes>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    book: Option<&inputs::Book>,
    gathered: &inputs::Gathered,
    now: Timestamp,
) -> DeterministicSupport {
    let held_syms = book.map_or_else(Vec::new, inputs::Book::held_symbols);
    let evidence = gathered.evidence.as_slice();
    match &gathered.subject {
        DashboardSubject::Economy => {
            let dir = handle.try_state::<crate::holdings_link::InstrumentDirectory>();
            let (cards, tokens) =
                deterministic::build_economy_card(ports, evidence, &held_syms, dir.as_deref(), now)
                    .await;
            DeterministicSupport::Audited { cards, tokens }
        }
        DashboardSubject::Holdings => {
            let (cards, tokens) = deterministic::build_holdings_card(evidence, held_syms.len());
            DeterministicSupport::Audited { cards, tokens }
        }
        DashboardSubject::Candidate(..) => DeterministicSupport::Plain,
    }
}

pub(crate) async fn compose_audited_with_diagnostics<P: PortTypes>(
    ports: &Ports<P>,
    subject: &DashboardSubject,
    evidence: &[BriefingSource],
    (cards, tokens): (Vec<UiResearchLayerCard>, Vec<AllowedDisplayToken>),
    (now, diagnostics): (Timestamp, &dyn DiagnosticsSink),
) -> ResearchSection {
    let (audited, cited) = research_dashboard_subject_audited(
        ports.ai_provider.as_ref(),
        &AuditedResearchRequest {
            subject,
            evidence,
            allowed_tokens: &tokens,
            at: now,
        },
    )
    .await;
    let (entries, notices) = match audited {
        AuditedResearchText::AiVerified(body) => (
            vec![ResearchEntry {
                symbol: None,
                display_name: None,
                detail: super::ResearchDetail::Unavailable,
                body: body.as_untrusted_str().to_owned(),
            }],
            Vec::new(),
        ),
        AuditedResearchText::Withheld => {
            diagnostics.record(&DiagnosticEvent::ParseDrop(ParseDropDiagnosis {
                source: ParseDropSource::AiAnalysis,
                stage: ParseDropStage::AiOutputVerification,
                reason: ParseDropReason::ClaimVerificationRejected,
                dropped: CollectedCount::new(1_u32),
                kept: CollectedCount::new(0_u32),
                detail: DiagnosticText::new("dashboard-research-audit-withheld"),
            }));
            (Vec::new(), vec![ResearchNotice::AiSummaryWithheld])
        }
        AuditedResearchText::Unavailable => {
            (Vec::new(), vec![ResearchNotice::AiSummaryUnavailable])
        }
    };
    ResearchSection {
        status: ResearchStatus::Ready,
        reason: None,
        as_of: kst_iso(ports.clock.now()),
        entries,
        sources: map_sources(cited),
        notices,
        comparison_rows: Vec::new(),
        layer_cards: cards,
    }
}

async fn compose_audited<P: PortTypes>(
    ports: &Ports<P>,
    subject: &DashboardSubject,
    evidence: &[BriefingSource],
    audited_support: (Vec<UiResearchLayerCard>, Vec<AllowedDisplayToken>),
    now: Timestamp,
) -> ResearchSection {
    compose_audited_with_diagnostics(
        ports,
        subject,
        evidence,
        audited_support,
        (now, &crate::diagnostics_log::GlobalDiagnostics),
    )
    .await
}

pub(super) async fn compose<P: PortTypes>(
    ports: &Ports<P>,
    subject: &DashboardSubject,
    evidence: &[BriefingSource],
    support: DeterministicSupport,
    now: Timestamp,
) -> ResearchSection {
    if let DeterministicSupport::Audited { cards, tokens } = support {
        return compose_audited(ports, subject, evidence, (cards, tokens), now).await;
    }
    match research_dashboard_subject(ports.ai_provider.as_ref(), subject, evidence, now).await {
        BriefingOutcome::Completed {
            body,
            sources: cited,
        } => ResearchSection {
            status: ResearchStatus::Ready,
            reason: None,
            as_of: kst_iso(ports.clock.now()),
            entries: vec![ResearchEntry {
                symbol: match subject {
                    DashboardSubject::Candidate(symbol, _) => Some(symbol.as_str().to_owned()),
                    DashboardSubject::Holdings | DashboardSubject::Economy => None,
                },
                display_name: match subject {
                    DashboardSubject::Candidate(_, name) => Some(name.as_str().to_owned()),
                    DashboardSubject::Holdings | DashboardSubject::Economy => None,
                },
                detail: super::ResearchDetail::Unavailable,
                body: body.as_untrusted_str().to_owned(),
            }],
            sources: map_sources(cited),
            notices: Vec::new(),
            comparison_rows: Vec::new(),
            layer_cards: Vec::new(),
        },
        BriefingOutcome::Failed(_) => ResearchSection {
            sources: map_sources(evidence.to_vec()),
            ..ResearchSection::with_reason(ResearchStatus::Failed, ResearchReason::AiUnavailable)
        },
    }
}
