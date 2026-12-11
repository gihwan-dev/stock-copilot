CREATE TABLE journal_entries (
    id INTEGER PRIMARY KEY,
    entry_year INTEGER NOT NULL CHECK (entry_year BETWEEN 1 AND 9999),
    entry_month INTEGER NOT NULL CHECK (entry_month BETWEEN 1 AND 12),
    entry_day INTEGER NOT NULL CHECK (entry_day BETWEEN 1 AND 31),
    body TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
    written_seconds INTEGER NOT NULL,
    written_nanos INTEGER NOT NULL CHECK (written_nanos BETWEEN 0 AND 999999999),
    written_offset INTEGER NOT NULL CHECK (written_offset BETWEEN -86340 AND 86340 AND written_offset % 60 = 0)
) STRICT;
CREATE INDEX journal_entries_written ON journal_entries(written_seconds, written_nanos, id);
