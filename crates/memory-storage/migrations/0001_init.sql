CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS rules (
  id TEXT PRIMARY KEY,
  scope TEXT NOT NULL CHECK (scope IN ('personal')),
  source TEXT NOT NULL CHECK (length(source) > 0),
  target TEXT NOT NULL CHECK (length(target) > 0),
  state TEXT NOT NULL CHECK (state IN ('pending', 'active', 'paused', 'rejected', 'disabled')),
  origin TEXT NOT NULL CHECK (origin IN ('learned', 'manual', 'imported')),
  revision INTEGER NOT NULL CHECK (revision >= 1),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK (source <> target),
  UNIQUE (scope, source, target)
);

CREATE UNIQUE INDEX IF NOT EXISTS rules_active_source
  ON rules (scope, source)
  WHERE state = 'active';

CREATE INDEX IF NOT EXISTS rules_state_idx ON rules (state);

CREATE TABLE IF NOT EXISTS commits (
  event_id TEXT PRIMARY KEY,
  utterance_id TEXT NOT NULL UNIQUE,
  committed_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS evidence (
  rule_id TEXT NOT NULL REFERENCES rules (id) ON DELETE CASCADE,
  utterance_id TEXT NOT NULL REFERENCES commits (utterance_id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('correction', 'reverted', 'paused', 'manual', 'imported')),
  occurrences INTEGER NOT NULL CHECK (occurrences >= 1),
  stage TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE (rule_id, utterance_id, kind)
);

CREATE INDEX IF NOT EXISTS evidence_rule_idx ON evidence (rule_id);
CREATE INDEX IF NOT EXISTS evidence_created_idx ON evidence (created_at);
