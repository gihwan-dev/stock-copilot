CREATE TABLE journal_reviews (
    id INTEGER PRIMARY KEY,
    entry_id INTEGER NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE,
    body TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
    written_seconds INTEGER NOT NULL,
    written_nanos INTEGER NOT NULL CHECK (written_nanos BETWEEN 0 AND 999999999),
    written_offset INTEGER NOT NULL CHECK (written_offset BETWEEN -86340 AND 86340 AND written_offset % 60 = 0)
) STRICT;
CREATE INDEX journal_reviews_entry ON journal_reviews(entry_id, written_seconds, written_nanos, id);
