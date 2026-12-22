# Dictionary formats and CLI contracts

All inputs are UTF-8. A leading UTF-8 BOM and CRLF line endings are accepted.
Fields are trimmed externally and then validated: non-empty, at most 256 UTF-8
bytes per term/alias, no control characters, and no identity alias
(`alias == target`). Case and internal spaces are preserved. Duplicate rows or
entries are reported and skipped; an alias pointing to more than one target is
a conflict. One version may contain at most **10,000 standard terms and aliases
combined** (not truncated; split into module dictionaries instead).

Source metadata is required: `source` (non-empty, ≤1024 bytes) and `license`
(non-empty, ≤256 bytes, not `unknown`/`NOASSERTION`). Unknown license only
produces a draft and cannot be applied.

## JSON dictionary format (format version 1)

```json
{
  "kind": "s2t-memory-dictionary",
  "format_version": 1,
  "source": "synthetic:editor-notes",
  "license": "MIT",
  "terms": [
    {
      "target": "Neovim",
      "aliases": ["牛维姆"],
      "source_type": "project"
    },
    {
      "target": "LSP",
      "aliases": null,
      "source_type": "user"
    }
  ]
}
```

- `kind` must be `s2t-memory-dictionary`; `format_version` must be `1`.
- `aliases` may be `null`/omitted (standard term with no alias) or an array.
- `source_type` must be one of:
  - `project` — standard term actually observed in authorized project material;
  - `document` — term observed in an explicitly supplied document;
  - `user` — spelling or alias supplied by the user;
  - `inferred` — agent-guessed transliteration/suggestion; leave unselected by
    default in drafts unless the user selects it.

## TXT dictionary format

One standard word per line, no aliases. Provide metadata via flags:

```bash
s2t-memory --data-dir <DIR> memory dictionary import \
  --input terms.txt --format txt --name editor-terms --scope personal \
  --source "synthetic:user-list" --license MIT --source-type user
```

Empty lines, overlong terms and control characters are reported as invalid
preview entries; apply rejects the whole batch.

## CSV correction pairs (`memory import`)

Fixed header `source,target`; standard CSV quoting, double-quote escaping and
commas in quoted fields are supported. CSV pairs import as **pending personal
correction rules**, not dictionary terms, and only become exact replacements
after separate approval.

```bash
# Preview is read-only (no migration, cleanup or file creation)
s2t-memory --data-dir <DIR> memory import \
  --input pairs.csv --format csv
# Apply requires both --apply and the preview token
s2t-memory --data-dir <DIR> memory import \
  --input pairs.csv --format csv --apply --preview-token <TOKEN>
```

The legacy `memory import --input export.json` behavior (default `--format
json`) is unchanged. Use `--format csv` explicitly for CSV. CSV preview returns
`total`, `valid`, `to_import`, `duplicates`, `conflicts`, `invalid`,
`preview_token`; any invalid row or unresolved conflict blocks the whole apply
(`invalid_export` / `conflict`) with zero partial writes.

## Candidate dictionary preview and apply

`memory dictionary import` always requires `--format txt|json`, `--name` and
an explicit `--scope personal|project` (project scope also requires a valid
`--project-id`). Without `--apply` it is strictly read-only: it opens the
database read-only, reports counts, duplicates, conflicts, invalid entries,
`pending_add`, `pending_remove`, stable line numbers/entry IDs, `expected_revision`,
`target_version`, `unchanged` and a `preview_token`.

Preview shape highlights:

```json
{
  "v": 1,
  "ok": true,
  "mode": "preview",
  "applied": false,
  "scope": "personal",
  "name": "editor",
  "expected_revision": 0,
  "target_version": 1,
  "total": 2,
  "terms": 2,
  "aliases": 1,
  "valid": 2,
  "invalid": [],
  "duplicates": [],
  "conflicts": [],
  "pending_add": [
    {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project", "action": "add"}
  ],
  "pending_remove": [],
  "unchanged": false,
  "preview_token": "dtok-...",
  "index_version": 1,
  "index_capabilities": ["literal_v1", "pinyin_v1", "spelling_v1", "unicode_fold_v1"]
}
```

Apply requires `--apply --preview-token <TOKEN>`. The token binds normalized
content, scope/project/name, library ID, DB generation, expected revision,
target version, conflicts and index capabilities. Changing the input or state
returns `stale_suggestion`; re-run preview. First create requires the name to
be absent (same project/name as an old project pack returns `conflict` — rename
one). Same content does not bump version/revision. Versions are immutable;
rollback switches the current pointer and the next update uses
`max_historical_version + 1`.

Management commands:

```bash
s2t-memory --data-dir <DIR> memory dictionary list  --scope personal
s2t-memory --data-dir <DIR> memory dictionary show  --name editor --scope personal [--version N]
s2t-memory --data-dir <DIR> memory dictionary enable  --name editor --scope personal --expected-revision R
s2t-memory --data-dir <DIR> memory dictionary disable --name editor --scope personal --expected-revision R
s2t-memory --data-dir <DIR> memory dictionary rollback --name editor --scope personal --expected-revision R [--to-version N]
s2t-memory --data-dir <DIR> memory dictionary delete --name editor --scope personal --expected-revision R --yes
s2t-memory --data-dir <DIR> memory dictionary allow-export --name editor --scope personal --expected-revision R --target Neovim [--version N]
s2t-memory --data-dir <DIR> memory dictionary revoke-export --name editor --scope personal --expected-revision R --target Neovim [--version N]
```

Disable persists across updates; rollback preserves the enabled/disabled state
and clears grants. Update also clears all old export grants. Delete requires
`--yes`, cascades versions/terms/aliases/index/grants, and does not delete
independent rules or rejection records. Deleting then recreating the same name
allocates a new library ID, so old preview tokens are rejected.

## Authorized hotword export

Hotword files are generated only when the user runs export. Dictionary targets
require an explicit grant for the **current** version and standard target:

```bash
s2t-memory --data-dir <DIR> memory export-hotwords \
  --output hotwords.txt --dictionary editor --scope personal
```

For project dictionaries require `--scope project --project-id <ID>`. Export
requires the dictionary to be enabled and current, scope/project must match,
and only granted standard targets are written (one per line, deduplicated,
mode `0600`); aliases, source metadata, IDs and other projects are never
written. Default personal export without `--dictionary` is unchanged and never
contains project data. Disabled dictionaries export zero terms.

## Error codes

- `invalid_request` / `bad_arguments`: missing flags, wrong scope/project ID,
  or missing preview token with `--apply`.
- `invalid_export`: malformed UTF-8/JSON/CSV, wrong kind/version, missing
  source/license, invalid entries, over 10,000 entries, or invalid index input.
  Error responses contain only the stable code and never echo input bodies.
- `conflict`: alias mapped to multiple targets, same project/name old pack
  conflict, or existing source conflict for CSV.
- `stale_suggestion`: preview token mismatch, concurrent update, wrong expected
  revision, or stale version pointer.
- `confirmation_required`: dictionary delete without `--yes`.
- `not_ready`: preview/list/show on a missing or older-schema database; read-only
  commands never migrate or clean up.

## Rule match-mode suggestions from dictionary preview (schema 6)

`memory dictionary import` preview responses include additive read-only
`rule_suggestions` derived from standard terms (their lowercase ASCII variant when
different) and explicit user-supplied aliases:

- Each item has `source`, `target`, `recommended_match_mode`
  (`exact|case_insensitive|normalized`), `reason`, `source_origin`
  (`lowercase_standard_term` or `explicit_dictionary_alias`), optional `risk`,
  `coverage_examples`, `not_covered_examples`, and `confirmation_required: true`.
- When the derived source equals the target, only the dictionary term is kept and no
  identity/no-op rule suggestion is emitted.
- Suggestions are read-only and never created or activated by dictionary apply.
  Preview with `memory preview --source S --target T --match-mode M` and require
  explicit user confirmation (`memory add`/`confirm` with `match_mode` and short-word
  `preview_token`). Two-character-or-shorter pure English terms default to `exact`
  with risk; do not broaden them automatically.
- Dictionary suggestions can never enable per-rule ASR split expansion (`C max`
  normalized for an existing `Cmax` rule). `memory split-apply` is a personal rule
  mutation requiring its own `memory split-preview` token and explicit user
  confirmation outside dictionary work; never call it from dictionary refresh,
  preview, or apply flows.
