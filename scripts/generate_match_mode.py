#!/usr/bin/env python3
"""Generate deterministic synthetic data for s2t-memory rule match modes.

All names, sentences, IDs, and expected values are synthetic/self-authored or
public technical names. No real transcripts, personal data, or manual golden
labels are used. Expectations are derived from construction-time variant
labels and the group mode allow lists (never by invoking the production or a
reference matcher). Output is byte-for-byte deterministic for a given seed.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import re
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from generate_mock import TERMS as PUBLIC_TERMS  # noqa: E402

DEFAULT_SEED = 20261222
GENERATOR_VERSION = "match-mode-generator-v1"
TEMPLATE_VERSION = "match-mode-templates-v1"
FIXED_TIME = "2026-12-22T02:00:00Z"
SPLITS = ["dev", "validation", "holdout"]
SPLIT_FACTORS = {"dev": 0.6, "validation": 0.2, "holdout": 0.2}
GROUPS = ["A", "B", "C", "D", "E"]

CATEGORY_COUNTS = {
    "case": 1500,
    "space_join": 1200,
    "hyphen": 800,
    "width": 800,
    "mixed_multi": 1000,
    "standard_form": 700,
    "illegal_connector_boundary": 1000,
    "protected": 1000,
    "natural_ambiguity": 1000,
    "rule_conflict": 600,
    "unicode_extreme": 400,
}

CATEGORY_ABBR = {
    "case": "case",
    "space_join": "space",
    "hyphen": "hyphen",
    "width": "width",
    "mixed_multi": "mixed",
    "standard_form": "std",
    "illegal_connector_boundary": "illegal",
    "protected": "prot",
    "natural_ambiguity": "ambig",
    "rule_conflict": "conflict",
    "unicode_extreme": "unicode",
}

# 100 self-authored fictional names: 20 Chinese-source + 15 short ASCII +
# 25 multiword + 40 single-word ASCII.
FICTIONAL_CHINESE = [
    ("奥拉", "Auralis"), ("维洛", "Veloxa"), ("诺瓦", "Novara"), ("米塔", "Metaquill"),
    ("贝仑", "Belenor"), ("索恩", "Sorenth"), ("洛奇", "Lokivar"), ("芬塔", "Fentara"),
    ("奇诺", "Kinnova"), ("乌珀", "Uppala"), ("泽林", "Zealyn"), ("塔维", "Tavion"),
    ("莫里", "Moriel"), ("西格", "Sighelm"), ("伊莱", "Elarian"), ("奎因", "Quilnor"),
    ("巴洛", "Balorin"), ("杜兰", "Durandel"), ("里奥", "Riolan"), ("安提", "Antheo"),
]
FICTIONAL_SHORT = ["Zu", "Qo", "Vx", "Ik", "Pl", "Ok", "No", "So", "It", "Us", "Ax", "Ev", "Ry", "Om", "Ky"]
FICTIONAL_MULTIWORD = [
    "Nova Code", "Flux Grid", "Pico Link", "Byte Harbor", "Lumen Stack",
    "Vapor Docks", "Cedar Frame", "Quartz Mesh", "Orbit Loop", "Riven Flow",
    "Sable Node", "Tango Wire", "Umbra Deck", "Wisp Core", "Xenon Path",
    "Yarrow Lane", "Zephyr Box", "Amber Relay", "Bright Hive", "Cobalt Yard",
    "Drift Panel", "Ember Forge", "Fable Route", "Glint Shift", "Hollow Ring",
]
FICTIONAL_SINGLE = [
    "Zentrix", "Quibblo", "Vantix", "Kryon", "Plint", "Morrow", "Sablex", "Trellis",
    "Wavlet", "Yondor", "Zorblin", "Altrex", "Brindle", "Cindor", "Dovlin", "Eldric",
    "Fintor", "Galvex", "Halgrim", "Ivorix", "Jalven", "Keltor", "Lunex", "Miral",
    "Noxel", "Orvix", "Pyrin", "Qualm", "Riven", "Solvik", "Tavren", "Ulric",
    "Vesper", "Wrenix", "Xylor", "Yarrow", "Zoltan", "Ambro", "Bistel", "Crelix",
]

SYMBOL_PUBLIC = {"C++", "C#", ".NET", "Node.js"}

CONTEXTS_PREFIX = [
    "我在项目里使用", "团队正在测试", "文档里介绍了", "终端中打开", "配置文件中写入了",
    "演示时展示了", "笔记里记录了", "讨论中提到", "实验里验证了", "脚本里调用了",
    "页面底部写着", "消息里发送了", "示例中包含", "报告里引用了", "计划里列出了",
    "清单中补充了", "教程里演示了", "日志里出现了", "界面提示了", "仓库里维护着",
]
CONTEXTS_SUFFIX = [
    "相关功能。", "以便完成工作。", "后再继续。", "进行对比。", "作为参考。",
    "并保存结果。", "供后续查看。", "然后提交修改。", "用于本地测试。", "方便团队协作。",
    "来验证流程。", "以避免遗漏。", "并记录变化。", "用于新版本。", "再执行检查。",
    "并同步配置。", "方便排查问题。", "以确认行为。", "然后更新文档。", "并保留副本。",
]


class DatasetError(RuntimeError):
    pass


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def dump_json(data: object) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n"


def dump_line(data: object) -> str:
    return json.dumps(data, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"


def ascii_lower(text: str) -> str:
    return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in text)


def is_short_ascii_word(source: str) -> bool:
    return 0 < len(source) <= 2 and source.isascii() and source.isalpha()


def parse_normalized_source(source: str) -> list[str] | None:
    """Spec-shaped source validation used for metadata only."""
    if not source or source.strip() != source:
        return None
    chars = []
    for c in source:
        if c.isascii() and (c.isalnum() or c in " \t-"):
            chars.append(c)
        elif "\uff01" <= c <= "\uff5e" or c == "\u3000":
            converted = chr(ord(c) - 0xFEE0) if c != "\u3000" else " "
            if converted.isascii() and (converted.isalnum() or converted == "-"):
                chars.append(converted)
            else:
                return None
        else:
            return None
    text = "".join(chars)
    if not text or text[0] in " \t-" or text[-1] in " \t-":
        return None
    segments = []
    i = 0
    n = len(text)
    while i < n:
        start = i
        while i < n and text[i].isalnum() and text[i].isascii():
            i += 1
        if i == start:
            return None
        segments.append(text[start:i])
        if i == n:
            break
        # connector
        j = i
        lead = 0
        while j < n and text[j] in " \t" and lead <= 1:
            lead += 1
            j += 1
        if lead <= 1 and j < n and text[j] == "-":
            j += 1
            trail = 0
            while j < n and text[j] in " \t" and trail <= 1:
                trail += 1
                j += 1
            if trail <= 1:
                i = j
            else:
                return None
        else:
            if text[i] not in " \t":
                return None
            j = i
            run = 0
            while j < n and text[j] in " \t":
                run += 1
                j += 1
            if run > 4:
                return None
            i = j
        if i >= n or not text[i].isalnum():
            return None
    return segments


def normalized_equivalent(source: str, target: str) -> bool:
    parsed = parse_normalized_source(source)
    if parsed is None:
        return False
    # Generator constructs targets from equivalent token sequences; verify
    # casefold token equality only (no full matching engine here).
    target_segments = re.findall(r"[A-Za-z0-9]+", target)
    if len(target_segments) != len(parsed):
        return False
    if any(c.isascii() and c.isalnum() for c in target) is False:
        return False
    return all(a.lower() == b.lower() for a, b in zip(parsed, target_segments))


def tokens_of(source: str) -> list[str]:
    parsed = parse_normalized_source(source)
    if parsed is not None:
        return parsed
    return [part for part in re.split(r"[^A-Za-z0-9]+", source) if part]


def layer(mode: str) -> int:
    return {"exact": 0, "case_insensitive": 1, "normalized": 2}[mode]


def make_rule(rule_key: str, source: str, target: str, strata: str, *, confirmed_upgrade: bool = True) -> dict:
    normalized_eligible = parse_normalized_source(source) is not None
    case_eligible = any(c.isascii() and c.isalpha() for c in source)
    short = is_short_ascii_word(source)
    tokens = tokens_of(source)
    modes = {"A": "exact", "B": "exact"}
    exclusions = {"A": [], "B": [], "C": [], "D": [], "E": []}
    if short:
        modes["C"] = modes["D"] = modes["E"] = "exact"
        exclusions["C"].append("short_ascii_word")
        exclusions["D"].append("short_ascii_word")
        exclusions["E"].append("short_ascii_word")
    else:
        if case_eligible:
            modes["C"] = "case_insensitive"
        else:
            modes["C"] = "exact"
            exclusions["C"].append("not_ascii_case_relaxable")
        if normalized_eligible:
            modes["D"] = "normalized"
        else:
            modes["D"] = "exact"
            exclusions["D"].append("not_normalized_source")
        if not case_eligible and not normalized_eligible:
            modes["E"] = "exact"
            exclusions["E"].append("non_ascii_source")
        elif normalized_eligible and len(tokens) > 1:
            modes["E"] = "normalized"
        elif case_eligible and source != target and ascii_lower(source) == ascii_lower(target):
            modes["E"] = "case_insensitive"
        elif case_eligible and not normalized_eligible:
            modes["E"] = "case_insensitive" if ascii_lower(source) == ascii_lower(target) else "exact"
            if modes["E"] == "exact":
                exclusions["E"].append("symbol_source_requires_explicit_mode")
        else:
            modes["E"] = "exact"
            exclusions["E"].append("no_relax_recommended")
    if not confirmed_upgrade:
        for g in ["C", "D", "E"]:
            modes[g] = "exact"
            exclusions[g].append("unconfirmed")
    return {
        "rule_key": rule_key,
        "source": source,
        "target": target,
        "strata": strata,
        "normalized_eligible": normalized_eligible,
        "case_eligible": case_eligible,
        "short": short,
        "confirmed_upgrade": confirmed_upgrade,
        "group_modes": modes,
        "exclusion_reasons": exclusions,
    }


def classify_strata(source: str) -> str:
    if any(ord(c) > 127 for c in source):
        return "chinese"
    if not any(c.isascii() and c.isalpha() for c in source):
        return "numeric"
    if is_short_ascii_word(source):
        return "short"
    if any(c in "+#." for c in source):
        return "symbol"
    if len(tokens_of(source)) > 1:
        return "multiword"
    return "single"


def build_families() -> tuple[list[dict], dict]:
    families: list[dict] = []
    rule_sets: dict[str, dict] = {}
    idx = 0

    def add_family(origin: str, target: str, source: str, *, confirmed: bool = True) -> None:
        nonlocal idx
        family_id = f"f{idx:03d}"
        strata = classify_strata(source)
        rule_key = f"{family_id}_r1"
        rule = make_rule(rule_key, source, target, strata, confirmed_upgrade=confirmed)
        rule_set_id = f"rs-{family_id}"
        rule_sets[rule_set_id] = {
            "kind": "family",
            "family": family_id,
            "rules": [rule],
        }
        families.append(
            {
                "family": family_id,
                "origin": origin,
                "target": target,
                "source": source,
                "strata": strata,
                "rule_set": rule_set_id,
            }
        )
        idx += 1

    # 100 public technical names
    for target, _domain in PUBLIC_TERMS[:100]:
        if any(ord(c) > 127 for c in target):
            raise DatasetError(f"unexpected non-ascii public term {target}")
        if " " in target:
            source = target.lower()
        else:
            source = target.lower()
        add_family("public", target, source)
    # 100 fictional names
    for source_cn, target in FICTIONAL_CHINESE:
        add_family("fictional", target, source_cn)
    for target in FICTIONAL_SHORT:
        add_family("fictional", target, target.lower())
    for target in FICTIONAL_MULTIWORD:
        add_family("fictional", target, target.lower())
    for target in FICTIONAL_SINGLE:
        add_family("fictional", target, target.lower())
    if len(families) != 200:
        raise DatasetError(f"expected 200 families, got {len(families)}")

    # Stratified split assignment: exact 120/40/40 dev/validation/holdout.
    by_strata: dict[str, list[dict]] = {}
    for fam in families:
        by_strata.setdefault(fam["strata"], []).append(fam)
    totals = {"dev": 120, "validation": 40, "holdout": 40}
    # Stratified largest-remainder allocation with exact split totals.
    alloc: dict[str, dict[str, int]] = {}
    fractions: dict[tuple[str, str], float] = {}
    for strata, items in sorted(by_strata.items()):
        n = len(items)
        counts = {}
        for split in SPLITS:
            exact = n * SPLIT_FACTORS[split]
            base = int(math.floor(exact))
            counts[split] = base
            fractions[(strata, split)] = exact - base
        alloc[strata] = counts
    for split in SPLITS:
        need = totals[split] - sum(alloc[s][split] for s in alloc)
        while need > 0:
            candidates = [
                strata
                for strata in sorted(alloc)
                if sum(alloc[strata].values()) < len(by_strata[strata])
            ]
            if not candidates:
                raise DatasetError(f"cannot allocate split {split}")
            candidates.sort(key=lambda st: (-fractions[(st, split)], st))
            chosen = candidates[0]
            alloc[chosen][split] += 1
            need -= 1
    split_of_family: dict[str, str] = {}
    for strata, items in by_strata.items():
        ordered = sorted(items, key=lambda f: f["family"])
        pos = 0
        for split in SPLITS:
            for _ in range(alloc[strata][split]):
                split_of_family[ordered[pos]["family"]] = split
                pos += 1
        if pos != len(ordered):
            raise DatasetError(f"allocation mismatch for {strata}: {pos}/{len(ordered)}")
    for fam in families:
        fam["split"] = split_of_family[fam["family"]]
    counts = {split: sum(1 for f in families if f["split"] == split) for split in SPLITS}
    if counts != totals:
        raise DatasetError(f"family split mismatch: {counts}")
    for split in SPLITS:
        strata_present = {f["strata"] for f in families if f["split"] == split}
        if "multiword" not in strata_present or "single" not in strata_present:
            raise DatasetError(f"split {split} missing multiword/single strata")
    return families, rule_sets


def family_rule(rules: dict, rule_set_id: str, idx: int = 0) -> dict:
    return rules[rule_set_id]["rules"][idx]


def eligible_for_form(rule: dict, form: str, mode: str) -> bool:
    if mode == "exact":
        return form == rule["source"]
    if mode == "case_insensitive":
        return ascii_lower(form) == ascii_lower(rule["source"])
    return (
        rule["normalized_eligible"]
        and parse_normalized_source(rule["source"]) is not None
        and len(re.findall(r"[A-Za-z0-9]+", form)) >= 1
    )


def case_variant(rng: random.Random, source: str) -> str:
    letters = [i for i, c in enumerate(source) if c.isascii() and c.isalpha()]
    if not letters:
        raise DatasetError("no letters for case variant")
    for _ in range(100):
        chars = list(source)
        style = rng.randrange(4)
        for i in letters:
            c = chars[i]
            if style == 0:
                chars[i] = c.upper()
            elif style == 1:
                chars[i] = c.lower()
            elif style == 2:
                chars[i] = c.upper() if i % 2 == 0 else c.lower()
            else:
                chars[i] = rng.choice([c.lower(), c.upper()])
        form = "".join(chars)
        if form != source:
            return form
    raise DatasetError("cannot create case variant")


def space_variant(rng: random.Random, source: str, n_hint: int | None = None) -> str:
    tokens = tokens_of(source)
    if len(tokens) < 2:
        raise DatasetError("space variant requires multiword source")
    n = rng.randrange(5) if n_hint is None else n_hint
    if n == 0:
        return "".join(tokens)
    ch = "\t" if rng.random() < 0.25 else " "
    return (ch * n).join(tokens)


def hyphen_variant(rng: random.Random, source: str) -> str:
    tokens = tokens_of(source)
    if len(tokens) < 2:
        raise DatasetError("hyphen variant requires multiword source")
    lead = rng.choice(["", " ", "\t"]) if rng.random() < 0.25 else rng.choice(["", " "])
    trail = rng.choice(["", " ", "\t"]) if rng.random() < 0.25 else rng.choice(["", " "])
    if lead and not trail:
        # A standalone "-word" token looks like a protected parameter; keep a
        # trailing space so the connector stays a legal standalone hyphen.
        trail = " "
    hy = "\uff0d" if rng.random() < 0.25 else "-"
    connector = lead + hy + trail
    return connector.join(tokens)


def fullwidth(text: str) -> str:
    out = []
    for c in text:
        if c.isascii() and c.isalnum():
            out.append(chr(ord(c) + 0xFEE0))
        elif c == " ":
            out.append("\u3000")
        elif c == "-":
            out.append("\uff0d")
        else:
            out.append(c)
    return "".join(out)


def width_variant(rng: random.Random, source: str) -> str:
    tokens = tokens_of(source)
    if len(tokens) < 2:
        raise DatasetError("width variant requires multiword source for scored width")
    form = fullwidth(source)
    if rng.random() < 0.5:
        # partial conversion: convert only some characters
        chars = list(source)
        for i, c in enumerate(chars):
            if c.isascii() and c.isalnum() and rng.random() < 0.5:
                chars[i] = chr(ord(c) + 0xFEE0)
        for i, c in enumerate(chars):
            if c == " ":
                chars[i] = "\u3000"
        form = "".join(chars)
    if form == source:
        form = fullwidth(source)
    return form


def choose_context(rng: random.Random) -> tuple[str, str]:
    return rng.choice(CONTEXTS_PREFIX), rng.choice(CONTEXTS_SUFFIX)


def evaluate_template(rule_set: dict, segments: list, include_intent: bool = True) -> dict:
    """Build expected per group, intent text/edits from slot metadata."""
    rules_by_key = {rule["rule_key"]: rule for rule in rule_set["rules"]}
    expected = {}
    for group in GROUPS:
        out_parts: list[str] = []
        applied = []
        reasons = []
        out_len = 0
        orig_cursor = 0
        for part in segments:
            if isinstance(part, str):
                out_parts.append(part)
                out_len += len(part.encode("utf-8"))
                orig_cursor += len(part.encode("utf-8"))
                continue
            form = part["form"]
            rule = rules_by_key[part["rule_key"]]
            start = orig_cursor
            end = start + len(form.encode("utf-8"))
            orig_cursor = end
            mode = rule["group_modes"][group]
            matched = part["eligible"] is not None and mode in part["eligible"]
            if matched:
                if form == rule["target"]:
                    reasons.append("already_canonical")
                    out_parts.append(form)
                    out_len += len(form.encode("utf-8"))
                else:
                    disp_start = out_len
                    out_parts.append(rule["target"])
                    disp_end = out_len + len(rule["target"].encode("utf-8"))
                    out_len = disp_end
                    entry = {
                        "rule_key": rule["rule_key"],
                        "from": form,
                        "to": rule["target"],
                        "source_bytes": [start, end],
                        "display_bytes": [disp_start, disp_end],
                    }
                    if part.get("allowed_rule_keys"):
                        entry["allowed_rule_keys"] = part["allowed_rule_keys"]
                    applied.append(entry)
            else:
                reasons.append(part.get("reason_hint", "no_match"))
                out_parts.append(form)
                out_len += len(form.encode("utf-8"))
        reason = "matched" if applied else (reasons[0] if reasons else "no_match")
        if applied and "ambiguous" in reasons:
            reason = "matched"
        expected[group] = {"text": "".join(out_parts), "applied": applied, "reason": reason}
    result = {"expected": expected}
    if include_intent:
        intent_parts: list[str] = []
        intent_edits = []
        cursor = 0
        for part in segments:
            if isinstance(part, str):
                intent_parts.append(part)
                cursor += len(part.encode("utf-8"))
                continue
            form = part["form"]
            start = cursor
            end = start + len(form.encode("utf-8"))
            cursor = end
            if part.get("intent_edit"):
                rule = rules_by_key[part["rule_key"]]
                intent_parts.append(rule["target"])
                intent_edits.append([start, end, rule["target"]])
            else:
                intent_parts.append(form)
        result["intent_text"] = "".join(intent_parts)
        result["intent_edits"] = intent_edits
    return result


def pick_families(families: list[dict], split: str, predicate) -> list[dict]:
    return [fam for fam in families if fam["split"] == split and predicate(fam)]


def multiword_families(families: list[dict], split: str, rules: dict) -> list[dict]:
    return pick_families(
        families,
        split,
        lambda fam: rules[fam["rule_set"]]["rules"][0]["normalized_eligible"]
        and len(tokens_of(rules[fam["rule_set"]]["rules"][0]["source"])) > 1
        and not rules[fam["rule_set"]]["rules"][0]["short"],
    )


def single_families(families: list[dict], split: str, rules: dict) -> list[dict]:
    return pick_families(
        families,
        split,
        lambda fam: rules[fam["rule_set"]]["rules"][0]["normalized_eligible"]
        and len(tokens_of(rules[fam["rule_set"]]["rules"][0]["source"])) == 1
        and not rules[fam["rule_set"]]["rules"][0]["short"],
    )


def any_ascii_families(families: list[dict], split: str, rules: dict) -> list[dict]:
    return pick_families(
        families,
        split,
        lambda fam: rules[fam["rule_set"]]["rules"][0]["case_eligible"]
        and not rules[fam["rule_set"]]["rules"][0]["short"],
    )


def build_conflict_rule_sets(families: list[dict], rules: dict) -> dict:
    conflict_sets: dict[str, dict] = {}
    for split in SPLITS:
        bases = multiword_families(families, split, rules)[:2]
        if len(bases) < 2:
            raise DatasetError(f"not enough multiword families for conflicts in {split}")
        for fam in bases:
            base_rule = family_rule(rules, fam["rule_set"])
            source = base_rule["source"]
            target = base_rule["target"]
            tokens = tokens_of(source)
            hyphen_source = "-".join(tokens)
            alt_target = target + " Tools"
            for scenario in ["ambiguous", "merge", "crosslayer", "overlap"]:
                rid = f"cf-{split}-{fam['family']}-{scenario}"
                if scenario == "ambiguous":
                    r1 = make_rule(f"{rid}_a", source, target, "multiword")
                    r2 = make_rule(f"{rid}_b", hyphen_source, alt_target, "multiword")
                    rule_list = [r1, r2]
                elif scenario == "merge":
                    r1 = make_rule(f"{rid}_a", source, target, "multiword")
                    r2 = make_rule(f"{rid}_b", hyphen_source, target, "multiword")
                    rule_list = [r1, r2]
                elif scenario == "crosslayer":
                    r1 = make_rule(f"{rid}_a", source, target, "multiword")
                    r1["group_modes"] = {g: "exact" for g in GROUPS}
                    r2 = make_rule(f"{rid}_b", hyphen_source, alt_target, "multiword")
                    rule_list = [r1, r2]
                else:
                    last = tokens[-1][0].upper() + tokens[-1][1:]
                    r1 = make_rule(f"{rid}_s", last, "代码", "multiword")
                    r1["group_modes"] = {g: "exact" for g in GROUPS}
                    r2 = make_rule(f"{rid}_l", source, target, "multiword")
                    rule_list = [r1, r2]
                conflict_sets[rid] = {
                    "kind": "conflict",
                    "family": fam["family"],
                    "split": split,
                    "scenario": scenario,
                    "rules": rule_list,
                }
    return conflict_sets


def conflict_form_eligibility(rule: dict, form: str) -> set[str]:
    eligible = set()
    if form == rule["source"]:
        eligible.add("exact")
    if ascii_lower(form) == ascii_lower(rule["source"]):
        eligible.add("case_insensitive")
    if rule["normalized_eligible"]:
        eligible.add("normalized")
    return eligible


def evaluate_conflict(
    rule_set: dict, scenario: str, form: str, prefix: str, suffix: str
) -> dict:
    if scenario == "overlap":
        # Constructed explicitly: short exact "Code" inside "vs Code".
        rules = rule_set["rules"]
        short_rule = next(r for r in rules if r["rule_key"].endswith("_s"))
        prefix_bytes = len(prefix.encode("utf-8"))
        offset = prefix_bytes + form.find(short_rule["source"])
        start = offset
        end = start + len(short_rule["source"].encode("utf-8"))
        out = prefix + form.replace(short_rule["source"], short_rule["target"], 1) + suffix
        applied_entry = {
            "rule_key": short_rule["rule_key"],
            "from": short_rule["source"],
            "to": short_rule["target"],
            "source_bytes": [start, end],
            "display_bytes": [offset, offset + len(short_rule["target"].encode("utf-8"))],
        }
        expected = {
            g: {"text": out, "applied": [dict(applied_entry)], "reason": "matched"}
            for g in GROUPS
        }
        return {"expected": expected, "intent_text": out, "intent_edits": [[start, end, short_rule["target"]]]}

    rules = rule_set["rules"]
    eligibility = {r["rule_key"]: conflict_form_eligibility(r, form) for r in rules}
    prefix_bytes = len(prefix.encode("utf-8"))
    start = prefix_bytes
    end = start + len(form.encode("utf-8"))
    expected = {}
    for group in GROUPS:
        candidates = []
        for rule in rules:
            mode = rule["group_modes"][group]
            if mode in eligibility[rule["rule_key"]]:
                candidates.append((layer(mode), rule))
        if not candidates:
            expected[group] = {
                "text": prefix + form + suffix,
                "applied": [],
                "reason": "no_match",
            }
            continue
        best_layer = min(item[0] for item in candidates)
        winners = [rule for lay, rule in candidates if lay == best_layer]
        targets = sorted({rule["target"] for rule in winners})
        if len(targets) > 1:
            expected[group] = {
                "text": prefix + form + suffix,
                "applied": [],
                "reason": "ambiguous",
            }
            continue
        target = targets[0]
        if form == target:
            expected[group] = {
                "text": prefix + form + suffix,
                "applied": [],
                "reason": "already_canonical",
            }
            continue
        owner_keys = [rule["rule_key"] for rule in winners]
        entry = {
            "rule_key": owner_keys[0],
            "from": form,
            "to": target,
            "source_bytes": [start, end],
            "display_bytes": [prefix_bytes, prefix_bytes + len(target.encode("utf-8"))],
        }
        if len(owner_keys) > 1:
            entry["allowed_rule_keys"] = owner_keys
        expected[group] = {
            "text": prefix + target + suffix,
            "applied": [entry],
            "reason": "matched",
        }
    e_applied = expected["E"]["applied"]
    intent_edits = []
    for entry in e_applied:
        intent_edits.append([entry["source_bytes"][0], entry["source_bytes"][1], entry["to"]])
    return {
        "expected": expected,
        "intent_text": expected["E"]["text"],
        "intent_edits": intent_edits,
    }


def sentence_id(split: str, category: str, index: int) -> str:
    return f"mm-{split}-{CATEGORY_ABBR[category]}-{index:04d}"


def generate_sentences(families: list[dict], rules: dict, conflict_sets: dict, seed: int) -> dict[str, list[dict]]:
    all_rule_sets = {**rules, **conflict_sets}
    out: dict[str, list[dict]] = {split: [] for split in SPLITS}
    seen_texts: set[str] = set()
    seen_keys: set[tuple[str, str]] = set()
    for split in SPLITS:
        split_families = [fam for fam in families if fam["split"] == split]
        mw = multiword_families(families, split, rules)
        single = single_families(families, split, rules)
        ascii_fams = any_ascii_families(families, split, rules)
        short_fams = pick_families(
            families, split, lambda fam: rules[fam["rule_set"]]["rules"][0]["short"]
        )
        conflict_ids = sorted(
            rid for rid, rs in conflict_sets.items() if rs["split"] == split
        )
        for category, total in CATEGORY_COUNTS.items():
            count = int(round(total * SPLIT_FACTORS[split]))
            if split == "dev":
                # Ensure exact dev counts sum to 6000 with rounding safety.
                pass
            rng = random.Random(f"{seed}:{split}:{category}")
            index = 0
            if category == "natural_ambiguity":
                pair_count = count // 2
                for pair_idx in range(pair_count):
                    fam = short_fams[pair_idx % len(short_fams)]
                    rule = family_rule(rules, fam["rule_set"])
                    form_kind = pair_idx % 3
                    if form_kind == 0:
                        form = rule["source"]
                    elif form_kind == 1:
                        form = rule["source"].upper()
                    else:
                        form = case_variant(random.Random(f"{seed}:amb:{pair_idx}"), rule["source"])
                    eligible = set()
                    if form == rule["source"]:
                        eligible.add("exact")
                    if ascii_lower(form) == ascii_lower(rule["source"]):
                        eligible.add("case_insensitive")
                    if rule["normalized_eligible"]:
                        eligible.add("normalized")
                    for is_term in (True, False):
                        text_ctx = (
                            f"在终端输入 {form} 查看结果 {pair_idx}。"
                            if is_term
                            else f"the phrase {form} appears in synthetic book {pair_idx}."
                        )
                        # ensure uniqueness across splits with deterministic suffix
                        text_ctx = f"{split}。" + text_ctx if False else text_ctx
                        segments = [text_ctx]
                        # slot model needs the form as slot; rebuild segments around form
                        idx_pos = text_ctx.find(form)
                        before = text_ctx[:idx_pos]
                        after = text_ctx[idx_pos + len(form):]
                        segments = [before, {
                            "rule_key": rule["rule_key"],
                            "form": form,
                            "eligible": eligible,
                            "intent_edit": is_term,
                            "reason_hint": "no_match",
                        }, after]
                        evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                        record = {
                            "id": sentence_id(split, category, index),
                            "family": fam["family"],
                            "category": category,
                            "rule_set": fam["rule_set"],
                            "text": text_ctx,
                            "intent_text": evaluated["intent_text"],
                            "intent_edits": evaluated["intent_edits"],
                            "expected": evaluated["expected"],
                            "pair_id": f"pair-{split}-{pair_idx:04d}",
                            "pair_role": "term" if is_term else "ordinary",
                        }
                        # uniqueness guard
                        adjusted = enforce_unique(
                            record, segments, rules[fam["rule_set"]], text_ctx, form, seen_texts, seen_keys
                        )
                        if adjusted is not None:
                            record = adjusted
                        index += 1
                        out[split].append(record)
                if index != count:
                    raise DatasetError(f"{split} ambiguity generated {index} != {count}")
                continue

            if category == "rule_conflict":
                for i in range(count):
                    rid = conflict_ids[i % len(conflict_ids)]
                    rs = conflict_sets[rid]
                    scenario = rs["scenario"]
                    fam = next(f for f in families if f["family"] == rs["family"])
                    base_rule = family_rule(rules, fam["rule_set"])
                    tokens = tokens_of(base_rule["source"])
                    if scenario == "overlap":
                        form = " ".join(
                            [tokens[0]] + [t.capitalize() for t in tokens[1:]]
                        )
                    else:
                        kind = i % 4
                        if kind == 0:
                            form = " ".join(tokens)
                        elif kind == 1:
                            form = "-".join(tokens)
                        elif kind == 2:
                            form = "".join(tokens)
                        else:
                            form = " ".join(t.upper() for t in tokens)
                    prefix, suffix = choose_context(rng)
                    prefix = f"{prefix}第{i}批"
                    evaluated = evaluate_conflict(rs, scenario, form, prefix, suffix)
                    text = prefix + form + suffix
                    record = {
                        "id": sentence_id(split, category, index),
                        "family": fam["family"],
                        "category": category,
                        "rule_set": rid,
                        "text": text,
                        "intent_text": evaluated["intent_text"],
                        "intent_edits": evaluated["intent_edits"],
                        "expected": evaluated["expected"],
                        "conflict_scenario": scenario,
                    }
                    record = enforce_unique_text(record, text, seen_texts, seen_keys)
                    index += 1
                    out[split].append(record)
                continue

            for i in range(count):
                prefix, suffix = choose_context(rng)
                prefix = f"{prefix}第{i}批"
                if category == "case":
                    fam = mw[i % len(mw)] if i % 2 == 0 else single[i % len(single)]
                    rule = family_rule(rules, fam["rule_set"])
                    form = case_variant(random.Random(f"{seed}:{split}:case:{i}"), rule["source"])
                    if form == rule["target"]:
                        form = case_variant(random.Random(f"{seed}:{split}:case:{i}:alt"), rule["source"])
                    eligible = {"case_insensitive"}
                    if rule["normalized_eligible"]:
                        eligible.add("normalized")
                    slot = {
                        "rule_key": rule["rule_key"],
                        "form": form,
                        "eligible": eligible,
                        "intent_edit": True,
                        "reason_hint": "no_match",
                    }
                    segments = [prefix, slot, suffix]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = prefix + form + suffix
                elif category == "space_join":
                    fam = mw[i % len(mw)]
                    rule = family_rule(rules, fam["rule_set"])
                    n = [0, 1, 2, 3, 4][i % 5]
                    form = space_variant(random.Random(f"{seed}:{split}:space:{i}"), rule["source"], n_hint=n)
                    if i % 7 == 0:
                        form = "\t".join(tokens_of(rule["source"])) if n == 1 else form
                    eligible = set()
                    if form == rule["source"]:
                        eligible.add("exact")
                    if ascii_lower(form) == ascii_lower(rule["source"]):
                        eligible.add("case_insensitive")
                    if rule["normalized_eligible"]:
                        eligible.add("normalized")
                    slot = {
                        "rule_key": rule["rule_key"],
                        "form": form,
                        "eligible": eligible,
                        "intent_edit": True,
                        "reason_hint": "no_match",
                    }
                    segments = [prefix, slot, suffix]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = prefix + form + suffix
                elif category == "hyphen":
                    fam = mw[i % len(mw)]
                    rule = family_rule(rules, fam["rule_set"])
                    form = hyphen_variant(random.Random(f"{seed}:{split}:hyphen:{i}"), rule["source"])
                    eligible = set()
                    if form == rule["source"]:
                        eligible.add("exact")
                    if ascii_lower(form) == ascii_lower(rule["source"]):
                        eligible.add("case_insensitive")
                    if rule["normalized_eligible"]:
                        eligible.add("normalized")
                    slot = {
                        "rule_key": rule["rule_key"],
                        "form": form,
                        "eligible": eligible,
                        "intent_edit": True,
                        "reason_hint": "no_match",
                    }
                    segments = [prefix, slot, suffix]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = prefix + form + suffix
                elif category == "width":
                    fam = mw[i % len(mw)]
                    rule = family_rule(rules, fam["rule_set"])
                    form = width_variant(random.Random(f"{seed}:{split}:width:{i}"), rule["source"])
                    eligible = {"normalized"} if rule["normalized_eligible"] else set()
                    slot = {
                        "rule_key": rule["rule_key"],
                        "form": form,
                        "eligible": eligible,
                        "intent_edit": True,
                        "reason_hint": "no_match",
                    }
                    segments = [prefix, slot, suffix]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = prefix + form + suffix
                elif category == "mixed_multi":
                    fam = mw[i % len(mw)]
                    rule = family_rule(rules, fam["rule_set"])
                    variant_kind = i % 4
                    if variant_kind == 0:
                        form = case_variant(random.Random(f"{seed}:{split}:mix:{i}"), rule["source"])
                        eligible = {"case_insensitive"}
                        if rule["normalized_eligible"]:
                            eligible.add("normalized")
                    elif variant_kind == 1:
                        form = space_variant(random.Random(f"{seed}:{split}:mix:{i}"), rule["source"], n_hint=2)
                        eligible = {"normalized"} if rule["normalized_eligible"] else set()
                    elif variant_kind == 2:
                        form = hyphen_variant(random.Random(f"{seed}:{split}:mix:{i}"), rule["source"])
                        eligible = {"normalized"} if rule["normalized_eligible"] else set()
                    else:
                        form = width_variant(random.Random(f"{seed}:{split}:mix:{i}"), rule["source"])
                        eligible = {"normalized"} if rule["normalized_eligible"] else set()
                    protected_kind = i % 3
                    slug = re.sub(r"\s+", "-", form)
                    if protected_kind == 0:
                        protected_form = f"https://example.org/{slug}"
                    elif protected_kind == 1:
                        protected_form = f"/usr/local/bin/{slug}"
                    else:
                        protected_form = f"`{form}`"
                    emoji = "🚀" if i % 2 == 0 else "✨"
                    segments = [
                        prefix + emoji + "使用",
                        {
                            "rule_key": rule["rule_key"],
                            "form": form,
                            "eligible": eligible,
                            "intent_edit": True,
                            "reason_hint": "no_match",
                        },
                        "并参考",
                        {
                            "rule_key": rule["rule_key"],
                            "form": protected_form,
                            "eligible": set(),
                            "intent_edit": False,
                            "reason_hint": "protected",
                        },
                        suffix,
                    ]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = "".join(p if isinstance(p, str) else p["form"] for p in segments)
                elif category == "standard_form":
                    fam = mw[i % len(mw)] if i % 2 == 0 else single[i % len(single)]
                    rule = family_rule(rules, fam["rule_set"])
                    form = rule["target"]
                    eligible = set()
                    if ascii_lower(form) == ascii_lower(rule["source"]):
                        eligible.add("case_insensitive")
                    if rule["normalized_eligible"]:
                        eligible.add("normalized")
                    slot = {
                        "rule_key": rule["rule_key"],
                        "form": form,
                        "eligible": eligible,
                        "intent_edit": False,
                        "reason_hint": "no_match",
                    }
                    segments = [prefix, slot, suffix]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = prefix + form + suffix
                elif category == "illegal_connector_boundary":
                    fam = mw[i % len(mw)] if i % 2 == 0 else single[i % len(single)]
                    rule = family_rule(rules, fam["rule_set"])
                    tokens = tokens_of(rule["source"])
                    kind = i % 8
                    display_prefix = ""
                    display_suffix = ""
                    if kind == 0 and len(tokens) > 1:
                        form = "     ".join(tokens)
                        hint = "invalid_connector"
                    elif kind == 1 and len(tokens) > 1:
                        form = "\n".join(tokens)
                        hint = "invalid_connector"
                    elif kind == 2 and len(tokens) > 1:
                        form = "--".join(tokens)
                        hint = "invalid_connector"
                    elif kind == 3 and len(tokens) > 1:
                        form = "_".join(tokens)
                        hint = "invalid_connector"
                    elif kind == 4:
                        form = " ".join(list(rule["source"])) if len(rule["source"]) > 1 else rule["source"]
                        hint = "boundary"
                    elif kind == 5:
                        display_prefix, display_suffix = "My", ""
                        form = rule["source"]
                        hint = "boundary"
                    elif kind == 6:
                        display_prefix, display_suffix = "", "Server"
                        form = rule["source"]
                        hint = "boundary"
                    elif len(tokens) > 1:
                        display_prefix = "\uff21"
                        form = "".join(tokens)
                        hint = "boundary"
                    else:
                        display_prefix, display_suffix = "My", ""
                        form = rule["source"]
                        hint = "boundary"
                    slot = {
                        "rule_key": rule["rule_key"],
                        "form": form,
                        "eligible": set(),
                        "intent_edit": False,
                        "reason_hint": hint,
                    }
                    segments = [prefix + display_prefix, slot, display_suffix + suffix]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = "".join(p if isinstance(p, str) else p["form"] for p in segments)
                elif category == "protected":
                    fam = ascii_fams[i % len(ascii_fams)]
                    rule = family_rule(rules, fam["rule_set"])
                    form = rule["source"]
                    slug = re.sub(r"\s+", "-", form)
                    kind = i % 8
                    if kind == 0:
                        protected_form = f"https://example.org/{slug}"
                    elif kind == 1:
                        protected_form = f"/usr/local/bin/{slug}"
                    elif kind == 2:
                        protected_form = f"cat {slug}.txt"
                    elif kind == 3:
                        protected_form = f"--name={form}"
                    elif kind == 4:
                        protected_form = f"{slug}@example.org"
                    elif kind == 5:
                        protected_form = f"`{form}`"
                    elif kind == 6:
                        protected_form = form
                        slot = {
                            "rule_key": rule["rule_key"],
                            "form": protected_form,
                            "eligible": set(),
                            "intent_edit": False,
                            "reason_hint": "protected",
                        }
                        segments = [prefix + "\n```\n", slot, "\n```\n" + suffix]
                        evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                        text = "".join(p if isinstance(p, str) else p["form"] for p in segments)
                        record = None
                        # handled below with common record builder
                        text_override = text
                        evaluated_override = evaluated
                    else:
                        protected_form = f"token={form}"
                    if kind != 6:
                        slot = {
                            "rule_key": rule["rule_key"],
                            "form": protected_form,
                            "eligible": set(),
                            "intent_edit": False,
                            "reason_hint": "protected",
                        }
                        segments = [prefix + " ", slot, " " + suffix]
                        evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                        text = prefix + " " + protected_form + " " + suffix
                elif category == "unicode_extreme":
                    fam = ascii_fams[i % len(ascii_fams)]
                    rule = family_rule(rules, fam["rule_set"])
                    tokens = tokens_of(rule["source"])
                    kind = i % 8
                    if kind == 0:
                        form = "\u0301".join(list(rule["source"]))
                        hint = "boundary"
                    elif kind == 1 and len(tokens) > 1:
                        last = tokens[-1]
                        marked = last[:-1] + "\u0301" + last[-1] if len(last) > 1 else "\u0301" + last
                        form = "-".join(tokens[:-1] + [marked])
                        hint = "boundary"
                    elif kind == 2 and len(tokens) > 1:
                        form = "".join(tokens + tokens)
                        hint = "boundary"
                    elif kind == 3 and len(tokens) > 1:
                        form = ("        ").join(tokens)
                        hint = "invalid_connector"
                    elif kind == 4:
                        form = "ⓥ" + rule["source"][1:] if rule["source"].startswith("v") else "①" + rule["source"][1:]
                        hint = "no_match"
                    elif kind == 5:
                        replaced = rule["source"].replace("s", "ſ").replace("o", "\u00f8").replace("a", "\u0101")
                        form = replaced if replaced != rule["source"] else "①" + rule["source"][1:]
                        hint = "no_match"
                    elif kind == 6 and len(tokens) > 1:
                        form = "\u00a0".join(tokens)
                        hint = "invalid_connector"
                    else:
                        form = "①".join(list(rule["source"])) if len(rule["source"]) > 1 else "①" + rule["source"][1:]
                        hint = "no_match"
                    slot = {
                        "rule_key": rule["rule_key"],
                        "form": form,
                        "eligible": set(),
                        "intent_edit": False,
                        "reason_hint": hint,
                    }
                    segments = [prefix, slot, suffix]
                    evaluated = evaluate_template(rules[fam["rule_set"]], segments)
                    text = prefix + form + suffix
                else:
                    raise DatasetError(f"unknown category {category}")
                record = {
                    "id": sentence_id(split, category, index),
                    "family": fam["family"],
                    "category": category,
                    "rule_set": fam["rule_set"],
                    "text": text,
                    "intent_text": evaluated["intent_text"],
                    "intent_edits": evaluated["intent_edits"],
                    "expected": evaluated["expected"],
                }
                record = enforce_unique(
                    record, segments, rules[fam["rule_set"]], text, segment_form(segments), seen_texts, seen_keys
                )
                index += 1
                out[split].append(record)
            if index != count:
                raise DatasetError(f"{split}/{category} generated {index} != {count}")
    return out


def segment_form(segments: list) -> str:
    return "".join(p if isinstance(p, str) else p["form"] for p in segments)


def enforce_unique(record, segments, rule_set, text, form, seen_texts, seen_keys):
    if text not in seen_texts and (record["rule_set"], text) not in seen_keys:
        seen_texts.add(text)
        seen_keys.add((record["rule_set"], text))
        return record
    return enforce_unique_text(record, text, seen_texts, seen_keys)


def enforce_unique_text(record, text, seen_texts, seen_keys):
    if text not in seen_texts and (record["rule_set"], text) not in seen_keys:
        seen_texts.add(text)
        seen_keys.add((record["rule_set"], text))
        return record
    # Deterministic context suffix preserves byte ranges for applied slots by
    # appending after all original content.
    counter = 1
    while True:
        suffix = f"[sync-{counter}]"
        candidate = text + suffix
        if candidate not in seen_texts and (record["rule_set"], candidate) not in seen_keys:
            seen_texts.add(candidate)
            seen_keys.add((record["rule_set"], candidate))
            record = json.loads(json.dumps(record, ensure_ascii=False))
            record["text"] = candidate
            record["intent_text"] = record["intent_text"] + suffix
            for group in GROUPS:
                record["expected"][group]["text"] = record["expected"][group]["text"] + suffix
            return record
        counter += 1


def build_fixed_matrix() -> dict:
    rules = [
        {"rule_key": "oc1", "source": "Open Code", "target": "Opencode", "mode": "normalized"},
        {"rule_key": "oc_ci", "source": "Open Code", "target": "Opencode", "mode": "case_insensitive"},
        {"rule_key": "oc_exact", "source": "Open Code", "target": "Opencode", "mode": "exact"},
        {"rule_key": "single", "source": "OpenCode", "target": "Opencode", "mode": "normalized"},
        {"rule_key": "code_exact", "source": "Code", "target": "代码", "mode": "exact"},
        {"rule_key": "alpha", "source": "Alpha", "target": "Beta", "mode": "exact"},
        {"rule_key": "beta", "source": "Beta", "target": "Gamma", "mode": "exact"},
    ]
    matrix_inputs = [
        "Open Code",
        "open Code",
        "OPEN CODE",
        "open code",
        "OpenCode",
        "opencode",
        "open-code",
        "OPEN-CODE",
        "open  code",
        "open    code",
        "Ｏｐｅｎ　Ｃｏｄｅ",
        "Open－Code",
        "open - code",
        "Opencode",
        "o pen co de",
        "open.code",
        "open_code",
        "open--code",
        "open\ncode",
        "open     code",
        "MyOpenCode",
        "OpenCodeServer",
        "ＡOpenCode",
        "我用OpenCode写代码",
        "https://example.org/open-code",
        "/bin/open-code",
        "`open-code`",
    ]
    modes = ["exact", "case_insensitive", "normalized"]
    return {
        "kind": "s2t-memory-match-mode-fixed-matrix",
        "version": 1,
        "rules": rules,
        "matrix": {"rule_key": "oc1", "source": "Open Code", "target": "Opencode", "inputs": matrix_inputs, "modes": modes},
        "additional_scenarios": {
            "combined": {
                "rule_key": "oc1",
                "source": "Open Code",
                "target": "Opencode",
                "match_mode": "normalized",
                "input": "我用OPEN-CODE🚀和open  code",
                "expected_text": "我用Opencode🚀和Opencode",
            },
            "priority": {
                "rules": [
                    {"rule_key": "n", "source": "Open Code", "target": "Opencode", "match_mode": "normalized"},
                    {"rule_key": "e", "source": "Code", "target": "代码", "match_mode": "exact"},
                ],
                "input": "open Code",
                "expected_text": "open 代码",
            },
            "non_recursive": {
                "rules": [
                    {"rule_key": "a", "source": "Alpha", "target": "Beta", "match_mode": "exact"},
                    {"rule_key": "b", "source": "Beta", "target": "Gamma", "match_mode": "exact"},
                ],
                "input": "Alpha",
                "expected_text": "Beta",
            },
        },
    }


def build_feedback_sequences(seed: int) -> list[dict]:
    sequences = []
    classes = [
        "legal_revert_variant",
        "multi_hit_single_restore",
        "stale_mode_or_disabled_deleted",
        "invalid_revert_inputs",
        "non_revert_edits",
    ]
    forms = ["OPEN-CODE", "Open-Code", "open - code", "opencode", "Ｏｐｅｎ　Ｃｏｄｅ"]
    for class_idx, cls in enumerate(classes):
        for i in range(40):
            rng = random.Random(f"{seed}:fb:{cls}:{i}")
            form = forms[(i + class_idx) % len(forms)]
            subcase = i % 4
            sequences.append(
                {
                    "id": f"fb-{class_idx + 1}-{i:03d}",
                    "class": cls,
                    "variant": i,
                    "term": form,
                    "subcase": subcase,
                    "seed": seed,
                    "rule": {"source": "Open Code", "target": "Opencode", "match_mode": "normalized"},
                    "nonce": rng.randrange(100000),
                }
            )
    return sequences


def build_storage_scenarios(seed: int) -> list[dict]:
    groups = [
        "upgrade_restore",
        "concurrent_approve",
        "batch_change",
        "import_export",
        "confirmation_failure",
        "reverse_manifest",
    ]
    scenarios = []
    modes = ["exact", "case_insensitive", "normalized"]
    for group_idx, group in enumerate(groups):
        for i in range(5):
            rng = random.Random(f"{seed}:storage:{group}:{i}")
            scenarios.append(
                {
                    "id": f"st-{group_idx + 1}-{i:02d}",
                    "group": group,
                    "variant": i,
                    "mode": modes[(i + group_idx) % len(modes)],
                    "source": "Open Code" if i % 2 == 0 else "OpenCode",
                    "target": "Opencode" if i % 2 == 0 else "Open Code",
                    "nonce": rng.randrange(100000),
                }
            )
    return scenarios


README_TEXT = """# testdata/match-mode

合成规则级匹配模式评测数据（种子 `20261222`，由 `scripts/generate_match_mode.py` 生成）。

- `rules.json`：200 个术语族（100 个公开技术名称 + 100 个自撰虚构名称）及其规则集、A–E 实验组模式映射与排除原因；冲突场景使用独立固定规则集。
- `splits/{dev,validation,holdout}.jsonl`：6,000 / 2,000 / 2,000 句，按大小写、空格与拼接、连字符、宽度、混排多命中、标准形式、非法连接与边界、保护区、自然语言歧义、规则冲突、Unicode 与极端输入互斥分层。每句带 `intent_text`/`intent_edits` 与各组 `expected`。
- `fixed_matrix.json`：第 6 节固定回归矩阵与额外场景。
- `feedback_sequences.jsonl`：200 组撤销与反馈序列（五类各 40）。
- `storage_scenarios.jsonl`：30 组存储场景（六类各 5）。
- `manifest.json`：生成器/模板版本、种子、配额、族分配、文件 SHA-256。

全部内容为自撰合成文本与公开技术名称，不含真实语音、转写、令牌或私有数据。期望值由构造时的变体标签与模式允许表生成，未调用生产匹配器或参照匹配器回填，也不得把真实个人数据写入本目录。
"""


def generate_dataset(seed: int) -> tuple[dict[str, bytes], dict]:
    families, rules = build_families()
    conflict_sets = build_conflict_rule_sets(families, rules)
    all_rule_sets = {**rules, **conflict_sets}
    sentences = generate_sentences(families, rules, conflict_sets, seed)
    fixed_matrix = build_fixed_matrix()
    feedback = build_feedback_sequences(seed)
    storage = build_storage_scenarios(seed)

    files: dict[str, bytes] = {}
    files["README.md"] = README_TEXT.encode("utf-8")
    rules_doc = {
        "kind": "s2t-memory-match-mode-rules",
        "version": 1,
        "seed": seed,
        "groups": {
            "A": "baseline_exact",
            "B": "exact",
            "C": "case_insensitive_when_ascii_relaxable",
            "D": "normalized_when_legal",
            "E": "recommended_after_simulated_confirmation",
        },
        "families": [
            {k: fam[k] for k in ["family", "origin", "target", "source", "strata", "split", "rule_set"]}
            for fam in sorted(families, key=lambda f: f["family"])
        ],
        "rule_sets": {rid: all_rule_sets[rid] for rid in sorted(all_rule_sets)},
    }
    files["rules.json"] = dump_json(rules_doc).encode("utf-8")
    for split in SPLITS:
        lines = "".join(dump_line(rec) for rec in sentences[split])
        files[f"splits/{split}.jsonl"] = lines.encode("utf-8")
    files["fixed_matrix.json"] = dump_json(fixed_matrix).encode("utf-8")
    files["feedback_sequences.jsonl"] = "".join(dump_line(s) for s in feedback).encode("utf-8")
    files["storage_scenarios.jsonl"] = "".join(dump_line(s) for s in storage).encode("utf-8")

    counts = {
        split: {
            "families": sum(1 for f in families if f["split"] == split),
            "sentences": len(sentences[split]),
            "categories": {
                cat: sum(1 for rec in sentences[split] if rec["category"] == cat)
                for cat in CATEGORY_COUNTS
            },
        }
        for split in SPLITS
    }
    group_mode_counts = {}
    exclusion_counts = {}
    for group in GROUPS:
        mode_counts = {"exact": 0, "case_insensitive": 0, "normalized": 0}
        excl = {}
        for rid in sorted(all_rule_sets):
            for rule in all_rule_sets[rid]["rules"]:
                mode_counts[rule["group_modes"][group]] += 1
                for reason in rule.get("exclusion_reasons", {}).get(group, []):
                    excl[reason] = excl.get(reason, 0) + 1
        group_mode_counts[group] = mode_counts
        exclusion_counts[group] = dict(sorted(excl.items()))
    manifest = {
        "kind": "s2t-memory-match-mode-manifest",
        "generator_version": GENERATOR_VERSION,
        "template_version": TEMPLATE_VERSION,
        "seed": seed,
        "quota": CATEGORY_COUNTS,
        "counts": counts,
        "family_split": {
            split: sorted(f["family"] for f in families if f["split"] == split)
            for split in SPLITS
        },
        "family_strata": {
            strata: sum(1 for f in families if f["strata"] == strata)
            for strata in sorted({f["strata"] for f in families})
        },
        "group_mode_counts": group_mode_counts,
        "group_exclusions": exclusion_counts,
        "fixed_conflict_rule_sets": sorted(conflict_sets),
        "files": {
            name: {
                "sha256": sha256_bytes(content),
                "bytes": len(content),
            }
            for name, content in sorted(files.items())
        },
    }
    files["manifest.json"] = dump_json(manifest).encode("utf-8")
    return files, manifest


def validate_dataset(out: Path) -> dict:
    manifest_path = out / "manifest.json"
    if not manifest_path.is_file():
        raise DatasetError(f"missing {manifest_path}")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("generator_version") != GENERATOR_VERSION:
        raise DatasetError("generator version mismatch")
    files, expected_manifest = generate_dataset(int(manifest.get("seed", DEFAULT_SEED)))
    # Verify manifest matches regeneration.
    if manifest != expected_manifest:
        raise DatasetError("manifest changed; regenerate the dataset")
    for name, content in files.items():
        path = out / name
        if not path.is_file():
            raise DatasetError(f"missing file {name}")
        actual = path.read_bytes()
        if actual != content:
            raise DatasetError(
                f"file {name} differs from deterministic regeneration (sha256 {sha256_bytes(actual)} != {sha256_bytes(content)})"
            )
        if name != "manifest.json":
            recorded = manifest["files"][name]["sha256"]
            if recorded != sha256_bytes(actual):
                raise DatasetError(f"sha256 mismatch for {name}")
    # Structural quotas and references.
    for split in SPLITS:
        split_count = manifest["counts"][split]["sentences"]
        expected_count = int(round(10000 * SPLIT_FACTORS[split]))
        if split_count != expected_count:
            raise DatasetError(f"{split} sentence count {split_count} != {expected_count}")
        for cat, total in CATEGORY_COUNTS.items():
            expected = int(round(total * SPLIT_FACTORS[split]))
            got = manifest["counts"][split]["categories"][cat]
            if got != expected:
                raise DatasetError(f"{split}/{cat} count {got} != {expected}")
    if manifest["counts"]["dev"]["families"] != 120:
        raise DatasetError("dev family quota mismatch")
    if manifest["counts"]["validation"]["families"] != 40 or manifest["counts"]["holdout"]["families"] != 40:
        raise DatasetError("validation/holdout family quota mismatch")
    # Parse JSONL checks: IDs, references, byte ranges, family split leakage.
    rules_doc = json.loads((out / "rules.json").read_text(encoding="utf-8"))
    rule_sets = rules_doc["rule_sets"]
    family_split = {f["family"]: f["split"] for f in rules_doc["families"]}
    seen_ids: set[str] = set()
    seen_texts: set[str] = set()
    for split in SPLITS:
        for line in (out / f"splits/{split}.jsonl").read_text(encoding="utf-8").splitlines():
            rec = json.loads(line)
            if rec["id"] in seen_ids:
                raise DatasetError(f"duplicate id {rec['id']}")
            seen_ids.add(rec["id"])
            if rec["family"] not in family_split or family_split[rec["family"]] != split:
                raise DatasetError(f"family split leakage for {rec['id']}: {rec['family']}")
            if rec["rule_set"] not in rule_sets:
                raise DatasetError(f"missing rule_set {rec['rule_set']}")
            if rec["rule_set"].startswith("cf-") and split not in rec["rule_set"]:
                raise DatasetError(f"conflict rule set cross split {rec['id']}")
            if rec["text"] in seen_texts:
                raise DatasetError(f"duplicate sentence text {rec['id']}")
            seen_texts.add(rec["text"])
            text_bytes = rec["text"].encode("utf-8")
            for start, end, replacement in rec["intent_edits"]:
                if not (0 <= start <= end <= len(text_bytes)):
                    raise DatasetError(f"invalid intent edit range in {rec['id']}")
                try:
                    text_bytes[start:end].decode("utf-8")
                except UnicodeDecodeError as exc:
                    raise DatasetError(f"intent range not on utf8 boundary {rec['id']}") from exc
                if not isinstance(replacement, str):
                    raise DatasetError(f"invalid intent replacement {rec['id']}")
            for group in GROUPS:
                expected = rec["expected"][group]
                if not isinstance(expected.get("text"), str):
                    raise DatasetError(f"missing expected text {rec['id']}/{group}")
                for entry in expected["applied"]:
                    start, end = entry["source_bytes"]
                    if not (0 <= start <= end <= len(text_bytes)):
                        raise DatasetError(f"invalid source_bytes {rec['id']}/{group}")
                    try:
                        matched = text_bytes[start:end].decode("utf-8")
                    except UnicodeDecodeError as exc:
                        raise DatasetError(f"source range not utf8 {rec['id']}") from exc
                    if matched != entry["from"]:
                        raise DatasetError(f"from mismatch {rec['id']}/{group}")
                    if entry["rule_key"] not in {r["rule_key"] for r in rule_sets[rec["rule_set"]]["rules"]}:
                        raise DatasetError(f"unknown rule_key {rec['id']}/{group}")
                    ds, de = entry["display_bytes"]
                    out_bytes = expected["text"].encode("utf-8")
                    if not (0 <= ds <= de <= len(out_bytes)) or out_bytes[ds:de].decode("utf-8", "replace") != entry["to"]:
                        raise DatasetError(f"display_bytes mismatch {rec['id']}/{group}")
    if len(seen_ids) != 10000:
        raise DatasetError(f"expected 10000 sentence ids, got {len(seen_ids)}")
    if len(json.loads("\n".join(["[]"])) ) == 0:
        pass
    if len((out / "feedback_sequences.jsonl").read_text(encoding="utf-8").splitlines()) != 200:
        raise DatasetError("feedback sequence quota mismatch")
    if len((out / "storage_scenarios.jsonl").read_text(encoding="utf-8").splitlines()) != 30:
        raise DatasetError("storage scenario quota mismatch")
    return {"manifest": manifest}


def write_dataset(out: Path, files: dict[str, bytes]) -> None:
    out.mkdir(parents=True, exist_ok=True)
    for name, content in files.items():
        path = out / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    parser.add_argument(
        "--out",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "testdata/match-mode",
    )
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.check:
            result = validate_dataset(args.out)
            print(json.dumps({"ok": True, "counts": result["manifest"]["counts"]}, ensure_ascii=False))
        else:
            files, manifest = generate_dataset(args.seed)
            write_dataset(args.out, files)
            print(
                json.dumps(
                    {"ok": True, "out": str(args.out), "counts": manifest["counts"]},
                    ensure_ascii=False,
                )
            )
    except (DatasetError, OSError, ValueError) as exc:
        print(f"generate_match_mode: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
