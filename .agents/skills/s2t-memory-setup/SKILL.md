---
name: s2t-memory-setup
description: Install, upgrade, and verify local s2t-memory and its companion skills for users and agents. Use for requests such as "install s2t-memory", "安装 s2t-memory", "setup s2t-memory", "帮助 agent install", "安装 skill", "升级 schema 2", "配置 s2t-memory", or when another skill reports that the s2t-memory binary/skills are missing or outdated.
---

# s2t-memory-setup

Install or upgrade the local `s2t-memory` binary, install the project skills into the
global agent skill directories, and prepare an explicit data directory safely.

## Hard rules

1. Run `s2t-memory setup` (or `s2t-memory help setup`) first when available. It prints
   machine-readable install/upgrade instructions for the current binary version.
2. Never initialize or write the platform default data directory during tests or
   exploratory work. Use an isolated temporary `--data-dir` unless the user explicitly
   names a data directory. Never copy real transcripts, audio, tokens, or session IDs
   into fixtures.
3. Never edit SQLite directly. Use CLI commands only. Never enable `auto` policy
   without an explicit user-confirmed policy version and a same-version shadow report
   with decided samples.
4. Do not use `sudo` or change system locations unless the user asks. Prefer
   `~/.local/bin` and `~/.agents/skills` / `~/.claude/skills`.
5. Do not download from the network. Build from the current repository workspace.
6. If the repository or required files are missing, report the exact missing path and
   stop; do not fabricate a binary or skill installation.
7. Preserve schema compatibility: deploy a schema-2-compatible client before migrating
   a real database. Old clients must not write schema 2. Read-only `correct` does not
   implicitly migrate schema 1; explicit `memory init` creates
   `memory.sqlite3.bak.v1` (`0600`).

## Install workflow

1. **Install/upgrade the binary from the repository**
   ```bash
   cargo build --release --locked -p memory-cli --bin s2t-memory
   install -d ~/.local/bin
   install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory
   s2t-memory --version
   ```
   Expected version format: `0.1.0 (protocol 1, schema 2)`. Confirm
   `command -v s2t-memory` resolves to the intended installed binary.

2. **Install both project skills globally**
   ```bash
   install -d ~/.agents/skills ~/.claude/skills
   for skill in s2t-memory-analyze s2t-memory-setup; do
     rm -rf "$HOME/.agents/skills/$skill"
     cp -R ".agents/skills/$skill" "$HOME/.agents/skills/"
     rm -rf "$HOME/.claude/skills/$skill"
     cp -R ".agents/skills/$skill" "$HOME/.claude/skills/"
   done
   ```
   Verify required files exist:
   ```bash
   test -f ~/.agents/skills/s2t-memory-analyze/SKILL.md
   test -f ~/.agents/skills/s2t-memory-setup/SKILL.md
   test -f ~/.claude/skills/s2t-memory-analyze/SKILL.md
   test -f ~/.claude/skills/s2t-memory-setup/SKILL.md
   ```
   A new agent session may be needed before skills are auto-discovered.

3. **Choose and initialize a data directory explicitly**
   ```bash
   s2t-memory --data-dir <DIR> memory init
   ```
   - Use the user's real data directory only after they choose it; for verification use
     a temporary directory.
   - Existing schema 1 databases are backed up as `memory.sqlite3.bak.v1` (`0600`)
     before migration.
   - Default learning policy after init/upgrade is `legacy`.

4. **Prepare the experimental policy (optional, read-only safe)**
   ```bash
   s2t-memory --data-dir <DIR> memory policy --mode shadow
   s2t-memory --data-dir <DIR> stats
   s2t-memory --data-dir <DIR> evaluate
   ```
   Keep `shadow` until decided samples and the user explicitly confirm `auto`:
   ```bash
   s2t-memory --data-dir <DIR> memory policy --mode auto --confirm-version dynamic-v1
   ```
   Observe plugin mode never changes displayed text, but `auto` can still update stored
   rules; call this out before enabling.

5. **Optional S2T.nvim configuration**
   Point `memory.bin` to `~/.local/bin/s2t-memory` (or PATH) and set the same
   `memory.data_dir`. Start with `"mode": "off"`, then `observe`, then `active` only
   after the user approves changes.

6. **Verify**
   ```bash
   s2t-memory --version
   s2t-memory setup
   s2t-memory --data-dir <TEMP_DIR> memory init
   s2t-memory --data-dir <TEMP_DIR> stats
   s2t-memory --data-dir <TEMP_DIR> memory review
   ```
   Clean up temporary directories after verification.

## Upgrade and rollback notes

- Check `s2t-memory --help` includes the `setup` command and `s2t-memory setup` lists
  the two skill names, install commands, and database safety notes.
- If a real database is upgraded from schema 1, keep the pre-upgrade backup. To roll
  back an old binary, stop writes, preserve a copy of the current database, restore
  `memory.sqlite3.bak.v1` as `memory.sqlite3` (`0600`), and use the matching old
  binary/client. New observations/rules recorded after upgrade are not in that backup.
- If `s2t-memory-analyze` reports `not_ready`, `schema_too_new`, or a missing binary,
  check the installed version and data directory first; do not invent statistics.

Behavior cases: `evals/cases.json`.
