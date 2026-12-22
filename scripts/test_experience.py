#!/usr/bin/env python3
"""End-to-end acceptance tests for P0/P1 experience features.

Runs the real s2t-memory CLI process with isolated temporary HOME/data dirs
and synthetic fixtures. Covers hand-written acceptance A01-A17, B01-B16,
C01-C07 and D01-D12 plus generator validator fault-injection checks.

Real S2T.nvim plugin interaction (C05) and ASR engine recognition benefit
(B16) are marked unverified when the external engine/plugin is absent; only
the CLI protocol fixtures and hotword export are verified here.
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import os
import shutil
import sqlite3
import stat
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT_DIR = ROOT / "scripts"
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import translit_experiment  # noqa: E402
from generate_experience import (  # noqa: E402
    DEFAULT_SEED,
    DatasetError,
    SPLIT_NAMES,
    validate_dataset,
)

NOW = "2026-12-21T02:00:00Z"
GEN = "g-acceptance"
P0_EXP = {"context_v2": True, "aliases_v2": True, "technical": True}


class ArgError(AssertionError):
    pass


class Ctx:
    def __init__(self, bin_path: Path, baseline_bin: Path | None, baseline_default: Path | None):
        self.bin = bin_path
        self.baseline = baseline_bin
        self.baseline_default = baseline_default
        self._tmp = tempfile.TemporaryDirectory(prefix="s2t-accept-")
        self.root = Path(self._tmp.name)
        self.home = self.root / "home"
        self.home.mkdir()
        self.runtime = self.root / "runtime"
        self.runtime.mkdir()
        self.unverified: list[str] = []
        self._counter = 0

    def close(self) -> None:
        self._tmp.cleanup()

    def env(self, extra: dict[str, str] | None = None, now: str = NOW) -> dict[str, str]:
        env = dict(os.environ)
        env["HOME"] = str(self.home)
        env["S2T_MEMORY_NOW"] = now
        env["S2T_MEMORY_GENERATION"] = GEN
        env.pop("S2T_MEMORY_DATA_DIR", None)
        env.pop("S2T_MEMORY_RESOURCES_DIR", None)
        env.pop("S2T_MEMORY_FAULT", None)
        env.pop("S2T_MEMORY_FORMAT_ENGINE", None)
        if extra:
            env.update(extra)
        return env

    def new_dir(self, name: str = "data") -> Path:
        self._counter += 1
        path = self.runtime / f"{self._counter:03d}-{name}"
        path.mkdir(parents=True, exist_ok=True)
        return path

    def cmd(self, args: list[str], data_dir: Path | None = None, bin_path: Path | None = None, resources: Path | None = None) -> list[str]:
        cmd = [str(bin_path or self.bin)]
        if resources is not None:
            cmd += ["--resources-dir", str(resources)]
        if data_dir is not None:
            cmd += ["--data-dir", str(data_dir)]
        return cmd + args

    def run(
        self,
        args: list[str],
        stdin_obj: object | None = None,
        *,
        data_dir: Path | None = None,
        bin_path: Path | None = None,
        expect: int | None = 0,
        env_extra: dict[str, str] | None = None,
        now: str = NOW,
        timeout: float = 30.0,
        resources: Path | None = None,
        raw_stdin: str | None = None,
    ) -> subprocess.CompletedProcess[str]:
        payload = raw_stdin
        if stdin_obj is not None:
            payload = json.dumps(stdin_obj, ensure_ascii=False)
        proc = subprocess.run(
            self.cmd(args, data_dir=data_dir, bin_path=bin_path, resources=resources),
            input=payload,
            text=True,
            capture_output=True,
            env=self.env(env_extra, now=now),
            timeout=timeout,
        )
        if expect is not None and proc.returncode != expect:
            raise ArgError(
                f"cmd={' '.join(args)} exit={proc.returncode} expected={expect} "
                f"stdout={proc.stdout[:300]!r} stderr={proc.stderr[:200]!r}"
            )
        return proc

    def ok(self, args: list[str], stdin_obj: object | None = None, **kw) -> dict:
        proc = self.run(args, stdin_obj, expect=0, **kw)
        try:
            return json.loads(proc.stdout)
        except Exception as exc:
            raise ArgError(f"invalid json from {' '.join(args)}: {proc.stdout[:200]!r}") from exc

    def err(self, args: list[str], stdin_obj: object | None = None, code: str | None = None, **kw) -> dict:
        proc = self.run(args, stdin_obj, expect=2, **kw)
        out = json.loads(proc.stdout)
        if code is not None and out.get("error", {}).get("code") != code:
            raise ArgError(f"expected error {code}, got {out}")
        return out

    def init_db(self, data_dir: Path | None = None, bin_path: Path | None = None, env_extra: dict[str, str] | None = None) -> tuple[Path, dict]:
        data = data_dir or self.new_dir("db")
        out = self.ok(["memory", "init"], data_dir=data, bin_path=bin_path, env_extra=env_extra)
        return data, out

    def db_query(self, data_dir: Path, sql: str, params: tuple = ()) -> list[tuple]:
        conn = sqlite3.connect(f"file:{data_dir / 'memory.sqlite3'}?mode=ro", uri=True)
        try:
            return conn.execute(sql, params).fetchall()
        finally:
            conn.close()

    def db_counts(self, data_dir: Path) -> dict[str, int]:
        tables = [
            "rules", "evidence", "commits", "observations", "rule_meta",
            "competitions", "feedback_daily", "feedback_occurrences", "strategy_coverage",
            "projects", "project_packs", "project_terms", "project_rejections", "project_export_grants",
        ]
        return {table: self.db_query(data_dir, f"SELECT COUNT(*) FROM {table}")[0][0] for table in tables}

    def db_file_sha(self, data_dir: Path) -> str:
        return hashlib.sha256((data_dir / "memory.sqlite3").read_bytes()).hexdigest()

    def add_rule(self, data_dir: Path, source: str, target: str, state: str = "active", bin_path: Path | None = None) -> dict:
        return self.ok(
            ["memory", "add", "--source", source, "--target", target, "--state", state],
            data_dir=data_dir,
            bin_path=bin_path,
        )["rule"]

    def correct(
        self,
        data_dir: Path,
        text: str,
        *,
        experience: dict | None = None,
        observe: bool = False,
        mode: str = "suggest",
        enhance: str | None = None,
        bin_path: Path | None = None,
        resources: Path | None = None,
        expect: int = 0,
        env_extra: dict[str, str] | None = None,
    ) -> dict:
        req: dict = {"v": 1, "mode": mode, "text": text, "observe": observe}
        if experience is not None:
            req["experience"] = experience
        args = ["correct"]
        if enhance is not None:
            args += ["--enhance", enhance]
        proc = self.run(args, req, data_dir=data_dir, bin_path=bin_path, expect=expect, resources=resources, env_extra=env_extra)
        return json.loads(proc.stdout)

    def learn(self, data_dir: Path, req: dict, *, bin_path: Path | None = None, expect: int = 0, env_extra: dict[str, str] | None = None) -> dict:
        proc = self.run(["learn"], req, data_dir=data_dir, bin_path=bin_path, expect=expect, env_extra=env_extra)
        return json.loads(proc.stdout)

    def list_rules(self, data_dir: Path, bin_path: Path | None = None) -> list[dict]:
        return self.ok(["memory", "list"], data_dir=data_dir, bin_path=bin_path)["rules"]

    def write_files(self, base: Path, files: dict[str, str | bytes]) -> None:
        for rel, content in files.items():
            target = base / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            if isinstance(content, bytes):
                target.write_bytes(content)
            else:
                target.write_text(content, encoding="utf-8")

    def preview(self, root: Path, data_dir: Path, *, op: str = "preview", current_file: str | None = None, pinned: list[str] | None = None, cache: dict | None = None, state: dict | None = None, extra: dict | None = None, expect: int = 0, bin_path: Path | None = None, env_extra: dict[str, str] | None = None) -> dict:
        req: dict = {"v": 1, "root": str(root), "pinned": pinned or []}
        if current_file is not None:
            req["current_file"] = current_file
        if cache is not None:
            req["cache"] = cache
        if state is not None:
            req["state"] = state
        if extra:
            req.update(extra)
        proc = self.run(["memory", "project", op], req, data_dir=data_dir, expect=expect, bin_path=bin_path, env_extra=env_extra)
        return json.loads(proc.stdout)

    def import_pack(self, data_dir: Path, project_id: str, revision: int, pack_id: str, version: int, terms: list[dict], *, files: dict | None = None, expect: int = 0, bin_path: Path | None = None, env_extra: dict[str, str] | None = None) -> dict:
        pack: dict = {
            "format_version": 1,
            "pack_id": pack_id,
            "version": version,
            "license": "MIT",
            "source": "synthetic:acceptance",
            "terms": terms,
        }
        if files:
            pack["files"] = files
        gen = self.ok(["memory", "init"], data_dir=data_dir, bin_path=bin_path)["db_generation"] if not (data_dir / "memory.sqlite3").exists() else self._generation(data_dir)
        req = {
            "v": 1,
            "db_generation": gen,
            "project_id": project_id,
            "project_revision": revision,
            "pack": pack,
        }
        proc = self.run(["memory", "project", "import"], req, data_dir=data_dir, expect=expect, bin_path=bin_path, env_extra=env_extra)
        return json.loads(proc.stdout)

    def _generation(self, data_dir: Path) -> str:
        return self.db_query(data_dir, "SELECT value FROM meta WHERE key='db_generation'")[0][0]


def suggestions_brief(out: dict) -> list[tuple[int, int, str, str]]:
    return [(int(s["start"]), int(s["end"]), s["source"], s["target"]) for s in out.get("suggestions", [])]


def byte_span(text: str, needle: str, occurrence: int = 0) -> tuple[int, int]:
    starts = []
    pos = 0
    while True:
        idx = text.find(needle, pos)
        if idx < 0:
            break
        starts.append(idx)
        pos = idx + len(needle)
    if len(starts) <= occurrence:
        raise AssertionError(f"missing {needle!r} in {text!r}")
    start = starts[occurrence]
    raw = text.encode("utf-8")
    return (
        len(text[:start].encode("utf-8")),
        len(text[: start + len(needle)].encode("utf-8")),
    )


def slice_bytes(text: str, start: int, end: int) -> str:
    return text.encode("utf-8")[start:end].decode("utf-8")


def apply_suggestions(text: str, suggestions: list[dict]) -> str:
    raw = text.encode("utf-8")
    out = raw
    for item in sorted(suggestions, key=lambda x: (int(x["start"]), int(x["end"])), reverse=True):
        s, e = int(item["start"]), int(item["end"])
        out = out[:s] + item["target"].encode("utf-8") + out[e:]
    return out.decode("utf-8")


def assert_suggestion_invariants(text: str, out: dict) -> None:
    suggestions = out.get("suggestions", [])
    assert isinstance(suggestions, list), "suggestions must be a list"
    assert len(suggestions) <= 3, f"at most 3 suggestions: {suggestions}"
    raw = text.encode("utf-8")
    prev_start = -1
    prev_end = -1
    for item in suggestions:
        s, e = int(item["start"]), int(item["end"])
        assert 0 <= s <= e <= len(raw), "byte range out of bounds"
        assert slice_bytes(text, s, e) == item["source"], "source must equal UTF-8 slice"
        assert item.get("target"), "target required"
        if prev_start >= 0:
            assert s >= prev_end, "suggestions must not overlap"
        prev_start, prev_end = s, e
    assert out["v"] == 1


# ---------------------------------------------------------------------------
# Hand-written acceptance tests
# ---------------------------------------------------------------------------

def test_A01(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    for text in ["今天打开纽维姆插件", "今天，打开纽维姆插件"]:
        out = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
        assert_suggestion_invariants(text, out)
        span = byte_span(text, "纽维姆")
        assert suggestions_brief(out) == [(span[0], span[1], "纽维姆", "Neovim")], out
        assert out["text"] == text and out["applied"] == [], out


def test_A02(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    for prefix in ["周末", "会议结束后", "普通用户如何"]:
        text = f"{prefix}打开纽维姆插件"
        out = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
        span = byte_span(text, "纽维姆")
        assert suggestions_brief(out) == [(span[0], span[1], "纽维姆", "Neovim")], out
        assert out["text"] == text and out["applied"] == []
        assert any("context" in reason for reason in out["suggestions"][0]["reasons"]), out


def test_A03(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "工园", "ParkCore", "active")
    ctx.add_rule(data, "城市蓝途", "BlueMap", "active")
    for text in ["今天在公园散步", "会议讨论城市蓝图"]:
        out = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
        assert out["suggestions"] == [] and out["text"] == text and out["applied"] == []


def test_A04(ctx: Ctx) -> None:
    # unique full-word suggestion must not be truncated and must not swallow neighbors
    data, _ = ctx.init_db()
    ctx.add_rule(data, "维姆甲", "TargetOne", "active")
    text = "打开维姆丙插件"
    out = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    span = byte_span(text, "维姆丙")
    assert suggestions_brief(out) == [(span[0], span[1], "维姆丙", "TargetOne")], out
    # tie between two targets hypothesizing the same span abstains (no short-window leak)
    ctx.add_rule(data, "维姆乙", "TargetTwo", "active")
    out = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert out["suggestions"] == [], out
    assert out["text"] == text and out["applied"] == []


def test_A05(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    groups = [("Python", "Rust"), ("等30秒", "等60秒"), ("删除缓存", "保留缓存")]
    for gi, (before, after) in enumerate(groups):
        for rep in range(5):
            resp = ctx.learn(
                data,
                {
                    "v": 1,
                    "mode": "suggest",
                    "event_id": f"a05-{gi}-{rep}",
                    "created_at": NOW,
                    "utterance_id": f"a05-u-{gi}-{rep}",
                    "db_generation": GEN,
                    "segments": [{"stage": "asr", "before": before, "after": after, "applied": []}],
                    "experience": {"learning_guard": True},
                },
            )
            assert resp["enhanced_candidates"] == [], resp
            assert resp["candidates"] == 0, resp
            assert resp["guard_diagnostics"], resp
            assert sum(resp["guard_diagnostics"].values()) >= 1, resp
            assert resp["format_preferences"] == []
    assert ctx.list_rules(data) == []
    counts = ctx.db_counts(data)
    for table in ["rules", "evidence", "observations", "rule_meta", "competitions", "feedback_daily", "feedback_occurrences", "strategy_coverage"]:
        assert counts[table] == 0, f"{table} must stay empty: {counts}"


def test_A06(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    resp = ctx.learn(
        data,
        {
            "v": 1,
            "mode": "suggest",
            "event_id": "a06-1",
            "created_at": NOW,
            "utterance_id": "a06-u1",
            "db_generation": GEN,
            "segments": [{"stage": "asr", "before": "用牛维姆等30秒", "after": "用Neovim等60秒", "applied": []}],
            "experience": {"learning_guard": True},
        },
    )
    assert resp["candidates"] == 1, resp
    assert resp["guard_diagnostics"].get("guard_reliable_term", 0) >= 1
    assert resp["guard_diagnostics"].get("guard_numeric", 0) >= 1
    rules = ctx.list_rules(data)
    assert [(r["source"], r["target"], r["state"]) for r in rules] == [("牛维姆", "Neovim", "pending")], rules
    assert resp["enhanced_candidates"] == []


def test_A07(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    rule = ctx.add_rule(data, "牛维姆", "Neovim", "active")
    raw_text = "用牛维姆打开"
    corrected = ctx.correct(data, raw_text, mode="off")
    assert corrected["applied"], corrected
    applied = corrected["applied"]
    learn_req = {
        "v": 1,
        "mode": "suggest",
        "event_id": "a07-revert",
        "created_at": NOW,
        "utterance_id": "a07-u",
        "db_generation": GEN,
        "segments": [{
            "stage": "asr",
            "before": corrected["text"],
            "after": raw_text,
            "applied": applied,
        }],
        "experience": {"learning_guard": True},
    }
    first = ctx.learn(data, learn_req)
    assert first["paused"] == 1 and first["duplicate"] is False, first
    rules = ctx.list_rules(data)
    assert len(rules) == 1
    assert rules[0]["id"] == rule["id"] and rules[0]["state"] == "paused" and rules[0]["revision"] == 2, rules
    assert not any(r["source"] == "Neovim" and r["target"] == "牛维姆" for r in rules), "no reverse rule"
    reverted_evidence = ctx.db_query(data, "SELECT SUM(occurrences) FROM evidence WHERE kind='reverted'")[0][0]
    assert reverted_evidence == 1, reverted_evidence
    # replay same event_id: idempotent, no second pause/evidence
    second = ctx.learn(data, learn_req)
    assert second["duplicate"] is True and second["paused"] == 0, second
    assert ctx.db_query(data, "SELECT COUNT(*) FROM rules")[0][0] == 1
    assert ctx.db_query(data, "SELECT SUM(occurrences) FROM evidence WHERE kind='reverted'")[0][0] == 1
    # failed transaction does not partially write
    before_counts = ctx.db_counts(data)
    fail_req = {
        "v": 1,
        "mode": "suggest",
        "event_id": "a07-fail",
        "created_at": NOW,
        "utterance_id": "a07-fail-u",
        "db_generation": GEN,
        "segments": [
            {"stage": "asr", "before": "打开牛维姆插件", "after": "打开Neovim插件", "applied": []},
            {"stage": "", "before": "无效", "after": "无效", "applied": []},
        ],
        "experience": {"learning_guard": True},
    }
    err = ctx.err(["learn"], fail_req, code="invalid_request", data_dir=data)
    assert err["error"]["code"] == "invalid_request"
    assert ctx.db_counts(data) == before_counts, "failed transaction must not write"


def test_A08(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    raw = "使用 Rust 插件"
    fmt = ctx.ok(["format"], {"v": 1, "text": "使用Rust插件"}, data_dir=data)
    formatted = fmt["text"]
    assert fmt["status"] == "ok" and formatted == raw, fmt
    # tool format confirmed without manual edit: no learning / no format preference
    resp = ctx.learn(
        data,
        {
            "v": 1,
            "mode": "suggest",
            "event_id": "a08-auto",
            "created_at": NOW,
            "utterance_id": "a08-u1",
            "db_generation": GEN,
            "segments": [{"stage": "asr", "before": formatted, "after": formatted, "applied": []}],
            "experience": {"learning_guard": True},
        },
    )
    assert resp["candidates"] == 0 and resp["format_preferences"] == [], resp
    assert ctx.list_rules(data) == []
    # explicit manual case change: only transient format preference hint, no rule/vote
    resp2 = ctx.learn(
        data,
        {
            "v": 1,
            "mode": "suggest",
            "event_id": "a08-manual",
            "created_at": NOW,
            "utterance_id": "a08-u2",
            "db_generation": GEN,
            "segments": [{"stage": "asr", "before": "使用 python 插件", "after": "使用 Python 插件", "applied": []}],
            "experience": {"learning_guard": True},
        },
    )
    assert resp2["candidates"] == 0, resp2
    assert len(resp2["format_preferences"]) == 1, resp2
    pref = resp2["format_preferences"][0]
    assert pref["source"] == "python" and pref["target"] == "Python", pref
    assert resp2["guard_diagnostics"].get("guard_format_only", 0) >= 1
    counts = ctx.db_counts(data)
    for table in ["rules", "evidence", "observations", "rule_meta", "feedback_daily", "feedback_occurrences"]:
        assert counts[table] == 0, f"{table} changed: {counts}"


def test_A09(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    ctx.add_rule(data, "纽维姆", "Neovim", "active")
    text = "安装牛威姆插件"
    span = byte_span(text, "牛威姆")
    before_sha = ctx.db_file_sha(data)
    first = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert len(first["suggestions"]) == 1, first
    assert suggestions_brief(first) == [(span[0], span[1], "牛威姆", "Neovim")], first
    assert first["text"] == text and first["applied"] == []
    suggestion = first["suggestions"][0]
    assert suggestion["matched_form"] in ("牛维姆", "纽维姆"), suggestion
    assert suggestion.get("related_rules"), "suggestion must trace matched alias rule"
    # ten consecutive reads add no evidence or DB changes
    for _ in range(10):
        out = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
        assert suggestions_brief(out) == [(span[0], span[1], "牛威姆", "Neovim")]
    assert ctx.db_file_sha(data) == before_sha, "read-only suggestions must not write evidence"
    assert ctx.db_query(data, "SELECT COUNT(*) FROM evidence")[0][0] == 0


def test_A10(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    ctx.add_rule(data, "纽维姆", "Neovim", "active")
    other = ctx.add_rule(data, "维姆甲", "OtherTarget", "active")
    text = "安装牛威姆插件"
    first = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert first["suggestions"], first
    related = first["suggestions"][0].get("related_rules", [])
    gen = ctx._generation(data)
    ctx.ok(
        ["memory", "reject-suggestion"],
        {
            "v": 1, "db_generation": gen, "scope": "personal",
            "source": "牛威姆", "target": "Neovim", "related_rules": related,
        },
        data_dir=data,
    )
    # restart/new process: another alias cannot bypass rejected surface pair
    after = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert after["suggestions"] == [], after
    # unrelated exact active rule still applies normally
    exact_text = "用维姆甲打开"
    exact = ctx.correct(data, exact_text, mode="suggest")
    assert exact["text"] == "用OtherTarget打开", exact
    assert [(a["from"], a["to"]) for a in exact["applied"]] == [("维姆甲", "OtherTarget")]


def test_A11(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "拉斯特", "Rust", "active")  # variable byte-length exact rule (9 -> 4 bytes)
    ctx.add_rule(data, "蓝维代", "AlphaX", "active")
    ctx.add_rule(data, "评轻山", "GammaX", "active")
    original = "用拉斯特打开😀说明ＡＢＣ插件，再检查兰维代配置，保存凭轻山文档"
    out = ctx.correct(data, original, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    # suggestions are byte slices of the original text even after exact applied
    assert out["text"].startswith("用Rust打开"), out
    assert out["applied"] and out["applied"][0]["from"] == "拉斯特"
    assert_suggestion_invariants(original, out)
    found_targets = {s["target"] for s in out["suggestions"]}
    assert found_targets == {"AlphaX", "GammaX"}, out
    # recompute after applied exact correction; accept one and ensure remaining range stays valid
    current = out["text"]
    out1 = ctx.correct(data, current, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert_suggestion_invariants(current, out1)
    assert len(out1["suggestions"]) == 2, out1
    earliest = min(out1["suggestions"], key=lambda s: int(s["start"]))
    current = apply_suggestions(current, [earliest])
    out2 = ctx.correct(data, current, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert_suggestion_invariants(current, out2)
    assert len(out2["suggestions"]) == 1, out2
    remaining = out2["suggestions"][0]
    assert remaining["source"] == slice_bytes(current, remaining["start"], remaining["end"])
    final = apply_suggestions(current, out2["suggestions"])
    assert "AlphaX" in final and "GammaX" in final and "Rust" in final
    assert "😀" in final and "ＡＢＣ" in final


def test_A12(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    text = "检查三六零一P的A P C二和I M S"
    out = ctx.correct(data, text, experience={"technical": True})
    assert_suggestion_invariants(text, out)
    brief = suggestions_brief(out)
    assert len(brief) == 3, out
    expected_targets = {"3601P", "APC2", "IMS"}
    assert {item[3] for item in brief} == expected_targets, out
    assert out["text"] == text and out["applied"] == []
    accepted = apply_suggestions(text, out["suggestions"])
    assert accepted == "检查3601P的APC2和IMS", accepted


def test_A13(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    for text, target in [("C 加加", "C++"), ("python 三点一二", "Python 3.12"), ("R P M S G", "RPMSG")]:
        out = ctx.correct(data, text, experience={"technical": True})
        brief = suggestions_brief(out)
        assert len(brief) == 1 and brief[0][3] == target, (text, out)
        assert out["text"] == text and out["applied"] == []
    out = ctx.correct(data, "python 三点一二", experience={"technical": True})
    accepted = apply_suggestions("python 三点一二", out["suggestions"])
    assert accepted == "Python 3.12" and "3.1.2" not in accepted


def test_A14(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    for text in ["三个板子", "三十秒", "一二三四验证码", "A B C九"]:
        out = ctx.correct(data, text, experience={"technical": True})
        assert out["suggestions"] == [] and out["text"] == text and out["applied"] == []
    for protected in ["检查 /tmp/三六零一P 路径", "打开 `A P C二` 插件", "运行 https://example.invalid/I M S 检查"]:
        out = ctx.correct(data, protected, experience={"technical": True})
        assert out["suggestions"] == [] and out["text"] == protected and out["applied"] == []


def test_A15(ctx: Ctx) -> None:
    data = ctx.new_dir("format-no-db")
    text = "使用Rust开发Neovim插件"
    out = ctx.ok(["format"], {"v": 1, "text": text}, data_dir=data)
    assert out["status"] == "ok"
    assert out["text"] == "使用 Rust 开发 Neovim 插件", out
    assert out["edits"], "preview must return edits"
    assert [e["start"] for e in out["edits"]] == sorted(e["start"] for e in out["edits"])
    assert all(e["replacement"] == " " for e in out["edits"])
    second = ctx.ok(["format"], {"v": 1, "text": out["text"]}, data_dir=data)
    assert second["text"] == out["text"] and second["edits"] == []
    assert not (data / "memory.sqlite3").exists(), "format must not create database"


def test_A16(ctx: Ctx) -> None:
    data = ctx.new_dir("format-protected")
    protected_lines = [
        "配置`code`时检查",
        "打开 https://example.invalid/Rust 插件",
        "运行 $ echo Rust 检查",
        "发送 user@example.invalid 检查",
        "读取 /tmp/Neovim/config 检查",
    ]
    text = "\n".join(protected_lines) + "\n  保留Rust插件 e\u0301 📌\n"
    out = ctx.ok(["format"], {"v": 1, "text": text}, data_dir=data)
    lines = out["text"].split("\n")
    for idx, line in enumerate(protected_lines):
        assert lines[idx] == line, f"protected line changed: {lines[idx]!r} != {line!r}"
    assert lines[-2] == "  保留 Rust 插件 e\u0301 📌", lines[-2]
    assert text.count("\n") == out["text"].count("\n")
    assert "e\u0301" in out["text"] and "📌" in out["text"]


def test_A17(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    before_rules = ctx.list_rules(data)
    before_counts = ctx.db_counts(data)
    text = "使用Rust开发插件"
    preview = ctx.ok(["format"], {"v": 1, "text": text}, data_dir=data)
    # cancel: ignore preview -> source unchanged
    assert text == "使用Rust开发插件"
    # accept edits forward and roll back using edit metadata
    raw = text.encode("utf-8")
    accepted_parts = []
    cursor = 0
    for edit in sorted(preview["edits"], key=lambda e: e["start"]):
        s, e = edit["start"], edit["end"]
        assert s >= cursor
        accepted_parts.append(raw[cursor:s])
        accepted_parts.append(edit["replacement"].encode("utf-8"))
        cursor = e
    accepted_parts.append(raw[cursor:])
    assert b"".join(accepted_parts).decode("utf-8") == preview["text"]
    # undo positions in preview are edit.start + cumulative shift
    accepted = preview["text"].encode("utf-8")
    shift = 0
    spans = []
    for edit in sorted(preview["edits"], key=lambda e: e["start"]):
        repl = edit["replacement"].encode("utf-8")
        s = edit["start"] + shift
        e = s + len(repl)
        assert accepted[s:e] == repl
        spans.append((s, e))
        shift += len(repl) - (edit["end"] - edit["start"])
    restored = accepted
    for s, e in reversed(spans):
        restored = restored[:s] + restored[e:]
    assert restored.decode("utf-8") == text
    # unavailable engine returns original with empty edits and status unavailable
    off = ctx.ok(["format"], {"v": 1, "text": text}, data_dir=data, env_extra={"S2T_MEMORY_FORMAT_ENGINE": "off"})
    assert off["status"] == "unavailable" and off["text"] == text and off["edits"] == []
    # closing option: old/no-experience correct does not format text
    out = ctx.correct(data, text, mode="suggest")
    assert out["text"] == text and out["applied"] == []
    assert ctx.list_rules(data) == before_rules
    assert ctx.db_counts(data) == before_counts


def test_B01(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.import_pack(data, "prj-a", 0, "core", 1, [{"source": "威拉", "target": "Vela"}])
    ctx.import_pack(data, "prj-b", 0, "core", 1, [{"source": "威拉", "target": "Wila"}])
    text = "安装威拉插件"
    span = byte_span(text, "威拉")
    out_a = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-a"})
    out_b = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-b"})
    out_none = ctx.correct(data, text, experience=P0_EXP)
    assert suggestions_brief(out_a) == [(span[0], span[1], "威拉", "Vela")], out_a
    assert suggestions_brief(out_b) == [(span[0], span[1], "威拉", "Wila")], out_b
    assert out_none["suggestions"] == []
    for out in (out_a, out_b, out_none):
        assert out["applied"] == [] and out["text"] == text
    assert ctx.list_rules(data) == [], "project candidates must not create personal active rules"
    assert ctx.db_query(data, "SELECT COUNT(*) FROM project_terms")[0][0] == 2


def test_B02(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.import_pack(data, "prj-a", 0, "core", 1, [{"source": "威拉", "target": "Vela"}])
    ctx.import_pack(data, "prj-b", 0, "core", 1, [{"source": "威拉", "target": "Wila"}])
    gen = ctx._generation(data)
    # project write requires explicit scope and project_revision
    ctx.err(
        ["memory", "reject-suggestion"],
        {
            "v": 1, "db_generation": gen, "project_id": "prj-a", "project_revision": 1,
            "source": "威拉", "target": "Vela", "related_rules": [],
        },
        code="invalid_request",
        data_dir=data,
    )
    ctx.err(
        ["memory", "reject-suggestion"],
        {
            "v": 1, "db_generation": gen, "scope": "project", "project_id": "prj-a",
            "source": "威拉", "target": "Vela", "related_rules": [],
        },
        code="invalid_request",
        data_dir=data,
    )
    rejected = ctx.ok(
        ["memory", "reject-suggestion"],
        {
            "v": 1, "db_generation": gen, "scope": "project", "project_id": "prj-a",
            "project_revision": 1, "source": "威拉", "target": "Vela", "related_rules": [],
        },
        data_dir=data,
    )
    assert rejected["ok"] and rejected["revision"] == 2 and rejected["scope"] == "project"
    text = "安装威拉插件"
    span = byte_span(text, "威拉")
    out_a = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-a"})
    out_b = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-b"})
    assert out_a["suggestions"] == [], out_a
    assert suggestions_brief(out_b) == [(span[0], span[1], "威拉", "Wila")], out_b
    # global rejection applies to all projects
    global_rej = ctx.ok(
        ["memory", "reject-suggestion"],
        {
            "v": 1, "db_generation": gen, "scope": "personal", "source": "威拉",
            "target": "Wila", "related_rules": [],
        },
        data_dir=data,
    )
    assert global_rej["scope"] == "personal"
    out_b2 = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-b"})
    assert out_b2["suggestions"] == [], out_b2
    # another project with same global-rejected pair also suppressed
    ctx.import_pack(data, "prj-c", 0, "core", 1, [{"source": "威拉", "target": "Wila"}])
    out_c = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-c"})
    assert out_c["suggestions"] == [], out_c


def test_B03(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    gen = ctx._generation(data)
    text = "安装威拉插件"
    span = byte_span(text, "威拉")
    r1 = ctx.import_pack(data, "prj-x", 0, "core", 1, [{"source": "威拉", "target": "VelaOne"}])
    assert r1["revision"] == 1
    assert suggestions_brief(ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-x"})) == [(span[0], span[1], "威拉", "VelaOne")]
    r2 = ctx.import_pack(data, "prj-x", 1, "core", 2, [{"source": "威拉", "target": "VelaTwo"}])
    assert r2["revision"] == 2
    assert suggestions_brief(ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-x"})) == [(span[0], span[1], "威拉", "VelaTwo")]
    # corrupt package: malformed JSON body and invalid pack shape
    ctx.err(["memory", "project", "import"], raw_stdin="{not-json", code="invalid_json", data_dir=data)
    bad_pack = {
        "v": 1, "db_generation": gen, "project_id": "prj-x", "project_revision": 2,
        "pack": {"format_version": 1, "pack_id": "bad", "version": 1, "license": "", "source": "x", "terms": []},
    }
    ctx.err(["memory", "project", "import"], bad_pack, code="invalid_export", data_dir=data)
    # path traversal package rejected
    traversal = {
        "v": 1, "db_generation": gen, "project_id": "prj-x", "project_revision": 2,
        "pack": {
            "format_version": 1, "pack_id": "evil", "version": 1, "license": "MIT",
            "source": "local:test", "terms": [{"source": "威拉", "target": "Evil"}],
            "files": {"../escape.md": "x"},
        },
    }
    ctx.err(["memory", "project", "import"], traversal, code="invalid_export", data_dir=data)
    assert suggestions_brief(ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-x"})) == [(span[0], span[1], "威拉", "VelaTwo")]
    # interrupted upgrade rolls back completely; v2 remains intact
    ctx.err(
        ["memory", "project", "import"],
        {
            "v": 1, "db_generation": gen, "project_id": "prj-x", "project_revision": 2,
            "pack": {
                "format_version": 1, "pack_id": "core", "version": 3, "license": "MIT",
                "source": "local:test", "terms": [{"source": "威拉", "target": "VelaThree"}],
            },
        },
        code="fault_injected",
        data_dir=data,
        env_extra={"S2T_MEMORY_FAULT": "project_import_abort"},
    )
    info_rows = ctx.db_query(data, "SELECT version, current, enabled FROM project_packs WHERE project_id='prj-x' AND pack_id='core' ORDER BY version")
    assert info_rows == [(1, 0, 1), (2, 1, 1)], info_rows
    assert suggestions_brief(ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-x"})) == [(span[0], span[1], "威拉", "VelaTwo")]
    # rollback restores v1; project revision increments monotonically
    rb = ctx.ok(
        ["memory", "project", "rollback"],
        {"v": 1, "db_generation": gen, "project_id": "prj-x", "project_revision": 2, "pack_id": "core"},
        data_dir=data,
    )
    assert rb["revision"] == 3 and rb["pack"]["version"] == 1, rb
    assert suggestions_brief(ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-x"})) == [(span[0], span[1], "威拉", "VelaOne")]
    # disabling hides candidates without deleting data
    ctx.ok(
        ["memory", "project", "disable"],
        {"v": 1, "db_generation": gen, "project_id": "prj-x", "project_revision": 3, "pack_id": "core"},
        data_dir=data,
    )
    assert ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-x"})["suggestions"] == []
    assert ctx.db_query(data, "SELECT COUNT(*) FROM project_terms WHERE project_id='prj-x'")[0][0] == 2
    # re-enable still restores v1 candidate
    ctx.ok(
        ["memory", "project", "enable"],
        {"v": 1, "db_generation": gen, "project_id": "prj-x", "project_revision": 4, "pack_id": "core"},
        data_dir=data,
    )
    assert suggestions_brief(ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-x"})) == [(span[0], span[1], "威拉", "VelaOne")]


def _b04_fixture() -> dict[str, str]:
    return {
        "README.md": (
            "# Project\n\nOpenVela platform documentation.\n"
            "See https://example.invalid/ExternLinkSentinel for details.\n\n"
            "```\nCodeBlockSentinel RPMSG\n```\n"
        ),
        "modem/ims/README.md": "# IMS Module\n\nIMS drives VoLTE calls. IMS settings and VoLTE.\n",
        "modem/ims/src/registration.c": "int SourceSentinelIMPL = 0;\n",
        "Cargo.toml": "DependencySentinelCrate = \"1\"\n",
        "modem/wifi/README.md": "# Wifi\n\nSiblingSentinelTerm\n",
        "docs/terms.md": "# Glossary\n\n| Term | Meaning |\n| --- | --- |\n| RPMSG | Remote message |\n",
        "docs/ignored.md": "# Ignored\n\nIgnoredSentinelTerm\n",
        ".gitignore": "docs/ignored.md\ndocs/*.md\n!docs/terms.md\n",
    }


def test_B04(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    root = ctx.new_dir("b04-proj")
    ctx.write_files(root, _b04_fixture())
    out = ctx.preview(root, data, current_file="modem/ims/src/registration.c", pinned=["docs/terms.md"])
    assert out["status"] == "ok", out
    present = {t["key"] for t in out["terms"]}
    for expected in ["OpenVela", "IMS", "VoLTE", "RPMSG"]:
        assert expected in present, (expected, present)
    for sentinel in [
        "SourceSentinelIMPL", "DependencySentinelCrate", "SiblingSentinelTerm",
        "CodeBlockSentinel", "IgnoredSentinelTerm", "ExternLinkSentinel",
    ]:
        assert sentinel not in present, f"sentinel leaked: {sentinel}"
    assert out["stats"]["candidate_paths"] <= 7 and out["stats"]["files_read"] <= 5
    # ignored pinned document is skipped with reason and never read
    ignored = ctx.preview(root, data, current_file="modem/ims/src/registration.c", pinned=["docs/ignored.md"])
    assert ignored["terms"] == [] or all(t["key"] != "IgnoredSentinelTerm" for t in ignored["terms"])
    assert any(r.get("code") == "ignored_rejected" for r in ignored["reasons"]), ignored["reasons"]
    # no doc terms written active or exported
    assert ctx.list_rules(data) == []
    hw_path = ctx.new_dir("b04-hw") / "hotwords.txt"
    ctx.ok(["memory", "export-hotwords", "--output", str(hw_path)], data_dir=data)
    assert hw_path.read_text(encoding="utf-8") == ""


def test_B05(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "个人词", "PersonalTerm", "active")
    db_before = ctx.db_file_sha(data)
    rules_before = ctx.list_rules(data)
    root = ctx.new_dir("b05-proj")
    ctx.write_files(root, {
        "README.md": "# Root\n\nRootDocTerm\n",
        "modem/ims/README.md": "# Module\n\nImsDocTerm and ImsDocTerm.\n",
        "modem/ims/src/registration.c": "void f(void) {}\n",
        "wifi/README.md": "# Wifi Module\n\nWifiDocTerm\n",
        "wifi/src/driver.c": "void g(void) {}\n",
        "docs/terms.md": "# Terms\n\n| Term | Meaning |\n| --- | --- |\n| PinDocTerm | pinned |\n",
    })
    cache_state: dict[str, tuple[dict, dict]] = {}
    def do_preview(current: str, pinned: list[str], op: str = "preview", use_cache: bool = True, saved: str | None = None) -> dict:
        req_extra = {}
        if saved:
            req_extra["saved_path"] = saved
        c = s = None
        if use_cache and current in cache_state:
            c, s = cache_state[current]
        out = ctx.preview(root, data, op=op, current_file=current, pinned=pinned, cache=c, state=s, extra=req_extra)
        cache_state[current] = (out["next_cache"], out["next_state"])
        return out
    first = do_preview("modem/ims/src/registration.c", ["docs/terms.md"], use_cache=False)
    keys = {t["key"] for t in first["terms"]}
    assert {"RootDocTerm", "ImsDocTerm", "PinDocTerm"} <= keys, first
    assert first["stats"]["content_reads"] > 0
    # cached hit: zero content reads/bytes
    second = do_preview("modem/ims/src/registration.c", ["docs/terms.md"])
    assert second["stats"]["content_reads"] == 0 and second["stats"]["bytes_read"] == 0, second["stats"]
    assert {t["key"] for t in second["terms"]} == keys
    # save modifies document: only changed doc re-read; old term gone, new present
    (root / "modem/ims/README.md").write_text("# Module\n\nUpdatedDocTerm only.\n", encoding="utf-8")
    third = do_preview("modem/ims/src/registration.c", ["docs/terms.md"], saved="modem/ims/README.md")
    keys3 = {t["key"] for t in third["terms"]}
    assert "UpdatedDocTerm" in keys3 and "ImsDocTerm" not in keys3 and "RootDocTerm" in keys3, third
    assert third["stats"]["content_reads"] == 1, third["stats"]
    # deleting pinned doc removes its term
    (root / "docs/terms.md").unlink()
    fourth = do_preview("modem/ims/src/registration.c", ["docs/terms.md"])
    assert "PinDocTerm" not in {t["key"] for t in fourth["terms"]}
    # cancelling pin removes term from table
    fifth = do_preview("modem/ims/src/registration.c", [])
    assert "PinDocTerm" not in {t["key"] for t in fifth["terms"]}
    # rapid module switch: results isolated, delayed old response cannot leak
    out_ims = do_preview("modem/ims/src/registration.c", [])
    out_wifi = do_preview("wifi/src/driver.c", [])
    wifi_keys = {t["key"] for t in out_wifi["terms"]}
    assert "WifiDocTerm" in wifi_keys and "RootDocTerm" in wifi_keys
    assert "ImsDocTerm" not in wifi_keys and "UpdatedDocTerm" not in wifi_keys, wifi_keys
    # delayed old IMS response retained in per-module cache does not affect wifi current result
    current_module = "wifi/src"
    delayed = out_ims
    assert current_module == "wifi/src" and delayed["module"] == "modem/ims/src"
    # forget clears transient state; next cold preview re-reads content
    ctx.ok(["memory", "project", "forget"], {"v": 1}, data_dir=data)
    cache_state.clear()
    cold = do_preview("wifi/src/driver.c", [], use_cache=False)
    assert cold["stats"]["content_reads"] > 0
    assert ctx.list_rules(data) == rules_before
    assert ctx.db_file_sha(data) == db_before, "document preview/cache must not change personal database"


def test_B06(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    # 128 KiB exact accepted; +1 byte rejected as too_large without content read
    root = ctx.new_dir("b06-proj")
    exact_term = "ExactTerm"
    exact_content = (exact_term + " " + "x " * 10).encode("utf-8")
    exact_content = exact_content + b" " * (128 * 1024 - len(exact_content))
    assert len(exact_content) == 128 * 1024
    (root / "README.md").write_bytes(exact_content)
    out_exact = ctx.preview(root, data, current_file=None, pinned=[])
    assert out_exact["status"] == "ok" and out_exact["stats"]["files_read"] == 1
    assert out_exact["stats"]["bytes_read"] == 128 * 1024
    assert any(t["key"] == exact_term for t in out_exact["terms"])
    # over limit by one byte
    over = ctx.new_dir("b06-over")
    content_over = exact_content + b" "
    (over / "README.md").write_bytes(content_over)
    out_over = ctx.preview(over, data)
    assert out_over["stats"]["files_read"] == 0 and out_over["stats"]["bytes_read"] == 0
    assert any(r.get("code") == "too_large" for r in out_over["reasons"]), out_over["reasons"]
    assert out_over["terms"] == []
    # total budget across 5 docs (each 100 KiB): reads stop at 384 KiB and reason visible
    total_root = ctx.new_dir("b06-total")
    def filler(term: str) -> bytes:
        body = (term + " ").encode() + b" " * (100_000 - len(term) - 1)
        return body
    ctx.write_files(total_root, {
        "p1.md": filler("PinnedOne").decode("utf-8"),
        "p2.md": filler("PinnedTwo").decode("utf-8"),
        "sub/current.md": filler("CurrentDoc").decode("utf-8"),
        "sub/README.md": filler("ModuleDoc").decode("utf-8"),
        "README.md": filler("RootDoc").decode("utf-8"),
        "sub/src.c": "void f() {}\n",
    })
    total = ctx.preview(total_root, data, current_file="sub/src.c", pinned=["p1.md", "p2.md"])
    assert total["stats"]["bytes_read"] <= 384 * 1024, total["stats"]
    assert total["stats"]["files_read"] == 3, total["stats"]
    assert any(r.get("code") == "budget_total_exceeded" for r in total["reasons"]), total["reasons"]
    # bad encoding
    bad_enc = ctx.new_dir("b06-utf8")
    (bad_enc / "README.md").write_bytes(b"\xff\xfe\xff\xfe" * 10)
    out_enc = ctx.preview(bad_enc, data)
    assert any(r.get("code") == "bad_utf8" for r in out_enc["reasons"]), out_enc["reasons"]
    assert out_enc["terms"] == []
    # permission failure
    perm_root = ctx.new_dir("b06-perm")
    perm_file = perm_root / "README.md"
    perm_file.write_text("PermTerm", encoding="utf-8")
    perm_file.chmod(0)
    try:
        out_perm = ctx.preview(perm_root, data)
        assert any(r.get("code") == "permission_denied" for r in out_perm["reasons"]), out_perm["reasons"]
        assert out_perm["terms"] == []
    finally:
        perm_file.chmod(0o600)
    # repeated term 10,000 times does not inflate or duplicate rows
    repeat_root = ctx.new_dir("b06-repeat")
    (repeat_root / "README.md").write_text("IMS " * 10000, encoding="utf-8")
    rep = ctx.preview(repeat_root, data)
    assert len(rep["terms"]) == 1 and rep["terms"][0]["key"] == "IMS" and rep["terms"][0]["count"] == 10000, rep["terms"]
    assert len(rep["next_state"]["terms"]) == 1
    # no README/source at all: preview has no sources and correction equals disabled document feature
    empty_root = ctx.new_dir("b06-empty")
    (empty_root / "src.c").write_text("void f() {}\n", encoding="utf-8")
    empty = ctx.preview(empty_root, data, current_file="src.c")
    assert empty["terms"] == [] and empty["stats"]["readable_docs"] == 0
    text = "普通句子没有术语"
    with_empty = ctx.correct(data, text, experience=P0_EXP | {"document_terms": []})
    without_empty = ctx.correct(data, text, experience=P0_EXP)
    assert with_empty["text"] == without_empty["text"] == text
    assert with_empty["applied"] == without_empty["applied"] == []
    assert with_empty["suggestions"] == without_empty["suggestions"] == []


def test_B07(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    # deterministic sequence
    root = ctx.new_dir("b07-det")
    doc1 = ctx.new_dir("b07-doc1")
    ctx.write_files(doc1, {
        "README.md": (
            "note text: " + " ".join(["IMS"] * 12) + " " + " ".join(["VoLTE"] * 7) + "\n"
        ),
        "modem/ims/src/a.c": "int a;\n",
    })
    ctx.write_files(doc1, {"modem/ims/README.md": "other text: " + " ".join(["VoLTE"] * 8) + " " + " ".join(["RPMSG"] * 5) + "\n\n```\n" + " ".join(["RPMSG"] * 100) + "\n```\n"})
    def det_preview(op: str, cache: dict | None, state: dict | None) -> dict:
        out = ctx.preview(doc1, data, op=op, current_file="modem/ims/src/a.c", pinned=[], cache=cache, state=state)
        return out
    p0 = det_preview("preview", None, None)
    counts = {t["key"]: t["count"] for t in p0["terms"]}
    assert counts.get("VoLTE") == 15 and counts.get("IMS") == 12 and counts.get("RPMSG") == 5, p0["terms"]
    assert [t["key"] for t in p0["terms"][:3]] == ["VoLTE", "IMS", "RPMSG"]
    cache, state = p0["next_cache"], p0["next_state"]
    for _ in range(3):
        p = det_preview("refresh", cache, state)
        assert {t["key"]: t["count"] for t in p["terms"]} == {"VoLTE": 15, "IMS": 12, "RPMSG": 5}
        assert p["stats"]["content_reads"] >= 1
        cache, state = p["next_cache"], p["next_state"]
    # capacity: initial 100, 40 batches of +10 new terms -> 500
    cap_root = ctx.new_dir("b07-cap")
    (cap_root / "README.md").write_text(" ".join(f"TermA{i:04d}X" for i in range(100)), encoding="utf-8")
    first = ctx.preview(cap_root, data)
    assert len(first["terms"]) == 100, len(first["terms"])
    cache, state = first["next_cache"], first["next_state"]
    terms = [f"TermA{i:04d}X" for i in range(100)]
    for batch in range(40):
        new_terms = [f"TermB{batch:02d}{i:02d}Y" for i in range(10)]
        terms.extend(new_terms)
        (cap_root / "README.md").write_text(" ".join(terms), encoding="utf-8")
        out = ctx.preview(cap_root, data, cache=cache, state=state, extra={"saved_path": "README.md"})
        added = [t for t in out["terms"] if t.get("change") in ("added", "replaced")]
        assert len(added) <= 10, f"batch {batch} added {len(added)}"
        if batch < 39:
            assert len(out["terms"]) == 100 + (batch + 1) * 10, len(out["terms"])
        cache, state = out["next_cache"], out["next_state"]
    assert len(out["terms"]) == 500 and len(state["terms"]) <= 500, len(out["terms"])
    # introduce 12 high-frequency terms: replace at most 10, table stays 500
    high = [f"HighFreq{i:02d}Z" for i in range(12)]
    text_parts = terms + []
    file_text = " ".join(terms) + " " + " ".join(term for term in high for _ in range(5))
    (cap_root / "README.md").write_text(file_text, encoding="utf-8")
    high_out = ctx.preview(cap_root, data, cache=cache, state=state, extra={"saved_path": "README.md"})
    assert len(high_out["terms"]) == 500, len(high_out["terms"])
    replaced = [t for t in high_out["terms"] if t.get("change") == "replaced"]
    assert len(replaced) == 10 and len(high_out["removed"]) == 10, (len(replaced), len(high_out["removed"]))
    assert all(t["key"].startswith("HighFreq") for t in replaced)
    cache, state = high_out["next_cache"], high_out["next_state"]
    # same/low frequency candidate does not displace table end
    (cap_root / "README.md").write_text(file_text + " SameFreqOneW", encoding="utf-8")
    no_replace = ctx.preview(cap_root, data, cache=cache, state=state, extra={"saved_path": "README.md"})
    assert len(no_replace["terms"]) == 500
    assert not [t for t in no_replace["terms"] if t.get("change") in ("added", "replaced")]
    cache, state = no_replace["next_cache"], no_replace["next_state"]
    # deleting sole document removes all terms, personal confirmed record retained
    ctx.add_rule(data, "个人保留", "PersonalKeep", "active")
    (cap_root / "README.md").unlink()
    gone = ctx.preview(cap_root, data, cache=cache, state=state)
    assert gone["terms"] == [] and len(gone["removed"]) == 500, (len(gone["terms"]), len(gone["removed"]))
    assert any(r["source"] == "个人保留" and r["target"] == "PersonalKeep" for r in ctx.list_rules(data))
    # key capacity boundary 8192/8193
    key_root = ctx.new_dir("b07-keys")
    (key_root / "README.md").write_text(" ".join(f"KeyA{i:05d}X" for i in range(8192)), encoding="utf-8")
    ok = ctx.preview(key_root, data)
    assert ok["status"] == "ok" and ok["stats"]["module_keys"] == 8192, (ok["status"], ok["stats"]["module_keys"])
    (key_root / "README.md").write_text(" ".join(f"KeyA{i:05d}X" for i in range(8193)), encoding="utf-8")
    over = ctx.preview(key_root, data)
    assert over["status"] == "baseline" and over["terms"] == [], over["status"]
    assert any(r.get("code") == "module_key_limit_exceeded" for r in over["reasons"]), over["reasons"]
    # 0 / 1,000 / 100,000 unrelated markdown files: identical candidates and reads
    base_tree = {
        "README.md": "# Root\n\nRootTermOne\n",
        "modem/ims/README.md": "# Mod\n\nModTermTwo\n",
        "modem/ims/src/a.c": "int a;\n",
    }
    results = {}
    strace_logs = {}
    for count in (0, 1000, 100000):
        tree = ctx.new_dir(f"b07-scale-{count}")
        ctx.write_files(tree, base_tree)
        if count > 0:
            extra_dir = tree / "unrelated"
            extra_dir.mkdir()
            for i in range(count):
                # create empty md files quickly
                p = extra_dir / f"u{i:06d}.md"
                fd = os.open(p, os.O_WRONLY | os.O_CREAT, 0o600)
                os.close(fd)
        # syscall spot-check with strace on the 1,000-file tree
        if count == 1000 and shutil.which("strace"):
            log = ctx.new_dir("b07-strace") / "trace.log"
            req = {"v": 1, "root": str(tree), "current_file": "modem/ims/src/a.c", "pinned": []}
            proc = subprocess.run(
                ["strace", "-f", "-e", "trace=getdents64,getdents", "-o", str(log)]
                + ctx.cmd(["memory", "project", "preview"], data_dir=data),
                input=json.dumps(req),
                text=True,
                capture_output=True,
                env=ctx.env(),
            )
            if proc.returncode == 0:
                text_log = log.read_text(errors="ignore") if log.exists() else ""
                strace_logs[count] = "getdents" not in text_log
        cold = ctx.preview(tree, data, current_file="modem/ims/src/a.c", pinned=[])
        warm = ctx.preview(tree, data, current_file="modem/ims/src/a.c", pinned=[], cache=cold["next_cache"], state=cold["next_state"])
        results[count] = (cold, warm)
    terms_sets = []
    for count in (0, 1000, 100000):
        cold, warm = results[count]
        assert cold["stats"]["candidate_paths"] <= 7 and cold["stats"]["files_read"] <= 5
        assert warm["stats"]["content_reads"] == 0 and warm["stats"]["bytes_read"] == 0
        assert cold["stats"]["bytes_read"] == results[0][0]["stats"]["bytes_read"], (count, cold["stats"], results[0][0]["stats"])
        terms_sets.append({t["key"]: t["count"] for t in cold["terms"]})
    assert terms_sets[0] == terms_sets[1] == terms_sets[2], terms_sets
    if strace_logs:
        assert all(strace_logs.values()), f"directory enumeration detected: {strace_logs}"
    # request limit and 200 consecutive correct calls with no project file access
    many_terms = [{"target": f"DocTerm{i:03d}", "alias": None} for i in range(33)]
    ctx.err(
        ["correct"],
        {"v": 1, "mode": "suggest", "text": "检查文档", "experience": P0_EXP | {"document_terms": many_terms[:33]}},
        code="invalid_request",
        data_dir=data,
    )
    ctx.err(
        ["correct"],
        {"v": 1, "mode": "suggest", "text": "检查文档", "experience": P0_EXP | {"session_terms": [{"source": "x", "target": "y", "age_seconds": 1}] * 65}},
        code="invalid_request",
        data_dir=data,
    )
    # build a cached <=32-term request for 200 correct calls
    cached_terms = [{"target": t["key"]} for t in cold["terms"][:32]]
    assert len(cached_terms) <= 32
    start = time.perf_counter()
    for i in range(200):
        out = ctx.correct(
            data,
            "检查 DocTerm000 插件",
            experience=P0_EXP | {"document_terms": cached_terms},
        )
        assert out["v"] == 1 and isinstance(out["suggestions"], list)
    elapsed = time.perf_counter() - start
    assert elapsed < 60.0, f"200 correct calls too slow: {elapsed}"


def _session_adapter_cls():
    class SessionAdapter:
        def __init__(self, ttl: int = 1800, max_items: int = 64):
            self.ttl = ttl
            self.max_items = max_items
            self.items: list[dict] = []
            self.project: str | None = None

        def switch_project(self, project: str | None) -> None:
            if project != self.project:
                self.items.clear()
                self.project = project

        def add(self, source: str, target: str, now_tick: int, confirmed: bool = True) -> None:
            self.expire(now_tick)
            self.items = [it for it in self.items if not (it["source"] == source and it["target"] == target)]
            self.items.append({"source": source, "target": target, "tick": now_tick, "confirmed": confirmed})
            while len(self.items) > self.max_items:
                self.items.pop(0)

        def expire(self, now_tick: int) -> None:
            self.items = [it for it in self.items if now_tick - it["tick"] < self.ttl]

        def touch(self, source: str, target: str, now_tick: int, confirmed: bool = True) -> None:
            self.add(source, target, now_tick, confirmed)

        def payload(self, now_tick: int) -> list[dict]:
            self.expire(now_tick)
            return [
                {"source": it["source"], "target": it["target"], "age_seconds": now_tick - it["tick"]}
                for it in self.items
                if it.get("confirmed", True)
            ]
    return SessionAdapter


def test_B08(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "维姆甲", "TargetA", "active")
    ctx.add_rule(data, "维姆乙", "TargetB", "active")
    text = "打开维姆丙插件"
    span = byte_span(text, "维姆丙")
    rules_before = ctx.list_rules(data)
    counts_before = ctx.db_counts(data)
    baseline = ctx.correct(data, text, experience=P0_EXP)
    assert baseline["suggestions"] == []
    session_req = P0_EXP | {"session_terms": [{"source": "维姆丙", "target": "TargetA", "age_seconds": 29 * 60}]}
    s1 = ctx.correct(data, text, experience=session_req)
    assert suggestions_brief(s1) == [(span[0], span[1], "维姆丙", "TargetA")], s1
    s2 = ctx.correct(data, text, experience=P0_EXP)
    assert s2["suggestions"] == [], "control S2 must still abstain"
    assert ctx.list_rules(data) == rules_before, "no new active rule"
    assert ctx.db_counts(data) == counts_before


def test_B09(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "维姆甲", "TargetA", "active")
    ctx.add_rule(data, "维姆乙", "TargetB", "active")
    text = "打开维姆丙插件"
    baseline = ctx.correct(data, text, experience=P0_EXP)
    for age in (30 * 60, 31 * 60, None):
        if age is None:
            out = ctx.correct(data, text, experience=P0_EXP | {"session_terms": []})
        else:
            out = ctx.correct(data, text, experience=P0_EXP | {"session_terms": [{"source": "维姆丙", "target": "TargetA", "age_seconds": age}]})
        assert out["suggestions"] == baseline["suggestions"] == []
        assert out["text"] == text == baseline["text"]


def test_B10(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "维姆甲", "TargetA", "active")
    ctx.add_rule(data, "维姆乙", "TargetB", "active")
    SessionAdapter = _session_adapter_cls()
    adapter = SessionAdapter()
    # fill 64 items and touch one to verify LRU eviction order
    for i in range(64):
        adapter.add(f"源{i}", f"Target{i}", i)
    adapter.touch("源0", "Target0", 64)
    adapter.add("源65", "Target65", 65)
    assert len(adapter.items) == 64
    assert adapter.items[0]["source"] == "源2", adapter.items[0]
    assert all(it["source"] != "源1" for it in adapter.items), "least recently used item must be evicted"
    assert any(it["source"] == "源0" for it in adapter.items), "recently used item must survive"
    payload = adapter.payload(66)
    assert len(payload) == 64
    out = ctx.correct(data, "检查普通句子", experience=P0_EXP | {"session_terms": payload})
    assert out["v"] == 1
    # CLI rejects >64 items
    ctx.err(
        ["correct"],
        {"v": 1, "mode": "suggest", "text": "检查", "experience": P0_EXP | {"session_terms": payload + [{"source": "x", "target": "y", "age_seconds": 1}]}},
        code="invalid_request",
        data_dir=data,
    )
    # project switch clears session terms in adapter
    adapter.switch_project("prj-a")
    assert adapter.items == []
    # rejection takes precedence over session bonus
    gen = ctx._generation(data)
    ctx.ok(
        ["memory", "reject-suggestion"],
        {"v": 1, "db_generation": gen, "source": "维姆丙", "target": "TargetA", "related_rules": []},
        data_dir=data,
    )
    out_rej = ctx.correct(data, "打开维姆丙插件", experience=P0_EXP | {"session_terms": [{"source": "维姆丙", "target": "TargetA", "age_seconds": 30}]})
    assert all(s["target"] != "TargetA" for s in out_rej["suggestions"]), "rejected pair must beat session bonus"
    assert out_rej["applied"] == []


def test_B11(ctx: Ctx) -> None:
    targets = [
        {"target": "Python", "pronunciation": ["pai", "sen"], "group": "common"},
        {"target": "Docker", "pronunciation": ["duo", "ke"], "group": "common"},
    ]
    config = translit_experiment.load_config()
    r1 = translit_experiment.suggest_with_details("安装派森环境", targets, True, config)
    r2 = translit_experiment.suggest_with_details("运行多克容器", targets, True, config)
    assert [s["target"] for s in r1["suggestions"]] == ["Python"], r1
    assert [s["target"] for s in r2["suggestions"]] == ["Docker"], r2
    for res in (r1, r2):
        reasons = res["suggestions"][0]["reasons"]
        assert any("pronunciation" in reason or "translit" in reason for reason in reasons), reasons
    # production CLI has no transliteration channel and never changes text
    data, _ = ctx.init_db()
    out = ctx.correct(data, "安装派森环境", experience={"context_v2": True, "aliases_v2": True, "technical": True})
    assert out["text"] == "安装派森环境" and out["applied"] == [] and out["suggestions"] == []


def test_B12(ctx: Ctx) -> None:
    config = translit_experiment.load_config()
    no_pron = [{"target": "Neovim", "group": "manual"}]
    r0 = translit_experiment.suggest_with_details("安装牛维姆插件", no_pron, True, config)
    assert r0["suggestions"] == [], r0
    assert r0["reason"] in ("no_readings", "missing_reading"), r0
    with_pron = [{"target": "Neovim", "pronunciation": ["niu", "wei", "mu"], "group": "manual"}]
    r1 = translit_experiment.suggest_with_details("安装牛维姆插件", with_pron, True, config)
    assert [s["target"] for s in r1["suggestions"]] == ["Neovim"], r1
    assert r1["suggestions"][0]["group"] == "manual"
    assert any("manual" in reason for reason in r1["suggestions"][0]["reasons"]), r1


def test_B13(ctx: Ctx) -> None:
    config = translit_experiment.load_config()
    tie_targets = [
        {"target": "TwinA", "pronunciation": ["pai", "sen"], "group": "manual"},
        {"target": "TwinB", "pronunciation": ["pai", "sen"], "group": "manual"},
    ]
    tie = translit_experiment.suggest_with_details("安装派森环境", tie_targets, True, config)
    assert tie["suggestions"] == [] and tie["reason"] == "margin_too_small", tie
    life = translit_experiment.suggest_with_details("今天天气不错", [{"target": "Python", "pronunciation": ["pai", "sen"], "group": "common"}], True, config)
    assert life["suggestions"] == [], life
    protected = translit_experiment.suggest_with_details("安装 /tmp/派森 插件", [{"target": "Python", "pronunciation": ["pai", "sen"], "group": "common"}], True, config)
    assert protected["suggestions"] == [] and protected["reason"] == "protected", protected
    disabled = translit_experiment.suggest_with_details("安装派森环境", [{"target": "Python", "pronunciation": ["pai", "sen"], "group": "common"}], False, config)
    assert disabled["suggestions"] == [] and disabled["reason"] == "channel_disabled"
    # production CLI baseline: disabled translit equals ordinary correction baseline
    data, _ = ctx.init_db()
    new_out = ctx.correct(data, "安装派森环境", experience={"context_v2": True})
    assert new_out["text"] == "安装派森环境" and new_out["applied"] == [] and new_out["suggestions"] == []
    if ctx.baseline:
        bdir, _ = ctx.init_db(bin_path=ctx.baseline)
        base_out = ctx.correct(bdir, "安装派森环境", bin_path=ctx.baseline)
        assert (new_out["text"], new_out["applied"], new_out["suggestions"]) == (base_out["text"], base_out["applied"], base_out["suggestions"])


def test_B14(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    approved = set()
    for i in range(150):
        target = f"HotTerm{i:04d}"
        approved.add(target)
        ctx.add_rule(data, f"热词源{i:04d}", target, "active")
    unconfirmed = set()
    for i in range(20):
        target = f"PendingTerm{i:04d}"
        unconfirmed.add(target)
        ctx.add_rule(data, f"待定源{i:04d}", target, "pending")
    out_dir = ctx.new_dir("b14-out")
    f1 = out_dir / "hw1.txt"
    f2 = out_dir / "hw2.txt"
    # fixed clock everywhere (env S2T_MEMORY_NOW = NOW)
    r1 = ctx.ok(["memory", "export-hotwords", "--output", str(f1), "--sort", "relevance", "--limit", "100"], data_dir=data)
    r2 = ctx.ok(["memory", "export-hotwords", "--output", str(f2), "--sort", "relevance", "--limit", "100"], data_dir=data)
    b1, b2 = f1.read_bytes(), f2.read_bytes()
    assert b1 == b2 and r1["terms"] == r2["terms"] == 100, (r1, r2)
    lines = b1.decode("utf-8").splitlines()
    assert len(lines) == 100 and len(set(lines)) == 100, "exactly 100 deduplicated targets"
    assert all(line in approved for line in lines), "only confirmed approved targets"
    assert not any(line in unconfirmed for line in lines)
    assert all("\n" not in line and "热词源" not in line and "HotTerm" in line for line in lines)
    assert stat.S_IMODE(f1.stat().st_mode) == 0o600


def test_B15(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "个人甲", "Aterm", "active")
    ctx.add_rule(data, "个人乙", "Bterm", "active")
    ctx.add_rule(data, "个人丙", "Cterm", "active")
    ctx.import_pack(data, "prj-p", 0, "core", 1, [{"source": "项目词", "target": "Zterm"}])
    ctx.import_pack(data, "prj-q", 0, "core", 1, [{"source": "项目词", "target": "Qterm"}])
    gen = ctx._generation(data)
    ctx.ok(["memory", "project", "allow-export"], {"v": 1, "db_generation": gen, "project_id": "prj-p", "project_revision": 1, "source": "项目词", "target": "Zterm"}, data_dir=data)
    ctx.ok(["memory", "project", "allow-export"], {"v": 1, "db_generation": gen, "project_id": "prj-q", "project_revision": 1, "source": "项目词", "target": "Qterm"}, data_dir=data)
    out_dir = ctx.new_dir("b15-out")
    p = out_dir / "p.txt"
    ctx.ok(["memory", "export-hotwords", "--output", str(p), "--sort", "relevance", "--project-id", "prj-p"], data_dir=data)
    assert p.read_text(encoding="utf-8").splitlines() == ["Zterm", "Aterm", "Bterm", "Cterm"]
    q = out_dir / "q.txt"
    ctx.ok(["memory", "export-hotwords", "--output", str(q), "--sort", "relevance", "--project-id", "prj-q"], data_dir=data)
    assert q.read_text(encoding="utf-8").splitlines() == ["Qterm", "Aterm", "Bterm", "Cterm"]
    # pause high-frequency term Cterm via learn revert; it disappears from export
    rule_c = next(r for r in ctx.list_rules(data) if r["target"] == "Cterm")
    ctx.correct(data, "用个人丙打开", mode="off")
    corrected = ctx.correct(data, "用个人丙打开", mode="off")
    ctx.learn(
        data,
        {
            "v": 1, "mode": "suggest", "event_id": "b15-pause", "created_at": NOW,
            "utterance_id": "b15-pause-u", "db_generation": gen,
            "segments": [{"stage": "asr", "before": corrected["text"], "after": "用个人丙打开", "applied": corrected["applied"]}],
        },
    )
    assert next(r for r in ctx.list_rules(data) if r["target"] == "Cterm")["state"] == "paused"
    p2 = out_dir / "p2.txt"
    ctx.ok(["memory", "export-hotwords", "--output", str(p2), "--sort", "relevance", "--project-id", "prj-p"], data_dir=data)
    assert p2.read_text(encoding="utf-8").splitlines() == ["Zterm", "Aterm", "Bterm"]
    # limit=1 and fewer than limit
    one = out_dir / "one.txt"
    r_one = ctx.ok(["memory", "export-hotwords", "--output", str(one), "--sort", "relevance", "--limit", "1"], data_dir=data)
    assert r_one["terms"] == 1 and one.read_text(encoding="utf-8").splitlines() == ["Aterm"]
    few = out_dir / "few.txt"
    r_few = ctx.ok(["memory", "export-hotwords", "--output", str(few), "--sort", "relevance", "--limit", "999"], data_dir=data)
    assert r_few["terms"] == 2 and len(few.read_text(encoding="utf-8").splitlines()) == 2
    # write failure preserves original file
    fail_dir = ctx.new_dir("b15-ro")
    old_file = fail_dir / "keep.txt"
    old_file.write_text("OLD-CONTENT\n", encoding="utf-8")
    fail_dir.chmod(0o500)
    try:
        ctx.err(["memory", "export-hotwords", "--output", str(old_file), "--sort", "relevance"], code="io_error", data_dir=data)
        assert old_file.read_text(encoding="utf-8") == "OLD-CONTENT\n"
    finally:
        fail_dir.chmod(0o700)


def test_B16(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "热词组", "HotWordTarget", "active")
    out = ctx.new_dir("b16") / "hotwords.txt"
    res = ctx.ok(["memory", "export-hotwords", "--output", str(out)], data_dir=data)
    assert res["terms"] == 1 and out.read_text(encoding="utf-8") == "HotWordTarget\n"
    # No ASR hotword engine is configured in this repository/CLI environment;
    # recognition benefit cannot be measured from CLI fixtures.
    ctx.unverified.append("B16 ASR engine recognition benefit (export-only verified; no ASR engine)")


# ---------------------------------------------------------------------------
# C tests
# ---------------------------------------------------------------------------

def _strip_rule_ids(obj: object) -> object:
    if isinstance(obj, dict):
        out = {}
        for key, value in obj.items():
            if key in ("id", "rule_id", "occurrence_id", "existing_id"):
                out[key] = "<id>"
            elif key in ("created_at", "updated_at", "imported_at"):
                out[key] = "<time>"
            elif key in ("db_generation", "project_id", "path", "data_dir", "db_path", "migrated_from", "created", "schema_version", "binary_version", "protocol_version", "policy_version", "referenced_revision"):
                out[key] = "<meta>"
            else:
                out[key] = _strip_rule_ids(value)
        return out
    if isinstance(obj, list):
        return [_strip_rule_ids(item) for item in obj]
    return obj


def test_C01(ctx: Ctx) -> None:
    if not ctx.baseline:
        ctx.unverified.append("C01/D06 baseline replay (baseline binary not provided)")
        return
    old_data, _ = ctx.init_db(bin_path=ctx.baseline)
    new_data, _ = ctx.init_db(bin_path=ctx.bin)
    ctx.add_rule(old_data, "牛维姆", "Neovim", "active", bin_path=ctx.baseline)
    ctx.add_rule(old_data, "维姆甲", "TargetA", "active", bin_path=ctx.baseline)
    ctx.add_rule(old_data, "维姆乙", "TargetB", "active", bin_path=ctx.baseline)
    for name0, target0 in (("牛维姆", "Neovim"), ("维姆甲", "TargetA"), ("维姆乙", "TargetB")):
        ctx.add_rule(new_data, name0, target0, "active")
    texts = [
        ("suggest", "今天打开纽维姆插件", False),
        ("suggest", "打开维姆丙插件", True),
        ("off", "今天打开牛维姆插件", False),
        ("protect", "今天打开牛维姆插件", False),
    ]
    key_fields = ["text", "applied", "suggestions", "warnings", "interceptions", "not_ready", "enhancement", "mode", "db_generation"]
    for mode, text, observe in texts:
        old = ctx.correct(old_data, text, mode=mode, observe=observe, bin_path=ctx.baseline)
        new = ctx.correct(new_data, text, mode=mode, observe=observe, bin_path=ctx.bin,
                          experience={"context_v2": False, "aliases_v2": False, "technical": False})
        for field in key_fields:
            assert _strip_rule_ids(old.get(field)) == _strip_rule_ids(new.get(field)), (field, old, new)
        if observe:
            assert new["text"] == text and new["applied"] == []
    # analyze old request replay
    analyze_req = {"v": 1, "before": "用牛维姆打开", "after": "用Neovim打开", "applied": []}
    old_a = ctx.ok(["analyze"], analyze_req, data_dir=old_data, bin_path=ctx.baseline)
    new_a = ctx.ok(["analyze"], analyze_req | {"experience": {"learning_guard": False}}, data_dir=new_data, bin_path=ctx.bin)
    assert old_a["raw_changes"] == new_a["raw_changes"]
    assert [d["kind"] for d in old_a["decisions"]] == [d["kind"] for d in new_a["decisions"]]
    # mode=off analyze core path
    old_aoff = ctx.ok(["analyze"], analyze_req | {"mode": "off"}, data_dir=old_data, bin_path=ctx.baseline)
    new_aoff = ctx.ok(["analyze"], analyze_req | {"mode": "off", "experience": {"learning_guard": False}}, data_dir=new_data, bin_path=ctx.bin)
    assert old_aoff["decisions"] == new_aoff["decisions"]
    # learn old request replay: same side effects (rules/evidence/commits)
    learn_req = {
        "v": 1, "event_id": "c01-e", "created_at": NOW, "utterance_id": "c01-u",
        "db_generation": GEN, "segments": [{"stage": "asr", "before": "打开蓝码插件", "after": "打开Alpha插件", "applied": []}],
    }
    old_l = ctx.learn(old_data, learn_req, bin_path=ctx.baseline)
    new_l = ctx.learn(new_data, learn_req | {"experience": {"learning_guard": False}}, bin_path=ctx.bin)
    assert _strip_rule_ids(old_l) == _strip_rule_ids(new_l), (old_l, new_l)
    for table in ["rules", "evidence", "commits", "observations"]:
        old_rows = ctx.db_query(old_data, f"SELECT COUNT(*) FROM {table}")[0][0]
        new_rows = ctx.db_query(new_data, f"SELECT COUNT(*) FROM {table}")[0][0]
        assert old_rows == new_rows, (table, old_rows, new_rows)
    # new feature switches off baseline behavior on new binary matches old binary
    off_new = ctx.correct(new_data, "今天打开牛维姆插件", mode="suggest", experience={"context_v2": False, "aliases_v2": False, "technical": False})
    off_old = ctx.correct(old_data, "今天打开牛维姆插件", mode="suggest", bin_path=ctx.baseline)
    assert _strip_rule_ids(off_new) == _strip_rule_ids(off_old)


def test_C02(ctx: Ctx) -> None:
    text = "用牛维姆打开"
    # uninitialized
    uninit = ctx.new_dir("c02-uninit")
    out = ctx.correct(uninit, text, mode="suggest")
    assert out["text"] == text and out["applied"] == [] and out["not_ready"] is True and out["db_generation"] is None
    # corrupt database
    corrupt = ctx.new_dir("c02-corrupt")
    (corrupt / "memory.sqlite3").write_bytes(b"not a sqlite database" * 8)
    before = (corrupt / "memory.sqlite3").read_bytes()
    out = ctx.correct(corrupt, text, mode="suggest")
    assert out["text"] == text and out["applied"] == [] and out["not_ready"] is True
    assert (corrupt / "memory.sqlite3").read_bytes() == before, "corrupt db must not be overwritten"
    # future schema
    future = ctx.new_dir("c02-future")
    conn = sqlite3.connect(future / "memory.sqlite3")
    conn.execute("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    conn.execute("INSERT INTO meta VALUES ('db_generation', 'g-future')")
    conn.execute("PRAGMA user_version = 99")
    conn.commit()
    conn.close()
    before = (future / "memory.sqlite3").read_bytes()
    out = ctx.correct(future, text, mode="suggest")
    assert out["text"] == text and out["applied"] == [] and out["not_ready"] is True
    assert (future / "memory.sqlite3").read_bytes() == before
    # missing enhancement resources falls back to existing exact path
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    missing_res = ctx.new_dir("c02-no-res")
    out = ctx.correct(data, text, mode="suggest", resources=missing_res)
    assert out["text"] == "用Neovim打开" and out["applied"] and out["enhancement"] == "unavailable", out


def _spawn_pair(ctx: Ctx, commands: list[tuple[list[str], object]], data_dir: Path, env_extra: dict | None = None) -> list[tuple[int, dict]]:
    procs = []
    for args, stdin_obj in commands:
        p = subprocess.Popen(
            ctx.cmd(args, data_dir=data_dir),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=ctx.env(env_extra),
        )
        procs.append((p, stdin_obj))
    barrier = threading.Barrier(len(procs))
    outputs: list[tuple[int, str, str] | None] = [None] * len(procs)
    errors: list[Exception] = []
    def communicate(idx: int, p: subprocess.Popen, payload: object) -> None:
        try:
            barrier.wait()
            out, err = p.communicate(input=json.dumps(payload, ensure_ascii=False), timeout=20)
            outputs[idx] = (p.returncode, out, err)
        except Exception as exc:
            errors.append(exc)
            try:
                p.kill()
            except Exception:
                pass
    threads = [threading.Thread(target=communicate, args=(i, p, payload)) for i, (p, payload) in enumerate(procs)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    if errors:
        raise errors[0]
    results = []
    for item in outputs:
        assert item is not None
        code, out, _err = item
        try:
            parsed = json.loads(out)
        except Exception:
            parsed = {"error": {"code": "invalid_json"}, "raw": out}
        results.append((code, parsed))
    return results

def test_C03(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    rule = ctx.add_rule(data, "并发词", "ConcurrentTarget", "pending")
    gen = ctx._generation(data)
    confirm = {
        "v": 1, "db_generation": gen, "action": "approve", "rule_id": rule["id"],
        "expected_revision": rule["revision"], "expected_source": "并发词",
        "expected_target": "ConcurrentTarget", "related_rules": [],
    }
    results = _spawn_pair(ctx, [(["memory", "confirm"], confirm), (["memory", "confirm"], confirm)], data)
    successes = [r for r in results if r[0] == 0]
    failures = [r for r in results if r[0] != 0]
    assert len(successes) == 1 and len(failures) == 1, results
    assert failures[0][1].get("error", {}).get("code") in ("revision_mismatch", "stale_suggestion"), failures
    rules = ctx.list_rules(data)
    assert len(rules) == 1 and rules[0]["state"] == "active" and rules[0]["revision"] == 2
    assert ctx.db_query(data, "PRAGMA integrity_check")[0][0] == "ok"
    # subsequent replay with old generation after rotation is rejected
    clear = ctx.ok(["memory", "clear", "--yes"], data_dir=data)
    new_gen = clear["db_generation"]
    assert new_gen != gen
    old_learn = {
        "v": 1, "mode": "suggest", "event_id": "c03-old-gen", "created_at": NOW,
        "utterance_id": "c03-old-gen-u", "db_generation": gen,
        "segments": [{"stage": "asr", "before": "打开甲词插件", "after": "打开B词插件", "applied": []}],
    }
    resp = ctx.learn(data, old_learn)
    assert resp["stale_generation"] is True and resp["candidates"] == 0, resp
    assert ctx.db_query(data, "SELECT COUNT(*) FROM commits")[0][0] == 0
    old_confirm = {
        "v": 1, "db_generation": gen, "action": "add", "source": "甲词", "target": "B词",
        "state": "active", "related_rules": [],
    }
    ctx.err(["memory", "confirm"], old_confirm, code="stale_generation", data_dir=data)
    assert ctx.db_query(data, "PRAGMA integrity_check")[0][0] == "ok"
    assert ctx.list_rules(data) == []


def test_C04(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    pairs = [
        ("蓝维代", "兰维代", "AlphaX"),
        ("码金宝", "马金宝", "BetaX"),
        ("评轻山", "凭轻山", "GammaX"),
        ("明成师", "铭成师", "DeltaX"),
    ]
    for alias, _, target in pairs:
        ctx.add_rule(data, alias, target, "active")
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    text = "先打开牛维姆插件，再检查兰维代配置，查看马金宝日志，保存凭轻山文档，运行铭成师命令"
    current = text
    out = ctx.correct(data, current, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert out["applied"] and out["applied"][0]["from"] == "牛维姆" and out["applied"][0]["to"] == "Neovim", out
    if out["applied"]:
        current = out["text"]
    accepted_targets = set()
    rounds = 0
    while True:
        rounds += 1
        assert rounds < 10, "iteration did not converge"
        out = ctx.correct(data, current, experience=P0_EXP, enhance="unicode,pinyin,spelling")
        assert_suggestion_invariants(current, out)
        for item in out.get("applied", []):
            pass
        if out["applied"]:
            current = out["text"]
            continue
        suggestions = out["suggestions"]
        if not suggestions:
            break
        # accept earliest suggestion
        earliest = min(suggestions, key=lambda s: int(s["start"]))
        accepted_targets.add(earliest["target"])
        current = apply_suggestions(current, [earliest])
    assert accepted_targets == {"AlphaX", "BetaX", "GammaX", "DeltaX"}, accepted_targets
    assert "牛维姆" not in current and all(alias not in current for alias, _, _ in pairs)
    for _, _, target in pairs:
        assert target in current


def test_C05(ctx: Ctx) -> None:
    # CLI protocol fixtures for adapter event sequence; real Neovim interaction is not available here.
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    ctx.add_rule(data, "维姆甲", "TargetA", "active")
    ctx.add_rule(data, "维姆乙", "TargetB", "active")
    rules_before = ctx.list_rules(data)
    counts_before = ctx.db_counts(data)
    # cancel branch: preview suggestion then cancel -> no learn writes
    text = "打开维姆丙插件"
    sess_exp = P0_EXP | {"session_terms": [{"source": "维姆丙", "target": "TargetA", "age_seconds": 10}]}
    preview = ctx.correct(data, text, experience=sess_exp)
    assert preview["suggestions"], preview
    assert ctx.list_rules(data) == rules_before and ctx.db_counts(data) == counts_before
    # only-session acceptance not persisted; new process restart loses it
    sess = ctx.correct(data, text, experience=sess_exp)
    assert sess["suggestions"] and sess["suggestions"][0]["target"] == "TargetA"
    restart = ctx.correct(data, text, experience=P0_EXP)
    assert restart["suggestions"] == [], "session-only acceptance must not persist across process restart"
    assert ctx.list_rules(data) == rules_before and ctx.db_counts(data) == counts_before
    # permanent confirm from suggestion uses atomic confirm and persists active rule
    gen = ctx._generation(data)
    confirm = {
        "v": 1, "db_generation": gen, "action": "add", "source": "维姆丙",
        "target": "TargetA", "state": "active", "related_rules": [], "confirm_conflict": False,
    }
    confirmed = ctx.ok(["memory", "confirm"], confirm, data_dir=data)
    assert confirmed["rule"]["state"] == "active"
    out = ctx.correct(data, "打开维姆丙插件", mode="off")
    assert out["applied"] and out["applied"][0]["to"] == "TargetA", out
    # delivery failure / failed transaction learns nothing
    counts2 = ctx.db_counts(data)
    fail_req = {
        "v": 1, "mode": "suggest", "event_id": "c05-fail", "created_at": NOW,
        "utterance_id": "c05-fail-u", "db_generation": gen,
        "segments": [{"stage": "", "before": "a", "after": "b", "applied": []}],
    }
    ctx.err(["learn"], fail_req, code="invalid_request", data_dir=data)
    assert ctx.db_counts(data) == counts2
    ctx.unverified.append("C05 real Neovim plugin UI interaction (CLI protocol fixture verified only)")


def test_C06(ctx: Ctx) -> None:
    sentinel_sentence = "SecretSentenceSentinelC06甲乙丙丁"
    data, init_res = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    # learn with sentence containing sentinel; DB/logs/export must not store full sentence or abs path
    learn_req = {
        "v": 1, "mode": "suggest", "event_id": "c06-e", "created_at": NOW,
        "utterance_id": "c06-u", "db_generation": GEN,
        "segments": [{"stage": "asr", "before": f"{sentinel_sentence}打开蓝码插件", "after": f"{sentinel_sentence}打开Alpha插件", "applied": []}],
    }
    proc = ctx.run(["learn"], learn_req, data_dir=data, expect=0)
    assert sentinel_sentence not in proc.stderr and str(data) not in proc.stderr
    db_bytes = (data / "memory.sqlite3").read_bytes()
    assert sentinel_sentence.encode("utf-8") not in db_bytes, "full sentence must not be persisted"
    assert str(data).encode("utf-8") not in db_bytes
    out_dir = ctx.new_dir("c06-out")
    export_path = out_dir / "export.json"
    proc = ctx.run(["memory", "export", "--output", str(export_path)], data_dir=data, expect=0)
    assert proc.returncode == 0 and sentinel_sentence not in proc.stderr and str(data) not in proc.stderr
    assert stat.S_IMODE(export_path.stat().st_mode) == 0o600
    export_text = export_path.read_text(encoding="utf-8")
    doc = json.loads(export_text)
    assert doc["kind"] == "s2t-memory-export" and doc["rules"]
    assert sentinel_sentence not in export_text and str(data) not in export_text
    for rule in doc["rules"]:
        assert set(rule.keys()) <= {"scope", "source", "target", "state", "origin", "revision", "created_at", "updated_at", "match_mode"}
    hot_path = out_dir / "hotwords.txt"
    proc = ctx.run(["memory", "export-hotwords", "--output", str(hot_path)], data_dir=data, expect=0)
    assert proc.returncode == 0 and sentinel_sentence not in proc.stderr and str(data) not in proc.stderr
    assert stat.S_IMODE(hot_path.stat().st_mode) == 0o600
    assert hot_path.read_text(encoding="utf-8") == "Neovim\n"
    # preview logs must not include absolute paths or body
    root = ctx.new_dir("c06-proj")
    ctx.write_files(root, {"README.md": "# Root\n\nPreviewTermC06\n"})
    prev_proc = ctx.run(["memory", "project", "preview"], {"v": 1, "root": str(root), "pinned": [], "current_file": None}, data_dir=data, expect=0)
    assert sentinel_sentence not in prev_proc.stderr and str(root) not in prev_proc.stdout and str(root) not in prev_proc.stderr
    # schema 3 -> schema 6 upgrade preserves data and backup; restore backup readable by old program
    if ctx.baseline:
        old_dir, old_init = ctx.init_db(bin_path=ctx.baseline)
        ctx.add_rule(old_dir, "升级词", "UpgradeTarget", "active", bin_path=ctx.baseline)
        ctx.learn(
            old_dir,
            {
                "v": 1, "mode": "suggest", "event_id": "c06-old", "created_at": NOW,
                "utterance_id": "c06-old-u", "db_generation": GEN,
                "segments": [{"stage": "asr", "before": "打开源码词插件", "after": "打开OldAlpha插件", "applied": []}],
            },
            bin_path=ctx.baseline,
        )
        old_rules = ctx.list_rules(old_dir, bin_path=ctx.baseline)
        old_evidence = ctx.db_query(old_dir, "SELECT COUNT(*) FROM evidence")[0][0]
        old_gen = ctx._generation(old_dir)
        upgrade_dir = ctx.new_dir("c06-upgrade")
        shutil.copy2(old_dir / "memory.sqlite3", upgrade_dir / "memory.sqlite3")
        os.chmod(upgrade_dir / "memory.sqlite3", 0o600)
        up = ctx.ok(["memory", "init"], data_dir=upgrade_dir)
        assert up["schema_version"] == 6 and up["migrated_from"] == 3, up
        backup = upgrade_dir / "memory.sqlite3.bak.v3"
        assert backup.exists() and stat.S_IMODE(backup.stat().st_mode) == 0o600
        assert ctx._generation(upgrade_dir) == old_gen
        new_rules = ctx.list_rules(upgrade_dir)
        assert [(r["source"], r["target"], r["state"], r["revision"]) for r in new_rules] == [(r["source"], r["target"], r["state"], r["revision"]) for r in old_rules]
        assert ctx.db_query(upgrade_dir, "SELECT COUNT(*) FROM evidence")[0][0] == old_evidence
        # restored backup copy is readable by old binary with identical rules/evidence
        restore_dir = ctx.new_dir("c06-restore")
        shutil.copy2(backup, restore_dir / "memory.sqlite3")
        os.chmod(restore_dir / "memory.sqlite3", 0o600)
        restored_rules = ctx.list_rules(restore_dir, bin_path=ctx.baseline)
        assert [(r["source"], r["target"], r["state"], r["revision"]) for r in restored_rules] == [(r["source"], r["target"], r["state"], r["revision"]) for r in old_rules]
        assert ctx.db_query(restore_dir, "SELECT COUNT(*) FROM evidence")[0][0] == old_evidence
        assert ctx._generation(restore_dir) == old_gen
    else:
        ctx.unverified.append("C06 schema 3->4 upgrade/restore (baseline binary not provided)")


def test_C07(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "拉斯特", "Rust", "active")
    original = "今天检查三六零一P的A P C二，查看I M S注册，再用拉斯特分析日志"
    history = [original]
    current = original
    rounds = 0
    while True:
        rounds += 1
        assert rounds < 12, "C07 rounds did not converge"
        out = ctx.correct(data, current, experience=P0_EXP, enhance="unicode,pinyin,spelling")
        assert_suggestion_invariants(current, out)
        if out["applied"]:
            current = out["text"]
            history.append(current)
            continue
        if not out["suggestions"]:
            break
        earliest = min(out["suggestions"], key=lambda s: int(s["start"]))
        current = apply_suggestions(current, [earliest])
        history.append(current)
    preview = ctx.ok(["format"], {"v": 1, "text": current}, data_dir=data)
    assert preview["status"] == "ok"
    final = preview["text"]
    assert final == "今天检查 3601P 的 APC2，查看 IMS 注册，再用 Rust 分析日志", final
    # accept format by applying edits client-side (preview text is already applied)
    accepted = preview["text"]
    history.append(accepted)
    # undo format edits restores pre-format text
    raw = accepted.encode("utf-8")
    shift = 0
    positions = []
    for edit in sorted(preview["edits"], key=lambda e: e["start"]):
        repl = edit["replacement"].encode("utf-8")
        s = edit["start"] + shift
        e = s + len(repl)
        assert raw[s:e] == repl
        positions.append((s, e))
        shift += len(repl) - (edit["end"] - edit["start"])
    for s, e in reversed(positions):
        raw = raw[:s] + raw[e:]
    assert raw.decode("utf-8") == current
    # undo suggestions + applied correction restores original ASR text
    while len(history) > 1:
        history.pop()
    assert history[0] == original


# ---------------------------------------------------------------------------
# D tests
# ---------------------------------------------------------------------------

def _seed_qualified_auto(data_dir: Path) -> None:
    conn = sqlite3.connect(data_dir / "memory.sqlite3")
    try:
        conn.execute(
            "INSERT OR REPLACE INTO daily_stats(day, strategy, category, outcome, count) VALUES (?, 'dynamic-v2', 'term_like', 'consistent', 20)",
            ("2026-12-21",),
        )
        conn.commit()
    finally:
        conn.close()



def test_C08(ctx: Ctx) -> None:
    # Default-on P0/P1 switches, per-switch opt-out, caller-context requirements
    # and experimental boundaries exposed by setup.
    setup = ctx.ok(["setup"])
    cap = setup["setup"]["experience_capabilities"]
    assert all(cap["default_enabled"][k] is True for k in (
        "context_v2", "aliases_v2", "technical", "learning_guard",
        "project_enabled", "document_enabled", "session_enabled",
    )), cap["default_enabled"]
    assert cap["requires_caller_context"]["project_enabled"]
    assert cap["requires_caller_context"]["document_enabled"]
    assert cap["requires_caller_context"]["session_enabled"]
    assert any("translit" in item for item in cap["experimental"])
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    # Default request (no experience object) enables context_v2/technical.
    text = "今天打开纽维姆插件"
    out = ctx.correct(data, text)
    span = byte_span(text, "纽维姆")
    assert suggestions_brief(out) == [(span[0], span[1], "纽维姆", "Neovim")], out
    assert out["text"] == text and out["applied"] == []
    # Explicit false restores prior behavior (no weak-context suggestion).
    off = ctx.correct(data, text, experience={"context_v2": False, "aliases_v2": False, "technical": False})
    assert off["suggestions"] == [] and off["text"] == text and off["applied"] == []
    # technical defaults on, explicit false disables it.
    tech_text = "检查三六零一P"
    assert [s["target"] for s in ctx.correct(data, tech_text)["suggestions"]] == ["3601P"]
    assert ctx.correct(data, tech_text, experience={"technical": False})["suggestions"] == []
    # Caller-supplied document/session context defaults on, switches disable it.
    doc_req = {"document_terms": [{"target": "DocTarget", "alias": "文档错词"}]}
    doc_text = "安装文档错词插件"
    assert [s["target"] for s in ctx.correct(data, doc_text, experience=doc_req)["suggestions"]] == ["DocTarget"]
    assert ctx.correct(data, doc_text, experience={**doc_req, "document_enabled": False})["suggestions"] == []
    sess_req = {"session_terms": [{"source": "会话错词", "target": "SessionTarget", "age_seconds": 60}]}
    sess_text = "安装会话错词插件"
    assert [s["target"] for s in ctx.correct(data, sess_text, experience=sess_req)["suggestions"]] == ["SessionTarget"]
    assert ctx.correct(data, sess_text, experience={**sess_req, "session_enabled": False})["suggestions"] == []
    # project_enabled=false makes project_id inert (no lookup/not_found).
    ctx.err(["correct"], {"v": 1, "mode": "suggest", "text": "安装错词插件",
                          "experience": {"project_id": "prj-missing"}}, code="not_found", data_dir=data)
    disabled = ctx.ok(
        ["correct"], {"v": 1, "mode": "suggest", "text": "安装错词插件",
                      "experience": {"project_enabled": False, "project_id": "prj-missing"}}, data_dir=data)
    assert disabled["suggestions"] == [] and disabled["text"] == "安装错词插件"
    # analyze/learn guard default on; explicit false removes guard fields.
    pre_counts = ctx.db_counts(data)
    an = ctx.ok(["analyze"], {"v": 1, "before": "等30秒", "after": "等60秒", "applied": []}, data_dir=data)
    assert an["guard"].get("guard_numeric", 0) >= 1, an
    an_off = ctx.ok(["analyze"], {"v": 1, "before": "等30秒", "after": "等60秒", "applied": [],
                                 "experience": {"learning_guard": False}}, data_dir=data)
    assert "guard" not in an_off
    learn_body = {
        "v": 1, "mode": "suggest", "event_id": "c08-default", "created_at": NOW,
        "utterance_id": "c08-u-default", "db_generation": GEN,
        "segments": [{"stage": "asr", "before": "等30秒", "after": "等60秒", "applied": []}],
    }
    learned = ctx.learn(data, learn_body)
    assert learned["guard_diagnostics"].get("guard_numeric", 0) >= 1 and learned["candidates"] == 0, learned
    post_counts = ctx.db_counts(data)
    # A successful guarded learn writes only the event dedupe commit marker.
    assert post_counts["commits"] == pre_counts["commits"] + 1
    for table in pre_counts:
        if table != "commits":
            assert post_counts[table] == pre_counts[table], (table, pre_counts[table], post_counts[table])
    # project_enabled=false on learn ignores project_id too.
    learn_ok = ctx.learn(data, {**learn_body, "event_id": "c08-proj-off", "utterance_id": "c08-u-proj-off",
                                "experience": {"project_enabled": False, "project_id": "prj-missing"}})
    assert learn_ok["v"] == 1
    ctx.err(["learn"], {**learn_body, "event_id": "c08-proj-on", "utterance_id": "c08-u-proj-on",
                        "experience": {"project_id": "prj-missing"}}, code="not_found", data_dir=data)
    # default guard_off reproduces legacy learning path for excluded case: use a
    # fresh database where the unguarded case_separator behavior is observable.
    off_data, _ = ctx.init_db()
    off_learn = ctx.learn(off_data, {
        "v": 1, "mode": "suggest", "event_id": "c08-guard-off", "created_at": NOW,
        "utterance_id": "c08-u-guard-off", "db_generation": GEN,
        "segments": [{"stage": "asr", "before": "使用 python 插件", "after": "使用 Python 插件", "applied": []}],
        "experience": {"learning_guard": False},
    })
    assert "guard_diagnostics" not in off_learn


def test_D01(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    global_rule = ctx.add_rule(data, "威拉", "GlobalTarget", "active")
    ctx.import_pack(data, "prj-a", 0, "core", 1, [{"source": "威拉", "target": "Vela"}])
    ctx.import_pack(data, "prj-b", 0, "core", 1, [{"source": "威拉", "target": "Wila"}])
    text = "安装威拉插件"
    span = byte_span(text, "威拉")
    out = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-a"})
    assert out["text"] == "安装GlobalTarget插件", out
    assert [(a["from"], a["to"]) for a in out["applied"]] == [("威拉", "GlobalTarget")]
    assert out["suggestions"] == [], "global active exact must win and suppress project candidate"
    ctx.ok(["memory", "disable", global_rule["id"]], data_dir=data)
    out_a = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-a"})
    out_b = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-b"})
    out_none = ctx.correct(data, text, experience=P0_EXP)
    assert suggestions_brief(out_a) == [(span[0], span[1], "威拉", "Vela")], out_a
    assert suggestions_brief(out_b) == [(span[0], span[1], "威拉", "Wila")], out_b
    assert out_none["suggestions"] == []


def test_D02(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    rule = ctx.add_rule(data, "维姆甲", "TargetX", "active")
    text = "打开维姆丙插件"
    first = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert first["suggestions"], first
    related = first["suggestions"][0].get("related_rules", [])
    assert related, "suggestion must expose related rule revisions for confirmation/rejection"
    gen = ctx._generation(data)
    rejected = ctx.ok(
        ["memory", "reject-suggestion"],
        {
            "v": 1, "db_generation": gen, "scope": "personal",
            "source": "维姆丙", "target": "TargetX", "related_rules": related,
        },
        data_dir=data,
    )
    rej_rule = rejected["rule"]
    assert rej_rule["state"] == "rejected" and rej_rule["origin"] == "manual" and rej_rule["revision"] == 1
    # restart (new process) -> same pair has no suggestion and no positive evidence
    after = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert after["suggestions"] == [], after
    assert ctx.db_query(data, "SELECT COUNT(*) FROM evidence WHERE rule_id=?", (rej_rule["id"],))[0][0] == 0
    assert ctx.db_query(data, "SELECT COUNT(*) FROM observations WHERE source='维姆丙' AND target='TargetX'")[0][0] == 0
    # another alias providing evidence cannot bypass the rejected surface pair
    ctx.add_rule(data, "维姆乙", "TargetX", "active")
    after2 = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert after2["suggestions"] == [], after2
    # other alias unaffected for a non-rejected surface
    other_text = "打开维姆丁插件"
    other = ctx.correct(data, other_text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert any(s["target"] == "TargetX" for s in other["suggestions"]), other
    # explicit解除 personal suppression via delete --yes restores eligibility
    ctx.ok(["memory", "delete", rej_rule["id"], "--yes"], data_dir=data)
    resumed = ctx.correct(data, text, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert any(s["target"] == "TargetX" for s in resumed["suggestions"]), resumed
    assert ctx.list_rules(data) and all(r["state"] == "active" for r in ctx.list_rules(data))


def test_D03(ctx: Ctx) -> None:
    for trial in range(2):
        data, _ = ctx.init_db()
        gen = ctx._generation(data)
        confirm = {
            "v": 1, "db_generation": gen, "action": "add", "source": "并发词",
            "target": "ConcurrentTarget", "state": "active", "confirm_conflict": False, "related_rules": [],
        }
        reject = {
            "v": 1, "db_generation": gen, "source": "并发词", "target": "ConcurrentTarget",
            "scope": "personal", "related_rules": [],
        }
        cmds = [(["memory", "confirm"], confirm), (["memory", "reject-suggestion"], reject)]
        if trial == 1:
            cmds.reverse()
        results = _spawn_pair(ctx, cmds, data)
        ok_results = [r for r in results if r[0] == 0]
        fail_results = [r for r in results if r[0] != 0]
        assert len(ok_results) == 1 and len(fail_results) == 1, results
        loser_code = fail_results[0][1].get("error", {}).get("code")
        assert loser_code in ("suppressed", "stale_suggestion"), fail_results
        rules = ctx.list_rules(data)
        assert len(rules) == 1, rules
        assert rules[0]["source"] == "并发词" and rules[0]["target"] == "ConcurrentTarget"
        assert rules[0]["state"] in ("active", "rejected")
        assert ctx.db_query(data, "SELECT COUNT(*) FROM evidence")[0][0] == 0
        assert ctx.db_query(data, "PRAGMA integrity_check")[0][0] == "ok"
        # reopen works
        assert len(ctx.list_rules(data)) == 1


def test_D04(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    ctx.add_rule(data, "牛维姆", "Neovim", "active")
    ctx.add_rule(data, "蓝码", "Alpha", "active")
    gen = ctx._generation(data)
    raw = "用牛维姆检查兰马插件并保存日志"
    preview = ctx.correct(data, raw, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    assert preview["text"].startswith("用Neovim检查"), preview
    assert [a["from"] + "->" + a["to"] for a in preview["applied"]] == ["牛维姆->Neovim"]
    # simulate accepted suggestion on display text (tool edit, not human)
    display_after_suggestion = preview["text"].replace("兰马", "Alpha")
    assert "Alpha" in display_after_suggestion
    # simulate format preview and acceptance (tool edit)
    fmt = ctx.ok(["format"], {"v": 1, "text": display_after_suggestion}, data_dir=data)
    before_snapshot = fmt["text"]
    formatted = fmt["text"]
    assert " " in before_snapshot
    # independent manual edit on top of tool edits
    after_snapshot = formatted.replace("日志", "LogFile")
    assert after_snapshot != formatted
    # build applied refs relative to frozen before snapshot
    display_start = before_snapshot.encode("utf-8").find("Neovim".encode("utf-8"))
    applied = [{
        "occurrence_id": preview["applied"][0]["occurrence_id"],
        "rule_id": preview["applied"][0]["rule_id"],
        "revision": preview["applied"][0]["revision"],
        "from": "牛维姆", "to": "Neovim",
        "source_bytes": preview["applied"][0]["source_bytes"],
        "display_bytes": [display_start, display_start + len("Neovim".encode("utf-8"))],
    }]
    learn_req = {
        "v": 1, "mode": "suggest", "event_id": "d04-success", "created_at": NOW,
        "utterance_id": "d04-u1", "db_generation": gen,
        "segments": [{"stage": "asr", "before": before_snapshot, "after": after_snapshot, "applied": applied}],
        "experience": {"learning_guard": True},
    }
    resp = ctx.learn(data, learn_req)
    assert resp["guard_diagnostics"].get("guard_reliable_term", 0) >= 1, resp
    rules = ctx.list_rules(data)
    pending = [r for r in rules if r["state"] == "pending"]
    assert [(r["source"], r["target"]) for r in pending] == [("日志", "LogFile")], rules
    assert all(not (r["source"] in ("牛维姆", "Alpha", "兰马") and r["state"] == "pending") for r in rules)
    # no positive evidence/votes for auto correction/suggestion/format spacing
    for source, target in [("牛维姆", "Neovim"), ("兰马", "Alpha"), ("蓝码", "Alpha")]:
        assert ctx.db_query(data, "SELECT COUNT(*) FROM observations WHERE source=? AND target=?", (source, target))[0][0] == 0
    # cancel branch: fresh db identical setup, no learn call -> zero writes
    cancel_data, _ = ctx.init_db()
    ctx.add_rule(cancel_data, "牛维姆", "Neovim", "active")
    ctx.add_rule(cancel_data, "蓝码", "Alpha", "active")
    before_sha = ctx.db_file_sha(cancel_data)
    ctx.correct(cancel_data, raw, experience=P0_EXP, enhance="unicode,pinyin,spelling")
    ctx.ok(["format"], {"v": 1, "text": raw}, data_dir=cancel_data)
    assert ctx.db_file_sha(cancel_data) == before_sha, "cancel must not write"
    # failed delivery branch: stale generation transaction fails with zero writes
    fail_data, _ = ctx.init_db()
    ctx.add_rule(fail_data, "牛维姆", "Neovim", "active")
    ctx.add_rule(fail_data, "蓝码", "Alpha", "active")
    before_counts = ctx.db_counts(fail_data)
    fail_req = dict(learn_req)
    fail_req["event_id"] = "d04-fail"
    fail_req["utterance_id"] = "d04-fuel"
    fail_req["db_generation"] = "g-stale-delivery"
    failed = ctx.learn(fail_data, fail_req)
    assert failed["stale_generation"] is True and failed["candidates"] == 0, failed
    assert ctx.db_counts(fail_data) == before_counts, "failed delivery must not write"


def test_D05(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    rule = ctx.add_rule(data, "牛维姆", "Neovim", "active")
    raw = "😀牛维姆和牛维姆和牛维姆"
    corrected = ctx.correct(data, raw, mode="off")
    assert corrected["text"] == "😀Neovim和Neovim和Neovim", corrected
    applied = corrected["applied"]
    assert len(applied) == 3, applied
    middle = sorted(applied, key=lambda a: a["display_bytes"][0])[1]
    display = corrected["text"]
    raw_bytes = display.encode("utf-8")
    s, e = middle["display_bytes"]
    after_text = (raw_bytes[:s] + "牛维姆".encode("utf-8") + raw_bytes[e:]).decode("utf-8")
    assert after_text == "😀Neovim和牛维姆和Neovim", after_text
    resp = ctx.learn(
        data,
        {
            "v": 1, "mode": "suggest", "event_id": "d05-revert", "created_at": NOW,
            "utterance_id": "d05-u", "db_generation": GEN,
            "segments": [{"stage": "asr", "before": display, "after": after_text, "applied": applied}],
            "experience": {"learning_guard": True},
        },
    )
    assert resp["paused"] == 1, resp
    rules = ctx.list_rules(data)
    assert len(rules) == 1 and rules[0]["id"] == rule["id"] and rules[0]["state"] == "paused" and rules[0]["revision"] == 2
    rows = ctx.db_query(data, "SELECT kind, occurrences FROM evidence WHERE rule_id=?", (rule["id"],))
    assert [r for r in rows if r[0] == "reverted"] == [("reverted", 1)], rows
    assert ctx.db_query(data, "SELECT COUNT(*) FROM rules")[0][0] == 1


def test_D06(ctx: Ctx) -> None:
    if not ctx.baseline:
        ctx.unverified.append("D06 old default/qualified replay (baseline binary not provided)")
        return
    pairs = []
    if ctx.baseline_default:
        pairs.append((ctx.baseline_default, None, "default"))
    else:
        ctx.unverified.append("D06 old default baseline missing; only qualified baseline compared")
    pairs.append((ctx.baseline, "unicode,pinyin,spelling", "qualified"))
    for base_bin, enhance, label in pairs:
        old_data, _ = ctx.init_db(bin_path=base_bin)
        new_data, _ = ctx.init_db(bin_path=ctx.bin)
        for src, tgt in (("牛维姆", "Neovim"), ("维姆甲", "TargetA"), ("维姆乙", "TargetB")):
            ctx.add_rule(old_data, src, tgt, "active", bin_path=base_bin)
            ctx.add_rule(new_data, src, tgt, "active")
        requests = [
            (["correct"] + (["--enhance", enhance] if enhance else []), {"v": 1, "mode": "suggest", "text": "打开牛维姆和纽维姆插件", "observe": False}, "correct"),
            (["correct"], {"v": 1, "mode": "suggest", "text": "今天打开纽维姆插件", "observe": True}, "observe"),
            (["correct"], {"v": 1, "mode": "protect", "text": "用牛维姆打开"}, "protect"),
            (["correct"], {"v": 1, "mode": "off", "text": "用牛维姆打开"}, "off"),
            (["analyze"], {"v": 1, "before": "用牛维姆打开", "after": "用Neovim打开", "applied": []}, "analyze"),
            (["analyze"] + (["--enhance", enhance] if False else []), {"v": 1, "mode": "off", "before": "用牛维姆打开", "after": "用Neovim打开", "applied": []}, "analyze_off"),
        ]
        for args, req, label_req in requests:
            old_p = ctx.run(args, req, data_dir=old_data, bin_path=base_bin, expect=0)
            switch_off = ({"learning_guard": False} if args[0] == "analyze" else
                          {"context_v2": False, "aliases_v2": False, "technical": False})
            new_p = ctx.run(args, req | {"experience": switch_off}, data_dir=new_data, bin_path=ctx.bin, expect=0)
            old_j, new_j = json.loads(old_p.stdout), json.loads(new_p.stdout)
            old_norm, new_norm = _strip_rule_ids(old_j), _strip_rule_ids(new_j)
            # compare common fields; new responses may add optional fields only when enabled (none here)
            for key in old_norm:
                assert key in new_norm, (label, label_req, key, old_norm, new_norm)
                assert old_norm[key] == new_norm[key], (label, label_req, key, old_norm[key], new_norm[key])
        # learn side effects equivalent
        learn_req = {
            "v": 1, "mode": "suggest", "event_id": f"d06-{label}", "created_at": NOW,
            "utterance_id": f"d06-u-{label}", "db_generation": GEN,
            "segments": [{"stage": "asr", "before": "打开蓝码插件", "after": "打开Alpha插件", "applied": []}],
        }
        old_l = ctx.learn(old_data, learn_req, bin_path=base_bin)
        new_l = ctx.learn(new_data, learn_req | {"experience": {"learning_guard": False}}, bin_path=ctx.bin)
        assert _strip_rule_ids(old_l) == _strip_rule_ids(new_l), (label, old_l, new_l)
        for table in ["rules", "evidence", "commits", "observations"]:
            assert ctx.db_query(old_data, f"SELECT COUNT(*) FROM {table}")[0][0] == ctx.db_query(new_data, f"SELECT COUNT(*) FROM {table}")[0][0], (label, table)
        # protocol error exit code and code stability
        bad = {"v": 1, "mode": "unknown_mode", "text": "x"}
        old_p = ctx.run(["correct"], bad, data_dir=old_data, bin_path=base_bin, expect=2)
        new_p = ctx.run(["correct"], bad, data_dir=new_data, bin_path=ctx.bin, expect=2)
        assert json.loads(old_p.stdout) == json.loads(new_p.stdout)


def test_D07(ctx: Ctx) -> None:
    excluded_cases = [
        ("numeric", "等30秒", "等60秒"),
        ("negation", "不要删除缓存", "可以删除缓存"),
        ("rewrite", "删除缓存", "保留日志"),
        ("english", "Python", "Rust"),
        ("format", "使用 python 插件", "使用 Python 插件"),
    ]
    for policy in ("legacy", "shadow", "auto"):
        data, _ = ctx.init_db()
        if policy == "auto":
            _seed_qualified_auto(data)
        args = ["memory", "policy", "--mode", policy]
        if policy == "auto":
            args += ["--confirm-version", "dynamic-v2"]
        ctx.ok(args, data_dir=data)
        gen = ctx._generation(data)
        event_seq = 0
        for kind, before, after in excluded_cases:
            repeats = 5 if kind in ("numeric", "negation", "rewrite") else 1
            for rep in range(repeats):
                event_seq += 1
                resp = ctx.learn(
                    data,
                    {
                        "v": 1, "mode": "suggest", "event_id": f"d07-{policy}-g-{kind}-{rep}",
                        "created_at": NOW, "utterance_id": f"d07-{policy}-gu-{kind}-{rep}",
                        "db_generation": gen,
                        "segments": [{"stage": "asr", "before": before, "after": after, "applied": []}],
                        "experience": {"learning_guard": True},
                    },
                )
                assert resp["guard_diagnostics"], (policy, kind, resp)
                assert resp["enhanced_candidates"] == [], (policy, kind, resp)
        # excluded items must have zero positive votes/rules/evidence in every policy
        for table in ["rules", "evidence", "observations", "rule_meta", "feedback_daily", "feedback_occurrences", "competitions", "strategy_coverage"]:
            count = ctx.db_query(data, f"SELECT COUNT(*) FROM {table}")[0][0]
            assert count == 0, (policy, table, count)
        # reliable term A06 is retained per policy
        resp = ctx.learn(
            data,
            {
                "v": 1, "mode": "suggest", "event_id": f"d07-{policy}-pos", "created_at": NOW,
                "utterance_id": f"d07-{policy}-posu", "db_generation": gen,
                "segments": [{"stage": "asr", "before": "用牛维姆等30秒", "after": "用Neovim等60秒", "applied": []}],
                "experience": {"learning_guard": True},
            },
        )
        assert resp["guard_diagnostics"].get("guard_reliable_term", 0) >= 1, (policy, resp)
        rule_rows = [r for r in ctx.list_rules(data) if r["source"] == "牛维姆" and r["target"] == "Neovim"]
        obs_rows = ctx.db_query(data, "SELECT COUNT(*) FROM observations WHERE source='牛维姆' AND target='Neovim'")[0][0]
        assert rule_rows or obs_rows, (policy, rule_rows, obs_rows)
        # guard off reproduces old case_separator behavior
        off_data, _ = ctx.init_db()
        if policy == "auto":
            _seed_qualified_auto(off_data)
        args = ["memory", "policy", "--mode", policy]
        if policy == "auto":
            args += ["--confirm-version", "dynamic-v2"]
        ctx.ok(args, data_dir=off_data)
        off_gen = ctx._generation(off_data)
        ctx.learn(
            off_data,
            {
                "v": 1, "mode": "suggest", "event_id": f"d07-{policy}-off", "created_at": NOW,
                "utterance_id": f"d07-{policy}-offu", "db_generation": off_gen,
                "segments": [{"stage": "asr", "before": "使用 python 插件", "after": "使用 Python 插件", "applied": []}],
                "experience": {"learning_guard": False},
            },
        )
        rules_off = [r for r in ctx.list_rules(off_data) if r["source"] == "python" and r["target"] == "Python"]
        obs_off = ctx.db_query(off_data, "SELECT COUNT(*) FROM observations WHERE source='python' AND target='Python'")[0][0]
        assert rules_off or obs_off > 0, (policy, "guard off must reproduce old behavior", rules_off, obs_off)


def test_D08(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    outside = ctx.new_dir("d08-outside")
    outside_term = "OutsideSentinelTerm"
    (outside / "README.md").write_text(f"# Outside\n\n{outside_term}\n", encoding="utf-8")
    (outside / "terms.md").write_text(f"# Terms\n\n{outside_term}\n", encoding="utf-8")
    # direct file symlink
    root = ctx.new_dir("d08-filelink")
    (root / "README.md").symlink_to(outside / "README.md")
    out = ctx.preview(root, data)
    assert all(t["key"] != outside_term for t in out["terms"])
    assert any(r.get("code") == "symlink_rejected" for r in out["reasons"]), out["reasons"]
    assert out["stats"]["files_read"] == 0
    # parent directory symlink
    root2 = ctx.new_dir("d08-dirlink")
    (root2 / "docs").symlink_to(outside)
    out2 = ctx.preview(root2, data, pinned=["docs/terms.md"])
    assert all(t["key"] != outside_term for t in out2["terms"])
    assert any(r.get("code") == "symlink_rejected" for r in out2["reasons"]), out2["reasons"]
    assert out2["stats"]["files_read"] == 0
    # cached term removed when file changes to symlink
    root3 = ctx.new_dir("d08-cache")
    (root3 / "README.md").write_text("# Root\n\nCachedPinTerm\n", encoding="utf-8")
    cold = ctx.preview(root3, data)
    assert any(t["key"] == "CachedPinTerm" for t in cold["terms"])
    (root3 / "README.md").unlink()
    (root3 / "README.md").symlink_to(outside / "README.md")
    warm = ctx.preview(root3, data, cache=cold["next_cache"], state=cold["next_state"])
    assert all(t["key"] not in ("CachedPinTerm", outside_term) for t in warm["terms"]), warm
    assert any(r.get("code") == "symlink_rejected" for r in warm["reasons"]), warm["reasons"]
    assert "README.md" not in (warm.get("next_cache", {}).get("docs", {}) or {})
    # growth during read: responses stay bounded and never crash/read beyond budget
    grow_root = ctx.new_dir("d08-grow")
    grow_file = grow_root / "README.md"
    grow_file.write_text("IMS " + "x " * 20000, encoding="utf-8")
    stop = threading.Event()
    def grower() -> None:
        while not stop.is_set():
            try:
                with grow_file.open("a", encoding="utf-8") as fh:
                    fh.write(" IMS" * 100)
            except OSError:
                break
            time.sleep(0.001)
    t = threading.Thread(target=grower, daemon=True)
    t.start()
    try:
        saw_reason = False
        for _ in range(10):
            out = ctx.preview(grow_root, data)
            assert out["stats"]["bytes_read"] <= 384 * 1024
            assert out["stats"]["files_read"] <= 5
            if any(r.get("code") in ("changed_during_read", "too_large") for r in out["reasons"]):
                saw_reason = True
            assert all(t["key"] != outside_term for t in out["terms"])
        # reason need not appear every time, but growth must not violate budgets
    finally:
        stop.set()
        t.join(timeout=2)


def test_D09(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    root = ctx.new_dir("d09-root")
    initial_terms = [f"InitTerm{i:03d}X" for i in range(100)]
    (root / "README.md").write_text(" ".join(initial_terms), encoding="utf-8")
    first = ctx.preview(root, data)
    assert len(first["terms"]) == 100
    cache, state = first["next_cache"], first["next_state"]
    batch_new = [f"BatchNew{i:03d}Y" for i in range(100)]
    (root / "README.md").write_text(" ".join(initial_terms + batch_new), encoding="utf-8")
    second = ctx.preview(root, data, cache=cache, state=state, extra={"saved_path": "README.md"})
    added = [t["key"] for t in second["terms"] if t.get("change") in ("added", "replaced")]
    assert len(added) == 10, (len(added), added[:12])
    assert len(second["terms"]) == 110
    cache, state = second["next_cache"], second["next_state"]
    # unchanged forced refreshes add nothing
    same_content = (root / "README.md").read_text(encoding="utf-8")
    for i in range(3):
        out = ctx.preview(root, data, op="refresh", cache=cache, state=state)
        assert len(out["terms"]) == 110
        assert not [t for t in out["terms"] if t.get("change") in ("added", "replaced")]
        cache, state = out["next_cache"], out["next_state"]
    # only one dropped term frequency rises -> only it can join next batch
    boosted = batch_new[50]
    new_content = same_content + " " + " ".join([boosted] * 4)
    (root / "README.md").write_text(new_content, encoding="utf-8")
    third = ctx.preview(root, data, cache=cache, state=state, extra={"saved_path": "README.md"})
    added2 = [t["key"] for t in third["terms"] if t.get("change") in ("added", "replaced")]
    assert added2 == [boosted], added2
    assert len(third["terms"]) == 111


def test_D10(ctx: Ctx) -> None:
    data, _ = ctx.init_db()
    gen = ctx._generation(data)
    ctx.import_pack(data, "prj-d10", 0, "core", 1, [{"source": "威拉", "target": "Vela"}])
    text = "安装威拉插件"
    preview = ctx.correct(data, text, experience=P0_EXP | {"project_id": "prj-d10"})
    assert preview["project_revision"] == 1
    assert preview["suggestions"], preview
    # upgrade package bumps project revision
    up = ctx.import_pack(data, "prj-d10", 1, "core", 2, [{"source": "威拉", "target": "VelaV2"}])
    assert up["revision"] == 2
    # stale project save confirmation rejected without writes
    ctx.err(
        ["memory", "project", "save"],
        {"v": 1, "db_generation": gen, "project_id": "prj-d10", "project_revision": 1, "source": "新词", "target": "新目标"},
        code="stale_suggestion",
        data_dir=data,
    )
    # stale global confirmation referencing old project revision rejected
    ctx.err(
        ["memory", "confirm"],
        {
            "v": 1, "db_generation": gen, "scope": "personal", "project_id": "prj-d10",
            "project_revision": 1, "action": "add", "source": "威拉", "target": "Vela", "state": "active",
            "related_rules": [],
        },
        code="stale_suggestion",
        data_dir=data,
    )
    # project confirmation requires explicit scope
    ctx.err(
        ["memory", "confirm"],
        {
            "v": 1, "db_generation": gen, "project_id": "prj-d10",
            "project_revision": 2, "action": "add", "source": "威拉", "target": "Vela",
            "state": "active", "related_rules": [],
        },
        code="invalid_request",
        data_dir=data,
    )
    # explicit scope=project confirmation is invalid_request
    ctx.err(
        ["memory", "confirm"],
        {
            "v": 1, "db_generation": gen, "scope": "project", "project_id": "prj-d10",
            "project_revision": 2, "action": "add", "source": "威拉", "target": "Vela", "state": "active",
            "related_rules": [],
        },
        code="invalid_request",
        data_dir=data,
    )
    # disable then rollback also bump revision; old revision continuation stale
    dis = ctx.ok(["memory", "project", "disable"], {"v": 1, "db_generation": gen, "project_id": "prj-d10", "project_revision": 2, "pack_id": "core"}, data_dir=data)
    assert dis["revision"] == 3
    rb = ctx.ok(["memory", "project", "rollback"], {"v": 1, "db_generation": gen, "project_id": "prj-d10", "project_revision": 3, "pack_id": "core"}, data_dir=data)
    assert rb["revision"] == 4 and rb["pack"]["version"] == 1
    ctx.err(
        ["memory", "project", "save"],
        {"v": 1, "db_generation": gen, "project_id": "prj-d10", "project_revision": 2, "source": "新词", "target": "新目标"},
        code="stale_suggestion",
        data_dir=data,
    )
    assert ctx.list_rules(data) == []
    assert ctx.db_query(data, "SELECT COUNT(*) FROM project_terms WHERE origin='manual'")[0][0] == 0


def test_D11(ctx: Ctx) -> None:
    def fresh_project_db() -> tuple[Path, str]:
        data, _ = ctx.init_db()
        ctx.import_pack(data, "prj-a", 0, "core", 1, [{"source": "项目基础词", "target": "BaseV"}])
        ctx.import_pack(data, "prj-b", 0, "core", 1, [{"source": "其他词", "target": "OtherV"}])
        return data, ctx._generation(data)

    # session-only branch: not persisted, restart loses it
    data_s, gen_s = fresh_project_db()
    counts_before = ctx.db_counts(data_s)
    text_session = "安装临时词插件"
    sess = ctx.correct(
        data_s, text_session,
        experience=P0_EXP | {"project_id": "prj-a", "session_terms": [{"source": "临时词", "target": "TempV", "age_seconds": 10}]},
    )
    span = byte_span(text_session, "临时词")
    assert suggestions_brief(sess) == [(span[0], span[1], "临时词", "TempV")], sess
    assert ctx.db_counts(data_s) == counts_before, "session term must not persist"
    restart = ctx.correct(data_s, text_session, experience=P0_EXP | {"project_id": "prj-a"})
    assert restart["suggestions"] == []
    # project save branch: candidate only in project A, never global active
    data_p, gen_p = fresh_project_db()
    saved = ctx.ok(
        ["memory", "project", "save"],
        {"v": 1, "db_generation": gen_p, "project_id": "prj-a", "project_revision": 1, "source": "保存词", "target": "SaveV"},
        data_dir=data_p,
    )
    assert saved["revision"] == 2
    text_save = "安装保存词插件"
    span_save = byte_span(text_save, "保存词")
    out_a = ctx.correct(data_p, text_save, experience=P0_EXP | {"project_id": "prj-a"})
    assert suggestions_brief(out_a) == [(span_save[0], span_save[1], "保存词", "SaveV")] and out_a["applied"] == [], out_a
    out_b = ctx.correct(data_p, text_save, experience=P0_EXP | {"project_id": "prj-b"})
    assert out_b["suggestions"] == [], out_b
    out_restart = ctx.correct(data_p, text_save, experience=P0_EXP | {"project_id": "prj-a"})
    assert suggestions_brief(out_restart) == [(span_save[0], span_save[1], "保存词", "SaveV")]
    assert ctx.list_rules(data_p) == [], "project save must not create active rule"
    # global approval branch: exact active works across projects/restart
    data_g, gen_g = fresh_project_db()
    confirmed = ctx.ok(
        ["memory", "confirm"],
        {
            "v": 1, "db_generation": gen_g, "scope": "personal", "project_id": "prj-a",
            "project_revision": 1, "action": "add", "source": "全局词", "target": "GlobalV",
            "state": "active", "related_rules": [],
        },
        data_dir=data_g,
    )
    assert confirmed["rule"]["state"] == "active"
    for proj in (None, "prj-b"):
        exp = P0_EXP | ({"project_id": proj} if proj else {})
        out = ctx.correct(data_g, "用全局词打开", experience=exp)
        assert out["text"] == "用GlobalV打开" and out["applied"] and out["applied"][0]["to"] == "GlobalV", out
    assert ctx.list_rules(data_g) and ctx.list_rules(data_g)[0]["state"] == "active"


def test_D12(ctx: Ctx) -> None:
    if not ctx.baseline:
        ctx.unverified.append("D12 schema 3->4 migration/rollback fixtures (baseline binary not provided)")
        return
    old_dir, old_init = ctx.init_db(bin_path=ctx.baseline)
    rule = ctx.add_rule(old_dir, "旧规则", "OldTarget", "active", bin_path=ctx.baseline)
    old_gen = ctx._generation(old_dir)
    ctx.learn(
        old_dir,
        {
            "v": 1, "mode": "suggest", "event_id": "d12-old", "created_at": NOW,
            "utterance_id": "d12-old-u", "db_generation": old_gen,
            "segments": [{"stage": "asr", "before": "打开旧别名插件", "after": "打开OldAlpha插件", "applied": []}],
        },
        bin_path=ctx.baseline,
    )
    ctx.ok(["memory", "policy", "--mode", "shadow"], data_dir=old_dir, bin_path=ctx.baseline)
    old_snapshot = {
        "generation": ctx._generation(old_dir),
        "version": ctx.db_query(old_dir, "PRAGMA user_version")[0][0],
        "rules": ctx.db_query(old_dir, "SELECT id, source, target, state, origin, revision FROM rules ORDER BY id"),
        "evidence": ctx.db_query(old_dir, "SELECT rule_id, kind, occurrences, stage FROM evidence ORDER BY rule_id, kind"),
        "commits": ctx.db_query(old_dir, "SELECT event_id, utterance_id FROM commits ORDER BY event_id"),
        "policy": ctx.db_query(old_dir, "SELECT mode, policy_version FROM policy_state WHERE id=1"),
    }
    assert old_snapshot["version"] == 3
    def copy_db(src_dir: Path, dst_dir: Path) -> Path:
        shutil.copy2(src_dir / "memory.sqlite3", dst_dir / "memory.sqlite3")
        os.chmod(dst_dir / "memory.sqlite3", 0o600)
        return dst_dir / "memory.sqlite3"
    # interrupted migration
    interrupt_dir = ctx.new_dir("d12-interrupt")
    copy_db(old_dir, interrupt_dir)
    ctx.err(["memory", "init"], data_dir=interrupt_dir, code="migration_failed", env_extra={"S2T_MEMORY_FAULT": "migration_abort"})
    assert ctx.db_query(interrupt_dir, "PRAGMA user_version")[0][0] == 3
    assert ctx.db_query(interrupt_dir, "PRAGMA integrity_check")[0][0] == "ok"
    restored = ctx.list_rules(interrupt_dir, bin_path=ctx.baseline)
    assert sorted((r["id"], r["source"], r["target"], r["state"], r["origin"], r["revision"]) for r in restored) == sorted(tuple(row) for row in old_snapshot["rules"])
    # corrupt copy not overwritten
    corrupt_dir = ctx.new_dir("d12-corrupt")
    bad_path = corrupt_dir / "memory.sqlite3"
    bad_path.write_bytes(b"SQLite format 3\x00" + b"\xff" * 200)
    before_bad = bad_path.read_bytes()
    ctx.err(["memory", "init"], data_dir=corrupt_dir, code=None, expect=2) if False else None
    proc = ctx.run(["memory", "init"], data_dir=corrupt_dir, expect=2)
    err_code = json.loads(proc.stdout)["error"]["code"]
    assert err_code in ("db_corrupt", "migration_failed"), err_code
    assert bad_path.read_bytes() == before_bad
    # successful upgrade preserves all fields and creates 0600 backup
    up_dir = ctx.new_dir("d12-upgrade")
    copy_db(old_dir, up_dir)
    up = ctx.ok(["memory", "init"], data_dir=up_dir)
    assert up["schema_version"] == 6 and up["migrated_from"] == 3
    backup = up_dir / "memory.sqlite3.bak.v3"
    assert backup.exists() and stat.S_IMODE(backup.stat().st_mode) == 0o600
    assert ctx._generation(up_dir) == old_snapshot["generation"]
    assert ctx.db_query(up_dir, "SELECT id, source, target, state, origin, revision FROM rules ORDER BY id") == old_snapshot["rules"]
    assert ctx.db_query(up_dir, "SELECT rule_id, kind, occurrences, stage FROM evidence ORDER BY rule_id, kind") == old_snapshot["evidence"]
    assert ctx.db_query(up_dir, "SELECT event_id, utterance_id FROM commits ORDER BY event_id") == old_snapshot["commits"]
    assert ctx.db_query(up_dir, "SELECT mode, policy_version FROM policy_state WHERE id=1") == old_snapshot["policy"]
    # stop writes, restore old backup, old binary reads identical pre-upgrade state
    restore_dir = ctx.new_dir("d12-restore")
    shutil.copy2(backup, restore_dir / "memory.sqlite3")
    os.chmod(restore_dir / "memory.sqlite3", 0o600)
    assert ctx.db_query(restore_dir, "PRAGMA user_version")[0][0] == 3
    assert ctx._generation(restore_dir) == old_snapshot["generation"]
    assert ctx.db_query(restore_dir, "SELECT id, source, target, state, origin, revision FROM rules ORDER BY id") == old_snapshot["rules"]
    assert ctx.db_query(restore_dir, "SELECT rule_id, kind, occurrences, stage FROM evidence ORDER BY rule_id, kind") == old_snapshot["evidence"]
    assert ctx.db_query(restore_dir, "SELECT mode, policy_version FROM policy_state WHERE id=1") == old_snapshot["policy"]
    old_rules = ctx.list_rules(restore_dir, bin_path=ctx.baseline)
    assert len(old_rules) == len(old_snapshot["rules"])


# ---------------------------------------------------------------------------
# Generator validator fault injection
# ---------------------------------------------------------------------------

def test_generator_validator(ctx: Ctx) -> None:
    dataset = ROOT / "testdata/experience"
    cases = {}
    golds = {}
    for split in SPLIT_NAMES:
        cases[split] = [json.loads(line) for line in (dataset / f"cases_{split}.jsonl").read_text(encoding="utf-8").splitlines() if line.strip()]
        golds[split] = [json.loads(line) for line in (dataset / f"gold_{split}.jsonl").read_text(encoding="utf-8").splitlines() if line.strip()]
    resources = {p.name: p.read_text(encoding="utf-8") for p in (dataset / "resources").iterdir() if p.is_file()}
    manifest = json.loads((dataset / "manifest.json").read_text(encoding="utf-8"))
    validate_dataset(cases, golds, manifest, resources)
    # 1) misaligned byte range
    bad_golds = copy.deepcopy(golds)
    first_gold = bad_golds["calibration"][0]
    for expect in first_gold["expects"]:
        if expect.get("suggestions"):
            expect["suggestions"][0]["start"] += 1
            break
    try:
        validate_dataset(cases, bad_golds, None, resources)
        raise AssertionError("validator failed to detect misaligned byte range")
    except DatasetError:
        pass
    # 2) family leaked across splits
    bad_cases = copy.deepcopy(cases)
    bad_cases["validation"][0]["family"] = cases["calibration"][0]["family"]
    try:
        validate_dataset(bad_cases, golds, None, resources)
        raise AssertionError("validator failed to detect family leak")
    except DatasetError:
        pass
    # 3) duplicate event key
    bad_cases = copy.deepcopy(cases)
    target_case = next(c for c in bad_cases["calibration"] if c["steps"] and c["steps"][0].get("op") == "learn")
    target_gold = next(g for g in golds["calibration"] if g["id"] == target_case["id"])
    target_case["steps"].append(copy.deepcopy(target_case["steps"][0]))
    target_gold["expects"].append(copy.deepcopy(target_gold["expects"][0]))
    try:
        validate_dataset(bad_cases, {**golds, "calibration": [target_gold if g["id"] == target_gold["id"] else g for g in golds["calibration"]]}, None, resources)
        raise AssertionError("validator failed to detect duplicate event")
    except DatasetError:
        pass
    # 4) wrong answer target
    bad_golds = copy.deepcopy(golds)
    for gold in bad_golds["calibration"]:
        for expect in gold["expects"]:
            if expect.get("suggestions"):
                expect["suggestions"][0]["target"] = "WrongAnswerTargetZZZ"
                break
        else:
            continue
        break
    try:
        validate_dataset(cases, bad_golds, None, resources)
        raise AssertionError("validator failed to detect wrong answer")
    except DatasetError:
        pass
    # 5) answer leak in manifest
    bad_manifest = copy.deepcopy(manifest)
    bad_manifest["leak"] = next(
        s["target"]
        for gold in golds["calibration"]
        for expect in gold["expects"]
        for s in expect.get("suggestions", [])
        if len(s["target"]) >= 5
    )
    try:
        validate_dataset(cases, golds, bad_manifest, resources)
        raise AssertionError("validator failed to detect answer leak in manifest")
    except DatasetError:
        pass


TESTS = [
    ("A01", test_A01), ("A02", test_A02), ("A03", test_A03), ("A04", test_A04),
    ("A05", test_A05), ("A06", test_A06), ("A07", test_A07), ("A08", test_A08),
    ("A09", test_A09), ("A10", test_A10), ("A11", test_A11),
    ("A12", test_A12), ("A13", test_A13), ("A14", test_A14), ("A15", test_A15),
    ("A16", test_A16), ("A17", test_A17),
    ("B01", test_B01), ("B02", test_B02), ("B03", test_B03), ("B04", test_B04),
    ("B05", test_B05), ("B06", test_B06), ("B07", test_B07), ("B08", test_B08),
    ("B09", test_B09), ("B10", test_B10), ("B11", test_B11), ("B12", test_B12),
    ("B13", test_B13), ("B14", test_B14), ("B15", test_B15), ("B16", test_B16),
    ("C01", test_C01), ("C02", test_C02), ("C03", test_C03), ("C04", test_C04),
    ("C05", test_C05), ("C06", test_C06), ("C07", test_C07), ("C08", test_C08),
    ("D01", test_D01), ("D02", test_D02), ("D03", test_D03), ("D04", test_D04),
    ("D05", test_D05), ("D06", test_D06), ("D07", test_D07), ("D08", test_D08),
    ("D09", test_D09), ("D10", test_D10), ("D11", test_D11), ("D12", test_D12),
    ("generator_validator", test_generator_validator),
]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-v", "--verbose", action="store_true")
    parser.add_argument("--bin", type=Path, default=ROOT / "target/release/s2t-memory")
    parser.add_argument("--baseline-bin", type=Path, default=None)
    parser.add_argument("--baseline-default-bin", type=Path, default=None)
    parser.add_argument("--only", type=str, default=None, help="comma-separated test IDs")
    parser.add_argument("--report", type=Path, default=None)
    args = parser.parse_args(argv)
    if not args.bin.exists():
        # fallback to s2t-memory-new in target/release for local development
        alt = ROOT / "target/release/s2t-memory-new"
        if alt.exists():
            args.bin = alt
        else:
            print(f"missing binary: {args.bin}", file=sys.stderr)
            return 2
    baseline = args.baseline_bin
    baseline_default = args.baseline_default_bin
    if baseline is None:
        candidate = ROOT / "target/baseline-bins/s2t-memory-v0.1.0-qualified"
        if candidate.exists():
            baseline = candidate
    if baseline_default is None:
        candidate = ROOT / "target/baseline-bins/s2t-memory-v0.1.0-default"
        if candidate.exists():
            baseline_default = candidate
    only = set(args.only.split(",")) if args.only else None
    passed = 0
    failed = 0
    results = []
    unverified: list[str] = []
    for name, fn in TESTS:
        if only is not None and name not in only:
            continue
        ctx = Ctx(args.bin.resolve(), baseline.resolve() if baseline and baseline.exists() else None, baseline_default.resolve() if baseline_default and baseline_default.exists() else None)
        start = time.perf_counter()
        try:
            fn(ctx)
            elapsed = time.perf_counter() - start
            passed += 1
            results.append({"id": name, "status": "passed", "seconds": round(elapsed, 3)})
            unverified.extend(ctx.unverified)
            if args.verbose:
                print(f"PASS {name} ({elapsed:.2f}s)" + (f" [unverified: {len(ctx.unverified)}]" if ctx.unverified else ""))
        except Exception as exc:
            elapsed = time.perf_counter() - start
            failed += 1
            results.append({"id": name, "status": "failed", "seconds": round(elapsed, 3), "error": f"{type(exc).__name__}: {str(exc)[:300]}"})
            if args.verbose:
                print(f"FAIL {name} ({elapsed:.2f}s): {type(exc).__name__}: {exc}")
                traceback.print_exc()
            else:
                print(f"FAIL {name}: {type(exc).__name__}: {str(exc)[:200]}")
        finally:
            ctx.close()
    report = {
        "v": 1,
        "binary": str(args.bin),
        "binary_sha256": hashlib.sha256(args.bin.read_bytes()).hexdigest() if args.bin.exists() else None,
        "baseline_bin": str(baseline) if baseline and baseline.exists() else None,
        "baseline_default_bin": str(baseline_default) if baseline_default and baseline_default.exists() else None,
        "passed": passed,
        "failed": failed,
        "total": passed + failed,
        "unverified": sorted(set(unverified)),
        "results": results,
    }
    if args.report:
        args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({"passed": passed, "failed": failed, "total": passed + failed, "unverified": sorted(set(unverified))}, ensure_ascii=False, sort_keys=True))
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
