#!/usr/bin/env python3
"""Reproduce the historical lightweight-NLP A-E matrix and record per-item outcomes.

Uses only the committed synthetic testdata/nlp dataset and isolated temporary
copies for the reduced-lexicon diagnostic. No personal database is read.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(65536), b""):
            digest.update(block)
    return digest.hexdigest()


def binary_info(path: Path) -> dict:
    return {
        "path": str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else str(path),
        "bytes": path.stat().st_size,
        "sha256": sha256_file(path),
    }


def command_for(
    config: str,
    suite: str,
    dataset: Path,
    out: Path,
    bins: dict[str, Path],
) -> list[str]:
    if config in {"A", "B", "C"}:
        return [
            str(bins["nlp"]), "replay", "--dataset", str(dataset), "--suite", suite,
            "--variant", config.lower(), "--out", str(out),
        ]
    if config.startswith("D-"):
        cmd = [
            str(bins["compact"]), "replay", "--dataset", str(dataset), "--suite", suite,
            "--out", str(out),
        ]
        if config == "D-hmm":
            cmd.append("--hmm")
        return cmd
    if config.startswith("E-"):
        cmd = [
            str(bins["full"]), "replay", "--dataset", str(dataset), "--suite", suite,
            "--out", str(out),
        ]
        if config == "E-hmm":
            cmd.append("--hmm")
        return cmd
    raise ValueError(config)


def run_one(
    config: str,
    suite: str,
    dataset: Path,
    out_dir: Path,
    bins: dict[str, Path],
    label_suffix: str = "",
) -> dict:
    raw_out = out_dir / f"raw_{suite}_{config}{label_suffix}.json"
    cmd = command_for(config, suite, dataset, raw_out, bins)
    proc = subprocess.run(cmd, capture_output=True, text=True, timeout=600)
    if proc.returncode != 0:
        raise RuntimeError(f"{cmd} failed: {proc.stderr}")
    raw = json.loads(raw_out.read_text(encoding="utf-8"))
    raw_out.unlink()
    teaching = raw["teaching"]
    normalized = {
        "config": config,
        "suite": suite,
        "variant": raw.get("variant"),
        "seed": raw.get("seed"),
        "samples": teaching["samples"],
        "unique_complete_pair": teaching["unique_complete_pair"],
        "empty_db": teaching["empty_db"],
        "shared_db_sequential": teaching["shared_db_sequential"],
        "attribution_valid": teaching["attribution_valid"],
        "failure_ids": raw.get("failure_ids", []),
        "failures": raw.get("failures", []),
        "item_outcomes": teaching.get("item_outcomes", []),
        "sequential_item_outcomes": teaching.get("sequential_item_outcomes", []),
    }
    return normalized


def build_reduced_lexicon_dataset(source: Path, dest: Path) -> dict:
    shutil.copytree(source, dest)
    terms = json.loads((source / "terms.json").read_text(encoding="utf-8"))
    removed = set()
    for entry in terms["terms"]:
        if entry["family"] == "test":
            removed.add(entry["term"])
            removed.update(entry.get("aliases", []))
    lexicon = json.loads((source / "lexicon.json").read_text(encoding="utf-8"))
    kept = [w for w in lexicon["words"] if w["word"] not in removed]
    removed_present = sorted(w["word"] for w in lexicon["words"] if w["word"] in removed)
    lexicon["words"] = kept
    lexicon["diagnostic_note"] = (
        "temporary reproduction copy: test-family targets and aliases removed"
    )
    (dest / "lexicon.json").write_text(
        json.dumps(lexicon, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return {
        "removed_form_count": len(removed_present),
        "removed_forms": removed_present,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dataset", default="testdata/nlp")
    parser.add_argument("--out-dir", default="docs/reports/jieba-reeval/old_matrix")
    parser.add_argument("--install", action="store_true")
    args = parser.parse_args()
    dataset = (ROOT / args.dataset).resolve()
    out_dir = (ROOT / args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    exp = ROOT / "experiments/memory-nlp/target/release"
    bins = {
        "nlp": exp / "memory-nlp",
        "compact": exp / "memory-nlp-jieba-compact",
        "full": exp / "memory-nlp-jieba-full",
    }
    for path in bins.values():
        if not path.exists():
            raise SystemExit(f"missing binary {path}")

    configs = ["A", "B", "C", "D-nohmm", "D-hmm", "E-nohmm", "E-hmm"]
    results: dict = {"version": 1, "kind": "old-nlp-matrix-reproduction", "full_lexicon": {}, "reduced_lexicon": {}}
    jobs = [(config, suite, dataset, out_dir, bins, "", "full") for suite in ("validation", "test") for config in configs]
    with tempfile.TemporaryDirectory(prefix="old-nlp-reduced-") as temp_dir:
        reduced_dir = Path(temp_dir) / "nlp"
        reduced_meta = build_reduced_lexicon_dataset(dataset, reduced_dir)
        # Only the test suite is meaningful after removing test-family forms.
        jobs.extend(
            (config, "test", reduced_dir, out_dir, bins, "_reduced", "reduced")
            for config in configs
        )
        with ThreadPoolExecutor(max_workers=4) as pool:
            futures = [
                (kind, pool.submit(run_one, config, suite, ds, od, b, suffix))
                for config, suite, ds, od, b, suffix, kind in jobs
            ]
            for kind, future in futures:
                item = future.result()
                suite = item["suite"]
                config = item["config"]
                if kind == "full":
                    results["full_lexicon"].setdefault(suite, {})[config] = item
                else:
                    results["reduced_lexicon"].setdefault(suite, {})[config] = item
                print(f"{kind} {suite} {config}: {item['unique_complete_pair']}/{item['samples']}")
        results["reduced_lexicon_meta"] = reduced_meta

    # Verify historical descriptive claims about the old dataset.
    splits = json.loads((dataset / "splits.json").read_text(encoding="utf-8"))
    terms = json.loads((dataset / "terms.json").read_text(encoding="utf-8"))
    test_terms = {e["term"] for e in terms["terms"] if e["family"] == "test"}
    test_items = splits["splits"]["test"]["teaching_known"] + splits["splits"]["test"]["teaching_unseen"]
    validation_items = splits["splits"]["validation"]["teaching_known"] + splits["splits"]["validation"]["teaching_unseen"]
    distinct_test_pairs = sorted({(item["wrong"], item["term"]) for item in test_items})
    c_vals = results["full_lexicon"]["test"]["C"]["item_outcomes"]
    d_vals = results["full_lexicon"]["test"]["D-nohmm"]["item_outcomes"]
    c_map = {row["id"]: row["unique_complete_pair"] for row in c_vals}
    d_map = {row["id"]: row["unique_complete_pair"] for row in d_vals}
    diff_ids = sorted(i for i in c_map if c_map[i] != d_map.get(i))
    id_to_term = {item["id"]: item["term"] for item in test_items}
    diff_families = sorted({id_to_term.get(i) for i in diff_ids})
    han_targets = sum(1 for item in test_items if any("\u4e00" <= c <= "\u9fff" for c in item["term"]))
    results["historical_checks"] = {
        "test_teaching_sentences": len(test_items),
        "test_teaching_families": len({item["family"] for item in test_items}),
        "test_distinct_mapping_pairs": len(distinct_test_pairs),
        "validation_teaching_sentences": len(validation_items),
        "test_han_target_samples": han_targets,
        "validation_han_target_samples": sum(
            1 for item in validation_items if any("\u4e00" <= c <= "\u9fff" for c in item["term"])
        ),
        "c_vs_d_test_diff_count": len(diff_ids),
        "c_vs_d_test_diff_ids": diff_ids,
        "c_vs_d_test_diff_families": diff_families,
    }
    results["environment"] = {
        "binaries": {name: binary_info(path) for name, path in bins.items()},
        "dataset_manifest_sha256": sha256_file(dataset / "manifest.json"),
    }
    report_path = out_dir / "reproduction.json"
    report_path.write_text(json.dumps(results, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({"ok": True, "out": str(report_path), "historical_checks": results["historical_checks"]}, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
