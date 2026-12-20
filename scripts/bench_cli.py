#!/usr/bin/env python3
"""Measure real release-binary latency with 0/100/1000/10000 active rules.

Each measurement launches a fresh s2t-memory process, runs the global
--data-dir init path (first launch), then N independent `correct` processes.
No body text is written to logs; only macro timings and counts are printed.
"""

import argparse
import json
import sqlite3
import subprocess
import tempfile
import time
from pathlib import Path


def init_data_dir(binary: str, data_dir: Path) -> None:
    proc = subprocess.run(
        [binary, "--data-dir", str(data_dir), "memory", "init"],
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
    )
    payload = json.loads(proc.stdout)
    assert payload.get("ok") is True, payload


def seed_rules(binary: str, data_dir: Path, count: int) -> None:
    init_data_dir(binary, data_dir)
    if count <= 0:
        return
    db_path = data_dir / "memory.sqlite3"
    conn = sqlite3.connect(db_path)
    try:
        with conn:
            rows = []
            for index in range(count):
                rows.append(
                    (
                        f"r-bench-{index:05d}",
                        "personal",
                        f"术语{index}",
                        f"Term{index}",
                        "active",
                        "manual",
                        1,
                        "2026-12-20T02:00:00Z",
                        "2026-12-20T02:00:00Z",
                    )
                )
            conn.executemany(
                "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                rows,
            )
    finally:
        conn.close()


def percentile(values, fraction):
    ordered = sorted(values)
    if not ordered:
        return 0.0
    index = int(round((len(ordered) - 1) * fraction))
    return ordered[index]


def measure(binary: str, data_dir: Path, iterations: int, timeout_s: float):
    request = json.dumps(
        {"v": 1, "text": "用术语42打开项目，用术语437打开文件。"}, ensure_ascii=False
    )
    command = [binary, "--data-dir", str(data_dir), "correct"]

    started = time.perf_counter()
    first = subprocess.run(
        command, input=request, capture_output=True, text=True, timeout=timeout_s
    )
    first_elapsed = (time.perf_counter() - started) * 1000.0
    if first.returncode != 0:
        raise RuntimeError(f"first correct failed: {first.stderr}")

    durations = []
    timeouts = 0
    errors = 0
    for _ in range(iterations):
        started = time.perf_counter()
        try:
            proc = subprocess.run(
                command, input=request, capture_output=True, text=True, timeout=timeout_s
            )
            elapsed = (time.perf_counter() - started) * 1000.0
            if proc.returncode != 0:
                errors += 1
            else:
                json.loads(proc.stdout)
                durations.append(elapsed)
        except subprocess.TimeoutExpired:
            timeouts += 1
    return {
        "first_ms": round(first_elapsed, 3),
        "p50_ms": round(percentile(durations, 0.50), 3),
        "p95_ms": round(percentile(durations, 0.95), 3),
        "max_ms": round(max(durations) if durations else 0.0, 3),
        "timeout_rate": round(timeouts / iterations, 4),
        "errors": errors,
        "runs": iterations,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", required=True)
    parser.add_argument("--iterations", type=int, default=50)
    parser.add_argument("--timeout", type=float, default=0.5)
    args = parser.parse_args()

    counts = [0, 100, 1000, 10000]
    print(f"binary={args.bin} iterations={args.iterations} timeout_ms={int(args.timeout*1000)}")
    print("rules\tfirst_ms\tp50_ms\tp95_ms\tmax_ms\ttimeout_rate\terrors")
    for count in counts:
        with tempfile.TemporaryDirectory(prefix="s2t-memory-bench-") as tmp:
            data_dir = Path(tmp) / "data"
            seed_rules(args.bin, data_dir, count)
            result = measure(args.bin, data_dir, args.iterations, args.timeout)
            print(
                f"{count}\t{result['first_ms']}\t{result['p50_ms']}\t{result['p95_ms']}\t"
                f"{result['max_ms']}\t{result['timeout_rate']}\t{result['errors']}"
            )


if __name__ == "__main__":
    main()
