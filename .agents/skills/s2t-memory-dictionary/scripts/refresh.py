#!/usr/bin/env python3
"""Deterministic helper for incremental dictionary refresh.

The script only hashes files, compares metadata/terms and writes private local
baseline files. It never executes file contents, never edits SQLite, and never
approves CLI writes; the user must run `s2t-memory memory dictionary import`
preview/apply with an explicit preview token.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import stat
import subprocess
import sys
import time
from pathlib import Path

VERSION = 1
SENSITIVE_NAMES = {
    ".env",
    ".ds_store",
    "id_rsa",
    "id_ed25519",
    "credentials.json",
    "secrets.json",
    "secrets.yaml",
    "secrets.yml",
}
SENSITIVE_DIRS = {
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "third_party",
    "third-party",
    ".venv",
    "__pycache__",
    "logs",
    "secrets",
}
SENSITIVE_SUFFIXES = (".pem", ".key", ".p12", ".log")
MAX_FILE_BYTES = 5 * 1024 * 1024


def die(message: str, code: int = 2) -> None:
    print(json.dumps({"ok": False, "error": message}, ensure_ascii=False))
    sys.exit(code)


def load_json(path: Path, optional: bool = False):
    if optional and not path.exists():
        return None
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        die(f"cannot_read_json:{path.name}:{type(exc).__name__}")


def write_json(path: Path, value, private: bool = True) -> None:
    data = (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode("utf-8")
    if not private:
        path.write_bytes(data)
        return
    parent = path.parent
    if not parent.exists():
        parent.mkdir(parents=True, mode=0o700, exist_ok=True)
        os.chmod(parent, 0o700)
    temp = parent / f".{path.name}.tmp-{os.getpid()}-{time.time_ns()}"
    fd = os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temp, path)
        os.chmod(path, 0o600)
    except Exception:
        try:
            temp.unlink()
        except OSError:
            pass
        raise


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def canonical_digest(value) -> str:
    text = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return sha256_bytes(text.encode("utf-8"))


def excluded_path(relative: str) -> bool:
    parts = Path(relative).parts
    if not parts:
        return True
    if any(part in SENSITIVE_DIRS for part in parts[:-1]):
        return True
    name = parts[-1]
    lower = name.lower()
    if name in SENSITIVE_NAMES or lower.startswith(".env."):
        return True
    if lower.endswith(SENSITIVE_SUFFIXES):
        return True
    return False


def git(root: Path, args: list[str]) -> tuple[int, bytes]:
    try:
        proc = subprocess.run(
            ["git", "-C", str(root), *args],
            capture_output=True,
            timeout=10,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return 1, b""
    return proc.returncode, proc.stdout


def git_head(root: Path):
    code, out = git(root, ["rev-parse", "HEAD"])
    if code != 0:
        return None
    head = out.decode("utf-8", "replace").strip()
    return head or None


def git_is_ancestor(root: Path, ancestor: str, descendant: str) -> bool:
    if not ancestor or not descendant:
        return False
    code, _ = git(root, ["merge-base", "--is-ancestor", ancestor, descendant])
    return code == 0


def git_changes(root: Path, base_head: str, head: str):
    code, out = git(root, ["diff", "-z", "--name-status", f"{base_head}..{head}"])
    if code != 0:
        return None
    tokens = out.split(b"\x00")
    if tokens and tokens[-1] == b"":
        tokens.pop()
    renames: dict[str, str] = {}
    deleted: set[str] = set()
    added: set[str] = set()
    modified: set[str] = set()
    index = 0
    while index < len(tokens):
        status = tokens[index].decode("utf-8", "replace")
        index += 1
        if index >= len(tokens):
            break
        if status.startswith(("R", "C")):
            if index + 1 >= len(tokens):
                break
            old = tokens[index].decode("utf-8", "replace")
            new = tokens[index + 1].decode("utf-8", "replace")
            index += 2
            if status.startswith("R"):
                renames[old] = new
            else:
                added.add(new)
        else:
            path = tokens[index].decode("utf-8", "replace")
            index += 1
            if status.startswith("A"):
                added.add(path)
            elif status.startswith("D"):
                deleted.add(path)
            else:
                modified.add(path)
    return {
        "renames": renames,
        "deleted": sorted(deleted),
        "added": sorted(added),
        "modified": sorted(modified),
    }


def scan_project(root: Path, allow_untracked: bool) -> dict:
    try:
        real_root = root.resolve(strict=True)
    except OSError:
        die("project_root_missing")
    if not real_root.is_dir():
        die("project_root_not_directory")
    head = git_head(real_root)
    paths: list[str] = []
    code, out = git(real_root, ["ls-files", "-z", "--cached"])
    if code == 0:
        paths.extend(item.decode("utf-8", "replace") for item in out.split(b"\x00") if item)
    if allow_untracked:
        code, out = git(real_root, ["ls-files", "-z", "--others", "--exclude-standard"])
        if code == 0:
            paths.extend(
                item.decode("utf-8", "replace") for item in out.split(b"\x00") if item
            )
    paths = sorted(set(paths))
    files: dict[str, str] = {}
    excluded: list[str] = []
    errors: list[dict] = []
    coverage_complete = True
    for relative in paths:
        if relative.startswith("/") or "\\" in relative:
            excluded.append(relative)
            continue
        parts = Path(relative).parts
        if any(part in ("..", ".", "") for part in parts):
            excluded.append(relative)
            continue
        if excluded_path(relative):
            excluded.append(relative)
            continue
        target = real_root / relative
        try:
            meta = os.lstat(target)
        except OSError:
            coverage_complete = False
            errors.append({"path": relative, "reason": "stat_failed"})
            continue
        if stat.S_ISLNK(meta.st_mode):
            excluded.append(relative)
            continue
        if not stat.S_ISREG(meta.st_mode):
            excluded.append(relative)
            continue
        try:
            resolved = target.resolve(strict=True)
            resolved.relative_to(real_root)
        except (OSError, ValueError):
            excluded.append(relative)
            continue
        if meta.st_size > MAX_FILE_BYTES:
            excluded.append(relative)
            continue
        try:
            data = target.read_bytes()
        except OSError:
            coverage_complete = False
            errors.append({"path": relative, "reason": "read_failed"})
            continue
        files[relative] = sha256_bytes(data)
    return {
        "version": VERSION,
        "root_digest": sha256_bytes(str(real_root).encode("utf-8")),
        "git_head": head,
        "allow_untracked": allow_untracked,
        "complete": coverage_complete,
        "files": files,
        "excluded": sorted(set(excluded)),
        "errors": errors,
    }


def normalize_term_list(document: dict, default_source_type: str = "project") -> dict:
    result: dict[str, dict] = {}
    for item in document.get("terms", []):
        if not isinstance(item, dict):
            continue
        target = str(item.get("target", "")).strip()
        if not target:
            continue
        aliases = []
        for alias in item.get("aliases") or []:
            alias = str(alias).strip()
            if alias and alias != target and alias not in aliases:
                aliases.append(alias)
        aliases.sort()
        sources = []
        raw_sources = item.get("sources") or []
        if isinstance(raw_sources, list):
            for source in raw_sources:
                if isinstance(source, str):
                    source = source.strip()
                    if source and source not in sources:
                        sources.append(source)
        sources.sort()
        source_type = str(item.get("source_type") or default_source_type)
        result[target] = {
            "target": target,
            "aliases": aliases,
            "source_type": source_type,
            "sources": sources,
        }
    return result


def extract_current(document: dict) -> tuple[dict, dict]:
    terms = normalize_term_list(document)
    dictionary = document.get("dictionary") if isinstance(document.get("dictionary"), dict) else {}
    version = document.get("version") if isinstance(document.get("version"), dict) else {}
    meta = {
        "library_id": dictionary.get("dictionary_id"),
        "current_version": dictionary.get("current_version", version.get("version")),
        "revision": dictionary.get("revision"),
        "source": version.get("source"),
        "license": version.get("license"),
    }
    return terms, meta


def mapped_sources(sources: list[str], rename_map: dict[str, str], files: dict[str, str]) -> list[str]:
    out = []
    for source in sources:
        mapped = rename_map.get(source, source)
        if mapped in files and mapped not in out:
            out.append(mapped)
    out.sort()
    return out


def update_command(args) -> dict:
    root = Path(args.root)
    scan = scan_project(root, args.allow_untracked)
    baseline = load_json(Path(args.baseline), optional=True) or {}
    current_obj = load_json(Path(args.current))
    extracted_obj = load_json(Path(args.extracted))
    if not isinstance(current_obj, dict) or not isinstance(extracted_obj, dict):
        die("invalid_current_or_extracted")

    current_terms, meta = extract_current(current_obj)
    extracted_terms = normalize_term_list(extracted_obj)
    baseline_exists = bool(baseline)
    baseline_terms = {
        term["target"]: {
            "target": term["target"],
            "aliases": sorted(term.get("aliases") or []),
            "source_type": term.get("source_type") or "project",
            "sources": sorted(term.get("sources") or []),
        }
        for term in baseline.get("terms", [])
        if isinstance(term, dict) and term.get("target")
    }
    baseline_git_head = baseline.get("git_head")
    current_git_head = scan.get("git_head")
    head_compatible = (
        bool(baseline_git_head)
        and bool(current_git_head)
        and git_is_ancestor(root, str(baseline_git_head), str(current_git_head))
    )
    identity_compatible = (
        bool(baseline.get("library_id"))
        and baseline.get("library_id") == meta.get("library_id")
        and baseline.get("accepted_version") == meta.get("current_version")
    )
    reliable = baseline_exists and head_compatible and identity_compatible
    if not baseline_exists:
        mode = "no_baseline"
    elif reliable:
        mode = "incremental"
    else:
        mode = "full_reconcile"

    changes_info = (
        git_changes(root, str(baseline_git_head), str(current_git_head))
        if reliable
        else None
    )
    rename_map = changes_info["renames"] if changes_info else {}
    deleted_committed = set(changes_info["deleted"]) if changes_info else set()
    files: dict[str, str] = scan["files"]
    base_files: dict[str, str] = baseline.get("files", {}) if baseline_exists else {}
    changed_files = sorted(
        path
        for path in set(base_files) | set(files)
        if base_files.get(path) != files.get(path)
    )
    coverage_complete = bool(scan.get("complete", False))

    manual_locked = set(baseline.get("locked_targets", []))
    excluded_targets = set(baseline.get("excluded_targets", []))
    excluded_aliases = {
        (pair["target"], pair["alias"])
        for pair in baseline.get("excluded_aliases", [])
        if isinstance(pair, dict) and "target" in pair and "alias" in pair
    }
    rejected_pairs = {
        (pair["source"], pair["target"])
        for pair in baseline.get("rejected_pairs", [])
        if isinstance(pair, dict) and "source" in pair and "target" in pair
    }

    newly_manual: set[str] = set()
    # Detect human edits/deletions relative to the accepted baseline.
    if baseline_exists:
        for target, cur in current_terms.items():
            old = baseline_terms.get(target)
            if old is None:
                manual_locked.add(target)
                newly_manual.add(target)
                continue
            if cur["aliases"] != old["aliases"] or cur["source_type"] != old["source_type"]:
                manual_locked.add(target)
                newly_manual.add(target)
            for alias in old["aliases"]:
                if alias not in cur["aliases"]:
                    excluded_aliases.add((target, alias))
        for target in baseline_terms:
            if target not in current_terms:
                excluded_targets.add(target)

    items: list[dict] = []
    resolved: dict[str, dict] = {}
    unchanged_count = 0

    def add_item(action: str, target: str, **extra):
        item = {"action": action, "target": target}
        item.update(extra)
        items.append(item)

    def filter_aliases(target: str, raw_aliases: list[str]):
        allowed = []
        suppressed = []
        for alias in raw_aliases:
            if alias == target:
                continue
            if (target, alias) in excluded_aliases or (alias, target) in rejected_pairs:
                suppressed.append(alias)
                continue
            if alias not in allowed:
                allowed.append(alias)
        return sorted(allowed), sorted(suppressed)

    for target in sorted(current_terms):
        cur = current_terms[target]
        ext = extracted_terms.get(target)
        old = baseline_terms.get(target)
        locked = target in manual_locked
        old_sources_raw = old["sources"] if old else []
        old_mapped = mapped_sources(old_sources_raw, rename_map, files)
        renamed_old = sorted(
            source for source in old_sources_raw if source in rename_map
        )
        ext_sources = ext["sources"] if ext else []
        sources = sorted(set(ext_sources) | set(old_mapped)) if ext_sources else old_mapped
        if locked:
            changed = False
            if ext and sorted(ext["aliases"]) != cur["aliases"]:
                add_item(
                    "conflict",
                    target,
                    reason="manual_target_conflict",
                    aliases=cur["aliases"],
                    extracted_aliases=sorted(ext["aliases"]),
                    sources=sources,
                )
                changed = True
            if target in newly_manual:
                add_item(
                    "preserved_manual",
                    target,
                    aliases=cur["aliases"],
                    source_type=cur["source_type"],
                    sources=sources,
                )
                changed = True
            if old_mapped != sources:
                add_item(
                    "source_change",
                    target,
                    sources=sources,
                    previous_sources=old_mapped,
                )
                changed = True
            if not changed:
                unchanged_count += 1
            resolved[target] = {
                "target": target,
                "aliases": cur["aliases"],
                "source_type": cur["source_type"],
                "sources": sources,
            }
            continue
        if ext is None:
            if reliable and coverage_complete and old is not None and old_sources_raw:
                add_item(
                    "suspected_stale",
                    target,
                    reason="no_remaining_source",
                    aliases=cur["aliases"],
                    source_type=cur["source_type"],
                    sources=old_mapped,
                )
            elif old_mapped != sources:
                add_item(
                    "source_change",
                    target,
                    sources=sources,
                    previous_sources=old_mapped,
                )
            else:
                unchanged_count += 1
            resolved[target] = {
                "target": target,
                "aliases": cur["aliases"],
                "source_type": cur["source_type"],
                "sources": sources,
            }
            continue
        aliases, suppressed = filter_aliases(
            target, sorted(set(cur["aliases"]) | set(ext["aliases"]))
        )
        new_aliases = [alias for alias in aliases if alias not in cur["aliases"]]
        added_any = False
        if new_aliases:
            add_item(
                "alias_change",
                target,
                aliases=aliases,
                added_aliases=new_aliases,
                sources=sources,
            )
            added_any = True
        if suppressed:
            add_item(
                "suppressed_rejected",
                target,
                suppressed_aliases=suppressed,
                reason="rejected_excluded_pair",
            )
            added_any = True
        if renamed_old:
            add_item(
                "source_change",
                target,
                reason="source_renamed",
                sources=sources,
                previous_sources=old_sources_raw,
                renames={source: rename_map[source] for source in renamed_old},
            )
            added_any = True
        elif old is not None and sources != old_mapped:
            add_item(
                "source_change",
                target,
                sources=sources,
                previous_sources=old_mapped,
            )
            added_any = True
        if not added_any:
            unchanged_count += 1
        resolved[target] = {
            "target": target,
            "aliases": aliases,
            "source_type": cur["source_type"],
            "sources": sources,
        }

    for target in sorted(extracted_terms):
        if target in current_terms:
            continue
        ext = extracted_terms[target]
        if target in excluded_targets:
            add_item(
                "preserved_removal",
                target,
                reason="manual_target_exclusion",
                sources=ext["sources"],
            )
            continue
        aliases, suppressed = filter_aliases(target, ext["aliases"])
        if suppressed:
            add_item(
                "suppressed_rejected",
                target,
                suppressed_aliases=suppressed,
                reason="rejected_excluded_pair",
            )
        resolved[target] = {
            "target": target,
            "aliases": aliases,
            "source_type": ext["source_type"],
            "sources": ext["sources"],
        }
        add_item(
            "add",
            target,
            aliases=aliases,
            source_type=ext["source_type"],
            sources=ext["sources"],
        )

    resolved_terms = [resolved[target] for target in sorted(resolved)]
    changes = list(items)
    draft = {
        "kind": "s2t-memory-dictionary",
        "format_version": 1,
        "source": meta.get("source") or baseline.get("source") or "s2t-memory-dictionary-skill",
        "license": meta.get("license") or baseline.get("license") or "MIT",
        "terms": [
            {
                "target": term["target"],
                "aliases": term["aliases"] if term["aliases"] else None,
                "source_type": term["source_type"],
            }
            for term in resolved_terms
        ],
    }
    draft_digest = canonical_digest(draft["terms"])
    state = {
        "version": VERSION,
        "files": files,
        "library_id": meta.get("library_id"),
        "current_version": meta.get("current_version"),
        "current_revision": meta.get("revision"),
        "current_terms_digest": canonical_digest(
            [
                {
                    "target": target,
                    "aliases": current_terms[target]["aliases"],
                    "source_type": current_terms[target]["source_type"],
                }
                for target in sorted(current_terms)
            ]
        ),
        "draft_digest": draft_digest,
    }
    report = {
        "version": VERSION,
        "mode": mode,
        "reliable_baseline": reliable,
        "coverage_complete": coverage_complete,
        "library_id": meta.get("library_id"),
        "current_version": meta.get("current_version"),
        "baseline_git_head": baseline_git_head,
        "git_head": current_git_head,
        "files_scanned": len(files),
        "changed_files": changed_files,
        "git_changes": changes_info,
        "items": items,
        "changes": changes,
        "unchanged_count": unchanged_count,
        "resolved_terms": resolved_terms,
        "locked_targets": sorted(manual_locked),
        "excluded_targets": sorted(excluded_targets),
        "excluded_aliases": [
            {"target": target, "alias": alias}
            for target, alias in sorted(excluded_aliases)
        ],
        "rejected_pairs": [
            {"source": source, "target": target}
            for source, target in sorted(rejected_pairs)
        ],
        "source": draft["source"],
        "license": draft["license"],
        "draft_digest": draft_digest,
        "state": state,
    }
    write_json(Path(args.out), draft)
    write_json(Path(args.report), report)
    if args.state_out:
        write_json(Path(args.state_out), state)
    return {"ok": True, "mode": mode, "changes": len(changes), "draft": args.out, "report": args.report}


def verify_preview_command(args) -> dict:
    state = load_json(Path(args.state))
    if not isinstance(state, dict):
        die("invalid_state")
    scan = scan_project(Path(args.root), bool(state.get("allow_untracked", False)))
    files = scan.get("files", {})
    previous = state.get("files", {})
    changed = sorted(
        path for path in set(previous) | set(files) if previous.get(path) != files.get(path)
    )
    reason = None
    if changed:
        reason = "files_changed"
    if args.current:
        current_obj = load_json(Path(args.current))
        current_terms, meta = extract_current(current_obj)
        current_digest = canonical_digest(
            [
                {
                    "target": target,
                    "aliases": current_terms[target]["aliases"],
                    "source_type": current_terms[target]["source_type"],
                }
                for target in sorted(current_terms)
            ]
        )
        if (
            current_digest != state.get("current_terms_digest")
            or meta.get("revision") != state.get("current_revision")
            or meta.get("current_version") != state.get("current_version")
        ):
            reason = "library_changed"
    if reason:
        return {"ok": False, "reason": reason, "changed_files": changed, "re_preview_required": True}
    return {"ok": True, "changed_files": []}


def record_accepted_command(args) -> tuple[dict, int]:
    report = load_json(Path(args.report))
    draft = load_json(Path(args.draft))
    if args.scan:
        scan = load_json(Path(args.scan))
    else:
        state = report.get("state") if isinstance(report, dict) else None
        scan = {"files": state.get("files", {})} if isinstance(state, dict) else None
    if not isinstance(report, dict) or not isinstance(draft, dict) or not isinstance(scan, dict):
        die("invalid_record_inputs")
    resolved = {
        term["target"]: term
        for term in report.get("resolved_terms", [])
        if isinstance(term, dict) and term.get("target")
    }
    draft_terms = normalize_term_list(draft)
    terms = []
    for target in sorted(draft_terms):
        term = draft_terms[target]
        sources = resolved.get(target, {}).get("sources", [])
        terms.append(
            {
                "target": term["target"],
                "aliases": term["aliases"],
                "source_type": term["source_type"],
                "sources": sorted(set(sources)),
            }
        )
    baseline = {
        "version": VERSION,
        "library_id": args.library_id,
        "accepted_version": int(args.version),
        "revision": int(args.revision),
        "git_head": report.get("git_head") or scan.get("git_head"),
        "files": scan.get("files", {}),
        "source": draft.get("source"),
        "license": draft.get("license"),
        "terms": terms,
        "locked_targets": report.get("locked_targets", []),
        "excluded_targets": report.get("excluded_targets", []),
        "excluded_aliases": report.get("excluded_aliases", []),
        "rejected_pairs": report.get("rejected_pairs", []),
    }
    try:
        write_json(Path(args.baseline), baseline)
    except OSError:
        return (
            {
                "ok": False,
                "error": "baseline_write_failed",
                "committed_version": int(args.version),
                "committed_revision": int(args.revision),
                "rebuild_required": True,
                "message": "CLI commit succeeded; local baseline not saved. Re-read current dictionary and rebuild baseline.",
            },
            4,
        )
    return (
        {
            "ok": True,
            "baseline": args.baseline,
            "accepted_version": int(args.version),
            "revision": int(args.revision),
        },
        0,
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    scan_parser = sub.add_parser("scan")
    scan_parser.add_argument("--root", required=True)
    scan_parser.add_argument("--allow-untracked", action="store_true")
    scan_parser.add_argument("--out")

    update_parser = sub.add_parser("update")
    update_parser.add_argument("--root", required=True)
    update_parser.add_argument("--baseline", required=True)
    update_parser.add_argument("--current", required=True)
    update_parser.add_argument("--extracted", required=True)
    update_parser.add_argument("--out", required=True)
    update_parser.add_argument("--report", required=True)
    update_parser.add_argument("--state-out")
    update_parser.add_argument("--allow-untracked", action="store_true")

    verify_parser = sub.add_parser("verify-preview")
    verify_parser.add_argument("--root", required=True)
    verify_parser.add_argument("--state", required=True)
    verify_parser.add_argument("--current")

    record_parser = sub.add_parser("record-accepted")
    record_parser.add_argument("--baseline", required=True)
    record_parser.add_argument("--library-id", required=True)
    record_parser.add_argument("--version", required=True, type=int)
    record_parser.add_argument("--revision", required=True, type=int)
    record_parser.add_argument("--draft", required=True)
    record_parser.add_argument("--scan")
    record_parser.add_argument("--report", required=True)

    args = parser.parse_args(argv)
    if args.command == "scan":
        result = scan_project(Path(args.root), args.allow_untracked)
        if args.out:
            write_json(Path(args.out), result)
            print(json.dumps({"ok": True, "files": len(result["files"]), "out": args.out}))
        else:
            print(json.dumps(result, ensure_ascii=False, sort_keys=True))
        return 0
    if args.command == "update":
        print(json.dumps(update_command(args), ensure_ascii=False, sort_keys=True))
        return 0
    if args.command == "verify-preview":
        result = verify_preview_command(args)
        print(json.dumps(result, ensure_ascii=False, sort_keys=True))
        return 0 if result.get("ok") else 3
    if args.command == "record-accepted":
        result, code = record_accepted_command(args)
        print(json.dumps(result, ensure_ascii=False, sort_keys=True))
        return code
    die("unknown_command")


if __name__ == "__main__":
    sys.exit(main())
