use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use domain::CalendarDate;
use serde::{Deserialize, Serialize};

use crate::feeds_anchor::day_of;
use crate::toss_records::date_text;
use crate::toss_store::{StoreFailure, write_atomic};

const PROGRESS_FILE: &str = "dart_pages.json";
const PROGRESS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DayLine {
    day: String,
    page: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgressDocument {
    version: u32,
    days: Vec<DayLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageMark {
    Done,
    Upto(u32),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Progress(BTreeMap<CalendarDate, u32>);

impl Progress {
    pub(crate) fn load(dir: &Path) -> Self {
        let Ok(bytes) = fs::read(dir.join(PROGRESS_FILE)) else {
            return Self::default();
        };
        let Some(document) = serde_json::from_slice::<ProgressDocument>(&bytes)
            .ok()
            .filter(|document| document.version == PROGRESS_VERSION)
        else {
            return Self::default();
        };
        Self(
            document
                .days
                .iter()
                .filter(|line| line.page > 0)
                .filter_map(|line| Some((day_of(&line.day)?, line.page)))
                .collect(),
        )
    }

    pub(crate) fn first_page(&self, day: CalendarDate) -> u32 {
        self.0.get(&day).map_or(1, |page| page.saturating_add(1))
    }

    pub(crate) fn merged(
        &self,
        marks: &BTreeMap<CalendarDate, PageMark>,
        oldest: CalendarDate,
    ) -> Self {
        let mut next = self.0.clone();
        for (day, mark) in marks {
            match mark {
                PageMark::Done => {
                    let _cleared = next.remove(day);
                }
                PageMark::Upto(page) => {
                    let _previous = next.insert(*day, *page);
                }
            }
        }
        next.retain(|day, _page| *day >= oldest);
        Self(next)
    }

    pub(crate) fn save(&self, dir: &Path) -> Result<(), StoreFailure> {
        let path = dir.join(PROGRESS_FILE);
        if self.0.is_empty() {
            return match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.into()),
            };
        }
        let document = ProgressDocument {
            version: PROGRESS_VERSION,
            days: self
                .0
                .iter()
                .map(|(day, page)| DayLine {
                    day: date_text(*day),
                    page: *page,
                })
                .collect(),
        };
        let text = serde_json::to_vec(&document).map_err(|_error| StoreFailure)?;
        write_atomic(&path, &text)
    }
}
