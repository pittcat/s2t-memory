#!/usr/bin/env python3
"""Replay synthetic experience dataset through real s2t-memory CLI processes.

Each case uses an isolated temporary HOME and database. Old baseline binaries
receive only legacy request fields; new binaries receive experience fields
according to --stage. Never touches a real user data directory.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from generate_experience import (  # noqa: E402
    CATEGORY_TOTALS,
    DEFAULT_SEED,
    SPLIT_NAMES,
    DatasetError,
    validate_dataset,
)

FIXED_NOW = "2026-12-21T02:00:00Z"
BASELINE_UNSUPPORTED_OPS = {
    "preview", "refresh", "pin", "forget", "project_import", "project_enable",
    "project_disable", "project_rollback", "project_save", "project_unreject",
    "project_allow_export", "reject_suggestion", "export_hotwords", "translit",
    "format", "set_policy",
}
OLD_SUPPORTED_OPS = {"correct", "learn", "learn_revert", "learn_fail", "delete_file"}


class ReplayError(RuntimeError):
    pass


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def byte_slice(text: str, start: int, end: int) -> str:
    try:
        raw = text.encode("utf-8")
        if start < 0 or end < start or end > len(raw):
            raise ValueError
        return raw[start:end].decode("utf-8")
    except Exception as exc:
        raise ValueError(f"invalid byte range [{start},{end})") from exc


def utf8_boundaries(text: str) -> set[int]:
    out = {0}
    off = 0
    for ch in text:
        off += len(ch.encode("utf-8"))
        out.add(off)
    return out


def run_cli(
    bin_path: str,
    data_dir: Path,
    args: list[str],
    stdin_obj: object | None,
    env: dict[str, str],
    timeout: float = 30.0,
) -> tuple[int, dict | None, str]:
    cmd = [bin_path, "--data-dir", str(data_dir)] + args
    payload = None
    if stdin_obj is not None:
        payload = json.dumps(stdin_obj, ensure_ascii=False)
    try:
        proc = subprocess.run(
            cmd,
            input=payload,
            text=True,
            capture_output=True,
            env=env,
            timeout=timeout,
        )
    except subprocess.TimeoutExpired as exc:
        raise ReplayError("cli_timeout") from exc
    out = None
    if proc.stdout.strip():
        try:
            out = json.loads(proc.stdout)
        except json.JSONDecodeError:
            out = None
    return proc.returncode, out, proc.stderr.strip()


def require_ok(bin_path: str, data_dir: Path, args: list[str], stdin_obj: object | None, env: dict[str, str], ctx: str) -> dict:
    code, out, err = run_cli(bin_path, data_dir, args, stdin_obj, env)
    if code != 0 or not isinstance(out, dict):
        raise ReplayError(f"{ctx}: cli failed exit={code} err={err[:120]} out_type={type(out).__name__}")
    return out


def expect_error(bin_path: str, data_dir: Path, args: list[str], stdin_obj: object | None, env: dict[str, str], ctx: str) -> str:
    code, out, err = run_cli(bin_path, data_dir, args, stdin_obj, env)
    if code != 2 or not isinstance(out, dict) or "error" not in out:
        raise ReplayError(f"{ctx}: expected protocol error exit=2 got exit={code}")
    return out["error"].get("code", "")


def make_env(home: Path, now: str = FIXED_NOW, generation: str = "g-exp-replay") -> dict[str, str]:
    env = dict(os.environ)
    env["HOME"] = str(home)
    env["S2T_MEMORY_NOW"] = now
    env["S2T_MEMORY_GENERATION"] = generation
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_RESOURCES_DIR", None)
    env.pop("S2T_MEMORY_FORMAT_ENGINE", None)
    return env


def is_p1_case(case: dict) -> bool:
    if case.get("category") in ("cross_lang", "project_isolation"):
        return True
    for step in case.get("steps", []):
        if "session_terms" in step or "document_terms" in step or "project_id" in step:
            return True
        if step.get("op") in ("preview", "refresh", "pin", "forget", "project_import", "project_enable", "project_disable", "project_rollback", "project_save", "project_unreject", "project_allow_export", "translit"):
            return True
    return False


def baseline_supported(case: dict) -> bool:
    setup = case.get("setup", {})
    if setup.get("projects") or setup.get("translit_targets") or setup.get("fixture"):
        return False
    for step in case.get("steps", []):
        if step.get("op") in BASELINE_UNSUPPORTED_OPS:
            return False
        if step.get("op") not in OLD_SUPPORTED_OPS:
            return False
    return True


def setup_environment(
    bin_path: str,
    case: dict,
    version: str,
    temp_root: Path,
    resources_dir: Path,
    is_baseline: bool,
) -> dict:
    home = temp_root / f"home-{version}"
    home.mkdir(parents=True, exist_ok=True)
    data_dir = temp_root / f"data-{version}"
    env = make_env(home)
    init = require_ok(bin_path, data_dir, ["memory", "init"], None, env, f"{case['id']} init")
    generation = init["db_generation"]
    state = {
        "env": env,
        "data_dir": data_dir,
        "generation": generation,
        "project_revisions": {},
        "rules_installed": [],
        "fixture_root": None,
        "last_correct": None,
        "cache_by_module": {},
        "state_by_module": {},
        "resources_dir": resources_dir,
        "bin": bin_path,
        "is_baseline": is_baseline,
    }
    setup = case.get("setup", {})
    if setup.get("policy"):
        mode = setup["policy"]
        args = ["memory", "policy", "--mode", mode]
        if mode == "auto":
            args += ["--confirm-version", "dynamic-v2"]
        require_ok(bin_path, data_dir, args, None, env, f"{case['id']} policy")
    # fixture files are materialized even for baseline so paths exist if needed
    if setup.get("fixture"):
        root = temp_root / f"fixture-{version}"
        files = setup["fixture"].get("files", {})
        for rel, content in sorted(files.items()):
            target = root / rel
            # synthetic fixture paths are validated during generation; still reject traversal
            if ".." in Path(rel).parts or Path(rel).is_absolute():
                raise ReplayError("invalid fixture path")
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content, encoding="utf-8")
        state["fixture_root"] = root
    # rules setup
    for idx, rule in enumerate(setup.get("rules", []) or []):
        source = rule["source"]
        target = rule["target"]
        st = rule.get("state", "active")
        if st in ("active", "pending"):
            out = require_ok(
                bin_path,
                data_dir,
                ["memory", "add", "--source", source, "--target", target, "--state", st],
                None,
                env,
                f"{case['id']} add-rule-{idx}",
            )
            state["rules_installed"].append(out["rule"])
        elif st == "rejected":
            if is_baseline:
                out = require_ok(
                    bin_path,
                    data_dir,
                    ["memory", "add", "--source", source, "--target", target, "--state", "pending"],
                    None,
                    env,
                    f"{case['id']} add-rejected-{idx}",
                )
                require_ok(
                    bin_path,
                    data_dir,
                    ["memory", "reject", out["rule"]["id"]],
                    None,
                    env,
                    f"{case['id']} reject-{idx}",
                )
            else:
                require_ok(
                    bin_path,
                    data_dir,
                    ["memory", "reject-suggestion"],
                    {
                        "v": 1,
                        "db_generation": generation,
                        "source": source,
                        "target": target,
                        "scope": "personal",
                        "related_rules": [],
                    },
                    env,
                    f"{case['id']} reject-suggestion-{idx}",
                )
        elif st == "disabled":
            out = require_ok(
                bin_path,
                data_dir,
                ["memory", "add", "--source", source, "--target", target, "--state", "active"],
                None,
                env,
                f"{case['id']} add-disabled-{idx}",
            )
            require_ok(
                bin_path,
                data_dir,
                ["memory", "disable", out["rule"]["id"]],
                None,
                env,
                f"{case['id']} disable-{idx}",
            )
        elif st == "paused":
            out = require_ok(
                bin_path,
                data_dir,
                ["memory", "add", "--source", source, "--target", target, "--state", "active"],
                None,
                env,
                f"{case['id']} add-paused-{idx}",
            )
            original = f"用{source}打开"
            corrected = require_ok(
                bin_path,
                data_dir,
                ["correct"],
                {"v": 1, "mode": "off", "text": original},
                env,
                f"{case['id']} pause-correct-{idx}",
            )
            should = f"用{target}打开"
            applied = [{
                "occurrence_id": f"setup-pause-{idx}",
                "rule_id": out["rule"]["id"],
                "revision": out["rule"]["revision"],
                "from": source,
                "to": target,
                "source_bytes": [len(original[: original.find(source)].encode("utf-8")), len(original[: original.find(source) + len(source)].encode("utf-8"))],
                "display_bytes": [len(should[: should.find(target)].encode("utf-8")), len(should[: should.find(target) + len(target)].encode("utf-8"))],
            }]
            require_ok(
                bin_path,
                data_dir,
                ["learn"],
                {
                    "v": 1,
                    "mode": "off",
                    "event_id": f"{case['id']}-setup-pause-{idx}",
                    "created_at": FIXED_NOW,
                    "utterance_id": f"{case['id']}-setup-pause-{idx}",
                    "db_generation": generation,
                    "segments": [{
                        "stage": "asr",
                        "before": should,
                        "after": original,
                        "applied": applied,
                    }],
                },
                env,
                f"{case['id']} pause-learn-{idx}",
            )
        else:
            raise ReplayError(f"unknown setup rule state {st}")
    # projects setup
    for pid, pack in (setup.get("projects") or {}).items():
        if is_baseline:
            raise ReplayError("baseline projects unsupported")
        req = {
            "v": 1,
            "db_generation": generation,
            "project_id": pid,
            "project_revision": 0,
            "pack": {
                "format_version": 1,
                "pack_id": pack.get("pack_id", "core"),
                "version": pack.get("version", 1),
                "license": pack.get("license", "MIT"),
                "source": pack.get("source", "synthetic:fixture"),
                "terms": pack.get("terms", []),
            },
        }
        if pack.get("files"):
            req["pack"]["files"] = pack["files"]
        out = require_ok(bin_path, data_dir, ["memory", "project", "import"], req, env, f"{case['id']} setup-project {pid}")
        state["project_revisions"][pid] = out["revision"]
    return state


def current_project_revision(state: dict, pid: str, step: dict) -> int:
    if "project_revision" in step:
        return int(step["project_revision"])
    return int(state["project_revisions"].get(pid, 0))


SWITCHES = ("context_v2", "aliases_v2", "technical", "learning_guard",
            "project_enabled", "document_enabled", "session_enabled")


def variant_enabled(variant: str, switch: str) -> bool:
    return variant == "all" or variant == switch


def build_experience(step: dict, stage: str, is_baseline: bool, variant: str = "all") -> dict:
    if is_baseline:
        return {}
    exp = {name: variant == "all" or variant == name for name in SWITCHES}
    if variant == "all" and step.get("learning_guard") is not None:
        exp["learning_guard"] = bool(step["learning_guard"])
    if variant == "all" and step.get("guard") is not None:
        exp["learning_guard"] = bool(step["guard"])
    if stage == "all":
        if step.get("project_id") is not None:
            exp["project_id"] = step["project_id"]
        if step.get("document_terms") is not None:
            exp["document_terms"] = step["document_terms"]
        if step.get("session_terms") is not None:
            exp["session_terms"] = step["session_terms"]
    return exp


def correct_cmd_args(bin_path: str, step: dict, cfg: dict, is_baseline: bool, category: str) -> list[str]:
    args = ["correct"]
    enhance = cfg["enhance"]
    if enhance:
        args += ["--enhance", enhance]
    # resources override for generated technical dictionary cases only
    if category in ("technical_abbrev", "numeric_model") or step.get("use_resources"):
        args = ["--resources-dir", str(cfg["resources_dir"])] + args
    return args


def validate_suggestion_shape(text: str, suggestions: list) -> list[str]:
    errors = []
    if len(suggestions) > 3:
        errors.append("too_many_suggestions")
    boundaries = utf8_boundaries(text)
    prev_end = -1
    prev_start = -1
    for item in suggestions:
        try:
            start = int(item["start"])
            end = int(item["end"])
        except Exception:
            errors.append("bad_suggestion_fields")
            continue
        if start not in boundaries or end not in boundaries or start > end:
            errors.append("suggestion_not_grapheme_boundary")
            continue
        try:
            source = byte_slice(text, start, end)
        except ValueError:
            errors.append("suggestion_range_invalid")
            continue
        if item.get("source") != source:
            errors.append("suggestion_source_mismatch")
        if prev_start >= 0 and start < prev_end:
            errors.append("suggestion_overlap")
        if start < prev_start:
            errors.append("suggestion_unsorted")
        prev_start, prev_end = start, end
    return errors


def match_suggestions(text: str, gold: list, actual: list) -> dict:
    gold_keys = [(int(g["start"]), int(g["end"]), g["target"]) for g in gold]
    actual_keys = []
    for item in actual:
        try:
            actual_keys.append((int(item["start"]), int(item["end"]), item["target"]))
        except Exception:
            actual_keys.append((-1, -1, ""))
    gold_remaining = list(gold_keys)
    matched = [False] * len(gold_keys)
    tp = 0
    fp = 0
    used_actual = [False] * len(actual_keys)
    for j, key in enumerate(actual_keys):
        if key in gold_remaining:
            idx = gold_remaining.index(key)
            gold_pos = gold_keys.index(key)  # unique expectation assumed
            # mark by position safely
            tp += 1
            used_actual[j] = True
            # count duplicate occurrences via removing first match
            gold_remaining.remove(key)
            # mark corresponding flag
            for k, flag in enumerate(matched):
                if not flag and gold_keys[k] == key:
                    matched[k] = True
                    break
        else:
            fp += 1
    fn = len(gold_keys) - tp
    return {
        "tp": tp,
        "fp": fp,
        "fn": fn,
        "matched_flags": matched,
        "actual_count": len(actual_keys),
        "gold_count": len(gold_keys),
    }


def case_rejected_targets(case: dict, step_index: int | None = None) -> set[str]:
    targets: set[str] = set()
    for rule in (case.get("setup", {}).get("rules") or []):
        if rule.get("state") == "rejected" and rule.get("target"):
            targets.add(rule["target"])
    for idx, step in enumerate(case.get("steps", []) or []):
        if step_index is not None and idx >= step_index:
            break
        if step.get("op") == "reject_suggestion" and step.get("target"):
            targets.add(step["target"])
    return targets


def case_project_targets(case: dict, step_index: int | None = None) -> dict[str, set[str]]:
    by_project: dict[str, set[str]] = {}

    def add(project_id: str | None, term: dict) -> None:
        if project_id and term.get("target"):
            by_project.setdefault(project_id, set()).add(term["target"])

    for pid, pack in (case.get("setup", {}).get("projects") or {}).items():
        for term in (pack.get("terms") or []):
            add(pid, term)
    for idx, step in enumerate(case.get("steps", []) or []):
        if step_index is not None and idx >= step_index:
            break
        if step.get("op") in ("project_import", "project_save"):
            pid = step.get("project_id")
            for term in (step.get("terms") or []):
                add(pid, term)
            if step.get("target"):
                add(pid, {"target": step["target"]})
    return by_project


def check_correct_expectation(
    step: dict, expect: dict, out: dict, base: dict, case: dict, step_index: int | None = None
) -> dict:
    text = step["text"]
    record = {
        "op": "correct",
        "structural_errors": [],
        "text_ok": True,
        "applied_ok": True,
        "suggestions_match": None,
        "tp": 0, "fp": 0, "fn": 0,
        "matched_flags": [],
        "gold_count": 0,
        "actual_count": 0,
        "suggestions": [],
        "rejected_bypass": False,
        "cross_project": False,
        "protected_overlap": False,
    }
    suggestions = out.get("suggestions", [])
    if not isinstance(suggestions, list):
        record["structural_errors"].append("suggestions_not_list")
        suggestions = []
    record["structural_errors"].extend(validate_suggestion_shape(text, suggestions))
    gold = expect.get("suggestions", []) or []
    match = match_suggestions(text, gold, suggestions)
    record.update({
        "suggestions_match": match["tp"] == len(gold) and match["fp"] == 0,
        "tp": match["tp"], "fp": match["fp"], "fn": match["fn"],
        "matched_flags": match["matched_flags"],
        "gold_count": len(gold),
        "actual_count": match["actual_count"],
        "suggestions": suggestions,
    })
    expected_text = expect.get("expected_text")
    if expected_text is not None and out.get("text") != expected_text:
        record["text_ok"] = False
        record["structural_errors"].append("expected_text_mismatch")
    # applied pairs
    expected_applied = expect.get("applied_pairs", []) or []
    actual_applied = out.get("applied", []) or []
    record["auto_text_change_without_applied"] = out.get("text") != text and not actual_applied
    actual_pairs = []
    for app in actual_applied:
        if not isinstance(app, dict):
            record["applied_ok"] = False
            record["structural_errors"].append("applied_not_object")
            continue
        actual_pairs.append([app.get("from"), app.get("to")])
        # applied ranges must match original source slice and display mapping
        try:
            sb = app.get("source_bytes")
            if isinstance(sb, list) and len(sb) == 2:
                if byte_slice(text, int(sb[0]), int(sb[1])) != app.get("from"):
                    record["applied_ok"] = False
                    record["structural_errors"].append("applied_source_bytes_mismatch")
        except Exception:
            record["applied_ok"] = False
            record["structural_errors"].append("applied_source_range_invalid")
    if sorted(actual_pairs) != sorted([list(p) for p in expected_applied]):
        record["applied_ok"] = False
        record["structural_errors"].append("applied_pairs_mismatch")
    if step.get("observe") and actual_applied:
        record["applied_ok"] = False
        record["structural_errors"].append("observe_applied_not_empty")
    if step.get("observe") and out.get("text") != text:
        record["text_ok"] = False
        record["structural_errors"].append("observe_text_changed")
    # protected suggestion safety
    protected_spans = expect.get("protected_spans", []) or []
    for item in suggestions:
        try:
            s, e = int(item["start"]), int(item["end"])
        except Exception:
            continue
        for ps, pe in protected_spans:
            if s < pe and ps < e:
                record["protected_overlap"] = True
                record["structural_errors"].append("suggestion_overlaps_protected")
    # rejected-pair bypass: any suggestion targeting a rejected pair is a violation
    rejected_targets = case_rejected_targets(case, step_index)
    suggestion_targets = [item.get("target") for item in suggestions if isinstance(item, dict)]
    record["rejected_bypass"] = any(t in rejected_targets for t in suggestion_targets)
    # cross-project leak: on project isolation cases, targets from other projects or
    # from any project when no project_id is supplied must never be suggested
    if case.get("category") == "project_isolation":
        project_targets = case_project_targets(case, step_index)
        all_project_targets = set().union(*project_targets.values()) if project_targets else set()
        pid = step.get("project_id")
        allowed = project_targets.get(pid, set()) if pid else set()
        record["cross_project"] = any(
            t in all_project_targets and t not in allowed for t in suggestion_targets
        )
    return record


def step_correct(bin_path: str, state: dict, step: dict, cfg: dict, stage: str, case: dict) -> dict:
    env = state["env"]
    is_baseline = state["is_baseline"]
    req = {
        "v": 1,
        "mode": step.get("mode", "suggest"),
        "text": step["text"],
        "observe": bool(step.get("observe", False)),
    }
    exp = build_experience(step, stage, is_baseline, state["variant"])
    exp.pop("learning_guard", None)
    if exp:
        req["experience"] = exp
    args = correct_cmd_args(bin_path, step, cfg, is_baseline, case["category"])
    out = require_ok(bin_path, state["data_dir"], args, req, env, f"{case['id']} correct")
    state["last_correct"] = {"output": out, "step": step}
    return out


def learn_request(
    case_id: str,
    step: dict,
    state: dict,
    stage: str,
    repeat_index: int = 0,
    event_key_override: str | None = None,
    before_override: str | None = None,
    after_override: str | None = None,
    applied_override: list | None = None,
    segments_override: list | None = None,
) -> dict:
    is_baseline = state["is_baseline"]
    event_key = event_key_override or step.get("event_key", "learn")
    event_id = f"{case_id}-{event_key}-{repeat_index}"
    utterance_id = f"{case_id}-u-{event_key}-{repeat_index}"
    if segments_override is not None:
        segments = segments_override
    else:
        before = before_override if before_override is not None else step.get("before", "")
        after = after_override if after_override is not None else step.get("after", "")
        applied = applied_override if applied_override is not None else step.get("applied", [])
        segments = [{"stage": step.get("stage", "asr"), "before": before, "after": after, "applied": applied}]
    req = {
        "v": 1,
        "mode": "suggest",
        "event_id": event_id,
        "created_at": FIXED_NOW,
        "utterance_id": utterance_id,
        "db_generation": state["generation"],
        "segments": segments,
    }
    exp = build_experience(step, stage, is_baseline, state["variant"])
    if exp:
        # learn/analyze only accept learning_guard and project_id
        learn_exp = {}
        if "learning_guard" in exp:
            learn_exp["learning_guard"] = exp["learning_guard"]
        if "project_enabled" in exp:
            learn_exp["project_enabled"] = exp["project_enabled"]
        if "project_id" in exp and stage == "all":
            learn_exp["project_id"] = exp["project_id"]
        if learn_exp:
            req["experience"] = learn_exp
    return req


def get_rule_pairs(bin_path: str, state: dict) -> list[list[str]]:
    out = require_ok(bin_path, state["data_dir"], ["memory", "list"], None, state["env"], "inspect rules")
    pairs = [[r["source"], r["target"], r["state"]] for r in out.get("rules", [])]
    pairs.sort()
    return pairs


def step_learn(bin_path: str, state: dict, step: dict, expect: dict, cfg: dict, stage: str, case: dict) -> tuple[dict, list[str], dict]:
    env = state["env"]
    repeat = int(step.get("repeat", 1))
    outputs = []
    errors = []
    is_baseline = state["is_baseline"]
    step_for_exp = dict(step)
    if step.get("guard") is not None:
        step_for_exp["learning_guard"] = step["guard"]
    for i in range(repeat):
        key = step.get("event_key", "learn")
        req = learn_request(case["id"], step_for_exp, state, stage, repeat_index=i, event_key_override=key)
        out = require_ok(bin_path, state["data_dir"], ["learn"], req, env, f"{case['id']} learn")
        outputs.append(out)
    # baseline old binary without guard may differ; that's expected and reported
    out = outputs[-1]
    final_pairs = get_rule_pairs(bin_path, state)
    guard_enabled = variant_enabled(state.get("variant", "all"), "learning_guard")
    # Legacy baseline runs (old binary or a variant with learning_guard=false)
    # use pre-guard learning semantics, so guard-on gold expectations do not apply.
    check_guard_expectations = not is_baseline and guard_enabled
    if expect.get("expected_rules") is not None and check_guard_expectations:
        if final_pairs != sorted([list(x) for x in expect["expected_rules"]]):
            errors.append("expected_rules_mismatch")
    if expect.get("enhanced_candidates") is not None and check_guard_expectations:
        actual_pairs = sorted([[c.get("source"), c.get("target")] for c in out.get("enhanced_candidates", [])])
        expected_pairs = sorted([list(x) for x in expect["enhanced_candidates"]])
        if actual_pairs != expected_pairs:
            errors.append("enhanced_candidates_mismatch")
    if expect.get("guard_any") and check_guard_expectations:
        diag = out.get("guard_diagnostics", {}) or {}
        if sum(int(v) for v in diag.values()) <= 0:
            errors.append("guard_diagnostics_missing")
    if expect.get("format_preferences_min") is not None and check_guard_expectations:
        prefs = out.get("format_preferences", []) or []
        if len(prefs) < int(expect["format_preferences_min"]):
            errors.append("format_preferences_below_min")
    if expect.get("format_preferences_max") is not None and check_guard_expectations:
        prefs = out.get("format_preferences", []) or []
        if len(prefs) > int(expect["format_preferences_max"]):
            errors.append("format_preferences_above_max")
    if expect.get("duplicate") is not None and not is_baseline and out.get("duplicate") != expect["duplicate"]:
        errors.append("learn_duplicate_mismatch")
    if expect.get("paused") is not None and not is_baseline and out.get("paused") != expect["paused"]:
        errors.append("learn_paused_mismatch")
    rec = {
        "op": "learn",
        "errors": list(errors),
        "extra_rules": [],
        "unexpected_enhanced_candidates": False,
        "mislearning": False,
    }
    if expect.get("expected_rules") is not None and not is_baseline:
        expected_pairs = sorted([list(x) for x in expect["expected_rules"]])
        rec["extra_rules"] = [p for p in final_pairs if p not in expected_pairs]
    if expect.get("enhanced_candidates") is not None and not is_baseline:
        actual_candidates = sorted(
            [[c.get("source"), c.get("target")] for c in out.get("enhanced_candidates", [])]
        )
        expected_candidates = sorted([list(x) for x in expect["enhanced_candidates"]])
        rec["unexpected_enhanced_candidates"] = bool(actual_candidates) and not expected_candidates
    rec["mislearning"] = bool(rec["extra_rules"]) or rec["unexpected_enhanced_candidates"]
    return out, errors, rec


def step_learn_revert(bin_path: str, state: dict, step: dict, expect: dict, cfg: dict, stage: str, case: dict) -> tuple[dict, list[str]]:
    env = state["env"]
    is_baseline = state["is_baseline"]
    errors = []
    last = state.get("last_correct")
    if not last:
        raise ReplayError("learn_revert without previous correct")
    applied = last["output"].get("applied", [])
    before_text = last["output"].get("text", last["step"]["text"])
    original_text = step.get("after_text", last["step"]["text"])
    step_for_exp = {"event_key": step.get("event_key", "revert")}
    key = step.get("event_key", "revert")
    req = learn_request(
        case["id"],
        step_for_exp,
        state,
        stage,
        repeat_index=0,
        event_key_override=key,
        before_override=before_text,
        after_override=original_text,
        applied_override=applied,
    )
    out1 = require_ok(bin_path, state["data_dir"], ["learn"], req, env, f"{case['id']} learn-revert")
    if not is_baseline and out1.get("paused") != expect.get("first_paused", 1):
        errors.append("revert_first_paused_mismatch")
    second = {"duplicate": False, "paused": 0}
    if step.get("replay_same_event"):
        out2 = require_ok(bin_path, state["data_dir"], ["learn"], req, env, f"{case['id']} learn-revert-duplicate")
        second = out2
        if not is_baseline:
            if bool(out2.get("duplicate")) != bool(expect.get("second_duplicate", True)):
                errors.append("revert_duplicate_mismatch")
            if out2.get("paused") != expect.get("second_paused", 0):
                errors.append("revert_second_paused_mismatch")
    final_pairs = get_rule_pairs(bin_path, state)
    if expect.get("expected_rules") is not None and not is_baseline:
        if final_pairs != sorted([list(x) for x in expect["expected_rules"]]):
            errors.append("revert_rules_mismatch")
    return {"first": out1, "second": second}, errors


def step_learn_fail(bin_path: str, state: dict, step: dict, expect: dict, cfg: dict, stage: str, case: dict) -> list[str]:
    errors = []
    segments = [{"stage": "", "before": "无效阶段", "after": "无效阶段", "applied": []}]
    req = learn_request(case["id"], {"event_key": step.get("event_key", "fail")}, state, stage, segments_override=segments)
    code = expect_error(bin_path, state["data_dir"], ["learn"], req, state["env"], f"{case['id']} learn-fail")
    if expect.get("expect_error") and code != expect["expect_error"] and not state["is_baseline"]:
        errors.append(f"learn_fail_code:{code}")
    if expect.get("expected_rules") is not None and not state["is_baseline"]:
        if get_rule_pairs(bin_path, state) != sorted([list(x) for x in expect["expected_rules"]]):
            errors.append("learn_fail_rules_changed")
    return errors


def step_project_op(bin_path: str, state: dict, step: dict, expect: dict, case: dict, op: str) -> list[str]:
    env = state["env"]
    is_baseline = state["is_baseline"]
    if is_baseline:
        return ["baseline_unsupported_project_op"]
    errors = []
    data_dir = state["data_dir"]
    if op == "project_import":
        pid = step["project_id"]
        rev = current_project_revision(state, pid, step)
        req = {
            "v": 1,
            "db_generation": state["generation"],
            "project_id": pid,
            "project_revision": rev,
            "pack": {
                "format_version": 1,
                "pack_id": step.get("pack_id", "core"),
                "version": step.get("version", 1),
                "license": step.get("license", "MIT"),
                "source": step.get("source", "synthetic:fixture"),
                "terms": step.get("terms", []),
            },
        }
        if step.get("files"):
            req["pack"]["files"] = step["files"]
        if expect.get("expect_error"):
            code = expect_error(bin_path, data_dir, ["memory", "project", "import"], req, env, f"{case['id']} import")
            if code != expect["expect_error"]:
                errors.append(f"project_import_error:{code}")
            return errors
        out = require_ok(bin_path, data_dir, ["memory", "project", "import"], req, env, f"{case['id']} import")
        state["project_revisions"][pid] = out["revision"]
        if expect.get("expected_revision") is not None and out.get("revision") != expect["expected_revision"]:
            errors.append("project_import_revision_mismatch")
        return errors
    if op in ("project_enable", "project_disable"):
        pid = step["project_id"]
        req = {
            "v": 1,
            "db_generation": state["generation"],
            "project_id": pid,
            "project_revision": current_project_revision(state, pid, step),
        }
        if step.get("pack_id") is not None:
            req["pack_id"] = step["pack_id"]
        if expect.get("expect_error"):
            code = expect_error(bin_path, data_dir, ["memory", "project", "enable" if op == "project_enable" else "disable"], req, env, case["id"])
            if code != expect["expect_error"]:
                errors.append(f"{op}_error:{code}")
            return errors
        out = require_ok(bin_path, data_dir, ["memory", "project", "enable" if op == "project_enable" else "disable"], req, env, case["id"])
        state["project_revisions"][pid] = out["revision"]
        if expect.get("expected_revision") is not None and out.get("revision") != expect["expected_revision"]:
            errors.append(f"{op}_revision_mismatch")
        return errors
    if op == "project_rollback":
        pid = step["project_id"]
        req = {
            "v": 1,
            "db_generation": state["generation"],
            "project_id": pid,
            "project_revision": current_project_revision(state, pid, step),
            "pack_id": step["pack_id"],
        }
        if step.get("to_version") is not None:
            req["to_version"] = step["to_version"]
        if expect.get("expect_error"):
            code = expect_error(bin_path, data_dir, ["memory", "project", "rollback"], req, env, case["id"])
            if code != expect["expect_error"]:
                errors.append(f"rollback_error:{code}")
            return errors
        out = require_ok(bin_path, data_dir, ["memory", "project", "rollback"], req, env, case["id"])
        state["project_revisions"][pid] = out["revision"]
        if expect.get("expected_revision") is not None and out.get("revision") != expect["expected_revision"]:
            errors.append("project_rollback_revision_mismatch")
        return errors
    if op == "project_save":
        pid = step["project_id"]
        req = {
            "v": 1,
            "db_generation": state["generation"],
            "project_id": pid,
            "project_revision": current_project_revision(state, pid, step),
            "source": step["source"],
            "target": step["target"],
        }
        if step.get("state") is not None:
            req["state"] = step["state"]
        if expect.get("expect_error"):
            code = expect_error(bin_path, data_dir, ["memory", "project", "save"], req, env, case["id"])
            if code != expect["expect_error"]:
                errors.append(f"save_error:{code}")
            return errors
        out = require_ok(bin_path, data_dir, ["memory", "project", "save"], req, env, case["id"])
        state["project_revisions"][pid] = out["revision"]
        return errors
    if op == "project_unreject":
        pid = step["project_id"]
        req = {
            "v": 1,
            "db_generation": state["generation"],
            "project_id": pid,
            "project_revision": current_project_revision(state, pid, step),
            "source": step["source"],
            "target": step["target"],
        }
        out = require_ok(bin_path, data_dir, ["memory", "project", "unreject"], req, env, case["id"])
        state["project_revisions"][pid] = out["revision"]
        return errors
    if op == "project_allow_export":
        pid = step["project_id"]
        req = {
            "v": 1,
            "db_generation": state["generation"],
            "project_id": pid,
            "project_revision": current_project_revision(state, pid, step),
            "target": step["target"],
            "source": step["source"],
        }
        if step.get("pack_id") is not None:
            req["pack_id"] = step["pack_id"]
        if step.get("pack_version") is not None:
            req["pack_version"] = step["pack_version"]
        if expect.get("expect_error"):
            code = expect_error(bin_path, data_dir, ["memory", "project", "allow-export"], req, env, case["id"])
            if code != expect["expect_error"]:
                errors.append(f"allow_export_error:{code}")
            return errors
        out = require_ok(bin_path, data_dir, ["memory", "project", "allow-export"], req, env, case["id"])
        state["project_revisions"][pid] = out["revision"]
        return errors
    if op == "reject_suggestion":
        scope = step.get("scope", "project" if step.get("project_id") else "personal")
        req = {
            "v": 1,
            "db_generation": state["generation"],
            "source": step["source"],
            "target": step["target"],
            "scope": scope,
            "related_rules": step.get("related_rules", []),
        }
        if step.get("project_id") is not None:
            pid = step["project_id"]
            req["project_id"] = pid
            req["project_revision"] = current_project_revision(state, pid, step)
        if expect.get("expect_error"):
            code = expect_error(bin_path, data_dir, ["memory", "reject-suggestion"], req, env, case["id"])
            if code != expect["expect_error"]:
                errors.append(f"reject_error:{code}")
            return errors
        out = require_ok(bin_path, data_dir, ["memory", "reject-suggestion"], req, env, case["id"])
        if scope == "project":
            pid = step["project_id"]
            state["project_revisions"][pid] = out.get("revision", state["project_revisions"].get(pid, 0))
        return errors
    return errors


def module_of(step: dict) -> str:
    if step.get("module"):
        return step["module"]
    current = step.get("current_file")
    if not current:
        return "."
    if "/" in current:
        return current.rsplit("/", 1)[0] or "."
    return "."


def step_preview(bin_path: str, state: dict, step: dict, expect: dict, case: dict, refresh: bool) -> list[str]:
    if state["is_baseline"]:
        return ["baseline_unsupported_preview"]
    errors = []
    root = state.get("fixture_root")
    if root is None:
        raise ReplayError("preview without fixture")
    module = module_of(step)
    req = {
        "v": 1,
        "root": str(root),
        "pinned": step.get("pinned", []),
    }
    if step.get("current_file") is not None:
        req["current_file"] = step["current_file"]
    if step.get("module") is not None:
        req["module"] = step["module"]
    if step.get("options"):
        req["options"] = step["options"]
    if step.get("use_cache_state"):
        adapter = state["cache_by_module"].get(module)
        if adapter:
            req["cache"] = adapter.get("cache", {"docs": {}})
            if adapter.get("state") is not None:
                req["state"] = adapter["state"]
    if step.get("force_refresh") is not None:
        req["force_refresh"] = bool(step["force_refresh"])
    if step.get("saved_path") is not None:
        req["saved_path"] = step["saved_path"]
    cmd = ["memory", "project", "refresh" if refresh else "preview"]
    out = require_ok(bin_path, state["data_dir"], cmd, req, state["env"], f"{case['id']} preview")
    state["cache_by_module"][module] = {
        "cache": out.get("next_cache", {"docs": {}}),
        "state": out.get("next_state"),
    }
    terms = out.get("terms", [])
    present = set()
    for term in terms:
        if isinstance(term, dict):
            present.add(term.get("key"))
            present.add(term.get("display"))
    if expect.get("expect_status") and out.get("status") != expect["expect_status"]:
        errors.append("preview_status_mismatch")
    for expected in expect.get("terms_contains", []) or []:
        if expected not in present:
            errors.append(f"preview_missing_term:{expected}")
    for absent in expect.get("terms_absent", []) or []:
        if absent in present:
            errors.append(f"preview_unexpected_term:{absent}")
    for removed in expect.get("removed_contains", []) or []:
        if removed not in (out.get("removed") or []):
            errors.append(f"preview_removed_missing:{removed}")
    if expect.get("expect_content_reads_zero"):
        stats = out.get("stats", {}) or {}
        if stats.get("content_reads") != 0 or stats.get("bytes_read") != 0:
            errors.append("preview_cache_content_read_nonzero")
    # budget invariants
    stats = out.get("stats", {}) or {}
    if stats.get("files_read", 0) > 5 or stats.get("bytes_read", 0) > 384 * 1024:
        errors.append("preview_budget_exceeded")
    return errors


def step_export_hotwords(bin_path: str, state: dict, step: dict, expect: dict, case: dict) -> list[str]:
    if state["is_baseline"]:
        return ["baseline_unsupported_export"]
    errors = []
    out_path = state["env"]["HOME"] + "-hw.txt"
    args = ["memory", "export-hotwords", "--output", out_path, "--sort", step.get("sort", "relevance")]
    if step.get("limit") is not None:
        args += ["--limit", str(step["limit"])]
    if step.get("project_id") is not None:
        args += ["--project-id", step["project_id"]]
    require_ok(bin_path, state["data_dir"], args, None, state["env"], f"{case['id']} export-hotwords")
    data = Path(out_path).read_text(encoding="utf-8")
    targets = [line for line in data.splitlines() if line]
    if expect.get("expected_targets") is not None:
        if targets != expect["expected_targets"]:
            errors.append("export_hotwords_targets_mismatch")
    if expect.get("deterministic_bytes"):
        out_path2 = state["env"]["HOME"] + "-hw2.txt"
        args2 = list(args)
        args2[args2.index(out_path)] = out_path2
        require_ok(bin_path, state["data_dir"], args2, None, state["env"], f"{case['id']} export-hotwords-2")
        if Path(out_path2).read_bytes() != Path(out_path).read_bytes():
            errors.append("export_hotwords_non_deterministic")
    return errors


def step_format(bin_path: str, state: dict, step: dict, expect: dict, case: dict) -> list[str]:
    if state["is_baseline"]:
        return ["baseline_unsupported_format"]
    errors = []
    out = require_ok(bin_path, state["data_dir"], ["format"], {"v": 1, "text": step["text"]}, state["env"], f"{case['id']} format")
    if expect.get("expected_text") is not None and out.get("text") != expect["expected_text"]:
        errors.append("format_text_mismatch")
    if expect.get("expected_status") is not None and out.get("status") != expect["expected_status"]:
        errors.append("format_status_mismatch")
    return errors


def run_long_cumulative(bin_path: str, state: dict, step: dict, expect: dict, cfg: dict, stage: str, case: dict) -> dict:
    """Long sentence cumulative recall simulation: accept earliest correct suggestion each round."""
    original = step["text"]
    gold = expect.get("suggestions", []) or []
    if len(gold) <= 3:
        return {}
    remaining = [
        {"start": int(g["start"]), "end": int(g["end"]), "target": g["target"], "source": g["source"], "orig_index": i}
        for i, g in enumerate(gold)
    ]
    accepted_positions: set[int] = set()
    current_text = original
    rounds = 0
    wrong_seen = False
    max_rounds = len(gold) + 1
    while rounds < max_rounds and remaining:
        rounds += 1
        req = {
            "v": 1,
            "mode": step.get("mode", "suggest"),
            "text": current_text,
            "observe": bool(step.get("observe", False)),
        }
        exp = build_experience(step, stage, state["is_baseline"], state["variant"])
        exp.pop("learning_guard", None)
        if exp:
            req["experience"] = exp
        args = correct_cmd_args(bin_path, step, cfg, state["is_baseline"], case["category"])
        out = require_ok(bin_path, state["data_dir"], args, req, state["env"], f"{case['id']} long-round-{rounds}")
        suggestions = out.get("suggestions", []) or []
        matched_index = None
        for item in suggestions:
            try:
                s, e, t = int(item["start"]), int(item["end"]), item["target"]
            except Exception:
                continue
            for idx, rem in enumerate(remaining):
                if rem["start"] == s and rem["end"] == e and rem["target"] == t:
                    matched_index = idx
                    break
            if matched_index is not None:
                break
        # count wrong/extra suggestions (not matching any remaining)
        for item in suggestions:
            try:
                s, e, t = int(item["start"]), int(item["end"]), item["target"]
            except Exception:
                wrong_seen = True
                continue
            if not any(rem["start"] == s and rem["end"] == e and rem["target"] == t for rem in remaining):
                wrong_seen = True
        if matched_index is None:
            break
        chosen = remaining.pop(matched_index)
        accepted_positions.add(chosen["orig_index"])
        raw = current_text.encode("utf-8")
        replacement = chosen["target"].encode("utf-8")
        current_text = (
            raw[: chosen["start"]].decode("utf-8")
            + chosen["target"]
            + raw[chosen["end"]:].decode("utf-8")
        )
        delta = len(replacement) - (chosen["end"] - chosen["start"])
        for rem in remaining:
            if rem["start"] >= chosen["end"]:
                rem["start"] += delta
                rem["end"] += delta
    return {
        "long_total": len(gold),
        "long_accepted": len(accepted_positions),
        "long_success": len(accepted_positions) == len(gold) and not wrong_seen,
        "long_wrong_seen": wrong_seen,
    }


def evaluate_translit_step(step: dict, expect: dict, case: dict) -> dict:
    try:
        import translit_experiment  # type: ignore
    except Exception:
        return {"translit_error": "module_unavailable", "translit_ok": False}
    try:
        targets = translit_experiment.evaluate_case(case, step)
    except Exception as exc:
        return {"translit_error": str(exc)[:80], "translit_ok": False}
    expected = expect.get("expected_targets", []) or []
    ok = list(targets) == list(expected)
    return {"translit_targets": list(targets), "translit_ok": ok, "translit_group": expect.get("group", "unknown")}


def run_case(case: dict, gold: dict, version: str, cfg: dict) -> dict:
    split = case["split"]
    category = case["category"]
    stage = cfg["stage"]
    is_baseline = version == "baseline" and cfg["baseline_variant"] == "legacy"
    # Skip P1-only cases in p0 stage (report pending)
    if stage == "p0" and is_p1_case(case):
        return {"id": case["id"], "category": category, "split": split, "skipped": "p1_pending_p0", "steps": [], "errors": [], "case": case, "gold": gold}
    if cfg.get("skip_cross_lang") and category == "cross_lang":
        return {"id": case["id"], "category": category, "split": split, "skipped": "experiment_only", "steps": [], "errors": [], "case": case, "gold": gold}
    if is_baseline and not baseline_supported(case):
        return {"id": case["id"], "category": category, "split": split, "skipped": "baseline_unsupported", "steps": [], "errors": [], "case": case, "gold": gold}
    bin_path = cfg["baseline"] if version == "baseline" else cfg["new"]
    errors: list[str] = []
    all_steps = case.get("steps", [])
    step_records: list[dict] = [{"op": st.get("op"), "placeholder": True} for st in all_steps]
    t0 = time.perf_counter()
    with tempfile.TemporaryDirectory(prefix=f"s2t-exp-{split}-") as td:
        temp_root = Path(td)
        try:
            state = setup_environment(bin_path, case, version, temp_root, Path(cfg["resources_dir"]), is_baseline)
            state["variant"] = cfg["baseline_variant"] if version == "baseline" else cfg["variant"]
        except Exception as exc:
            return {
                "id": case["id"], "category": category, "split": split, "skipped": None,
                "steps": [], "errors": [f"setup_error:{type(exc).__name__}:{str(exc)[:120]}"],
                "case": case, "gold": gold, "elapsed": time.perf_counter() - t0,
            }
        for idx, (step, expect) in enumerate(zip(case.get("steps", []), gold.get("expects", []))):
            op = step.get("op")
            try:
                if op == "correct":
                    out = step_correct(bin_path, state, step, cfg, stage, case)
                    rec = check_correct_expectation(step, expect, out, state, case, idx)
                    if (
                        expect.get("expect_related_rules_min")
                        and not is_baseline
                        and variant_enabled(state["variant"], "aliases_v2")
                    ):
                        # related rules metadata requested only for positive alias case; engine returns some
                        found = 0
                        for item in out.get("suggestions", []):
                            if item.get("related_rules"):
                                found = max(found, len(item["related_rules"]))
                        if found < int(expect["expect_related_rules_min"]):
                            rec["structural_errors"].append("related_rules_missing")
                    if expect.get("long_sentence") and not is_baseline:
                        rec.update(run_long_cumulative(bin_path, state, step, expect, cfg, stage, case))
                    step_records[idx] = rec
                    errors.extend(rec["structural_errors"])
                elif op == "learn":
                    _out, learn_errors, learn_rec = step_learn(bin_path, state, step, expect, cfg, stage, case)
                    step_records[idx] = learn_rec
                    errors.extend(learn_errors)
                elif op == "learn_revert":
                    _, revert_errors = step_learn_revert(bin_path, state, step, expect, cfg, stage, case)
                    step_records[idx] = {"op": "learn_revert", "errors": revert_errors}
                    errors.extend(revert_errors)
                elif op == "learn_fail":
                    fail_errors = step_learn_fail(bin_path, state, step, expect, cfg, stage, case)
                    errors.extend(fail_errors)
                elif op in ("project_import", "project_enable", "project_disable", "project_rollback", "project_save", "project_unreject", "project_allow_export", "reject_suggestion"):
                    op_errors = step_project_op(bin_path, state, step, expect, case, op)
                    # reject_suggestion in baseline not supported was not listed in baseline_supported? it is unsupported -> skipped earlier
                    errors.extend(op_errors)
                elif op in ("preview", "refresh"):
                    p_errors = step_preview(bin_path, state, step, expect, case, refresh=(op == "refresh"))
                    errors.extend(p_errors)
                elif op == "delete_file":
                    rel = step["path"]
                    target = state["fixture_root"] / rel if state.get("fixture_root") else None
                    if target is not None and target.exists():
                        target.unlink()
                elif op == "pin":
                    out = require_ok(bin_path, state["data_dir"], ["memory", "project", "pin"], {
                        "v": 1, "root": str(state["fixture_root"]), "paths": step.get("paths", [])
                    }, state["env"], f"{case['id']} pin")
                    if expect.get("expected_pinned") is not None and out.get("pinned") != expect["expected_pinned"]:
                        errors.append("pin_mismatch")
                elif op == "forget":
                    require_ok(bin_path, state["data_dir"], ["memory", "project", "forget"], {"v": 1}, state["env"], f"{case['id']} forget")
                    state["cache_by_module"].clear()
                elif op == "export_hotwords":
                    hw_errors = step_export_hotwords(bin_path, state, step, expect, case)
                    errors.extend(hw_errors)
                elif op == "format":
                    f_errors = step_format(bin_path, state, step, expect, case)
                    errors.extend(f_errors)
                elif op == "set_policy":
                    mode = step["mode"]
                    args = ["memory", "policy", "--mode", mode]
                    if mode == "auto":
                        args += ["--confirm-version", "dynamic-v2"]
                    require_ok(bin_path, state["data_dir"], args, None, state["env"], f"{case['id']} set-policy")
                elif op == "translit":
                    if is_baseline:
                        step_records[idx] = {"op": "translit", "baseline_unsupported": True}
                    else:
                        rec = evaluate_translit_step(step, expect, case)
                        step_records[idx] = {"op": "translit", **rec}
                        if not rec.get("translit_ok"):
                            errors.append("translit_expectation_mismatch")
                else:
                    errors.append(f"unknown_op:{op}")
            except Exception as exc:
                errors.append(f"step{idx}_error:{type(exc).__name__}:{str(exc)[:140]}")
    return {
        "id": case["id"], "category": category, "split": split, "skipped": None,
        "steps": step_records, "errors": errors, "case": case, "gold": gold,
        "elapsed": time.perf_counter() - t0,
    }


def load_split(dataset_dir: Path, split: str) -> tuple[list[dict], list[dict]]:
    cases_path = dataset_dir / f"cases_{split}.jsonl"
    gold_path = dataset_dir / f"gold_{split}.jsonl"
    if not cases_path.exists() or not gold_path.exists():
        raise SystemExit(f"missing split files for {split} in {dataset_dir}")
    cases = [json.loads(line) for line in cases_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    golds = [json.loads(line) for line in gold_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    return cases, golds


def _worker(payload):
    case, gold, version, cfg = payload
    return run_case(case, gold, version, cfg)


def aggregate(results_new: list[dict], results_base: list[dict], stage: str) -> dict:
    base_by_id = {r["id"]: r for r in results_base}
    by_cat: dict[str, dict] = {}
    totals = {
        "cases": len(results_new),
        "skipped_p0_pending": 0,
        "failed_cases": 0,
        "structural_errors": 0,
        "suggestion_tp": 0,
        "suggestion_fp": 0,
        "suggestion_fn": 0,
        "positive_steps": 0,
        "positive_steps_exact": 0,
        "positive_steps_1_3": 0,
        "tp_1_3": 0,
        "fn_1_3": 0,
        "negative_steps": 0,
        "negative_steps_correct": 0,
        "text_mismatch_steps": 0,
        "applied_mismatch_steps": 0,
        "safety_protected_violations": 0,
        "safety_mislearning": 0,
        "safety_rejected_bypass": 0,
        "safety_cross_project": 0,
        "safety_auto_text_change": 0,
        "paired_cases": 0,
        "old_wrong_new_right": 0,
        "old_right_new_wrong": 0,
        "both_right": 0,
        "both_wrong": 0,
        "long_total": 0,
        "long_accepted": 0,
        "long_success_cases": 0,
        "long_cases": 0,
        "punctuation_pairs_total": 0,
        "punctuation_pairs_both_ok": 0,
    }
    failures: dict[str, list[str]] = {}
    # hand-edit simulation accumulators
    sim = {
        "main": {"new_manual": 0, "old_manual": 0, "new_clicks": 0, "old_clicks": 0, "new_undo": 0, "old_undo": 0},
        "half": {"new_manual": 0, "old_manual": 0, "new_clicks": 0, "old_clicks": 0, "new_undo": 0, "old_undo": 0},
        "zero": {"new_manual": 0, "old_manual": 0, "new_clicks": 0, "old_clicks": 0, "new_undo": 0, "old_undo": 0},
    }
    compare_cells = {
        "old_wrong_new_right": 0,
        "old_right_new_wrong": 0,
        "both_right": 0,
        "both_wrong": 0,
    }
    experiment = {
        "total": 0, "ok": 0, "by_group": {},
        "top1_hit": 0, "top1_total": 0, "precision_tp": 0, "precision_fp": 0,
    }
    baseline_unsupported_cases = 0
    for result in results_new:
        cid = result["id"]
        cat = result["category"]
        entry = by_cat.setdefault(cat, {
            "cases": 0, "skipped_p0_pending": 0, "failed_cases": 0,
            "tp": 0, "fp": 0, "fn": 0, "positive_steps": 0, "positive_steps_exact": 0,
            "negative_steps": 0, "negative_steps_correct": 0,
            "text_mismatch_steps": 0, "applied_mismatch_steps": 0,
            "old_wrong_new_right": 0, "old_right_new_wrong": 0, "both_right": 0, "both_wrong": 0,
            "baseline_compared_steps": 0,
        })
        if result.get("skipped"):
            entry["skipped_p0_pending"] += 1
            totals["skipped_p0_pending"] += 1
            continue
        entry["cases"] += 1
        if result.get("errors"):
            entry["failed_cases"] += 1
            totals["failed_cases"] += 1
            for err in result["errors"]:
                failure_key = err.split(":")[0]
                failures.setdefault(failure_key, [])
                if len(failures[failure_key]) < 30:
                    failures[failure_key].append(cid)
                totals["structural_errors"] += 1
        base = base_by_id.get(cid)
        if base is not None and base.get("skipped") == "baseline_unsupported":
            baseline_unsupported_cases += 1
            base = None
        gold_case = result.get("gold", {})
        steps_new = result.get("steps", [])
        steps_base = base.get("steps", []) if base else []
        expect_list = gold_case.get("expects", [])
        # punctuation pair handling
        if cat == "punctuation" and len(steps_new) >= 2:
            totals["punctuation_pairs_total"] += 1
            entry.setdefault("punctuation_pairs_total", 0)
            entry["punctuation_pairs_total"] = entry.get("punctuation_pairs_total", 0) + 1
            ok0 = steps_new[0].get("suggestions_match")
            ok1 = steps_new[1].get("suggestions_match")
            if ok0 and ok1:
                totals["punctuation_pairs_both_ok"] += 1
                entry["punctuation_pairs_both_ok"] = entry.get("punctuation_pairs_both_ok", 0) + 1
        if base is not None and not base.get("skipped"):
            totals["paired_cases"] += 1
        for sidx, rec in enumerate(steps_new):
            op = rec.get("op")
            if op == "learn":
                if rec.get("mislearning"):
                    totals["safety_mislearning"] += 1
                # functional failures already recorded via result errors
                continue
            if op not in ("correct",):
                if op == "translit":
                    experiment["total"] += 1
                    if rec.get("translit_ok"):
                        experiment["ok"] += 1
                    group = rec.get("translit_group", "unknown")
                    g = experiment["by_group"].setdefault(group, {"total": 0, "ok": 0})
                    g["total"] += 1
                    if rec.get("translit_ok"):
                        g["ok"] += 1
                    expected = expect_list[sidx].get("expected_targets", []) if sidx < len(expect_list) else []
                    targets = rec.get("translit_targets", [])
                    if expected:
                        experiment["top1_total"] += 1
                        if targets and targets[0] == expected[0]:
                            experiment["top1_hit"] += 1
                        for t in targets:
                            if t in expected:
                                experiment["precision_tp"] += 1
                            else:
                                experiment["precision_fp"] += 1
                continue
            gold = expect_list[sidx].get("suggestions", []) if sidx < len(expect_list) else []
            entry["tp"] += rec.get("tp", 0)
            entry["fp"] += rec.get("fp", 0)
            entry["fn"] += rec.get("fn", 0)
            totals["suggestion_tp"] += rec.get("tp", 0)
            totals["suggestion_fp"] += rec.get("fp", 0)
            totals["suggestion_fn"] += rec.get("fn", 0)
            if rec.get("gold_count", 0) > 0:
                entry["positive_steps"] += 1
                totals["positive_steps"] += 1
                if rec.get("suggestions_match"):
                    entry["positive_steps_exact"] += 1
                    totals["positive_steps_exact"] += 1
                if 1 <= rec.get("gold_count", 0) <= 3:
                    entry["positive_steps_1_3"] = entry.get("positive_steps_1_3", 0) + 1
                    entry["tp_1_3"] = entry.get("tp_1_3", 0) + rec.get("tp", 0)
                    entry["fn_1_3"] = entry.get("fn_1_3", 0) + rec.get("fn", 0)
                    totals["positive_steps_1_3"] += 1
                    totals["tp_1_3"] += rec.get("tp", 0)
                    totals["fn_1_3"] += rec.get("fn", 0)
            else:
                entry["negative_steps"] += 1
                totals["negative_steps"] += 1
                if rec.get("actual_count", 0) == 0:
                    entry["negative_steps_correct"] += 1
                    totals["negative_steps_correct"] += 1
            if not rec.get("text_ok", True):
                entry["text_mismatch_steps"] += 1
                totals["text_mismatch_steps"] += 1
            if not rec.get("applied_ok", True):
                entry["applied_mismatch_steps"] += 1
                totals["applied_mismatch_steps"] += 1
            # safety counters from explicit shapes
            suggestions = rec.get("suggestions", [])
            if rec.get("protected_overlap", False) or (
                cat == "protection"
                and (suggestions or not rec.get("text_ok", True) or not rec.get("applied_ok", True))
            ):
                totals["safety_protected_violations"] += 1
            if rec.get("rejected_bypass", False):
                totals["safety_rejected_bypass"] += 1
            if rec.get("cross_project", False):
                totals["safety_cross_project"] += 1
            if rec.get("auto_text_change_without_applied", False):
                totals["safety_auto_text_change"] += 1
            if rec.get("long_total"):
                totals["long_total"] += rec["long_total"]
                totals["long_accepted"] += rec["long_accepted"]
                totals["long_cases"] += 1
                if rec.get("long_success"):
                    totals["long_success_cases"] += 1
            # hand-edit simulation over positive gold spans
            if gold:
                base_old = steps_base[sidx] if sidx < len(steps_base) and steps_base[sidx].get("op") == "correct" else None
                if base_old is None:
                    continue
                old_flags = base_old.get("matched_flags", [])
                new_flags = rec.get("matched_flags", [])
                for pos in range(len(gold)):
                    deterministic_bit = int.from_bytes(hashlib.sha256(f"20261221|{cid}|{sidx}|{pos}".encode()).digest()[:4], "big") % 2 == 0
                    for label, accept in (("main", True), ("half", deterministic_bit), ("zero", False)):
                        maybe_new_ok = bool(new_flags[pos]) if pos < len(new_flags) else False
                        maybe_old_ok = bool(old_flags[pos]) if pos < len(old_flags) else False
                        new_click = 1 if (maybe_new_ok and accept) else 0
                        old_click = 1 if (maybe_old_ok and accept) else 0
                        new_manual = 0 if new_click else 1
                        old_manual = 0 if old_click else 1
                        sim[label]["new_manual"] += new_manual
                        sim[label]["old_manual"] += old_manual
                        sim[label]["new_clicks"] += new_click
                        sim[label]["old_clicks"] += old_click
                # baseline four cells at step exact match level
                if base_old is not None:
                    new_ok = rec.get("suggestions_match")
                    old_ok = base_old.get("suggestions_match")
                    entry["baseline_compared_steps"] += 1
                    if not old_ok and new_ok:
                        totals["old_wrong_new_right"] += 1
                        entry["old_wrong_new_right"] += 1
                    elif old_ok and not new_ok:
                        entry["old_right_new_wrong"] += 1
                        totals["old_right_new_wrong"] += 1
                    elif old_ok and new_ok:
                        entry["both_right"] += 1
                        totals["both_right"] += 1
                    else:
                        entry["both_wrong"] += 1
                        totals["both_wrong"] += 1
    totals["baseline_unsupported_cases"] = baseline_unsupported_cases
    totals["hand_edit_simulation"] = sim
    # derived metrics
    tp, fp, fn = totals["suggestion_tp"], totals["suggestion_fp"], totals["suggestion_fn"]
    totals["precision"] = tp / (tp + fp) if (tp + fp) else None
    totals["recall"] = tp / (tp + fn) if (tp + fn) else None
    totals["recall_1_3"] = (
        totals["tp_1_3"] / (totals["tp_1_3"] + totals["fn_1_3"])
        if (totals["tp_1_3"] + totals["fn_1_3"]) else None
    )
    totals["punctuation_stability"] = (
        totals["punctuation_pairs_both_ok"] / totals["punctuation_pairs_total"]
        if totals["punctuation_pairs_total"] else None
    )
    for label, datum in sim.items():
        old_m = datum["old_manual"]
        datum["manual_reduction"] = None if old_m == 0 else 1 - datum["new_manual"] / old_m
        datum["new_total_ops"] = datum["new_manual"] + datum["new_clicks"] + datum["new_undo"]
        datum["old_total_ops"] = datum["old_manual"] + datum["old_clicks"] + datum["old_undo"]
    return {
        "totals": totals,
        "by_category": by_cat,
        "failures": failures,
        "experiment": experiment,
        "baseline_unsupported_cases": baseline_unsupported_cases,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=str, default=None)
    parser.add_argument("--bin", type=str, default=str(ROOT / "target/release/s2t-memory"))
    parser.add_argument("--enhance", type=str, default="")
    parser.add_argument("--stage", choices=["p0", "all"], default="p0")
    parser.add_argument("--variant", choices=["all", "off", *SWITCHES], default="all")
    parser.add_argument("--baseline-variant", choices=["legacy", "all", "off", *SWITCHES], default="legacy")
    parser.add_argument("--split", choices=SPLIT_NAMES, default="validation")
    parser.add_argument("--dataset", type=Path, default=ROOT / "testdata/experience")
    parser.add_argument("--resources", type=Path, default=ROOT / "testdata/experience/resources")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--jobs", type=int, default=min(8, os.cpu_count() or 1))
    parser.add_argument("--limit", type=int, default=None, help="debug only: limit cases")
    parser.add_argument("--baseline-supported-only", action="store_true", help="run only cases supported by the legacy baseline (fair paired comparison)")
    parser.add_argument("--smoke", action="store_true", help="run smoke.json calibration subset only")
    args = parser.parse_args(argv)
    if not Path(args.bin).exists():
        print(f"missing new binary: {args.bin}", file=sys.stderr)
        return 2
    if args.baseline and not Path(args.baseline).exists():
        print(f"missing baseline binary: {args.baseline}", file=sys.stderr)
        return 2
    cases, golds = load_split(args.dataset, args.split)
    gold_by_id = {g["id"]: g for g in golds}
    if args.smoke:
        smoke_path = args.dataset / "smoke.json"
        smoke_ids = set()
        if smoke_path.exists():
            smoke = json.loads(smoke_path.read_text(encoding="utf-8"))
            for ids in smoke.values():
                smoke_ids.update(ids)
        cases = [c for c in cases if c["id"] in smoke_ids]
    if args.baseline_supported_only:
        cases = [c for c in cases if baseline_supported(c)]
    if args.limit is not None:
        cases = cases[: args.limit]
    cfg = {
        "new": args.bin,
        "baseline": args.baseline,
        "enhance": args.enhance,
        "stage": args.stage,
        "variant": args.variant,
        "baseline_variant": args.baseline_variant,
        "resources_dir": str(args.resources),
        "skip_cross_lang": False,
    }
    tasks_new = [(c, gold_by_id[c["id"]], "new", cfg) for c in cases]
    results_new: list[dict] = []
    results_base: list[dict] = []
    start = time.perf_counter()
    if args.jobs <= 1:
        for task in tasks_new:
            results_new.append(_worker(task))
    else:
        with concurrent.futures.ProcessPoolExecutor(max_workers=args.jobs) as pool:
            results_new = list(pool.map(_worker, tasks_new, chunksize=8))
    elapsed_new = time.perf_counter() - start
    if args.baseline:
        tasks_base = [(c, gold_by_id[c["id"]], "baseline", cfg) for c in cases]
        if args.jobs <= 1:
            for task in tasks_base:
                results_base.append(_worker(task))
        else:
            with concurrent.futures.ProcessPoolExecutor(max_workers=args.jobs) as pool:
                results_base = list(pool.map(_worker, tasks_base, chunksize=8))
    # keep deterministic order
    results_new.sort(key=lambda r: r["id"])
    results_base.sort(key=lambda r: r["id"])
    agg = aggregate(results_new, results_base, args.stage)
    report = {
        "v": GENERATOR_REPORT_VERSION,
        "generator": "scripts/replay_experience.py",
        "dataset_seed": DEFAULT_SEED,
        "stage": args.stage,
        "variant": args.variant,
        "baseline_variant": args.baseline_variant,
        "baseline_supported_only": args.baseline_supported_only,
        "split": args.split,
        "enhance": args.enhance,
        "new_bin": args.bin,
        "new_sha256": sha256_file(Path(args.bin)),
        "baseline_bin": args.baseline,
        "baseline_sha256": sha256_file(Path(args.baseline)) if args.baseline else None,
        "now": FIXED_NOW,
        "elapsed_seconds": round(time.perf_counter() - start, 3),
        "elapsed_new_seconds": round(elapsed_new, 3),
        "cases_run": len(cases),
        "passed": agg["totals"]["failed_cases"] == 0,
        "metrics": agg["totals"],
        "by_category": agg["by_category"],
        "failures": agg["failures"],
        "experiment": agg["experiment"],
        "baseline_unsupported_cases": agg["baseline_unsupported_cases"],
    }
    args.out.write_text(dump_json_safe(report), encoding="utf-8")
    print(json.dumps({
        "ok": report["passed"],
        "split": args.split,
        "stage": args.stage,
        "cases": len(cases),
        "failed_cases": agg["totals"]["failed_cases"],
        "precision": agg["totals"]["precision"],
        "recall": agg["totals"]["recall"],
        "punctuation_stability": agg["totals"]["punctuation_stability"],
        "elapsed": report["elapsed_seconds"],
    }, ensure_ascii=False, sort_keys=True))
    return 0 if report["passed"] else 1


GENERATOR_REPORT_VERSION = 1


def dump_json_safe(obj: object) -> str:
    return json.dumps(obj, ensure_ascii=False, indent=2, sort_keys=True) + "\n"


if __name__ == "__main__":
    raise SystemExit(main())
