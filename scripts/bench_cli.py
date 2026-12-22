#!/usr/bin/env python3
"""Measure real release-binary latency for correct and learn.

Correct measurements use fresh s2t-memory processes with 0/100/1000/10000
active rules. Learn measurements use schema 6 in shadow mode with 1000 active
rules and 5000 synthetic observations, then one concurrent learn batch to
observe SQLite write-lock contention. No body text is written to logs; only
synthetic fixture text, timings, and counts are printed.
"""

import argparse
import json
import os
import sqlite3
import subprocess
import tempfile
import time
from pathlib import Path

BENCH_NOW = "2026-12-20T02:01:00Z"
BENCH_CREATED_AT = "2026-12-20T02:00:00Z"


def bench_env():
    env = dict(__import__("os").environ)
    env["S2T_MEMORY_NOW"] = BENCH_NOW
    env.pop("S2T_MEMORY_DATA_DIR", None)
    env.pop("S2T_MEMORY_GENERATION", None)
    return env


def init_data_dir(binary: str, data_dir: Path) -> dict:
    proc = subprocess.run(
        [binary, "--data-dir", str(data_dir), "memory", "init"],
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
        env=bench_env(),
    )
    payload = json.loads(proc.stdout)
    assert payload.get("ok") is True, payload
    return payload


def set_policy_shadow(binary: str, data_dir: Path) -> None:
    subprocess.run(
        [binary, "--data-dir", str(data_dir), "memory", "policy", "--mode", "shadow"],
        capture_output=True,
        text=True,
        timeout=10,
        check=True,
        env=bench_env(),
    )


def seed_rules(binary: str, data_dir: Path, count: int) -> dict:
    payload = init_data_dir(binary, data_dir)
    if count <= 0:
        return payload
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
                        BENCH_CREATED_AT,
                        BENCH_CREATED_AT,
                    )
                )
            conn.executemany(
                "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                rows,
            )
            conn.executemany(
                "INSERT INTO rule_meta(rule_id, confirmed_revision) VALUES (?, 1)",
                [(f"r-bench-{index:05d}",) for index in range(count)],
            )
    finally:
        conn.close()
    return payload


def seed_observations(data_dir: Path, count: int) -> None:
    db_path = data_dir / "memory.sqlite3"
    day = BENCH_NOW[:10]
    conn = sqlite3.connect(db_path)
    try:
        with conn:
            commits = []
            observations = []
            for index in range(count):
                utterance = f"bench-obs-u-{index:05d}"
                commits.append((f"bench-obs-e-{index:05d}", utterance, BENCH_NOW))
                observations.append(
                    (
                        "personal",
                        f"术语{index}",
                        f"Term{index}",
                        utterance,
                        "term_like" if index <= 42 else "latin_near",
                        1,
                        1,
                        BENCH_NOW,
                        day,
                    )
                )
            conn.executemany(
                "INSERT INTO commits(event_id, utterance_id, committed_at) VALUES (?, ?, ?)",
                commits,
            )
            conn.executemany(
                "INSERT INTO observations(scope, source, target, utterance_id, category, "
                "occurrences, feature_version, received_at, received_date) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                observations,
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
        command,
        input=request,
        capture_output=True,
        text=True,
        timeout=timeout_s,
        env=bench_env(),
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
                command,
                input=request,
                capture_output=True,
                text=True,
                timeout=timeout_s,
                env=bench_env(),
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


def learn_request(generation: str, event_id: str, utterance_id: str) -> str:
    return json.dumps(
        {
            "v": 1,
            "event_id": event_id,
            "created_at": BENCH_CREATED_AT,
            "utterance_id": utterance_id,
            "db_generation": generation,
            "segments": [
                {
                    "stage": "asr",
                    "before": "用术语42打开",
                    "after": "用Term42打开",
                    "applied": [],
                }
            ],
        },
        ensure_ascii=False,
    )


def measure_learn(
    binary: str, data_dir: Path, generation: str, iterations: int, timeout_s: float
):
    command = [binary, "--data-dir", str(data_dir), "learn"]
    started = time.perf_counter()
    first = subprocess.run(
        command,
        input=learn_request(generation, "bench-learn-first", "bench-learn-u-first"),
        capture_output=True,
        text=True,
        timeout=timeout_s,
        env=bench_env(),
    )
    first_elapsed = (time.perf_counter() - started) * 1000.0
    if first.returncode != 0:
        raise RuntimeError(f"first learn failed: {first.stderr}")

    durations = []
    timeouts = 0
    errors = 0
    for index in range(iterations):
        started = time.perf_counter()
        try:
            proc = subprocess.run(
                command,
                input=learn_request(
                    generation,
                    f"bench-learn-e-{index:05d}",
                    f"bench-learn-u-{index:05d}",
                ),
                capture_output=True,
                text=True,
                timeout=timeout_s,
                env=bench_env(),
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


def concurrent_learn(
    binary: str, data_dir: Path, generation: str, concurrency: int, timeout_s: float
):
    command = [binary, "--data-dir", str(data_dir), "learn"]
    started = time.perf_counter()
    processes = []
    for index in range(concurrency):
        proc = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=bench_env(),
        )
        processes.append((proc, index))
    failures = 0
    lock_errors = 0
    for proc, index in processes:
        try:
            stdout, _stderr = proc.communicate(
                learn_request(
                    generation,
                    f"bench-concurrent-e-{index:05d}",
                    f"bench-concurrent-u-{index:05d}",
                ),
                timeout=timeout_s,
            )
            if proc.returncode != 0:
                failures += 1
                try:
                    code = json.loads(stdout)["error"]["code"]
                    if code in ("db_error", "busy", "locked"):
                        lock_errors += 1
                except Exception:
                    pass
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            failures += 1
    elapsed = (time.perf_counter() - started) * 1000.0
    return {
        "elapsed_ms": round(elapsed, 3),
        "failures": failures,
        "lock_errors": lock_errors,
        "concurrency": concurrency,
    }


def seed_dictionary(binary: str, data_dir: Path, count: int) -> None:
    if count <= 0:
        return
    terms = []
    first_target = "DictTerm00000"
    terms.append(
        {
            "target": first_target,
            "aliases": ["词典术语42"],
            "source_type": "project",
        }
    )
    for index in range(1, count - 1):
        terms.append(
            {
                "target": f"DictTerm{index:05d}",
                "aliases": None,
                "source_type": "project",
            }
        )
    assert len(terms) + 1 == count
    path = data_dir.parent / f"dictionary-{count}.json"
    path.write_text(
        json.dumps(
            {
                "kind": "s2t-memory-dictionary",
                "format_version": 1,
                "source": "synthetic:bench",
                "license": "MIT",
                "terms": terms,
            },
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )
    base = [binary, "--data-dir", str(data_dir), "memory", "dictionary", "import"]
    preview = subprocess.run(
        [
            *base,
            "--input",
            str(path),
            "--format",
            "json",
            "--name",
            "bench",
            "--scope",
            "personal",
        ],
        capture_output=True,
        text=True,
        timeout=60,
        check=True,
        env=bench_env(),
    )
    token = json.loads(preview.stdout)["preview_token"]
    subprocess.run(
        [
            *base,
            "--input",
            str(path),
            "--format",
            "json",
            "--name",
            "bench",
            "--scope",
            "personal",
            "--apply",
            "--preview-token",
            token,
        ],
        capture_output=True,
        text=True,
        timeout=120,
        check=True,
        env=bench_env(),
    )


def run_with_rusage(binary: str, data_dir: Path, request: str, timeout_s: float):
    io_dir = data_dir.parent / "io"
    io_dir.mkdir(exist_ok=True)
    in_path = io_dir / "stdin.json"
    out_path = io_dir / "stdout.json"
    err_path = io_dir / "stderr.txt"
    in_path.write_text(request, encoding="utf-8")
    out_handle = open(out_path, "wb")
    err_handle = open(err_path, "wb")
    in_handle = open(in_path, "rb")
    try:
        command = [binary, "--data-dir", str(data_dir), "correct"]
        started = time.perf_counter()
        pid = os.posix_spawn(
            command[0],
            command,
            bench_env(),
            file_actions=[
                (os.POSIX_SPAWN_DUP2, in_handle.fileno(), 0),
                (os.POSIX_SPAWN_DUP2, out_handle.fileno(), 1),
                (os.POSIX_SPAWN_DUP2, err_handle.fileno(), 2),
            ],
        )
        timed_out = False
        while True:
            waited_pid, status, rusage = os.wait4(pid, os.WNOHANG)
            if waited_pid == pid:
                break
            if time.perf_counter() - started > timeout_s:
                timed_out = True
                try:
                    os.kill(pid, 9)
                except OSError:
                    pass
                _, status, rusage = os.wait4(pid, 0)
                break
            time.sleep(0.0005)
        elapsed = (time.perf_counter() - started) * 1000.0
        exit_code = os.waitstatus_to_exitcode(status)
        return elapsed, exit_code, rusage.ru_maxrss, timed_out
    finally:
        in_handle.close()
        out_handle.close()
        err_handle.close()


def measure_dictionary(binary: str, data_dir: Path, iterations: int, timeout_s: float):
    request = json.dumps(
        {"v": 1, "text": "用术语42打开项目，配置词典术语42时检查插件。"},
        ensure_ascii=False,
    )
    run_with_rusage(binary, data_dir, request, timeout_s)
    durations = []
    rss_values = []
    timeouts = 0
    errors = 0
    for _ in range(iterations):
        elapsed, exit_code, maxrss, timed_out = run_with_rusage(
            binary, data_dir, request, timeout_s
        )
        if timed_out:
            timeouts += 1
            continue
        if exit_code != 0:
            errors += 1
            continue
        durations.append(elapsed)
        rss_values.append(maxrss)
    return {
        "p50_ms": round(percentile(durations, 0.50), 3),
        "p95_ms": round(percentile(durations, 0.95), 3),
        "p99_ms": round(percentile(durations, 0.99), 3),
        "max_ms": round(max(durations) if durations else 0.0, 3),
        "peak_rss_kb": max(rss_values) if rss_values else 0,
        "median_rss_kb": int(percentile(rss_values, 0.50)) if rss_values else 0,
        "timeout_rate": round(timeouts / iterations, 4),
        "timeouts": timeouts,
        "errors": errors,
        "runs": iterations,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", required=True)
    parser.add_argument("--iterations", type=int, default=50)
    parser.add_argument("--dictionary-iterations", type=int, default=200)
    parser.add_argument("--learn-iterations", type=int, default=30)
    parser.add_argument("--timeout", type=float, default=0.5)
    parser.add_argument("--learn-timeout", type=float, default=2.0)
    parser.add_argument("--skip-legacy", action="store_true")
    parser.add_argument("--out")
    args = parser.parse_args()
    report = {
        "binary": args.bin,
        "iterations": {
            "rule_correct": args.iterations,
            "dictionary_correct": args.dictionary_iterations,
            "learn": args.learn_iterations,
        },
        "timeout_ms": int(args.timeout * 1000),
        "rules": [],
        "dictionary": [],
    }

    if not args.skip_legacy:
        counts = [0, 100, 1000, 10000]
        print(f"binary={args.bin} iterations={args.iterations} timeout_ms={int(args.timeout*1000)}")
        print("rules\tfirst_ms\tp50_ms\tp95_ms\tmax_ms\ttimeout_rate\terrors")
        for count in counts:
            with tempfile.TemporaryDirectory(prefix="s2t-memory-bench-") as tmp:
                data_dir = Path(tmp) / "data"
                seed_rules(args.bin, data_dir, count)
                result = measure(args.bin, data_dir, args.iterations, args.timeout)
                report["rules"].append({"rules": count, **result})
                print(
                    f"{count}\t{result['first_ms']}\t{result['p50_ms']}\t{result['p95_ms']}\t"
                    f"{result['max_ms']}\t{result['timeout_rate']}\t{result['errors']}"
                )

    print(
        "dictionary\titerations\tp50_ms\tp95_ms\tp99_ms\tpeak_rss_kb\ttimeout_rate\terrors"
    )
    for count in [0, 500, 1200, 10000]:
        with tempfile.TemporaryDirectory(prefix="s2t-memory-bench-dict-") as tmp:
            data_dir = Path(tmp) / "data"
            seed_rules(args.bin, data_dir, 1000)
            seed_dictionary(args.bin, data_dir, count)
            result = measure_dictionary(
                args.bin, data_dir, args.dictionary_iterations, args.timeout
            )
            report["dictionary"].append({"dictionary_entries": count, **result})
            print(
                f"{count}\t{result['runs']}\t{result['p50_ms']}\t{result['p95_ms']}\t"
                f"{result['p99_ms']}\t{result['peak_rss_kb']}\t"
                f"{result['timeout_rate']}\t{result['errors']}"
            )

    if args.skip_legacy:
        if args.out:
            Path(args.out).write_text(
                json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
            )
        return

    with tempfile.TemporaryDirectory(prefix="s2t-memory-bench-learn-") as tmp:
        data_dir = Path(tmp) / "data"
        init_payload = seed_rules(args.bin, data_dir, 1000)
        generation = init_payload["db_generation"]
        set_policy_shadow(args.bin, data_dir)
        seed_observations(data_dir, 5000)
        result = measure_learn(
            args.bin, data_dir, generation, args.learn_iterations, args.learn_timeout
        )
        print("learn_rules\tlearn_observations\tfirst_ms\tp50_ms\tp95_ms\tmax_ms\ttimeout_rate\terrors")
        print(
            f"1000\t5000\t{result['first_ms']}\t{result['p50_ms']}\t{result['p95_ms']}\t"
            f"{result['max_ms']}\t{result['timeout_rate']}\t{result['errors']}"
        )
        concurrent = concurrent_learn(
            args.bin, data_dir, generation, 8, args.learn_timeout
        )
        print(
            "learn_concurrent\tconcurrency\telapsed_ms\tfailures\tlock_errors\n"
            f"8\t{concurrent['concurrency']}\t{concurrent['elapsed_ms']}\t"
            f"{concurrent['failures']}\t{concurrent['lock_errors']}"
        )
        report["learn"] = result
        report["learn_concurrent"] = concurrent
    if args.out:
        Path(args.out).write_text(
            json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )


if __name__ == "__main__":
    main()
