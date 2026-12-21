#!/usr/bin/env python3
"""Release-process benchmarks for the Jieba Chinese re-evaluation.

Measures fresh-process latency and peak RSS for real production `correct` and
`learn` paths at 0/100/1000 active rules and for experiment `reeval-analyze`
variants A-F. Each configuration is measured in three interleaved rounds of
100 fresh processes; `learn` uses an isolated temporary database copy per
measured run and the copy/reset is outside the timed command.

Only synthetic text is used. No personal data directory is opened or written.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import selectors
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BENCH_NOW = "2026-12-20T02:01:00Z"
BENCH_CREATED_AT = "2026-12-20T02:00:00Z"
CORRECT_TEXT = "配置扭维姆时先检查插件列表（基准输入）。"
LEARN_BEFORE = "用测试术语打开"
LEARN_AFTER = "用TestTerm打开"
ANALYZE_BEFORE = "排查分布式事物超时并检查配置"
ANALYZE_AFTER = "排查分布式事务超时并检查配置"

EXPERIMENT_CONFIGS = [
    "A", "B", "C", "D-nohmm", "D-hmm", "E-nohmm", "E-hmm",
    "F-cd-nohmm", "F-cd-hmm", "F-ce-nohmm", "F-ce-hmm",
]


def bench_env() -> dict[str, str]:
    env = dict(os.environ)
    env["S2T_MEMORY_NOW"] = BENCH_NOW
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_GENERATION", None)
    return env


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(65536), b""):
            digest.update(block)
    return digest.hexdigest()


def file_size(path: Path) -> int:
    return path.stat().st_size if path.exists() else 0


def cpu_model() -> str:
    try:
        with open("/proc/cpuinfo", encoding="utf-8") as handle:
            for line in handle:
                if line.lower().startswith("model name"):
                    return line.split(":", 1)[1].strip()
    except Exception:
        pass
    return platform.processor() or "unknown"


def rust_version() -> str:
    try:
        return subprocess.check_output(["rustc", "--version"], text=True, timeout=2).strip()
    except Exception:
        return "unknown"


def cargo_features(manifest: Path, package: str) -> str:
    try:
        proc = subprocess.run(
            ["cargo", "tree", "--locked", "--manifest-path", str(manifest),
             "-e", "features", "-p", package],
            capture_output=True, text=True, timeout=30,
        )
        return proc.stdout.strip()
    except Exception as exc:
        return f"unavailable: {exc}"


def seed_rules(data_dir: Path, count: int, bin_v1: str) -> str:
    env = bench_env()
    init = subprocess.run(
        [bin_v1, "--data-dir", str(data_dir), "memory", "init"],
        capture_output=True, text=True, timeout=10, check=True, env=env,
    )
    generation = json.loads(init.stdout)["db_generation"]
    if count <= 0:
        return generation
    conn = sqlite3.connect(data_dir / "memory.sqlite3")
    try:
        with conn:
            rows = []
            metas = []
            for index in range(count):
                rule_id = f"r-reeval-bench-{index:05d}"
                if index == 0:
                    source, target = "牛维姆", "Neovim"
                else:
                    source, target = f"术语{index}", f"Term{index}"
                rows.append((
                    rule_id, "personal", source, target, "active", "manual", 1,
                    BENCH_CREATED_AT, BENCH_CREATED_AT,
                ))
                metas.append((rule_id, 1))
            conn.executemany(
                "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                rows,
            )
            conn.executemany(
                "INSERT INTO rule_meta(rule_id, confirmed_revision) VALUES (?, ?)",
                metas,
            )
    finally:
        conn.close()
    return generation


def run_measured(
    command: list[str],
    stdin_bytes: bytes,
    timeout_s: float,
    env: dict[str, str],
) -> tuple[int, float, float, bytes, bytes, bool]:
    r_in, w_in = os.pipe()
    r_out, w_out = os.pipe()
    r_err, w_err = os.pipe()
    started = time.perf_counter()
    pid = os.fork()
    if pid == 0:
        try:
            os.close(w_in)
            os.close(r_out)
            os.close(r_err)
            os.dup2(r_in, 0)
            os.dup2(w_out, 1)
            os.dup2(w_err, 2)
            os.execvpe(command[0], command, env)
        except BaseException:
            pass
        os._exit(127)
    os.close(r_in)
    os.close(w_out)
    os.close(w_err)
    try:
        if stdin_bytes:
            os.write(w_in, stdin_bytes)
    finally:
        os.close(w_in)
    sel = selectors.DefaultSelector()
    sel.register(r_out, selectors.EVENT_READ, "out")
    sel.register(r_err, selectors.EVENT_READ, "err")
    chunks = {"out": [], "err": []}
    timed_out = False
    while sel.get_map():
        remaining = timeout_s - (time.perf_counter() - started)
        if remaining <= 0:
            timed_out = True
            try:
                os.kill(pid, 9)
            except ProcessLookupError:
                pass
            break
        for key, _ in sel.select(min(remaining, 0.05)):
            try:
                data = os.read(key.fd, 65536)
            except OSError:
                data = b""
            if not data:
                sel.unregister(key.fd)
                os.close(key.fd)
            else:
                chunks[key.data].append(data)
    sel.close()
    for fd in (r_out, r_err):
        try:
            os.close(fd)
        except OSError:
            pass
    _, status, usage = os.wait4(pid, 0)
    elapsed_ms = (time.perf_counter() - started) * 1000.0
    if os.WIFEXITED(status):
        code = os.WEXITSTATUS(status)
    elif os.WIFSIGNALED(status):
        code = -os.WTERMSIG(status)
    else:
        code = -1
    if sys.platform == "darwin":
        peak_mib = usage.ru_maxrss / (1024.0 * 1024.0)
    else:
        peak_mib = usage.ru_maxrss / 1024.0
    return code, elapsed_ms, peak_mib, b"".join(chunks["out"]), b"".join(chunks["err"]), timed_out


def percentile(values: list[float], fraction: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    return ordered[int(round((len(ordered) - 1) * fraction))]


def measure_peak_rss(
    command: list[str], stdin_bytes: bytes, timeout_s: float, env: dict[str, str]
) -> float:
    """Measure one fresh process peak RSS with GNU time (%M, KiB)."""
    proc = subprocess.run(
        ["/usr/bin/time", "-f", "REEVAL_RSS_KIB=%M", *command],
        input=stdin_bytes,
        capture_output=True,
        timeout=timeout_s,
        env=env,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"RSS probe failed: {command} rc={proc.returncode}")
    for line in reversed(proc.stderr.decode("utf-8", errors="replace").splitlines()):
        if line.startswith("REEVAL_RSS_KIB="):
            return float(line.split("=", 1)[1]) / 1024.0
    raise RuntimeError(f"RSS probe did not report max RSS: {command}")


def build_configs(args, temp_root: Path) -> list[dict]:
    configs: list[dict] = []
    rule_counts = [0, 100, 1000]
    template_dirs: dict[int, tuple[Path, str]] = {}
    for rules in rule_counts:
        template = temp_root / f"template-rules-{rules}"
        template.mkdir(parents=True, exist_ok=True)
        generation = seed_rules(template, rules, args.bin)
        template_dirs[rules] = (template, generation)
        for mode in ("off", "suggest", "protect"):
            configs.append({
                "name": f"correct-{mode}-rules{rules}",
                "family": "correct",
                "rules": rules,
                "mode": mode,
                "kind": "single",
                "command": [args.bin, "--data-dir", str(template), "correct"],
                "stdin": json.dumps(
                    {"v": 1, "mode": mode, "text": CORRECT_TEXT}, ensure_ascii=False
                ).encode("utf-8"),
            })
            configs.append({
                "name": f"learn-{mode}-rules{rules}",
                "family": "learn",
                "rules": rules,
                "mode": mode,
                "kind": "learn_fresh",
                "template": str(template),
                "db_generation": generation,
                "stdin": json.dumps(
                    {
                        "v": 1,
                        "mode": mode,
                        "event_id": "bench-learn-event",
                        "created_at": BENCH_CREATED_AT,
                        "utterance_id": "bench-learn-utterance",
                        "db_generation": generation,
                        "segments": [{
                            "stage": "asr",
                            "before": LEARN_BEFORE,
                            "after": LEARN_AFTER,
                            "applied": [],
                        }],
                    },
                    ensure_ascii=False,
                ).encode("utf-8"),
            })
    analyze_input = json.dumps(
        {"before": ANALYZE_BEFORE, "after": ANALYZE_AFTER}, ensure_ascii=False
    ).encode("utf-8")
    lexicon = str(args.lexicon)
    for cfg in EXPERIMENT_CONFIGS:
        if cfg == "A":
            command = [args.nlp_bin, "reeval-analyze", "--variant", "a"]
        elif cfg == "B":
            command = [args.nlp_bin, "reeval-analyze", "--variant", "b"]
        elif cfg == "C":
            command = [
                args.nlp_bin, "reeval-analyze", "--variant", "c", "--lexicon", lexicon,
            ]
        elif cfg.startswith("D-"):
            binary = args.jieba_compact
            variant = "d"
            hmm = cfg.endswith("-hmm")
            command = [
                binary, "reeval-analyze", "--variant", variant, "--lexicon", lexicon,
            ] + (["--hmm"] if hmm else [])
        elif cfg.startswith("E-"):
            binary = args.jieba_full
            variant = "e"
            hmm = cfg.endswith("-hmm")
            command = [
                binary, "reeval-analyze", "--variant", variant, "--lexicon", lexicon,
            ] + (["--hmm"] if hmm else [])
        elif cfg.startswith("F-cd-"):
            binary = args.jieba_compact
            hmm = cfg.endswith("-hmm")
            command = [
                binary, "reeval-analyze", "--variant", "f", "--lexicon", lexicon,
            ] + (["--hmm"] if hmm else [])
        elif cfg.startswith("F-ce-"):
            binary = args.jieba_full
            hmm = cfg.endswith("-hmm")
            command = [
                binary, "reeval-analyze", "--variant", "f", "--lexicon", lexicon,
            ] + (["--hmm"] if hmm else [])
        else:
            raise RuntimeError(f"unknown experiment config {cfg}")
        configs.append({
            "name": f"analyze-{cfg}",
            "family": "experiment_analyze",
            "rules": None,
            "mode": None,
            "kind": "single",
            "command": command,
            "stdin": analyze_input,
        })
    return configs


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", default="target/release/s2t-memory")
    parser.add_argument("--nlp-bin", default="experiments/memory-nlp/target/release/memory-nlp")
    parser.add_argument(
        "--jieba-compact",
        default="experiments/memory-nlp/target/release/memory-nlp-jieba-compact",
    )
    parser.add_argument(
        "--jieba-full",
        default="experiments/memory-nlp/target/release/memory-nlp-jieba-full",
    )
    parser.add_argument(
        "--lexicon",
        default="testdata/jieba-reeval/lexicons/validation_k0.json",
    )
    parser.add_argument("--iterations", type=int, default=100)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--timeout", type=float, default=0.5)
    parser.add_argument("--out", default="docs/reports/jieba-reeval/perf.json")
    args = parser.parse_args()
    args.bin = str((ROOT / args.bin).resolve())
    args.nlp_bin = str((ROOT / args.nlp_bin).resolve())
    args.jieba_compact = str((ROOT / args.jieba_compact).resolve())
    args.jieba_full = str((ROOT / args.jieba_full).resolve())
    args.lexicon = str((ROOT / args.lexicon).resolve())
    for path in (args.bin, args.nlp_bin, args.jieba_compact, args.jieba_full, args.lexicon):
        if not Path(path).exists():
            print(f"missing required binary/resource: {path}", file=sys.stderr)
            return 2
    env = bench_env()
    started = time.time()
    with tempfile.TemporaryDirectory(prefix="s2t-reeval-bench-") as temp_dir:
        temp_root = Path(temp_dir)
        configs = build_configs(args, temp_root)
        for config in configs:
            config["durations_ms"] = []
            config["rss_mib"] = []
            config["first_ms"] = None
            config["timeouts"] = 0
            config["errors"] = 0
            config["error_codes"] = {}
        fresh_root = temp_root / "fresh-learn"
        fresh_root.mkdir()
        for round_index in range(args.rounds):
            order = configs if round_index % 2 == 0 else list(reversed(configs))
            for iteration in range(args.iterations):
                for config in order:
                    cleanup_dir: Path | None = None
                    if config["kind"] == "learn_fresh":
                        fresh_dir = fresh_root / f"{config['name']}-{round_index}-{iteration}"
                        if fresh_dir.exists():
                            shutil.rmtree(fresh_dir)
                        shutil.copytree(config["template"], fresh_dir)
                        command = [
                            args.bin, "--data-dir", str(fresh_dir), "learn",
                        ]
                        cleanup_dir = fresh_dir
                    else:
                        command = config["command"]
                    try:
                        code, elapsed, rss, stdout, stderr, timed_out = run_measured(
                            command, config["stdin"], args.timeout, env
                        )
                    finally:
                        if cleanup_dir is not None:
                            shutil.rmtree(cleanup_dir, ignore_errors=True)
                    if config["first_ms"] is None:
                        config["first_ms"] = round(elapsed, 3)
                    sample = elapsed
                    if timed_out:
                        config["timeouts"] += 1
                        config["errors"] += 1
                        config["error_codes"]["timeout"] = config["error_codes"].get("timeout", 0) + 1
                        sample = args.timeout * 1000.0
                        config["durations_ms"].append(round(sample, 3))
                        config["rss_mib"].append(round(rss, 3))
                        continue
                    if code != 0:
                        config["errors"] += 1
                        key = f"exit_{code}"
                        config["error_codes"][key] = config["error_codes"].get(key, 0) + 1
                    else:
                        try:
                            payload = json.loads(stdout.decode("utf-8"))
                            if payload.get("v") != 1:
                                config["errors"] += 1
                                key = "unexpected_version"
                                config["error_codes"][key] = config["error_codes"].get(key, 0) + 1
                        except Exception:
                            config["errors"] += 1
                            key = "invalid_json"
                            config["error_codes"][key] = config["error_codes"].get(key, 0) + 1
                    config["durations_ms"].append(round(sample, 3))
                    config["rss_mib"].append(round(rss, 3))
        # Dedicated RSS probes run outside latency timing: GNU time reports
        # the child process's own max RSS rather than the fork-inherited
        # Python parent high-water mark that wait4 would include on Linux.
        for config in configs:
            rss_samples: list[float] = []
            for probe_index in range(3):
                cleanup_dir: Path | None = None
                if config["kind"] == "learn_fresh":
                    fresh_dir = fresh_root / f"rss-{config['name']}-{probe_index}"
                    if fresh_dir.exists():
                        shutil.rmtree(fresh_dir)
                    shutil.copytree(config["template"], fresh_dir)
                    probe_command = [args.bin, "--data-dir", str(fresh_dir), "learn"]
                    cleanup_dir = fresh_dir
                else:
                    probe_command = config["command"]
                try:
                    rss_samples.append(
                        round(
                            measure_peak_rss(
                                probe_command, config["stdin"], args.timeout, env
                            ),
                            3,
                        )
                    )
                finally:
                    if cleanup_dir is not None:
                        shutil.rmtree(cleanup_dir, ignore_errors=True)
            config["rss_probe_samples_mib"] = rss_samples
        results = {}
        for config in configs:
            durations = config["durations_ms"]
            rss_values = config["rss_probe_samples_mib"]
            results[config["name"]] = {
                "family": config["family"],
                "rules": config["rules"],
                "mode": config["mode"],
                "runs": len(durations),
                "first_ms": config["first_ms"],
                "p50_ms": round(percentile(durations, 0.50), 3),
                "p95_ms": round(percentile(durations, 0.95), 3),
                "max_ms": round(max(durations) if durations else 0.0, 3),
                "peak_rss_mib": round(max(rss_values) if rss_values else 0.0, 3),
                "rss_probe_samples_mib": rss_values,
                "timeouts": config["timeouts"],
                "errors": config["errors"],
                "error_codes": config["error_codes"],
                "durations_ms": durations,
            }
        manifest = ROOT / "experiments/memory-nlp/Cargo.toml"
        feature_trees = {
            "compact": cargo_features(manifest, "memory-nlp-jieba-compact"),
            "full": cargo_features(manifest, "memory-nlp-jieba-full"),
        }
        report = {
            "version": 1,
            "kind": "jieba-reeval-benchmark",
            "environment": {
                "platform": sys.platform,
                "os": platform.platform(),
                "cpu": cpu_model(),
                "rustc": rust_version(),
                "python": platform.python_version(),
                "build_profile": "release, --locked, separate package builds",
                "iterations_per_config": args.iterations,
                "rounds": args.rounds,
                "timeout_s": args.timeout,
                "rule_counts": [0, 100, 1000],
                "correct_sample_bytes": len(CORRECT_TEXT.encode("utf-8")),
                "learn_before_bytes": len(LEARN_BEFORE.encode("utf-8")),
                "learn_after_bytes": len(LEARN_AFTER.encode("utf-8")),
                "analyze_before_bytes": len(ANALYZE_BEFORE.encode("utf-8")),
                "analyze_after_bytes": len(ANALYZE_AFTER.encode("utf-8")),
                "lexicon": str(Path(args.lexicon).relative_to(ROOT)),
                "lexicon_bytes": file_size(Path(args.lexicon)),
                "lexicon_sha256": sha256_file(Path(args.lexicon)),
                "cache_condition": "unspecified (warm filesystem/OS cache; not claimed as cold disk start)",
                "rss_method": "/usr/bin/time -f %M (KiB) on 3 fresh isolated probe processes per config, max reported; probes run outside latency timing",
                "learn_reset": "fresh copy of initialized isolated temp DB per measured run; copy/reset excluded from timing",
                "feature_trees": feature_trees,
                "compact_default_dict_absent": "default-dict" not in feature_trees["compact"],
                "full_default_dict_present": 'feature "default-dict"' in feature_trees["full"],
            },
            "binaries": {
                name: {
                    "bytes": file_size(Path(path)),
                    "sha256": sha256_file(Path(path)),
                }
                for name, path in {
                    "s2t-memory": args.bin,
                    "memory-nlp": args.nlp_bin,
                    "memory-nlp-jieba-compact": args.jieba_compact,
                    "memory-nlp-jieba-full": args.jieba_full,
                }.items()
            },
            "results": results,
            "duration_s": round(time.time() - started, 2),
        }
        out_path = Path(args.out)
        if not out_path.is_absolute():
            out_path = ROOT / out_path
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(
            json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        summary = {
            name: {
                "p50_ms": value["p50_ms"],
                "p95_ms": value["p95_ms"],
                "peak_rss_mib": value["peak_rss_mib"],
                "timeouts": value["timeouts"],
                "errors": value["errors"],
            }
            for name, value in results.items()
        }
        print(json.dumps({
            "ok": True,
            "out": str(out_path),
            "duration_s": report["duration_s"],
            "runs": sum(item["runs"] for item in results.values()),
            "results": summary,
        }, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
