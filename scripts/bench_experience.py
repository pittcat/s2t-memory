#!/usr/bin/env python3
"""Process-level performance measurement for P0/P1 release acceptance.

Warms 20 requests then runs 200 independent processes per rule count and text
length, alternating baseline/new binaries. Measures release binary size, startup,
p50/p95 latency and peak RSS per configuration. Uses synthetic rule data only.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import resource
import shutil
import sqlite3
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

NOW = "2026-12-21T02:00:00Z"
GEN = "g-bench-exp"
RULES_COUNTS = [100, 1000, 10000]
SIZES = {"short": "用术语0打开插件。", "long": "测试长句性能：" + "用术语0打开插件，检查配置并保存日志。" * 25}


def env() -> dict[str, str]:
    e = dict(os.environ)
    e["S2T_MEMORY_NOW"] = NOW
    e["S2T_MEMORY_GENERATION"] = GEN
    e.pop("S2T_MEMORY_DATA_DIR", None)
    return e


def seed(binary: str, data_dir: Path, rules: int) -> dict:
    subprocess.run(
        [binary, "--data-dir", str(data_dir), "memory", "init"],
        check=True, capture_output=True, text=True, env=env(),
    )
    if rules > 0:
        conn = sqlite3.connect(data_dir / "memory.sqlite3")
        try:
            with conn:
                rows = []
                meta = []
                for i in range(rules):
                    rid = f"r-bench-{i:05d}"
                    rows.append((rid, "personal", f"术语{i}", f"Term{i}", "active", "manual", 1, NOW, NOW))
                    meta.append((rid, 1))
                conn.executemany(
                    "INSERT INTO rules(id,scope,source,target,state,origin,revision,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?)",
                    rows,
                )
                conn.executemany("INSERT INTO rule_meta(rule_id, confirmed_revision) VALUES (?,?)", meta)
        finally:
            conn.close()
    return {}


def percentile(values: list[float], p: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    idx = max(1, int(p * len(ordered) + 0.999999)) - 1
    return ordered[min(idx, len(ordered) - 1)]


def run_once(binary: str, data_dir: Path, text: str) -> tuple[float, int, int]:
    payload = json.dumps({"v": 1, "mode": "suggest", "text": text}, ensure_ascii=False)
    t0 = time.perf_counter()
    proc = subprocess.run(
        [binary, "--data-dir", str(data_dir), "correct"],
        input=payload,
        capture_output=True,
        text=True,
        env=env(),
        timeout=10,
    )
    elapsed = (time.perf_counter() - t0) * 1000.0
    return elapsed, proc.returncode, len(proc.stdout)


def measure_rss(binary: str, data_dir: Path, text: str) -> int:
    # resource.getrusage after one child in this process gives that child's maxrss
    # baseline; use /usr/bin/time if available for clean per-process reporting.
    time_bin = shutil.which("time") or "/usr/bin/time"
    if Path("/usr/bin/time").exists():
        req = tempfile.NamedTemporaryFile("w", delete=False, suffix=".json")
        req.write(json.dumps({"v": 1, "mode": "suggest", "text": text}, ensure_ascii=False))
        req.close()
        try:
            with open(req.name) as fh:
                proc = subprocess.run(
                    ["/usr/bin/time", "-f", "%M", binary, "--data-dir", str(data_dir), "correct"],
                    stdin=fh, capture_output=True, text=True, env=env(), timeout=10,
                )
            lines = [line.strip() for line in proc.stderr.splitlines() if line.strip().isdigit()]
            if lines:
                return int(lines[-1])
        except Exception:
            pass
        finally:
            os.unlink(req.name)
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--warm", type=int, default=20)
    parser.add_argument("--iterations", type=int, default=200)
    args = parser.parse_args(argv)
    report = {
        "v": 1,
        "baseline": str(args.baseline),
        "new": str(args.bin),
        "warm": args.warm,
        "iterations": args.iterations,
        "binaries": {
            "baseline": {"size_bytes": args.baseline.stat().st_size, "sha256": hashlib.sha256(args.baseline.read_bytes()).hexdigest()},
            "new": {"size_bytes": args.bin.stat().st_size, "sha256": hashlib.sha256(args.bin.read_bytes()).hexdigest()},
        },
        "configs": [],
    }
    with tempfile.TemporaryDirectory(prefix="s2t-bench-exp-") as td:
        root = Path(td)
        for size_name, text in SIZES.items():
            for count in RULES_COUNTS:
                dirs = {}
                for label, binary in (("baseline", args.baseline), ("new", args.bin)):
                    d = root / f"{label}-{count}-{size_name}"
                    seed(str(binary), d, count)
                    dirs[label] = d
                # warmup
                for _ in range(args.warm):
                    for label, binary in (("baseline", args.baseline), ("new", args.bin)):
                        run_once(str(binary), dirs[label], text)
                timings = {"baseline": [], "new": []}
                errors = {"baseline": 0, "new": 0}
                first = {}
                for label, binary in (("baseline", args.baseline), ("new", args.bin)):
                    ms, rc, _ = run_once(str(binary), dirs[label], text)
                    first[label] = ms
                    if rc != 0:
                        errors[label] += 1
                for i in range(args.iterations):
                    order = (("baseline", args.baseline), ("new", args.bin)) if i % 2 == 0 else (("new", args.bin), ("baseline", args.baseline))
                    for label, binary in order:
                        ms, rc, _ = run_once(str(binary), dirs[label], text)
                        if rc != 0:
                            errors[label] += 1
                        else:
                            timings[label].append(ms)
                entry = {
                    "rules": count,
                    "text": size_name,
                    "text_bytes": len(text.encode("utf-8")),
                    "baseline": {
                        "first_ms": round(first["baseline"], 3),
                        "p50_ms": round(statistics.median(timings["baseline"]), 3) if timings["baseline"] else None,
                        "p95_ms": round(percentile(timings["baseline"], 0.95), 3) if timings["baseline"] else None,
                        "max_ms": round(max(timings["baseline"]), 3) if timings["baseline"] else None,
                        "errors": errors["baseline"],
                        "peak_rss_kb": measure_rss(str(args.baseline), dirs["baseline"], text),
                    },
                    "new": {
                        "first_ms": round(first["new"], 3),
                        "p50_ms": round(statistics.median(timings["new"]), 3) if timings["new"] else None,
                        "p95_ms": round(percentile(timings["new"], 0.95), 3) if timings["new"] else None,
                        "max_ms": round(max(timings["new"]), 3) if timings["new"] else None,
                        "errors": errors["new"],
                        "peak_rss_kb": measure_rss(str(args.bin), dirs["new"], text),
                    },
                }
                if entry["baseline"]["p95_ms"]:
                    entry["p95_increase_ratio"] = round(entry["new"]["p95_ms"] / entry["baseline"]["p95_ms"] - 1.0, 4)
                report["configs"].append(entry)
                print(json.dumps(entry, ensure_ascii=False, sort_keys=True), flush=True)
    args.out.write_text(json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
