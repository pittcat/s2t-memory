# Incremental dictionary refresh

`scripts/refresh.py` is deterministic and only reads metadata/hashes and writes
private JSON metadata files. It never executes project content, edits SQLite or
calls CLI apply on its own.

## Private baseline location

Store the baseline **outside the project directory**, for example under
`~/.local/share/s2t-memory-dictionary/<project-digest>/baseline.json` with the
directory `0700` and file `0600`. It contains only metadata needed for refresh:

```json
{
  "version": 1,
  "library_id": "d-...",
  "accepted_version": 3,
  "revision": 7,
  "git_head": "abc123...",
  "files": {"README.md": "<sha256>", "docs/setup.md": "<sha256>"},
  "source": "synthetic:project",
  "license": "MIT",
  "terms": [
    {
      "target": "Neovim",
      "aliases": ["牛维姆"],
      "source_type": "project",
      "sources": ["README.md", "docs/setup.md"]
    }
  ],
  "locked_targets": ["CustomName"],
  "excluded_targets": ["RemovedTerm"],
  "excluded_aliases": [{"target": "Neovim", "alias": "old-alias"}],
  "rejected_pairs": [{"source": "牛维姆", "target": "Neovim"}]
}
```

It does **not** store file contents, transcripts, audio or private sentences.

## Deterministic comparison

1. `scan` reads `git ls-files -z` (tracked regular files only) and hashes each
   allowed file. Untracked files are opt-in with `--allow-untracked`.
2. `update` checks baseline reliability:
   - reliable only if baseline library ID and accepted version match the current
     CLI `memory dictionary show`, and the current Git HEAD is the same as or a
     descendant of the baseline `git_head`;
   - missing baseline/Git base, diverged branch, rollback, or library/version
     mismatch switches to `full_reconcile` (or `no_baseline`); in that mode the
     script re-reads the current library and **only suggests additions** while
     preserving the current content.
3. Changes use `git diff -z --name-status` plus current file digests:
   - renames transfer a term's old source path to the new path;
   - deleting one of several sources removes only that source;
   - when a term has no remaining source or is absent from a complete
     extraction, mark it `suspected_stale` (and keep it in the draft until the
     user chooses);
   - an unreadable file or interrupted scan sets `coverage_complete: false` and
     never marks terms stale.
4. Manual decisions win:
   - edits in the current dictionary relative to the accepted baseline are
     locked and preserved (`preserved_manual` / `conflict` when extraction
     disagrees);
   - manual removals become exclusions and are not re-added;
   - previously rejected pairs are suppressed (`suppressed_rejected`) and never
     restored.
5. The merged full draft is written to `--out`; `--report` contains every
   change with source paths and decision; `--state-out` records file digests,
   library revision/version and term/draft digests for preview verification.
   Repeated refresh with no differences produces an empty `changes` list.

## Preview and commit sequence

1. Run CLI preview (`memory dictionary import ...` without `--apply`), show the
   differences to the user and get explicit confirmation.
2. Before applying, verify participating files and the current library did not
   change:

   ```bash
   python3 scripts/refresh.py verify-preview --root <ROOT> \
     --state <STATE_JSON> --current <CURRENT_SHOW_JSON>
   ```

   If any file or the human-edited dictionary changed, the command exits `3`
   with `re_preview_required: true`; discard the old preview and re-preview.
3. Apply with `--apply --preview-token <TOKEN>`.
4. Save the accepted baseline atomically (temp file + fsync + rename, mode
   `0600`):

   ```bash
   python3 scripts/refresh.py record-accepted \
     --baseline <BASELINE> --library-id <ID> --version <V> --revision <R> \
     --draft <DRAFT_JSON> --report <REPORT_JSON>
   ```

   If the CLI commit succeeds but local baseline writing fails, the script
   exits `4` with `committed_version`, `committed_revision` and
   `rebuild_required: true`. Report the committed version and instruct the
   user to re-read the current dictionary next time; do not re-apply. Because a
   same-content apply is a no-op, a later refresh will not create a duplicate
   version.
