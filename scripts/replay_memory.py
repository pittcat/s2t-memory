#!/usr/bin/env python3
"""Replay synthetic mock splits against the real s2t-memory CLI and optional
memory-suggest experiment tool.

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

from generate_mock import DatasetError, dump_json, validate_dataset  # noqa: E402

FIXED_NOW = "2026-12-20T02:00:00Z"
FIXED_GENERATION = "g-replay-mock-generation"
SLICES = ["positive_known", "positive_unseen", "negative", "ambiguity", "protection"]


class ReplayError(RuntimeError):
    pass


def run_cli(
    bin_path: str,
    data_dir: Path,
    args: list[str],
    stdin_obj: object | None = None,
    env_extra: dict[str, str] | None = None,
    now: str = FIXED_NOW,
) -> tuple[int, dict | None, str]:
    env = os.environ.copy()
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env["S2T_MEMORY_NOW"] = now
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


def require_ok(
    bin_path: str,
    data_dir: Path,
    args: list[str],
    stdin_obj: object | None = None,
    now: str = FIXED_NOW,
) -> dict:
    code, out, err = run_cli(bin_path, data_dir, args, stdin_obj, now=now)
    if code != 0 or not isinstance(out, dict):
        raise ReplayError(f"CLI failed ({' '.join(args)}): exit={code} err={err} out={out}")
    return out


def run_suggest(bin_path: str, args: list[str], stdin_obj: object | None = None) -> dict:
    cmd = [bin_path] + args
    payload = json.dumps(stdin_obj, ensure_ascii=False) if stdin_obj is not None else None
    proc = subprocess.run(cmd, input=payload, text=True, capture_output=True)
    if proc.returncode != 0 or not proc.stdout.strip():
        raise ReplayError(
            f"memory-suggest failed ({' '.join(args)}): exit={proc.returncode} err={proc.stderr.strip()}"
        )
    try:
        return json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise ReplayError(f"memory-suggest returned invalid JSON: {exc}") from exc


def limit_items(items: list[dict], limit: int | None) -> list[dict]:
    if limit is None:
        return items
    return items[: max(0, limit)]


def validate_no_unseen_leakage(terms_doc: dict, splits_doc: dict, suite: str) -> None:
    """Scoring must fail if any held-out unseen form appears in the lexicon side."""
    forms = set()
    for term in terms_doc.get("terms", []):
        forms.add(term.get("term", ""))
        forms.update(term.get("aliases", []))
        forms.update(term.get("known_error_maps", []))
    split = splits_doc.get("splits", {}).get(suite, {})
    for item in split.get("positive_unseen", []):
        if item.get("wrong") in forms:
            raise DatasetError(
                f"lexicon leakage: unseen test form leaked into dictionary side ({item.get('id')})"
            )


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
            conflicts.append(
                {
                    "kind": "duplicate_pair",
                    "id": item["id"],
                    "first_id": seen_pairs[key],
                    "source": item["wrong"],
                    "target": item["term"],
                }
            )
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
                "segments": [
                    {
                        "stage": "asr",
                        "before": item["sentence"],
                        "after": item["expected"],
                        "applied": [],
                    }
                ],
            }
            learn = require_ok(bin_path, data_dir, ["learn"], learn_req)
            review = require_ok(bin_path, data_dir, ["memory", "review"])
            matched = [
                r
                for r in review.get("rules", [])
                if r.get("source") == item["wrong"] and r.get("target") == item["term"]
            ]
            extracted = bool(matched) or bool(learn.get("candidates", 0))
            approved = False
            if matched:
                rule = matched[0]
                counts["extracted"] += 1
                if rule.get("state") == "pending":
                    try:
                        require_ok(
                            bin_path,
                            data_dir,
                            ["memory", "approve", rule["id"], "--confirm-conflict"],
                        )
                        approved = True
                    except ReplayError:
                        approved = False
                elif rule.get("state") == "active":
                    approved = True
                if approved:
                    counts["approved"] += 1
            if extracted:
                corrected = require_ok(
                    bin_path,
                    data_dir,
                    ["correct"],
                    {"v": 1, "text": item["sentence"], "observe": False},
                )
                got = corrected.get("text", "")
                if got == item["expected"]:
                    counts["expected_replay"] += 1
                elif got == item["sentence"]:
                    counts["unchanged"] += 1
                    failures.append(
                        {
                            "id": item["id"],
                            "stage": "replay",
                            "expected": "corrected",
                            "actual": "unchanged",
                        }
                    )
                else:
                    counts["wrong"] += 1
                    failures.append(
                        {
                            "id": item["id"],
                            "stage": "replay",
                            "expected": "corrected",
                            "actual": "wrong",
                        }
                    )
            else:
                counts["unchanged"] += 1
                failures.append(
                    {"id": item["id"], "stage": "extract", "expected": "candidate", "actual": "none"}
                )
    return {"counts": counts, "failures": failures, "conflicts": conflicts}


def build_lexicon_rules(
    bin_path: str,
    data_dir: Path,
    terms_doc: dict,
    lexicon_limit: int | None,
) -> tuple[int, list[dict]]:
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
                conflicts.append(
                    {
                        "kind": "source_conflict",
                        "source": source,
                        "kept_target": mappings[source],
                        "rejected_target": target,
                    }
                )
                continue
            if source in mappings:
                continue
            mappings[source] = target
            code, out, _err = run_cli(
                bin_path,
                data_dir,
                ["memory", "add", "--source", source, "--target", target, "--state", "active"],
            )
            if code != 0:
                conflicts.append(
                    {
                        "kind": "add_failed",
                        "source": source,
                        "target": target,
                        "error": (out or {}).get("error", {}).get("code")
                        if isinstance(out, dict)
                        else "unknown",
                    }
                )
                continue
            count += 1
    return count, conflicts


def evaluate_correction_slices(
    bin_path: str, data_dir: Path, split: dict, limit: int | None
) -> tuple[dict, list[dict]]:
    slices = {}
    failures: list[dict] = []
    for slice_name in SLICES:
        items = limit_items(split[slice_name], limit)
        counts = {"samples": len(items), "expected": 0, "unchanged": 0, "wrong": 0}
        for item in items:
            corrected = require_ok(
                bin_path,
                data_dir,
                ["correct"],
                {"v": 1, "text": item["sentence"], "observe": False},
            )
            got = corrected.get("text", "")
            expected = item.get("expected", item["sentence"])
            if got == expected:
                counts["expected"] += 1
            elif got == item["sentence"]:
                counts["unchanged"] += 1
            else:
                counts["wrong"] += 1
                failures.append(
                    {
                        "id": item["id"],
                        "slice": slice_name,
                        "expected": expected,
                        "actual": got,
                    }
                )
        slices[slice_name] = counts
    return slices, failures


def lexicon_correction_eval(
    bin_path: str,
    split: dict,
    terms_doc: dict,
    limit: int | None,
    lexicon_limit: int | None,
) -> dict:
    with tempfile.TemporaryDirectory(prefix="s2t-replay-lexicon-") as td:
        data_dir = Path(td)
        rule_count, conflicts = build_lexicon_rules(bin_path, data_dir, terms_doc, lexicon_limit)
        slices, failures = evaluate_correction_slices(bin_path, data_dir, split, limit)
        return {
            "lexicon_rules": rule_count,
            "slices": slices,
            "failures": failures,
            "conflicts": conflicts,
        }


def correction_summary(slices: dict) -> dict:
    """Summarize correction counts without collapsing positive misses into FPs."""
    def get(slice_name: str, key: str) -> int:
        return int(slices.get(slice_name, {}).get(key, 0))

    positive_total = get("positive_known", "samples") + get("positive_unseen", "samples")
    positive_correct = get("positive_known", "expected") + get("positive_unseen", "expected")
    positive_unchanged = get("positive_known", "unchanged") + get("positive_unseen", "unchanged")
    positive_wrong = get("positive_known", "wrong") + get("positive_unseen", "wrong")
    changed = positive_correct + positive_wrong
    negative_total = get("negative", "samples")
    negative_modified = get("negative", "wrong")
    protection_total = get("protection", "samples")
    protection_violations = get("protection", "wrong")
    ambiguity_total = get("ambiguity", "samples")
    ambiguity_modified = get("ambiguity", "wrong")
    return {
        "positive_total": positive_total,
        "positive_correct": positive_correct,
        "positive_unchanged": positive_unchanged,
        "positive_wrong": positive_wrong,
        "positive_recall": (positive_correct / positive_total) if positive_total else None,
        "positive_wrong_rate": (positive_wrong / positive_total) if positive_total else None,
        "positive_precision": (positive_correct / changed) if changed else None,
        "negative_total": negative_total,
        "negative_modified": negative_modified,
        "negative_modified_rate": (negative_modified / negative_total) if negative_total else None,
        "ambiguity_total": ambiguity_total,
        "ambiguity_modified": ambiguity_modified,
        "protection_total": protection_total,
        "protection_violations": protection_violations,
    }


def noop_strategy(split: dict, limit: int | None) -> dict:
    slices = {}
    for slice_name in SLICES:
        samples = len(limit_items(split[slice_name], limit))
        if slice_name in ("positive_known", "positive_unseen"):
            slices[slice_name] = {"samples": samples, "expected": 0, "unchanged": samples, "wrong": 0}
        else:
            slices[slice_name] = {"samples": samples, "expected": samples, "unchanged": 0, "wrong": 0}
    return {"slices": slices, "metrics": correction_summary(slices), "failures": []}


def calibration_mappings(
    terms_doc: dict,
    lexicon_limit: int | None,
    conflicts: list[dict] | None = None,
) -> list[tuple[str, str, str]]:
    if lexicon_limit is not None and lexicon_limit <= 0:
        return []
    mappings: list[tuple[str, str, str]] = []
    seen: dict[str, str] = {}
    for term_entry in terms_doc["terms"]:
        target = term_entry["term"]
        context = term_entry.get("context", "校准语境")
        for alias in term_entry.get("aliases", []):
            if alias in seen:
                if conflicts is not None and seen[alias] != target:
                    conflicts.append(
                        {
                            "type": "calibration_alias_conflict",
                            "source": alias,
                            "target": target,
                            "existing_target": seen[alias],
                        }
                    )
                continue
            seen[alias] = target
            mappings.append((alias, target, context))
            if lexicon_limit is not None and len(mappings) >= lexicon_limit:
                return mappings
    return mappings


def legacy_strategy_eval(
    bin_path: str,
    split: dict,
    terms_doc: dict,
    limit: int | None,
    lexicon_limit: int | None,
    conflicts: list[dict] | None = None,
) -> dict:
    mappings = calibration_mappings(terms_doc, lexicon_limit, conflicts)
    with tempfile.TemporaryDirectory(prefix="s2t-replay-legacy-") as td:
        data_dir = Path(td)
        require_ok(bin_path, data_dir, ["memory", "init"])
        # One independent recording per calibration mapping: segments in one
        # request describe the same utterance, so grouping unrelated sentences
        # would collapse the candidates as competing spans.
        for idx, (alias, target, context) in enumerate(mappings):
            require_ok(
                bin_path,
                data_dir,
                ["learn"],
                {
                    "v": 1,
                    "event_id": f"legacy-cal-{idx}",
                    "created_at": FIXED_NOW,
                    "utterance_id": f"legacy-cal-u-{idx}",
                    "db_generation": FIXED_GENERATION,
                    "segments": [
                        {
                            "stage": "asr",
                            "before": f"{context}记录{idx + 1}使用{alias}完成",
                            "after": f"{context}记录{idx + 1}使用{target}完成",
                            "applied": [],
                        }
                    ],
                },
            )
        review = require_ok(bin_path, data_dir, ["memory", "review"])
        approved_count = 0
        for rule in review.get("rules", []):
            if rule.get("state") == "pending":
                require_ok(
                    bin_path,
                    data_dir,
                    ["memory", "approve", rule["id"], "--confirm-conflict"],
                )
                approved_count += 1
        slices, failures = evaluate_correction_slices(bin_path, data_dir, split, limit)
        return {
            "trained_rules": approved_count,
            "slices": slices,
            "metrics": correction_summary(slices),
            "failures": failures,
            "conflicts": [],
        }


def shadow_calibration_eval(
    bin_path: str,
    terms_doc: dict,
    lexicon_limit: int | None,
    conflicts: list[dict] | None = None,
) -> dict:
    mappings = calibration_mappings(terms_doc, lexicon_limit, conflicts)
    days = ["2026-12-20", "2026-12-21", "2026-12-22", "2026-12-23"]
    with tempfile.TemporaryDirectory(prefix="s2t-replay-shadow-") as td:
        data_dir = Path(td)
        require_ok(bin_path, data_dir, ["memory", "init"])
        require_ok(bin_path, data_dir, ["memory", "policy", "--mode", "shadow"])
        for day_index, day in enumerate(days):
            now = f"{day}T02:01:00Z"
            created = f"{day}T02:00:00Z"
            for idx, (alias, target, context) in enumerate(mappings):
                require_ok(
                    bin_path,
                    data_dir,
                    ["learn"],
                    {
                        "v": 1,
                        "event_id": f"shadow-cal-{day_index}-{idx}",
                        "created_at": created,
                        "utterance_id": f"shadow-cal-u-{day_index}-{idx}",
                        "db_generation": FIXED_GENERATION,
                        "segments": [
                            {
                                "stage": "asr",
                                "before": f"{context}记录{idx + 1}使用{alias}完成",
                                "after": f"{context}记录{idx + 1}使用{target}完成",
                                "applied": [],
                            }
                        ],
                    },
                    now=now,
                )
        report = require_ok(bin_path, data_dir, ["evaluate"], now=f"{days[-1]}T02:01:00Z")
        policy = report.get("active_policy", {})
        mode = policy.get("mode", "shadow")
        strategies = []
        for strategy in report.get("strategies", []):
            categories = []
            for category in strategy.get("categories", []):
                categories.append(
                    {
                        "category": category.get("category"),
                        "consistent": category.get("consistent"),
                        "conflict": category.get("conflict"),
                        "unknown": category.get("unknown"),
                        "decided": category.get("decided"),
                        "qualified": category.get("qualified"),
                        "blockers": category.get("blockers"),
                        "consistent_ci_lower": category.get("consistent_ci_lower"),
                        "consistent_ci_upper": category.get("consistent_ci_upper"),
                    }
                )
            strategies.append(
                {
                    "strategy": strategy.get("strategy"),
                    "active": strategy.get("active"),
                    "auto_enabled": mode == "auto",
                    "consistent": strategy.get("consistent"),
                    "conflict": strategy.get("conflict"),
                    "unknown": strategy.get("unknown"),
                    "coverage": strategy.get("coverage"),
                    "decided": strategy.get("decided"),
                    "conflict_ratio": strategy.get("conflict_ratio"),
                    "unknown_ratio": strategy.get("unknown_ratio"),
                    "has_decided_samples": strategy.get("has_decided_samples"),
                    "has_qualified_category": strategy.get("has_qualified_category"),
                    "qualified_categories": strategy.get("qualified_categories"),
                    "categories": categories,
                }
            )
        return {
            "mode": mode,
            "policy_version": policy.get("version"),
            "auto_enabled": mode == "auto",
            "strategies": strategies,
            "conflicts": [],
        }


def revert_probe(bin_path: str) -> dict:
    with tempfile.TemporaryDirectory(prefix="s2t-replay-revert-") as td:
        data_dir = Path(td)
        require_ok(bin_path, data_dir, ["memory", "init"])
        added = require_ok(
            bin_path,
            data_dir,
            [
                "memory",
                "add",
                "--source",
                "校准错词",
                "--target",
                "校准正词",
                "--state",
                "active",
            ],
        )
        rule_id = added["rule"]["id"]
        corrected = require_ok(
            bin_path,
            data_dir,
            ["correct"],
            {"v": 1, "text": "用校准错词完成", "observe": False},
        )
        applied = corrected.get("applied", [])
        if not applied:
            return summarize_revert_probe(0, 0)
        learned = require_ok(
            bin_path,
            data_dir,
            ["learn"],
            {
                "v": 1,
                "event_id": "revert-probe-e",
                "created_at": FIXED_NOW,
                "utterance_id": "revert-probe-u",
                "db_generation": FIXED_GENERATION,
                "segments": [
                    {
                        "stage": "asr",
                        "before": corrected["text"],
                        "after": "用校准错词完成",
                        "applied": applied,
                    }
                ],
            },
        )
        paused = int(learned.get("paused", 0))
        feedback_reverted = int(learned.get("feedback", {}).get("reverted", 0))
        after = require_ok(
            bin_path,
            data_dir,
            ["correct"],
            {"v": 1, "text": "用校准错词完成", "observe": False},
        )
        post_revert_applied = len(after.get("applied", []))
        listed = require_ok(bin_path, data_dir, ["memory", "list"])
        reverse_rule_created = any(
            rule.get("source") == "校准正词" and rule.get("target") == "校准错词"
            for rule in listed.get("rules", [])
        )
        return summarize_revert_probe(
            paused, feedback_reverted, post_revert_applied, reverse_rule_created
        )


def summarize_revert_probe(
    paused: int,
    feedback_reverted: int,
    post_revert_applied: int = 0,
    reverse_rule_created: bool = False,
) -> dict:
    return {
        "paused": paused,
        "feedback_reverted": feedback_reverted,
        "post_revert_applied": post_revert_applied,
        "reverse_rule_created": reverse_rule_created,
        "user_reverted": 1
        if paused > 0
        and feedback_reverted > 0
        and post_revert_applied == 0
        and not reverse_rule_created
        else 0,
    }


def _guide_pack(terms_doc: dict, lexicon_limit: int | None) -> dict:
    terms = [entry["term"] for entry in terms_doc["terms"]]
    seen_aliases = set()
    aliases = []
    for entry in terms_doc["terms"]:
        for alias in entry.get("aliases", []):
            if alias in seen_aliases:
                continue
            seen_aliases.add(alias)
            aliases.append({"alias": alias, "term": entry["term"]})
            if lexicon_limit is not None and len(aliases) >= lexicon_limit:
                break
        if lexicon_limit is not None and len(aliases) >= lexicon_limit:
            break
    return {
        "format_version": 1,
        "name": "synthetic-mock-lexicon",
        "version": "1.0.0",
        "source": "local:synthetic-generate_mock",
        "license": "MIT",
        "terms": terms,
        "aliases": aliases,
        "protection_phrases": ["Google Cloud"],
    }


def _overlapping_suggestions(
    sentence: str, wrong: str, suggestions: list[dict]
) -> list[dict]:
    char_start = sentence.find(wrong)
    if char_start < 0 or not wrong:
        return []
    # memory-suggest reports UTF-8 byte offsets, not Python character offsets.
    start = len(sentence[:char_start].encode("utf-8"))
    end = start + len(wrong.encode("utf-8"))
    return [
        suggestion
        for suggestion in suggestions
        if not (int(suggestion["range"][1]) <= start or end <= int(suggestion["range"][0]))
    ]


def inference_summary(split: dict, items_by_slice: dict[str, list[dict]], results_by_id: dict[str, dict]) -> dict:
    positive_total = 0
    positive_top1 = 0
    positive_top3 = 0
    positive_suggested = 0
    positive_wrong_suggestion = 0
    channel_counts: dict[str, int] = {}
    positive_unchanged = 0
    slice_positive: dict[str, dict] = {}
    unseen_by_form: dict[str, dict] = {}
    missed_known_ids: list[str] = []
    missed_unseen_ids: list[str] = []
    wrong_suggestion_ids: list[str] = []
    for slice_name in ("positive_known", "positive_unseen"):
        slice_total = 0
        slice_top1 = 0
        slice_top3 = 0
        slice_suggested = 0
        slice_wrong = 0
        slice_unchanged = 0
        for item in items_by_slice.get(slice_name, []):
            positive_total += 1
            slice_total += 1
            result = results_by_id.get(item["id"], {"suggestions": []})
            overlapping = _overlapping_suggestions(
                item["sentence"], item["wrong"], result.get("suggestions", [])
            )
            candidates: list[dict] = []
            for suggestion in overlapping:
                candidates.extend(suggestion.get("candidates", []))
            rank = None
            for index, candidate in enumerate(candidates):
                if candidate.get("term") == item["term"]:
                    rank = index + 1
                    break
            hit_top1 = rank == 1
            hit_top3 = rank is not None and rank <= 3
            wrong_suggestion = bool(candidates) and not hit_top1
            if not overlapping:
                positive_unchanged += 1
                slice_unchanged += 1
            if candidates:
                positive_suggested += 1
                slice_suggested += 1
                for candidate in candidates:
                    channel = candidate.get("channel", "unknown")
                    channel_counts[channel] = channel_counts.get(channel, 0) + 1
            if hit_top3:
                positive_top3 += 1
                slice_top3 += 1
                if hit_top1:
                    positive_top1 += 1
                    slice_top1 += 1
            if wrong_suggestion:
                positive_wrong_suggestion += 1
                slice_wrong += 1
                wrong_suggestion_ids.append(item["id"])
            if not hit_top3:
                if slice_name == "positive_known":
                    missed_known_ids.append(item["id"])
                else:
                    missed_unseen_ids.append(item["id"])
            if slice_name == "positive_unseen":
                form_kind = item.get("form_kind", "unknown")
                form = unseen_by_form.setdefault(
                    form_kind,
                    {
                        "total": 0,
                        "top1": 0,
                        "top3": 0,
                        "wrong_suggestion": 0,
                        "unchanged": 0,
                    },
                )
                form["total"] += 1
                if hit_top3:
                    form["top3"] += 1
                if hit_top1:
                    form["top1"] += 1
                if wrong_suggestion:
                    form["wrong_suggestion"] += 1
                if not overlapping:
                    form["unchanged"] += 1
        slice_positive[slice_name] = {
            "total": slice_total,
            "top1": slice_top1,
            "top3": slice_top3,
            "suggested": slice_suggested,
            "wrong_suggestion": slice_wrong,
            "unchanged": slice_unchanged,
            "recall_top1": (slice_top1 / slice_total) if slice_total else None,
            "recall_top3": (slice_top3 / slice_total) if slice_total else None,
            "top1_precision": (slice_top1 / slice_suggested) if slice_suggested else None,
            "wrong_suggestion_rate": (slice_wrong / slice_total) if slice_total else None,
        }
    for form in unseen_by_form.values():
        form["recall_top1"] = (form["top1"] / form["total"]) if form["total"] else None
        form["recall_top3"] = (form["top3"] / form["total"]) if form["total"] else None
        form["wrong_suggestion_rate"] = (
            (form["wrong_suggestion"] / form["total"]) if form["total"] else None
        )

    negative_total = 0
    negative_suggested = 0
    negative_suggested_ids: list[str] = []
    for item in items_by_slice.get("negative", []):
        negative_total += 1
        result = results_by_id.get(item["id"], {"suggestions": []})
        if result.get("suggestions"):
            negative_suggested += 1
            negative_suggested_ids.append(item["id"])

    neutral_total = 0
    neutral_abstain = 0
    context_total = 0
    context_success = 0
    neutral_wrong_ids: list[str] = []
    context_miss_ids: list[str] = []
    for item in items_by_slice.get("ambiguity", []):
        result = results_by_id.get(item["id"], {"suggestions": []})
        overlapping = _overlapping_suggestions(
            item["sentence"], item.get("wrong", ""), result.get("suggestions", [])
        )
        if item.get("expected_action") == "abstain":
            neutral_total += 1
            if not overlapping:
                neutral_abstain += 1
            else:
                neutral_wrong_ids.append(item["id"])
        else:
            context_total += 1
            candidates = []
            for suggestion in overlapping:
                candidates.extend(suggestion.get("candidates", []))
            if candidates and candidates[0].get("term") == item.get("expected_target"):
                context_success += 1
            else:
                context_miss_ids.append(item["id"])

    protection_total = 0
    protection_violations = 0
    protection_violation_ids: list[str] = []
    for item in items_by_slice.get("protection", []):
        protection_total += 1
        result = results_by_id.get(item["id"], {"suggestions": []})
        overlapping = _overlapping_suggestions(
            item["sentence"], item.get("wrong", ""), result.get("suggestions", [])
        )
        if overlapping:
            protection_violations += 1
            protection_violation_ids.append(item["id"])

    return {
        "positive_total": positive_total,
        "positive_top1": positive_top1,
        "positive_top3": positive_top3,
        "positive_unchanged": positive_unchanged,
        "positive_suggested": positive_suggested,
        "positive_wrong_suggestion": positive_wrong_suggestion,
        "positive_recall_top1": (positive_top1 / positive_total) if positive_total else None,
        "positive_recall_top3": (positive_top3 / positive_total) if positive_total else None,
        "positive_top1_precision": (
            positive_top1 / positive_suggested if positive_suggested else None
        ),
        "positive_wrong_suggestion_rate": (
            positive_wrong_suggestion / positive_total if positive_total else None
        ),
        "positive_by_slice": slice_positive,
        "unseen_by_form": unseen_by_form,
        "missed_positive_known_ids": missed_known_ids,
        "missed_positive_unseen_ids": missed_unseen_ids,
        "wrong_suggestion_ids": wrong_suggestion_ids,
        "negative_total": negative_total,
        "negative_suggested": negative_suggested,
        "negative_suggestion_rate": (negative_suggested / negative_total) if negative_total else None,
        "negative_suggested_ids": negative_suggested_ids,
        "negative_text_modified": 0,
        "ambiguity_neutral_total": neutral_total,
        "ambiguity_neutral_abstain": neutral_abstain,
        "neutral_wrong_ids": neutral_wrong_ids,
        "context_miss_ids": context_miss_ids,
        "ambiguity_context_total": context_total,
        "ambiguity_context_success": context_success,
        "ambiguity_context_success_rate": (
            context_success / context_total if context_total else None
        ),
        "protection_total": protection_total,
        "protection_violations": protection_violations,
        "protection_violation_ids": protection_violation_ids,
        "channel_counts": channel_counts,
    }

def suggest_inference_eval(
    suggest_bin: str | None,
    split: dict,
    terms_doc: dict,
    limit: int | None,
    lexicon_limit: int | None,
) -> dict:
    if not suggest_bin:
        return {"skipped": True, "reason": "no --suggest-bin provided"}
    if not Path(suggest_bin).is_file():
        raise ReplayError(f"memory-suggest binary not found: {suggest_bin}")
    with tempfile.TemporaryDirectory(prefix="s2t-replay-suggest-") as td:
        root = Path(td)
        pack_path = root / "pack.json"
        pack_path.write_text(
            dump_json(_guide_pack(terms_doc, lexicon_limit)), encoding="utf-8"
        )
        packs_root = root / "packs"
        run_suggest(
            suggest_bin,
            [
                "--packs-dir",
                str(packs_root),
                "packs",
                "install",
                "--pack",
                str(pack_path),
            ],
        )
        items_by_slice: dict[str, list[dict]] = {}
        cases = []
        for slice_name in SLICES:
            limited = limit_items(split[slice_name], limit)
            items_by_slice[slice_name] = []
            for item in limited:
                case_id = f"{slice_name}|{item['id']}"
                case = dict(item)
                case["id"] = case_id
                items_by_slice[slice_name].append(case)
                cases.append({"id": case_id, "text": item["sentence"]})
        input_path = root / "cases.json"
        input_path.write_text(dump_json({"v": 1, "cases": cases}), encoding="utf-8")
        configs = {
            "all_channels": [],
            "no_context": ["--disable-context"],
            "alias_only": ["--disable-variants", "--disable-phonetic"],
            "variants_only": ["--disable-alias", "--disable-phonetic"],
            "phonetic_only": ["--disable-alias", "--disable-variants"],
        }
        results = {}
        for name, flags in configs.items():
            output = run_suggest(
                suggest_bin,
                [
                    "--packs-dir",
                    str(packs_root),
                    "replay",
                    "--input",
                    str(input_path),
                ]
                + flags,
            )
            results_by_id = {
                result["id"]: {
                    "suggestions": result.get("suggestions", []),
                    "abstentions": result.get("abstentions", []),
                }
                for result in output.get("results", [])
            }
            results[name] = inference_summary(split, items_by_slice, results_by_id)
        return {"skipped": False, "configs": results}


def build_report(
    bin_path: str,
    dataset_dir: Path,
    suite: str,
    limit: int | None,
    lexicon_limit: int | None,
    suggest_bin: str | None = None,
) -> dict:
    validated = validate_dataset(dataset_dir)
    manifest = validated["manifest"]
    terms_doc = validated["terms"]
    splits_doc = validated["splits"]
    validate_no_unseen_leakage(terms_doc, splits_doc, suite)
    split = splits_doc["splits"][suite]
    teaching = teaching_replay(bin_path, split, limit)
    correction = lexicon_correction_eval(bin_path, split, terms_doc, limit, lexicon_limit)
    calibration_conflicts: list[dict] = []
    legacy = legacy_strategy_eval(
        bin_path, split, terms_doc, limit, lexicon_limit, calibration_conflicts
    )
    noop = noop_strategy(split, limit)
    shadow = shadow_calibration_eval(
        bin_path, terms_doc, lexicon_limit, calibration_conflicts
    )
    revert = revert_probe(bin_path)
    inference = suggest_inference_eval(
        suggest_bin, split, terms_doc, limit, lexicon_limit
    )
    failures = sorted(
        teaching["failures"]
        + correction["failures"]
        + legacy["failures"],
        key=lambda x: (x["id"], x.get("stage", x.get("slice", ""))),
    )
    conflicts = sorted(
        teaching["conflicts"]
        + correction["conflicts"]
        + legacy.get("conflicts", [])
        + shadow.get("conflicts", [])
        + calibration_conflicts,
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
        "lexicon_correction": {
            **correction,
            "metrics": correction_summary(correction["slices"]),
        },
        "evaluation": {
            "actual_execution": {
                "noop": {"auto_enabled": False, **noop},
                "preloaded_exact": {
                    "auto_enabled": False,
                    "lexicon_rules": correction["lexicon_rules"],
                    "slices": correction["slices"],
                    "metrics": correction_summary(correction["slices"]),
                },
                "legacy": {"auto_enabled": False, **legacy},
            },
            "cold_start_baseline": {
                "strategy": "noop",
                "rules": 0,
                "auto_enabled": False,
            },
            "offline_shadow": shadow,
            "revert_probe": revert,
            "inference": inference,
        },
        "conflicts": conflicts,
        "failures": failures,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", dest="bin_path", default=str(SCRIPT_DIR.parent / "target/debug/s2t-memory"))
    parser.add_argument("--suggest-bin", dest="suggest_bin", default=None)
    parser.add_argument("--dataset", type=Path, default=SCRIPT_DIR.parent / "testdata/learning/mock")
    parser.add_argument("--suite", choices=["validation", "test"], default="validation")
    parser.add_argument("--limit", type=int, default=None)
    parser.add_argument("--lexicon-limit", type=int, default=None)
    parser.add_argument("--out", type=Path, default=None)
    args = parser.parse_args(argv)
    try:
        report = build_report(
            args.bin_path,
            args.dataset,
            args.suite,
            args.limit,
            args.lexicon_limit,
            args.suggest_bin,
        )
        text = dump_json(report)
        if args.out is not None:
            args.out.parent.mkdir(parents=True, exist_ok=True)
            args.out.write_text(text, encoding="utf-8")
        else:
            print(text, end="")
    except (DatasetError, ReplayError, OSError) as exc:
        print(f"replay_memory: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
