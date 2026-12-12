use crate::estimates::codec::invalid;
use crate::{Database, SqliteRepositories, shared::opened, sql::journal as sql};
use application::{
    JournalReadLimit, JournalRepository, NewJournalEntry, SystemPort, SystemPortError,
};
use domain::{
    CalendarDate, CalendarYear, DayNumber, JournalEntry, JournalEntryId, JournalText, MonthNumber,
    Nanosecond, OffsetSeconds, Timestamp, UnixSeconds,
};
use rusqlite::{Connection, Row, params};

fn decode_entry(row: &Row<'_>) -> rusqlite::Result<JournalEntry> {
    let id = u64::try_from(row.get::<_, i64>(0)?).map_err(invalid)?;
    let date = CalendarDate::from_parts(
        CalendarYear::new(i32::try_from(row.get::<_, i64>(1)?).map_err(invalid)?),
        MonthNumber::new(u8::try_from(row.get::<_, i64>(2)?).map_err(invalid)?),
        DayNumber::new(u8::try_from(row.get::<_, i64>(3)?).map_err(invalid)?),
    )
    .map_err(invalid)?;
    let text = JournalText::try_new(&row.get::<_, String>(4)?).map_err(invalid)?;
    let written_at = Timestamp::from_parts(
        UnixSeconds::new(row.get(5)?),
        Nanosecond::new(u32::try_from(row.get::<_, i64>(6)?).map_err(invalid)?),
        OffsetSeconds::new(i32::try_from(row.get::<_, i64>(7)?).map_err(invalid)?),
    )
    .map_err(invalid)?;
    Ok(JournalEntry {
        id: JournalEntryId::new(id),
        date,
        text,
        written_at,
    })
}

fn load_recent(connection: &Connection, limit: i64) -> rusqlite::Result<Vec<JournalEntry>> {
    let mut statement = connection.prepare(sql::RECENT_ENTRIES)?;
    statement.query_map([limit], decode_entry)?.collect()
}

#[derive(Debug)]
pub struct JournalStore<'database> {
    database: &'database Database,
}

impl<'database> JournalStore<'database> {
    #[must_use]
    pub const fn new(database: &'database Database) -> Self {
        Self { database }
    }

    pub(crate) const fn database(&self) -> &'database Database {
        self.database
    }
}

impl JournalRepository for JournalStore<'_> {
    async fn append_journal_entry(
        &self,
        entry: &NewJournalEntry,
    ) -> Result<JournalEntryId, SystemPortError> {
        let year = i64::from(*entry.date.year().as_i32());
        let month = i64::from(*entry.date.month().as_u8());
        let day = i64::from(*entry.date.day().as_u8());
        let body = entry.text.as_str().to_owned();
        let at = entry.written_at;
        self.database
            .write(move |tx| {
                tx.execute(
                    sql::INSERT_ENTRY,
                    params![
                        year,
                        month,
                        day,
                        body,
                        *at.utc_seconds().as_i64(),
                        i64::from(*at.nanosecond().as_u32()),
                        i64::from(*at.offset_seconds().as_i32())
                    ],
                )?;
                let id = u64::try_from(tx.last_insert_rowid()).map_err(invalid)?;
                Ok(JournalEntryId::new(id))
            })
            .await
    }

    async fn recent_journal_entries(
        &self,
        limit: JournalReadLimit,
    ) -> Result<Vec<JournalEntry>, SystemPortError> {
        let count = i64::from(*limit.as_u16());
        self.database
            .read(move |connection| load_recent(connection, count))
            .await
    }
}

impl JournalRepository for SqliteRepositories {
    async fn append_journal_entry(
        &self,
        entry: &NewJournalEntry,
    ) -> Result<JournalEntryId, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        JournalStore::new(database)
            .append_journal_entry(entry)
            .await
    }

    async fn recent_journal_entries(
        &self,
        limit: JournalReadLimit,
    ) -> Result<Vec<JournalEntry>, SystemPortError> {
        let guard = self.shared().read().await;
        let database = opened(guard.as_ref(), SystemPort::Repository)?;
        JournalStore::new(database)
            .recent_journal_entries(limit)
            .await
    }
}
