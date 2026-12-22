#!/usr/bin/env python3
"""End-to-end CLI latency benchmark for match modes.

Each sample launches a fresh s2t-memory process against an isolated temporary
database (including DB read, matcher build, and JSON serialization). Warmup 20
and formal 200 samples are repeated for 3 rounds; 500 ms timeouts are retained
and any timeout in a forced group fails the benchmark.
"""
from __future__ import annotations

import argparse
import json
import math
import os
import resource
import shutil
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXED_NOW = "2026-12-22T02:00:00Z"
FIXED_GENERATION = "g-bench-match-mode"
TIMEOUT_SECONDS = 0.5
WARMUP = 20
FORMAL = 200
ROUNDS = 3
FORCED_RULE_COUNT = 1000
FORCED_COMPOSITIONS = ["exact", "mixed", "normalized"]
FORCED_INPUTS = ["short_zero", "short_one"]


def env_for() -> dict[str, str]:
    env = os.environ.copy()
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_RESOURCES_DIR", None)
    env["S2T_MEMORY_NOW"] = FIXED_NOW
    env["S2T_MEMORY_GENERATION"] = FIXED_GENERATION
    return env


def run_init(binary: str, data_dir: Path) -> None:
    proc = subprocess.run(
        [binary, "--data-dir", str(data_dir), "memory", "init"],
        text=True,
        capture_output=True,
        env=env_for(),
        timeout=30,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"init failed: {proc.stderr} {proc.stdout}")


def rule_for(index: int) -> tuple[str, str]:
    return f"Rule Term {index:04d}", f"Target{index:04d}"


def split_rule_for(index: int, baseline: bool) -> tuple[str, str]:
    letters = "".join(chr(97 + (index // (26 ** k)) % 26) for k in range(3))
    joined = f"Q{letters}"
    source = joined if baseline else f"{joined[0]} {joined[1:]}"
    return source, f"Target{index:04d}"


def seed_rules(
    binary: str,
    data_dir: Path,
    rule_count: int,
    composition: str,
    baseline: bool,
) -> None:
    run_init(binary, data_dir)
    db = data_dir / "memory.sqlite3"
    conn = sqlite3.connect(db)
    columns = [row[1] for row in conn.execute("PRAGMA table_info(rules)")]
    has_mode = "match_mode" in columns
    rows = []
    for index in range(rule_count):
        if composition == "split":
            source, target = split_rule_for(index, baseline)
        else:
            source, target = rule_for(index)
        if baseline:
            mode = "exact"
        elif composition == "split":
            mode = "normalized"
        elif composition == "exact":
            mode = "exact"
        elif composition == "normalized":
            mode = "normalized"
        else:
            mod = index % 4
            mode = "exact" if mod < 2 else ("case_insensitive" if mod == 2 else "normalized")
        if has_mode:
            rows.append(
                (
                    f"r-{index:06d}",
                    "personal",
                    source,
                    target,
                    "active",
                    "manual",
                    1,
                    FIXED_NOW,
                    FIXED_NOW,
                    mode,
                )
            )
        else:
            rows.append(
                (
                    f"r-{index:06d}",
                    "personal",
                    source,
                    target,
                    "active",
                    "manual",
                    1,
                    FIXED_NOW,
                    FIXED_NOW,
                )
            )
    if has_mode:
        conn.executemany(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at, match_mode)"
            " VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rows,
        )
    else:
        conn.executemany(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)"
            " VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rows,
        )
    conn.commit()
    conn.close()


def pad_ascii(prefix: str, suffix: str, total: int = 128) -> str:
    filler = "lorem ipsum dolor sit amet consectetur adipiscing elit "
    middle = ""
    while len(prefix) + len(middle) + len(suffix) < total:
        middle += filler
    base = prefix + middle + suffix
    base = base[:total]
    return base


def fill_ascii(seed: str, total: int) -> str:
    filler = "lorem ipsum dolor sit amet consectetur adipiscing elit " * 40
    if len(seed) > total:
        seed = seed[:total]
    result = seed + filler[: total - len(seed)]
    return result


def build_inputs(rule_count: int) -> dict[str, str]:
    hit_index = 42 if rule_count > 42 else 0
    source, _ = rule_for(hit_index)
    short_zero = fill_ascii("", 128)
    assert len(short_zero.encode("ascii")) == 128
    assert "Rule Term" not in short_zero
    short_one = fill_ascii("alpha " + source + " omega", 128)
    assert len(short_one.encode("ascii")) == 128
    assert short_one.count(source) == 1
    long_hits = " ".join(rule_for(i)[0] for i in range(1, min(13, rule_count)) if i % 2 == 1)
    long_paragraph = fill_ascii("intro " + long_hits + " ", 1024)
    high_hit = " ".join(rule_for(i)[0] for i in range(1, min(21, rule_count)) if i % 2 == 1)
    dense_prefix = ("Rule " * 25)[:128].ljust(128, "a")
    fw_source = "".join(
        chr(ord(c) + 0xFEE0) if c.isalnum() and c.isascii() else ("\u3000" if c == " " else c)
        for c in source
    )
    fullwidth = fill_ascii("start " + source + " " + fw_source + " end", 256)
    split_parts = []
    for i in range(min(40, rule_count)):
        joined, _ = split_rule_for(i, True)
        split_parts.extend([joined, f"{joined[0]} {joined[1:]}", f"{joined[0]}-{joined[1:]}", f"{joined[0]}  {joined[1:]}"])
    split_variants = fill_ascii("split " + " ".join(split_parts) + " end", 512)
    return {
        "split_variants": split_variants,
        "short_zero": short_zero,
        "short_one": short_one,
        "long_paragraph": long_paragraph,
        "high_hit": high_hit,
        "dense_prefix": dense_prefix,
        "fullwidth": fullwidth,
    }


def run_correct(binary: str, data_dir: Path, text: str, timeout: float = TIMEOUT_SECONDS,
                diagnostics: bool = False) -> tuple[float, bool]:
    payload = json.dumps({"v": 1, "mode": "off", "text": text}, ensure_ascii=False)
    if diagnostics:
        payload = json.dumps(
            {"v": 1, "mode": "off", "text": text, "diagnostics": True}, ensure_ascii=False
        )
    start = time.perf_counter()
    try:
        proc = subprocess.run(
            [binary, "--data-dir", str(data_dir), "correct"],
            input=payload,
            text=True,
            capture_output=True,
            env=env_for(),
            timeout=timeout,
        )
        elapsed = (time.perf_counter() - start) * 1000.0
        if proc.returncode != 0:
            raise RuntimeError(f"correct failed: {proc.stderr} {proc.stdout[:200]}")
        return elapsed, False
    except subprocess.TimeoutExpired:
        elapsed = timeout * 1000.0
        return elapsed, True


def percentile(sorted_values: list[float], p: float) -> float:
    if not sorted_values:
        return 0.0
    index = max(0, min(len(sorted_values) - 1, math.ceil(p / 100.0 * len(sorted_values)) - 1))
    return sorted_values[index]


def benchmark_group(
    binary: str, data_dir: Path, text: str, warmup: int, formal: int, rounds: int
) -> dict:
    round_results = []
    timeouts = 0
    for _ in range(rounds):
        for _ in range(warmup):
            _, timed_out = run_correct(binary, data_dir, text)
            if timed_out:
                timeouts += 1
        samples = []
        for _ in range(formal):
            elapsed, timed_out = run_correct(binary, data_dir, text)
            samples.append(elapsed)
            if timed_out:
                timeouts += 1
        samples.sort()
        round_results.append(
            {
                "p50": percentile(samples, 50),
                "p95": percentile(samples, 95),
                "p99": percentile(samples, 99),
                "max": max(samples),
                "timeouts": timeouts,
            }
        )
    return {"rounds": round_results, "timeouts": timeouts}


def count_candidates(binary: str, data_dir: Path, text: str) -> int | None:
    payload = json.dumps({"v": 1, "mode": "off", "text": text, "diagnostics": True}, ensure_ascii=False)
    proc = subprocess.run(
        [binary, "--data-dir", str(data_dir), "correct"],
        input=payload,
        text=True,
        capture_output=True,
        env=env_for(),
        timeout=5,
    )
    if proc.returncode != 0:
        return None
    try:
        data = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None
    if isinstance(data.get("diagnostics"), list):
        return len(data["diagnostics"])
    return None


def peak_rss_mb() -> float:
    return resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss / 1024.0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True)
    parser.add_argument("--bin", required=True)
    parser.add_argument("--rule-counts", default="100,1000,10000")
    parser.add_argument("--compositions", default="exact,mixed,normalized")
    parser.add_argument("--inputs", default="short_zero,short_one,long_paragraph,high_hit,dense_prefix,fullwidth")
    parser.add_argument("--stress-count", type=int, default=100000)
    parser.add_argument("--stress", action="store_true", help="also run 100,000-rule stress observation")
    parser.add_argument("--out", type=Path, default=None)
    args = parser.parse_args(argv)
    rule_counts = [int(x) for x in args.rule_counts.split(",") if x]
    compositions = [x for x in args.compositions.split(",") if x]
    input_names = [x for x in args.inputs.split(",") if x]
    if not Path(args.baseline).exists() or not Path(args.bin).exists():
        print("missing baseline or current binary", file=sys.stderr)
        return 2
    results = {}
    hard_failures = []
    with tempfile.TemporaryDirectory(prefix="s2t-match-mode-bench-") as td:
        base = Path(td)
        for count in rule_counts:
            inputs = build_inputs(count)
            for comp in compositions:
                if comp == "split":
                    label_specs = [
                        ("pre_confirm", args.bin, True, "split"),
                        ("confirmed_split", args.bin, False, "split"),
                    ]
                else:
                    label_specs = [
                        ("baseline_exact", args.baseline, True, "exact") if comp == "exact" else (None, args.baseline, True, comp),
                        ("current", args.bin, False, comp),
                    ]
                for label, binary, baseline, cname in label_specs:
                    if label is None:
                        continue
                    data_dir = base / f"{count}-{comp}-{label}"
                    seed_rules(binary, data_dir, count, cname, baseline)
                    key = f"{count}|{comp}|{label}"
                    group = {}
                    loop_inputs = list(input_names)
                    if comp == "split" and "split_variants" not in loop_inputs:
                        loop_inputs.append("split_variants")
                    for input_name in loop_inputs:
                        text = inputs[input_name]
                        timed = benchmark_group(binary, data_dir, text, WARMUP, FORMAL, ROUNDS)
                        timed["candidates"] = (
                            None if baseline else count_candidates(binary, data_dir, text)
                        )
                        timed["bytes"] = len(text.encode("utf-8"))
                        group[input_name] = timed
                    results[key] = group
        if args.stress:
            for comp in ["mixed"]:
                data_dir = base / f"{args.stress_count}-{comp}-current"
                seed_rules(args.bin, data_dir, args.stress_count, comp, False)
                inputs = build_inputs(args.stress_count)
                group = {}
                for input_name in ["short_zero", "short_one"]:
                    timed = benchmark_group(args.bin, data_dir, inputs[input_name], WARMUP, FORMAL, ROUNDS)
                    timed["candidates"] = count_candidates(args.bin, data_dir, inputs[input_name])
                    group[input_name] = timed
                results[f"{args.stress_count}|stress|current"] = group
        rss_mb = peak_rss_mb()
    # Hard gate checks.
    for comp in FORCED_COMPOSITIONS:
        if comp not in compositions or FORCED_RULE_COUNT not in rule_counts:
            continue
        for input_name in FORCED_INPUTS:
            key = f"{FORCED_RULE_COUNT}|{comp}|current"
            group = results.get(key, {})
            entry = group.get(input_name)
            if not entry:
                hard_failures.append(f"missing_group:{comp}/{input_name}")
                continue
            for idx, rnd in enumerate(entry["rounds"]):
                if rnd["timeouts"] > 0:
                    hard_failures.append(f"timeout:{comp}/{input_name}/round{idx}")
                if rnd["p95"] > 50.0:
                    hard_failures.append(
                        f"p95:{comp}/{input_name}/round{idx}={rnd['p95']:.2f}ms>50ms"
                    )
    if FORCED_RULE_COUNT in rule_counts and "split" in compositions:
        for input_name in input_names if "split_variants" in input_names else [*input_names, "split_variants"]:
            entry = results.get(f"{FORCED_RULE_COUNT}|split|confirmed_split", {}).get(input_name)
            if not entry:
                hard_failures.append(f"missing_group:split/confirmed_split/{input_name}")
                continue
            for idx, rnd in enumerate(entry["rounds"]):
                if rnd["timeouts"] > 0:
                    hard_failures.append(f"timeout:split/{input_name}/round{idx}")
                if rnd["p95"] > 50.0:
                    hard_failures.append(f"p95:split/{input_name}/round{idx}={rnd['p95']:.2f}ms>50ms")
    # All-exact regression vs baseline for 1000 rules short inputs.
    if FORCED_RULE_COUNT in rule_counts and "exact" in compositions:
        for input_name in FORCED_INPUTS:
            new_group = results.get(f"{FORCED_RULE_COUNT}|exact|current", {})
            base_group = results.get(f"{FORCED_RULE_COUNT}|exact|baseline_exact", {})
            if input_name in new_group and input_name in base_group:
                new_p50 = statistics.median(r["p50"] for r in new_group[input_name]["rounds"])
                base_p50 = statistics.median(r["p50"] for r in base_group[input_name]["rounds"])
                if base_p50 > 0 and new_p50 > base_p50 * 1.10:
                    hard_failures.append(
                        f"exact_regression:{input_name}:median_p50={new_p50:.2f}ms>"
                        f"{base_p50 * 1.10:.2f}ms (baseline {base_p50:.2f}ms)"
                    )
    report = {
        "ok": not hard_failures,
        "hard_failures": hard_failures,
        "baseline_binary": args.baseline,
        "current_binary": args.bin,
        "baseline_bytes": os.path.getsize(args.baseline),
        "current_bytes": os.path.getsize(args.bin),
        "peak_child_rss_mb": rss_mb,
        "results": results,
    }
    if args.out:
        args.out.write_text(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True), encoding="utf-8")
    # Print concise summary table.
    print(json.dumps({"ok": report["ok"], "hard_failures": hard_failures,
                      "baseline_bytes": report["baseline_bytes"],
                      "current_bytes": report["current_bytes"],
                      "peak_child_rss_mb": rss_mb}, ensure_ascii=False))
    for key in sorted(results):
        for input_name, entry in results[key].items():
            p95s = [round(r["p95"], 3) for r in entry["rounds"]]
            p50s = [round(r["p50"], 3) for r in entry["rounds"]]
            print(
                f"{key} {input_name} p50={p50s} p95={p95s} timeouts={entry['timeouts']} "
                f"candidates={entry['candidates']}"
            )
    if not report["ok"]:
        print("bench_match_mode: hard gate failed", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
