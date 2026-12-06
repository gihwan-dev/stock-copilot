CREATE TABLE rule_signal_snapshots (
    id INTEGER PRIMARY KEY,
    snapshot_id TEXT NOT NULL UNIQUE,
    occurrence_id TEXT,
    instrument TEXT NOT NULL,
    market TEXT NOT NULL CHECK (market IN ('kr', 'us')),
    symbol TEXT NOT NULL,
    direction TEXT NOT NULL CHECK (direction IN ('buy', 'sell')),
    signal_year INTEGER NOT NULL CHECK (signal_year BETWEEN 1 AND 9999),
    signal_month INTEGER NOT NULL CHECK (signal_month BETWEEN 1 AND 12),
    signal_day INTEGER NOT NULL CHECK (signal_day BETWEEN 1 AND 31),
    raised_seconds INTEGER NOT NULL,
    raised_nanos INTEGER NOT NULL CHECK (raised_nanos BETWEEN 0 AND 999999999),
    raised_offset INTEGER NOT NULL CHECK (raised_offset BETWEEN -86340 AND 86340 AND raised_offset % 60 = 0),
    rule_version TEXT NOT NULL CHECK (length(rule_version) = 16),
    snapshot_payload TEXT NOT NULL
) STRICT;
CREATE INDEX rule_signal_snapshots_market ON rule_signal_snapshots(market, id);
CREATE INDEX rule_signal_snapshots_instrument ON rule_signal_snapshots(instrument, id);
CREATE INDEX rule_signal_snapshots_occurrence ON rule_signal_snapshots(occurrence_id);
CREATE TRIGGER rule_signal_snapshots_no_update BEFORE UPDATE ON rule_signal_snapshots BEGIN SELECT RAISE(ABORT, 'rule signal snapshots are append only'); END;
CREATE TRIGGER rule_signal_snapshots_no_delete BEFORE DELETE ON rule_signal_snapshots BEGIN SELECT RAISE(ABORT, 'rule signal snapshots are append only'); END;
CREATE TRIGGER rule_signal_snapshots_no_replace BEFORE INSERT ON rule_signal_snapshots WHEN EXISTS (SELECT 1 FROM rule_signal_snapshots WHERE snapshot_id = NEW.snapshot_id) BEGIN SELECT RAISE(ABORT, 'rule signal snapshots are append only'); END;
CREATE TABLE rule_signal_outcomes (
    id INTEGER PRIMARY KEY,
    snapshot_id TEXT NOT NULL REFERENCES rule_signal_snapshots(snapshot_id),
    horizon INTEGER NOT NULL CHECK (horizon IN (5, 20, 60)),
    judged_seconds INTEGER NOT NULL,
    judged_nanos INTEGER NOT NULL CHECK (judged_nanos BETWEEN 0 AND 999999999),
    judged_offset INTEGER NOT NULL CHECK (judged_offset BETWEEN -86340 AND 86340 AND judged_offset % 60 = 0),
    status TEXT NOT NULL CHECK (status IN ('resolved', 'unavailable')),
    outcome_payload TEXT NOT NULL,
    UNIQUE (snapshot_id, horizon)
) STRICT;
CREATE INDEX rule_signal_outcomes_snapshot ON rule_signal_outcomes(snapshot_id, horizon);
CREATE TRIGGER rule_signal_outcomes_no_update BEFORE UPDATE ON rule_signal_outcomes BEGIN SELECT RAISE(ABORT, 'rule signal outcomes are append only'); END;
CREATE TRIGGER rule_signal_outcomes_no_delete BEFORE DELETE ON rule_signal_outcomes BEGIN SELECT RAISE(ABORT, 'rule signal outcomes are append only'); END;
CREATE TRIGGER rule_signal_outcomes_no_replace BEFORE INSERT ON rule_signal_outcomes WHEN EXISTS (SELECT 1 FROM rule_signal_outcomes WHERE snapshot_id = NEW.snapshot_id AND horizon = NEW.horizon) BEGIN SELECT RAISE(ABORT, 'rule signal outcomes are append only'); END;
