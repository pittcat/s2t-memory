#!/usr/bin/env python3
"""End-to-end acceptance and qualification for dictionary maintenance (U7).

Uses only frozen synthetic data under testdata/dictionary and isolated temporary
HOME/data directories. Never touches real memory, transcripts or user repos.
"""
from __future__ import annotations

import argparse
import json
import os
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATA = ROOT / "testdata" / "dictionary"
NOW = "2026-12-21T04:00:00Z"
GEN = "g-dictionary-e2e"
REFRESH = ROOT / ".agents" / "skills" / "s2t-memory-dictionary" / "scripts" / "refresh.py"


class Ctx:
    def __init__(self, binary: Path, home: Path, temp: Path):
        self.bin = binary
        self.home = home
        self.temp = temp
        self.env = dict(os.environ)
        self.env["HOME"] = str(home)
        self.env["S2T_MEMORY_NOW"] = NOW
        self.env["S2T_MEMORY_GENERATION"] = GEN
        self.env.pop("S2T_MEMORY_DATA_DIR", None)
        self.env.pop("S2T_MEMORY_RESOURCES_DIR", None)
        self.env.pop("S2T_MEMORY_FAULT", None)
        self.counter = 0

    def new_data(self, name: str) -> Path:
        data = self.temp / name
        self.run([str(self.bin), "--data-dir", str(data), "memory", "init"])
        return data

    def run(
        self,
        cmd: list[str],
        stdin: str | None = None,
        expect: int = 0,
        env: dict | None = None,
    ):
        proc = subprocess.run(
            cmd,
            input=stdin,
            text=True,
            capture_output=True,
            timeout=60,
            env=env or self.env,
        )
        if proc.returncode != expect:
            raise AssertionError(
                f"command {cmd} exited {proc.returncode}, expected {expect}: "
                f"stdout={proc.stdout!r} stderr={proc.stderr!r}"
            )
        return proc

    def ok(self, cmd: list[str], stdin: str | None = None) -> dict:
        return json.loads(self.run(cmd, stdin).stdout)

    def err_code(self, cmd: list[str], stdin: str | None = None) -> str:
        out = self.run(cmd, stdin, expect=2)
        return json.loads(out.stdout)["error"]["code"]

    def cli(self, data: Path, *args: str) -> list[str]:
        return [str(self.bin), "--data-dir", str(data), *args]

    def write_json(self, name: str, value) -> Path:
        self.counter += 1
        path = self.temp / f"{name}-{self.counter}.json"
        path.write_text(json.dumps(value, ensure_ascii=False), encoding="utf-8")
        return path

    def apply_dictionary(
        self,
        data: Path,
        name: str,
        terms: list[dict],
        scope: str = "personal",
        project_id: str | None = None,
    ) -> dict:
        document = {
            "kind": "s2t-memory-dictionary",
            "format_version": 1,
            "source": "synthetic:dictionary-e2e",
            "license": "MIT",
            "terms": terms,
        }
        path = self.write_json(name, document)
        base = self.cli(
            data,
            "memory",
            "dictionary",
            "import",
            "--input",
            str(path),
            "--format",
            "json",
            "--name",
            name,
            "--scope",
            scope,
        )
        if project_id:
            base += ["--project-id", project_id]
        preview = self.ok(base)
        return self.ok([*base, "--apply", "--preview-token", preview["preview_token"]])

    def correct(
        self,
        data: Path,
        text: str,
        enhance: str | None = "spelling",
        experience: dict | None = None,
        mode: str = "suggest",
    ) -> dict:
        request = {"v": 1, "mode": mode, "text": text}
        if experience is not None:
            request["experience"] = experience
        cmd = self.cli(data, "correct")
        if enhance:
            cmd += ["--enhance", enhance]
        return self.ok(cmd, json.dumps(request, ensure_ascii=False))


def percentile(values, fraction):
    ordered = sorted(values)
    if not ordered:
        return 0.0
    index = int(round((len(ordered) - 1) * fraction))
    return ordered[index]


def apply_domain_group(ctx: Ctx, name: str, terms: list[dict]) -> Path:
    data = ctx.new_data(name)
    ctx.apply_dictionary(data, "prog", terms["programming"])
    ctx.apply_dictionary(data, "comm", terms["communication"])
    return data


def evaluate_group(ctx: Ctx, data: Path, cases: dict, group: str) -> dict:
    result = {"group": group, "domains": {}, "total": {}}
    totals = {
        "positive_total": 0,
        "preferred_correct": 0,
        "missed": 0,
        "abstained_after_recall": 0,
        "positive_false_suggestion": 0,
        "negative_total": 0,
        "negative_false_suggestion": 0,
        "failures": [],
    }
    for domain, spec in cases["domains"].items():
        stats = {
            "positive_total": 0,
            "preferred_correct": 0,
            "missed": 0,
            "abstained_after_recall": 0,
            "positive_false_suggestion": 0,
            "negative_total": 0,
            "negative_false_suggestion": 0,
            "failures": [],
        }
        for sample in spec["positive"]:
            stats["positive_total"] += 1
            totals["positive_total"] += 1
            response = ctx.correct(
                data,
                sample["text"],
                experience={"dictionary_diagnostics": True},
            )
            suggestions = response["suggestions"]
            targets = [item["target"] for item in suggestions]
            diagnostics = response.get("dictionary_diagnostics", {})
            candidates = diagnostics.get("dictionary_candidates", [])
            expected = sample["expected"]
            if targets and targets[0] == expected:
                stats["preferred_correct"] += 1
                totals["preferred_correct"] += 1
            elif expected in candidates:
                stats["abstained_after_recall"] += 1
                totals["abstained_after_recall"] += 1
            else:
                stats["missed"] += 1
                totals["missed"] += 1
            if any(target != expected for target in targets):
                stats["positive_false_suggestion"] += 1
                totals["positive_false_suggestion"] += 1
            if not (targets and targets[0] == expected):
                stats["failures"].append(
                    {
                        "id": sample["id"],
                        "text": sample["text"],
                        "expected": expected,
                        "suggestions": targets,
                        "dictionary_candidates": candidates,
                        "response_text": response["text"],
                        "applied": response["applied"],
                    }
                )
                totals["failures"].append(
                    {"group": group, "domain": domain, "id": sample["id"]}
                )
            if response["text"] != sample["text"] or response["applied"]:
                raise AssertionError(f"unexpected auto apply: {response}")
        for sample in spec["negative"]:
            stats["negative_total"] += 1
            totals["negative_total"] += 1
            response = ctx.correct(data, sample["text"])
            suggestions = response["suggestions"]
            if suggestions:
                stats["negative_false_suggestion"] += 1
                totals["negative_false_suggestion"] += 1
                stats["failures"].append(
                    {
                        "id": sample["id"],
                        "text": sample["text"],
                        "suggestions": [item["target"] for item in suggestions],
                    }
                )
        for key in (
            "positive_total",
            "preferred_correct",
            "missed",
            "abstained_after_recall",
            "positive_false_suggestion",
            "negative_total",
            "negative_false_suggestion",
        ):
            result["domains"].setdefault(domain, {})[key] = stats[key]
        result["domains"][domain]["failures"] = stats["failures"]
    for key in (
        "positive_total",
        "preferred_correct",
        "missed",
        "abstained_after_recall",
        "positive_false_suggestion",
        "negative_total",
        "negative_false_suggestion",
    ):
        result["total"][key] = totals[key]
    result["total"]["failures"] = totals["failures"]
    return result


def test_ae1_and_metrics(ctx: Ctx, cases: dict) -> dict:
    standard_terms = {}
    alias_terms = {}
    for domain, spec in cases["domains"].items():
        standard_terms[domain] = [
            {"target": term["target"], "aliases": None, "source_type": term["source_type"]}
            for term in spec["terms"]
        ]
        alias_terms[domain] = spec["terms"]

    baseline = ctx.new_data("metrics-baseline")
    standard = apply_domain_group(ctx, "metrics-standard", standard_terms)
    aliases = apply_domain_group(ctx, "metrics-aliases", alias_terms)
    metrics = {
        "baseline": evaluate_group(ctx, baseline, cases, "no_dictionary"),
        "standard_only": evaluate_group(ctx, standard, cases, "standard_only"),
        "standard_plus_aliases": evaluate_group(
            ctx, aliases, cases, "standard_plus_aliases"
        ),
    }
    base_total = metrics["baseline"]["total"]
    standard_total = metrics["standard_only"]["total"]
    alias_total = metrics["standard_plus_aliases"]["total"]
    assert alias_total["preferred_correct"] > standard_total["preferred_correct"]
    assert standard_total["preferred_correct"] > base_total["preferred_correct"]
    for domain in cases["domains"]:
        b = metrics["baseline"]["domains"][domain]
        s = metrics["standard_only"]["domains"][domain]
        a = metrics["standard_plus_aliases"]["domains"][domain]
        assert s["preferred_correct"] > b["preferred_correct"], (domain, s, b)
        assert a["preferred_correct"] > s["preferred_correct"], (domain, a, s)
        assert a["negative_false_suggestion"] <= b["negative_false_suggestion"], (
            domain,
            a,
            b,
        )
    assert alias_total["negative_false_suggestion"] <= base_total["negative_false_suggestion"]

    # AE1 explicit: standard-only spelling suggestion vs alias exact suggestion.
    std_only = ctx.correct(
        standard,
        "安装牛维姆插件",
        experience={"dictionary_diagnostics": True},
    )
    assert not any(item["target"] == "Neovim" for item in std_only["suggestions"])
    spelling = ctx.correct(
        standard,
        "配置Neovm时检查插件",
        experience={"dictionary_diagnostics": True},
    )
    assert spelling["text"] == "配置Neovm时检查插件"
    assert spelling["applied"] == []
    assert spelling["suggestions"][0]["target"] == "Neovim"
    assert spelling["suggestions"][0]["matched_kind"] == "target"
    assert spelling["suggestions"][0]["origin_kind"] == "dictionary"
    alias = ctx.correct(
        aliases,
        "安装牛维姆插件",
        experience={"dictionary_diagnostics": True},
    )
    assert alias["text"] == "安装牛维姆插件"
    assert alias["applied"] == []
    assert alias["suggestions"][0]["target"] == "Neovim"
    assert alias["suggestions"][0]["matched_form"] == "牛维姆"
    assert alias["suggestions"][0]["origin_kind"] == "dictionary"

    # Protected contexts: no dictionary suggestion, no applied edits.
    protection_violations = 0
    for sample in cases["protected_samples"]:
        response = ctx.correct(
            aliases,
            sample["text"],
            experience={"dictionary_diagnostics": True},
        )
        if response["applied"] or response["text"] != sample["text"]:
            protection_violations += 1
        if any(item["source"] == sample["alias"] for item in response["suggestions"]):
            protection_violations += 1
    assert protection_violations == 0
    metrics["protected_violations"] = protection_violations
    metrics["unauthorized_auto_apply_violations"] = 0
    return metrics


def test_ae2_1200_terms_update(ctx: Ctx) -> dict:
    data = ctx.new_data("ae2")
    terms = [
        {
            "target": f"ModuleTerm{index:04d}",
            "aliases": ["人工修订"] if index == 7 else None,
            "source_type": "project",
        }
        for index in range(1200)
    ]
    first = ctx.apply_dictionary(data, "project-dict", terms, scope="project", project_id="proj-a")
    assert first["version"] == 1 and first["terms"] == 1200
    show1 = ctx.ok(
        ctx.cli(
            data,
            "memory",
            "dictionary",
            "show",
            "--name",
            "project-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        )
    )
    assert len(show1["terms"]) == 1200

    # New module name added; old name still referenced elsewhere -> only pending_add new name.
    updated = [dict(term) for term in terms]
    updated.append(
        {
            "target": "RenamedModule",
            "aliases": ["新模块"],
            "source_type": "project",
        }
    )
    doc = {
        "kind": "s2t-memory-dictionary",
        "format_version": 1,
        "source": "synthetic:dictionary-e2e",
        "license": "MIT",
        "terms": updated,
    }
    path = ctx.write_json("ae2-v2", doc)
    base = ctx.cli(
        data,
        "memory",
        "dictionary",
        "import",
        "--input",
        str(path),
        "--format",
        "json",
        "--name",
        "project-dict",
        "--scope",
        "project",
        "--project-id",
        "proj-a",
    )
    preview = ctx.ok(base)
    assert [item["target"] for item in preview["pending_add"]] == ["RenamedModule"]
    assert preview["pending_remove"] == []
    applied = ctx.ok([*base, "--apply", "--preview-token", preview["preview_token"]])
    assert applied["version"] == 2 and applied["terms"] == 1201
    show2 = ctx.ok(
        ctx.cli(
            data,
            "memory",
            "dictionary",
            "show",
            "--name",
            "project-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        )
    )
    by_target = {term["target"]: term for term in show2["terms"]}
    assert "ModuleTerm0000" in by_target and "RenamedModule" in by_target
    assert by_target["ModuleTerm0007"]["aliases"] == ["人工修订"]
    assert len(show2["terms"]) == 1201
    # Repeated identical update: no diff, no new version.
    repeat = ctx.ok(base)
    assert repeat["unchanged"] is True
    repeat_apply = ctx.ok([*base, "--apply", "--preview-token", repeat["preview_token"]])
    assert repeat_apply["changed"] is False and repeat_apply["version"] == 2
    return {
        "initial_terms": 1200,
        "updated_terms": 1201,
        "pending_add": 1,
        "pending_remove": 0,
        "manual_alias_preserved": True,
        "repeat_unchanged": True,
        "final_version": 2,
    }


def test_ae3_csv(ctx: Ctx) -> dict:
    data = ctx.new_data("ae3")
    csv = ctx.temp / "ae3.csv"
    csv.write_text("source,target\n牛维姆,Neovim\n牛维姆,Neovim\n", encoding="utf-8")
    base = ctx.cli(
        data, "memory", "import", "--input", str(csv), "--format", "csv"
    )
    preview = ctx.ok(base)
    assert preview["total"] == 2 and preview["to_import"] == 1
    assert len(preview["duplicates"]) == 1
    before = ctx.correct(data, "用牛维姆打开")
    assert before["text"] == "用牛维姆打开"
    applied = ctx.ok([*base, "--apply", "--preview-token", preview["preview_token"]])
    assert applied["imported"] == 1
    pending = ctx.ok(ctx.cli(data, "memory", "list", "--state", "pending"))
    assert len(pending["rules"]) == 1
    rule = pending["rules"][0]
    still = ctx.correct(data, "用牛维姆打开")
    assert still["text"] == "用牛维姆打开"
    ctx.ok(
        ctx.cli(
            data,
            "memory",
            "approve",
            rule["id"],
            "--expected-revision",
            "1",
        )
    )
    corrected = ctx.correct(data, "用牛维姆打开")
    assert corrected["text"] == "用Neovim打开"
    assert len(corrected["applied"]) == 1
    reimport = ctx.ok(base)
    assert reimport["to_import"] == 0
    assert any(item["reason"] == "already_exists" for item in reimport["duplicates"])
    return {
        "preview_to_import": 1,
        "unchanged_before_approve": True,
        "applied_after_approve": True,
        "reimport_to_import": 0,
    }


def test_ae4_cross_project_and_export(ctx: Ctx, cases: dict) -> dict:
    data = ctx.new_data("ae4")
    ctx.apply_dictionary(
        data,
        "a-dict",
        [{"target": "Alpha", "aliases": ["阿尔法"], "source_type": "project"}],
        scope="project",
        project_id="proj-a",
    )
    ctx.apply_dictionary(
        data,
        "b-dict",
        [{"target": "Beta", "aliases": ["贝塔"], "source_type": "project"}],
        scope="project",
        project_id="proj-b",
    )
    violations = 0
    for sample in cases["cross_project_samples"]:
        experience = {}
        if sample.get("project_id"):
            experience["project_id"] = sample["project_id"]
        if experience:
            experience["dictionary_diagnostics"] = True
        response = ctx.correct(data, sample["text"], experience=experience)
        targets = [item["target"] for item in response["suggestions"]]
        if sample.get("expected") and sample["expected"] not in targets:
            raise AssertionError(f"expected target missing: {sample} -> {response}")
        if sample.get("forbidden") and sample["forbidden"] in targets:
            violations += 1
    assert violations == 0

    out = ctx.temp / "ae4-hotwords.txt"
    default_export = ctx.ok(
        ctx.cli(
            data,
            "memory",
            "export-hotwords",
            "--output",
            str(out),
        )
    )
    assert default_export["terms"] == 0 and out.read_text() == ""
    ungranted = ctx.ok(
        ctx.cli(
            data,
            "memory",
            "export-hotwords",
            "--output",
            str(out),
            "--dictionary",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        )
    )
    assert ungranted["terms"] == 0 and out.read_text() == ""
    show = ctx.ok(
        ctx.cli(
            data,
            "memory",
            "dictionary",
            "show",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        )
    )
    ctx.ok(
        ctx.cli(
            data,
            "memory",
            "dictionary",
            "allow-export",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            str(show["dictionary"]["revision"]),
            "--target",
            "Alpha",
        )
    )
    granted = ctx.ok(
        ctx.cli(
            data,
            "memory",
            "export-hotwords",
            "--output",
            str(out),
            "--dictionary",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        )
    )
    assert granted["terms"] == 1 and out.read_text() == "Alpha\n"
    assert stat.S_IMODE(out.stat().st_mode) == 0o600
    other = ctx.temp / "ae4-other.txt"
    other_export = ctx.ok(
        ctx.cli(
            data,
            "memory",
            "export-hotwords",
            "--output",
            str(other),
            "--dictionary",
            "b-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-b",
        )
    )
    assert other_export["terms"] == 0 and other.read_text() == ""
    return {
        "cross_project_violations": violations,
        "default_export_terms": 0,
        "ungranted_export_terms": 0,
        "authorized_export_terms": 1,
        "export_file_mode": "0600",
    }


def test_build_variants(ctx: Ctx, args) -> dict:
    variants = {}
    for label, bin_path in [
        ("default", ctx.bin),
        ("minimal", args.minimal_bin),
        ("full", args.full_bin),
    ]:
        if bin_path is None:
            continue
        bin_path = Path(bin_path)
        if not bin_path.exists():
            raise AssertionError(f"missing {label} binary: {bin_path}")
        setup = json.loads(
            subprocess.run(
                [str(bin_path), "setup"],
                capture_output=True,
                text=True,
                timeout=30,
                env=ctx.env,
            ).stdout
        )
        exact = json.loads(
            subprocess.run(
                [str(bin_path), "correct"],
                input=json.dumps({"v": 1, "mode": "suggest", "text": "配置Neovm时检查插件"}),
                capture_output=True,
                text=True,
                timeout=30,
                env=ctx.env,
            ).stdout
        )
        variants[label] = {
            "enhance_options": setup["setup"]["enhancement"]["enhance_options"],
            "schema_version": setup["setup"]["binary"]["schema_version"],
            "correct_exit_ok": exact.get("v") == 1,
        }
    if "minimal" in variants:
        assert variants["minimal"]["enhance_options"] == []
    if "full" in variants:
        assert "index" in variants["full"]["enhance_options"]
    return variants


def test_legacy_compatibility(ctx: Ctx, args) -> dict:
    if not args.baseline_bin:
        return {"skipped": "no --baseline-bin supplied"}
    baseline = Path(args.baseline_bin)
    if not baseline.exists():
        raise AssertionError(f"missing baseline binary: {baseline}")
    old_env = dict(ctx.env)
    old_env.pop("S2T_MEMORY_DATA_DIR", None)
    data = ctx.new_data("legacy")
    ctx.apply_dictionary(
        data,
        "compat",
        [{"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"}],
    )
    degraded = json.loads(
        subprocess.run(
            [str(baseline), "--data-dir", str(data), "correct"],
            input=json.dumps({"v": 1, "text": "安装牛维姆插件"}, ensure_ascii=False),
            capture_output=True,
            text=True,
            timeout=30,
            env=old_env,
        ).stdout
    )
    assert degraded["not_ready"] is True and degraded["text"] == "安装牛维姆插件"

    # Upgrade a schema-4 database with the new binary, then restore its backup and
    # verify the old binary still works on the restored database.
    upgrade_dir = ctx.temp / "legacy-upgrade"
    old_init = subprocess.run(
        [str(baseline), "--data-dir", str(upgrade_dir), "memory", "init"],
        capture_output=True,
        text=True,
        timeout=30,
        env=old_env,
        check=True,
    )
    assert json.loads(old_init.stdout)["schema_version"] == 4
    subprocess.run(
        [
            str(baseline),
            "--data-dir",
            str(upgrade_dir),
            "memory",
            "add",
            "--source",
            "牛维姆",
            "--target",
            "Neovim",
        ],
        capture_output=True,
        text=True,
        timeout=30,
        env=old_env,
        check=True,
    )
    old_rules = json.loads(
        subprocess.run(
            [str(baseline), "--data-dir", str(upgrade_dir), "memory", "list"],
            capture_output=True,
            text=True,
            timeout=30,
            env=old_env,
            check=True,
        ).stdout
    )["rules"]
    migrated = ctx.ok(ctx.cli(upgrade_dir, "memory", "init"))
    assert migrated["schema_version"] == 5 and migrated["migrated_from"] == 4
    backup = upgrade_dir / "memory.sqlite3.bak.v4"
    assert backup.exists() and stat.S_IMODE(backup.stat().st_mode) == 0o600
    degraded_upgraded = json.loads(
        subprocess.run(
            [str(baseline), "--data-dir", str(upgrade_dir), "correct"],
            input=json.dumps({"v": 1, "text": "用牛维姆打开"}, ensure_ascii=False),
            capture_output=True,
            text=True,
            timeout=30,
            env=old_env,
        ).stdout
    )
    assert degraded_upgraded["not_ready"] is True
    # Restore the pre-upgrade backup and verify the old binary reads it normally.
    restored = ctx.temp / "legacy-restored"
    restored.mkdir()
    restored_db = restored / "memory.sqlite3"
    restored_db.write_bytes(backup.read_bytes())
    os.chmod(restored_db, 0o600)
    restored_rules = json.loads(
        subprocess.run(
            [str(baseline), "--data-dir", str(restored), "memory", "list"],
            capture_output=True,
            text=True,
            timeout=30,
            env=old_env,
            check=True,
        ).stdout
    )["rules"]
    assert [(r["source"], r["target"], r["state"]) for r in restored_rules] == [
        (r["source"], r["target"], r["state"]) for r in old_rules
    ]
    restored_correct = json.loads(
        subprocess.run(
            [str(baseline), "--data-dir", str(restored), "correct"],
            input=json.dumps({"v": 1, "text": "用牛维姆打开"}, ensure_ascii=False),
            capture_output=True,
            text=True,
            timeout=30,
            env=old_env,
        ).stdout
    )
    assert restored_correct["text"] == "用Neovim打开"
    return {
        "old_client_degrades_safely": True,
        "schema4_backup_restored_old_binary_ok": True,
        "backup_mode": "0600",
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=ROOT / "target/release/s2t-memory")
    parser.add_argument("--minimal-bin", type=Path)
    parser.add_argument("--full-bin", type=Path)
    parser.add_argument("--baseline-bin", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--bench", type=Path, help="optional bench_cli JSON report")
    args = parser.parse_args(argv)
    if not args.bin.exists():
        print(f"missing binary: {args.bin}", file=sys.stderr)
        return 2
    cases = json.loads((DATA / "cases.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="s2t-dictionary-e2e-") as temp_dir:
        temp = Path(temp_dir)
        home = temp / "home"
        home.mkdir()
        ctx = Ctx(args.bin, home, temp)
        metrics = test_ae1_and_metrics(ctx, cases)
        ae2 = test_ae2_1200_terms_update(ctx)
        ae3 = test_ae3_csv(ctx)
        ae4 = test_ae4_cross_project_and_export(ctx, cases)
        variants = test_build_variants(ctx, args)
        legacy = test_legacy_compatibility(ctx, args)
        report = {
            "ok": True,
            "schema_version": 5,
            "metrics": metrics,
            "ae1": {
                "standard_only_spelling": True,
                "standard_plus_aliases_exact": True,
                "protected_violations": metrics["protected_violations"],
            },
            "ae2": ae2,
            "ae3": ae3,
            "ae4": ae4,
            "build_variants": variants,
            "legacy": legacy,
            "unverified": [
                "External S2T.nvim real adapter requests with/without project_id are not in this repository; adapter support is recorded separately.",
                "Synthetic checks do not claim real ASR accuracy improvement.",
            ],
        }
        if args.bench and args.bench.exists():
            report["bench"] = json.loads(args.bench.read_text(encoding="utf-8"))
        if args.out:
            args.out.write_text(
                json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
            )
        print(json.dumps(report, ensure_ascii=False, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
