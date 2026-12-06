use super::{
    AppHandle, DashboardCacheKey, PortTypes, Ports, ResearchEntry, ResearchNotice, ResearchSection,
    ResearchSource, ResearchStatus, Runtime, UiResearchLayerCard, deterministic, inputs, kst_iso,
};
use application::{
    AuditedResearchRequest, AuditedResearchText, BriefingOutcome, BriefingSource, Clock,
    DashboardSubject, research_dashboard_subject, research_dashboard_subject_audited,
};
use domain::{AllowedDisplayToken, KnownMarket, Timestamp};
use tauri::Manager;

fn comparison_only_section(as_of: Option<String>) -> ResearchSection {
    ResearchSection {
        status: ResearchStatus::Ready,
        as_of,
        entries: Vec::new(),
        sources: Vec::new(),
        notices: Vec::new(),
        comparison_rows: Vec::new(),
        layer_cards: Vec::new(),
    }
}

pub(super) async fn generate<R: Runtime, P: PortTypes>(
    handle: &AppHandle<R>,
    ports: &Ports<P>,
    key: DashboardCacheKey,
    book: Option<&inputs::Book>,
    now: Timestamp,
) -> (ResearchSection, Vec<inputs::Route>) {
    let found = match key {
        DashboardCacheKey::Candidates => inputs::candidates(handle, ports, book, now).await,
        DashboardCacheKey::Holdings | DashboardCacheKey::Economy => {
            inputs::collect(handle, ports, key, book, now)
                .await
                .map(|gathered| (inputs::Collected::plain(gathered), Vec::new()))
        }
    };
    let Ok((collected, candidate_pool)) = found else {
        return (ResearchSection::status(ResearchStatus::Failed), Vec::new());
    };
    let inputs::Collected { gathered, unread } = collected;
    let comparison = async {
        if key == DashboardCacheKey::Candidates {
            deterministic::build_candidate_comparison_rows(
                handle,
                ports,
                book,
                &candidate_pool,
                now,
            )
            .await
        } else {
            Vec::new()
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
    let (mut section, routes) = match composed {
        Some(written) => written,
        None if !comparison_rows.is_empty() => (
            comparison_only_section(kst_iso(ports.clock.now())),
            Vec::new(),
        ),
        None => (ResearchSection::status(ResearchStatus::Empty), Vec::new()),
    };
    section.comparison_rows = comparison_rows;
    section
        .notices
        .extend(unread.into_iter().map(|market| match market {
            KnownMarket::Kr => ResearchNotice::KrWarningsUnread,
            KnownMarket::Us => ResearchNotice::UsWarningsUnread,
        }));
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

enum DeterministicSupport {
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

async fn compose_audited<P: PortTypes>(
    ports: &Ports<P>,
    subject: &DashboardSubject,
    evidence: &[BriefingSource],
    (cards, tokens): (Vec<UiResearchLayerCard>, Vec<AllowedDisplayToken>),
    now: Timestamp,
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
        AuditedResearchText::Withheld => (Vec::new(), vec![ResearchNotice::AiSummaryWithheld]),
    };
    ResearchSection {
        status: ResearchStatus::Ready,
        as_of: kst_iso(ports.clock.now()),
        entries,
        sources: map_sources(cited),
        notices,
        comparison_rows: Vec::new(),
        layer_cards: cards,
    }
}

async fn compose<P: PortTypes>(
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
        BriefingOutcome::Failed(_) => ResearchSection::status(ResearchStatus::Failed),
    }
}
