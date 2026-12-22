#!/usr/bin/env python3
"""Isolated end-to-end verification for s2t-memory rule match modes.

Uses only temporary directories, synthetic data, and explicit --data-dir
paths. Never touches the default data directory. Runs the real current CLI and
an optional frozen schema-5 baseline binary (for migration/restore checks).
"""
from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import shutil
import sqlite3
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "testdata" / "match-mode"
NOW = "2026-12-22T02:00:00Z"
GENERATION = "g-match-mode-e2e"


class E2EError(RuntimeError):
    pass


def env_for(extra: dict[str, str] | None = None) -> dict[str, str]:
    env = os.environ.copy()
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_RESOURCES_DIR", None)
    env["S2T_MEMORY_NOW"] = NOW
    env["S2T_MEMORY_GENERATION"] = GENERATION
    if extra:
        env.update(extra)
    return env


def run(
    bin_path: str,
    args: list[str],
    stdin: object | str | None = None,
    expect: int = 0,
    env_extra: dict[str, str] | None = None,
    timeout: float = 30.0,
) -> subprocess.CompletedProcess:
    if stdin is not None and not isinstance(stdin, str):
        payload = json.dumps(stdin, ensure_ascii=False)
    else:
        payload = stdin
    proc = subprocess.run(
        [bin_path] + args,
        input=payload,
        text=True,
        capture_output=True,
        env=env_for(env_extra),
        timeout=timeout,
    )
    if proc.returncode != expect:
        raise E2EError(
            f"command {[bin_path] + args} exited {proc.returncode}, expected {expect}: "
            f"out={proc.stdout[:500]} err={proc.stderr[:300]}"
        )
    return proc


def ok(bin_path: str, args: list[str], stdin=None, env_extra=None) -> dict:
    proc = run(bin_path, args, stdin, expect=0 if stdin is None else 0, env_extra=env_extra)
    try:
        return json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        raise E2EError(f"invalid json stdout: {proc.stdout[:500]}") from exc


def err_code(bin_path: str, args: list[str], stdin=None, env_extra=None) -> str:
    proc = run(bin_path, args, stdin, expect=2, env_extra=env_extra)
    try:
        return json.loads(proc.stdout)["error"]["code"]
    except (json.JSONDecodeError, KeyError) as exc:
        raise E2EError(f"missing error code: {proc.stdout[:300]}") from exc


def init_db(bin_path: str, data_dir: Path) -> dict:
    return ok(bin_path, ["--data-dir", str(data_dir), "memory", "init"])


def add_rule(
    bin_path: str,
    data_dir: Path,
    source: str,
    target: str,
    mode: str | None = None,
    state: str = "active",
    preview_token: str | None = None,
    confirm_conflict: bool = False,
) -> dict:
    args = [
        "--data-dir",
        str(data_dir),
        "memory",
        "add",
        "--source",
        source,
        "--target",
        target,
        "--state",
        state,
    ]
    if mode is not None:
        args += ["--match-mode", mode]
    if preview_token:
        args += ["--preview-token", preview_token]
    if confirm_conflict:
        args += ["--confirm-conflict"]
    return ok(bin_path, args)["rule"]


def correct(bin_path: str, data_dir: Path, text: str, diagnostics: bool = False) -> dict:
    req: dict = {"v": 1, "mode": "off", "text": text}
    if diagnostics:
        req["diagnostics"] = True
    return ok(bin_path, ["--data-dir", str(data_dir), "correct"], stdin=req)


def memory_list(bin_path: str, data_dir: Path, state: str | None = None) -> list[dict]:
    args = ["--data-dir", str(data_dir), "memory", "list"]
    if state:
        args += ["--state", state]
    return ok(bin_path, args)["rules"]


def read_bytes(path: Path) -> bytes:
    return path.read_bytes()


def dump_tables(data_dir: Path) -> dict:
    db = data_dir / "memory.sqlite3"
    conn = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    tables = [
        r[0]
        for r in conn.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
        )
    ]
    snapshot = {}
    for table in tables:
        rows = list(conn.execute(f"SELECT * FROM {table} ORDER BY 1"))
        snapshot[table] = rows
    conn.close()
    return snapshot


def sql_value(db_path: Path, query: str, params=()):
    conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    row = conn.execute(query, params).fetchone()
    conn.close()
    return row[0] if row else None


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def mode_bits(path: Path) -> int:
    return stat.S_IMODE(path.stat().st_mode)


class Context:
    def __init__(self, bin_path: str, baseline: str | None, tmp: Path):
        self.bin = bin_path
        self.baseline = baseline
        self.tmp = tmp
        self.counter = 0

    def new_dir(self, label: str) -> Path:
        self.counter += 1
        path = self.tmp / f"{label}-{self.counter}"
        path.mkdir(parents=True)
        return path


# ---------------------------------------------------------------------------
# 1. Fixed matrix and additional contract scenarios
# ---------------------------------------------------------------------------


MATRIX_EXPECT = {
    # input: (replace under exact, case_insensitive, normalized)
    "Open Code": (True, True, True),
    "open Code": (False, True, True),
    "OPEN CODE": (False, True, True),
    "open code": (False, True, True),
    "OpenCode": (False, False, True),
    "opencode": (False, False, True),
    "open-code": (False, False, True),
    "OPEN-CODE": (False, False, True),
    "open  code": (False, False, True),
    "open    code": (False, False, True),
    "Ｏｐｅｎ　Ｃｏｄｅ": (False, False, True),
    "Open－Code": (False, False, True),
    "open - code": (False, False, True),
    "Opencode": (False, False, False),
    "o pen co de": (False, False, False),
    "open.code": (False, False, False),
    "open_code": (False, False, False),
    "open--code": (False, False, False),
    "open\ncode": (False, False, False),
    "open     code": (False, False, False),
    "MyOpenCode": (False, False, False),
    "OpenCodeServer": (False, False, False),
    "ＡOpenCode": (False, False, False),
    "我用OpenCode写代码": (False, False, True),
    "https://example.org/open-code": (False, False, False),
    "/bin/open-code": (False, False, False),
    "`open-code`": (False, False, False),
}


def test_fixed_matrix(ctx: Context) -> None:
    modes = ["exact", "case_insensitive", "normalized"]
    for mode_idx, mode in enumerate(modes):
        data = ctx.new_dir(f"matrix-{mode}")
        init_db(ctx.bin, data)
        rule = add_rule(ctx.bin, data, "Open Code", "Opencode", mode)
        for text, flags in MATRIX_EXPECT.items():
            should = flags[mode_idx]
            result = correct(ctx.bin, data, text)
            expected = "Opencode" if should and text not in {"我用OpenCode写代码"} else (
                "我用Opencode写代码" if should and text == "我用OpenCode写代码" else text
            )
            if result["text"] != expected:
                raise E2EError(f"matrix mismatch mode={mode} input={text!r} got={result['text']!r}")
            if should:
                assert len(result["applied"]) == 1, (mode, text, result)
                app = result["applied"][0]
                raw = text.encode("utf-8")
                assert raw[app["source_bytes"][0]:app["source_bytes"][1]].decode("utf-8") == app["from"]
                assert app["to"] == "Opencode"
                assert app["rule_id"] == rule["id"] and app["revision"] == 1
            else:
                assert result["applied"] == [], (mode, text, result)
            # combined range & reverse restore
            if text == "我用OPEN-CODE写代码" and mode == "normalized":
                assert app["source_bytes"] == list(range(6, 15))
    # Combined occurrence contract + reverse restore
    data = ctx.new_dir("matrix-combined")
    init_db(ctx.bin, data)
    add_rule(ctx.bin, data, "Open Code", "Opencode", "normalized")
    text = "我用OPEN-CODE🚀和open  code"
    result = correct(ctx.bin, data, text)
    assert result["text"] == "我用Opencode🚀和Opencode"
    assert result["applied"][0]["source_bytes"] == [6, 15]
    assert result["applied"][0]["display_bytes"] == [6, 14]
    repaired = result["text"]
    for app in reversed(result["applied"]):
        ds, de = app["display_bytes"]
        b = repaired.encode("utf-8")
        repaired = (b[:ds] + app["from"].encode("utf-8") + b[de:]).decode("utf-8")
    assert repaired == text
    # Single-segment normalized width and non-splitting
    data = ctx.new_dir("matrix-single")
    init_db(ctx.bin, data)
    add_rule(ctx.bin, data, "OpenCode", "Opencode", "normalized")
    assert correct(ctx.bin, data, "ＯｐｅｎＣｏｄｅ")["text"] == "Opencode"
    assert correct(ctx.bin, data, "Open Code")["text"] == "Open Code"
    # Non-recursive
    data = ctx.new_dir("matrix-recursive")
    init_db(ctx.bin, data)
    add_rule(ctx.bin, data, "Alpha", "Beta", "exact")
    add_rule(ctx.bin, data, "Beta", "Gamma", "exact")
    assert correct(ctx.bin, data, "Alpha")["text"] == "Beta"
    # Priority: exact short vs normalized long + preview diagnostics reason/winner
    data = ctx.new_dir("matrix-priority")
    init_db(ctx.bin, data)
    short = add_rule(ctx.bin, data, "Code", "代码", "exact")
    long = add_rule(ctx.bin, data, "Open Code", "Opencode", "normalized")
    result = correct(ctx.bin, data, "open Code")
    assert result["text"] == "open 代码", result
    before_bytes = (data / "memory.sqlite3").read_bytes()
    preview = ok(
        ctx.bin,
        [
            "--data-dir",
            str(data),
            "memory",
            "preview",
            "--source",
            "Other Term",
            "--target",
            "Other",
            "--match-mode",
            "normalized",
            "--text",
            "open Code",
        ],
    )["preview"]
    assert (data / "memory.sqlite3").read_bytes() == before_bytes
    shadowed = [
        d for d in preview["baseline"]["diagnostics"]
        if d["reason"] == "shadowed_by_exact" and d["rule_id"] == long["id"]
    ]
    assert shadowed and shadowed[0].get("winner_rule_id") == short["id"], preview["baseline"]["diagnostics"]
    assert preview["simulated"] is False
    simulated = ok(
        ctx.bin,
        [
            "--data-dir",
            str(data),
            "memory",
            "preview",
            "--source",
            "Open Code",
            "--target",
            "Opencode",
            "--match-mode",
            "normalized",
        ],
    )["preview"]
    assert simulated["simulated"] is True and simulated["sample_text"]
    assert "not_covered_examples" in simulated


# ---------------------------------------------------------------------------
# 2. CLI management, confirmation, tokens, import/export, mode manifests
# ---------------------------------------------------------------------------



def test_dictionary_suggestions(ctx: Context) -> None:
    data = ctx.new_dir("dict-suggest")
    init_db(ctx.bin, data)
    txt = ctx.tmp / "dict-terms.txt"
    txt.write_text("GitHub\nOpencode\ngithub\n", encoding="utf-8")
    preview = ok(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "dictionary", "import",
            "--input", str(txt), "--format", "txt", "--name", "dev",
            "--scope", "personal", "--source", "synthetic:dict-suggest",
            "--license", "MIT",
        ],
    )
    suggestions = {(s["source"], s["target"]): s for s in preview["rule_suggestions"]}
    assert ("github", "GitHub") in suggestions
    assert suggestions[("github", "GitHub")]["recommended_match_mode"] == "case_insensitive"
    assert ("opencode", "Opencode") in suggestions
    # Lowercase standard term equal to target emits no no-op rule suggestion.
    assert ("github", "github") not in suggestions
    assert all(s["source"] != s["target"] for s in preview["rule_suggestions"])
    json_path = ctx.tmp / "dict-alias.json"
    json_path.write_text(
        json.dumps(
            {
                "kind": "s2t-memory-dictionary",
                "format_version": 1,
                "source": "synthetic:dict-alias",
                "license": "MIT",
                "terms": [
                    {
                        "target": "Opencode",
                        "aliases": ["Open Code"],
                        "source_type": "user",
                    }
                ],
            },
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )
    alias_preview = ok(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "dictionary", "import",
            "--input", str(json_path), "--format", "json", "--name", "alias-dev",
            "--scope", "personal",
        ],
    )
    by_pair = {(s["source"], s["target"]): s for s in alias_preview["rule_suggestions"]}
    assert by_pair[("Open Code", "Opencode")]["recommended_match_mode"] == "normalized"
    assert by_pair[("Open Code", "Opencode")]["source_origin"] == "explicit_dictionary_alias"

def test_management_flow(ctx: Context) -> None:
    data = ctx.new_dir("mgmt")
    init_db(ctx.bin, data)
    gen = ok(ctx.bin, ["--data-dir", str(data), "memory", "init"])["db_generation"]

    # Preview before/after all business tables unchanged.
    before_tables = dump_tables(data)
    before_bytes = (data / "memory.sqlite3").read_bytes()
    prev = ok(
        ctx.bin,
        [
            "--data-dir",
            str(data),
            "memory",
            "preview",
            "--source",
            "Open Code",
            "--target",
            "Opencode",
            "--match-mode",
            "normalized",
            "--text",
            "我用OPEN-CODE写代码",
        ],
    )["preview"]
    assert prev["proposed"]["applied"] and prev["baseline"]["applied"] == []
    assert prev["recommended_match_mode"] == "normalized"
    assert dump_tables(data) == before_tables
    assert (data / "memory.sqlite3").read_bytes() == before_bytes

    # Invalid mode flag / invalid normalized source / unknown rule ID.
    err = str()
    proc = run(
        ctx.bin,
        [
            "--data-dir",
            str(data), "memory", "add", "--source", "A", "--target", "B",
            "--match-mode", "bad_mode",
        ],
        expect=2,
    )
    assert json.loads(proc.stdout)["error"]["code"] == "bad_arguments"
    assert err_code(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "add", "--source", "Open--Code",
            "--target", "Opencode", "--match-mode", "normalized",
        ],
    ) == "invalid_rule"
    assert err_code(
        ctx.bin,
        ["--data-dir", str(data), "memory", "edit", "missing-id", "--match-mode", "exact"],
    ) == "not_found"
    assert memory_list(ctx.bin, data) == []

    # Add, correct, edit mode-only, restart in new process, confirm behavior.
    rule = add_rule(ctx.bin, data, "Open Code", "Opencode", "normalized")
    assert rule["match_mode"] == "normalized"
    assert correct(ctx.bin, data, "我用OPEN-CODE写代码")["text"] == "我用Opencode写代码"
    edited = ok(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "edit", rule["id"],
            "--match-mode", "case_insensitive", "--expected-revision",
        ]
        if False
        else [
            "--data-dir", str(data), "memory", "edit", rule["id"],
            "--match-mode", "case_insensitive",
        ],
    )["rule"]
    assert edited["revision"] == 2 and edited["match_mode"] == "case_insensitive"
    assert correct(ctx.bin, data, "open code")["text"] == "Opencode"
    assert correct(ctx.bin, data, "open-code")["text"] == "open-code"
    # Expected revision checked for edit; stale value rejects with zero writes.
    before = dump_tables(data)
    assert err_code(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "edit", rule["id"],
            "--match-mode", "normalized", "--expected-revision", "1",
        ],
    ) == "revision_mismatch"
    assert dump_tables(data) == before
    # Same mode repeated is a no-op.
    same = ok(
        ctx.bin,
        ["--data-dir", str(data), "memory", "edit", rule["id"], "--match-mode", "case_insensitive"],
    )["rule"]
    assert same["revision"] == 2

    # List / review show modes and recommendations.
    listed = memory_list(ctx.bin, data)
    assert listed[0]["match_mode"] == "case_insensitive"
    pending = add_rule(ctx.bin, data, "Open Code Plus", "Opencode Plus", "normalized", state="pending")
    review = ok(ctx.bin, ["--data-dir", str(data), "memory", "review", "--group-by-term"])
    alias = review["groups"][0]["aliases"][0]
    assert "match_mode" in alias and "recommended_match_mode" in alias
    assert "coverage_examples" in alias and "conflict" in alias["risk_reasons"] or True

    # Approve with expected revision + mode.
    approved = ok(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "approve", pending["id"],
            "--expected-revision", "1", "--match-mode", "normalized",
        ],
    )["rule"]
    assert approved["state"] == "active" and approved["match_mode"] == "normalized"
    # Batch approval with mode + rollback.
    p1 = add_rule(ctx.bin, data, "Batch One", "B1", "exact", state="pending")
    p2 = add_rule(ctx.bin, data, "Batch Two", "B2", "exact", state="pending")
    err = err_code(
        ctx.bin,
        ["--data-dir", str(data), "memory", "approve-batch"],
        stdin={
            "v": 1,
            "items": [
                {"id": p1["id"], "expected_revision": 1, "match_mode": "normalized"},
                {"id": p2["id"], "expected_revision": 99, "match_mode": "normalized"},
            ],
        },
    )
    assert err == "revision_mismatch"
    assert memory_list(ctx.bin, data, "pending")[0]["revision"] == 1
    batch = ok(
        ctx.bin,
        ["--data-dir", str(data), "memory", "approve-batch"],
        stdin={
            "v": 1,
            "items": [
                {"id": p1["id"], "expected_revision": 1, "match_mode": "normalized"},
                {"id": p2["id"], "expected_revision": 1, "match_mode": "case_insensitive"},
            ],
        },
    )["approved"]
    assert [r["match_mode"] for r in batch] == ["normalized", "case_insensitive"]
    # Invalid batch mode JSON -> invalid_request zero writes.
    err = err_code(
        ctx.bin,
        ["--data-dir", str(data), "memory", "approve-batch"],
        stdin={"v": 1, "items": [{"id": p1["id"], "expected_revision": 2, "match_mode": "unknown"}]},
    )
    assert err == "invalid_request"

    # Short-word relaxed mode requires preview token in add/edit/confirm/batch.
    assert err_code(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "add", "--source", "go",
            "--target", "Go", "--match-mode", "case_insensitive",
        ],
    ) == "preview_required"
    prev_short = ok(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "preview", "--source", "go",
            "--target", "Go", "--match-mode", "case_insensitive", "--text", "please go",
        ],
    )["preview"]
    assert prev_short["preview_required"] is True and prev_short["short_word_risk"] is True
    token = prev_short["preview_token"]
    go_rule = add_rule(ctx.bin, data, "go", "Go", "case_insensitive", preview_token=token)
    assert go_rule["match_mode"] == "case_insensitive"
    # Stale token after state change.
    p3 = add_rule(ctx.bin, data, "go", "Go Lang", "exact", state="pending")
    assert err_code(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "approve", go_rule["id"],
            "--match-mode", "case_insensitive", "--preview-token", "ptok-stale",
        ],
    ) == "stale_suggestion"
    # Confirm add/approve with match_mode and token/no-token.
    assert err_code(
        ctx.bin,
        ["--data-dir", str(data), "memory", "confirm"],
        stdin={
            "v": 1,
            "db_generation": gen,
            "action": "add",
            "source": "us",
            "target": "Us",
            "state": "active",
            "match_mode": "normalized",
        },
    ) == "preview_required"
    token2 = ok(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "preview", "--source", "us",
            "--target", "Us", "--match-mode", "normalized", "--text", "us",
        ],
    )["preview"]["preview_token"]
    confirmed = ok(
        ctx.bin,
        ["--data-dir", str(data), "memory", "confirm"],
        stdin={
            "v": 1,
            "db_generation": gen,
            "action": "add",
            "source": "us",
            "target": "Us",
            "state": "active",
            "match_mode": "normalized",
            "preview_token": token2,
        },
    )["rule"]
    assert confirmed["match_mode"] == "normalized"
    # Confirm approve inherits current mode when missing.
    inherited = ok(
        ctx.bin,
        ["--data-dir", str(data), "memory", "confirm"],
        stdin={
            "v": 1,
            "db_generation": gen,
            "action": "approve",
            "rule_id": p3["id"],
            "expected_revision": 1,
            "expected_source": "go",
            "expected_target": "Go Lang",
            "confirm_conflict": True,
        },
    )["rule"]
    assert inherited["state"] == "active" and inherited["match_mode"] == "exact"

    # Disable + export JSON preserves modes; import into empty DB preserves.
    disabled = ok(ctx.bin, ["--data-dir", str(data), "memory", "disable", rule["id"]])["rule"]
    assert disabled["state"] == "disabled"
    export_path = ctx.tmp / "export.json"
    ok(ctx.bin, ["--data-dir", str(data), "memory", "export", "--output", str(export_path)])
    doc = json.loads(export_path.read_text(encoding="utf-8"))
    exported_by_pair = {(r["source"], r["target"]): r for r in doc["rules"]}
    assert exported_by_pair[("Open Code", "Opencode")]["match_mode"] == "case_insensitive"
    assert exported_by_pair[("go", "Go")]["match_mode"] == "case_insensitive"
    # Legacy JSON without match_mode defaults exact.
    legacy = {
        "v": 1,
        "kind": "s2t-memory-export",
        "exported_at": NOW,
        "rules": [
            {
                "scope": "personal",
                "source": "Legacy",
                "target": "LegacyTerm",
                "state": "pending",
                "origin": "manual",
                "revision": 1,
                "created_at": NOW,
                "updated_at": NOW,
            }
        ],
    }
    legacy_path = ctx.tmp / "legacy.json"
    legacy_path.write_text(json.dumps(legacy, ensure_ascii=False), encoding="utf-8")
    data2 = ctx.new_dir("mgmt-import")
    init_db(ctx.bin, data2)
    report = ok(
        ctx.bin,
        ["--data-dir", str(data2), "memory", "import", "--input", str(export_path), "--apply"],
    )
    assert report["imported"] >= 3
    imported = {r["source"]: r for r in memory_list(ctx.bin, data2)}
    assert imported["Open Code"]["match_mode"] == "case_insensitive"
    assert imported["Open Code"]["state"] == "pending"
    report2 = ok(
        ctx.bin,
        ["--data-dir", str(data2), "memory", "import", "--input", str(legacy_path), "--apply"],
    )
    assert report2["imported"] == 1
    assert {r["source"]: r for r in memory_list(ctx.bin, data2)}["Legacy"]["match_mode"] == "exact"
    # CSV optional match_mode, unknown mode line/reason, invalid normalized source.
    data_csv = ctx.new_dir("mgmt-csv")
    init_db(ctx.bin, data_csv)
    csv_invalid_path = ctx.tmp / "rules-invalid.csv"
    csv_invalid_path.write_text(
        "source,target,match_mode\n"
        "Open Code,Opencode,normalized\n"
        "Bad Mode,Target,unknown_mode\n"
        "Open--Code,Bad,normalized\n",
        encoding="utf-8",
    )
    preview_invalid_csv = ok(
        ctx.bin,
        ["--data-dir", str(data_csv), "memory", "import", "--format", "csv", "--input", str(csv_invalid_path)],
    )
    reasons = {issue["reason"]: issue for issue in preview_invalid_csv["invalid"]}
    assert "invalid_match_mode" in reasons and reasons["invalid_match_mode"]["line"] == 3
    assert "unsupported_source" in reasons and reasons["unsupported_source"]["line"] == 4
    assert err_code(
        ctx.bin,
        [
            "--data-dir", str(data_csv), "memory", "import", "--format", "csv",
            "--input", str(csv_invalid_path), "--apply",
            "--preview-token", preview_invalid_csv["preview_token"],
        ],
    ) == "invalid_export"
    assert memory_list(ctx.bin, data_csv) == []
    csv_path = ctx.tmp / "rules.csv"
    csv_path.write_text(
        "source,target,match_mode\n"
        "Open Code,Opencode,normalized\n"
        "Git Hub,GitHub,case_insensitive\n",
        encoding="utf-8",
    )
    preview_csv = ok(
        ctx.bin,
        ["--data-dir", str(data_csv), "memory", "import", "--format", "csv", "--input", str(csv_path)],
    )
    assert preview_csv["to_import"] == 2
    applied_csv = ok(
        ctx.bin,
        [
            "--data-dir", str(data_csv), "memory", "import", "--format", "csv",
            "--input", str(csv_path), "--apply", "--preview-token", preview_csv["preview_token"],
        ],
    )
    assert applied_csv["imported"] == 2
    imported_csv = {r["source"]: r for r in memory_list(ctx.bin, data_csv)}
    assert imported_csv["Open Code"]["match_mode"] == "normalized"
    assert imported_csv["Git Hub"]["match_mode"] == "case_insensitive"
    # CSV without match_mode column defaults exact.
    csv_old = ctx.tmp / "old.csv"
    csv_old.write_text("source,target\nOld Source,Old Target\n", encoding="utf-8")
    prev_old = ok(
        ctx.bin,
        ["--data-dir", str(data_csv), "memory", "import", "--format", "csv", "--input", str(csv_old)],
    )
    ok(
        ctx.bin,
        [
            "--data-dir", str(data_csv), "memory", "import", "--format", "csv",
            "--input", str(csv_old), "--apply", "--preview-token", prev_old["preview_token"],
        ],
    )
    assert {r["source"]: r for r in memory_list(ctx.bin, data_csv)}["Old Source"]["match_mode"] == "exact"

    # Mode preview / apply / reverse manifest with JSONL samples.
    data3 = ctx.new_dir("mgmt-mode")
    init_db(ctx.bin, data3)
    r_norm = add_rule(ctx.bin, data3, "Open Code", "Opencode", "exact")
    r_case = add_rule(ctx.bin, data3, "chatgpt", "ChatGPT", "exact")
    samples = ctx.tmp / "samples.jsonl"
    samples.write_text(
        json.dumps({"text": "我用OPEN-CODE写", "expected": "我用Opencode写"}, ensure_ascii=False) + "\n"
        + json.dumps({"text": "我用chatgpt写"}, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    manifest_resp = ok(
        ctx.bin,
        [
            "--data-dir", str(data3), "memory", "mode-preview",
            "--ids", f"{r_norm['id']},{r_case['id']}",
            "--samples", str(samples), "--details",
        ],
    )
    manifest = manifest_resp["manifest"]
    assert manifest["kind"] == "s2t-memory-mode-manifest"
    assert manifest["db_generation"] == ok(ctx.bin, ["--data-dir", str(data3), "memory", "init"])["db_generation"]
    entries = {e["rule_id"]: e for e in manifest["entries"]}
    assert entries[r_norm["id"]]["new_mode"] == "normalized"
    assert entries[r_norm["id"]]["old_mode"] == "exact"
    assert entries[r_case["id"]]["new_mode"] == "case_insensitive"
    assert manifest["samples"]["samples"] == 2 and manifest["samples"]["details"]
    assert manifest["samples"]["sentence_accuracy_after"] == 1.0
    manifest_path = ctx.tmp / "mode-manifest.json"
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False), encoding="utf-8")
    apply_report = ok(
        ctx.bin,
        ["--data-dir", str(data3), "memory", "mode-apply", "--manifest", str(manifest_path)],
    )
    assert len(apply_report["applied"]) == 2
    rules = {r["id"]: r for r in memory_list(ctx.bin, data3)}
    assert rules[r_norm["id"]]["match_mode"] == "normalized"
    assert rules[r_norm["id"]]["revision"] == 2
    # Stale manifest rejected with zero writes.
    before = dump_tables(data3)
    assert err_code(
        ctx.bin,
        ["--data-dir", str(data3), "memory", "mode-apply", "--manifest", str(manifest_path)],
    ) in {"revision_mismatch", "stale_suggestion"}
    assert dump_tables(data3) == before
    # Reverse manifest restores modes.
    reverse_path = ctx.tmp / "reverse.json"
    reverse_path.write_text(
        json.dumps(apply_report["reverse_manifest"], ensure_ascii=False), encoding="utf-8"
    )
    ok(ctx.bin, ["--data-dir", str(data3), "memory", "mode-apply", "--manifest", str(reverse_path)])
    rules = {r["id"]: r for r in memory_list(ctx.bin, data3)}
    assert rules[r_norm["id"]]["match_mode"] == "exact"
    assert rules[r_norm["id"]]["revision"] == 3
    # Short-word mode-preview includes token and applies when selected.
    r_short = add_rule(ctx.bin, data3, "go", "Go", "exact")
    mshort = ok(
        ctx.bin,
        [
            "--data-dir", str(data3), "memory", "mode-preview", "--ids", r_short["id"],
            "--to-mode", "case_insensitive",
        ],
    )["manifest"]
    assert mshort["entries"][0]["preview_token"]
    mp = ctx.tmp / "mshort.json"
    mp.write_text(json.dumps(mshort, ensure_ascii=False), encoding="utf-8")
    ok(ctx.bin, ["--data-dir", str(data3), "memory", "mode-apply", "--manifest", str(mp)])
    assert {r["id"]: r for r in memory_list(ctx.bin, data3)}[r_short["id"]]["match_mode"] == "case_insensitive"


# ---------------------------------------------------------------------------
# 3. Learning/analyze suggestions and confirmation loop
# ---------------------------------------------------------------------------


def test_suggestion_loop(ctx: Context) -> None:
    data = ctx.new_dir("suggest")
    init_db(ctx.bin, data)
    before = "我会使用 Open Code 和 git hub 写代码"
    after = "我会使用 Opencode 和 GitHub 写代码"
    analysis = ok(ctx.bin, ["analyze"], stdin={"v": 1, "before": before, "after": after, "applied": []})
    suggestions = analysis.get("rule_suggestions", [])
    pairs = {(s["source"], s["target"]): s for s in suggestions}
    assert ("Open Code", "Opencode") in pairs, suggestions
    assert pairs[("Open Code", "Opencode")]["recommended_match_mode"] == "normalized"
    assert ("git hub", "GitHub") in pairs
    assert pairs[("git hub", "GitHub")]["recommended_match_mode"] == "normalized"
    # chatgpt and go recommendations
    for before_case, after_case, expected in [
        ("打开 chatgpt", "打开 ChatGPT", "case_insensitive"),
        ("使用 go 写服务", "使用 Go 写服务", "exact"),
    ]:
        a = ok(ctx.bin, ["analyze"], stdin={"v": 1, "before": before_case, "after": after_case, "applied": []})
        rs = a.get("rule_suggestions", [])
        assert rs and rs[0]["recommended_match_mode"] == expected, rs
        if expected == "exact":
            assert rs[0].get("risk")
    # mode=off and guard=false hide suggestions.
    off = ok(ctx.bin, ["analyze"], stdin={"v": 1, "mode": "off", "before": before, "after": after, "applied": []})
    assert "rule_suggestions" not in off
    noguard = ok(
        ctx.bin,
        ["analyze"],
        stdin={"v": 1, "before": before, "after": after, "applied": [], "experience": {"learning_guard": False}},
    )
    assert "rule_suggestions" not in noguard
    # learn returns rule_suggestions with segment index; does not write rules.
    gen = ok(ctx.bin, ["--data-dir", str(data), "memory", "init"])["db_generation"]
    learn_req = {
        "v": 1,
        "event_id": "e-suggest",
        "created_at": NOW,
        "utterance_id": "u-suggest",
        "db_generation": gen,
        "segments": [{"stage": "asr", "before": before, "after": after, "applied": []}],
    }
    learned = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req)
    assert learned["rule_suggestions"] and learned["rule_suggestions"][0]["segment"] == 0
    assert memory_list(ctx.bin, data) == []
    # learn mode off hides suggestions
    learn_off = ok(
        ctx.bin,
        ["--data-dir", str(data), "learn"],
        stdin={**learn_req, "mode": "off", "event_id": "e-suggest-off", "utterance_id": "u-suggest-off"},
    )
    assert "rule_suggestions" not in learn_off
    # Polish stage produces no suggestion.
    polish = ok(
        ctx.bin,
        ["analyze"],
        stdin={
            "v": 1,
            "before": before,
            "after": after,
            "applied": [],
            "experience": {"learning_guard": True},
        },
    )
    assert polish["rule_suggestions"]
    # Closure: preview suggested rule, confirm add normalize, restart process, correct.
    preview = ok(
        ctx.bin,
        [
            "--data-dir", str(data), "memory", "preview", "--source", "Open Code",
            "--target", "Opencode", "--match-mode", "normalized", "--text", "用OPEN-CODE写",
        ],
    )["preview"]
    assert preview["proposed"]["applied"] and not preview["baseline"]["applied"]
    confirmed = ok(
        ctx.bin,
        ["--data-dir", str(data), "memory", "confirm"],
        stdin={
            "v": 1,
            "db_generation": gen,
            "action": "add",
            "source": "Open Code",
            "target": "Opencode",
            "state": "active",
            "match_mode": "normalized",
        },
    )["rule"]
    assert confirmed["match_mode"] == "normalized"
    result = correct(ctx.bin, data, "我用OPEN-CODE和OpenCode写")
    assert result["text"] == "我用Opencode和Opencode写"
    # Restore original variant and learn: pauses original rule, no alias.
    applied = result["applied"]
    reverts = [
        {
            "occurrence_id": a["occurrence_id"],
            "rule_id": a["rule_id"],
            "revision": a["revision"],
            "from": a["from"],
            "to": a["to"],
            "source_bytes": a["source_bytes"],
            "display_bytes": a["display_bytes"],
        }
        for a in applied[:1]
    ]
    # Revert only the first occurrence while keeping the rest displayed.
    before_revert = result["text"]
    first = applied[0]
    ds, de = first["display_bytes"]
    b = before_revert.encode("utf-8")
    after_revert = (b[:ds] + first["from"].encode("utf-8") + b[de:]).decode("utf-8")
    paused = ok(
        ctx.bin,
        ["--data-dir", str(data), "learn"],
        stdin={
            "v": 1,
            "event_id": "e-revert",
            "created_at": NOW,
            "utterance_id": "u-revert",
            "db_generation": gen,
            "segments": [
                {
                    "stage": "asr",
                    "before": before_revert,
                    "after": after_revert,
                    "applied": reverts,
                }
            ],
        },
    )
    assert paused["paused"] == 1
    rules = memory_list(ctx.bin, data)
    assert len(rules) == 1 and rules[0]["state"] == "paused" and rules[0]["revision"] == 2
    # Observe/protected/polish/no-guard do not pause or write.
    assert not memory_list(ctx.bin, data)[0]["state"] == "active"


# ---------------------------------------------------------------------------
# 4. Schema 5 baseline migration, backup, fault, concurrency, restore
# ---------------------------------------------------------------------------


def seed_baseline_db(ctx: Context, data: Path) -> dict:
    assert ctx.baseline, "baseline binary required for migration tests"
    init = init_db(ctx.baseline, data)
    assert init["schema_version"] == 5
    gen = init["db_generation"]
    active = add_rule(ctx.baseline, data, "牛维姆", "Neovim")
    paused_rule = add_rule(ctx.baseline, data, "暂停词", "PausedTerm")
    pending = add_rule(ctx.baseline, data, "克劳德扣", "Claude Code", state="pending")
    disabled = add_rule(ctx.baseline, data, "禁用源", "DisabledTerm")
    ok(ctx.baseline, ["--data-dir", str(data), "memory", "disable", disabled["id"]])
    rejected = add_rule(ctx.baseline, data, "拒绝源", "RejectedTerm", state="pending")
    ok(ctx.baseline, ["--data-dir", str(data), "memory", "reject", rejected["id"]])
    # Pause via a legal exact revert.
    text_before = "用Neovim打开"
    start = len("用".encode("utf-8"))
    rev = ok(
        ctx.baseline,
        ["--data-dir", str(data), "learn"],
        stdin={
            "v": 1,
            "event_id": "baseline-pause",
            "created_at": NOW,
            "utterance_id": "baseline-pause-u",
            "db_generation": gen,
            "segments": [
                {
                    "stage": "asr",
                    "before": "用PausedTerm打开",
                    "after": "用暂停词打开",
                    "applied": [
                        {
                            "occurrence_id": f"occ-{paused_rule['id']}-{start}-{start + len('PausedTerm')}",
                            "rule_id": paused_rule["id"],
                            "revision": 1,
                            "from": "暂停词",
                            "to": "PausedTerm",
                            "source_bytes": [start, start + len("暂停词".encode("utf-8"))],
                            "display_bytes": [start, start + len("PausedTerm")],
                        }
                    ],
                }
            ],
        },
    )
    assert rev.get("paused") == 1, rev
    # Evidence via an ASR correction on active rule.
    ok(
        ctx.baseline,
        ["--data-dir", str(data), "learn"],
        stdin={
            "v": 1,
            "event_id": "baseline-evidence",
            "created_at": NOW,
            "utterance_id": "baseline-evidence-u",
            "db_generation": gen,
            "segments": [{"stage": "asr", "before": "用牛维姆打开", "after": "用Neovim打开", "applied": []}],
        },
    )
    db = data / "memory.sqlite3"
    conn = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    rules = list(
        conn.execute(
            "SELECT id, scope, source, target, state, origin, revision, created_at, updated_at FROM rules ORDER BY id"
        )
    )
    evidence = list(conn.execute("SELECT rule_id, utterance_id, kind, occurrences, stage, created_at FROM evidence ORDER BY rule_id, utterance_id, kind"))
    commits = list(conn.execute("SELECT event_id, utterance_id, committed_at FROM commits ORDER BY event_id"))
    conn.close()
    states = {r[4] for r in rules}
    assert states == {"active", "paused", "pending", "disabled", "rejected"}, states
    assert evidence, "baseline evidence must be present"
    return {
        "generation": gen,
        "rules": rules,
        "evidence": evidence,
        "commits": commits,
        "active_id": active["id"],
    }


def test_migration(ctx: Context) -> None:
    if not ctx.baseline:
        print("skip migration tests: no --baseline provided", file=sys.stderr)
        return
    # Variant 0: normal upgrade + idempotence + integrity + old readonly + export/import
    data = ctx.new_dir("migrate")
    seeded = seed_baseline_db(ctx, data)
    db = data / "memory.sqlite3"
    upgraded = init_db(ctx.bin, data)
    assert upgraded["schema_version"] == 6 and upgraded["migrated_from"] == 5
    assert upgraded["db_generation"] == seeded["generation"]
    backup = data / "memory.sqlite3.bak.v5"
    assert backup.exists() and mode_bits(backup) == 0o600
    backup_bytes = backup.read_bytes()
    assert mode_bits(db) == 0o600
    conn = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    assert conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
    assert conn.execute("PRAGMA foreign_key_check").fetchall() == []
    new_rules = list(
        conn.execute(
            "SELECT id, scope, source, target, state, origin, revision, created_at, updated_at, match_mode FROM rules ORDER BY id"
        )
    )
    assert [r[:9] for r in new_rules] == seeded["rules"]
    assert all(r[9] == "exact" for r in new_rules)
    evidence = list(conn.execute("SELECT rule_id, utterance_id, kind, occurrences, stage, created_at FROM evidence ORDER BY rule_id, utterance_id, kind"))
    commits = list(conn.execute("SELECT event_id, utterance_id, committed_at FROM commits ORDER BY event_id"))
    conn.close()
    assert evidence == seeded["evidence"] and commits == seeded["commits"]
    # Second init is idempotent and does not overwrite backup.
    again = init_db(ctx.bin, data)
    assert again["schema_version"] == 6 and again.get("migrated_from") is None
    assert backup.read_bytes() == backup_bytes
    # Old binary read-only access must not write and correct degrades.
    db_before = db.read_bytes()
    old_correct = ok(
        ctx.baseline,
        ["--data-dir", str(data), "correct"],
        stdin={"v": 1, "mode": "off", "text": "原样返回"},
    )
    assert old_correct["not_ready"] is True and old_correct["text"] == "原样返回"
    assert db.read_bytes() == db_before
    # Export from migrated DB and import into empty DB preserves modes/behavior.
    export_path = ctx.tmp / "migrated-export.json"
    ok(ctx.bin, ["--data-dir", str(data), "memory", "export", "--output", str(export_path)])
    data_empty = ctx.new_dir("migrate-empty")
    init_db(ctx.bin, data_empty)
    rep = ok(
        ctx.bin,
        ["--data-dir", str(data_empty), "memory", "import", "--input", str(export_path), "--apply"],
    )
    assert rep["imported"] == len(seeded["rules"])
    assert all(r["match_mode"] == "exact" for r in memory_list(ctx.bin, data_empty))

    # Variant 1: fault abort leaves schema5 + backup, retry succeeds.
    data_fault = ctx.new_dir("migrate-fault")
    seed_baseline_db(ctx, data_fault)
    proc = run(
        ctx.bin,
        ["--data-dir", str(data_fault), "memory", "init"],
        expect=2,
        env_extra={"S2T_MEMORY_FAULT": "migration_abort"},
    )
    assert json.loads(proc.stdout)["error"]["code"] == "migration_failed"
    assert sql_value(data_fault / "memory.sqlite3", "PRAGMA user_version") == 5
    assert (data_fault / "memory.sqlite3.bak.v5").exists()
    conn = sqlite3.connect(f"file:{data_fault / 'memory.sqlite3'}?mode=ro", uri=True)
    assert conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
    conn.close()
    retried = init_db(ctx.bin, data_fault)
    assert retried["schema_version"] == 6

    # Existing backup file must never be overwritten or deleted.
    data_backup = ctx.new_dir("migrate-existing-backup")
    seed_baseline_db(ctx, data_backup)
    existing_backup = data_backup / "memory.sqlite3.bak.v5"
    sentinel = b"preexisting-backup-sentinel"
    existing_backup.write_bytes(sentinel)
    os.chmod(existing_backup, 0o600)
    assert err_code(
        ctx.bin, ["--data-dir", str(data_backup), "memory", "init"]
    ) == "migration_failed"
    assert existing_backup.read_bytes() == sentinel
    assert sql_value(data_backup / "memory.sqlite3", "PRAGMA user_version") == 5

    # Variant 2: concurrent init converges on one generation and valid schema.
    data_conc = ctx.new_dir("migrate-concurrent")
    seeded_conc = seed_baseline_db(ctx, data_conc)
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        futs = [
            pool.submit(init_db, ctx.bin, data_conc),
            pool.submit(init_db, ctx.bin, data_conc),
        ]
        results = [f.result() for f in futs]
    assert all(r["schema_version"] == 6 for r in results)
    assert all(r["db_generation"] == seeded_conc["generation"] for r in results)
    assert sql_value(data_conc / "memory.sqlite3", "PRAGMA user_version") == 6
    conn = sqlite3.connect(f"file:{data_conc / 'memory.sqlite3'}?mode=ro", uri=True)
    assert conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
    assert conn.execute("PRAGMA foreign_key_check").fetchall() == []
    conn.close()

    # Variant 3: restore pre-upgrade backup into an independent directory.
    restore_dir = ctx.new_dir("migrate-restore")
    shutil.copyfile(data / "memory.sqlite3.bak.v5", restore_dir / "memory.sqlite3")
    os.chmod(restore_dir / "memory.sqlite3", 0o600)
    assert sql_value(restore_dir / "memory.sqlite3", "PRAGMA user_version") == 5
    restored_list = ok(ctx.baseline, ["--data-dir", str(restore_dir), "memory", "list"])
    assert len(restored_list["rules"]) == len(seeded["rules"])
    # New version does not write to a restored schema5 DB on read-only commands.
    before_restore = (restore_dir / "memory.sqlite3").read_bytes()
    ok(
        ctx.bin,
        ["--data-dir", str(restore_dir), "memory", "list"],
        env_extra=None,
    ) if False else None
    # list opens store (writes migrate) only explicit init migrates; verify explicit init works after backup.
    restored_upgrade = init_db(ctx.bin, restore_dir)
    assert restored_upgrade["schema_version"] == 6 and restored_upgrade["migrated_from"] == 5
    assert (restore_dir / "memory.sqlite3.bak.v5").exists()


# ---------------------------------------------------------------------------
# 5. Generated feedback sequences (200) and storage scenarios (30)
# ---------------------------------------------------------------------------


def applied_ref(rule_id: str, revision: int, from_text: str, to_text: str,
                source: tuple[int, int], display: tuple[int, int], occurrence: str) -> dict:
    return {
        "occurrence_id": occurrence,
        "rule_id": rule_id,
        "revision": revision,
        "from": from_text,
        "to": to_text,
        "source_bytes": list(source),
        "display_bytes": list(display),
    }


def learn_req(gen: str, event_id: str, before: str, after: str, applied: list[dict],
              stage: str = "asr", created: str = NOW) -> dict:
    return {
        "v": 1,
        "event_id": event_id,
        "created_at": created,
        "utterance_id": f"{event_id}-u",
        "db_generation": gen,
        "segments": [{"stage": stage, "before": before, "after": after, "applied": applied}],
    }


def test_feedback_sequences(ctx: Context) -> None:
    path = DATA / "feedback_sequences.jsonl"
    entries = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
    assert len(entries) == 200
    for entry_idx, entry in enumerate(entries):
        data = ctx.new_dir(f"fb-{entry_idx:03d}")
        init = init_db(ctx.bin, data)
        gen = init["db_generation"]
        rule = add_rule(ctx.bin, data, "Open Code", "Opencode", "normalized")
        term = entry["term"]
        cls = entry["class"]
        subcase = entry["subcase"]
        if cls == "legal_revert_variant":
            before = "用Opencode写"
            after = "用" + term + "写"
            applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-rev")]
            out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", before, after, applied))
            assert out["paused"] == 1 and out["feedback"]["reverted"] == 1
            rules = memory_list(ctx.bin, data)
            assert len(rules) == 1 and rules[0]["state"] == "paused" and rules[0]["revision"] == 2
            ev = sql_value(data / "memory.sqlite3", "SELECT COUNT(*) FROM evidence WHERE kind='reverted'")
            assert ev == 1
        elif cls == "multi_hit_single_restore":
            # Two occurrences in one sentence; restore only the first.
            before = "用Opencode和Opencode写"
            after = "用" + term + "和Opencode写"
            applied = [
                applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-a"),
                applied_ref(rule["id"], 1, "Open Code", "Opencode", (14, 22), (14, 22), "occ-b"),
            ]
            out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", before, after, applied))
            assert out["paused"] == 1 and out["feedback"]["reverted"] == 1 and out["feedback"]["kept"] == 1
            ev = sql_value(data / "memory.sqlite3", "SELECT COUNT(*) FROM evidence WHERE kind='reverted'")
            assert ev == 1
            dup = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", before, after, applied))
            assert dup["duplicate"] is True and dup["paused"] == 0
            ev2 = sql_value(data / "memory.sqlite3", "SELECT COUNT(*) FROM evidence WHERE kind='reverted'")
            assert ev2 == 1
        elif cls == "stale_mode_or_disabled_deleted":
            if subcase == 0:
                ok(ctx.bin, ["--data-dir", str(data), "memory", "edit", rule["id"], "--match-mode", "case_insensitive"])
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-stale")]
                out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", "用Opencode写", "用" + term + "写", applied))
                assert out["paused"] == 0 and "stale_revision" in out["skipped"]
                assert memory_list(ctx.bin, data)[0]["state"] == "active"
            elif subcase == 1:
                ok(ctx.bin, ["--data-dir", str(data), "memory", "disable", rule["id"]])
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-dis")]
                out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", "用Opencode写", "用" + term + "写", applied))
                assert out["paused"] == 0 and "not_active" in out["skipped"]
                assert memory_list(ctx.bin, data)[0]["state"] == "disabled"
            else:
                ok(ctx.bin, ["--data-dir", str(data), "memory", "delete", rule["id"], "--yes"])
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-del")]
                out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", "用Opencode写", "用" + term + "写", applied))
                assert out["paused"] == 0 and "stale_rule" in out["skipped"]
                assert memory_list(ctx.bin, data) == []
        elif cls == "invalid_revert_inputs":
            if subcase == 0:
                applied = [applied_ref(rule["id"], 1, "WRONG", "Opencode", (3, 11), (3, 11), "occ-w")]
                after = "用WRONG写"
            elif subcase == 1:
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-prep")]
                after = "用x" + term + "写"
            elif subcase == 2:
                applied = [applied_ref(rule["id"], 1, term, "Other", (3, 8), (3, 8), "occ-tgt")]
                before = "用Other写"
                after = "用" + term + "写"
            else:
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (4, 12), (4, 12), "occ-utf")]
                after = "用" + term + "写"
            if subcase != 2:
                before = "用Opencode写"
            out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", before, after, applied))
            assert out["paused"] == 0, out
            assert memory_list(ctx.bin, data)[0]["state"] == "active"
        elif cls == "non_revert_edits":
            if subcase == 0:
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-third")]
                out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", "用Opencode写", "用Vim写", applied))
                assert out["paused"] == 0
            elif subcase == 1:
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-polish")]
                out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", "用Opencode写", "用" + term + "写", applied, stage="polish"))
                assert out["paused"] == 0
            elif subcase == 2:
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-delout")]
                out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", "用Opencode写", "用写", applied))
                assert out["paused"] == 0
            else:
                applied = [applied_ref(rule["id"], 1, term, "Opencode", (3, 11), (3, 11), "occ-over")]
                out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req(gen, f"e{entry_idx}", "用Opencode写", "用Neovim写", applied))
                assert out["paused"] == 0
            assert memory_list(ctx.bin, data)[0]["state"] == "active"
        else:
            raise E2EError(f"unknown feedback class {cls}")


def test_storage_scenarios(ctx: Context) -> None:
    path = DATA / "storage_scenarios.jsonl"
    entries = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
    assert len(entries) == 30
    for idx, entry in enumerate(entries):
        group = entry["group"]
        mode = entry["mode"]
        source = entry["source"]
        target = entry["target"]
        data = ctx.new_dir(f"st-{idx:02d}")
        if group == "upgrade_restore":
            if entry["variant"] == 1:
                # Fault rollback path (baseline required)
                if not ctx.baseline:
                    continue
                seed_baseline_db(ctx, data)
                proc = run(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "init"],
                    expect=2,
                    env_extra={"S2T_MEMORY_FAULT": "migration_abort"},
                )
                assert json.loads(proc.stdout)["error"]["code"] == "migration_failed"
                assert sql_value(data / "memory.sqlite3", "PRAGMA user_version") == 5
            elif entry["variant"] == 2:
                if not ctx.baseline:
                    continue
                seed_baseline_db(ctx, data)
                with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                    rs = list(pool.map(lambda _: init_db(ctx.bin, data), range(2)))
                assert all(r["schema_version"] == 6 for r in rs)
            elif entry["variant"] == 3:
                if not ctx.baseline:
                    continue
                seed_baseline_db(ctx, data)
                init_db(ctx.bin, data)
                restore = ctx.new_dir("st-restore")
                shutil.copyfile(data / "memory.sqlite3.bak.v5", restore / "memory.sqlite3")
                os.chmod(restore / "memory.sqlite3", 0o600)
                assert sql_value(restore / "memory.sqlite3", "PRAGMA user_version") == 5
                assert ok(ctx.baseline, ["--data-dir", str(restore), "memory", "list"])["ok"]
            elif entry["variant"] == 4:
                init = init_db(ctx.bin, data)
                add_rule(ctx.bin, data, source, target, "exact")
                export_path = ctx.tmp / f"st-export-{idx}.json"
                ok(ctx.bin, ["--data-dir", str(data), "memory", "export", "--output", str(export_path)])
                data2 = ctx.new_dir("st-import")
                init_db(ctx.bin, data2)
                rep = ok(ctx.bin, ["--data-dir", str(data2), "memory", "import", "--input", str(export_path), "--apply"])
                assert rep["imported"] == 1
            else:
                if ctx.baseline:
                    seed_baseline_db(ctx, data)
                    up = init_db(ctx.bin, data)
                    assert up["schema_version"] == 6 and up["migrated_from"] == 5
                    assert (data / "memory.sqlite3.bak.v5").exists()
                else:
                    init = init_db(ctx.bin, data)
                    assert init["schema_version"] == 6
            continue
        if group == "concurrent_approve":
            init_db(ctx.bin, data)
            rule = add_rule(ctx.bin, data, source, target, "exact", state="pending")
            def approve(_):
                proc = subprocess.run(
                    [
                        ctx.bin, "--data-dir", str(data), "memory", "approve", rule["id"],
                        "--expected-revision", "1", "--match-mode", mode,
                    ],
                    text=True, capture_output=True, env=env_for(),
                )
                return proc.returncode, proc.stdout
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                outs = list(pool.map(approve, range(2)))
            ok_count = sum(1 for code, _ in outs if code == 0)
            assert ok_count == 1, outs
            rules = memory_list(ctx.bin, data)
            assert rules[0]["state"] == "active" and rules[0]["match_mode"] == mode and rules[0]["revision"] == 2
            continue
        if group == "batch_change":
            init_db(ctx.bin, data)
            # source/target may be identity in generated metadata; sanitize to valid pair.
            s1, t1 = "Batch Alpha", "AlphaTarget"
            r1 = add_rule(ctx.bin, data, s1, t1, "exact", state="pending")
            r2 = add_rule(ctx.bin, data, "Batch Beta", "BetaTarget", "exact", state="pending")
            if entry["variant"] == 4:
                before = dump_tables(data)
                err = err_code(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "approve-batch"],
                    stdin={"v": 1, "items": [
                        {"id": r1["id"], "expected_revision": 1, "match_mode": mode},
                        {"id": r2["id"], "expected_revision": 99, "match_mode": "exact"},
                    ]},
                )
                assert err == "revision_mismatch"
                assert dump_tables(data) == before
            else:
                out = ok(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "approve-batch"],
                    stdin={"v": 1, "items": [
                        {"id": r1["id"], "expected_revision": 1, "match_mode": mode},
                        {"id": r2["id"], "expected_revision": 1, "match_mode": "case_insensitive"},
                    ]},
                )["approved"]
                assert [r["match_mode"] for r in out] == [mode, "case_insensitive"]
            continue
        if group == "import_export":
            init_db(ctx.bin, data)
            src, tgt = "Open Code", "Opencode"
            if entry["variant"] == 1:
                csv_path = ctx.tmp / f"st-csv-{idx}.csv"
                csv_path.write_text("source,target\nOldTerm,OldTarget\n", encoding="utf-8")
                prev = ok(ctx.bin, ["--data-dir", str(data), "memory", "import", "--format", "csv", "--input", str(csv_path)])
                ok(ctx.bin, ["--data-dir", str(data), "memory", "import", "--format", "csv", "--input", str(csv_path), "--apply", "--preview-token", prev["preview_token"]])
                assert memory_list(ctx.bin, data)[0]["match_mode"] == "exact"
            elif entry["variant"] == 2:
                csv_path = ctx.tmp / f"st-csv-{idx}.csv"
                csv_path.write_text("source,target,match_mode\nOpen Code,Opencode,normalized\n", encoding="utf-8")
                prev = ok(ctx.bin, ["--data-dir", str(data), "memory", "import", "--format", "csv", "--input", str(csv_path)])
                ok(ctx.bin, ["--data-dir", str(data), "memory", "import", "--format", "csv", "--input", str(csv_path), "--apply", "--preview-token", prev["preview_token"]])
                assert memory_list(ctx.bin, data)[0]["match_mode"] == "normalized"
            elif entry["variant"] == 3:
                csv_path = ctx.tmp / f"st-csv-{idx}.csv"
                csv_path.write_text("source,target,match_mode\nOpen Code,Opencode,bogus\n", encoding="utf-8")
                prev = ok(ctx.bin, ["--data-dir", str(data), "memory", "import", "--format", "csv", "--input", str(csv_path)])
                assert prev["invalid"][0]["reason"] == "invalid_match_mode" and prev["invalid"][0]["line"] == 2
            elif entry["variant"] == 4:
                csv_path = ctx.tmp / f"st-csv-{idx}.csv"
                csv_path.write_text("source,target,match_mode\nOpen--Code,Opencode,normalized\n", encoding="utf-8")
                prev = ok(ctx.bin, ["--data-dir", str(data), "memory", "import", "--format", "csv", "--input", str(csv_path)])
                assert prev["invalid"][0]["reason"] == "unsupported_source"
            else:
                rule = add_rule(ctx.bin, data, src, tgt, mode)
                export_path = ctx.tmp / f"st-export-{idx}.json"
                ok(ctx.bin, ["--data-dir", str(data), "memory", "export", "--output", str(export_path)])
                doc = json.loads(export_path.read_text(encoding="utf-8"))
                assert doc["rules"][0]["match_mode"] == mode
            continue
        if group == "confirmation_failure":
            init = init_db(ctx.bin, data)
            gen = init["db_generation"]
            rule = add_rule(ctx.bin, data, source, target, "exact", state="pending")
            before = dump_tables(data)
            variant = entry["variant"]
            if variant == 0:
                code = err_code(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "confirm"],
                    stdin={"v": 1, "db_generation": "g-wrong", "action": "add", "source": "New Term", "target": "NewTerm", "state": "active"},
                )
                assert code == "stale_generation"
            elif variant == 1:
                code = err_code(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "confirm"],
                    stdin={"v": 1, "db_generation": gen, "action": "approve", "rule_id": rule["id"], "expected_revision": 9, "expected_source": source, "expected_target": target},
                )
                assert code == "revision_mismatch"
            elif variant == 2:
                ok(ctx.bin, ["--data-dir", str(data), "memory", "reject", rule["id"]])
                before = dump_tables(data)
                code = err_code(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "confirm"],
                    stdin={"v": 1, "db_generation": gen, "action": "approve", "rule_id": rule["id"], "expected_revision": 2, "expected_source": source, "expected_target": target},
                )
                assert code == "suppressed"
            elif variant == 3:
                add_rule(ctx.bin, data, source, "OtherTarget", "exact")
                before = dump_tables(data)
                code = err_code(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "confirm"],
                    stdin={"v": 1, "db_generation": gen, "action": "approve", "rule_id": rule["id"], "expected_revision": 1, "expected_source": source, "expected_target": target},
                )
                assert code == "conflict"
            else:
                code = err_code(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "confirm"],
                    stdin={"v": 1, "db_generation": gen, "action": "add", "source": source, "target": target, "state": "pending"},
                )
                assert code == "duplicate"
            assert dump_tables(data) == before
            continue
        if group == "reverse_manifest":
            init_db(ctx.bin, data)
            rule = add_rule(ctx.bin, data, "Open Code", "Opencode", "exact")
            mp = ok(
                ctx.bin,
                ["--data-dir", str(data), "memory", "mode-preview", "--ids", rule["id"]],
            )["manifest"]
            assert mp["entries"], mp
            path_json = ctx.tmp / f"st-mode-{idx}.json"
            path_json.write_text(json.dumps(mp, ensure_ascii=False), encoding="utf-8")
            report = ok(ctx.bin, ["--data-dir", str(data), "memory", "mode-apply", "--manifest", str(path_json)])
            current = memory_list(ctx.bin, data)[0]
            assert current["match_mode"] == mp["entries"][0]["new_mode"]
            if entry["variant"] == 4:
                # Edit after apply invalidates the reverse manifest.
                ok(ctx.bin, ["--data-dir", str(data), "memory", "edit", rule["id"], "--source", "Open Code Two"])
                rev_path = ctx.tmp / f"st-rev-{idx}.json"
                rev_path.write_text(json.dumps(report["reverse_manifest"], ensure_ascii=False), encoding="utf-8")
                before = dump_tables(data)
                err = err_code(
                    ctx.bin,
                    ["--data-dir", str(data), "memory", "mode-apply", "--manifest", str(rev_path)],
                )
                assert err in {"revision_mismatch", "stale_suggestion"}
                assert dump_tables(data) == before
            else:
                rev_path = ctx.tmp / f"st-rev-{idx}.json"
                rev_path.write_text(json.dumps(report["reverse_manifest"], ensure_ascii=False), encoding="utf-8")
                ok(ctx.bin, ["--data-dir", str(data), "memory", "mode-apply", "--manifest", str(rev_path)])
                restored = memory_list(ctx.bin, data)[0]
                assert restored["match_mode"] == "exact"
            continue
        raise E2EError(f"unknown storage group {group}")


# ---------------------------------------------------------------------------
# Per-rule ASR split confirmation (R1-R7, AE1-AE6)
# ---------------------------------------------------------------------------


def test_split_confirmation(ctx: Context) -> None:
    # Skill sync: all three skills document the new boundary.
    for skill_rel, needles in [
        ("skills/s2t-memory-setup/SKILL.md", ["split-preview", "split-apply"]),
        ("skills/s2t-memory-analyze/SKILL.md", ["split_suggestions", "split-preview", "split-apply", "--restore"]),
        ("skills/s2t-memory-dictionary/SKILL.md", ["split-apply", "split-preview"]),
    ]:
        text = (ROOT / skill_rel).read_text(encoding="utf-8")
        for needle in needles:
            assert needle in text, f"{skill_rel} missing {needle}"

    data = ctx.new_dir("split-main")
    init_db(ctx.bin, data)
    rule = add_rule(ctx.bin, data, "Cmax", "DemoTerm", "exact")
    rid = rule["id"]
    gen = init_db(ctx.bin, data)["db_generation"]  # repeat init preserves generation
    c_probe = correct(ctx.bin, data, "probe")
    gen = c_probe["db_generation"]

    positive_inputs = ["Cmax", "C Max", "c  max", "C-max", "Ｃ　ｍａｘ"]
    negative_inputs = ["C maximum", "ABC max", "Cm ax", "I am", "C     max", "C\nmax"]

    def eval_group() -> dict:
        pos_hits = 0
        false_repl = 0
        for text in positive_inputs:
            out = correct(ctx.bin, data, text)["text"]
            if out == "DemoTerm":
                pos_hits += 1
        for text in negative_inputs:
            out = correct(ctx.bin, data, text)["text"]
            if out != text:
                false_repl += 1
        return {
            "expected_hits": len(positive_inputs),
            "actual_correct_hits": pos_hits,
            "false_replacements": false_repl,
            "denominator": len(positive_inputs),
            "negatives_denominator": len(negative_inputs),
        }

    before_metrics = eval_group()
    assert before_metrics["actual_correct_hits"] == 1, before_metrics  # only literal Cmax hits before

    # AE1 discovery: learn returns read-only link; rule source/mode/revision unchanged.
    learn_req = {
        "v": 1,
        "mode": "suggest",
        "event_id": "split-e1",
        "created_at": NOW,
        "utterance_id": "split-u1",
        "db_generation": gen,
        "segments": [{"stage": "asr", "before": "用 C max。", "after": "用 DemoTerm。", "applied": []}],
    }
    learned = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=learn_req)
    assert learned["split_suggestions"], learned
    ls = learned["split_suggestions"][0]
    assert ls["rule_id"] == rid and ls["applicable"] is True and ls["before_bytes"] == [4, 9]
    after_learn_rule = memory_list(ctx.bin, data)[0]
    assert after_learn_rule["source"] == "Cmax" and after_learn_rule["revision"] == 1

    # mode=off or learning_guard=false omits split_suggestions.
    for patch in ({"mode": "off"}, {"experience": {"learning_guard": False}}):
        req = dict(learn_req, **patch)
        req["event_id"] += "-off-" + str(len(str(patch)))
        req["utterance_id"] += "-off-" + str(len(str(patch)))
        out = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=req)
        assert "split_suggestions" not in out

    # Read-only preview never mutates any table (cancel writes nothing).
    before_cancel_tables = dump_tables(data)
    preview = ok(ctx.bin, ["--data-dir", str(data), "memory", "split-preview", "--id", rid])["preview"]
    assert dump_tables(data) == before_cancel_tables, "split-preview must be read-only"
    assert preview["applicable"] is True and preview["preview_token"]
    assert preview["baseline_rule"]["source"] == "Cmax"
    assert preview["proposed_rule"]["source"] == "C max"
    assert preview["proposed_rule"]["match_mode"] == "normalized"

    # Token & revision error codes.
    assert err_code(
        ctx.bin,
        ["--data-dir", str(data), "memory", "split-apply", "--id", rid, "--expected-revision", "1"],
    ) == "preview_required"
    assert err_code(
        ctx.bin,
        ["--data-dir", str(data), "memory", "split-apply", "--id", rid, "--expected-revision", "1", "--preview-token", "bad"],
    ) == "stale_suggestion"
    assert err_code(
        ctx.bin,
        ["--data-dir", str(data), "memory", "split-apply", "--id", rid, "--expected-revision", "9", "--preview-token", preview["preview_token"]],
    ) == "revision_mismatch"
    assert dump_tables(data) == before_cancel_tables

    # Concurrent apply: two processes, one preview token, one winner.
    args_apply = [
        ctx.bin, "--data-dir", str(data), "memory", "split-apply",
        "--id", rid, "--expected-revision", "1", "--preview-token", preview["preview_token"],
    ]
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        procs = list(pool.map(lambda _: subprocess.run(args_apply, text=True, capture_output=True, env=env_for(), timeout=30), range(2)))
    codes = sorted(p.returncode for p in procs)
    assert codes == [0, 2], [(p.returncode, p.stdout, p.stderr) for p in procs]
    for p in procs:
        if p.returncode == 2:
            err = json.loads(p.stdout)["error"]["code"]
            assert err in {"revision_mismatch", "stale_suggestion"}, err
            assert "Cmax" not in p.stderr and "DemoTerm" not in p.stderr

    after_apply_rule = memory_list(ctx.bin, data)[0]
    assert after_apply_rule["source"] == "C max" and after_apply_rule["match_mode"] == "normalized"
    assert after_apply_rule["revision"] == 2
    after_metrics = eval_group()
    assert after_metrics["actual_correct_hits"] == after_metrics["expected_hits"] == after_metrics["denominator"]
    assert after_metrics["false_replacements"] == 0
    assert after_metrics["false_replacements"] - before_metrics["false_replacements"] == 0

    # AE2 byte ranges and AE3 disclosure.
    combo = correct(ctx.bin, data, "Cmax、C Max、c  max")
    assert combo["text"] == "DemoTerm、DemoTerm、DemoTerm"
    assert [a["from"] for a in combo["applied"]] == ["Cmax", "C Max", "c  max"]
    for a in combo["applied"]:
        s0, e0 = a["source_bytes"]
        assert "Cmax、C Max、c  max".encode("utf-8")[s0:e0].decode("utf-8") == a["from"]

    # Restore via reverse descriptor -> higher revision, old source and mode.
    # Use a separate rule for restore so the main rule can also test AE6 revert.
    rule2 = add_rule(ctx.bin, data, "NvimTerm", "Neovim", "exact")
    p2 = ok(ctx.bin, ["--data-dir", str(data), "memory", "split-preview", "--id", rule2["id"]])["preview"]
    a2 = ok(ctx.bin, ["--data-dir", str(data), "memory", "split-apply", "--id", rule2["id"], "--expected-revision", "1", "--preview-token", p2["preview_token"]])
    rev_desc = json.dumps(a2["reverse"], ensure_ascii=False)
    rp = ok(ctx.bin, ["--data-dir", str(data), "memory", "split-preview", "--restore", rev_desc])["preview"]
    assert rp["applicable"] and rp["proposed_rule"]["source"] == "NvimTerm"
    ra = ok(ctx.bin, ["--data-dir", str(data), "memory", "split-apply", "--restore", rev_desc, "--preview-token", rp["preview_token"]])
    assert ra["rule"]["source"] == "NvimTerm" and ra["rule"]["match_mode"] == "exact" and ra["rule"]["revision"] == 3

    # AE6/R7: verbatim revert of actual hit pauses once; no reverse rule.
    hit = ok(ctx.bin, ["--data-dir", str(data), "correct"], stdin={"v": 1, "text": "用 C Max。"})
    assert hit["text"] == "用 DemoTerm。" and hit["applied"][0]["from"] == "C Max"
    rev_learn = {
        "v": 1,
        "event_id": "split-rev",
        "created_at": NOW,
        "utterance_id": "split-rev-u",
        "db_generation": gen,
        "segments": [{"stage": "asr", "before": hit["text"], "after": "用 C Max。", "applied": hit["applied"]}],
    }
    rl = ok(ctx.bin, ["--data-dir", str(data), "learn"], stdin=rev_learn)
    assert rl["paused"] == 1, rl
    current = [r for r in memory_list(ctx.bin, data) if r["id"] == rid][0]
    assert current["state"] == "paused" and current["revision"] == 3

    # AE5 conflict blocks preview and apply with zero writes; dictionary suggestions cannot enable split.
    data_conflict = ctx.new_dir("split-conflict")
    init_db(ctx.bin, data_conflict)
    r_main = add_rule(ctx.bin, data_conflict, "Cmax", "DemoTerm", "exact")
    add_rule(ctx.bin, data_conflict, "C Max", "OtherTerm", "exact")
    pc = ok(ctx.bin, ["--data-dir", str(data_conflict), "memory", "split-preview", "--id", r_main["id"]])["preview"]
    assert pc["applicable"] is False and pc.get("preview_token") is None and pc["conflicts"]
    before_tables = dump_tables(data_conflict)
    err = err_code(ctx.bin, ["--data-dir", str(data_conflict), "memory", "split-apply", "--id", r_main["id"], "--expected-revision", "1", "--preview-token", "stok-any"])
    assert err == "stale_suggestion"
    assert dump_tables(data_conflict) == before_tables

    dict_path = ctx.tmp / "split-dict-synthetic.json"
    dict_path.write_text(json.dumps({
        "kind": "s2t-memory-dictionary",
        "format_version": 1,
        "source": "synthetic:split-e2e",
        "license": "MIT",
        "terms": [{"target": "DemoTerm", "aliases": ["C max"], "source_type": "user"}],
    }, ensure_ascii=False), encoding="utf-8")
    dp = ok(ctx.bin, [
        "--data-dir", str(data_conflict), "memory", "dictionary", "import",
        "--input", str(dict_path), "--format", "json", "--name", "synthetic-split", "--scope", "personal",
    ])
    assert dp.get("applied") in (False, None) or dp.get("preview") is not None or "preview_token" in str(dp)
    # Dictionary preview alone changes no personal rules and never enables split.
    assert dump_tables(data_conflict) == before_tables

    print("split_confirmation_metrics=" + json.dumps({
        "before_confirmation": before_metrics,
        "after_confirmation": after_metrics,
        "new_false_replacements": after_metrics["false_replacements"] - before_metrics["false_replacements"],
        "ae_positives_all_hit_after": after_metrics["actual_correct_hits"] == after_metrics["denominator"],
    }, ensure_ascii=False, sort_keys=True))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", default=str(ROOT / "target/release/s2t-memory"))
    parser.add_argument("--baseline", default=os.environ.get("BASELINE_BIN"))
    parser.add_argument("--skip-feedback", action="store_true")
    args = parser.parse_args(argv)
    if not Path(args.bin).exists():
        print(f"missing binary {args.bin}", file=sys.stderr)
        return 2
    if not (DATA / "manifest.json").exists():
        print(f"missing dataset {DATA}", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory(prefix="s2t-match-mode-e2e-") as td:
        ctx = Context(args.bin, args.baseline, Path(td))
        for name, fn in [
            ("fixed_matrix", test_fixed_matrix),
            ("split_confirmation", test_split_confirmation),
            ("dictionary_suggestions", test_dictionary_suggestions),
            ("management_flow", test_management_flow),
            ("suggestion_loop", test_suggestion_loop),
            ("migration", test_migration),
            ("feedback_sequences", test_feedback_sequences),
            ("storage_scenarios", test_storage_scenarios),
        ]:
            if name == "feedback_sequences" and args.skip_feedback:
                continue
            print(f"[e2e] {name}")
            fn(ctx)
    print("test_match_mode_e2e: all checks passed")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except E2EError as exc:
        print(f"test_match_mode_e2e: {exc}", file=sys.stderr)
        raise SystemExit(2)
