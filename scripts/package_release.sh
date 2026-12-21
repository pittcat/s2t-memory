#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)"
triple="$(rustc -vV | awk '/^host:/ {print $2}')"
name="s2t-memory-${version}-${triple}"
out="dist/${name}"

features="${S2T_MEMORY_RELEASE_FEATURES:-unicode,pinyin,spelling}"
cargo build --release --locked -p memory-cli --bin s2t-memory --features "$features"
binary_version="$(target/release/s2t-memory --version)"
case "$binary_version" in
  *"protocol 1, schema 5"*) ;;
  *) echo "unexpected binary version: $binary_version" >&2; exit 1 ;;
esac
if grep -q 'jieba' Cargo.lock; then
  echo "production lockfile must not include Jieba" >&2
  exit 1
fi
help_out="$(target/release/s2t-memory --help)"
case "$help_out" in
  *"correct --enhance"*) ;;
  *) echo "binary help missing correct --enhance" >&2; exit 1 ;;
esac
if [ "$features" = "unicode,pinyin,spelling" ]; then
  case "$help_out" in
    *"compiled: unicode,pinyin,spelling"*) ;;
    *) echo "qualified build help does not report compiled options" >&2; exit 1 ;;
  esac
fi
dictionary_help="$(target/release/s2t-memory memory dictionary --help)"
case "$dictionary_help" in
  *"import"*"list"*"show"*"allow-export"*) ;;
  *) echo "binary help missing dictionary commands" >&2; exit 1 ;;
esac
test -f crates/memory-cli/resources/lexicon.json
for skill in s2t-memory-analyze s2t-memory-setup s2t-memory-dictionary; do
  test -f ".agents/skills/$skill/SKILL.md"
  test -f ".agents/skills/$skill/evals/cases.json"
done
rm -rf "$out"
mkdir -p "$out/docs" "$out/.agents/skills"
install -m 0755 target/release/s2t-memory "$out/s2t-memory"
install -m 0644 README.md LICENSE "$out/"
install -m 0644 docs/protocol-v1.md docs/operations.md docs/reports/term-suggestions.md docs/reports/dictionary.md "$out/docs/"
for skill in s2t-memory-analyze s2t-memory-setup s2t-memory-dictionary; do
  cp -R ".agents/skills/$skill" "$out/.agents/skills/"
done
chmod -R u+rwX,go+rX "$out/.agents/skills"

tar -C dist -czf "dist/${name}.tar.gz" "$name"
if command -v shasum >/dev/null 2>&1; then
  shasum -a 256 "dist/${name}.tar.gz" > "dist/${name}.tar.gz.sha256"
else
  sha256sum "dist/${name}.tar.gz" > "dist/${name}.tar.gz.sha256"
fi
cat "dist/${name}.tar.gz.sha256"
