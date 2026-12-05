use super::{
    AppHandle, DashboardCacheKey, PortTypes, Ports, ResearchEntry, ResearchNotice, ResearchSection,
    ResearchSource, ResearchStatus, Runtime, inputs, kst_iso,
};
use application::{
    BriefingOutcome, BriefingSource, Clock, DashboardSubject, research_dashboard_subject,
};
use domain::{KnownMarket, Timestamp};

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
    let (mut section, routes) = match collected.gathered {
        Some(gathered) => (
            compose(ports, &gathered.subject, &gathered.evidence, now).await,
            gathered.routes,
        ),
        None => (ResearchSection::status(ResearchStatus::Empty), Vec::new()),
    };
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

async fn compose<P: PortTypes>(
    ports: &Ports<P>,
    subject: &DashboardSubject,
    evidence: &[BriefingSource],
    now: Timestamp,
) -> ResearchSection {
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
            sources: cited
                .into_iter()
                .map(|source| ResearchSource {
                    title: source.title.as_untrusted_str().to_owned(),
                    url: source.url.map(|url| url.as_str().to_owned()),
                    observed_at: kst_iso(source.observed_at),
                })
                .collect(),
            notices: Vec::new(),
        },
        BriefingOutcome::Failed(_) => ResearchSection::status(ResearchStatus::Failed),
    }
}
