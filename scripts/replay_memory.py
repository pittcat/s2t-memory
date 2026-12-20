#!/usr/bin/env python3
"""Replay synthetic mock splits against the real s2t-memory CLI.

Uses isolated temporary data directories, fixed clocks/generations, and
deterministic report ordering. Never touches a user's real data directory.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from generate_mock import DatasetError, dump_json, sha256_bytes, validate_dataset  # noqa: E402

FIXED_NOW = "2026-12-20T02:00:00Z"
FIXED_GENERATION = "g-replay-mock-generation"


class ReplayError(RuntimeError):
    pass


def run_cli(
    bin_path: str,
    data_dir: Path,
    args: list[str],
    stdin_obj: object | None = None,
    env_extra: dict[str, str] | None = None,
) -> tuple[int, dict | None, str]:
    env = os.environ.copy()
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env["S2T_MEMORY_NOW"] = FIXED_NOW
    env["S2T_MEMORY_GENERATION"] = FIXED_GENERATION
    if env_extra:
        env.update(env_extra)
    cmd = [bin_path, "--data-dir", str(data_dir)] + args
    payload = None
    if stdin_obj is not None:
        payload = json.dumps(stdin_obj, ensure_ascii=False)
    proc = subprocess.run(cmd, input=payload, text=True, capture_output=True, env=env)
    out = None
    if proc.stdout.strip():
        try:
            out = json.loads(proc.stdout)
        except json.JSONDecodeError:
            out = None
    return proc.returncode, out, proc.stderr.strip()


def require_ok(bin_path: str, data_dir: Path, args: list[str], stdin_obj: object | None = None) -> dict:
    code, out, err = run_cli(bin_path, data_dir, args, stdin_obj)
    if code != 0 or not isinstance(out, dict):
        raise ReplayError(f"CLI failed ({' '.join(args)}): exit={code} err={err} out={out}")
    return out


def limit_items(items: list[dict], limit: int | None) -> list[dict]:
    if limit is None:
        return items
    return items[: max(0, limit)]


def teaching_replay(bin_path: str, split: dict, limit: int | None) -> dict:
    items = limit_items(split["positive_known"], limit)
    counts = {
        "samples": len(items),
        "extracted": 0,
        "approved": 0,
        "expected_replay": 0,
        "unchanged": 0,
        "wrong": 0,
    }
    failures: list[dict] = []
    conflicts: list[dict] = []
    seen_pairs: dict[tuple[str, str], str] = {}
    for item in items:
        key = (item["wrong"], item["term"])
        if key in seen_pairs:
            # Duplicate pair in one dataset is recorded rather than silently
            # overwriting; the first event ID wins deterministically.
            conflicts.append({
                "kind": "duplicate_pair",
                "id": item["id"],
                "first_id": seen_pairs[key],
                "source": item["wrong"],
                "target": item["term"],
            })
        else:
            seen_pairs[key] = item["id"]
        with tempfile.TemporaryDirectory(prefix="s2t-replay-teach-") as td:
            data_dir = Path(td)
            require_ok(bin_path, data_dir, ["memory", "init"])
            learn_req = {
                "v": 1,
                "event_id": f"replay-{item['id']}",
                "created_at": FIXED_NOW,
                "utterance_id": f"replay-{item['id']}",
                "db_generation": FIXED_GENERATION,
                "segments": [{
                    "stage": "asr",
                    "before": item["sentence"],
                    "after": item["expected"],
                    "applied": [],
                }],
            }
            learn = require_ok(bin_path, data_dir, ["learn"], learn_req)
            review = require_ok(bin_path, data_dir, ["memory", "review"])
            matched = [
                r for r in review.get("rules", [])
                if r.get("source") == item["wrong"] and r.get("target") == item["term"]
            ]
            extracted = bool(matched) or bool(learn.get("candidates", 0))
            approved = False
            if matched:
                rule = matched[0]
                counts["extracted"] += 1
                if rule.get("state") == "pending":
                    try:
                        require_ok(bin_path, data_dir, ["memory", "approve", rule["id"], "--confirm-conflict"])
                        approved = True
                    except ReplayError:
                        approved = False
                elif rule.get("state") == "active":
                    approved = True
                if approved:
                    counts["approved"] += 1
            if extracted:
                corrected = require_ok(bin_path, data_dir, ["correct"], {"v": 1, "text": item["sentence"], "observe": False})
                got = corrected.get("text", "")
                if got == item["expected"]:
                    counts["expected_replay"] += 1
                elif got == item["sentence"]:
                    counts["unchanged"] += 1
                    failures.append({"id": item["id"], "stage": "replay", "expected": "corrected", "actual": "unchanged"})
                else:
                    counts["wrong"] += 1
                    failures.append({"id": item["id"], "stage": "replay", "expected": "corrected", "actual": "wrong"})
            else:
                counts["unchanged"] += 1
                failures.append({"id": item["id"], "stage": "extract", "expected": "candidate", "actual": "none"})
    return {"counts": counts, "failures": failures, "conflicts": conflicts}


def build_lexicon_rules(bin_path: str, data_dir: Path, terms_doc: dict, lexicon_limit: int | None) -> tuple[int, list[dict]]:
    require_ok(bin_path, data_dir, ["memory", "init"])
    mappings: dict[str, str] = {}
    conflicts: list[dict] = []
    count = 0
    for term_entry in terms_doc["terms"]:
        target = term_entry["term"]
        for source in term_entry["aliases"]:
            if lexicon_limit is not None and count >= lexicon_limit:
                return count, conflicts
            if source in mappings and mappings[source] != target:
                conflicts.append({
                    "kind": "source_conflict",
                    "source": source,
                    "kept_target": mappings[source],
                    "rejected_target": target,
                })
                continue
            if source in mappings:
                continue
            mappings[source] = target
            code, out, err = run_cli(
                bin_path,
                data_dir,
                ["memory", "add", "--source", source, "--target", target, "--state", "active"],
            )
            if code != 0:
                conflicts.append({
                    "kind": "add_failed",
                    "source": source,
                    "target": target,
                    "error": (out or {}).get("error", {}).get("code") if isinstance(out, dict) else "unknown",
                })
                continue
            count += 1
    return count, conflicts


def lexicon_correction_eval(bin_path: str, split: dict, terms_doc: dict, limit: int | None, lexicon_limit: int | None) -> dict:
    with tempfile.TemporaryDirectory(prefix="s2t-replay-lexicon-") as td:
        data_dir = Path(td)
        rule_count, conflicts = build_lexicon_rules(bin_path, data_dir, terms_doc, lexicon_limit)
        slices = {}
        failures: list[dict] = []
        for slice_name in ("positive_known", "positive_unseen", "negative", "ambiguity", "protection"):
            items = limit_items(split[slice_name], limit)
            counts = {"samples": len(items), "expected": 0, "unchanged": 0, "wrong": 0}
            for item in items:
                corrected = require_ok(bin_path, data_dir, ["correct"], {"v": 1, "text": item["sentence"], "observe": False})
                got = corrected.get("text", "")
                expected = item.get("expected", item["sentence"])
                if got == expected:
                    counts["expected"] += 1
                elif got == item["sentence"]:
                    counts["unchanged"] += 1
                else:
                    counts["wrong"] += 1
                    failures.append({"id": item["id"], "slice": slice_name, "expected": expected, "actual": got})
            slices[slice_name] = counts
        return {"lexicon_rules": rule_count, "slices": slices, "failures": failures, "conflicts": conflicts}


def build_report(bin_path: str, dataset_dir: Path, suite: str, limit: int | None, lexicon_limit: int | None) -> dict:
    validated = validate_dataset(dataset_dir)
    manifest = validated["manifest"]
    terms_doc = validated["terms"]
    splits_doc = validated["splits"]
    split = splits_doc["splits"][suite]
    teaching = teaching_replay(bin_path, split, limit)
    correction = lexicon_correction_eval(bin_path, split, terms_doc, limit, lexicon_limit)
    failures = sorted(teaching["failures"] + correction["failures"], key=lambda x: (x["id"], x.get("stage", x.get("slice", ""))))
    conflicts = sorted(
        teaching["conflicts"] + correction["conflicts"],
        key=lambda x: json.dumps(x, sort_keys=True, ensure_ascii=False),
    )
    try:
        version = subprocess.run([bin_path, "--version"], text=True, capture_output=True).stdout.strip()
    except OSError:
        version = "unknown"
    return {
        "version": 1,
        "report_kind": "s2t-memory-mock-replay",
        "strategy": "teaching-baseline",
        "suite": suite,
        "seed": manifest["seed"],
        "dataset": {
            "files": manifest["files"],
            "counts": manifest["counts"],
        },
        "binary_version": version,
        "teaching": teaching["counts"],
        "lexicon_correction": correction,
        "conflicts": conflicts,
        "failures": failures,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", dest="bin_path", default=str(SCRIPT_DIR.parent / "target/debug/s2t-memory"))
    parser.add_argument("--dataset", type=Path, default=SCRIPT_DIR.parent / "testdata/learning/mock")
    parser.add_argument("--suite", choices=["validation", "test"], default="validation")
    parser.add_argument("--limit", type=int, default=None)
    parser.add_argument("--lexicon-limit", type=int, default=None)
    parser.add_argument("--out", type=Path, default=None)
    args = parser.parse_args(argv)
    try:
        report = build_report(args.bin_path, args.dataset, args.suite, args.limit, args.lexicon_limit)
    except (DatasetError, ReplayError, OSError) as exc:
        print(f"replay_memory: {exc}", file=sys.stderr)
        return 2
    text = dump_json(report)
    if args.out is not None:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text, encoding="utf-8")
    else:
        print(text, end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
