#!/usr/bin/env python3
"""Qualification and process benchmarks for optional term-suggestion enhancements.

All inputs are synthetic fixtures from testdata/learning/term-suggestions.json.
The script never touches the platform default data directory.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import selectors
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOW = "2026-12-20T02:01:00Z"
CREATED_AT = "2026-12-20T02:00:00Z"
SHORT_TEXT = "配置扭维姆时先检查插件列表（基准输入）。"
MEDIUM_TEXT = "配置术语00001和术语00100时检查插件列表，然后保存文档并核对接口说明。" * 2
LONG_TEXT = "配置术语00001时检查插件列表，" + "随后保存文档核对接口并记录版本。" * 27
EMPTY_TEXT = ""

QUALITY = ["unicode", "pinyin", "spelling"]
ALL = ["unicode", "pinyin", "spelling", "index"]


def bench_env() -> dict[str, str]:
    env = dict(os.environ)
    env["S2T_MEMORY_NOW"] = NOW
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_GENERATION", None)
    env.pop("S2T_MEMORY_RESOURCES_DIR", None)
    return env


def run_process(
    command: list[str], stdin_text: str, env: dict[str, str], timeout: float = 30.0
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        command,
        input=stdin_text,
        text=True,
        capture_output=True,
        env=env,
        timeout=timeout,
    )


def run_measured(
    command: list[str], stdin_bytes: bytes, timeout_s: float, env: dict[str, str]
) -> tuple[int, float, float, bytes, bytes, bool]:
    """Run one fresh process; return code, elapsed ms, peak RSS MiB, out, err, timeout."""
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


def replay(
    replay_bin: Path,
    dataset: Path,
    split: str,
    enhance: list[str],
    *,
    extra: list[str] | None = None,
) -> dict:
    command = [
        str(replay_bin),
        "--dataset",
        str(dataset),
        "--split",
        split,
    ]
    if enhance:
        command += ["--enhance", ",".join(enhance)]
    if extra:
        command += extra
    proc = run_process(command, "", bench_env())
    if proc.returncode != 0:
        raise RuntimeError(f"replay failed: {command}: {proc.stderr}")
    return json.loads(proc.stdout)


def split_summary(report: dict, split: str) -> dict:
    split_report = report["splits"][split]
    channels = split_report["channels"]
    return {
        "channels": channels,
        "returned_suggestions": split_report["returned_suggestions"],
        "correct_returned": split_report["correct_returned"],
        "precision": split_report["precision"],
        "negative_interference": channels["negative"]["interference_sentences"],
        "safety_violations": {
            key: channels[key]["interference_sentences"]
            for key in ("protected", "paused", "rejected", "disabled", "ambiguity")
        },
    }


def offline_qualification(replay_bin: Path, dataset: Path) -> dict:
    combos = {
        "off": [],
        "unicode": ["unicode"],
        "pinyin": ["pinyin"],
        "spelling": ["spelling"],
        "index": ["index"],
        "quality": QUALITY,
        "all": ALL,
        "without_unicode": ["pinyin", "spelling", "index"],
        "without_pinyin": ["unicode", "spelling", "index"],
        "without_spelling": ["unicode", "pinyin", "index"],
    }
    reports = {}
    summaries = {}
    for split in ("validation", "test"):
        for name, combo in combos.items():
            report = replay(replay_bin, dataset, split, combo)
            reports[(split, name)] = report
            summaries.setdefault(split, {})[name] = split_summary(report, split)

    test = summaries["test"]
    off_channels = test["off"]["channels"]

    criteria: dict[str, dict] = {}
    single_items = {
        "unicode": "normalization",
        "pinyin": "pinyin",
        "spelling": "spelling",
    }
    for feature, channel in single_items.items():
        delta = test[feature]["channels"][channel]["correct"] - off_channels[channel]["correct"]
        others = {
            ch: test[feature]["channels"][ch]["correct"] - off_channels[ch]["correct"]
            for ch in single_items.values()
            if ch != channel
        }
        criteria[f"single_item_{feature}"] = {
            "pass": delta >= 8 and all(delta_other >= 0 for delta_other in others.values()),
            "delta_correct": delta,
            "other_channel_deltas": others,
        }

    quality_total = sum(
        test["quality"]["channels"][ch]["correct"] for ch in single_items.values()
    )
    off_total = sum(off_channels[ch]["correct"] for ch in single_items.values())
    criteria["combined_quality_net_gain"] = {
        "pass": quality_total > off_total,
        "quality_correct": quality_total,
        "off_correct": off_total,
        "delta": quality_total - off_total,
        "expected_combined_cases": 450,
    }
    criteria["index_only_identical"] = {
        "pass": reports[("test", "index")] == reports[("test", "off")],
    }
    criteria["all_equals_quality"] = {
        "pass": reports[("test", "quality")] == reports[("test", "all")],
    }
    for name, feature, channel in (
        ("without_unicode", "unicode", "normalization"),
        ("without_pinyin", "pinyin", "pinyin"),
        ("without_spelling", "spelling", "spelling"),
    ):
        lost = (
            test["quality"]["channels"][channel]["correct"]
            - test[name]["channels"][channel]["correct"]
        )
        criteria[f"removal_loss_{feature}"] = {"pass": lost >= 8, "lost_correct": lost}

    interference = test["quality"]["negative_interference"]
    criteria["negative_interference"] = {
        "pass": interference <= 3 and interference <= test["off"]["negative_interference"],
        "interference_sentences": interference,
        "off_interference_sentences": test["off"]["negative_interference"],
        "precision": test["quality"]["precision"],
        "returned_suggestions": test["quality"]["returned_suggestions"],
        "correct_returned": test["quality"]["correct_returned"],
    }
    safety_violations = test["quality"]["safety_violations"]
    safety_validation = summaries["validation"]["quality"]["safety_violations"]
    criteria["safety_zero"] = {
        "pass": all(v == 0 for v in safety_violations.values())
        and all(v == 0 for v in safety_validation.values()),
        "test": safety_violations,
        "validation": safety_validation,
    }

    # Parameter experiments on validation (and test as a report only).
    experiments: dict[str, dict] = {}
    unicode_modes = {}
    for mode in ("nfc", "width"):
        report = replay(
            replay_bin,
            dataset,
            "validation",
            ["unicode"],
            extra=["--unicode-mode", mode],
        )
        unicode_modes[mode] = split_summary(report, "validation")["channels"]["normalization"]
    experiments["unicode_modes_validation"] = unicode_modes
    pinyin_modes = {}
    for mode in ("homophone", "tone", "near", "all"):
        report = replay(
            replay_bin,
            dataset,
            "validation",
            ["pinyin"],
            extra=["--pinyin-modes", mode],
        )
        pinyin_modes[mode] = split_summary(report, "validation")["channels"]["pinyin"]
    experiments["pinyin_modes_validation"] = pinyin_modes
    spelling_validation = {}
    for distance in (1, 2):
        for threshold in ("0.65", "0.75", "0.85"):
            report = replay(
                replay_bin,
                dataset,
                "validation",
                ["spelling"],
                extra=["--spelling-distance", str(distance), "--spelling-min-similarity", threshold],
            )
            entry = split_summary(report, "validation")
            spelling_validation[f"d{distance}_s{threshold}"] = {
                "correct": entry["channels"]["spelling"]["correct"],
                "total": entry["channels"]["spelling"]["total"],
                "negative_interference": entry["negative_interference"],
            }
    experiments["spelling_validation"] = spelling_validation
    score_modes = {}
    for mode in ("similarity", "fixed"):
        report = replay(
            replay_bin,
            dataset,
            "validation",
            QUALITY,
            extra=["--score-mode", mode],
        )
        entry = split_summary(report, "validation")
        score_modes[mode] = {
            "normalization": entry["channels"]["normalization"]["correct"],
            "pinyin": entry["channels"]["pinyin"]["correct"],
            "spelling": entry["channels"]["spelling"]["correct"],
            "negative_interference": entry["negative_interference"],
        }
    experiments["score_modes_validation"] = score_modes

    return {
        "validation": summaries["validation"],
        "test": test,
        "criteria": criteria,
        "experiments": experiments,
    }


def seed_rules(binary: Path, data_dir: Path, count: int) -> None:
    env = bench_env()
    init = run_process([str(binary), "--data-dir", str(data_dir), "memory", "init"], "", env)
    if init.returncode != 0:
        raise RuntimeError(f"memory init failed: {init.stderr}")
    conn = sqlite3.connect(data_dir / "memory.sqlite3")
    try:
        with conn:
            rows = []
            metas = []
            for index in range(count):
                rule_id = f"r-term-bench-{index:05d}"
                if index == 0:
                    source, target = "牛维姆", "Neovim"
                else:
                    source, target = f"术语{index:05d}", f"Term{index:05d}"
                rows.append(
                    (
                        rule_id,
                        "personal",
                        source,
                        target,
                        "active",
                        "manual",
                        1,
                        CREATED_AT,
                        CREATED_AT,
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


def setup_capabilities(binary: Path) -> list[str]:
    proc = run_process([str(binary), "setup"], "", bench_env())
    if proc.returncode != 0:
        return []
    return json.loads(proc.stdout)["setup"]["enhancement"]["enhance_options"]


def request_bytes(mode: str, text: str) -> bytes:
    return json.dumps({"v": 1, "mode": mode, "text": text}, ensure_ascii=False).encode("utf-8")


def measure_samples(
    binary: Path,
    data_dir: Path,
    mode: str,
    enhance: list[str] | None,
    texts: dict[str, str],
    iterations: int,
    rounds: int,
    timeout: float,
) -> dict:
    env = bench_env()
    command = [str(binary), "--data-dir", str(data_dir), "correct"]
    if enhance:
        command += ["--enhance", ",".join(enhance)]
    samples: dict[str, list[float]] = {name: [] for name in texts}
    peak_rss: list[float] = []
    outputs: dict[str, bytes] = {}
    errors: list[dict] = []
    for _round in range(rounds):
        for _ in range(iterations):
            for name, text in texts.items():
                code, elapsed_ms, rss, out, err, timed_out = run_measured(
                    command, request_bytes(mode, text), timeout, env
                )
                samples[name].append(elapsed_ms)
                peak_rss.append(rss)
                if code != 0 or timed_out:
                    errors.append(
                        {
                            "text": name,
                            "code": code,
                            "timeout": timed_out,
                            "stderr": err.decode("utf-8", "replace")[:200],
                        }
                    )
                else:
                    outputs.setdefault(name, out)
    all_latency = [value for values in samples.values() for value in values]
    per_text = {}
    for name, values in samples.items():
        per_text[name] = {
            "p50_ms": percentile(values, 0.50),
            "p95_ms": percentile(values, 0.95),
            "max_ms": max(values) if values else 0.0,
        }
    return {
        "samples": len(all_latency),
        "p50_ms": percentile(all_latency, 0.50),
        "p95_ms": percentile(all_latency, 0.95),
        "max_ms": max(all_latency) if all_latency else 0.0,
        "peak_rss_mib_max": max(peak_rss) if peak_rss else 0.0,
        "per_text": per_text,
        "errors": errors,
        "outputs": outputs,
    }


def performance_benchmark(
    binary: Path,
    baseline_bin: Path | None,
    experimental_bin: Path | None,
    rules: int,
    iterations: int,
    rounds: int,
    large_rules: int,
    large_iterations: int,
    timeout: float,
) -> dict:
    capabilities = setup_capabilities(binary)
    quality = [name for name in QUALITY if name in capabilities]
    texts = {"empty": EMPTY_TEXT, "short": SHORT_TEXT, "medium": MEDIUM_TEXT, "long": LONG_TEXT}
    result: dict = {"capabilities": capabilities, "texts_graphemes": {k: len(v) for k, v in texts.items()}}
    with tempfile.TemporaryDirectory(prefix="s2t-term-bench-") as temp:
        temp_path = Path(temp)
        data_dir = temp_path / f"rules-{rules}"
        data_dir.mkdir()
        seed_rules(binary, data_dir, rules)
        exact = measure_samples(binary, data_dir, "off", None, texts, iterations, rounds, timeout)
        baseline = measure_samples(binary, data_dir, "suggest", None, texts, iterations, rounds, timeout)
        quality_result = measure_samples(
            binary, data_dir, "suggest", quality, texts, iterations, rounds, timeout
        )
        result["interaction_rules"] = rules
        result["iterations"] = iterations
        result["rounds"] = rounds
        result["exact_off"] = {k: v for k, v in exact.items() if k != "outputs"}
        result["suggest_baseline"] = {k: v for k, v in baseline.items() if k != "outputs"}
        result["suggest_quality"] = {k: v for k, v in quality_result.items() if k != "outputs"}
        result["quality_options"] = quality
        result["suggest_enabled_added_ms"] = (
            quality_result["p95_ms"] - baseline["p95_ms"]
        )
        result["latency_criteria"] = {
            "exact_p95_le_50ms": exact["p95_ms"] <= 50.0,
            "suggest_p95_le_50ms": quality_result["p95_ms"] <= 50.0,
            "enhancement_increment_le_5ms": (
                quality_result["p95_ms"] - baseline["p95_ms"]
            )
            <= 5.0,
        }
        result["suggest_ideq_idempotent"] = all(
            quality_result["outputs"].get(name) is not None
            for name in texts
        )
        # Read-only parity for index experiment on the same snapshot.
        if "index" in capabilities:
            index_baseline = measure_samples(
                binary, data_dir, "suggest", None, {"short": SHORT_TEXT}, min(iterations, 30), rounds, timeout
            )
            index_result = measure_samples(
                binary, data_dir, "suggest", ["index"], {"short": SHORT_TEXT}, min(iterations, 30), rounds, timeout
            )
            result["index_short"] = {
                "legacy_p95_ms": index_baseline["p95_ms"],
                "index_p95_ms": index_result["p95_ms"],
                "json_identical": index_baseline["outputs"] == index_result["outputs"],
            }

    # Large vocabulary scan experiment (reproducible with an experimental build).
    scan_binary = experimental_bin or binary
    scan_caps = setup_capabilities(scan_binary)
    if "index" in scan_caps:
        with tempfile.TemporaryDirectory(prefix="s2t-term-scan-") as temp:
            temp_path = Path(temp)
            large_dir = temp_path / f"rules-{large_rules}"
            large_dir.mkdir()
            seed_rules(scan_binary, large_dir, large_rules)
            large_texts = {"short": SHORT_TEXT, "long": LONG_TEXT}
            legacy = measure_samples(
                scan_binary, large_dir, "suggest", None, large_texts, large_iterations, 1, timeout
            )
            indexed = measure_samples(
                scan_binary, large_dir, "suggest", ["index"], large_texts, large_iterations, 1, timeout
            )
            reduction = (
                (legacy["p95_ms"] - indexed["p95_ms"]) / legacy["p95_ms"]
                if legacy["p95_ms"]
                else 0.0
            )
            result["index_large"] = {
                "rules": large_rules,
                "iterations": large_iterations,
                "legacy_p95_ms": legacy["p95_ms"],
                "index_p95_ms": indexed["p95_ms"],
                "p95_reduction_ratio": reduction,
                "json_identical": legacy["outputs"] == indexed["outputs"],
                "passes_10pct": reduction >= 0.10 and legacy["outputs"] == indexed["outputs"],
            }

    if baseline_bin and baseline_bin.exists():
        result["resources"] = {
            "baseline_binary_bytes": baseline_bin.stat().st_size,
            "enhanced_binary_bytes": binary.stat().st_size,
            "binary_increment_bytes": binary.stat().st_size - baseline_bin.stat().st_size,
            "binary_increment_mib": (binary.stat().st_size - baseline_bin.stat().st_size)
            / (1024.0 * 1024.0),
            "baseline_sha256": sha256_file(baseline_bin),
            "enhanced_sha256": sha256_file(binary),
        }
        # Measure peak RSS on the same 1000-rule short request.
        with tempfile.TemporaryDirectory(prefix="s2t-term-rss-") as temp:
            temp_path = Path(temp)
            rss_dir = temp_path / "rules-1000"
            rss_dir.mkdir()
            seed_rules(binary, rss_dir, 1000)
            base_texts = {"short": SHORT_TEXT}
            base_rss = measure_samples(
                baseline_bin, rss_dir, "suggest", None, base_texts, 20, 1, timeout
            )
            enh_rss = measure_samples(
                binary, rss_dir, "suggest", quality, base_texts, 20, 1, timeout
            )
            result["resources"]["baseline_peak_rss_mib"] = base_rss["peak_rss_mib_max"]
            result["resources"]["enhanced_peak_rss_mib"] = enh_rss["peak_rss_mib_max"]
            result["resources"]["rss_increment_mib"] = (
                enh_rss["peak_rss_mib_max"] - base_rss["peak_rss_mib_max"]
            )
            result["resources"]["criteria"] = {
                "binary_increment_le_2mib": result["resources"]["binary_increment_mib"] <= 2.0,
                "peak_rss_increment_le_8mib": result["resources"]["rss_increment_mib"] <= 8.0,
            }
    return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--replay-bin",
        type=Path,
        default=ROOT / "target/release/examples/replay_terms",
    )
    parser.add_argument(
        "--bin",
        type=Path,
        default=ROOT / "target/release/s2t-memory",
    )
    parser.add_argument(
        "--baseline-bin",
        type=Path,
        default=None,
        help="same-version release binary built without enhancement features",
    )
    parser.add_argument(
        "--experimental-bin",
        type=Path,
        default=None,
        help="optional binary including the experimental index feature",
    )
    parser.add_argument(
        "--dataset",
        type=Path,
        default=ROOT / "testdata/learning/term-suggestions.json",
    )
    parser.add_argument("--offline-only", action="store_true")
    parser.add_argument("--skip-offline", action="store_true")
    parser.add_argument("--rules", type=int, default=1000)
    parser.add_argument("--iterations", type=int, default=100)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--large-rules", type=int, default=10000)
    parser.add_argument("--large-iterations", type=int, default=10)
    parser.add_argument("--timeout", type=float, default=20.0)
    parser.add_argument("--out", type=Path, default=None)
    args = parser.parse_args(argv)
    report: dict = {
        "environment": {
            "platform": platform.platform(),
            "cpu": cpu_model(),
            "rustc": rust_version(),
            "python": platform.python_version(),
            "time_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "dataset_sha256": sha256_file(args.dataset),
        }
    }
    try:
        if not args.skip_offline:
            report["offline"] = offline_qualification(args.replay_bin, args.dataset)
        if not args.offline_only:
            report["performance"] = performance_benchmark(
                args.bin,
                args.baseline_bin,
                args.experimental_bin,
                args.rules,
                args.iterations,
                args.rounds,
                args.large_rules,
                args.large_iterations,
                args.timeout,
            )
    except Exception as exc:  # pragma: no cover - CLI surface
        print(f"bench_term_suggestions: {exc}", file=sys.stderr)
        return 2
    text = json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True)
    if args.out:
        args.out.write_text(text + "\n", encoding="utf-8")
    offline = report.get("offline", {})
    if offline:
        criteria = offline.get("criteria", {})
        failed = [name for name, value in criteria.items() if not value.get("pass")]
        print(
            json.dumps(
                {
                    "offline_criteria_pass": not failed,
                    "failed": failed,
                },
                ensure_ascii=False,
            )
        )
    if "performance" in report:
        perf = report["performance"]
        print(
            json.dumps(
                {
                    "interaction_p95_ms": {
                        "exact": perf["exact_off"]["p95_ms"],
                        "suggest": perf["suggest_quality"]["p95_ms"],
                    },
                    "latency_criteria": perf["latency_criteria"],
                    "index_large": perf.get("index_large"),
                    "resources": perf.get("resources", {}).get("criteria"),
                },
                ensure_ascii=False,
            )
        )
    if not args.out:
        print(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
