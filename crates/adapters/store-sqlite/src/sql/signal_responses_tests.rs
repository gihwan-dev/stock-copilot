pub(crate) const RESPONSE_ROWS: &str =
    "SELECT snapshot_id, response, proposal_id FROM signal_responses ORDER BY id";
pub(crate) const UPDATE_RESPONSE: &str = "UPDATE signal_responses SET response = 'executed'";
pub(crate) const DELETE_RESPONSE: &str = "DELETE FROM signal_responses";
pub(crate) const REPLACE_RESPONSE: &str = "INSERT OR REPLACE INTO signal_responses(snapshot_id, response, proposal_id, responded_seconds, responded_nanos, responded_offset) VALUES ('snap-a', 'executed', 'p-1', 1, 0, 0)";
pub(crate) const SKIP_WITH_PROPOSAL: &str = "INSERT INTO signal_responses(snapshot_id, response, proposal_id, responded_seconds, responded_nanos, responded_offset) VALUES ('snap-b', 'skipped', 'p-1', 1, 0, 0)";
pub(crate) const UNKNOWN_SNAPSHOT: &str = "INSERT INTO signal_responses(snapshot_id, response, proposal_id, responded_seconds, responded_nanos, responded_offset) VALUES ('snap-missing', 'skipped', NULL, 1, 0, 0)";
