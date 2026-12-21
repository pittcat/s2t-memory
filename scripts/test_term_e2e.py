#!/usr/bin/env python3
"""End-to-end acceptance test for optional term-suggestion enhancements (U8).

Uses only isolated temporary HOME/data directories and synthetic mock text.
Requires a qualified release binary (default build or --features unicode,pinyin,spelling)
and a baseline release binary (--no-default-features) for rollback checks.
"""
from __future__ import annotations

import argparse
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
NOW = "2026-12-20T02:01:00Z"
GEN = "g-term-e2e"
QUALIFIED_OPTIONS = ["unicode", "pinyin", "spelling"]


class E2E:
    def __init__(self, bin_path: Path, baseline_bin: Path, home: Path, data: Path):
        self.bin = bin_path
        self.baseline_bin = baseline_bin
        self.home = home
        self.data = data
        self.checks: list[str] = []
        env = dict(os.environ)
        env["HOME"] = str(home)
        env["S2T_MEMORY_NOW"] = NOW
        env["S2T_MEMORY_GENERATION"] = GEN
        env.pop("S2T_MEMORY_DATA_DIR", None)
        env.pop("S2T_MEMORY_RESOURCES_DIR", None)
        self.env = env

    def run(
        self,
        cmd: list[str],
        stdin: str | None = None,
        expect: int = 0,
    ) -> subprocess.CompletedProcess[str]:
        proc = subprocess.run(
            cmd,
            input=stdin,
            text=True,
            capture_output=True,
            env=self.env,
            timeout=30,
        )
        if proc.returncode != expect:
            raise AssertionError(
                f"command {cmd} exited {proc.returncode}, expected {expect}: "
                f"stdout={proc.stdout!r} stderr={proc.stderr!r}"
            )
        return proc

    def ok_json(self, cmd: list[str], stdin: str | None = None) -> dict:
        proc = self.run(cmd, stdin)
        return json.loads(proc.stdout)

    def err_code(self, cmd: list[str], stdin: str | None = None) -> str:
        proc = self.run(cmd, stdin, expect=2)
        return json.loads(proc.stdout)["error"]["code"]

    def cli(self, *args: str, bin_path: Path | None = None) -> list[str]:
        return [str(bin_path or self.bin), "--data-dir", str(self.data), *args]

    def request(self, mode: str, text: str, observe: bool = False) -> str:
        return json.dumps(
            {"v": 1, "mode": mode, "text": text, "observe": observe},
            ensure_ascii=False,
        )

    def correct(self, text: str, mode: str = "suggest", enhance: str | None = None,
                observe: bool = False, resources: Path | None = None,
                data_dir: Path | None = None, bin_path: Path | None = None) -> tuple[dict, subprocess.CompletedProcess[str]]:
        cmd = list(self.cli("correct", bin_path=bin_path))
        if data_dir is not None:
            cmd[2] = str(data_dir)
        if resources is not None:
            cmd[1:1] = ["--resources-dir", str(resources)]
        if enhance is not None:
            cmd += ["--enhance", enhance]
        proc = self.run(cmd, self.request(mode, text, observe))
        return json.loads(proc.stdout), proc

    def db_path(self) -> Path:
        return self.data / "memory.sqlite3"

    def db_state(self) -> tuple[str, list[tuple]]:
        digest = hashlib.sha256(self.db_path().read_bytes()).hexdigest()
        conn = sqlite3.connect(f"file:{self.db_path()}?mode=ro", uri=True)
        try:
            rows = []
            for table in ["rules", "evidence", "commits"]:
                count = conn.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
                rows.append((table, count))
            generation = conn.execute(
                "SELECT value FROM meta WHERE key='db_generation'"
            ).fetchone()[0]
            rows.append(("generation", generation))
            rule_rows = conn.execute(
                "SELECT id, state, source, target, revision FROM rules ORDER BY id"
            ).fetchall()
            rows.append(("rule_rows", tuple(rule_rows)))
            return digest, rows
        finally:
            conn.close()


def mode_of(path: Path) -> int:
    return stat.S_IMODE(path.stat().st_mode)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=ROOT / "target/release/s2t-memory")
    parser.add_argument(
        "--baseline-bin",
        type=Path,
        default=ROOT / "target/release/s2t-memory-baseline",
    )
    args = parser.parse_args(argv)
    if not args.bin.exists() or not args.baseline_bin.exists():
        print(
            "build qualified and baseline release binaries first (see docs/operations.md)",
            file=sys.stderr,
        )
        return 2
    with tempfile.TemporaryDirectory(prefix="s2t-term-e2e-") as temp_dir:
        temp = Path(temp_dir)
        home = temp / "home"
        home.mkdir()
        data = temp / "data"
        ctx = E2E(args.bin, args.baseline_bin, home, data)

        # 1) Setup/help discoverability and compiled capabilities.
        version = ctx.run([str(args.bin), "--version"]).stdout.strip()
        assert "(protocol 1, schema 5)" in version
        setup_output = ctx.run([str(args.bin), "setup"])
        setup = json.loads(setup_output.stdout)
        options = setup["setup"]["enhancement"]["enhance_options"]
        assert options == QUALIFIED_OPTIONS, options
        assert setup["setup"]["enhancement"]["qualified_options"] == QUALIFIED_OPTIONS
        assert setup["setup"]["enhancement"]["experimental_options"] == ["index"]
        help_text = ctx.run([str(args.bin), "--help"]).stdout
        assert "correct --enhance" in help_text
        assert "compiled: unicode,pinyin,spelling" in help_text
        assert "compiled: none" in ctx.run([str(args.baseline_bin), "--help"]).stdout
        base_setup = json.loads(ctx.run([str(args.baseline_bin), "setup"]).stdout)
        assert base_setup["setup"]["enhancement"]["enhance_options"] == []
        assert not any(home.iterdir()), "setup/help created files under isolated HOME"
        ctx.checks.append("setup_help_compiled_options")

        # 2) Isolated skill install and documentation checks.
        for skill in ("s2t-memory-analyze", "s2t-memory-setup", "s2t-memory-dictionary"):
            source = ROOT / ".agents" / "skills" / skill
            for target in (home / ".agents" / "skills", home / ".claude" / "skills"):
                target.mkdir(parents=True, exist_ok=True)
                shutil.copytree(source, target / skill)
                assert (target / skill / "SKILL.md").is_file()
                evals = json.loads(
                    (target / skill / "evals" / "cases.json").read_text(encoding="utf-8")
                )
                assert evals["version"] == 1 and evals["cases"]
        setup_skill = (home / ".agents" / "skills" / "s2t-memory-setup" / "SKILL.md").read_text()
        analyze_skill = (home / ".agents" / "skills" / "s2t-memory-analyze" / "SKILL.md").read_text()
        assert "--enhance" in setup_skill and "unicode,pinyin,spelling" in setup_skill
        assert "bad_arguments" in setup_skill and "Never copy real transcripts" in setup_skill
        assert "--enhance" in analyze_skill and (
            "never\n   auto-confirm" in analyze_skill
            or "never auto-confirm" in analyze_skill
        )
        ctx.checks.append("skills_synced_in_isolated_home")

        # 3) Init, permissions, and synthetic rules.
        init = ctx.ok_json(ctx.cli("memory", "init"))
        generation = init["db_generation"]
        assert init["schema_version"] == 5 and init["protocol_version"] == 1
        assert mode_of(data) == 0o700 and mode_of(ctx.db_path()) == 0o600
        for source, target in [
            ("牛维姆", "Neovim"),
            ("内维姆", "Neovim"),
            ("蓝图", "BlueMap"),
            ("科德X", "CodeX"),
        ]:
            ctx.ok_json(ctx.cli("memory", "add", "--source", source, "--target", target))
        ctx.checks.append("init_permissions_and_rules")

        # 4) Per-enhancement E2E behavior on mock data.
        unicode_out, _ = ctx.correct("使用ＣｏｄｅＸ", enhance="unicode")
        assert unicode_out["text"] == "使用ＣｏｄｅＸ"
        assert unicode_out["applied"] == []
        suggestion = unicode_out["suggestions"][0]
        assert suggestion["source"] == "ＣｏｄｅＸ"
        assert suggestion["target"] == "CodeX"
        assert [suggestion["start"], suggestion["end"]] == [6, 21]
        assert "unicode_width_fold_equivalent" in suggestion["reasons"]
        assert all("配" not in reason and "置" not in reason for reason in suggestion["reasons"])
        baseline_unicode, _ = ctx.correct("使用ＣｏｄｅＸ")
        assert baseline_unicode["suggestions"] == []

        pinyin_out, _ = ctx.correct("配置 BlueMap 时检查兰途", enhance="pinyin")
        assert pinyin_out["suggestions"][0]["source"] == "兰途"
        assert pinyin_out["suggestions"][0]["target"] == "BlueMap"
        assert "pinyin_homophone" in pinyin_out["suggestions"][0]["reasons"]
        isolated, _ = ctx.correct("兰途", enhance="pinyin")
        assert isolated["suggestions"] == []
        baseline_pinyin, _ = ctx.correct("配置 BlueMap 时检查兰途")
        assert baseline_pinyin["suggestions"] == []

        spelling_out, _ = ctx.correct("配置Neovmi时检查插件", enhance="spelling")
        assert spelling_out["suggestions"][0]["source"] == "Neovmi"
        assert spelling_out["suggestions"][0]["target"] == "Neovim"
        assert "spelling_levenshtein_2" in spelling_out["suggestions"][0]["reasons"]
        baseline_spelling, _ = ctx.correct("配置Neovmi时检查插件")
        assert baseline_spelling["suggestions"] == []

        # AE3 length-changing preceding exact rule: suggestion slices original text.
        mixed_text = "用牛维姆打开，配置Neovmi时检查插件"
        mixed, _ = ctx.correct(mixed_text, enhance="spelling")
        assert len(mixed["applied"]) == 1
        original_bytes = mixed_text.encode("utf-8")
        output_bytes = mixed["text"].encode("utf-8")
        assert len(output_bytes) < len(original_bytes)
        suggestion = mixed["suggestions"][0]
        start, end = suggestion["start"], suggestion["end"]
        assert original_bytes[start:end].decode("utf-8") == suggestion["source"] == "Neovmi"
        assert output_bytes.find(b"Neovmi") != start
        assert output_bytes[start:end] != b"Neovmi"

        combined, _ = ctx.correct(
            "使用ＣｏｄｅＸ",
            enhance="unicode,pinyin,spelling,unicode",
        )
        assert combined["suggestions"][0]["target"] == "CodeX"
        empty_out, _ = ctx.correct("配置扭维姆时先检查插件列表", enhance="")
        baseline_out, _ = ctx.correct("配置扭维姆时先检查插件列表")
        assert empty_out == baseline_out
        assert empty_out["suggestions"], "baseline distance-1 suggestion should remain"
        ctx.checks.append("unicode_pinyin_spelling_behavior")

        # 5) Mode precedence, observe, resources and degraded failures.
        off_out, _ = ctx.correct(
            "用牛维姆打开", mode="off", enhance="unicode,pinyin,spelling"
        )
        assert off_out["text"] == "用Neovim打开"
        assert len(off_out["applied"]) == 1 and off_out["suggestions"] == []
        assert off_out["enhancement"] == "off"
        protect_out, _ = ctx.correct(
            "用牛维姆打开", mode="protect", enhance="unicode,pinyin,spelling"
        )
        assert protect_out["text"] == "用Neovim打开"
        assert protect_out["suggestions"] == []
        observe_out, _ = ctx.correct(
            "使用ＣｏｄｅＸ", enhance="unicode,pinyin,spelling", observe=True
        )
        assert observe_out["text"] == "使用ＣｏｄｅＸ"
        assert observe_out["applied"] == []
        assert observe_out["suggestions"]

        missing_resources = temp / "missing-resources"
        fallback, _ = ctx.correct(
            "用牛维姆打开",
            enhance="unicode,pinyin,spelling",
            resources=missing_resources,
        )
        assert fallback["enhancement"] == "unavailable"
        assert fallback["text"] == "用Neovim打开"
        assert fallback["suggestions"] == []

        bad_body = "配置蓝途时检查独特私有端到端测试句子"
        missing_data = temp / "missing-data"
        missing_out, missing_proc = ctx.correct(
            bad_body,
            enhance="unicode,pinyin,spelling",
            data_dir=missing_data,
        )
        assert missing_out["not_ready"] is True
        assert missing_out["text"] == bad_body
        assert missing_out["applied"] == [] and missing_out["suggestions"] == []
        assert "独特私有端到端测试句子" not in missing_proc.stderr
        assert "not_ready" in missing_proc.stderr
        assert not missing_data.exists()

        corrupt_dir = temp / "corrupt"
        corrupt_dir.mkdir()
        corrupt_file = corrupt_dir / "memory.sqlite3"
        corrupt_file.write_bytes(b"not a sqlite database")
        corrupt_before = corrupt_file.read_bytes()
        corrupt_out, corrupt_proc = ctx.correct(
            bad_body, enhance="unicode", data_dir=corrupt_dir
        )
        assert corrupt_out["not_ready"] is True and corrupt_out["text"] == bad_body
        assert "独特私有端到端测试句子" not in corrupt_proc.stderr
        assert corrupt_file.read_bytes() == corrupt_before

        future_dir = temp / "future"
        future_init = ctx.ok_json(
            [str(args.bin), "--data-dir", str(future_dir), "memory", "init"]
        )
        assert future_init["schema_version"] == 5
        conn = sqlite3.connect(future_dir / "memory.sqlite3")
        conn.execute("PRAGMA user_version = 99")
        conn.commit()
        conn.close()
        future_out, future_proc = ctx.correct(
            bad_body, enhance="unicode", data_dir=future_dir
        )
        assert future_out["not_ready"] is True and future_out["text"] == bad_body
        assert "schema_too_new" in future_proc.stderr
        assert "独特私有端到端测试句子" not in future_proc.stderr
        ctx.checks.append("mode_matrix_and_degraded_fail_open")

        # 6) Unknown/uncompiled options are argument errors with no side effects.
        for option in ("index", "bogus"):
            proc = ctx.run(
                [
                    str(args.bin),
                    "--data-dir",
                    str(missing_data),
                    "correct",
                    "--enhance",
                    option,
                ],
                ctx.request("suggest", "x"),
                expect=2,
            )
            assert json.loads(proc.stdout)["error"]["code"] == "bad_arguments"
            assert not missing_data.exists()
        if (home / "Library").exists():
            assert not any((home / "Library").glob("**/s2t-memory*"))
        ctx.checks.append("unknown_uncompiled_arguments_no_side_effects")

        # 7) Read-only guarantee across enhanced calls and analyze skill workflow.
        db_before = ctx.db_state()
        stats_before = ctx.ok_json(ctx.cli("stats"))
        for text, enhance in [
            ("使用ＣｏｄｅＸ", "unicode"),
            ("配置 BlueMap 时检查兰途", "pinyin"),
            ("配置Neovmi时检查插件", "spelling"),
            ("配置扭维姆时先检查插件列表", "unicode,pinyin,spelling"),
        ]:
            ctx.correct(text, enhance=enhance)
            ctx.correct(text, enhance=None)
        ctx.correct("用牛维姆打开", mode="off", enhance="unicode,pinyin,spelling")
        assert ctx.db_state() == db_before, "read-only suggestion requests changed database"
        stats_after = ctx.ok_json(ctx.cli("stats"))
        assert stats_after == stats_before
        explain = ctx.ok_json(ctx.cli("explain", "--source", "牛维姆"))
        assert explain["v"] == 1 and "status" in explain
        assert ctx.db_state() == db_before
        # analyze is stateless and must not create a missing data dir.
        analyze_dir = temp / "analyze-never-created"
        analyze = ctx.ok_json(
            [str(args.bin), "--data-dir", str(analyze_dir), "analyze"],
            json.dumps({"v": 1, "mode": "off", "before": "a", "after": "a", "applied": []}),
        )
        assert analyze["v"] == 1 and not analyze_dir.exists()
        ctx.checks.append("readonly_suggestions_and_analyze")

        # 8) Confirmation transactions and sensitive-action confirmation gates.
        pending = ctx.ok_json(
            ctx.cli(
                "memory", "add", "--source", "原始源", "--target", "Neovim", "--state", "pending"
            )
        )
        pending_id = pending["rule"]["id"]
        confirm_state = ctx.db_state()
        confirm_error = ctx.run(
            ctx.cli("memory", "confirm"),
            json.dumps(
                {
                    "v": 1,
                    "db_generation": "wrong",
                    "action": "add",
                    "source": "新源",
                    "target": "NewTarget",
                    "state": "active",
                }
            ),
            expect=2,
        )
        assert json.loads(confirm_error.stdout)["error"]["code"] == "stale_generation"
        stale_related = ctx.run(
            ctx.cli("memory", "confirm"),
            json.dumps(
                {
                    "v": 1,
                    "db_generation": generation,
                    "action": "add",
                    "source": "新源",
                    "target": "NewTarget",
                    "state": "active",
                    "related_rules": [{"id": pending_id, "revision": 99}],
                }
            ),
            expect=2,
        )
        assert json.loads(stale_related.stdout)["error"]["code"] == "stale_suggestion"
        conflict = ctx.run(
            ctx.cli("memory", "confirm"),
            json.dumps(
                {
                    "v": 1,
                    "db_generation": generation,
                    "action": "add",
                    "source": "牛维姆",
                    "target": "DifferentTarget",
                    "state": "active",
                }
            ),
            expect=2,
        )
        assert json.loads(conflict.stdout)["error"]["code"] == "conflict"
        assert ctx.db_state() == confirm_state, "failed confirmations wrote state"
        confirmed = ctx.ok_json(
            ctx.cli("memory", "confirm"),
            json.dumps(
                {
                    "v": 1,
                    "db_generation": generation,
                    "action": "approve",
                    "rule_id": pending_id,
                    "expected_revision": 1,
                    "expected_source": "原始源",
                    "expected_target": "Neovim",
                }
            ),
        )
        assert confirmed["rule"]["state"] == "active"

        # Sensitive delete/clear still require --yes and write nothing without it.
        before_sensitive = ctx.db_state()
        assert ctx.err_code(ctx.cli("memory", "delete", pending_id)) == "confirmation_required"
        assert ctx.err_code(ctx.cli("memory", "clear")) == "confirmation_required"
        assert ctx.db_state() == before_sensitive
        ctx.checks.append("confirm_transactions_and_confirmation_gates")

        # 9) Export privacy and permissions.
        export_path = temp / "export.json"
        hot_path = temp / "hotwords.txt"
        ctx.ok_json(ctx.cli("memory", "export", "--output", str(export_path)))
        export_text = export_path.read_text(encoding="utf-8")
        assert '"id"' not in export_text
        assert '"evidence"' not in export_text
        assert mode_of(export_path) == 0o600
        ctx.ok_json(ctx.cli("memory", "export-hotwords", "--output", str(hot_path)))
        assert mode_of(hot_path) == 0o600
        lines = hot_path.read_text(encoding="utf-8").splitlines()
        assert lines and all(line in {"Neovim", "BlueMap", "CodeX", "NewTarget", "DifferentTarget"} for line in lines)
        ctx.checks.append("export_privacy_permissions")

        # 10) Generator determinism.
        gen = ctx.run(["python3", str(ROOT / "scripts" / "generate_term_cases.py"), "--check"])
        assert json.loads(gen.stdout)["ok"] is True
        ctx.checks.append("fixture_generator_deterministic")

        # 11) Rollback to the baseline binary keeps rules, generation and exact output.
        rollback_state = ctx.db_state()
        baseline_version = ctx.run([str(args.baseline_bin), "--version"]).stdout.strip()
        assert "(protocol 1, schema 5)" in baseline_version
        assert (
            ctx.err_code(
                [str(args.baseline_bin), "--data-dir", str(data), "correct", "--enhance", "unicode"],
                ctx.request("suggest", "x"),
            )
            == "bad_arguments"
        )
        qualified_no_enhance, _ = ctx.correct("用牛维姆打开，配置扭维姆时检查插件")
        baseline_suggest, _ = ctx.correct(
            "用牛维姆打开，配置扭维姆时检查插件", bin_path=args.baseline_bin
        )
        assert qualified_no_enhance == baseline_suggest
        baseline_list = ctx.ok_json(
            [str(args.baseline_bin), "--data-dir", str(data), "memory", "list"]
        )
        qualified_list = ctx.ok_json(ctx.cli("memory", "list"))
        assert baseline_list == qualified_list
        assert ctx.db_state() == rollback_state
        assert ctx.ok_json(ctx.cli("memory", "init"))["db_generation"] == generation
        ctx.checks.append("baseline_rollback_shared_schema_rules_output")

        print(
            json.dumps(
                {
                    "ok": True,
                    "checks": ctx.checks,
                    "binary": str(args.bin),
                    "baseline_binary": str(args.baseline_bin),
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
