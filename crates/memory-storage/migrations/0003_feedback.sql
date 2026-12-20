ALTER TABLE observations ADD COLUMN extra_hits INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS feedback_daily (
  day TEXT NOT NULL,
  rule_id TEXT NOT NULL REFERENCES rules (id) ON DELETE CASCADE,
  revision INTEGER NOT NULL CHECK (revision >= 1),
  source TEXT NOT NULL CHECK (length(source) > 0),
  target TEXT NOT NULL CHECK (length(target) > 0),
  outcome TEXT NOT NULL CHECK (outcome IN ('kept', 'reverted', 'competing', 'unknown')),
  count INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (day, rule_id, revision, source, target, outcome)
);

CREATE INDEX IF NOT EXISTS feedback_daily_rule_idx
  ON feedback_daily (rule_id, revision);

CREATE TABLE IF NOT EXISTS feedback_occurrences (
  occurrence_id TEXT NOT NULL CHECK (length(occurrence_id) > 0),
  rule_id TEXT NOT NULL REFERENCES rules (id) ON DELETE CASCADE,
  revision INTEGER NOT NULL CHECK (revision >= 1),
  source TEXT NOT NULL CHECK (length(source) > 0),
  target TEXT NOT NULL CHECK (length(target) > 0),
  display_start INTEGER NOT NULL CHECK (display_start >= 0),
  display_end INTEGER NOT NULL CHECK (display_end >= display_start),
  utterance_id TEXT NOT NULL REFERENCES commits (utterance_id) ON DELETE CASCADE,
  outcome TEXT NOT NULL CHECK (outcome IN ('kept', 'reverted', 'competing', 'unknown')),
  received_at TEXT NOT NULL,
  PRIMARY KEY (utterance_id, occurrence_id, rule_id, revision, display_start, display_end)
);

CREATE INDEX IF NOT EXISTS feedback_occurrences_received_idx
  ON feedback_occurrences (received_at);
CREATE INDEX IF NOT EXISTS feedback_occurrences_utterance_idx
  ON feedback_occurrences (utterance_id);

CREATE TABLE IF NOT EXISTS strategy_coverage (
  day TEXT NOT NULL,
  strategy TEXT NOT NULL,
  count INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (day, strategy)
);
