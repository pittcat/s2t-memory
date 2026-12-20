#!/usr/bin/env python3
"""Release-process benchmarks for the lightweight NLP experiment and main CLI.

Measures fresh-process latency and peak RSS for the synthetic mock workload at
0/100/1000 active rules, interleaving configurations across three rounds. Every
process receives synthetic text only; no real transcripts or private data are
read or written. Outputs JSON and a short stdout summary. Analyze variants run
the isolated experiment binaries; all CLI modes use the single s2t-memory binary.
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

BENCH_NOW = "2026-12-20T02:01:00Z"
BENCH_CREATED_AT = "2026-12-20T02:00:00Z"
SAMPLE_TEXT = "配置扭维姆时先检查插件列表（基准输入）。"
ANALYZE_BEFORE = "配置VS 可德时先检查插件列表"
ANALYZE_AFTER = "配置VS Code时先检查插件列表"


def bench_env() -> dict[str, str]:
    env = dict(os.environ)
    env["S2T_MEMORY_NOW"] = BENCH_NOW
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_GENERATION", None)
    return env


def seed_rules(data_dir: Path, count: int, bin_v1: str) -> str:
    env = bench_env()
    init = subprocess.run(
        [bin_v1, "--data-dir", str(data_dir), "memory", "init"],
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
        env=env,
    )
    payload = json.loads(init.stdout)
    generation = payload["db_generation"]
    if count <= 0:
        return generation
    db_path = data_dir / "memory.sqlite3"
    conn = sqlite3.connect(db_path)
    try:
        with conn:
            rows = []
            metas = []
            for index in range(count):
                rule_id = f"r-nlp-bench-{index:05d}"
                if index == 0:
                    source, target = "牛维姆", "Neovim"
                else:
                    source, target = f"术语{index}", f"Term{index}"
                rows.append(
                    (
                        rule_id,
                        "personal",
                        source,
                        target,
                        "active",
                        "manual",
                        1,
                        BENCH_CREATED_AT,
                        BENCH_CREATED_AT,
                    )
                )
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
    """Run one fresh process and return exit code, ms, peak RSS MiB, stdout, stderr, timeout."""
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
    return (
        code,
        elapsed_ms,
        peak_mib,
        b"".join(chunks["out"]),
        b"".join(chunks["err"]),
        timed_out,
    )


def percentile(values: list[float], fraction: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    index = int(round((len(ordered) - 1) * fraction))
    return ordered[index]


def cpu_model() -> str:
    if sys.platform == "darwin":
        try:
            return subprocess.check_output(
                ["sysctl", "-n", "machdep.cpu.brand_string"], text=True, timeout=2
            ).strip()
        except Exception:
            return platform.processor() or "unknown"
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


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(65536), b""):
            digest.update(block)
    return digest.hexdigest()


def file_size(path: Path) -> int:
    return path.stat().st_size if path.exists() else 0


def build_configs(args, rule_counts: list[int], temp_root: Path) -> list[dict]:
    configs: list[dict] = []
    for rules in rule_counts:
        data_dir = temp_root / f"rules-{rules}"
        data_dir.mkdir(parents=True, exist_ok=True)
        seed_rules(data_dir, rules, args.bin)
        configs.extend(
            [
                {
                    "name": f"correct-off-rules{rules}",
                    "family": "cli",
                    "rules": rules,
                    "command": [args.bin, "--data-dir", str(data_dir), "correct"],
                    "stdin": json.dumps(
                        {"v": 1, "mode": "off", "text": SAMPLE_TEXT}, ensure_ascii=False
                    ).encode(),
                    "expected_version": 1,
                },
                {
                    "name": f"correct-suggest-rules{rules}",
                    "family": "cli",
                    "rules": rules,
                    "command": [args.bin, "--data-dir", str(data_dir), "correct"],
                    "stdin": json.dumps(
                        {"v": 1, "mode": "suggest", "text": SAMPLE_TEXT}, ensure_ascii=False
                    ).encode(),
                    "expected_version": 1,
                },
                {
                    "name": f"correct-protect-rules{rules}",
                    "family": "cli",
                    "rules": rules,
                    "command": [args.bin, "--data-dir", str(data_dir), "correct"],
                    "stdin": json.dumps(
                        {"v": 1, "mode": "protect", "text": SAMPLE_TEXT}, ensure_ascii=False
                    ).encode(),
                    "expected_version": 1,
                },
                {
                    "name": f"nlp-suggest-off-rules{rules}",
                    "family": "experiment",
                    "rules": rules,
                    "command": [
                        args.nlp_bin,
                        "suggest",
                        "--data-dir",
                        str(data_dir),
                        "--config",
                        "off",
                    ],
                    "stdin": json.dumps({"v": 1, "text": SAMPLE_TEXT}, ensure_ascii=False).encode(),
                    "expected_version": 1,
                },
                {
                    "name": f"nlp-suggest-final-rules{rules}",
                    "family": "experiment",
                    "rules": rules,
                    "command": [
                        args.nlp_bin,
                        "suggest",
                        "--data-dir",
                        str(data_dir),
                        "--config",
                        "final",
                    ],
                    "stdin": json.dumps({"v": 1, "text": SAMPLE_TEXT}, ensure_ascii=False).encode(),
                    "expected_version": 1,
                },
                {
                    "name": f"nlp-suggest-extended-rules{rules}",
                    "family": "experiment",
                    "rules": rules,
                    "command": [
                        args.nlp_bin,
                        "suggest",
                        "--data-dir",
                        str(data_dir),
                        "--config",
                        "extended",
                    ],
                    "stdin": json.dumps({"v": 1, "text": SAMPLE_TEXT}, ensure_ascii=False).encode(),
                    "expected_version": 1,
                },
            ]
        )
    analyze_input = json.dumps(
        {"before": ANALYZE_BEFORE, "after": ANALYZE_AFTER}, ensure_ascii=False
    ).encode()
    lexicon = str(args.lexicon)
    analyze_specs = [
        ("analyze-a", [args.nlp_bin, "analyze", "--variant", "a"]),
        ("analyze-b", [args.nlp_bin, "analyze", "--variant", "b"]),
        (
            "analyze-c",
            [
                args.nlp_bin,
                "analyze",
                "--variant",
                "c",
                "--load-segmenter",
                "--lexicon",
                lexicon,
            ],
        ),
        (
            "analyze-d-nohmm",
            [
                args.jieba_compact,
                "analyze",
                "--load-segmenter",
                "--lexicon",
                lexicon,
            ],
        ),
        (
            "analyze-d-hmm",
            [
                args.jieba_compact,
                "analyze",
                "--hmm",
                "--load-segmenter",
                "--lexicon",
                lexicon,
            ],
        ),
        (
            "analyze-e-nohmm",
            [
                args.jieba_full,
                "analyze",
                "--load-segmenter",
                "--lexicon",
                lexicon,
            ],
        ),
        (
            "analyze-e-hmm",
            [
                args.jieba_full,
                "analyze",
                "--hmm",
                "--load-segmenter",
                "--lexicon",
                lexicon,
            ],
        ),
    ]
    for name, command in analyze_specs:
        configs.append(
            {
                "name": name,
                "family": "analyze",
                "rules": None,
                "command": command,
                "stdin": analyze_input,
                "expected_version": 1,
            }
        )
    return configs


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", default="target/release/s2t-memory")
    parser.add_argument(
        "--nlp-bin", default="experiments/memory-nlp/target/release/memory-nlp"
    )
    parser.add_argument(
        "--jieba-compact",
        default="experiments/memory-nlp/target/release/memory-nlp-jieba-compact",
    )
    parser.add_argument(
        "--jieba-full",
        default="experiments/memory-nlp/target/release/memory-nlp-jieba-full",
    )
    parser.add_argument("--lexicon", default="testdata/nlp/lexicon.json")
    parser.add_argument(
        "--embedded-resource",
        default="crates/memory-cli/resources/lexicon.json",
    )
    parser.add_argument("--iterations", type=int, default=100)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--timeout", type=float, default=0.5)
    parser.add_argument("--rules", default="0,100,1000")
    parser.add_argument("--out")
    args = parser.parse_args()

    for path in (
        args.bin,
        args.nlp_bin,
        args.jieba_compact,
        args.jieba_full,
        args.lexicon,
        args.embedded_resource,
    ):
        if not Path(path).exists():
            print(f"missing required binary/resource: {path}", file=sys.stderr)
            return 2
    rule_counts = [int(value) for value in args.rules.split(",") if value.strip()]
    env = bench_env()
    started = time.time()
    with tempfile.TemporaryDirectory(prefix="s2t-nlp-bench-") as temp_dir:
        temp_root = Path(temp_dir)
        configs = build_configs(args, rule_counts, temp_root)
        for config in configs:
            config["durations_ms"] = []
            config["rss_mib"] = []
            config["first_ms"] = None
            config["timeouts"] = 0
            config["errors"] = 0
            config["error_codes"] = {}

        # Interleave every configuration within each iteration to spread cache
        # and scheduling effects across variants and rule counts.
        for round_index in range(args.rounds):
            order = configs if round_index % 2 == 0 else list(reversed(configs))
            for iteration in range(args.iterations):
                for config in order:
                    code, elapsed, rss, stdout, stderr, timed_out = run_measured(
                        config["command"], config["stdin"], args.timeout, env
                    )
                    if config["first_ms"] is None:
                        config["first_ms"] = round(elapsed, 3)
                    sample = elapsed
                    if timed_out:
                        config["timeouts"] += 1
                        sample = args.timeout * 1000.0
                        config["errors"] += 1
                        config["error_codes"]["timeout"] = (
                            config["error_codes"].get("timeout", 0) + 1
                        )
                        config["durations_ms"].append(round(sample, 3))
                        config["rss_mib"].append(round(rss, 3))
                        continue
                    if code != 0:
                        config["errors"] += 1
                        code_name = f"exit_{code}"
                        config["error_codes"][code_name] = (
                            config["error_codes"].get(code_name, 0) + 1
                        )
                    else:
                        try:
                            payload = json.loads(stdout.decode("utf-8"))
                            if payload.get("v") != config["expected_version"]:
                                config["errors"] += 1
                                config["error_codes"]["unexpected_version"] = (
                                    config["error_codes"].get("unexpected_version", 0) + 1
                                )
                        except Exception:
                            config["errors"] += 1
                            config["error_codes"]["invalid_json"] = (
                                config["error_codes"].get("invalid_json", 0) + 1
                            )
                    config["durations_ms"].append(round(sample, 3))
                    config["rss_mib"].append(round(rss, 3))

        results = {}
        for config in configs:
            durations = config["durations_ms"]
            rss_values = config["rss_mib"]
            results[config["name"]] = {
                "family": config["family"],
                "rules": config["rules"],
                "runs": len(durations),
                "first_ms": config["first_ms"],
                "p50_ms": round(percentile(durations, 0.50), 3),
                "p95_ms": round(percentile(durations, 0.95), 3),
                "max_ms": round(max(durations) if durations else 0.0, 3),
                "peak_rss_mib": round(max(rss_values) if rss_values else 0.0, 3),
                "p50_rss_mib": round(percentile(rss_values, 0.50), 3),
                "timeouts": config["timeouts"],
                "errors": config["errors"],
                "error_codes": config["error_codes"],
            }

        resource_sizes = {
            "cli_binary_bytes": file_size(Path(args.bin)),
            "embedded_resource_source_bytes": file_size(Path(args.embedded_resource)),
            "experiment_binary_bytes": file_size(Path(args.nlp_bin)),
            "jieba_compact_bytes": file_size(Path(args.jieba_compact)),
            "jieba_full_bytes": file_size(Path(args.jieba_full)),
            "test_lexicon_bytes": file_size(Path(args.lexicon)),
        }

        report = {
            "version": 1,
            "kind": "lightweight-nlp-benchmark",
            "environment": {
                "platform": sys.platform,
                "os": platform.platform(),
                "cpu": cpu_model(),
                "rustc": rust_version(),
                "python": platform.python_version(),
                "iterations_per_config": args.iterations,
                "rounds": args.rounds,
                "timeout_s": args.timeout,
                "rule_counts": rule_counts,
                "sample_text_bytes": len(SAMPLE_TEXT.encode("utf-8")),
                "analyze_before_bytes": len(ANALYZE_BEFORE.encode("utf-8")),
                "analyze_after_bytes": len(ANALYZE_AFTER.encode("utf-8")),
                "lexicon_sha256": sha256_file(Path(args.lexicon)),
                "embedded_resource_sha256": sha256_file(
                    Path(args.embedded_resource)
                ),
                "cache_condition": "unspecified (warm filesystem/OS cache; not claimed as cold disk start)",
            },
            "resource_sizes": resource_sizes,
            "results": results,
            "duration_s": round(time.time() - started, 2),
        }
        text = json.dumps(report, ensure_ascii=False, indent=2) + "\n"
        if args.out:
            Path(args.out).parent.mkdir(parents=True, exist_ok=True)
            Path(args.out).write_text(text, encoding="utf-8")
        print(
            json.dumps(
                {
                    "ok": True,
                    "configs": len(results),
                    "runs": sum(item["runs"] for item in results.values()),
                    "duration_s": report["duration_s"],
                    "resource_sizes": resource_sizes,
                    "results": results,
                },
                ensure_ascii=False,
                indent=2,
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
