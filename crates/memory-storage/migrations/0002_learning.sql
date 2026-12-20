CREATE TABLE IF NOT EXISTS policy_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  mode TEXT NOT NULL CHECK (mode IN ('legacy', 'shadow', 'auto')),
  policy_version TEXT NOT NULL CHECK (length(policy_version) > 0),
  auto_confirmed_version TEXT,
  updated_at TEXT NOT NULL
);

INSERT OR IGNORE INTO policy_state(id, mode, policy_version, auto_confirmed_version, updated_at)
VALUES (1, 'legacy', 'dynamic-v1', NULL, '1970-01-01T00:00:00Z');

CREATE TABLE IF NOT EXISTS rule_meta (
  rule_id TEXT PRIMARY KEY REFERENCES rules (id) ON DELETE CASCADE,
  experiment_policy_version TEXT,
  confirmed_revision INTEGER,
  auto_policy_version TEXT,
  auto_revision INTEGER
);

CREATE TABLE IF NOT EXISTS observations (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  scope TEXT NOT NULL CHECK (scope IN ('personal')),
  source TEXT NOT NULL CHECK (length(source) > 0),
  target TEXT NOT NULL CHECK (length(target) > 0),
  utterance_id TEXT NOT NULL REFERENCES commits (utterance_id) ON DELETE CASCADE,
  category TEXT NOT NULL CHECK (category IN ('case_separator', 'term_like', 'latin_near', 'cjk_homophone')),
  occurrences INTEGER NOT NULL CHECK (occurrences >= 1),
  feature_version INTEGER NOT NULL CHECK (feature_version >= 1),
  received_at TEXT NOT NULL,
  received_date TEXT NOT NULL,
  CHECK (source <> target),
  UNIQUE (scope, source, target, utterance_id)
);

CREATE INDEX IF NOT EXISTS observations_source_time_idx
  ON observations (scope, source, received_at);
CREATE INDEX IF NOT EXISTS observations_received_idx
  ON observations (received_at);
CREATE INDEX IF NOT EXISTS observations_date_idx
  ON observations (received_date);

CREATE TABLE IF NOT EXISTS daily_stats (
  day TEXT NOT NULL,
  strategy TEXT NOT NULL,
  category TEXT NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN (
    'consistent', 'conflict', 'unknown',
    'excluded_applied', 'excluded_protected', 'excluded_overturned'
  )),
  count INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (day, strategy, category, outcome)
);

CREATE TABLE IF NOT EXISTS skip_daily (
  day TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  reason TEXT NOT NULL,
  count INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (day, policy_version, reason)
);

CREATE TABLE IF NOT EXISTS telemetry_daily (
  day TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  metric TEXT NOT NULL,
  count INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (day, policy_version, metric)
);

CREATE TABLE IF NOT EXISTS competitions (
  scope TEXT NOT NULL CHECK (scope IN ('personal')),
  source TEXT NOT NULL CHECK (length(source) > 0),
  target TEXT NOT NULL CHECK (length(target) > 0),
  utterance_id TEXT NOT NULL REFERENCES commits (utterance_id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  created_date TEXT NOT NULL,
  PRIMARY KEY (scope, source, target, utterance_id)
);

CREATE INDEX IF NOT EXISTS competitions_source_time_idx
  ON competitions (scope, source, created_at);
