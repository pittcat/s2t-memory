CREATE TABLE IF NOT EXISTS projects (
  project_id TEXT PRIMARY KEY CHECK (length(project_id) > 0 AND length(project_id) <= 128),
  revision INTEGER NOT NULL CHECK (revision >= 1),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS project_packs (
  project_id TEXT NOT NULL REFERENCES projects (project_id) ON DELETE CASCADE,
  pack_id TEXT NOT NULL CHECK (length(pack_id) > 0 AND length(pack_id) <= 64),
  version INTEGER NOT NULL CHECK (version >= 1),
  license TEXT NOT NULL CHECK (length(license) > 0),
  source TEXT NOT NULL CHECK (length(source) > 0),
  digest TEXT NOT NULL CHECK (length(digest) > 0),
  enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
  current INTEGER NOT NULL CHECK (current IN (0, 1)),
  imported_at TEXT NOT NULL,
  PRIMARY KEY (project_id, pack_id, version)
);

CREATE UNIQUE INDEX IF NOT EXISTS project_packs_current_idx
  ON project_packs (project_id, pack_id)
  WHERE current = 1;

CREATE TABLE IF NOT EXISTS project_terms (
  project_id TEXT NOT NULL REFERENCES projects (project_id) ON DELETE CASCADE,
  pack_id TEXT NOT NULL CHECK (length(pack_id) > 0),
  pack_version INTEGER NOT NULL CHECK (pack_version >= 0),
  source TEXT NOT NULL CHECK (length(source) > 0 AND length(source) <= 256),
  target TEXT NOT NULL CHECK (length(target) > 0 AND length(target) <= 256),
  status TEXT NOT NULL CHECK (status IN ('candidate')),
  origin TEXT NOT NULL CHECK (origin IN ('pack', 'manual')),
  created_at TEXT NOT NULL,
  CHECK (source <> target),
  PRIMARY KEY (project_id, pack_id, pack_version, source, target)
);

CREATE TABLE IF NOT EXISTS project_rejections (
  project_id TEXT NOT NULL REFERENCES projects (project_id) ON DELETE CASCADE,
  source TEXT NOT NULL CHECK (length(source) > 0 AND length(source) <= 256),
  target TEXT NOT NULL CHECK (length(target) > 0 AND length(target) <= 256),
  created_at TEXT NOT NULL,
  CHECK (source <> target),
  PRIMARY KEY (project_id, source, target)
);

CREATE TABLE IF NOT EXISTS project_export_grants (
  project_id TEXT NOT NULL REFERENCES projects (project_id) ON DELETE CASCADE,
  target TEXT NOT NULL CHECK (length(target) > 0 AND length(target) <= 256),
  source TEXT NOT NULL CHECK (length(source) > 0 AND length(source) <= 256),
  pack_id TEXT NOT NULL CHECK (length(pack_id) > 0),
  pack_version INTEGER NOT NULL CHECK (pack_version >= 0),
  granted_at TEXT NOT NULL,
  PRIMARY KEY (project_id, target, source, pack_id, pack_version)
);
