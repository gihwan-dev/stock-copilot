pub(crate) const UPDATE_SNAPSHOT: &str = "UPDATE rule_signal_snapshots SET symbol = '000660'";
pub(crate) const DELETE_SNAPSHOT: &str = "DELETE FROM rule_signal_snapshots";
pub(crate) const UPDATE_OUTCOME: &str = "UPDATE rule_signal_outcomes SET status = 'resolved'";
pub(crate) const DELETE_OUTCOME: &str = "DELETE FROM rule_signal_outcomes";
pub(crate) const BAD_HORIZON: &str = "INSERT INTO rule_signal_outcomes(snapshot_id, horizon, judged_seconds, judged_nanos, judged_offset, status, outcome_payload) VALUES ('snap-immutable', 10, 1, 0, 0, 'unavailable', 'bad')";
