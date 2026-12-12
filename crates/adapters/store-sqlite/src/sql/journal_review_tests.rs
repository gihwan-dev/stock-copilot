pub(crate) const ORPHAN_REVIEW: &str = "INSERT INTO journal_reviews(entry_id, body, written_seconds, written_nanos, written_offset) VALUES (999, 'x', 1, 0, 32400)";
pub(crate) const EMPTY_REVIEW: &str = "INSERT INTO journal_reviews(entry_id, body, written_seconds, written_nanos, written_offset) VALUES (1, '', 1, 0, 32400)";
pub(crate) const LONG_REVIEW: &str = "INSERT INTO journal_reviews(entry_id, body, written_seconds, written_nanos, written_offset) VALUES (1, printf('%.4001c', 'x'), 1, 0, 32400)";
