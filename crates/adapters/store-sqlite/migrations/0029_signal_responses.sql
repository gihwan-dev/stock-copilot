CREATE TABLE signal_responses (
    id INTEGER PRIMARY KEY,
    snapshot_id TEXT NOT NULL UNIQUE REFERENCES rule_signal_snapshots(snapshot_id),
    response TEXT NOT NULL CHECK (response IN ('executed', 'skipped')),
    proposal_id TEXT CHECK (proposal_id IS NULL OR (response = 'executed' AND length(proposal_id) BETWEEN 1 AND 64)),
    responded_seconds INTEGER NOT NULL,
    responded_nanos INTEGER NOT NULL CHECK (responded_nanos BETWEEN 0 AND 999999999),
    responded_offset INTEGER NOT NULL CHECK (responded_offset BETWEEN -86340 AND 86340 AND responded_offset % 60 = 0)
) STRICT;
CREATE TRIGGER signal_responses_no_update BEFORE UPDATE ON signal_responses BEGIN SELECT RAISE(ABORT, 'signal responses are append only'); END;
CREATE TRIGGER signal_responses_no_delete BEFORE DELETE ON signal_responses BEGIN SELECT RAISE(ABORT, 'signal responses are append only'); END;
CREATE TRIGGER signal_responses_no_replace BEFORE INSERT ON signal_responses WHEN EXISTS (SELECT 1 FROM signal_responses WHERE snapshot_id = NEW.snapshot_id) BEGIN SELECT RAISE(ABORT, 'signal responses are append only'); END;
