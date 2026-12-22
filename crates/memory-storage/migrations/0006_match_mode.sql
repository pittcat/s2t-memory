ALTER TABLE rules ADD COLUMN match_mode TEXT NOT NULL DEFAULT 'exact'
  CHECK (match_mode IN ('exact', 'case_insensitive', 'normalized'));
