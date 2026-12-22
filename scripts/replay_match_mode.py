#!/usr/bin/env python3
"""Replay synthetic match-mode splits against the real baseline and current
s2t-memory CLIs using isolated temporary databases.

Groups:
  A frozen schema-5 baseline binary, all exact rules
  B current binary, all exact rules
  C current binary, case_insensitive for relaxable ASCII sources
  D current binary, normalized for legal sources
  E current binary, recommended modes after simulated user confirmation
"""
from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parent
DEFAULT_DATA = ROOT / "testdata" / "match-mode"
DEFAULT_REPORT = ROOT / "docs" / "reports" / "match-mode-evaluation.md"

FIXED_NOW = "2026-12-22T02:00:00Z"
FIXED_GENERATION = "g-replay-match-mode"
GROUPS = ["A", "B", "C", "D", "E"]
SPLITS = ["dev", "validation", "holdout"]
EXPLICIT_CATEGORIES = [
    "case",
    "space_join",
    "hyphen",
    "width",
    "mixed_multi",
    "standard_form",
    "illegal_connector_boundary",
    "protected",
    "unicode_extreme",
]
SUPPORTED_RECALL_CATEGORIES = ["case", "space_join", "hyphen", "width"]


class ReplayError(RuntimeError):
    pass


def cli_env() -> dict[str, str]:
    env = os.environ.copy()
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_RESOURCES_DIR", None)
    env["S2T_MEMORY_NOW"] = FIXED_NOW
    env["S2T_MEMORY_GENERATION"] = FIXED_GENERATION
    return env


def run_proc(
    cmd: list[str], stdin: str | None = None, timeout: float = 30.0
) -> tuple[int, str, str, bool]:
    try:
        proc = subprocess.run(
            cmd,
            input=stdin,
            text=True,
            capture_output=True,
            env=cli_env(),
            timeout=timeout,
        )
    except subprocess.TimeoutExpired:
        return -1, "", "timeout", True
    return proc.returncode, proc.stdout, proc.stderr, False


def parse_json(stdout: str):
    if not stdout.strip():
        return None
    try:
        return json.loads(stdout)
    except json.JSONDecodeError:
        return None


def binary_version(binary: str) -> str:
    code, out, err, timeout = run_proc([binary, "--version"], timeout=10)
    if code != 0 or timeout:
        raise ReplayError(f"cannot get version of {binary}: {err}")
    return out.strip()


SPLIT_CONFIRM_SOURCES = [
    "Cmax", "Dmax", "Fmax", "Gmax", "Hmax", "Jmax",
    "Kmax", "Lmax", "Mmax", "Nmax", "Pmax", "Rmax",
]


def to_fullwidth(text: str) -> str:
    out = []
    for ch in text:
        if ch.isalnum() and ch.isascii():
            out.append(chr(ord(ch) + 0xFEE0))
        elif ch == " ":
            out.append("\u3000")
        else:
            out.append(ch)
    return "".join(out)


def evaluate_split_confirmation(
    binary: str, tmp_root: Path, records: list[dict], timeout: float
) -> dict:
    pre_dir = tmp_root / "split-pre-confirm"
    post_dir = tmp_root / "split-post-confirm"
    init_db(binary, pre_dir)
    init_db(binary, post_dir)
    positives = []
    negatives = []
    for idx, src in enumerate(SPLIT_CONFIRM_SOURCES):
        target = "DemoTerm" if idx == 0 else f"SplitTarget{idx:02d}"
        head, tail = src[0], src[1:]
        pre_rule = {"source": src, "target": target}
        post_rule = {"source": f"{head} {tail}", "target": target}
        add_rule(binary, pre_dir, pre_rule, "exact", False)
        add_rule(binary, post_dir, post_rule, "normalized", False)
        positives.extend([
            (src, target),
            (f"{head} {tail.upper()}" if idx % 2 == 0 else f"{head} {tail}", target),
            (f"{head.lower()}  {tail}", target),
            (f"{head}-{tail}", target),
            (to_fullwidth(f"{head}\u3000{tail}"), target),
        ])
        negatives.extend([
            f"{head} maximum",
            f"ABC {tail}",
            f"{head}{tail[0]} ax",
            "I am",
            f"{head}     {tail}",
        ])

    before = {"expected_hits": len(positives), "actual_correct_hits": 0, "false_replacements": 0,
              "denominator": len(positives), "negatives_denominator": len(negatives)}
    after = {"expected_hits": len(positives), "actual_correct_hits": 0, "false_replacements": 0,
             "denominator": len(positives), "negatives_denominator": len(negatives)}
    for text, target in positives:
        b, err_b = correct_text(binary, pre_dir, text, timeout, False)
        a, err_a = correct_text(binary, post_dir, text, timeout, False)
        if not err_b and b is not None and b["text"] == target:
            before["actual_correct_hits"] += 1
        if not err_a and a is not None and a["text"] == target:
            after["actual_correct_hits"] += 1
    for text in negatives:
        b, err_b = correct_text(binary, pre_dir, text, timeout, False)
        a, err_a = correct_text(binary, post_dir, text, timeout, False)
        if not err_b and b is not None and b["text"] != text:
            before["false_replacements"] += 1
        if not err_a and a is not None and a["text"] != text:
            after["false_replacements"] += 1

    def check_one(text: str) -> bool:
        b, err_b = correct_text(binary, pre_dir, text, timeout, False)
        a, err_a = correct_text(binary, post_dir, text, timeout, False)
        if err_b or err_a or b is None or a is None:
            return False
        return a["text"] != b["text"]

    texts = [r["text"] for r in records]
    with concurrent.futures.ThreadPoolExecutor(max_workers=12) as pool:
        corpus_new_false = sum(pool.map(check_one, texts))
    corpus_samples = len(texts)

    return {
        "before_confirmation": before,
        "after_confirmation": after,
        "new_false_replacements_on_negatives": after["false_replacements"] - before["false_replacements"],
        "original_corpus_samples": corpus_samples,
        "original_corpus_new_changes": corpus_new_false,
    }


def init_db(binary: str, data_dir: Path) -> None:
    code, out, err, timeout = run_proc(
        [binary, "--data-dir", str(data_dir), "memory", "init"]
    )
    if code != 0 or timeout:
        raise ReplayError(f"init failed for {binary}: {err} {out}")


def add_rule(
    binary: str, data_dir: Path, rule: dict, mode: str, baseline: bool
) -> str:
    cmd = [
        binary,
        "--data-dir",
        str(data_dir),
        "memory",
        "add",
        "--source",
        rule["source"],
        "--target",
        rule["target"],
        "--state",
        "active",
    ]
    if not baseline:
        cmd += ["--match-mode", mode]
    code, out, err, timeout = run_proc(cmd, timeout=30)
    parsed = parse_json(out)
    if code != 0 or timeout or not isinstance(parsed, dict) or not parsed.get("ok"):
        raise ReplayError(
            f"add rule failed ({rule['source']} -> {rule['target']} mode={mode}): {err} {out}"
        )
    return parsed["rule"]["id"]


def build_db(
    binary: str,
    data_dir: Path,
    rule_infos: list[tuple[str, dict]],
    group: str,
    baseline: bool,
) -> dict[str, str]:
    """Return mapping rule_id -> rule_key."""
    init_db(binary, data_dir)
    mapping: dict[str, str] = {}
    for rule_key, rule in rule_infos:
        mode = "exact" if baseline else rule["group_modes"][group]
        rule_id = add_rule(binary, data_dir, rule, mode, baseline)
        mapping[rule_id] = rule_key
    return mapping


def correct_text(
    binary: str, data_dir: Path, text: str, timeout: float, diagnostics: bool
) -> tuple[dict | None, str | None]:
    request = {"v": 1, "mode": "off", "text": text}
    if diagnostics:
        request["diagnostics"] = True
    code, out, err, timed_out = run_proc(
        [binary, "--data-dir", str(data_dir), "correct"],
        stdin=json.dumps(request, ensure_ascii=False),
        timeout=timeout,
    )
    if timed_out:
        return None, "timeout"
    parsed = parse_json(out)
    if code != 0 or not isinstance(parsed, dict):
        return None, f"exit={code} stderr={err.strip()[:120]}"
    if parsed.get("not_ready"):
        return None, "not_ready"
    return parsed, None


def normalize_applied(
    response: dict, rule_map: dict[str, str]
) -> list[dict]:
    entries = []
    for app in response.get("applied", []):
        rule_id = app.get("rule_id")
        rule_key = rule_map.get(rule_id)
        entries.append(
            {
                "rule_key": rule_key,
                "rule_id": rule_id,
                "from": app.get("from"),
                "to": app.get("to"),
                "source_bytes": app.get("source_bytes"),
                "display_bytes": app.get("display_bytes"),
            }
        )
    return entries


def check_contract(
    record: dict, group: str, response: dict, rule_map: dict[str, str]
) -> tuple[bool, list[str]]:
    expected = record["expected"][group]
    actual_entries = normalize_applied(response, rule_map)
    errors = []
    if response.get("text") != expected["text"]:
        errors.append("text_mismatch")
    expected_entries = expected["applied"]
    if len(actual_entries) != len(expected_entries):
        errors.append(f"applied_count {len(actual_entries)} != {len(expected_entries)}")
        return False, errors
    used = [False] * len(actual_entries)
    for exp in expected_entries:
        found = None
        allowed = set(exp.get("allowed_rule_keys", [exp["rule_key"]]))
        for idx, act in enumerate(actual_entries):
            if used[idx]:
                continue
            if (
                act["source_bytes"] == exp["source_bytes"]
                and act["from"] == exp["from"]
                and act["to"] == exp["to"]
            ):
                if act["rule_key"] is None:
                    errors.append(f"unknown_rule_id:{act.get('rule_id')}")
                    return False, errors
                if act["rule_key"] not in allowed:
                    errors.append(
                        f"wrong_attribution {act['rule_key']} not in {sorted(allowed)}"
                    )
                    return False, errors
                if act["display_bytes"] != exp["display_bytes"]:
                    errors.append(
                        f"display_bytes {act['display_bytes']} != {exp['display_bytes']}"
                    )
                    return False, errors
                found = idx
                break
        if found is None:
            errors.append("missing_or_wrong_applied")
            return False, errors
        used[found] = True
    return (not errors), errors


def empty_metrics() -> dict:
    return {
        "sentences": 0,
        "sentence_correct": 0,
        "tp": 0,
        "fp": 0,
        "fn": 0,
        "negative_sentences": 0,
        "negative_false_changes": 0,
        "relaxed_candidates": 0,
        "shadowed_candidates": 0,
    }


def add_metrics(dst: dict, src: dict) -> None:
    for key in dst:
        dst[key] += src.get(key, 0)


def compute_metrics_for_sentence(
    record: dict,
    response: dict | None,
    failed: bool,
    diagnostics: bool,
) -> dict:
    m = empty_metrics()
    m["sentences"] = 1
    text = record["text"]
    if record["intent_edits"] == []:
        m["negative_sentences"] = 1
    if failed or response is None:
        # Missing/timeout/program failure is never treated as preserved text.
        m["fn"] += len(record["intent_edits"])
        if record["intent_edits"] == []:
            m["negative_false_changes"] += 1
        return m
    actual_text = response.get("text")
    if actual_text == record["intent_text"]:
        m["sentence_correct"] = 1
    actual_edits = Counter(
        (tuple(app.get("source_bytes", [])), app.get("to"))
        for app in response.get("applied", [])
    )
    intent_edits = Counter(
        (tuple(edit[:2]), edit[2]) for edit in record["intent_edits"]
    )
    matched = sum(min(actual_edits[k], intent_edits[k]) for k in actual_edits.keys() | intent_edits.keys())
    m["tp"] = matched
    m["fn"] = sum(intent_edits.values()) - matched
    m["fp"] = sum(actual_edits.values()) - matched
    if record["intent_edits"] == [] and (
        actual_text != text or bool(response.get("applied"))
    ):
        m["negative_false_changes"] += 1
    if diagnostics:
        for diag in response.get("diagnostics", []):
            if diag.get("match_mode") == "exact":
                continue
            reason = diag.get("reason", "")
            if reason in {"protected", "boundary", "invalid_source"}:
                continue
            m["relaxed_candidates"] += 1
            if reason == "shadowed_by_exact":
                m["shadowed_candidates"] += 1
    return m


def ratio(num: int, den: int):
    if den == 0:
        return None
    return num / den


def finalize_metrics(m: dict) -> dict:
    tp, fp, fn = m["tp"], m["fp"], m["fn"]
    precision = ratio(tp, tp + fp)
    recall = ratio(tp, tp + fn)
    f1 = ratio(2 * tp, 2 * tp + fp + fn)
    return {
        "sentences": m["sentences"],
        "sentence_accuracy": ratio(m["sentence_correct"], m["sentences"]),
        "tp": tp,
        "fp": fp,
        "fn": fn,
        "precision": precision,
        "recall": recall,
        "f1": f1,
        "negative_sentences": m["negative_sentences"],
        "negative_false_change_rate": ratio(
            m["negative_false_changes"], m["negative_sentences"]
        ),
        "negative_false_changes": m["negative_false_changes"],
        "shielding_rate": ratio(m["shadowed_candidates"], m["relaxed_candidates"]),
        "relaxed_candidates": m["relaxed_candidates"],
        "shadowed_candidates": m["shadowed_candidates"],
        "sentence_correct": m["sentence_correct"],
    }


def fmt_num(value) -> str:
    if value is None:
        return "N/A"
    if isinstance(value, float):
        return f"{value:.4f}"
    return str(value)


def evaluate(args) -> dict:
    data = Path(args.data)
    manifest = json.loads((data / "manifest.json").read_text(encoding="utf-8"))
    rules_doc = json.loads((data / "rules.json").read_text(encoding="utf-8"))
    rule_sets = rules_doc["rule_sets"]
    split = args.split
    records = [
        json.loads(line)
        for line in (data / "splits" / f"{split}.jsonl").read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    if args.sample_per_category is not None:
        selected = []
        counts: dict[str, int] = {}
        for record in records:
            cat = record["category"]
            if counts.get(cat, 0) < args.sample_per_category:
                counts[cat] = counts.get(cat, 0) + 1
                selected.append(record)
        records = selected
    elif args.limit is not None:
        records = records[: args.limit]
    manifest_sha = hashlib_sha256((data / "manifest.json").read_bytes())
    new_version = binary_version(args.bin)
    baseline_version = binary_version(args.baseline)
    normal_rule_sets = [
        rid for rid, rs in rule_sets.items() if rs.get("kind") == "family" and any(
            f["split"] == split and f["rule_set"] == rid for f in rules_doc["families"]
        )
    ]
    normal_rule_infos: list[tuple[str, dict]] = []
    for rid in sorted(normal_rule_sets):
        for rule in rule_sets[rid]["rules"]:
            normal_rule_infos.append((rule["rule_key"], rule))
    conflict_rule_sets = sorted(
        {
            rec["rule_set"]
            for rec in records
            if rec["rule_set"] in rule_sets and rule_sets[rec["rule_set"]].get("kind") == "conflict"
        }
    )
    groups = [args.group] if args.group else GROUPS
    results: dict[str, dict] = {}
    with tempfile.TemporaryDirectory(prefix="s2t-match-mode-replay-") as tmp:
        tmp_path = Path(tmp)
        db_info: dict[str, dict] = {}
        for group in groups:
            baseline = group == "A"
            binary = args.baseline if baseline else args.bin
            normal_dir = tmp_path / f"normal-{group}"
            mapping = build_db(binary, normal_dir, normal_rule_infos, group, baseline)
            conflict_dbs = {}
            for rid in conflict_rule_sets:
                infos = [(rule["rule_key"], rule) for rule in rule_sets[rid]["rules"]]
                cdir = tmp_path / f"conflict-{group}-{rid}"
                cmap = build_db(binary, cdir, infos, group, baseline)
                conflict_dbs[rid] = (cdir, cmap)
            db_info[group] = {
                "binary": binary,
                "normal_dir": normal_dir,
                "normal_map": mapping,
                "conflict_dbs": conflict_dbs,
                "baseline": baseline,
            }
        for group in groups:
            info = db_info[group]
            diagnostics = not info["baseline"]
            binary = info["binary"]

            def run_one(index_record):
                index, record = index_record
                rid = record["rule_set"]
                if rule_sets[rid].get("kind") == "conflict":
                    data_dir, rule_map = info["conflict_dbs"][rid]
                else:
                    data_dir, rule_map = info["normal_dir"], info["normal_map"]
                response, error = correct_text(
                    binary, data_dir, record["text"], args.timeout, diagnostics
                )
                return index, record, response, error, rule_map

            tasks = list(enumerate(records))
            with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
                raw_results = list(pool.map(run_one, tasks))
            group_stats = {
                "contract_passed": 0,
                "contract_failed": 0,
                "missing_or_failed": 0,
                "timeouts": 0,
                "failures": [],
                "categories": {cat: empty_metrics() for cat in sorted({r["category"] for r in records})},
                "overall": empty_metrics(),
                "explicit": empty_metrics(),
                "semantic_risk": empty_metrics(),
                "sentence_correct_ids": {},
                "ordinary_false_change_families": set(),
            }
            for _, record, response, error, rule_map in raw_results:
                failed = response is None
                if failed:
                    group_stats["contract_failed"] += 1
                    group_stats["missing_or_failed"] += 1
                    if error == "timeout":
                        group_stats["timeouts"] += 1
                    if len(group_stats["failures"]) < 80:
                        group_stats["failures"].append(
                            {"id": record["id"], "reason": error or "failed"}
                        )
                    contract_ok = False
                else:
                    contract_ok, errors = check_contract(record, group, response, rule_map)
                    if contract_ok:
                        group_stats["contract_passed"] += 1
                    else:
                        group_stats["contract_failed"] += 1
                        if len(group_stats["failures"]) < 80:
                            group_stats["failures"].append(
                                {"id": record["id"], "reason": ";".join(errors)}
                            )
                metrics = compute_metrics_for_sentence(
                    record, response, failed=response is None, diagnostics=diagnostics
                )
                add_metrics(group_stats["categories"][record["category"]], metrics)
                add_metrics(group_stats["overall"], metrics)
                if record["category"] in EXPLICIT_CATEGORIES:
                    add_metrics(group_stats["explicit"], metrics)
                else:
                    add_metrics(group_stats["semantic_risk"], metrics)
                group_stats["sentence_correct_ids"][record["id"]] = bool(
                    metrics["sentence_correct"]
                )
                if (
                    record["category"] == "natural_ambiguity"
                    and record.get("pair_role") == "ordinary"
                    and response is not None
                    and (response.get("text") != record["text"] or response.get("applied"))
                ):
                    group_stats["ordinary_false_change_families"].add(record["family"])
            group_stats["categories"] = {
                cat: finalize_metrics(m) for cat, m in group_stats["categories"].items()
            }
            group_stats["overall"] = finalize_metrics(group_stats["overall"])
            group_stats["explicit"] = finalize_metrics(group_stats["explicit"])
            group_stats["semantic_risk"] = finalize_metrics(group_stats["semantic_risk"])
            group_stats["ordinary_false_change_families"] = sorted(
                group_stats["ordinary_false_change_families"]
            )
            # A->E net gain needs both groups.
            results[group] = group_stats
    # Contract per category failures (recompute from failures is imprecise);
    # derive failures by contract result stored during run.
    # Compute A->E net gain and regression list where both groups ran.
    net_gain = None
    regression_ids: list[str] = []
    if "A" in results and "E" in results:
        a_correct = results["A"]["sentence_correct_ids"]
        e_correct = results["E"]["sentence_correct_ids"]
        both_ids = sorted(set(a_correct) & set(e_correct))
        a_wrong_e_right = sum(1 for i in both_ids if not a_correct[i] and e_correct[i])
        a_right_e_wrong = sum(1 for i in both_ids if a_correct[i] and not e_correct[i])
        same_right = sum(1 for i in both_ids if a_correct[i] and e_correct[i])
        same_wrong = sum(1 for i in both_ids if not a_correct[i] and not e_correct[i])
        regression_ids = [i for i in both_ids if a_correct[i] and not e_correct[i]]
        net_gain = {
            "a_wrong_e_right": a_wrong_e_right,
            "a_right_e_wrong": a_right_e_wrong,
            "net": a_wrong_e_right - a_right_e_wrong,
            "same_right": same_right,
            "same_wrong": same_wrong,
            "regression_ids": regression_ids,
        }
    # Hard gate evaluation.
    hard_failures: list[str] = []
    for group in groups:
        res = results[group]
        if res["contract_failed"] > 0:
            hard_failures.append(
                f"contract_failed:{group}={res['contract_failed']}"
            )
        if res["missing_or_failed"] > 0:
            hard_failures.append(
                f"missing_or_failed:{group}={res['missing_or_failed']}"
            )
    if len(records) == 0:
        hard_failures.append("empty_split")
    if split == "holdout" and args.limit is None and args.sample_per_category is None:
        if "E" not in results:
            hard_failures.append("E_group_missing")
        else:
            explicit = results["E"]["explicit"]
            if explicit["precision"] is None or explicit["precision"] < 0.995:
                hard_failures.append(
                    f"E_precision={fmt_num(explicit['precision'])}<0.995"
                )
            if explicit["recall"] is None or explicit["recall"] < 0.95:
                hard_failures.append(f"E_recall={fmt_num(explicit['recall'])}<0.95")
            if (
                explicit["negative_false_change_rate"] is not None
                and explicit["negative_false_change_rate"] > 0.005
            ):
                hard_failures.append(
                    "E_negative_false_change_rate="
                    + fmt_num(explicit["negative_false_change_rate"])
                    + ">0.005"
                )
            if net_gain is None or net_gain["net"] <= 0:
                hard_failures.append("E_net_gain<=0")
            for cat in SUPPORTED_RECALL_CATEGORIES:
                cat_m = results["E"]["categories"].get(cat)
                if cat_m is None or cat_m["recall"] != 1.0:
                    hard_failures.append(
                        f"E_{cat}_recall={fmt_num(cat_m['recall'] if cat_m else None)}!=1.0"
                    )
            # A/B zero regression: all contract passed and same expected output.
            if "A" in results and "B" in results:
                if results["A"]["contract_failed"] or results["B"]["contract_failed"]:
                    hard_failures.append("A_B_regression")
    split_confirmation = None
    if args.group is None:
        with tempfile.TemporaryDirectory(prefix="s2t-split-confirm-replay-") as split_tmp:
            split_confirmation = evaluate_split_confirmation(
                args.bin, Path(split_tmp), records, args.timeout
            )
        after_sc = split_confirmation["after_confirmation"]
        if after_sc["actual_correct_hits"] != after_sc["expected_hits"]:
            hard_failures.append("split_confirm_ae_positives_not_all_hit")
        if after_sc["false_replacements"] != 0 or split_confirmation["new_false_replacements_on_negatives"] != 0:
            hard_failures.append("split_confirm_negative_false_replacements")
        if split_confirmation["original_corpus_new_changes"] != 0:
            hard_failures.append("split_confirm_corpus_new_changes")

    report = {
        "split": split,
        "limited": args.limit is not None,
        "manifest_sha256": manifest_sha,
        "new_binary_version": new_version,
        "baseline_binary_version": baseline_version,
        "seed": manifest.get("seed"),
        "generator_version": manifest.get("generator_version"),
        "template_version": manifest.get("template_version"),
        "group_mode_counts": manifest.get("group_mode_counts"),
        "group_exclusions": manifest.get("group_exclusions"),
        "counts": manifest.get("counts", {}).get(split),
        "results": results,
        "net_gain": net_gain,
        "split_confirmation": split_confirmation,
        "hard_failures": hard_failures,
    }
    return report


def hashlib_sha256(data: bytes) -> str:
    import hashlib

    return hashlib.sha256(data).hexdigest()


def render_report(report: dict) -> str:
    lines = []
    lines.append("# Match Mode Evaluation Report")
    lines.append("")
    lines.append(f"- Split: `{report['split']}`" + (" (limited sample)" if report["limited"] else ""))
    lines.append(f"- Manifest SHA-256: `{report['manifest_sha256']}`")
    lines.append(f"- Generator: `{report['generator_version']}` / templates `{report['template_version']}` seed `{report['seed']}`")
    lines.append(f"- Current binary: `{report['new_binary_version']}`")
    lines.append(f"- Baseline binary: `{report['baseline_binary_version']}`")
    lines.append(
        "- Reproduction: `python3 scripts/replay_match_mode.py --baseline \"$BASELINE_BIN\" --bin target/release/s2t-memory --data testdata/match-mode --split holdout`"
    )
    lines.append("")
    lines.append("## Group mode counts (manifest)")
    lines.append("")
    lines.append("| Group | exact | case_insensitive | normalized | exclusions |")
    lines.append("|---|---:|---:|---:|---|")
    for group in GROUPS:
        counts = report["group_mode_counts"][group]
        exclusions = report["group_exclusions"][group]
        lines.append(
            f"| {group} | {counts['exact']} | {counts['case_insensitive']} | {counts['normalized']} | "
            + ", ".join(f"{k}={v}" for k, v in exclusions.items())
            + " |"
        )
    lines.append("")
    lines.append("## Contract results")
    lines.append("")
    lines.append("| Group | sentences | passed | failed | missing/timeout |")
    lines.append("|---|---:|---:|---:|---:|")
    for group in GROUPS:
        if group not in report["results"]:
            continue
        r = report["results"][group]
        lines.append(
            f"| {group} | {r['overall']['sentences']} | {r['contract_passed']} | {r['contract_failed']} | {r['missing_or_failed']} |"
        )
        for failure in r["failures"][:20]:
            lines.append(f"  - {failure['id']}: {failure['reason']}")
    lines.append("")
    lines.append("## Explicit-intent metrics (overall and per category)")
    lines.append("")
    lines.append("| Group | Set | Sentences | Precision | Recall | F1 | Sentence acc | Neg false-change | Shielding |")
    lines.append("|---|---|---:|---:|---:|---:|---:|---:|---:|")
    for group in GROUPS:
        if group not in report["results"]:
            continue
        r = report["results"][group]
        for label, data in [
            ("explicit", r["explicit"]),
            ("semantic-risk", r["semantic_risk"]),
            ("all", r["overall"]),
        ]:
            lines.append(
                f"| {group} | {label} | {data['sentences']} | {fmt_num(data['precision'])} | "
                f"{fmt_num(data['recall'])} | {fmt_num(data['f1'])} | "
                f"{fmt_num(data['sentence_accuracy'])} | {fmt_num(data['negative_false_change_rate'])} | "
                f"{fmt_num(data['shielding_rate'])} |"
            )
    lines.append("")
    lines.append("### Per-category metrics")
    lines.append("")
    lines.append("| Group | Category | Sentences | Precision | Recall | Sentence acc | Neg false-change |")
    lines.append("|---|---|---:|---:|---:|---:|---:|")
    for group in GROUPS:
        if group not in report["results"]:
            continue
        for cat, data in sorted(report["results"][group]["categories"].items()):
            lines.append(
                f"| {group} | {cat} | {data['sentences']} | {fmt_num(data['precision'])} | "
                f"{fmt_num(data['recall'])} | {fmt_num(data['sentence_accuracy'])} | "
                f"{fmt_num(data['negative_false_change_rate'])} |"
            )
    lines.append("")
    if report["net_gain"]:
        ng = report["net_gain"]
        lines.append("## A -> E net gain")
        lines.append("")
        lines.append(f"- A wrong / E right: {ng['a_wrong_e_right']}")
        lines.append(f"- A right / E wrong: {ng['a_right_e_wrong']}")
        lines.append(f"- Net gain: {ng['net']}")
        lines.append(f"- Same right: {ng['same_right']}, same wrong: {ng['same_wrong']}")
        lines.append(f"- A->E regression IDs: {len(ng['regression_ids'])}")
        if ng["regression_ids"]:
            lines.append("  - " + ", ".join(ng["regression_ids"][:200]))
    lines.append("")
    lines.append("## Semantic risk warnings (natural-language ambiguity)")
    lines.append("")
    for group in GROUPS:
        if group not in report["results"]:
            continue
        fams = report["results"][group].get("ordinary_false_change_families", [])
        lines.append(f"- Group {group} ordinary-word false-change families: {', '.join(fams) if fams else 'none'}")
    lines.append("")
    lines.append("Any term family listed above must be shown as a separate warning in simulated batch upgrades and must not be selected by default.")
    lines.append("")
    lines.append("## Hard gate")
    lines.append("")
    if report.get("split_confirmation"):
        sc = report["split_confirmation"]
        lines.append("## Per-rule split confirmation control group")
        lines.append("")
        lines.append("| Group | expected hits | actual correct hits | false replacements | denominator | negatives denominator |")
        lines.append("|---|---:|---:|---:|---:|---:|")
        for label, key in [("Before confirmation", "before_confirmation"), ("After confirmation", "after_confirmation")]:
            m = sc[key]
            lines.append(
                f"| {label} | {m['expected_hits']} | {m['actual_correct_hits']} | {m['false_replacements']} | "
                f"{m['denominator']} | {m['negatives_denominator']} |"
            )
        lines.append("")
        lines.append(
            f"- New false replacements on negatives: `{sc['new_false_replacements_on_negatives']}`; "
            f"original corpus samples checked: `{sc['original_corpus_samples']}`, "
            f"new changes on original corpus sentences: `{sc['original_corpus_new_changes']}`."
        )
        lines.append("")

    if report["hard_failures"]:
        for failure in report["hard_failures"]:
            lines.append(f"- FAIL: `{failure}`")
    else:
        lines.append("- PASS: no hard-gate failures recorded.")
    lines.append("")
    lines.append("## Notes and unverified items")
    lines.append("")
    lines.append("- All sentences and expected values are deterministic synthetic construction; no real speech or personal data is used.")
    lines.append("- Natural-language ambiguity and dedicated conflict scenarios are reported separately as semantic risk disclosure, not as matcher contract failures.")
    lines.append("- Missing/timeout/program failures are never counted as preserved text.")
    lines.append("- Narrow-width capacity for single-segment sources is verified in group D and the fixed matrix; group E keeps single-segment sources at the recommended mode.")
    lines.append("- End-to-end CLI latency and exact-regression benchmark results: `docs/reports/match-mode-bench.md` (actual recorded run).")
    lines.append("")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, help="frozen schema-5 baseline binary")
    parser.add_argument("--bin", required=True, help="current release binary")
    parser.add_argument("--data", type=Path, default=DEFAULT_DATA)
    parser.add_argument("--split", choices=SPLITS, default="holdout")
    parser.add_argument("--group", choices=GROUPS, default=None)
    parser.add_argument("--limit", type=int, default=None)
    parser.add_argument("--sample-per-category", type=int, default=None)
    parser.add_argument("--jobs", type=int, default=min(12, os.cpu_count() or 4))
    parser.add_argument("--timeout", type=float, default=10.0)
    parser.add_argument("--report", type=Path, default=None)
    parser.add_argument("--json-only", action="store_true")
    args = parser.parse_args(argv)
    try:
        report = evaluate(args)
    except (ReplayError, OSError, ValueError, json.JSONDecodeError) as exc:
        print(f"replay_match_mode: {exc}", file=sys.stderr)
        return 2
    if args.report is not None:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(render_report(report), encoding="utf-8")
    elif args.split == "holdout" and args.limit is None and args.sample_per_category is None and args.group is None:
        DEFAULT_REPORT.parent.mkdir(parents=True, exist_ok=True)
        DEFAULT_REPORT.write_text(render_report(report), encoding="utf-8")
    summary = {
        "ok": not report["hard_failures"],
        "split": report["split"],
        "limited": report["limited"],
        "hard_failures": report["hard_failures"],
        "results": {
            group: {
                "contract_failed": res["contract_failed"],
                "explicit": res["explicit"],
                "overall": res["overall"],
                "semantic_risk": res["semantic_risk"],
                "categories": res["categories"],
                "failures": res["failures"][:10],
                "ordinary_false_change_families": res.get("ordinary_false_change_families", []),
            }
            for group, res in report["results"].items()
        },
        "net_gain": {k: v for k, v in (report["net_gain"] or {}).items() if k != "regression_ids"},
        "split_confirmation": report.get("split_confirmation"),
    }
    print(json.dumps(summary, ensure_ascii=False, indent=2, sort_keys=True))
    return 0 if not report["hard_failures"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
