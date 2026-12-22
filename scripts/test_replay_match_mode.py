#!/usr/bin/env python3
"""Self-tests for the match-mode replay contract checker.

Injects missed changes, extra changes, wrong targets, wrong ranges, wrong
attribution, duplicate applied entries, truncated UTF-8 text, timeouts, and
missing lines. Each injection must produce contract failure counts and a
non-zero replay exit code.
"""
from __future__ import annotations

import json
import os
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parent
sys.path.insert(0, str(SCRIPT_DIR))

import replay_match_mode as replay  # noqa: E402

REAL_BIN = ROOT / "target" / "release" / "s2t-memory"


WRAPPER = r'''#!/usr/bin/env python3
import json, os, sqlite3, subprocess, sys, time
real = os.environ["REAL_BIN"]
mode = os.environ.get("INJECT_MODE", "")
args = sys.argv[1:]
if "correct" not in args:
    raise SystemExit(subprocess.call([real] + args))
if mode == "timeout":
    time.sleep(2.0)
    raise SystemExit(0)
data_dir = None
for i, a in enumerate(args):
    if a == "--data-dir" and i + 1 < len(args):
        data_dir = args[i + 1]
data = sys.stdin.read()
if mode == "missing":
    raise SystemExit(0)
proc = subprocess.run([real] + args, input=data, text=True, capture_output=True)
if proc.returncode != 0:
    sys.stdout.write(proc.stdout)
    sys.stderr.write(proc.stderr)
    raise SystemExit(proc.returncode)
response = json.loads(proc.stdout)
request = json.loads(data)
if mode == "missed":
    response["text"] = request["text"]
    response["applied"] = []
elif mode == "extra":
    if response["applied"]:
        entry = dict(response["applied"][0])
        start, end = entry["source_bytes"]
        entry["source_bytes"] = [max(0, start - 1), min(len(request["text"].encode("utf-8")), end + 1)]
        entry["display_bytes"] = [0, 0]
        response["applied"].append(entry)
elif mode == "wrong_target":
    if response["applied"]:
        response["applied"][0]["to"] = "WrongTarget"
elif mode == "wrong_range":
    if response["applied"]:
        response["applied"][0]["source_bytes"] = [0, 1]
elif mode == "duplicate":
    if response["applied"]:
        response["applied"].append(dict(response["applied"][0]))
elif mode == "attribution":
    if response["applied"] and data_dir:
        conn = sqlite3.connect(f"file:{data_dir}/memory.sqlite3?mode=ro", uri=True)
        rows = [r[0] for r in conn.execute("SELECT id FROM rules ORDER BY id")]
        conn.close()
        current = response["applied"][0]["rule_id"]
        others = [r for r in rows if r != current]
        response["applied"][0]["rule_id"] = others[0] if others else "r-unknown"
        # Keep occurrence_id format stable; attribution is checked via rule_id.
elif mode == "truncated_utf8":
    text = response["text"]
    response["text"] = text[:-1]
print(json.dumps(response, ensure_ascii=False))
'''


def write_mini_dataset(data: Path) -> None:
    (data / "splits").mkdir(parents=True, exist_ok=True)
    rules = {
        "kind": "s2t-memory-match-mode-rules",
        "version": 1,
        "seed": 1,
        "groups": {g: g for g in replay.GROUPS},
        "families": [
            {
                "family": "f000",
                "origin": "fictional",
                "target": "Opencode",
                "source": "open code",
                "strata": "multiword",
                "split": "dev",
                "rule_set": "rs-f000",
            }
        ],
        "rule_sets": {
            "rs-f000": {
                "kind": "family",
                "family": "f000",
                "rules": [
                    {
                        "rule_key": "f000_r1",
                        "source": "open code",
                        "target": "Opencode",
                        "strata": "multiword",
                        "normalized_eligible": True,
                        "case_eligible": True,
                        "short": False,
                        "confirmed_upgrade": True,
                        "group_modes": {
                            "A": "exact",
                            "B": "exact",
                            "C": "case_insensitive",
                            "D": "normalized",
                            "E": "normalized",
                        },
                        "exclusion_reasons": {g: [] for g in replay.GROUPS},
                    },
                    {
                        "rule_key": "f000_r2",
                        "source": "open-code",
                        "target": "OpenCode Tools",
                        "strata": "multiword",
                        "normalized_eligible": True,
                        "case_eligible": True,
                        "short": False,
                        "confirmed_upgrade": True,
                        "group_modes": {
                            "A": "exact",
                            "B": "exact",
                            "C": "case_insensitive",
                            "D": "normalized",
                            "E": "normalized",
                        },
                        "exclusion_reasons": {g: [] for g in replay.GROUPS},
                    },
                ],
            }
        },
    }
    (data / "rules.json").write_text(json.dumps(rules, ensure_ascii=False), encoding="utf-8")
    text = "我在项目里使用open code进行测试。"
    start = text.encode("utf-8").index(b"open code")
    target = "Opencode"
    record = {
        "id": "mini-1",
        "family": "f000",
        "category": "case",
        "rule_set": "rs-f000",
        "text": text,
        "intent_text": text[:start] + target + text[start + len("open code"):],
        "intent_edits": [[start, start + len("open code"), target]],
        "expected": {
            "A": {
                "text": text[:start] + target + text[start + len("open code"):],
                "applied": [
                    {
                        "rule_key": "f000_r1",
                        "from": "open code",
                        "to": target,
                        "source_bytes": [start, start + len("open code")],
                        "display_bytes": [start, start + len(target.encode("utf-8"))],
                    }
                ],
                "reason": "matched",
            }
        },
    }
    # Exact mode contract only matches the exact source text, which is the
    # lowercase form; expected A/B both replace.
    record["expected"]["B"] = json.loads(json.dumps(record["expected"]["A"]))
    (data / "splits" / "dev.jsonl").write_text(
        json.dumps(record, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    manifest = {
        "kind": "s2t-memory-match-mode-manifest",
        "generator_version": "mini",
        "template_version": "mini",
        "seed": 1,
        "counts": {
            s: {"families": 1 if s == "dev" else 0, "sentences": 1 if s == "dev" else 0, "categories": {"case": 1 if s == "dev" else 0}}
            for s in replay.SPLITS
        },
        "group_mode_counts": {},
        "group_exclusions": {},
        "files": {},
    }
    (data / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")


def direct_contract_injections() -> None:
    expected = {
        "text": "我用Opencode测试",
        "applied": [
            {
                "rule_key": "r1",
                "from": "OPEN-CODE",
                "to": "Opencode",
                "source_bytes": [6, 15],
                "display_bytes": [6, 14],
            }
        ],
        "reason": "matched",
    }
    record = {"expected": {"E": expected}}
    base = {
        "text": "我用Opencode测试",
        "applied": [
            {
                "rule_id": "id1",
                "revision": 1,
                "from": "OPEN-CODE",
                "to": "Opencode",
                "source_bytes": [6, 15],
                "display_bytes": [6, 14],
                "occurrence_id": "occ",
            }
        ],
    }
    mapping = {"id1": "r1", "id2": "r2"}
    ok, errors = replay.check_contract(record, "E", base, mapping)
    assert ok, errors
    injections = {
        "missed": {**base, "text": "我用OPEN-CODE测试", "applied": []},
        "extra": {**base, "applied": base["applied"] * 2},
        "wrong_target": {
            **base,
            "applied": [{**base["applied"][0], "to": "Other"}],
        },
        "wrong_range": {
            **base,
            "applied": [{**base["applied"][0], "source_bytes": [5, 14]}],
        },
        "wrong_attribution": {
            **base,
            "applied": [{**base["applied"][0], "rule_id": "id2"}],
        },
        "duplicate": {**base, "applied": base["applied"] * 2},
        "truncated_utf8": {**base, "text": "我用Opencode测"},
        "unknown_rule": {
            **base,
            "applied": [{**base["applied"][0], "rule_id": "missing"}],
        },
    }
    for name, response in injections.items():
        ok, _errors = replay.check_contract(record, "E", response, mapping)
        assert not ok, f"injection {name} must fail contract"
    # Timeout/missing failure metrics: not treated as preserved text.
    for response in (None,):
        m = replay.compute_metrics_for_sentence(record | {"intent_edits": [[6, 15, "Opencode"]], "text": "x", "intent_text": "y"}, response, True, True)
        assert m["fn"] == 1 and m["sentence_correct"] == 0


def wrapper_injection_tests() -> None:
    if not REAL_BIN.exists():
        raise AssertionError(f"missing release binary {REAL_BIN}")
    baseline = os.environ.get("BASELINE_BIN")
    if not baseline:
        # Version-only baseline is required by replay; use the current binary.
        baseline = str(REAL_BIN)
    with tempfile.TemporaryDirectory(prefix="s2t-match-mode-inject-") as td:
        root = Path(td)
        data = root / "data"
        write_mini_dataset(data)
        wrapper = root / "wrapper.py"
        wrapper.write_text(WRAPPER, encoding="utf-8")
        wrapper.chmod(wrapper.stat().st_mode | stat.S_IXUSR)
        env = os.environ.copy()
        env["REAL_BIN"] = str(REAL_BIN)
        env["BASELINE_BIN"] = baseline
        for mode in [
            "missed",
            "extra",
            "wrong_target",
            "wrong_range",
            "attribution",
            "duplicate",
            "truncated_utf8",
            "timeout",
            "missing",
        ]:
            env["INJECT_MODE"] = mode
            proc = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_DIR / "replay_match_mode.py"),
                    "--baseline",
                    baseline,
                    "--bin",
                    str(wrapper),
                    "--data",
                    str(data),
                    "--split",
                    "dev",
                    "--group",
                    "B",
                    "--jobs",
                    "1",
                    "--timeout",
                    "0.3",
                    "--json-only",
                ],
                text=True,
                capture_output=True,
                env=env,
                timeout=120,
            )
            assert proc.returncode != 0, f"injection {mode} did not fail replay: {proc.stdout} {proc.stderr}"
            summary = json.loads(proc.stdout)
            result = summary["results"]["B"]
            assert result["contract_failed"] >= 1, f"{mode}: {summary}"
            assert result["failures"], f"{mode}: no failure detail"
            if mode in {"timeout", "missing"}:
                assert result["failures"][0]["reason"] in {"timeout", "exit=0 stderr="} or "exit=" in result["failures"][0]["reason"], result["failures"]


def main() -> int:
    direct_contract_injections()
    wrapper_injection_tests()
    print("test_replay_match_mode: all contract self-tests passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
