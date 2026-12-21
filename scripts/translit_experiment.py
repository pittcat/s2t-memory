#!/usr/bin/env python3
"""Independent cross-language transliteration experiment (P1-2).

Production CLI does not include this channel. The experiment converts Chinese
text to toneless syllable sequences, compares them with offline pronunciation
tables (unified approximate syllable units derived from CMUdict-style English
pronunciations and hand-authored project pronunciations) using an explicit
initial/final/coda/insertion cost table, requires technical context and a clear
margin, and abstains on missing pronunciation or ties.

Calibration tunes weights/thresholds on the calibration split only; validation
sets the final threshold and must not be used to fit weights.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

DEFAULT_CONFIG = {
    "version": 1,
    "seed": 20261221,
    "max_distance": 0.45,
    "min_margin": 0.10,
    "insert_delete_cost": 1.0,
    "initial_confusion_cost": 0.30,
    "final_confusion_cost": 0.30,
    "syllable_weight_distance_cap": 1.0,
    "split": "validation",
}

# Curated toneless syllable table for synthetic/hand fixtures (not a general
# pinyin package; unknown characters cause abstention rather than guessing).
CHAR_SYLLABLES = {
    "派": "pai", "拍": "pai", "森": "sen",
    "多": "duo", "克": "ke", "可": "ke",
    "林": "lin", "纳": "na", "斯": "si", "瑞": "rui", "迪": "di",
    "牛": "niu", "维": "wei", "威": "wei", "姆": "mu",
    "吉": "ji", "特": "te", "恩": "en", "金": "jin",
    "卡": "ka", "夫": "fu", "弗": "fu", "蒙": "meng", "格": "ge",
    "乌": "wu", "班": "ban", "图": "tu", "德": "de", "尔": "er",
    "拉": "la", "索": "suo", "腾": "teng", "姜": "jiang", "奈": "nai",
    "蒂": "ti", "伯": "bo", "库": "ku", "西": "xi", "洛": "lo",
    "沃": "vo", "内": "nei",
}

CONTEXT_WORDS = [
    "请先", "现在", "然后", "重新", "今天", "先", "再", "最后", "需要", "可以", "马上", "稍后",
    "安装", "运行", "打开", "检查", "配置", "升级", "环境", "容器", "插件", "服务", "版本",
    "再核对", "然后继续", "稍后核对", "再检查", "然后保存", "稍后检查", "核对", "保存",
]

TECH_ANCHORS = ["安装", "运行", "打开", "检查", "配置", "升级", "调用", "部署", "调试"]

INITIALS = ["zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x", "z", "c", "s", "r", "y", "w"]

CONFUSABLE_INITIALS = [
    {"z", "zh"}, {"c", "ch"}, {"s", "sh"}, {"n", "l"}, {"f", "h"}, {"b", "p"}, {"d", "t"}, {"g", "k"}, {"j", "q"}, {"x", "sh"}
]
CONFUSABLE_FINALS = [
    {"an", "ang"}, {"en", "eng"}, {"in", "ing"}, {"ian", "iang"}, {"uan", "uang"},
    {"ai", "ei"}, {"ao", "ou"}, {"o", "uo"}, {"i", "ü"}, {"i", "ei"}, {"u", "ou"},
]


def split_syllable(syl: str) -> tuple[str, str]:
    s = syl.lower().strip()
    s = s.replace("v", "ü")
    for initial in INITIALS:
        if s.startswith(initial) and len(s) > len(initial):
            final = s[len(initial):]
            # normalize common pinyin contractions
            final = {"iou": "iu", "uei": "ui", "uen": "un"}.get(final, final)
            return initial, final
    final = {"iou": "iu", "uei": "ui", "uen": "un"}.get(s, s)
    return "", final


def initials_close(a: str, b: str) -> bool:
    if a == b:
        return True
    return any({a, b} <= group for group in CONFUSABLE_INITIALS)


def finals_close(a: str, b: str) -> bool:
    if a == b:
        return True
    return any({a, b} <= group for group in CONFUSABLE_FINALS)


def syllable_cost(a: str, b: str, config: dict) -> float:
    if a == b:
        return 0.0
    ia, fa = split_syllable(a)
    ib, fb = split_syllable(b)
    if ia == ib and fa == fb:
        return 0.0
    if ia == ib:
        return config["final_confusion_cost"] if finals_close(fa, fb) else 0.65
    if fa == fb:
        return config["initial_confusion_cost"] if initials_close(ia, ib) else 0.70
    init_c = 0.0 if initials_close(ia, ib) else 0.85
    final_c = config["final_confusion_cost"] if finals_close(fa, fb) else 0.85
    return min(1.0, (init_c + final_c) / 2.0 + 0.15)


def sequence_distance(input_syllables: list[str], target_syllables: list[str], config: dict) -> float:
    n = len(input_syllables)
    m = len(target_syllables)
    if n == 0 or m == 0:
        return 1.0
    gap = config["insert_delete_cost"]
    dp = [[0.0] * (m + 1) for _ in range(n + 1)]
    for i in range(1, n + 1):
        dp[i][0] = i * gap
    for j in range(1, m + 1):
        dp[0][j] = j * gap
    for i in range(1, n + 1):
        for j in range(1, m + 1):
            sub = dp[i - 1][j - 1] + syllable_cost(input_syllables[i - 1], target_syllables[j - 1], config)
            delete = dp[i - 1][j] + gap
            insert = dp[i][j - 1] + gap
            dp[i][j] = min(sub, delete, insert)
    return dp[n][m] / max(n, m)


def is_protected(text: str) -> bool:
    if any(token in text for token in ["http://", "https://", "://", "`", "$ ", "/tmp/", "./", "../", "--"]):
        return True
    for ch in text:
        if ch in "`$":
            return True
    return False


def extract_candidate_text(text: str) -> tuple[str | None, bool]:
    if is_protected(text):
        return None, False
    has_context = any(anchor in text for anchor in TECH_ANCHORS)
    if not has_context:
        return None, False
    residual = text
    # remove known context words greedy longest first
    changed = True
    while changed:
        changed = False
        for word in sorted(CONTEXT_WORDS, key=len, reverse=True):
            if word in residual:
                residual = residual.replace(word, "")
                changed = True
    # keep Han chars only; punctuation/whitespace ignored
    candidate_chars = [ch for ch in residual if "\u4e00" <= ch <= "\u9fff"]
    if not candidate_chars:
        return None, has_context
    return "".join(candidate_chars), has_context


def text_syllables(text: str) -> tuple[str | None, list[str] | None, bool]:
    candidate, has_context = extract_candidate_text(text)
    if candidate is None:
        return None, None, has_context
    out = []
    for ch in candidate:
        syl = CHAR_SYLLABLES.get(ch)
        if syl is None:
            return candidate, None, has_context
        out.append(syl)
    return candidate, out, has_context


def load_config(path: Path | None = None) -> dict:
    if path is None:
        path = ROOT / "testdata" / "translit-config.json"
    config = dict(DEFAULT_CONFIG)
    if path.exists():
        try:
            loaded = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                for key in DEFAULT_CONFIG:
                    if key in loaded:
                        config[key] = loaded[key]
        except Exception:
            pass
    return config


def suggest_with_details(
    text: str,
    targets: list[dict],
    enabled: bool = True,
    config: dict | None = None,
) -> dict:
    config = config or load_config()
    if not enabled:
        return {"suggestions": [], "reason": "channel_disabled"}
    if is_protected(text):
        return {"suggestions": [], "reason": "protected"}
    candidate, input_syl, has_context = text_syllables(text)
    if not has_context:
        return {"suggestions": [], "reason": "missing_context"}
    if input_syl is None:
        return {"suggestions": [], "reason": "missing_reading"}
    scored = []
    for item in targets:
        pron = item.get("pronunciation")
        group = item.get("group", "manual")
        if not pron:
            continue
        if not isinstance(pron, list) or len(pron) == 0:
            continue
        if group in ("missing", "ambiguous"):
            # ambiguous equal-pronunciation targets still participate as competition
            pass
        distance = sequence_distance(input_syl, [str(x) for x in pron], config)
        scored.append((distance, item.get("target", ""), group))
    if not scored:
        return {"suggestions": [], "reason": "no_readings"}
    scored.sort(key=lambda row: (row[0], row[1]))
    best_distance, best_target, best_group = scored[0]
    if best_distance > config["max_distance"]:
        return {"suggestions": [], "reason": "distance_above_threshold", "distance": best_distance}
    if len(scored) > 1:
        margin = scored[1][0] - best_distance
        if margin < config["min_margin"]:
            return {"suggestions": [], "reason": "margin_too_small", "margin": margin}
    source = "cmudict_common" if best_group == "common" else ("supplemental" if best_group == "supplemental" else "manual")
    return {
        "suggestions": [{
            "target": best_target,
            "distance": round(best_distance, 6),
            "score": round(max(0.0, 1.0 - best_distance), 6),
            "reasons": ["translit_pronunciation", f"pronunciation_source:{source}"],
            "group": best_group,
        }],
        "reason": "matched",
        "candidate": candidate,
    }


def evaluate_case(case: dict, step: dict, config: dict | None = None) -> list[str]:
    targets = case.get("setup", {}).get("translit_targets", []) or []
    result = suggest_with_details(step.get("text", ""), targets, bool(step.get("enabled", True)), config)
    return [item["target"] for item in result.get("suggestions", [])][:1]


def evaluate_split(
    dataset_dir: Path,
    split: str,
    config: dict,
) -> dict:
    cases_path = dataset_dir / f"cases_{split}.jsonl"
    gold_path = dataset_dir / f"gold_{split}.jsonl"
    cases = [json.loads(line) for line in cases_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    golds = {
        g["id"]: g
        for g in (json.loads(line) for line in gold_path.read_text(encoding="utf-8").splitlines() if line.strip())
    }
    counts = {"total": 0, "positive": 0, "positive_top1": 0, "tp": 0, "fp": 0, "fn": 0, "by_group": {}}
    for case in cases:
        if case.get("category") != "cross_lang":
            continue
        gold = golds.get(case["id"])
        if not gold:
            continue
        for step, expect in zip(case.get("steps", []), gold.get("expects", [])):
            if step.get("op") != "translit":
                continue
            counts["total"] += 1
            result = suggest_with_details(step["text"], case["setup"].get("translit_targets", []), bool(step.get("enabled", True)), config)
            targets = [item["target"] for item in result.get("suggestions", [])]
            expected = expect.get("expected_targets", []) or []
            group = expect.get("group", "unknown")
            g = counts["by_group"].setdefault(group, {"total": 0, "positive": 0, "positive_top1": 0})
            g["total"] += 1
            if expected:
                counts["positive"] += 1
                g["positive"] += 1
                if targets and targets[0] == expected[0]:
                    counts["positive_top1"] += 1
                    g["positive_top1"] += 1
                for t in targets:
                    if t in expected:
                        counts["tp"] += 1
                    else:
                        counts["fp"] += 1
                if not any(t in expected for t in targets):
                    counts["fn"] += 1
            else:
                if targets:
                    counts["fp"] += len(targets)
    counts["top1_accuracy"] = (
        counts["positive_top1"] / counts["positive"] if counts["positive"] else None
    )
    counts["precision"] = (
        counts["tp"] / (counts["tp"] + counts["fp"]) if (counts["tp"] + counts["fp"]) else None
    )
    return counts


def calibrate(dataset_dir: Path, out_path: Path) -> dict:
    configs = []
    for max_distance in (0.25, 0.35, 0.45, 0.55, 0.65):
        for min_margin in (0.05, 0.10, 0.15, 0.20):
            for insert_cost in (0.8, 1.0, 1.2):
                config = dict(DEFAULT_CONFIG)
                config["max_distance"] = max_distance
                config["min_margin"] = min_margin
                config["insert_delete_cost"] = insert_cost
                config["split"] = "calibration"
                metrics = evaluate_split(dataset_dir, "calibration", config)
                configs.append((config, metrics))
    def score(row):
        config, metrics = row
        precision = metrics.get("precision") if metrics.get("precision") is not None else 0.0
        acc = metrics.get("top1_accuracy") if metrics.get("top1_accuracy") is not None else 0.0
        fp = metrics.get("fp", 0)
        return (fp == 0, acc, precision, config["max_distance"], config["min_margin"], -config["insert_delete_cost"])
    configs.sort(key=score, reverse=True)
    best_config, best_metrics = configs[0]
    best_config = dict(best_config)
    # Validation freezes the threshold using a conservative fixed threshold grid
    # without fitting weights on validation labels.
    validation_metrics = evaluate_split(dataset_dir, "validation", best_config)
    best_config["split"] = "validation"
    best_config["calibration_metrics"] = best_metrics
    best_config["validation_freeze_metrics"] = validation_metrics
    best_config["config_sha256"] = hashlib.sha256(
        json.dumps(best_config, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(best_config, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return best_config


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command")
    cal = sub.add_parser("calibrate")
    cal.add_argument("--dataset", type=Path, default=ROOT / "testdata/experience")
    cal.add_argument("--out", type=Path, default=ROOT / "testdata/translit-config.json")
    ev = sub.add_parser("evaluate")
    ev.add_argument("--dataset", type=Path, default=ROOT / "testdata/experience")
    ev.add_argument("--split", choices=["calibration", "validation", "test"], required=True)
    ev.add_argument("--config", type=Path, default=ROOT / "testdata/translit-config.json")
    ev.add_argument("--out", type=Path, default=None)
    ar = sub.add_parser("suggest")
    ar.add_argument("--text", required=True)
    ar.add_argument("--targets", type=Path, required=True)
    ar.add_argument("--disabled", action="store_true")
    args = parser.parse_args(argv)
    if args.command == "calibrate":
        config = calibrate(args.dataset, args.out)
        print(json.dumps({"ok": True, "config": config, "path": str(args.out)}, ensure_ascii=False, sort_keys=True))
        return 0
    if args.command == "evaluate":
        config = load_config(args.config)
        metrics = evaluate_split(args.dataset, args.split, config)
        payload = {"v": 1, "split": args.split, "config": config, "metrics": metrics}
        if args.out:
            args.out.write_text(json.dumps(payload, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        print(json.dumps(payload, ensure_ascii=False, sort_keys=True))
        return 0
    if args.command == "suggest":
        targets = json.loads(args.targets.read_text(encoding="utf-8"))
        if isinstance(targets, dict) and "targets" in targets:
            targets = targets["targets"]
        result = suggest_with_details(args.text, targets, enabled=not args.disabled)
        print(json.dumps(result, ensure_ascii=False, sort_keys=True))
        return 0
    parser.print_help()
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
