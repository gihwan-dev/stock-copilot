use super::{Cached, ResearchSection, ResearchStatus, inputs::Route};
use application::{DashboardCache, DashboardCacheDocument, DashboardCacheKey};
use domain::{Symbol, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use store_sqlite::SqliteRepositories;

const KEEP_SECONDS: i64 = 604_800;
const EMPTY_REST_SECONDS: i64 = 3_600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Shown {
    pub(super) symbol: String,
    pub(super) at: i64,
    #[serde(default)]
    pub(super) routes: Vec<Route>,
}

#[derive(Deserialize)]
struct Trail {
    #[serde(default)]
    shown: Vec<Shown>,
}

#[derive(Serialize)]
pub(super) struct Stored<'a> {
    #[serde(flatten)]
    pub(super) cached: &'a Cached,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) shown: Vec<Shown>,
}

pub(super) fn trail(payload: Option<&str>, now: Timestamp) -> Vec<Shown> {
    let current = *now.utc_seconds().as_i64();
    let Some(saved) = payload.and_then(|raw| serde_json::from_str::<Trail>(raw).ok()) else {
        return Vec::new();
    };
    saved
        .shown
        .into_iter()
        .filter(|row| {
            current
                .checked_sub(row.at)
                .is_some_and(|age| (0..KEEP_SECONDS).contains(&age))
        })
        .collect()
}

pub(super) fn extended(
    mut kept: Vec<Shown>,
    section: &ResearchSection,
    routes: &[Route],
    at: i64,
) -> Vec<Shown> {
    if section.status == ResearchStatus::Ready {
        kept.extend(
            section
                .entries
                .iter()
                .filter_map(|entry| entry.symbol.clone())
                .map(|symbol| Shown {
                    symbol,
                    at,
                    routes: routes.to_vec(),
                }),
        );
    }
    kept
}

pub(super) fn symbols(kept: &[Shown]) -> BTreeSet<Symbol> {
    kept.iter()
        .filter_map(|row| Symbol::try_new(&row.symbol).ok())
        .collect()
}

pub(super) fn rested(
    key: DashboardCacheKey,
    payload: Option<&str>,
    scope: &str,
    now: Timestamp,
) -> Option<ResearchSection> {
    if key != DashboardCacheKey::Candidates {
        return None;
    }
    let cached: Cached = serde_json::from_str(payload?).ok()?;
    let age = now.utc_seconds().as_i64().checked_sub(cached.at)?;
    (cached.section.status == ResearchStatus::Empty
        && cached.scope == scope
        && (0..EMPTY_REST_SECONDS).contains(&age))
    .then_some(cached.section)
}

pub(super) async fn kept<Rows: DashboardCache>(
    rows: &Rows,
    now: Timestamp,
) -> Result<Vec<Shown>, ()> {
    let payload = rows
        .dashboard_section(DashboardCacheKey::Candidates)
        .await
        .map_err(|_error| ())?;
    Ok(trail(
        payload.as_ref().map(DashboardCacheDocument::as_str),
        now,
    ))
}

pub(super) async fn shown_recently(
    database: Option<&SqliteRepositories>,
    now: Timestamp,
) -> Result<BTreeSet<Symbol>, ()> {
    match database {
        Some(rows) => Ok(symbols(&kept(rows, now).await?)),
        None => Ok(BTreeSet::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Shown, Stored, extended, kept, rested, symbols, trail};
    use crate::ipc::dashboard_research::{
        Cached, ResearchDetail, ResearchEntry, ResearchSection, ResearchStatus, current_section,
        inputs::Route,
    };
    use application::{
        DashboardCache, DashboardCacheDocument, DashboardCacheKey, SystemFailure, SystemPort,
        SystemPortError, WriteCompleted,
    };
    use domain::{Nanosecond, OffsetSeconds, Symbol, Timestamp, UnixSeconds};

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("시각")
    }
    fn ready(symbol: &str) -> ResearchSection {
        let mut section = ResearchSection::status(ResearchStatus::Ready);
        section.entries.push(ResearchEntry {
            symbol: Some(symbol.to_owned()),
            body: String::from("합성 본문 [1]"),
            display_name: None,
            detail: ResearchDetail::Unavailable,
        });
        section
    }
    fn saved(section: ResearchSection, moment: i64, shown: Vec<Shown>) -> String {
        let cached = Cached {
            scope: String::from("합성 범위"),
            at: moment,
            section,
        };
        serde_json::to_string(&Stored {
            cached: &cached,
            shown,
        })
        .expect("저장")
    }

    #[test]
    fn a_shown_candidate_stays_out_for_seven_days_and_its_entry_route_is_kept() {
        let routes = [Route::Gainers, Route::Disclosure];
        let first = extended(Vec::new(), &ready("000001"), &routes, 1_000);
        let document = saved(ready("000001"), 1_000, first.clone());
        assert!(document.contains(r#""routes":["gainers","disclosure"]"#));
        assert!(current_section(Some(&document), "합성 범위", at(1_001)).is_some());
        let kept = trail(Some(&document), at(1_000 + 604_799));
        assert_eq!(kept, first);
        assert_eq!(
            symbols(&kept),
            [Symbol::try_new("000001").expect("종목")].into()
        );
        assert_eq!(trail(Some(&document), at(1_000 + 604_800)), Vec::new());
        assert_eq!(trail(Some(&document), at(999)), Vec::new());
        let second = extended(kept, &ready("000002"), &[], 2_000);
        assert_eq!(second.len(), 2);
        for unfinished in [ResearchStatus::Empty, ResearchStatus::Failed] {
            let after = extended(
                second.clone(),
                &ResearchSection::status(unfinished),
                &routes,
                3_000,
            );
            assert_eq!(after, second);
        }
    }

    #[test]
    fn documents_written_before_the_trail_existed_read_as_no_history() {
        let old = r#"{"scope":"합성 범위","at":10,"section":{"status":"ready","asOf":null,"entries":[],"sources":[]}}"#;
        assert_eq!(trail(Some(old), at(11)), Vec::new());
        assert_eq!(trail(Some("깨진 문서"), at(11)), Vec::new());
        assert_eq!(trail(None, at(11)), Vec::new());
        let plain = saved(
            ResearchSection::status(ResearchStatus::Ready),
            10,
            Vec::new(),
        );
        assert!(!plain.contains("shown"));
    }

    struct Rows(Result<Option<String>, SystemPortError>);
    impl DashboardCache for Rows {
        fn dashboard_section(
            &self,
            key: DashboardCacheKey,
        ) -> impl Future<Output = Result<Option<DashboardCacheDocument>, SystemPortError>> + Send
        {
            assert_eq!(key, DashboardCacheKey::Candidates);
            std::future::ready(
                self.0
                    .clone()
                    .map(|found| found.map(DashboardCacheDocument::new)),
            )
        }
        fn save_dashboard_section(
            &self,
            _key: DashboardCacheKey,
            _payload: DashboardCacheDocument,
        ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send {
            std::future::ready(Ok(WriteCompleted))
        }
    }

    #[test]
    fn a_trail_that_cannot_be_read_is_an_error_and_never_an_empty_history() {
        let first = extended(Vec::new(), &ready("000001"), &[Route::News], 1_000);
        let document = saved(ready("000001"), 1_000, first.clone());
        let read = |rows: Rows| tauri::async_runtime::block_on(kept(&rows, at(1_001)));
        assert_eq!(read(Rows(Ok(Some(document)))), Ok(first));
        assert_eq!(read(Rows(Ok(None))), Ok(Vec::new()));
        assert_eq!(
            read(Rows(Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData
            )))),
            Err(())
        );
    }

    #[test]
    fn an_empty_candidate_card_rests_for_an_hour_while_other_cards_do_not() {
        let document = saved(
            ResearchSection::status(ResearchStatus::Empty),
            100,
            Vec::new(),
        );
        let key = DashboardCacheKey::Candidates;
        assert!(rested(key, Some(&document), "합성 범위", at(100 + 3_599)).is_some());
        assert!(rested(key, Some(&document), "합성 범위", at(100 + 3_600)).is_none());
        assert!(rested(key, Some(&document), "다른 범위", at(101)).is_none());
        assert!(rested(key, Some(&document), "합성 범위", at(99)).is_none());
        for other in [DashboardCacheKey::Holdings, DashboardCacheKey::Economy] {
            assert!(rested(other, Some(&document), "합성 범위", at(101)).is_none());
        }
        let failed = saved(
            ResearchSection::status(ResearchStatus::Failed),
            100,
            Vec::new(),
        );
        assert!(rested(key, Some(&failed), "합성 범위", at(101)).is_none());
    }
}
