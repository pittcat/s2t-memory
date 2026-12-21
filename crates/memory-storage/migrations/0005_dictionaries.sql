CREATE TABLE IF NOT EXISTS dictionaries (
  id TEXT PRIMARY KEY CHECK (length(id) > 0 AND length(id) <= 64),
  scope TEXT NOT NULL CHECK (scope IN ('personal', 'project')),
  project_id TEXT NOT NULL DEFAULT '',
  name TEXT NOT NULL CHECK (length(name) > 0 AND length(name) <= 128),
  current_version INTEGER CHECK (current_version IS NULL OR current_version >= 1),
  latest_version INTEGER NOT NULL DEFAULT 0 CHECK (latest_version >= 0),
  enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
  revision INTEGER NOT NULL CHECK (revision >= 1),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK (
    (scope = 'personal' AND project_id = '')
    OR (scope = 'project' AND length(project_id) > 0)
  ),
  UNIQUE (scope, project_id, name)
);

CREATE TABLE IF NOT EXISTS dictionary_versions (
  dictionary_id TEXT NOT NULL REFERENCES dictionaries (id) ON DELETE CASCADE,
  version INTEGER NOT NULL CHECK (version >= 1),
  digest TEXT NOT NULL CHECK (length(digest) > 0),
  source TEXT NOT NULL CHECK (length(source) > 0),
  license TEXT NOT NULL CHECK (length(license) > 0),
  index_version INTEGER NOT NULL CHECK (index_version >= 1),
  index_capabilities TEXT NOT NULL,
  term_count INTEGER NOT NULL CHECK (term_count >= 0),
  alias_count INTEGER NOT NULL CHECK (alias_count >= 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (dictionary_id, version)
);

CREATE TABLE IF NOT EXISTS dictionary_terms (
  dictionary_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
  target TEXT NOT NULL CHECK (length(target) > 0 AND length(target) <= 256),
  source_type TEXT NOT NULL CHECK (source_type IN ('project', 'document', 'user', 'inferred')),
  PRIMARY KEY (dictionary_id, version, target),
  FOREIGN KEY (dictionary_id, version)
    REFERENCES dictionary_versions (dictionary_id, version) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS dictionary_aliases (
  dictionary_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  target TEXT NOT NULL,
  alias TEXT NOT NULL CHECK (length(alias) > 0 AND length(alias) <= 256),
  ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
  PRIMARY KEY (dictionary_id, version, target, alias),
  CHECK (alias <> target),
  FOREIGN KEY (dictionary_id, version, target)
    REFERENCES dictionary_terms (dictionary_id, version, target) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS dictionary_index (
  dictionary_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  capability TEXT NOT NULL,
  key TEXT NOT NULL,
  form TEXT NOT NULL,
  target TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('alias', 'target')),
  source_type TEXT NOT NULL,
  PRIMARY KEY (dictionary_id, version, capability, key, form, target, kind),
  FOREIGN KEY (dictionary_id, version)
    REFERENCES dictionary_versions (dictionary_id, version) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS dictionary_index_lookup_idx
  ON dictionary_index (capability, key, dictionary_id, version);

CREATE TABLE IF NOT EXISTS dictionary_export_grants (
  dictionary_id TEXT NOT NULL REFERENCES dictionaries (id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  target TEXT NOT NULL,
  granted_at TEXT NOT NULL,
  PRIMARY KEY (dictionary_id, version, target),
  FOREIGN KEY (dictionary_id, version)
    REFERENCES dictionary_versions (dictionary_id, version) ON DELETE CASCADE
);
