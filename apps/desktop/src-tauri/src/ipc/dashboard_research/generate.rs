use super::{
    AppHandle, DashboardCacheKey, PortTypes, Ports, ResearchEntry, ResearchNotice, ResearchSection,
    ResearchSource, ResearchStatus, Runtime, UiResearchLayerCard, deterministic, inputs, kst_iso,
};
use application::{
    AuditedResearchRequest, BriefingOutcome, BriefingSource, Clock, DashboardSubject,
    research_dashboard_subject, research_dashboard_subject_audited,
};
use domain::{AllowedDisplayToken, KnownMarket, Timestamp, UntrustedText};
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
                .map(inputs::Collected::plain)
        }
    };
    let Ok(collected) = found else {
        return (ResearchSection::status(ResearchStatus::Failed), Vec::new());
    };
    let featured_sym = collected
        .gathered
        .as_ref()
        .and_then(|gath| match &gath.subject {
            DashboardSubject::Candidate(sym, _) => Some(sym.clone()),
            DashboardSubject::Holdings | DashboardSubject::Economy => None,
        });
    let comparison_rows = if key == DashboardCacheKey::Candidates {
        deterministic::build_candidate_comparison_rows(
            handle,
            ports,
            book,
            featured_sym.as_ref(),
            now,
        )
        .await
    } else {
        Vec::new()
    };
    let (mut section, routes) = match collected.gathered {
        Some(gathered) => {
            let support =
                prepare_deterministic(handle, book, &gathered.subject, &gathered.evidence);
            (
                compose(ports, &gathered.subject, &gathered.evidence, support, now).await,
                gathered.routes,
            )
        }
        None if !comparison_rows.is_empty() => (
            comparison_only_section(kst_iso(ports.clock.now())),
            Vec::new(),
        ),
        None => (ResearchSection::status(ResearchStatus::Empty), Vec::new()),
    };
    section.comparison_rows = comparison_rows;
    section.notices = collected
        .unread
        .into_iter()
        .map(|market| match market {
            KnownMarket::Kr => ResearchNotice::KrWarningsUnread,
            KnownMarket::Us => ResearchNotice::UsWarningsUnread,
        })
        .collect();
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

struct DeterministicSupport {
    cards: Vec<UiResearchLayerCard>,
    tokens: Vec<AllowedDisplayToken>,
    fallback: Option<UntrustedText>,
}

fn prepare_deterministic<R: Runtime>(
    handle: &AppHandle<R>,
    book: Option<&inputs::Book>,
    subject: &DashboardSubject,
    evidence: &[BriefingSource],
) -> DeterministicSupport {
    let dir = handle.try_state::<crate::holdings_link::InstrumentDirectory>();
    let held_syms = book.map_or_else(Vec::new, inputs::Book::held_symbols);
    match subject {
        DashboardSubject::Economy => {
            let (cards, tokens, fallback) =
                deterministic::build_economy_deterministic(evidence, &held_syms, dir.as_deref());
            DeterministicSupport {
                cards,
                tokens,
                fallback,
            }
        }
        DashboardSubject::Holdings => {
            let (cards, tokens, fallback) =
                deterministic::build_holdings_deterministic(evidence, held_syms.len());
            DeterministicSupport {
                cards,
                tokens,
                fallback,
            }
        }
        DashboardSubject::Candidate(..) => DeterministicSupport {
            cards: Vec::new(),
            tokens: Vec::new(),
            fallback: None,
        },
    }
}

async fn compose<P: PortTypes>(
    ports: &Ports<P>,
    subject: &DashboardSubject,
    evidence: &[BriefingSource],
    support: DeterministicSupport,
    now: Timestamp,
) -> ResearchSection {
    if let Some(fallback_text) = &support.fallback {
        let (audited, cited) = research_dashboard_subject_audited(
            ports.ai_provider.as_ref(),
            &AuditedResearchRequest {
                subject,
                evidence,
                allowed_tokens: &support.tokens,
                fallback: fallback_text,
                at: now,
            },
        )
        .await;
        return ResearchSection {
            status: ResearchStatus::Ready,
            as_of: kst_iso(ports.clock.now()),
            entries: vec![ResearchEntry {
                symbol: None,
                display_name: None,
                detail: super::ResearchDetail::Unavailable,
                body: audited.body().as_untrusted_str().to_owned(),
            }],
            sources: map_sources(cited),
            notices: Vec::new(),
            comparison_rows: Vec::new(),
            layer_cards: support.cards,
        };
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
            layer_cards: support.cards,
        },
        BriefingOutcome::Failed(_) => ResearchSection::status(ResearchStatus::Failed),
    }
}
