use crate::{Nanosecond, SpanSeconds, TimeSpan, Timestamp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowCover {
    Inside,
    Outside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BriefingWindow {
    since: Timestamp,
    until: Timestamp,
}

impl BriefingWindow {
    #[must_use]
    pub const fn since(self) -> Timestamp {
        self.since
    }

    #[must_use]
    pub const fn until(self) -> Timestamp {
        self.until
    }

    #[must_use]
    pub fn cover(self, at: Timestamp) -> WindowCover {
        if self.since <= at && at <= self.until {
            WindowCover::Inside
        } else {
            WindowCover::Outside
        }
    }
}

fn week_before(now: Timestamp) -> Timestamp {
    match TimeSpan::try_new(SpanSeconds::new(604_800), Nanosecond::new(0))
        .and_then(|week| now.checked_sub(week))
    {
        Ok(start) => start,
        Err(_) => now,
    }
}

#[must_use]
pub fn briefing_window(previous: Option<Timestamp>, now: Timestamp) -> BriefingWindow {
    BriefingWindow {
        since: previous.filter(|finished| *finished < now).map_or_else(
            || week_before(now),
            |finished| finished.max(week_before(now)),
        ),
        until: now,
    }
}

#[cfg(test)]
mod tests;
