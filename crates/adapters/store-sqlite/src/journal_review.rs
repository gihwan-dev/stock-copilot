use crate::estimates::codec::invalid;
use crate::{JournalStore, SqliteRepositories, shared::opened, sql::journal_review as sql};
use application::{
    JournalReadLimit, JournalRemoval, JournalRemovalRepository, JournalReviewAppend,
    JournalReviewRepository, NewJournalReview, SystemPort, SystemPortError,
};
use domain::{
    JournalEntryId, JournalReview, JournalReviewId, JournalText, Nanosecond, OffsetSeconds,
    Timestamp, UnixSeconds,
};
use rusqlite::{Connection, Row, params};

fn decode_review(row: &Row<'_>) -> rusqlite::Result<JournalReview> {
    let id = u64::try_from(row.get::<_, i64>(0)?).map_err(invalid)?;
    let entry = u64::try_from(row.get::<_, i64>(1)?).map_err(invalid)?;
    let text = JournalText::try_new(&row.get::<_, String>(2)?).map_err(invalid)?;
    let written_at = Timestamp::from_parts(
        UnixSeconds::new(row.get(3)?),
        Nanosecond::new(u32::try_from(row.get::<_, i64>(4)?).map_err(invalid)?),
        OffsetSeconds::new(i32::try_from(row.get::<_, i64>(5)?).map_err(invalid)?),
    )
    .map_err(invalid)?;
    Ok(JournalReview {
        id: JournalReviewId::new(id),
        entry: JournalEntryId::new(entry),
        text,
        written_at,
    })
}

fn load_recent(connection: &Connection, limit: i64) -> rusqlite::Result<Vec<JournalReview>> {
    let mut statement = connection.prepare(sql::RECENT_REVIEWS)?;
    statement.query_map([limit], decode_review)?.collect()
}

impl JournalReviewRepository for JournalStore<'_> {
    async fn append_journal_review(
        &self,
        review: &NewJournalReview,
    ) -> Result<JournalReviewAppend, SystemPortError> {
        let Ok(entry) = i64::try_from(*review.entry.as_u64()) else {
            return Ok(JournalReviewAppend::NoEntry);
        };
        let body = review.text.as_str().to_owned();
        let at = review.written_at;
        let cap = i64::from(*review.cap.as_u8());
        self.database()
            .write(move |tx| {
                let inserted = tx.execute(
                    sql::INSERT_REVIEW,
                    params![
                        entry,
                        body,
                        *at.utc_seconds().as_i64(),
                        i64::from(*at.nanosecond().as_u32()),
                        i64::from(*at.offset_seconds().as_i32()),
                        cap
                    ],
                )?;
                if inserted == 1 {
                    let id = u64::try_from(tx.last_insert_rowid()).map_err(invalid)?;
                    return Ok(JournalReviewAppend::Added(JournalReviewId::new(id)));
                }
                let exists: i64 = tx.query_row(sql::ENTRY_EXISTS, [entry], |row| row.get(0))?;
                Ok(if exists == 0 {
                    JournalReviewAppend::NoEntry
                } else {
                    JournalReviewAppend::Full
                })
            })
            .await
    }

    async fn recent_journal_reviews(
        &self,
        limit: JournalReadLimit,
    ) -> Result<Vec<JournalReview>, SystemPortError> {
        let count = i64::from(*limit.as_u16());
        self.database()
            .read(move |connection| load_recent(connection, count))
            .await
    }
}

impl JournalRemovalRepository for JournalStore<'_> {
    async fn remove_journal_entry(
        &self,
        entry: JournalEntryId,
    ) -> Result<JournalRemoval, SystemPortError> {
        let Ok(key) = i64::try_from(*entry.as_u64()) else {
            return Ok(JournalRemoval::AlreadyGone);
        };
        self.database()
            .write(move |tx| {
                let _reviews = tx.execute(sql::DELETE_REVIEWS, [key])?;
                let removed = tx.execute(sql::DELETE_ENTRY, [key])?;
                Ok(if removed == 0 {
                    JournalRemoval::AlreadyGone
                } else {
                    JournalRemoval::Removed
                })
            })
            .await
    }
}

impl JournalReviewRepository for SqliteRepositories {
    async fn append_journal_review(
        &self,
        review: &NewJournalReview,
    ) -> Result<JournalReviewAppend, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        JournalStore::new(database)
            .append_journal_review(review)
            .await
    }

    async fn recent_journal_reviews(
        &self,
        limit: JournalReadLimit,
    ) -> Result<Vec<JournalReview>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        JournalStore::new(database)
            .recent_journal_reviews(limit)
            .await
    }
}

impl JournalRemovalRepository for SqliteRepositories {
    async fn remove_journal_entry(
        &self,
        entry: JournalEntryId,
    ) -> Result<JournalRemoval, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        JournalStore::new(database)
            .remove_journal_entry(entry)
            .await
    }
}
