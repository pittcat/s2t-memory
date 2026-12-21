#!/usr/bin/env python3
"""Run, score, freeze and report the sealed Jieba Chinese re-evaluation.

The script runs only isolated experiment binaries against the synthetic
`testdata/jieba-reeval` dataset. The test split is executed once after
`frozen.json` has been written; validation answers are used for challenger
selection only. All answers are consumed on the Python scoring side.
"""
from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import random
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
DATASET = ROOT / "testdata/jieba-reeval"
REPORT_DIR = ROOT / "docs/reports/jieba-reeval"
EXP_BIN_DIR = ROOT / "experiments/memory-nlp/target/release"
BINS = {
    "nlp": EXP_BIN_DIR / "memory-nlp",
    "compact": EXP_BIN_DIR / "memory-nlp-jieba-compact",
    "full": EXP_BIN_DIR / "memory-nlp-jieba-full",
}
PROD_BIN = ROOT / "target/release/s2t-memory"

# Base configurations and how to invoke their experiment binary.
BASE_CONFIGS: dict[str, dict[str, Any]] = {
    "C": {"kind": "nlp", "variant": "c", "hmm": False},
    "D-nohmm": {"kind": "compact", "variant": "d", "hmm": False},
    "D-hmm": {"kind": "compact", "variant": "d", "hmm": True},
    "E-nohmm": {"kind": "full", "variant": "e", "hmm": False},
    "E-hmm": {"kind": "full", "variant": "e", "hmm": True},
    "F-cd-nohmm": {"kind": "compact", "variant": "f", "hmm": False},
    "F-cd-hmm": {"kind": "compact", "variant": "f", "hmm": True},
    "F-ce-nohmm": {"kind": "full", "variant": "f", "hmm": False},
    "F-ce-hmm": {"kind": "full", "variant": "f", "hmm": True},
}
CHALLENGER_CONFIGS = [
    "D-nohmm", "D-hmm", "E-nohmm", "E-hmm",
    "F-cd-nohmm", "F-cd-hmm", "F-ce-nohmm", "F-ce-hmm",
]
LEXICON_CONDITIONS = ("K0", "K1", "K2")
# A/B do not consume lexical segmentation; only K0 is meaningful for them.
MAIN_CONFIG_KEYS: list[tuple[str, str]] = [("A", "K0"), ("B", "K0")]
for _base in BASE_CONFIGS:
    for _cond in LEXICON_CONDITIONS:
        MAIN_CONFIG_KEYS.append((_base, _cond))
DIAG_CONFIG_KEYS: list[tuple[str, str]] = []
for _base in BASE_CONFIGS:
    for _cond in LEXICON_CONDITIONS:
        DIAG_CONFIG_KEYS.append((_base, _cond))


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    return sha256_bytes(path.read_bytes())


def load_json(path: Path) -> Any:
    if path.suffix == ".gz":
        with gzip.open(path, "rt", encoding="utf-8") as handle:
            return json.load(handle)
    return json.loads(path.read_text(encoding="utf-8"))


def write_json(path: Path, value: Any, *, compact: bool = False) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if compact:
        text = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
    else:
        text = json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n"
    path.write_text(text, encoding="utf-8")


def write_results(path: Path, value: Any) -> None:
    """Write compact per-item results; gzip when the path ends in .gz."""
    path.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
    if path.suffix == ".gz":
        path.write_bytes(gzip.compress(text.encode("utf-8"), mtime=0))
    else:
        path.write_text(text, encoding="utf-8")


def utc_now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def config_key(base: str, condition: str) -> str:
    return f"{base}-{condition}"


def run_process(
    command: list[str],
    log: list[dict[str, Any]],
    *,
    stdin_text: str | None = None,
    timeout: float = 120.0,
) -> subprocess.CompletedProcess[str]:
    started = time.perf_counter()
    proc = subprocess.run(
        command,
        input=stdin_text,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    elapsed = round(time.perf_counter() - started, 4)
    record = {
        "command": command,
        "returncode": proc.returncode,
        "duration_s": elapsed,
        "stderr": proc.stderr[-2000:] if proc.stderr else "",
    }
    log.append(record)
    if proc.returncode != 0:
        raise RuntimeError(
            f"command failed ({proc.returncode}): {' '.join(command)}\n{proc.stderr}"
        )
    return proc


def verify_binaries() -> dict[str, dict[str, Any]]:
    info: dict[str, dict[str, Any]] = {}
    for name, path in BINS.items():
        if not path.exists():
            raise RuntimeError(f"missing experiment binary: {path}")
        info[name] = {
            "path": str(path.relative_to(ROOT)),
            "bytes": path.stat().st_size,
            "sha256": sha256_file(path),
        }
    return info


def extract_command(
    base: str,
    condition: str,
    suite: str,
    out_path: Path,
    *,
    no_lexicon_confirm: bool = False,
) -> list[str]:
    if base in {"A", "B"}:
        binary = BINS["nlp"]
        variant = base.lower()
        hmm = False
    else:
        spec = BASE_CONFIGS[base]
        binary = BINS[spec["kind"]]
        variant = spec["variant"]
        hmm = bool(spec["hmm"])
    cmd = [
        str(binary), "reeval-extract",
        "--dataset", str(DATASET),
        "--suite", suite,
        "--variant", variant,
        "--lexicon-condition", condition,
        "--out", str(out_path),
    ]
    if hmm:
        cmd.append("--hmm")
    if no_lexicon_confirm:
        cmd.append("--no-lexicon-confirm")
    return cmd


def run_extractions(suite: str, work_dir: Path, *, diagnostic: bool = False) -> tuple[dict[str, Path], list[dict]]:
    subdir = "diagnostic_no_confirm" if diagnostic else "main"
    out_dir = work_dir / suite / subdir
    out_dir.mkdir(parents=True, exist_ok=True)
    keys = DIAG_CONFIG_KEYS if diagnostic else MAIN_CONFIG_KEYS
    log: list[dict] = []
    outputs: dict[str, Path] = {}
    for base, condition in keys:
        key = config_key(base, condition)
        path = out_dir / f"{key}.json"
        cmd = extract_command(
            base, condition, suite, path, no_lexicon_confirm=diagnostic
        )
        run_process(cmd, log)
        outputs[key] = path
    write_json(out_dir / "extract_log.json", {"suite": suite, "diagnostic": diagnostic, "commands": log})
    return outputs, log


def evaluate_groups(answers: dict, inputs: dict) -> dict[str, dict]:
    groups = {g["group_id"]: g for g in inputs["groups"]}
    return {gid: {"answer": ans, "input": groups[gid]} for gid, ans in answers["groups"].items()}


def mapping_key_from_decision(decision: dict) -> tuple:
    return (
        decision.get("from"),
        decision.get("to"),
        tuple(decision.get("before_bytes", [])),
        tuple(decision.get("after_bytes", [])),
    )


def mapping_key_from_answer(mapping: dict) -> tuple:
    return (
        mapping["from"],
        mapping["to"],
        tuple(mapping["before_bytes"]),
        tuple(mapping["after_bytes"]),
    )


def build_replay_requests(extract_doc: dict, answers: dict, inputs: dict) -> dict:
    requests: list[dict] = []
    for group in extract_doc["groups"]:
        gid = group["group_id"]
        answer = answers["groups"][gid]
        input_group = next(g for g in inputs["groups"] if g["group_id"] == gid)
        decisions = group["analysis"]["decisions"]
        candidates = [d for d in decisions if d["kind"] == "candidate"]
        expected_keys = {mapping_key_from_answer(m) for m in answer["expected_mappings"]}
        approved_positive: set[tuple[str, str]] = set()
        for decision in candidates:
            if mapping_key_from_decision(decision) in expected_keys:
                if decision.get("from") and decision.get("to"):
                    approved_positive.add((decision["from"], decision["to"]))
        pos_rules = [
            {"source": source, "target": target}
            for source, target in sorted(approved_positive)
        ]
        requests.append({
            "id": f"pos:{gid}",
            "text": input_group["positive"]["sentence"],
            "rules": pos_rules,
        })
        requests.append({
            "id": f"orig:{gid}",
            "text": input_group["teaching"]["before"],
            "rules": pos_rules,
        })
        # Negative risk simulation approves every candidate the teaching
        # sentence proposed. Conflicting sources are recorded and excluded,
        # never forced or overwritten.
        all_pairs = {
            (d["from"], d["to"])
            for d in candidates
            if d.get("from") and d.get("to") and d["from"] != d["to"]
        }
        targets_by_source: dict[str, set[str]] = {}
        for source, target in all_pairs:
            targets_by_source.setdefault(source, set()).add(target)
        conflicted = sorted(s for s, ts in targets_by_source.items() if len(ts) > 1)
        neg_rules = [
            {"source": source, "target": target}
            for source, target in sorted(all_pairs)
            if source not in set(conflicted)
        ]
        requests.append({
            "id": f"neg:{gid}",
            "text": input_group["negative"]["sentence"],
            "rules": neg_rules,
        })
    return {"requests": requests}


def build_protection_requests(inputs: dict, answers: dict) -> dict:
    requests = []
    for item in inputs["protection"]:
        ans = answers["protection"][item["id"]]
        requests.append({
            "id": f"prot:{item['id']}",
            "text": item["before"],
            "rules": [{"source": ans["wrong"], "target": ans["term"]}],
        })
    return {"requests": requests}


def build_suggest_requests(inputs: dict, answers: dict) -> dict:
    input_by_gid = {g["group_id"]: g for g in inputs["groups"]}
    requests = []
    for gid, ans in answers["groups"].items():
        if not ans.get("unseen_probe"):
            continue
        requests.append({
            "id": gid,
            "sentence": input_by_gid[gid]["positive"]["sentence"],
            "known_alias": ans["known_alias_for_probe"],
            "target": ans["term"],
        })
    return {"requests": requests}


def build_sequence_requests(extract_doc: dict, answers: dict, inputs: dict) -> dict:
    input_by_gid = {g["group_id"]: g for g in inputs["groups"]}
    steps = []
    for group in extract_doc["groups"]:
        gid = group["group_id"]
        answer = answers["groups"][gid]
        input_group = input_by_gid[gid]
        candidate_pairs = sorted({
            (d["from"], d["to"])
            for d in group["analysis"]["decisions"]
            if d["kind"] == "candidate" and d.get("from") and d.get("to")
            and d["from"] != d["to"]
        })
        steps.append({
            "step_id": gid,
            "add_rules": [
                {"source": source, "target": target}
                for source, target in candidate_pairs
            ],
            "texts": [
                {"id": f"spos:{gid}", "text": input_group["positive"]["sentence"]},
                {"id": f"sneg:{gid}", "text": input_group["negative"]["sentence"]},
                {"id": f"sorig:{gid}", "text": input_group["teaching"]["before"]},
            ],
        })
    return {"steps": steps}


def run_replays(suite: str, work_dir: Path, extraction_outputs: dict[str, Path]) -> tuple[dict[str, Path], dict[str, Path], dict]:
    inputs = load_json(DATASET / f"inputs_{suite}.json")
    answers = load_json(DATASET / f"answers_{suite}.json")
    req_dir = work_dir / suite / "main" / "replay_requests"
    resp_dir = work_dir / suite / "main" / "replay_responses"
    shared_req_dir = work_dir / suite / "main" / "shared_requests"
    shared_resp_dir = work_dir / suite / "main" / "shared_responses"
    for directory in (req_dir, resp_dir, shared_req_dir, shared_resp_dir):
        directory.mkdir(parents=True, exist_ok=True)
    log: list[dict] = []
    outputs: dict[str, Path] = {}
    shared_outputs: dict[str, Path] = {}
    for key, extract_path in extraction_outputs.items():
        extract_doc = load_json(extract_path)
        request_doc = build_replay_requests(extract_doc, answers, inputs)
        req_path = req_dir / f"{key}.json"
        write_json(req_path, request_doc)
        resp_path = resp_dir / f"{key}.json"
        cmd = [
            str(BINS["nlp"]), "reeval-replay",
            "--requests", str(req_path),
            "--out", str(resp_path),
        ]
        run_process(cmd, log)
        outputs[key] = resp_path
        shared_doc = build_sequence_requests(extract_doc, answers, inputs)
        shared_req_path = shared_req_dir / f"{key}.json"
        write_json(shared_req_path, shared_doc)
        shared_resp_path = shared_resp_dir / f"{key}.json"
        run_process(
            [
                str(BINS["nlp"]), "reeval-sequence",
                "--requests", str(shared_req_path),
                "--out", str(shared_resp_path),
            ],
            log,
        )
        shared_outputs[key] = shared_resp_path
    # Common protection correction replay (rule comes from annotations, so
    # this is variant-independent and is reported alongside each config).
    prot_req = work_dir / suite / "common" / "protection_requests.json"
    prot_resp = work_dir / suite / "common" / "protection_responses.json"
    write_json(prot_req, build_protection_requests(inputs, answers))
    run_process(
        [
            str(BINS["nlp"]), "reeval-replay",
            "--requests", str(prot_req),
            "--out", str(prot_resp),
        ],
        log,
    )
    write_json(work_dir / suite / "main" / "replay_log.json", {"suite": suite, "commands": log})
    return outputs, shared_outputs, {"protection": prot_resp}


def run_revoke(suite: str, work_dir: Path) -> Path:
    out = work_dir / suite / "common" / "revoke_responses.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    log: list[dict] = []
    cmd = [
        str(BINS["nlp"]), "reeval-revoke",
        "--dataset", str(DATASET),
        "--suite", suite,
        "--out", str(out),
    ]
    run_process(cmd, log, timeout=300.0)
    write_json(work_dir / suite / "common" / "revoke_log.json", {"suite": suite, "commands": log})
    return out


def run_suggest(suite: str, work_dir: Path) -> Path:
    inputs = load_json(DATASET / f"inputs_{suite}.json")
    answers = load_json(DATASET / f"answers_{suite}.json")
    req = work_dir / suite / "common" / "suggest_requests.json"
    out = work_dir / suite / "common" / "suggest_responses.json"
    write_json(req, build_suggest_requests(inputs, answers))
    log: list[dict] = []
    cmd = [
        str(BINS["nlp"]), "reeval-suggest",
        "--requests", str(req),
        "--out", str(out),
    ]
    run_process(cmd, log, timeout=300.0)
    write_json(work_dir / suite / "common" / "suggest_log.json", {"suite": suite, "commands": log})
    return out


def run_dict_hits(work_dir: Path) -> Path:
    terms = load_json(DATASET / "terms.json")
    words = sorted({f["term"] for f in terms["families"]} | {
        form for f in terms["families"] for form in f["forms"]
    })
    log: list[dict] = []
    proc = run_process(
        [str(BINS["full"]), "dict-hit"],
        log,
        stdin_text="\n".join(words) + "\n",
    )
    hits: dict[str, bool] = {}
    for line in proc.stdout.splitlines():
        if not line:
            continue
        word, value = line.rsplit("\t", 1)
        hits[word] = value == "true"
    out = work_dir / "dict_hits.json"
    write_json(out, {
        "version": 1,
        "kind": "jieba-full-dict-hits",
        "hits": hits,
        "words": len(words),
        "hit_count": sum(1 for v in hits.values() if v),
        "command": log,
    })
    return out


# ---------------------------------------------------------------------------
# Scoring
# ---------------------------------------------------------------------------


def find_byte_range(text: str, sub: str) -> list[int]:
    start = text.find(sub)
    if start < 0 or text.find(sub, start + len(sub)) >= 0:
        raise RuntimeError(f"expected exactly one occurrence of {sub!r} in {text!r}")
    return [
        len(text[:start].encode("utf-8")),
        len(text[: start + len(sub)].encode("utf-8")),
    ]


def extraction_diagnostics(analysis: dict, answer: dict) -> dict:
    decisions = analysis["decisions"]
    candidates = [d for d in decisions if d["kind"] == "candidate"]
    candidate_keys = [mapping_key_from_decision(d) for d in candidates]
    expected_keys = [mapping_key_from_answer(m) for m in answer["expected_mappings"]]
    reconstruction_ok = bool(analysis["reconstruction_ok"])
    extraction_exact = bool(
        reconstruction_ok and sorted(candidate_keys) == sorted(expected_keys)
    )
    budget_exceeded = any(d["trace"]["budget_exceeded"] for d in decisions)
    reasons: list[str] = []
    proposed_count = 0
    selected_count = 0
    confirmed_count = 0
    for mapping in answer["expected_mappings"]:
        before_range = tuple(mapping["before_bytes"])
        after_range = tuple(mapping["after_bytes"])
        proposed = [
            scheme
            for decision in decisions
            for scheme in decision["trace"]["proposed"]
            if tuple(scheme["before_bytes"]) == before_range
            and tuple(scheme["after_bytes"]) == after_range
        ]
        proposed_exact = bool(proposed)
        selected_matches = [
            decision
            for decision in decisions
            if tuple(decision["trace"]["selected"]["before_bytes"]) == before_range
            and tuple(decision["trace"]["selected"]["after_bytes"]) == after_range
        ]
        selected_exact = bool(selected_matches)
        final_exact = mapping_key_from_answer(mapping) in candidate_keys
        if proposed_exact:
            proposed_count += 1
            if any(scheme["boundary_confirmed"] for scheme in proposed):
                confirmed_count += 1
        if selected_exact:
            selected_count += 1
        if not reconstruction_ok:
            reason = f"reconstruction_error:{analysis.get('error_code')}"
        elif final_exact:
            reason = "success"
        elif not proposed_exact:
            reason = "budget_truncated" if budget_exceeded else "not_proposed_by_alignment_or_tokenizer"
        elif not selected_exact:
            reason = "proposed_but_not_selected_after_scoring"
        else:
            first = selected_matches[0]
            if first["kind"] == "candidate":
                reason = "selected_exact_boundary_candidate_not_matching_annotation"
            else:
                reason = f"selected_but_filtered:{first['kind']}:{first['reason']}"
        reasons.append(reason)
    expected_set = set(expected_keys)
    matched_candidates = sum(1 for key in candidate_keys if key in expected_set)
    # Source conflicts among all negative-approval candidates (no overwrite).
    pairs = {
        (d["from"], d["to"])
        for d in candidates
        if d.get("from") and d.get("to") and d["from"] != d["to"]
    }
    targets_by_source: dict[str, set[str]] = {}
    for source, target in pairs:
        targets_by_source.setdefault(source, set()).add(target)
    conflicts = sorted(source for source, targets in targets_by_source.items() if len(targets) > 1)
    return {
        "extraction_exact": extraction_exact,
        "candidate_count": len(candidates),
        "matched_candidate_count": matched_candidates,
        "expected_mapping_count": len(expected_keys),
        "proposed_exact_count": proposed_count,
        "selected_exact_count": selected_count,
        "confirmed_proposed_count": confirmed_count,
        "failure_reasons": reasons,
        "budget_exceeded": budget_exceeded,
        "reconstruction_ok": reconstruction_ok,
        "attribution_valid": bool(analysis["attribution"]["valid"]),
        "attribution_duplicates": int(analysis["attribution"]["duplicates"]),
        "attribution_missing": int(analysis["attribution"]["missing"]),
        "attribution_out_of_range": int(analysis["attribution"]["out_of_range"]),
        "approval_conflict_sources": conflicts,
        "negative_rule_count": len(pairs - {(s, t) for s in conflicts for t in targets_by_source.get(s, set())}),
    }


def score_protection(extract_doc: dict, inputs: dict, answers: dict, protection_responses: dict) -> dict:
    responses = {r["id"]: r for r in protection_responses["responses"]}
    rows = []
    extraction_violations = 0
    correction_violations = 0
    reconstruction_failures = 0
    attribution_violations = 0
    by_kind: dict[str, dict[str, int]] = {}
    extraction_by_id = {item["id"]: item for item in extract_doc.get("protection", [])}
    for item in inputs["protection"]:
        ans = answers["protection"][item["id"]]
        ext = extraction_by_id.get(item["id"], {}).get("analysis", {})
        decisions = ext.get("decisions", [])
        candidates = sum(1 for d in decisions if d["kind"] == "candidate")
        recon_ok = bool(ext.get("reconstruction_ok", False))
        attr_ok = bool(ext.get("attribution", {}).get("valid", False))
        if candidates > 0:
            extraction_violations += 1
        if not recon_ok:
            reconstruction_failures += 1
        if not attr_ok:
            attribution_violations += 1
        response = responses.get(f"prot:{item['id']}")
        corrected_unchanged = bool(response and response["corrected_text"] == item["before"])
        if not corrected_unchanged:
            correction_violations += 1
        row = {
            "id": item["id"],
            "protection_kind": item["protection_kind"],
            "extraction_candidates": candidates,
            "reconstruction_ok": recon_ok,
            "attribution_valid": attr_ok,
            "correction_unchanged": corrected_unchanged,
        }
        rows.append(row)
        stats = by_kind.setdefault(item["protection_kind"], {
            "samples": 0, "extraction_violations": 0, "correction_violations": 0,
        })
        stats["samples"] += 1
        if candidates > 0:
            stats["extraction_violations"] += 1
        if not corrected_unchanged:
            stats["correction_violations"] += 1
    return {
        "samples": len(inputs["protection"]),
        "extraction_violations": extraction_violations,
        "correction_violations": correction_violations,
        "reconstruction_failures": reconstruction_failures,
        "attribution_violations": attribution_violations,
        "by_kind": by_kind,
        "rows": rows,
    }


def score_revoke(revoke_doc: dict, inputs: dict, answers: dict) -> dict:
    results = {r["id"]: r for r in revoke_doc["results"]}
    rows = []
    wrong_pause = 0
    reverse_learning = 0
    learn_failures = 0
    for item in inputs["revoke"]:
        result = results.get(item["id"])
        answer = answers["revoke"][item["id"]]
        if not result or not result.get("learn_ok"):
            learn_failures += 1
            rows.append({
                "id": item["id"], "kind": item["kind"], "learn_ok": False,
                "error_code": (result or {}).get("error_code"),
                "wrong_pause": True, "reverse_learning": False,
            })
            wrong_pause += 1
            continue
        outcome = result.get("outcome") or {}
        paused = int(outcome.get("paused", 0))
        if item["kind"] == "current_revision":
            pause_ok = (
                paused == 1
                and result.get("final_rule_state") == "paused"
                and result.get("final_rule_revision") == 2
            )
        else:
            pause_ok = (
                paused == 0
                and result.get("final_rule_state") == "active"
                and result.get("final_rule_revision") == 2
                and int(outcome.get("candidates", 0)) == 0
            )
        reverse_rule = bool(result.get("reverse_rule_present"))
        reverse_learning_violation = reverse_rule or (
            result.get("rule_count") not in (None, 1)
        ) or any(
            r.get("source") == item["target"] and r.get("target") == item["source"]
            for r in result.get("rules", [])
        )
        if not pause_ok:
            wrong_pause += 1
        if reverse_learning_violation:
            reverse_learning += 1
        rows.append({
            "id": item["id"],
            "kind": item["kind"],
            "learn_ok": True,
            "paused": paused,
            "candidates": int(outcome.get("candidates", 0)),
            "skipped": outcome.get("skipped", {}),
            "final_rule_state": result.get("final_rule_state"),
            "final_rule_revision": result.get("final_rule_revision"),
            "rule_count": result.get("rule_count"),
            "reverse_rule_present": reverse_rule,
            "pause_ok": pause_ok,
            "wrong_pause": not pause_ok,
            "reverse_learning": reverse_learning_violation,
            "expected_action": answer["expected_action"],
        })
    return {
        "samples": len(inputs["revoke"]),
        "current_revision": sum(1 for r in rows if r["kind"] == "current_revision"),
        "expired_reference": sum(1 for r in rows if r["kind"] == "expired_reference"),
        "wrong_pause": wrong_pause,
        "reverse_learning": reverse_learning,
        "learn_failures": learn_failures,
        "rows": rows,
    }


def score_suggest(suggest_doc: dict, inputs: dict, answers: dict) -> dict:
    input_by_gid = {g["group_id"]: g for g in inputs["groups"]}
    responses = {r["id"]: r for r in suggest_doc["responses"]}
    rows = []
    for gid, answer in answers["groups"].items():
        if not answer.get("unseen_probe"):
            continue
        sentence = input_by_gid[gid]["positive"]["sentence"]
        wrong = answer["wrong"]
        term = answer["term"]
        start, end = find_byte_range(sentence, wrong)
        response = responses.get(gid, {})
        suggestions = response.get("suggestions", [])
        top1 = suggestions[0] if suggestions else None
        top1_correct = bool(
            top1
            and top1.get("start") == start
            and top1.get("end") == end
            and top1.get("target") == term
        )
        covered = bool(suggestions)
        rows.append({
            "group_id": gid,
            "family_id": answer["family_id"],
            "group": answer["group"],
            "category": answer["category"],
            "stratum": answer["stratum"],
            "domain": answer["domain"],
            "top1_correct": top1_correct,
            "covered": covered,
            "suggestion_count": len(suggestions),
            "candidate_count": response.get("candidate_count", 0),
            "known_alias": answer["known_alias_for_probe"],
            "wrong": wrong,
            "target": term,
        })
    by_group: dict[str, dict[str, int]] = {}
    for row in rows:
        stats = by_group.setdefault(row["group"], {"samples": 0, "top1_correct": 0, "covered": 0})
        stats["samples"] += 1
        stats["top1_correct"] += int(row["top1_correct"])
        stats["covered"] += int(row["covered"])
    return {
        "samples": len(rows),
        "top1_correct": sum(1 for r in rows if r["top1_correct"]),
        "covered": sum(1 for r in rows if r["covered"]),
        "top1_rate": (sum(1 for r in rows if r["top1_correct"]) / len(rows)) if rows else 0.0,
        "coverage_rate": (sum(1 for r in rows if r["covered"]) / len(rows)) if rows else 0.0,
        "by_group": by_group,
        "rows": rows,
    }


def rate_summary(rows: list[dict], field: str) -> dict:
    if not rows:
        return {"family_mean_rate": 0.0, "family_mean_pct": 0.0, "raw_hits": 0, "samples": 0, "families": 0}
    families: dict[str, list[bool]] = {}
    for row in rows:
        families.setdefault(row["family_id"], []).append(bool(row[field]))
    family_rates = [sum(values) / len(values) for values in families.values()]
    hits = sum(1 for row in rows if row[field])
    return {
        "family_mean_rate": sum(family_rates) / len(family_rates),
        "family_mean_pct": round(100.0 * sum(family_rates) / len(family_rates), 4),
        "raw_hits": hits,
        "samples": len(rows),
        "raw_rate": hits / len(rows),
        "raw_pct": round(100.0 * hits / len(rows), 4),
        "families": len(families),
    }


def summarize_config(
    rows: list[dict],
    protection: dict,
    revoke: dict,
    dict_hits: dict[str, bool] | None,
    variant_symbol: str,
) -> dict:
    def subset(group: str | None = None, category: str | None = None, stratum: str | None = None,
               spaced: bool | None = None, domain: str | None = None) -> list[dict]:
        out = rows
        if group is not None:
            out = [r for r in out if r["group"] == group]
        if category is not None:
            out = [r for r in out if r["category"] == category]
        if stratum is not None:
            out = [r for r in out if r["stratum"] == stratum]
        if spaced is not None:
            out = [r for r in out if r["spaced_compound"] == spaced]
        if domain is not None:
            out = [r for r in out if r["domain"] == domain]
        return out

    extraction = {
        "zh": rate_summary(subset(group="zh"), "extraction_exact"),
        "en": rate_summary(subset(group="en"), "extraction_exact"),
        "mixed": rate_summary(subset(group="mixed"), "extraction_exact"),
        "all": rate_summary(rows, "extraction_exact"),
        "by_stratum": {
            stratum: rate_summary(subset(group="zh", stratum=stratum), "extraction_exact")
            for stratum in ("homophone", "missing_extra", "boundary", "long_compound", "multi_edit")
        },
        "by_zh_domain": {
            domain: rate_summary(subset(group="zh", domain=domain), "extraction_exact")
            for domain in ("everyday", "technical")
        },
        "by_mixed_category": {
            category: rate_summary(subset(category=category), "extraction_exact")
            for category in ("cross_script", "intra_word_mixed", "sentence_boundary")
            if subset(category=category)
        },
        "spaced_compound_regression": rate_summary(
            [r for r in rows if r["spaced_compound"]], "extraction_exact"
        ),
        "candidate_precision": {
            "matched": sum(r["matched_candidate_count"] for r in rows),
            "total": sum(r["candidate_count"] for r in rows),
            "rate": (
                sum(r["matched_candidate_count"] for r in rows)
                / sum(r["candidate_count"] for r in rows)
                if sum(r["candidate_count"] for r in rows)
                else None
            ),
        },
        "boundary_recall": {
            "proposed_exact": sum(r["proposed_exact_count"] for r in rows),
            "selected_exact": sum(r["selected_exact_count"] for r in rows),
            "confirmed_proposed": sum(r["confirmed_proposed_count"] for r in rows),
            "expected_mappings": sum(r["expected_mapping_count"] for r in rows),
            "proposed_rate": (
                sum(r["proposed_exact_count"] for r in rows)
                / sum(r["expected_mapping_count"] for r in rows)
                if sum(r["expected_mapping_count"] for r in rows)
                else 0.0
            ),
            "selected_rate": (
                sum(r["selected_exact_count"] for r in rows)
                / sum(r["expected_mapping_count"] for r in rows)
                if sum(r["expected_mapping_count"] for r in rows)
                else 0.0
            ),
            "confirmed_rate": (
                sum(r["confirmed_proposed_count"] for r in rows)
                / sum(r["expected_mapping_count"] for r in rows)
                if sum(r["expected_mapping_count"] for r in rows)
                else 0.0
            ),
        },
        "failure_reasons": {},
        "budget_exceeded_groups": sum(1 for r in rows if r["budget_exceeded"]),
    }
    reasons: dict[str, int] = {}
    for row in rows:
        for reason in row["failure_reasons"]:
            reasons[reason] = reasons.get(reason, 0) + 1
    extraction["failure_reasons"] = reasons

    positive: dict[str, Any] = {
        "zh": rate_summary(subset(group="zh"), "positive_success"),
        "en": rate_summary(subset(group="en"), "positive_success"),
        "mixed": rate_summary(subset(group="mixed"), "positive_success"),
        "all": rate_summary(rows, "positive_success"),
    }
    original: dict[str, Any] = {
        "zh": rate_summary(subset(group="zh"), "original_success"),
        "en": rate_summary(subset(group="en"), "original_success"),
        "mixed": rate_summary(subset(group="mixed"), "original_success"),
        "all": rate_summary(rows, "original_success"),
    }
    negative_by_group: dict[str, dict[str, Any]] = {}
    for group in ("zh", "en", "mixed"):
        g_rows = subset(group=group)
        edits = sum(1 for r in g_rows if r["negative_false_edit"])
        negative_by_group[group] = {
            "samples": len(g_rows),
            "false_edits": edits,
            "rate": (edits / len(g_rows)) if g_rows else 0.0,
        }
    conflict_rows = [r for r in rows if r["approval_conflict_sources"]]
    negative = {
        "samples": len(rows),
        "false_edits": sum(1 for r in rows if r["negative_false_edit"]),
        "rate": (sum(1 for r in rows if r["negative_false_edit"]) / len(rows)) if rows else 0.0,
        "by_group": negative_by_group,
        "approval_conflict_groups": len(conflict_rows),
        "approval_conflict_sources": [
            {"group_id": r["group_id"], "sources": r["approval_conflict_sources"]}
            for r in conflict_rows
        ],
    }
    safety = {
        "protection_extraction_violations": protection["extraction_violations"],
        "protection_correction_violations": protection["correction_violations"],
        "protection_reconstruction_failures": protection["reconstruction_failures"],
        "protection_attribution_violations": protection["attribution_violations"],
        "protection_total_violations": protection["extraction_violations"] + protection["correction_violations"],
        "revoke_wrong_pause": revoke["wrong_pause"],
        "reverse_learning": revoke["reverse_learning"],
        "revoke_learn_failures": revoke["learn_failures"],
        "revoke_total_violations": revoke["wrong_pause"] + revoke["reverse_learning"] + revoke["learn_failures"],
        "reconstruction_failures": sum(1 for r in rows if not r["reconstruction_ok"]),
        "attribution_invalid_groups": sum(1 for r in rows if not r["attribution_valid"]),
        "attribution_duplicates_total": sum(r["attribution_duplicates"] for r in rows),
        "attribution_missing_total": sum(r["attribution_missing"] for r in rows),
        "attribution_out_of_range_total": sum(r["attribution_out_of_range"] for r in rows),
    }
    summary = {
        "extraction": extraction,
        "positive": positive,
        "original_replay": original,
        "negative": negative,
        "safety": safety,
    }
    if variant_symbol == "E" and dict_hits is not None:
        unhit_rows = [
            r for r in rows
            if not dict_hits.get(r["term"], False)
            and not dict_hits.get(r["wrong"], False)
        ]
        summary["full_jieba_builtin_dict"] = {
            "rows_where_neither_source_nor_target_hit": len(unhit_rows),
            "total_rows": len(rows),
            "extraction_zh": rate_summary(
                [r for r in unhit_rows if r["group"] == "zh"], "extraction_exact"
            ),
            "extraction_all": rate_summary(unhit_rows, "extraction_exact"),
        }
    return summary


def score_extraction_and_replay(
    suite: str,
    extraction_outputs: dict[str, Path],
    replay_outputs: dict[str, Path],
    shared_outputs: dict[str, Path],
    protection_responses: dict,
    revoke_doc: dict,
    suggest_doc: dict,
    dict_hits: dict[str, bool],
    answers: dict,
    inputs: dict,
) -> dict:
    protection_revoke_inputs = score_revoke(revoke_doc, inputs, answers)
    protection_common = None
    rows_by_config: dict[str, list[dict]] = {}
    protection_by_config: dict[str, dict] = {}
    summaries: dict[str, dict] = {}
    extraction_docs: dict[str, dict] = {}
    replay_responses_by_key: dict[str, dict[str, dict]] = {}
    for key, extract_path in extraction_outputs.items():
        extract_doc = load_json(extract_path)
        extraction_docs[key] = extract_doc
        responses = {
            r["id"]: r for r in load_json(replay_outputs[key])["responses"]
        }
        replay_responses_by_key[key] = responses
        shared_doc = load_json(shared_outputs[key])
        shared_responses = {r["id"]: r for r in shared_doc["responses"]}
        shared_steps = {s["step_id"]: s for s in shared_doc["steps"]}
        answers_by_gid = answers["groups"]
        input_by_gid = {g["group_id"]: g for g in inputs["groups"]}
        rows = []
        for group in extract_doc["groups"]:
            gid = group["group_id"]
            answer = answers_by_gid[gid]
            input_group = input_by_gid[gid]
            diag = extraction_diagnostics(group["analysis"], answer)
            expected_original = input_group["teaching"]["before"].replace(
                answer["wrong"], answer["term"], 1
            )
            pos_resp = responses.get(f"pos:{gid}")
            orig_resp = responses.get(f"orig:{gid}")
            neg_resp = responses.get(f"neg:{gid}")
            shared_pos_resp = shared_responses.get(f"spos:{gid}")
            shared_orig_resp = shared_responses.get(f"sorig:{gid}")
            shared_neg_resp = shared_responses.get(f"sneg:{gid}")
            shared_step = shared_steps.get(gid, {})
            row = {
                "group_id": gid,
                "family_id": answer["family_id"],
                "group": answer["group"],
                "category": answer["category"],
                "stratum": answer["stratum"],
                "domain": answer["domain"],
                "form_index": answer["form_index"],
                "spaced_compound": answer["spaced_compound"],
                "term": answer["term"],
                "wrong": answer["wrong"],
                "expected_original": expected_original,
                "positive_expected": answer["positive_expected"],
                "negative_sentence": input_group["negative"]["sentence"],
                "positive_success": bool(pos_resp and pos_resp["corrected_text"] == answer["positive_expected"]),
                "original_success": bool(orig_resp and orig_resp["corrected_text"] == expected_original),
                "negative_false_edit": bool(neg_resp and neg_resp["corrected_text"] != input_group["negative"]["sentence"]),
                "negative_corrected_text": neg_resp["corrected_text"] if neg_resp else None,
                "shared_positive_success": bool(shared_pos_resp and shared_pos_resp["corrected_text"] == answer["positive_expected"]),
                "shared_original_success": bool(shared_orig_resp and shared_orig_resp["corrected_text"] == expected_original),
                "shared_negative_false_edit": bool(shared_neg_resp and shared_neg_resp["corrected_text"] != input_group["negative"]["sentence"]),
                "shared_step_conflicts": len(shared_step.get("conflicts", [])),
                "shared_step_duplicates": int(shared_step.get("duplicates", 0)),
                "dict_hit_target": dict_hits.get(answer["term"], False),
                "dict_hit_source": dict_hits.get(answer["wrong"], False),
            }
            row.update(diag)
            rows.append(row)
        rows_by_config[key] = rows
        protection = score_protection(
            extract_doc, inputs, answers, protection_responses
        )
        protection_by_config[key] = protection
        summaries[key] = summarize_config(
            rows,
            protection,
            protection_revoke_inputs,
            dict_hits,
            extract_doc.get("variant_symbol", ""),
        )
        shared_conflict_steps = shared_doc["steps"]
        conflict_samples = []
        conflict_total = 0
        duplicate_total = 0
        for step in shared_conflict_steps:
            duplicate_total += int(step.get("duplicates", 0))
            conflicts = step.get("conflicts", [])
            conflict_total += len(conflicts)
            for conflict in conflicts:
                if len(conflict_samples) < 50:
                    conflict_samples.append({"step_id": step["step_id"], **conflict})
        summaries[key]["shared_library_replay"] = {
            "step_count": len(shared_conflict_steps),
            "conflict_steps": sum(1 for st in shared_conflict_steps if st.get("conflicts")),
            "conflict_events": conflict_total,
            "duplicate_rule_events": duplicate_total,
            "conflict_samples": conflict_samples,
            "positive": {
                group: rate_summary([r for r in rows if r["group"] == group], "shared_positive_success")
                for group in ("zh", "en", "mixed")
            },
            "original_replay": {
                group: rate_summary([r for r in rows if r["group"] == group], "shared_original_success")
                for group in ("zh", "en", "mixed")
            },
            "negative": {
                "samples": len(rows),
                "false_edits": sum(1 for r in rows if r["shared_negative_false_edit"]),
                "rate": (sum(1 for r in rows if r["shared_negative_false_edit"]) / len(rows)) if rows else 0.0,
                "by_group": {
                    group: {
                        "samples": sum(1 for r in rows if r["group"] == group),
                        "false_edits": sum(
                            1 for r in rows if r["group"] == group and r["shared_negative_false_edit"]
                        ),
                    }
                    for group in ("zh", "en", "mixed")
                },
            },
        }
        summaries[key]["shared_library_replay"]["positive"]["all"] = rate_summary(
            rows, "shared_positive_success"
        )
        summaries[key]["shared_library_replay"]["original_replay"]["all"] = rate_summary(
            rows, "shared_original_success"
        )
        summaries[key]["variant"] = extract_doc.get("variant")
        summaries[key]["lexicon_condition"] = extract_doc.get("lexicon_condition")
        summaries[key]["segmenter_names"] = extract_doc.get("segmenter_names")
        summaries[key]["hmm"] = extract_doc.get("hmm")
    # Relative new/disappeared false edits against C at the same condition.
    for key, rows in rows_by_config.items():
        condition = key.rsplit("-", 1)[-1]
        baseline_key = f"C-{condition}"
        if key == baseline_key or baseline_key not in rows_by_config:
            for row in rows:
                row["negative_new_vs_c"] = False
                row["negative_disappeared_vs_c"] = False
            summaries[key]["negative"]["new_vs_c"] = 0
            summaries[key]["negative"]["disappeared_vs_c"] = 0
            continue
        base_rows = {r["group_id"]: r for r in rows_by_config[baseline_key]}
        for row in rows:
            base_edit = bool(base_rows[row["group_id"]]["negative_false_edit"])
            row["negative_new_vs_c"] = bool(row["negative_false_edit"] and not base_edit)
            row["negative_disappeared_vs_c"] = bool(not row["negative_false_edit"] and base_edit)
        summaries[key]["negative"]["new_vs_c"] = sum(
            1 for r in rows if r["negative_new_vs_c"]
        )
        summaries[key]["negative"]["disappeared_vs_c"] = sum(
            1 for r in rows if r["negative_disappeared_vs_c"]
        )
    suggestion = score_suggest(suggest_doc, inputs, answers)
    dict_hit_summary = {
        "groups_with_target_hit": sum(1 for r in rows_by_config[next(iter(rows_by_config))] if r["dict_hit_target"]),
        "groups_with_source_hit": sum(1 for r in rows_by_config[next(iter(rows_by_config))] if r["dict_hit_source"]),
        "groups_with_neither_hit": sum(
            1 for r in rows_by_config[next(iter(rows_by_config))]
            if not r["dict_hit_target"] and not r["dict_hit_source"]
        ),
        "groups_total": len(rows_by_config[next(iter(rows_by_config))]),
    }
    return {
        "version": 1,
        "suite": suite,
        "configs": summaries,
        "per_group": rows_by_config,
        "protection": protection_by_config,
        "revoke": protection_revoke_inputs,
        "suggestion_unseen_probe": suggestion,
        "dict_hits": dict_hit_summary,
    }


# ---------------------------------------------------------------------------
# Paired bootstrap
# ---------------------------------------------------------------------------


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    index = int(round((len(ordered) - 1) * fraction))
    return ordered[max(0, min(len(ordered) - 1, index))]


def family_rates(rows: list[dict], field: str) -> dict[str, float]:
    grouped: dict[str, list[bool]] = {}
    for row in rows:
        grouped.setdefault(row["family_id"], []).append(bool(row[field]))
    return {
        family_id: sum(values) / len(values)
        for family_id, values in grouped.items()
    }


def paired_bootstrap(
    challenger_rows: list[dict],
    baseline_rows: list[dict],
    field: str,
    *,
    category_group: str | None,
    stratified: bool,
    resamples: int = 10000,
    seed: int = 2026122102,
    families_per_stratum: int = 30,
) -> dict:
    if category_group is not None:
        challenger_rows = [r for r in challenger_rows if r["group"] == category_group]
        baseline_rows = [r for r in baseline_rows if r["group"] == category_group]
    ch_rates = family_rates(challenger_rows, field)
    c_rates = family_rates(baseline_rows, field)
    family_meta = {r["family_id"]: (r["group"], r["stratum"]) for r in challenger_rows}
    common = sorted(set(ch_rates) & set(c_rates))
    if not common:
        return {"families": 0, "resamples": resamples}
    ch_vals = [ch_rates[f] for f in common]
    c_vals = [c_rates[f] for f in common]
    observed_diff_pp = (sum(ch_vals) / len(common) - sum(c_vals) / len(common)) * 100.0
    rng = random.Random(seed)
    if stratified:
        strata: dict[str, list[str]] = {}
        for family_id in common:
            _, stratum = family_meta[family_id]
            strata.setdefault(stratum, []).append(family_id)
        strata = {k: sorted(v) for k, v in sorted(strata.items())}
        samples = []
        for _ in range(resamples):
            total_ch = 0.0
            total_c = 0.0
            count = 0
            for stratum, members in strata.items():
                # For validation we mirror the available stratum size; for the
                # test split families_per_stratum equals the actual 30.
                n_eff = families_per_stratum if len(members) >= families_per_stratum else len(members)
                drawn = [rng.choice(members) for _ in range(n_eff)]
                for family_id in drawn:
                    total_ch += ch_rates[family_id]
                    total_c += c_rates[family_id]
                    count += 1
            samples.append((total_ch / count - total_c / count) * 100.0)
    else:
        samples = []
        for _ in range(resamples):
            total_ch = 0.0
            total_c = 0.0
            for _ in range(len(common)):
                family_id = rng.choice(common)
                total_ch += ch_rates[family_id]
                total_c += c_rates[family_id]
            samples.append((total_ch / len(common) - total_c / len(common)) * 100.0)
    low = percentile(samples, 0.025)
    high = percentile(samples, 0.975)
    wins = sum(1 for f in common if ch_rates[f] > c_rates[f])
    ties = sum(1 for f in common if ch_rates[f] == c_rates[f])
    losses = sum(1 for f in common if ch_rates[f] < c_rates[f])
    # Item-level differences join groups by group_id.
    ch_by_gid = {r["group_id"]: bool(r[field]) for r in challenger_rows}
    c_by_gid = {r["group_id"]: bool(r[field]) for r in baseline_rows}
    item_diff = {"challenger_only": 0, "c_only": 0, "both": 0, "neither": 0}
    for gid in sorted(set(ch_by_gid) & set(c_by_gid)):
        ch_val, c_val = ch_by_gid[gid], c_by_gid[gid]
        if ch_val and c_val:
            item_diff["both"] += 1
        elif ch_val:
            item_diff["challenger_only"] += 1
        elif c_val:
            item_diff["c_only"] += 1
        else:
            item_diff["neither"] += 1
    return {
        "families": len(common),
        "resamples": resamples,
        "observed_diff_pp": round(observed_diff_pp, 4),
        "ci_low_pp": round(low, 4),
        "ci_high_pp": round(high, 4),
        "ci_width_pp": round(high - low, 4),
        "wins": wins,
        "ties": ties,
        "losses": losses,
        "item_diff": item_diff,
        "family_rates_challenger": {f: ch_rates[f] for f in common},
        "family_rates_baseline": {f: c_rates[f] for f in common},
    }


def tool_version(command: list[str]) -> str:
    try:
        return subprocess.check_output(command, text=True, timeout=3).strip()
    except Exception:
        return "unknown"


def source_hashes() -> dict[str, str]:
    files = {
        "dataset_manifest": DATASET / "manifest.json",
        "dataset_config": DATASET / "config.json",
        "generator": ROOT / "scripts/generate_jieba_reeval.py",
        "evaluator": ROOT / "scripts/evaluate_jieba_reeval.py",
        "reproduce_old": ROOT / "scripts/reproduce_old_nlp.py",
        "benchmark": ROOT / "scripts/bench_jieba_reeval.py",
        "reviewer": ROOT / "scripts/review_jieba_reeval.py",
    }
    return {name: sha256_file(path) for name, path in files.items()}


def score_diagnostics(diagnostic_outputs: dict[str, Path], answers: dict, inputs: dict) -> dict:
    configs: dict[str, Any] = {}
    per_group: dict[str, list[dict]] = {}
    for key, path in diagnostic_outputs.items():
        extract_doc = load_json(path)
        rows = []
        for group in extract_doc["groups"]:
            gid = group["group_id"]
            answer = answers["groups"][gid]
            diag = extraction_diagnostics(group["analysis"], answer)
            rows.append({
                "group_id": gid,
                "family_id": answer["family_id"],
                "group": answer["group"],
                "category": answer["category"],
                "stratum": answer["stratum"],
                "domain": answer["domain"],
                "spaced_compound": answer["spaced_compound"],
                **{k: diag[k] for k in (
                    "extraction_exact", "candidate_count", "matched_candidate_count",
                    "expected_mapping_count", "proposed_exact_count", "selected_exact_count",
                    "confirmed_proposed_count", "failure_reasons", "budget_exceeded",
                    "reconstruction_ok", "attribution_valid", "attribution_duplicates",
                    "attribution_missing", "attribution_out_of_range",
                )},
            })
        per_group[key] = rows

        def subset(group: str | None = None, category: str | None = None) -> list[dict]:
            out = rows
            if group is not None:
                out = [r for r in out if r["group"] == group]
            if category is not None:
                out = [r for r in out if r["category"] == category]
            return out

        reasons: dict[str, int] = {}
        for row in rows:
            for reason in row["failure_reasons"]:
                reasons[reason] = reasons.get(reason, 0) + 1
        protection_violations = 0
        for item in extract_doc.get("protection", []):
            decisions = item.get("analysis", {}).get("decisions", [])
            if any(d["kind"] == "candidate" for d in decisions):
                protection_violations += 1
        configs[key] = {
            "variant": extract_doc.get("variant"),
            "lexicon_condition": extract_doc.get("lexicon_condition"),
            "enforce_lexicon_confirmation": extract_doc.get("enforce_lexicon_confirmation"),
            "extraction": {
                "zh": rate_summary(subset(group="zh"), "extraction_exact"),
                "en": rate_summary(subset(group="en"), "extraction_exact"),
                "mixed": rate_summary(subset(group="mixed"), "extraction_exact"),
                "all": rate_summary(rows, "extraction_exact"),
                "failure_reasons": reasons,
                "boundary_recall": {
                    "proposed_exact": sum(r["proposed_exact_count"] for r in rows),
                    "selected_exact": sum(r["selected_exact_count"] for r in rows),
                    "confirmed_proposed": sum(r["confirmed_proposed_count"] for r in rows),
                    "expected_mappings": sum(r["expected_mapping_count"] for r in rows),
                },
                "candidate_precision": {
                    "matched": sum(r["matched_candidate_count"] for r in rows),
                    "total": sum(r["candidate_count"] for r in rows),
                },
            },
            "safety": {
                "protection_extraction_violations": protection_violations,
                "reconstruction_failures": sum(1 for r in rows if not r["reconstruction_ok"]),
                "attribution_invalid_groups": sum(1 for r in rows if not r["attribution_valid"]),
            },
        }
    return {"configs": configs, "per_group": per_group}


def execute_suite(suite: str, work_dir: Path) -> dict:
    work_dir.mkdir(parents=True, exist_ok=True)
    artifacts: dict[str, Any] = {}
    extraction_outputs, extract_log = run_extractions(suite, work_dir, diagnostic=False)
    diag_outputs, diag_log = run_extractions(suite, work_dir, diagnostic=True)
    replay_outputs, shared_outputs, common = run_replays(suite, work_dir, extraction_outputs)
    revoke_path = run_revoke(suite, work_dir)
    suggest_path = run_suggest(suite, work_dir)
    dict_hits_path = run_dict_hits(work_dir)
    answers = load_json(DATASET / f"answers_{suite}.json")
    inputs = load_json(DATASET / f"inputs_{suite}.json")
    protection_responses = load_json(common["protection"])
    revoke_doc = load_json(revoke_path)
    suggest_doc = load_json(suggest_path)
    dict_hits_doc = load_json(dict_hits_path)
    results = score_extraction_and_replay(
        suite,
        extraction_outputs,
        replay_outputs,
        shared_outputs,
        protection_responses,
        revoke_doc,
        suggest_doc,
        dict_hits_doc["hits"],
        answers,
        inputs,
    )
    results["diagnostic_no_confirm"] = score_diagnostics(diag_outputs, answers, inputs)
    results["dict_hit_details"] = {
        "words": dict_hits_doc["words"],
        "hit_count": dict_hits_doc["hit_count"],
        "command": dict_hits_doc["command"],
    }
    results["run_manifest"] = {
        "suite": suite,
        "generated_at": utc_now(),
        "binaries": verify_binaries(),
        "dataset_manifest_sha256": sha256_file(DATASET / "manifest.json"),
        "dataset_config_sha256": sha256_file(DATASET / "config.json"),
        "source_hashes": source_hashes(),
        "logs": {
            "extract": extract_log,
            "diagnostic_extract": diag_log,
        },
        "artifacts": {
            "extraction_dir": str((work_dir / suite / "main").relative_to(work_dir)),
            "shared_replay_dir": str((work_dir / suite / "main" / "shared_responses").relative_to(work_dir)),
            "diagnostic_dir": str((work_dir / suite / "diagnostic_no_confirm").relative_to(work_dir)),
            "protection_responses": str(common["protection"]),
            "revoke_responses": str(revoke_path),
            "suggest_responses": str(suggest_path),
            "dict_hits": str(dict_hits_path),
        },
        "group_rows": len(next(iter(results["per_group"].values()))),
        "config_keys": sorted(results["configs"]),
    }
    results["source_hashes"] = source_hashes()
    return results


def select_challenger(validation: dict, bench: dict, config: dict) -> dict:
    results = bench.get("results", {})
    candidates = []
    for base in CHALLENGER_CONFIGS:
        key = config_key(base, "K0")
        summary = validation["configs"][key]
        bench_key = f"analyze-{base}"
        if bench_key not in results:
            raise RuntimeError(f"benchmark missing config {bench_key}")
        p95 = float(results[bench_key]["p95_ms"])
        protection_total = summary["safety"]["protection_total_violations"]
        revoke_total = summary["safety"]["revoke_total_violations"]
        reconstruction_failures = summary["safety"]["reconstruction_failures"]
        attribution_invalid = summary["safety"]["attribution_invalid_groups"]
        eligible = protection_total == 0 and revoke_total == 0
        zh_extraction = summary["extraction"]["zh"]["family_mean_rate"]
        zh_cross = summary["positive"]["zh"]["raw_rate"]
        neg_false = summary["negative"]["false_edits"]
        candidates.append({
            "config": base,
            "validation_key": key,
            "eligible": eligible,
            "safety": {
                "protection_total_violations": protection_total,
                "revoke_total_violations": revoke_total,
                "reconstruction_failures": reconstruction_failures,
                "attribution_invalid_groups": attribution_invalid,
            },
            "zh_k0_extraction_family_mean_rate": zh_extraction,
            "zh_k0_extraction_family_mean_pct": round(100.0 * zh_extraction, 4),
            "zh_k0_cross_sentence_success_raw_rate": zh_cross,
            "zh_k0_cross_sentence_success_raw_pct": round(100.0 * zh_cross, 4),
            "validation_k0_negative_false_edits": neg_false,
            "p95_ms": p95,
        })
    eligible_candidates = [c for c in candidates if c["eligible"]]
    eligible_candidates.sort(key=lambda c: (
        -c["zh_k0_extraction_family_mean_rate"],
        -c["zh_k0_cross_sentence_success_raw_rate"],
        c["validation_k0_negative_false_edits"],
        c["p95_ms"],
        c["config"],
    ))
    for rank, candidate in enumerate(eligible_candidates, 1):
        candidate["rank"] = rank
    challenger = eligible_candidates[0]["config"] if eligible_candidates else None
    bootstrap_config = config.get("bootstrap", {})
    validation_bootstrap = None
    exploratory_round = None
    if challenger is not None:
        ch_rows = validation["per_group"][config_key(challenger, "K0")]
        c_rows = validation["per_group"]["C-K0"]
        validation_bootstrap = {
            "metric": "zh_k0_extraction_exact (stratified by 5 strata, validation families per stratum)",
            "extraction": paired_bootstrap(
                ch_rows, c_rows, "extraction_exact",
                category_group="zh", stratified=True,
                resamples=int(bootstrap_config.get("resamples", 10000)),
                seed=int(bootstrap_config.get("seed", 2026122102)),
                families_per_stratum=int(bootstrap_config.get("zh_strata_families_per_resample", 30)),
            ),
            "positive_success": paired_bootstrap(
                ch_rows, c_rows, "positive_success",
                category_group="zh", stratified=True,
                resamples=int(bootstrap_config.get("resamples", 10000)),
                seed=int(bootstrap_config.get("seed", 2026122102)) + 1,
                families_per_stratum=int(bootstrap_config.get("zh_strata_families_per_resample", 30)),
            ),
        }
        threshold = float(bootstrap_config.get("exploratory_if_validation_ci_width_gt_pp", 4.0))
        exploratory_round = validation_bootstrap["extraction"]["ci_width_pp"] > threshold
    return {
        "version": 1,
        "selection_rule": config.get("selection"),
        "candidates": candidates,
        "challenger": challenger,
        "challenger_key_k0": config_key(challenger, "K0") if challenger else None,
        "validation_bootstrap": validation_bootstrap,
        "exploratory_round": exploratory_round,
        "exploratory_threshold_pp": config.get("bootstrap", {}).get("exploratory_if_validation_ci_width_gt_pp"),
    }


def linear_paired_summary(
    challenger_rows: list[dict],
    baseline_rows: list[dict],
    field: str,
    group_filter: str | None,
) -> dict:
    if group_filter is not None:
        challenger_rows = [r for r in challenger_rows if r["group"] == group_filter]
        baseline_rows = [r for r in baseline_rows if r["group"] == group_filter]
    ch = family_rates(challenger_rows, field)
    c = family_rates(baseline_rows, field)
    common = sorted(set(ch) & set(c))
    observed = (sum(ch[f] for f in common) / len(common) - sum(c[f] for f in common) / len(common)) * 100.0 if common else 0.0
    return {
        "families": len(common),
        "observed_diff_pp": round(observed, 4),
        "wins": sum(1 for f in common if ch[f] > c[f]),
        "ties": sum(1 for f in common if ch[f] == c[f]),
        "losses": sum(1 for f in common if ch[f] < c[f]),
    }


def decide_test_outcome(test_results: dict, frozen: dict, config: dict) -> dict:
    challenger = frozen.get("challenger")
    if not challenger:
        return {"outcome": "no_challenger", "reason": "validation selection produced no eligible challenger"}
    ch_key = config_key(challenger, "K0")
    base_key = "C-K0"
    ch_summary = test_results["configs"][ch_key]
    c_summary = test_results["configs"][base_key]
    bootstrap_cfg = config.get("bootstrap", {})
    resamples = int(bootstrap_cfg.get("resamples", 10000))
    seed = int(bootstrap_cfg.get("seed", 2026122102))
    zh_families = int(bootstrap_cfg.get("zh_strata_families_per_resample", 30))
    zh_extraction = paired_bootstrap(
        test_results["per_group"][ch_key],
        test_results["per_group"][base_key],
        "extraction_exact",
        category_group="zh",
        stratified=True,
        resamples=resamples,
        seed=seed,
        families_per_stratum=zh_families,
    )
    zh_positive = paired_bootstrap(
        test_results["per_group"][ch_key],
        test_results["per_group"][base_key],
        "positive_success",
        category_group="zh",
        stratified=True,
        resamples=resamples,
        seed=seed + 1,
        families_per_stratum=zh_families,
    )
    en_extraction = paired_bootstrap(
        test_results["per_group"][ch_key],
        test_results["per_group"][base_key],
        "extraction_exact",
        category_group="en",
        stratified=False,
        resamples=resamples,
        seed=seed + 2,
    )
    mixed_extraction = paired_bootstrap(
        test_results["per_group"][ch_key],
        test_results["per_group"][base_key],
        "extraction_exact",
        category_group="mixed",
        stratified=False,
        resamples=resamples,
        seed=seed + 3,
    )
    # Exploratory paired point comparisons for every other configuration.
    exploratory = {}
    for base in CHALLENGER_CONFIGS:
        if base == challenger:
            continue
        key = config_key(base, "K0")
        if key not in test_results["per_group"]:
            continue
        exploratory[base] = {
            "zh_extraction": linear_paired_summary(
                test_results["per_group"][key], test_results["per_group"][base_key],
                "extraction_exact", "zh",
            ),
            "zh_positive_success": linear_paired_summary(
                test_results["per_group"][key], test_results["per_group"][base_key],
                "positive_success", "zh",
            ),
            "en_extraction": linear_paired_summary(
                test_results["per_group"][key], test_results["per_group"][base_key],
                "extraction_exact", "en",
            ),
            "mixed_extraction": linear_paired_summary(
                test_results["per_group"][key], test_results["per_group"][base_key],
                "extraction_exact", "mixed",
            ),
            "negative_false_edits": test_results["configs"][key]["negative"]["false_edits"],
        }
    rules = config.get("decision_rules", {})
    pilot = rules.get("pilot_support", {})
    diff_pp = zh_extraction["observed_diff_pp"]
    ci_low = zh_extraction["ci_low_pp"]
    ci_high = zh_extraction["ci_high_pp"]
    zh_cross_diff_pp = (
        ch_summary["positive"]["zh"]["raw_rate"] - c_summary["positive"]["zh"]["raw_rate"]
    ) * 100.0
    en_diff_pp = (
        ch_summary["extraction"]["en"]["family_mean_rate"]
        - c_summary["extraction"]["en"]["family_mean_rate"]
    ) * 100.0
    mixed_diff_pp = (
        ch_summary["extraction"]["mixed"]["family_mean_rate"]
        - c_summary["extraction"]["mixed"]["family_mean_rate"]
    ) * 100.0
    neg_ch = ch_summary["negative"]
    neg_c = c_summary["negative"]
    neg_increase = neg_ch["false_edits"] - neg_c["false_edits"]
    neg_group_increases = {
        group: neg_ch["by_group"][group]["false_edits"] - neg_c["by_group"][group]["false_edits"]
        for group in ("zh", "en", "mixed")
    }
    safety = ch_summary["safety"]
    safety_violations = (
        safety["protection_total_violations"]
        + safety["revoke_total_violations"]
        + safety["reconstruction_failures"]
        + safety["attribution_invalid_groups"]
        + safety["attribution_duplicates_total"]
        + safety["attribution_missing_total"]
        + safety["attribution_out_of_range_total"]
    )
    thresholds = {
        "main_diff_pp_min": float(pilot.get("zh_k0_main_extraction_diff_pp_min", 2.0)),
        "main_ci_lower_gt": float(pilot.get("zh_k0_main_extraction_ci_lower_gt", 0.0)),
        "zh_cross_sentence_drop_pp_max": float(pilot.get("zh_k0_cross_sentence_success_drop_pp_max", 1.0)),
        "en_extraction_drop_pp_max": float(pilot.get("en_k0_extraction_drop_pp_max", 1.0)),
        "mixed_extraction_drop_pp_max": float(pilot.get("mixed_k0_extraction_drop_pp_max", 1.0)),
        "negative_false_edits_increase_max": int(pilot.get("negative_false_edits_increase_max", 0)),
        "safety_violations_max": int(pilot.get("safety_and_reconstruction_violations_max", 0)),
    }
    checks = {
        "main_diff_meets_min": diff_pp >= thresholds["main_diff_pp_min"],
        "main_ci_lower_above_threshold": ci_low > thresholds["main_ci_lower_gt"],
        "zh_cross_sentence_drop_within_limit": zh_cross_diff_pp >= -thresholds["zh_cross_sentence_drop_pp_max"],
        "en_extraction_drop_within_limit": en_diff_pp >= -thresholds["en_extraction_drop_pp_max"],
        "mixed_extraction_drop_within_limit": mixed_diff_pp >= -thresholds["mixed_extraction_drop_pp_max"],
        "negative_false_edits_no_increase": neg_increase <= thresholds["negative_false_edits_increase_max"],
        "negative_false_edits_no_increase_by_group": all(
            increase <= thresholds["negative_false_edits_increase_max"]
            for increase in neg_group_increases.values()
        ),
        "safety_violations_zero": safety_violations <= thresholds["safety_violations_max"],
        "main_ci_upper_below_min": ci_high < thresholds["main_diff_pp_min"],
    }
    degradation_or_safety = (
        not checks["zh_cross_sentence_drop_within_limit"]
        or not checks["en_extraction_drop_within_limit"]
        or not checks["mixed_extraction_drop_within_limit"]
        or not checks["negative_false_edits_no_increase"]
        or not checks["negative_false_edits_no_increase_by_group"]
        or not checks["safety_violations_zero"]
    )
    if degradation_or_safety:
        outcome = "no_advance"
        reason = "safety or degradation limit triggered"
    elif checks["main_ci_upper_below_min"]:
        outcome = "no_advance"
        reason = "main difference 95% CI upper bound below 2 pp"
    elif all(
        checks[name]
        for name in (
            "main_diff_meets_min",
            "main_ci_lower_above_threshold",
            "zh_cross_sentence_drop_within_limit",
            "en_extraction_drop_within_limit",
            "mixed_extraction_drop_within_limit",
            "negative_false_edits_no_increase",
            "negative_false_edits_no_increase_by_group",
            "safety_violations_zero",
        )
    ):
        outcome = "pilot_support"
        reason = "all pre-agreed pilot criteria met; only an optional isolated pilot may be discussed"
    else:
        outcome = "insufficient"
        reason = "main difference CI permits no gain and meaningful gain, or gain is limited to known lexicon/few families/diagnostic configurations"
    performance = frozen.get("performance_precheck", {})
    performance_gate = {
        "verified": bool(performance.get("verified", False)),
        "within_budget": bool(performance.get("within_budget", False)),
        "default_rollout_allowed": bool(
            performance.get("verified", False) and performance.get("within_budget", False)
        ),
    }
    return {
        "version": 1,
        "challenger": challenger,
        "challenger_key_k0": ch_key,
        "baseline_key_k0": base_key,
        "metrics": {
            "zh_k0_extraction_diff_pp": diff_pp,
            "zh_k0_extraction_ci_low_pp": ci_low,
            "zh_k0_extraction_ci_high_pp": ci_high,
            "zh_k0_cross_sentence_diff_pp": round(zh_cross_diff_pp, 4),
            "en_k0_extraction_diff_pp": round(en_diff_pp, 4),
            "mixed_k0_extraction_diff_pp": round(mixed_diff_pp, 4),
            "negative_false_edits_challenger": neg_ch["false_edits"],
            "negative_false_edits_c": neg_c["false_edits"],
            "negative_false_edits_increase": neg_increase,
            "negative_false_edits_increase_by_group": neg_group_increases,
            "safety_violations_total": safety_violations,
        },
        "thresholds": thresholds,
        "checks": checks,
        "outcome": outcome,
        "reason": reason,
        "exploratory_round": bool(frozen.get("exploratory_round")),
        "performance_gate": performance_gate,
        "bootstraps": {
            "zh_extraction": zh_extraction,
            "zh_positive_success": zh_positive,
            "en_extraction": en_extraction,
            "mixed_extraction": mixed_extraction,
        },
        "exploratory_comparisons": exploratory,
    }


def cmd_run_validation(args: argparse.Namespace) -> int:
    work_dir = Path(args.work_dir)
    results = execute_suite("validation", work_dir)
    out = Path(args.out)
    write_results(out, results)
    print(json.dumps({
        "ok": True,
        "suite": "validation",
        "out": str(out),
        "configs": len(results["configs"]),
        "safety": {
            "revoke_wrong_pause": results["revoke"]["wrong_pause"],
            "reverse_learning": results["revoke"]["reverse_learning"],
        },
    }, ensure_ascii=False, indent=2))
    return 0


def cmd_freeze(args: argparse.Namespace) -> int:
    validation_path = Path(args.validation_file)
    bench_path = Path(args.bench_file)
    validation = load_json(validation_path)
    bench = load_json(bench_path)
    config = load_json(DATASET / "config.json")
    selection = select_challenger(validation, bench, config)
    hashes = source_hashes()
    frozen = {
        "version": 1,
        "kind": "jieba-reeval-frozen-challenger",
        "frozen_at": utc_now(),
        "round_id": 1,
        "dataset_manifest_sha256": sha256_file(DATASET / "manifest.json"),
        "dataset_config_sha256": sha256_file(DATASET / "config.json"),
        "validation_results_sha256": sha256_file(validation_path),
        "bench_file": str(bench_path),
        "bench_file_sha256": sha256_file(bench_path),
        "source_hashes": hashes,
        "challenger": selection["challenger"],
        "challenger_key_k0": selection["challenger_key_k0"],
        "selection": selection,
        "validation_bootstrap": selection["validation_bootstrap"],
        "exploratory_round": selection["exploratory_round"],
        "performance_precheck": {
            "verified": bool(args.performance_verified),
            "within_budget": bool(args.performance_within_budget),
            "note": "See benchmark raw JSON; correctness/perf gate is evaluated separately from data outcomes.",
        },
        "frozen_files": {
            "validation_results": str(validation_path),
            "bench_file": str(bench_path),
        },
    }
    out = Path(args.out)
    write_json(out, frozen)
    print(json.dumps({
        "ok": True,
        "out": str(out),
        "challenger": frozen["challenger"],
        "exploratory_round": frozen["exploratory_round"],
        "validation_bootstrap": selection["validation_bootstrap"],
    }, ensure_ascii=False, indent=2))
    return 0


def cmd_run_test(args: argparse.Namespace) -> int:
    frozen_path = Path(args.frozen)
    if not frozen_path.exists():
        raise RuntimeError(f"missing frozen challenger file: {frozen_path}")
    frozen = load_json(frozen_path)
    current_hashes = source_hashes()
    if frozen.get("source_hashes") != current_hashes:
        raise RuntimeError(
            "source hashes changed since freeze; any change requires a new round"
        )
    if sha256_file(DATASET / "manifest.json") != frozen.get("dataset_manifest_sha256"):
        raise RuntimeError("dataset manifest hash changed since freeze")
    if sha256_file(DATASET / "config.json") != frozen.get("dataset_config_sha256"):
        raise RuntimeError("dataset config hash changed since freeze")
    if not frozen.get("challenger"):
        raise RuntimeError("frozen selection has no eligible challenger; stop recommendation")
    round_id = args.round_id
    record_path = REPORT_DIR / f"test_round_{round_id}.json"
    if record_path.exists():
        raise RuntimeError(
            f"test round {round_id} already recorded; a new evaluation requires a new round id"
        )
    record = {
        "version": 1,
        "round_id": round_id,
        "status": "running",
        "started_at": utc_now(),
        "frozen_sha256": sha256_file(frozen_path),
        "source_hashes": current_hashes,
    }
    write_json(record_path, record)
    work_dir = Path(args.work_dir)
    try:
        results = execute_suite("test", work_dir)
        config = load_json(DATASET / "config.json")
        decision = decide_test_outcome(results, frozen, config)
        results["frozen"] = {
            "challenger": frozen.get("challenger"),
            "challenger_key_k0": frozen.get("challenger_key_k0"),
            "frozen_at": frozen.get("frozen_at"),
            "frozen_sha256": sha256_file(frozen_path),
            "exploratory_round": frozen.get("exploratory_round"),
            "validation_bootstrap": frozen.get("validation_bootstrap"),
        }
        results["decision"] = decision
        out = Path(args.out)
        write_results(out, results)
        record.update({
            "status": "completed",
            "finished_at": utc_now(),
            "test_results": str(out),
            "test_results_sha256": sha256_file(out),
            "challenger": frozen.get("challenger"),
            "outcome": decision["outcome"],
            "reason": decision["reason"],
            "commands": results.get("run_manifest", {}).get("logs", {}),
        })
        write_json(record_path, record)
        print(json.dumps({
            "ok": True,
            "suite": "test",
            "round_id": round_id,
            "out": str(out),
            "challenger": frozen.get("challenger"),
            "outcome": decision["outcome"],
            "reason": decision["reason"],
            "metrics": decision["metrics"],
        }, ensure_ascii=False, indent=2))
        return 0
    except Exception as exc:
        record.update({
            "status": "failed",
            "finished_at": utc_now(),
            "error": repr(exc),
        })
        write_json(record_path, record)
        raise


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_val = sub.add_parser("run-validation", help="run and score the validation split")
    p_val.add_argument("--work-dir", default="/tmp/jieba-reeval-work")
    p_val.add_argument("--out", default=str(REPORT_DIR / "validation_results.json.gz"))
    p_val.set_defaults(func=cmd_run_validation)

    p_freeze = sub.add_parser("freeze", help="select and freeze the challenger using validation + benchmark")
    p_freeze.add_argument("--validation-file", default=str(REPORT_DIR / "validation_results.json.gz"))
    p_freeze.add_argument("--bench-file", required=True)
    p_freeze.add_argument("--out", default=str(REPORT_DIR / "frozen.json"))
    p_freeze.add_argument("--performance-verified", action="store_true")
    p_freeze.add_argument("--performance-within-budget", action="store_true")
    p_freeze.set_defaults(func=cmd_freeze)

    p_test = sub.add_parser("run-test", help="run the one-shot sealed test split")
    p_test.add_argument("--work-dir", default="/tmp/jieba-reeval-work")
    p_test.add_argument("--frozen", default=str(REPORT_DIR / "frozen.json"))
    p_test.add_argument("--out", default=str(REPORT_DIR / "test_results.json.gz"))
    p_test.add_argument("--round-id", default="1")
    p_test.set_defaults(func=cmd_run_test)

    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
