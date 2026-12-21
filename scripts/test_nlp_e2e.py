#!/usr/bin/env python3
"""Isolated end-to-end verification for enhanced modes, skills and fallback.

Uses only temporary HOME/data directories and synthetic mock sentences. It never
touches the platform default data directory and never emits private text.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / "s2t-memory"
RESOURCE = ROOT / "crates" / "memory-cli" / "resources" / "lexicon.json"
NOW = "2026-12-20T02:01:00Z"


def run(cmd: list[str], env: dict[str, str], stdin: str | None = None, expect: int = 0):
    proc = subprocess.run(
        cmd, input=stdin, text=True, capture_output=True, env=env, timeout=30
    )
    if proc.returncode != expect:
        raise AssertionError(
            f"command {cmd} exited {proc.returncode}, expected {expect}: {proc.stdout} {proc.stderr}"
        )
    return proc


def ok_json(cmd: list[str], env: dict[str, str], stdin: str | None = None) -> dict:
    proc = run(cmd, env, stdin)
    return json.loads(proc.stdout)


def error_code(cmd: list[str], env: dict[str, str], stdin: str | None = None) -> str:
    proc = run(cmd, env, stdin, expect=2)
    return json.loads(proc.stdout)["error"]["code"]


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def mode(path: Path) -> int:
    return stat.S_IMODE(path.stat().st_mode)


def main() -> int:
    if not (BIN.exists() and RESOURCE.exists()):
        print("build the release binary first", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory(prefix="s2t-nlp-e2e-") as temp:
        temp = Path(temp)
        home = temp / "home"
        data = temp / "data"
        home.mkdir()
        data.mkdir()
        env = dict(os.environ)
        env["HOME"] = str(home)
        env["S2T_MEMORY_NOW"] = NOW
        env["S2T_MEMORY_GENERATION"] = "g-nlp-e2e"
        env.pop("S2T_MEMORY_DATA_DIR", None)
        env.pop("S2T_MEMORY_RESOURCES_DIR", None)

        # 1) setup/help and skill copy into isolated HOME.
        cli = [str(BIN)]
        setup = ok_json([*cli, "setup"], env)
        assert setup["v"] == 1
        assert setup["setup"]["binary"]["schema_version"] == 5
        assert setup["setup"]["enhancement"]["default_mode"] == "suggest"
        assert setup["setup"]["enhancement"]["modes"] == ["off", "suggest", "protect"]
        help_text = run([str(BIN), "--help"], env).stdout
        assert "mode off|suggest|protect" in help_text
        assert "separate binary" not in help_text
        for skill in ("s2t-memory-analyze", "s2t-memory-setup", "s2t-memory-dictionary"):
            for target in (home / ".agents" / "skills", home / ".claude" / "skills"):
                target.mkdir(parents=True, exist_ok=True)
                shutil.copytree(ROOT / ".agents" / "skills" / skill, target / skill)
                assert (target / skill / "SKILL.md").is_file()
                assert (target / skill / "evals" / "cases.json").is_file()

        # 2) init -> permission and rollback-safe state.
        init = ok_json([*cli, "--data-dir", str(data), "memory", "init"], env)
        generation = init["db_generation"]
        assert init["schema_version"] == 5 and init["protocol_version"] == 1
        assert mode(data) == 0o700 and mode(data / "memory.sqlite3") == 0o600
        added = ok_json(
            [
                *cli,
                "--data-dir",
                str(data),
                "memory",
                "add",
                "--source",
                "牛维姆",
                "--target",
                "Neovim",
            ],
            env,
        )
        rule_id = added["rule"]["id"]

        # 3) read-only suggestion leaves database bytes and generation unchanged.
        db_before = sha256(data / "memory.sqlite3")
        suggest_req = json.dumps(
            {"v": 1, "mode": "suggest", "text": "配置扭维姆时先检查插件列表"},
            ensure_ascii=False,
        )
        suggest = ok_json(
            [*cli, "--data-dir", str(data), "correct"], env, suggest_req
        )
        assert suggest["v"] == 1
        assert suggest["text"] == "配置扭维姆时先检查插件列表"
        assert suggest["applied"] == []
        assert suggest["enhancement"] == "available"
        assert suggest["suggestions"][0]["target"] == "Neovim"
        assert sha256(data / "memory.sqlite3") == db_before, "suggest changed database bytes"

        # 4) analyze skill workflow is read-only through stats/explain.
        stats_before = ok_json([*cli, "--data-dir", str(data), "stats"], env)
        explain = ok_json(
            [*cli, "--data-dir", str(data), "explain", "--source", "牛维姆"], env
        )
        stats_after = ok_json([*cli, "--data-dir", str(data), "stats"], env)
        assert stats_before == stats_after
        assert explain["v"] == 1 and "status" in explain
        assert sha256(data / "memory.sqlite3") == db_before

        # 5) sensitive actions require confirmation and write nothing.
        cmd_before = sha256(data / "memory.sqlite3")
        assert (
            error_code([*cli, "--data-dir", str(data), "memory", "delete", rule_id], env)
            == "confirmation_required"
        )
        assert (
            error_code([*cli, "--data-dir", str(data), "memory", "clear"], env)
            == "confirmation_required"
        )
        assert sha256(data / "memory.sqlite3") == cmd_before

        # 6) export privacy: JSON has no IDs/evidence; hotwords is 0600.
        export_path = temp / "export.json"
        hot_path = temp / "hotwords.txt"
        ok_json(
            [*cli, "--data-dir", str(data), "memory", "export", "--output", str(export_path)],
            env,
        )
        export = json.loads(export_path.read_text())
        assert "id" not in json.dumps(export)
        assert "evidence" not in json.dumps(export)
        assert mode(export_path) == 0o600
        ok_json(
            [
                *cli,
                "--data-dir",
                str(data),
                "memory",
                "export-hotwords",
                "--output",
                str(hot_path),
            ],
            env,
        )
        assert hot_path.read_text() == "Neovim\n" and mode(hot_path) == 0o600

        # 7) exact behavior and state survive mode off/toggle; no migration.
        state_before = ok_json([*cli, "--data-dir", str(data), "memory", "list"], env)
        exact = ok_json(
            [*cli, "--data-dir", str(data), "correct"],
            env,
            json.dumps({"v": 1, "mode": "off", "text": "用牛维姆打开"}, ensure_ascii=False),
        )
        assert exact["text"] == "用Neovim打开"
        assert exact["applied"][0]["rule_id"] == rule_id
        assert exact["suggestions"] == []
        state_after = ok_json([*cli, "--data-dir", str(data), "memory", "list"], env)
        assert state_before == state_after
        assert ok_json([*cli, "--data-dir", str(data), "memory", "init"], env)[
            "db_generation"
        ] == generation

        # 8) unknown protocol rejection and explicit missing-resource fallback.
        bad_v = error_code(
            [*cli, "--data-dir", str(data), "correct"],
            env,
            json.dumps({"v": 2, "mode": "off", "text": "x"}),
        )
        assert bad_v == "version_mismatch"
        missing = temp / "missing-resources"
        fallback = ok_json(
            [
                *cli,
                "--resources-dir",
                str(missing),
                "--data-dir",
                str(data),
                "correct",
            ],
            env,
            suggest_req,
        )
        assert fallback["enhancement"] == "unavailable"
        assert fallback["text"] == "配置扭维姆时先检查插件列表"
        assert fallback["suggestions"] == []

        print(
            json.dumps(
                {
                    "ok": True,
                    "checks": [
                        "setup_and_help_single_cli",
                        "isolated_skill_copy",
                        "permissions_0700_0600",
                        "suggest_read_only_database_bytes_unchanged",
                        "analyze_stats_explain_read_only",
                        "confirmation_required_no_writes",
                        "export_privacy_and_hotwords_0600",
                        "mode_off_exact_and_shared_schema_generation_rules",
                        "unknown_protocol_version_mismatch",
                        "resource_override_missing_exact_fallback",
                    ],
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
