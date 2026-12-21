#!/usr/bin/env python3
"""Deterministic synthetic P0/P1 experience dataset generator.

All text, terms, aliases, project trees and expectations are self-authored
synthetic data. No real transcripts, audio, tokens, session ids or personal
data are used. Fixed seed: 20261221.

Outputs per split:
  cases_<split>.jsonl  request/setup/step inputs (no expected answers)
  gold_<split>.jsonl   expectations keyed by case id (scoring side only)
  manifest.json         seed, version, counts, hashes, collision report (no answers)
  smoke.json            deterministic 60-case smoke subset from calibration
  resources/            synthetic lexicon + technical dictionary used by replay
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import random
import shutil
import sys
import tempfile
import unicodedata
from pathlib import Path

DEFAULT_SEED = 20261221
GENERATOR = "scripts/generate_experience.py"
GENERATOR_VERSION = 1
FIXTURE_VERSION = 1
SPLIT_ORDER = ["calibration", "validation", "test"]
SPLIT_NAMES = ["calibration", "validation", "test"]

CATEGORY_TOTALS = {
    "homophone": 1000,
    "cross_lang": 1000,
    "technical_abbrev": 800,
    "numeric_model": 700,
    "multi_term": 1000,
    "daily_mix": 1000,
    "punctuation": 500,
    "mistake_rewrite": 800,
    "project_isolation": 700,
    "continuous_learning": 1000,
    "negative_competition": 1000,
    "protection": 500,
}

SPLIT_RATIOS = {"calibration": 50, "validation": 20, "test": 30}
SPLIT_CODE = {"calibration": "C", "validation": "V", "test": "T"}
SPLIT_QUOTAS = {
    category: {split: total * ratio // 100 for split, ratio in SPLIT_RATIOS.items()}
    for category, total in CATEGORY_TOTALS.items()
}


class DatasetError(RuntimeError):
    pass


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_json(obj: object) -> str:
    return sha256_bytes(
        json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8")
    )


def dump_json(obj: object) -> str:
    return json.dumps(obj, ensure_ascii=False, indent=2, sort_keys=True) + "\n"


def byte_len(text: str) -> int:
    return len(text.encode("utf-8"))


def byte_span(text: str, needle: str, occurrence: int = 0) -> list[int]:
    starts = []
    pos = 0
    while True:
        idx = text.find(needle, pos)
        if idx < 0:
            break
        starts.append(idx)
        pos = idx + len(needle)
    if occurrence >= len(starts):
        raise DatasetError(f"occurrence {occurrence} missing for {needle!r} in {text!r}")
    start = starts[occurrence]
    return [byte_len(text[:start]), byte_len(text[: start + len(needle)])]


def grapheme_boundaries(text: str) -> set[int]:
    # Python stdlib approximation is sufficient for synthetic fixture validation:
    # reject byte offsets that split UTF-8 or land after a combining mark.
    out = {0, len(text.encode("utf-8"))}
    offset = 0
    for ch in text:
        offset += len(ch.encode("utf-8"))
        out.add(offset)
    return out


def is_valid_utf8_range(text: str, start: int, end: int) -> bool:
    if not (0 <= start <= end <= len(text.encode("utf-8"))):
        return False
    try:
        prefix = text.encode("utf-8")[:start].decode("utf-8")
        whole = text.encode("utf-8")[:end].decode("utf-8")
    except UnicodeDecodeError:
        return False
    if prefix.encode("utf-8") != text.encode("utf-8")[:start]:
        return False
    if whole.encode("utf-8") != text.encode("utf-8")[:end]:
        return False
    return True


# ---------------------------------------------------------------------------
# Synthetic term families
# ---------------------------------------------------------------------------

try:
    from generate_term_cases import PINYIN_GROUPS, GROUPS_BY_KEY, NEAR_PAIRS  # type: ignore
except Exception as exc:  # pragma: no cover
    raise DatasetError(f"cannot import curated pinyin groups: {exc}") from exc

TARGET_BASES = [
    "Vela", "Nova", "Atlas", "Orbit", "Pulse", "Relay", "Nexus", "Prism", "Helix", "Lumen",
    "Cobalt", "Quartz", "Zenith", "Echo", "Delta", "Sigma", "Omega", "Alpha", "Beta", "Gamma",
    "Kappa", "Lambda", "Theta", "Iota", "Rho", "Tau", "Flux", "Titan", "Aether", "Vector",
    "Matrix", "Tensor", "Kernel", "Socket", "Packet", "Signal", "Frame", "Codec", "Buffer", "Cache",
    "Ledger", "Schema", "Policy", "Agent", "Prompt", "Parser", "Loader", "Runner", "Mapper", "Filter",
]

HEXAGON_CHARS = [ch for g in PINYIN_GROUPS for ch in g["chars"] if ch]
TONED_CHARS = [ch for g in PINYIN_GROUPS for ch in g["tones"].values() if ch]
ALL_PINYIN_CHARS = sorted(set(HEXAGON_CHARS + TONED_CHARS))
CHAR_GROUP = {}
for _g in PINYIN_GROUPS:
    for _c in _g["chars"]:
        CHAR_GROUP[_c] = ("main", _g["key"])
    for _tone, _c in _g["tones"].items():
        CHAR_GROUP.setdefault(_c, ("tone", _tone, _g["key"]))

PINYIN_MAP = {}
for _key, _group in GROUPS_BY_KEY.items():
    for _c in _group["chars"]:
        PINYIN_MAP[_c] = _key[:-1]
    for _tk, _tc in _group["tones"].items():
        PINYIN_MAP.setdefault(_tc, _tk[:-1])


def target_name(split: str, category: str, idx: int) -> str:
    base = TARGET_BASES[(idx * 7 + len(category) * 3) % len(TARGET_BASES)]
    code = SPLIT_CODE[split]
    return f"{base}{code}{idx:04d}"


class FamilyPool:
    def __init__(self, seed: int, split: str, category: str):
        self.seed = seed
        self.split = split
        self.category = category
        self.used_aliases: set[str] = set()
        self.used_targets: set[str] = set()

    def _rng(self, salt: int) -> random.Random:
        material = f"{self.seed}|{self.category}|{self.split}|family|{salt}".encode()
        value = int.from_bytes(hashlib.sha256(material).digest()[:16], "big")
        return random.Random(value)

    def next_target(self, idx: int) -> str:
        candidate_idx = idx
        for _ in range(100000):
            candidate = target_name(self.split, self.category, candidate_idx)
            if candidate not in self.used_targets:
                self.used_targets.add(candidate)
                return candidate
            candidate_idx += 7919
        raise DatasetError(f"target collision space exhausted for {self.category}/{self.split}/{idx}")

    def next_alias(self, idx: int, length: int = 3) -> tuple[str, list[str]]:
        rng = self._rng(idx)
        groups = [
            g for g in PINYIN_GROUPS
            if len(g["chars"]) >= 2 and g["tones"]
        ]
        for attempt in range(2000):
            order = list(groups)
            rng.shuffle(order)
            chars = []
            for group in order:
                if len(chars) >= length:
                    break
                pool = group["chars"]
                chars.append(pool[(rng.randrange(len(pool)) + attempt) % len(pool)])
            if len(chars) < length:
                continue
            alias = "".join(chars[:length])
            if len(alias) == length and alias not in self.used_aliases and len(set(alias)) == len(alias):
                self.used_aliases.add(alias)
                return alias, chars[:length]
        raise DatasetError(f"cannot allocate alias for {self.category}/{self.split}/{idx}")

    def homophone_variant(self, chars: list[str], rng: random.Random) -> str:
        options = []
        for pos, ch in enumerate(chars):
            group = None
            for g in PINYIN_GROUPS:
                if ch in g["chars"]:
                    group = g
                    break
            if group is None:
                continue
            for alt in group["chars"]:
                if alt != ch:
                    options.append((pos, alt))
        if not options:
            raise DatasetError("no homophone variant available")
        pos, alt = options[rng.randrange(len(options))]
        out = list(chars)
        out[pos] = alt
        return "".join(out)

    def tone_variant(self, chars: list[str], rng: random.Random) -> str:
        options = []
        for pos, ch in enumerate(chars):
            group = None
            for g in PINYIN_GROUPS:
                if ch in g["chars"]:
                    group = g
                    break
            if group is None:
                continue
            for tone_key, alt in group["tones"].items():
                if alt != ch:
                    options.append((pos, alt))
        if not options:
            raise DatasetError("no tone variant available")
        pos, alt = options[rng.randrange(len(options))]
        out = list(chars)
        out[pos] = alt
        return "".join(out)

    def near_variant(self, chars: list[str], rng: random.Random) -> str:
        options = []
        for pos, ch in enumerate(chars):
            key = PINYIN_MAP.get(ch)
            if key is None:
                continue
            # find group whose base key is near pair
            for a, b in NEAR_PAIRS:
                other = None
                if key == a[:-1]:
                    other = b[:-1]
                elif key == b[:-1]:
                    other = a[:-1]
                if other is None:
                    continue
                for g in PINYIN_GROUPS:
                    if g["key"][:-1] == other:
                        for alt in (g["chars"] or list(g["tones"].values())):
                            if alt != ch:
                                options.append((pos, alt))
        if not options:
            raise DatasetError("no near variant available")
        pos, alt = options[rng.randrange(len(options))]
        out = list(chars)
        out[pos] = alt
        return "".join(out)


# ---------------------------------------------------------------------------
# Dataset builder / validator
# ---------------------------------------------------------------------------

class Builder:
    def __init__(self, seed: int):
        self.seed = seed
        self.cases: dict[str, list[dict]] = {split: [] for split in SPLIT_NAMES}
        self.golds: dict[str, list[dict]] = {split: [] for split in SPLIT_NAMES}
        self.seen_keys: set[str] = set()
        self.seen_ids: set[str] = set()
        self.collisions = 0
        self.category_counts: dict[str, dict[str, int]] = {
            split: {} for split in SPLIT_NAMES
        }
        self.family_split: dict[str, str] = {}
        self.generated_technical_targets: list[str] = []

    def dedup_key(self, setup: dict, steps: list[dict]) -> str:
        # Strip metadata fields that are state setup answers from the key.
        key_obj = {"setup": setup, "steps": steps}
        return sha256_json(key_obj)

    def add(
        self,
        category: str,
        split: str,
        family: str,
        case_id: str,
        setup: dict,
        steps: list[dict],
        expects: list[dict],
        attempt: int = 0,
    ) -> None:
        if len(steps) != len(expects):
            raise DatasetError(f"{case_id}: steps/expects length mismatch")
        if case_id in self.seen_ids:
            raise DatasetError(f"duplicate case id {case_id}")
        key = self.dedup_key(setup, steps)
        if key in self.seen_keys:
            self.collisions += 1
            if attempt > 100:
                raise DatasetError(f"collision limit exceeded for {category}/{family}")
            raise KeyError("collision")
        self.seen_ids.add(case_id)
        self.seen_keys.add(key)
        if family in self.family_split and self.family_split[family] != split:
            raise DatasetError(f"family {family} leaked across splits")
        self.family_split[family] = split
        case = {
            "id": case_id,
            "category": category,
            "split": split,
            "family": family,
            "setup": setup,
            "steps": steps,
        }
        gold = {
            "id": case_id,
            "category": category,
            "split": split,
            "family": family,
            "expects": expects,
        }
        self.cases[split].append(case)
        self.golds[split].append(gold)
        self.category_counts[split][category] = self.category_counts[split].get(category, 0) + 1

    def add_with_retry(
        self,
        category: str,
        split: str,
        family: str,
        case_id: str,
        setup_factory,
        steps_factory,
        expects_factory,
    ) -> None:
        for attempt in range(101):
            setup, steps, expects = setup_factory(attempt), steps_factory(attempt), expects_factory(attempt)
            try:
                self.add(category, split, family, case_id, setup, steps, expects, attempt)
                return
            except KeyError:
                continue
        raise DatasetError(f"cannot resolve collision for {case_id}")


def build_dataset(seed: int) -> tuple[Builder, dict]:
    builder = Builder(seed)
    generators = [
        ("homophone", gen_homophone),
        ("cross_lang", gen_cross_lang),
        ("technical_abbrev", gen_technical_abbrev),
        ("numeric_model", gen_numeric_model),
        ("multi_term", gen_multi_term),
        ("daily_mix", gen_daily_mix),
        ("punctuation", gen_punctuation),
        ("mistake_rewrite", gen_mistake_rewrite),
        ("project_isolation", gen_project_isolation),
        ("continuous_learning", gen_continuous_learning),
        ("negative_competition", gen_negative_competition),
        ("protection", gen_protection),
    ]
    for category, fn in generators:
        for split in SPLIT_NAMES:
            quota = SPLIT_QUOTAS[category][split]
            if quota <= 0:
                continue
            fn(builder, category, split, quota)
    resources = build_resources(builder)
    return builder, resources


# ---------------------------------------------------------------------------
# Resource generation
# ---------------------------------------------------------------------------

def build_resources(builder: Builder) -> dict:
    tech_entries = []
    seen = set()
    for target, category in builder.generated_technical_targets:
        if target in seen:
            continue
        seen.add(target)
        tech_entries.append({"target": target, "category": category})
    tech_entries.sort(key=lambda item: item["target"])
    lexicon_words = [
        {"word": word, "freq": 1000}
        for word in [
            "打开", "检查", "安装", "运行", "配置", "保存", "升级", "使用", "部署", "调试",
            "测试", "编写", "启动", "调用", "查看", "记录", "插件", "项目", "配置", "文档",
            "命令", "接口", "代码", "版本", "说明", "模型", "日志", "仓库", "容器", "镜像",
            "注册", "环境", "系统", "服务", "模块", "流程",
        ]
    ]
    return {
        "technical.json": dump_json({"version": 1, "entries": tech_entries}),
        "lexicon.json": dump_json({
            "provenance": "synthetic experience replay lexicon",
            "seed": DEFAULT_SEED,
            "version": 1,
            "words": lexicon_words,
        }),
    }


# ---------------------------------------------------------------------------
# Category generators
# ---------------------------------------------------------------------------

def _make_gold_correct(
    text: str,
    expected_text: str,
    suggestions: list[dict],
    applied_pairs: list[list[str]] | None = None,
    *,
    mode: str = "exact",
    protected_spans: list[list[int]] | None = None,
    long_sentence: bool = False,
) -> dict:
    return {
        "op": "correct",
        "expected_text": expected_text,
        "applied_pairs": applied_pairs or [],
        "suggestions": suggestions,
        "suggestion_mode": mode,
        "protected_spans": protected_spans or [],
        "long_sentence": long_sentence,
    }


def _suggestion(spans: list[list[int]], source: str, target: str) -> dict:
    return {"start": spans[0], "end": spans[1], "source": source, "target": target}


POSITIVE_TEMPLATES = [
    "打开{wrong}插件",
    "今天打开{wrong}插件",
    "周末检查{wrong}配置",
    "会议结束后升级{wrong}插件",
    "普通用户如何配置{wrong}项目",
    "请先安装{wrong}并查看文档",
    "检查{wrong}的接口说明",
]

NEGATIVE_DAILY_TEMPLATES = [
    "今天在公园散步看到{wrong}。",
    "周末学校组织孩子讨论{wrong}。",
    "会议记录里提到{wrong}的时间。",
    "晚饭后大家一起聊到{wrong}。",
    "普通的生活话题里有{wrong}这两个字。",
    "现在暂时不需要提起{wrong}。",
]


def _simple_alias_case(
    pool: FamilyPool,
    rng: random.Random,
    idx: int,
    *,
    category: str,
    split: str,
    positive: bool,
    template_pool: list[str],
) -> tuple[dict, list[dict], list[dict]]:
    target = pool.next_target(idx * 3 + (0 if positive else 1))
    alias, chars = pool.next_alias(idx * 3 + (0 if positive else 1))
    if positive:
        wrong = pool.homophone_variant(chars, rng) if idx % 3 else pool.tone_variant(chars, rng)
    else:
        wrong = pool.tone_variant(chars, rng) if idx % 2 else pool.homophone_variant(chars, rng)
    template = template_pool[idx % len(template_pool)]
    text = template.format(wrong=wrong, target=target)
    # replace target reference in text with dummy if template used it as context
    if "{target}" in template:
        # use safe technical context word not equal to target to avoid exact leakage
        text = template.format(wrong=wrong, target="项目")
    setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
    span = byte_span(text, wrong)
    if positive:
        expects = [
            _make_gold_correct(
                text,
                text,
                [_suggestion(span, wrong, target)],
            )
        ]
    else:
        expects = [_make_gold_correct(text, text, [])]
    steps = [{"op": "correct", "text": text, "mode": "suggest"}]
    return setup, steps, expects


def gen_homophone(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category)
    rng_seed = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|{split}".encode()).digest()[:8], "big"))
    for i in range(quota):
        raw_idx = i
        def setup_factory(attempt):
            local = random.Random(rng_seed.randrange(1 << 60) + raw_idx * 17 + attempt)
            return _simple_alias_case(pool, local, raw_idx + attempt * 1000, category=category, split=split, positive=True, template_pool=POSITIVE_TEMPLATES)[0]
        # generate deterministically with retries keeping stable family
        for attempt in range(101):
            local = random.Random(rng_seed.randrange(1 << 60) + raw_idx * 17 + attempt)
            setup, steps, expects = _simple_alias_case(
                pool, local, raw_idx + attempt * 1000 + len(builder.seen_ids),
                category=category, split=split, positive=True, template_pool=POSITIVE_TEMPLATES,
            )
            family = f"{category}-{split}-{i // 5}"
            case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"homophone generation failed for {case_id}")


def _load_common_translit() -> dict:
    # Hand-authored pronunciation approximations (toneless syllable units) and
    # Chinese renderings. Common words are split into disjoint pools per split.
    return {
        "common": {
            "calibration": [
                {"target": "Python", "pron": ["pai", "sen"], "zh": ["派", "森"]},
                {"target": "Docker", "pron": ["duo", "ke"], "zh": ["多", "克"]},
                {"target": "Linux", "pron": ["lin", "na", "ke", "si"], "zh": ["林", "纳", "克", "斯"]},
                {"target": "Redis", "pron": ["rui", "di", "si"], "zh": ["瑞", "迪", "斯"]},
                {"target": "Neovim", "pron": ["niu", "wei", "mu"], "zh": ["牛", "维", "姆"]},
                {"target": "Git", "pron": ["ji", "te"], "zh": ["吉", "特"]},
            ],
            "validation": [
                {"target": "Nginx", "pron": ["en", "jin", "ke", "si"], "zh": ["恩", "金", "克", "斯"]},
                {"target": "Kafka", "pron": ["ka", "fu", "ka"], "zh": ["卡", "夫", "卡"]},
                {"target": "Mongo", "pron": ["meng", "ge"], "zh": ["蒙", "格"]},
                {"target": "Ubuntu", "pron": ["wu", "ban", "tu"], "zh": ["乌", "班", "图"]},
                {"target": "Gradle", "pron": ["ge", "rui", "de", "er"], "zh": ["格", "瑞", "德", "尔"]},
                {"target": "Flask", "pron": ["fu", "la", "si", "ke"], "zh": ["弗", "拉", "斯", "克"]},
            ],
            "test": [
                {"target": "Rust", "pron": ["la", "si", "te"], "zh": ["拉", "斯", "特"]},
                {"target": "Tensor", "pron": ["teng", "suo"], "zh": ["腾", "索"]},
                {"target": "Django", "pron": ["jiang", "ge"], "zh": ["姜", "格"]},
                {"target": "Swift", "pron": ["si", "wei", "fu", "te"], "zh": ["斯", "威", "夫", "特"]},
                {"target": "Scala", "pron": ["si", "ka", "la"], "zh": ["斯", "卡", "拉"]},
                {"target": "Kubernetes", "pron": ["ku", "bo", "nai", "ti", "si"], "zh": ["库", "伯", "奈", "蒂", "斯"]},
            ],
        }
    }


# Chinese syllable character table for experiment transliteration inputs and
# generated names. Covers all syllables used by generated fixtures.
SYLLABLE_CHARS = {
    "pai": ["派", "拍"],
    "sen": ["森"],
    "duo": ["多"],
    "ke": ["克", "可"],
    "lin": ["林"],
    "na": ["纳"],
    "si": ["斯"],
    "rui": ["瑞"],
    "di": ["迪"],
    "niu": ["牛"],
    "wei": ["维", "威"],
    "mu": ["姆"],
    "ji": ["吉"],
    "te": ["特"],
    "en": ["恩"],
    "jin": ["金"],
    "ka": ["卡"],
    "fu": ["夫", "弗"],
    "meng": ["蒙"],
    "ge": ["格"],
    "wu": ["乌"],
    "ban": ["班"],
    "tu": ["图"],
    "de": ["德"],
    "er": ["尔"],
    "la": ["拉"],
    "suo": ["索"],
    "teng": ["腾"],
    "jiang": ["姜"],
    "sw": ["斯"],
    "nai": ["奈"],
    "ti": ["蒂"],
    "bo": ["伯"],
    "ku": ["库"],
    "xi": ["西"],
    "lo": ["洛"],
    "vo": ["沃"],
    "ne": ["内"],
    "ks": ["克斯"],
}


def gen_cross_lang(builder: Builder, category: str, split: str, quota: int) -> None:
    common_total = quota * 400 // 1000
    supp_total = quota * 300 // 1000
    missing_total = quota - common_total - supp_total
    common = _load_common_translit()["common"][split]
    templates = [
        "安装{zh}环境",
        "运行{zh}容器",
        "打开{zh}插件",
        "检查{zh}配置",
        "配置{zh}服务",
        "升级{zh}版本",
    ]

    def add_translit_case(group: str, idx: int, target: str, pron: list[str] | None, zh_variants: list[str], expect_targets: list[str]) -> None:
        zh = zh_variants[idx % len(zh_variants)]
        template = templates[idx % len(templates)]
        prefixes = ["请先", "现在", "然后", "重新", "今天", "先", "再", "最后", "需要", "可以", "马上", "稍后"]
        prefix = prefixes[(idx // len(templates)) % len(prefixes)]
        text = prefix + template.format(zh=zh)
        targets_setup = [{"target": target, "group": group}]
        if pron is not None:
            targets_setup[0]["pronunciation"] = pron
        case_id = f"{category}-{SPLIT_CODE[split]}-{idx:05d}"
        family = f"{category}-{split}-{group}-{idx // 5}"
        setup = {"translit_targets": targets_setup}
        steps = [{"op": "translit", "text": text, "enabled": True}]
        expects = [{"op": "translit", "expected_targets": expect_targets, "group": group}]
        for attempt in range(20):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                return
            except KeyError:
                zh = zh_variants[(idx + attempt + 1) % len(zh_variants)]
                prefix = prefixes[(idx // len(templates) + attempt + 1) % len(prefixes)]
                text = prefix + templates[(idx + attempt) % len(templates)].format(zh=zh)
                steps = [{"op": "translit", "text": text, "enabled": True}]
                continue
        raise DatasetError(f"translit collision {case_id}")

    idx = 0
    # common pronunciation group
    for i in range(common_total):
        entry = common[i % len(common)]
        zh_variants = ["".join(entry["zh"])]
        add_translit_case("common", idx, entry["target"], entry["pron"], zh_variants, [entry["target"]])
        idx += 1
    # supplemental synthetic project names
    syls = [
        ("pai", "sen"), ("duo", "ke"), ("wei", "la", "ke"), ("niu", "wei", "te"),
        ("xi", "ke", "te"), ("lo", "ke", "er"), ("vo", "la", "si"), ("ne", "ke", "si"),
        ("ka", "lin", "de"), ("fu", "la", "ke"), ("meng", "ke", "si"), ("rui", "de", "si"),
    ]
    for i in range(supp_total):
        base = syls[(i // 3) % len(syls)]
        pron = list(base)
        zh_chars = []
        for syl in pron:
            opts = SYLLABLE_CHARS.get(syl) or SYLLABLE_CHARS.get("si")
            zh_chars.append(opts[(i + len(zh_chars)) % len(opts)])
        zh = "".join(zh_chars)
        target = f"Proj{SPLIT_CODE[split]}{i:04d}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{idx:05d}"
        family = f"{category}-{split}-supplemental-{idx // 5}"
        setup = {"translit_targets": [{"target": target, "pronunciation": pron, "group": "supplemental"}]}
        prefixes = ["请先", "现在", "然后", "重新", "今天", "先", "再", "最后", "需要", "可以", "马上", "稍后"]
        chosen_tpl = templates[idx % len(templates)]
        prefix = prefixes[(idx // len(templates)) % len(prefixes)]
        if idx >= len(templates) * len(prefixes):
            suffix = ["。", "，然后继续。", "，稍后核对。", "，再检查。"][idx % 4]
            chosen_tpl = chosen_tpl + suffix
        text = prefix + chosen_tpl.format(zh=zh)
        steps = [{"op": "translit", "text": text, "enabled": True}]
        expects = [{"op": "translit", "expected_targets": [target], "group": "supplemental"}]
        for attempt in range(20):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                text = text + ["，再核对。", "，然后保存。", "，稍后检查。"][attempt % 3]
                steps = [{"op": "translit", "text": text, "enabled": True}]
        else:
            raise DatasetError(f"supplemental translit collision {case_id}")
        idx += 1
    # missing / ambiguous: half missing pronunciation, half two equal targets without context clue
    for i in range(missing_total):
        if i % 2 == 0:
            target = f"Unknown{SPLIT_CODE[split]}{i:04d}"
            zh = "派森" if i % 4 == 0 else "多克"
            add_translit_case("missing", idx, target, None, [zh], [])
        else:
            target_a = f"TieA{SPLIT_CODE[split]}{i:04d}"
            target_b = f"TieB{SPLIT_CODE[split]}{i:04d}"
            zh = "派森" if i % 4 == 1 else "多克"
            pron = ["pai", "sen"] if zh == "派森" else ["duo", "ke"]
            text = f"安装{zh}环境"
            case_id = f"{category}-{SPLIT_CODE[split]}-{idx:05d}"
            setup = {"translit_targets": [
                {"target": target_a, "pronunciation": pron, "group": "ambiguous"},
                {"target": target_b, "pronunciation": pron, "group": "ambiguous"},
            ]}
            steps = [{"op": "translit", "text": text, "enabled": True}]
            expects = [{"op": "translit", "expected_targets": [], "group": "missing"}]
            for attempt in range(20):
                try:
                    builder.add(category, split, f"{category}-{split}-missing-{idx // 2}", case_id, setup, steps, expects, attempt)
                    break
                except KeyError:
                    text = f"运行{zh}容器"
                    steps = [{"op": "translit", "text": text, "enabled": True}]
            else:
                raise DatasetError(f"translit ambiguous collision {case_id}")
        idx += 1


def _word_to_reading(target: str, kind: str, index: int) -> str:
    if kind == "abbrev":
        return " ".join(ch for ch in target if ch.isalpha())
    if kind == "model":
        digits = {
            "0": "零", "1": "一", "2": "二", "3": "三", "4": "四",
            "5": "五", "6": "六", "7": "七", "8": "八", "9": "九",
        }
        out = []
        for ch in target:
            if ch.isdigit():
                out.append(digits[ch])
            else:
                out.append(ch)
        return "".join(out)
    if kind == "symbol":
        return target.replace("++", " 加加")
    if kind == "version":
        base, ver = target.rsplit(" ", 1)
        digits = {
            "0": "零", "1": "一", "2": "二", "3": "三", "4": "四",
            "5": "五", "6": "六", "7": "七", "8": "八", "9": "九",
            ".": "点",
        }
        zh = "".join(digits.get(c, c) for c in ver)
        return f"{base.lower()} {zh}"
    return target


def _make_technical_targets(split: str) -> list[tuple[str, str, str]]:
    # (target, category, reading)
    code = SPLIT_CODE[split]
    targets = []
    # abbreviations unique per split using split code in middle
    letters = "ABDEFGHJKLMNPQRSTUVWXY"
    for i in range(4):
        t = f"{letters[i % len(letters)]}{code}{letters[(i * 3 + 5) % len(letters)]}{letters[(i * 5 + 7) % len(letters)]}"
        targets.append((t, "abbreviation", _word_to_reading(t, "abbrev", i)))
    # models
    model_digit = {"calibration": "3601", "validation": "4702", "test": "5803"}[split]
    for i in range(2):
        letter = letters[(i * 4 + 2) % len(letters)]
        t = f"{model_digit}{letter}{i + 1}" if i else f"{model_digit}{letter}"
        targets.append((t, "model", _word_to_reading(t, "model", i)))
    # version
    base = f"Vela{code}"
    version = {"calibration": "2.3", "validation": "3.4", "test": "4.5"}[split]
    target = f"{base} {version}"
    targets.append((target, "version", _word_to_reading(target, "version", 0)))
    # symbol
    sym_letter = {"calibration": "X", "validation": "Y", "test": "Z"}[split]
    sym_target = f"{sym_letter}++"
    targets.append((sym_target, "symbol", _word_to_reading(sym_target, "symbol", 0)))
    return targets


def gen_technical_abbrev(builder: Builder, category: str, split: str, quota: int) -> None:
    targets = _make_technical_targets(split)
    for target, cat, reading in targets:
        builder.generated_technical_targets.append((target, cat))
    templates = [
        "检查{reading}的配置",
        "打开{reading}插件",
        "升级{reading}版本说明",
        "{reading}注册检查",
        "请配置{reading}命令",
    ]
    for i in range(quota):
        positive = i % 5 != 4  # 80% positive, 20% unknown negative
        template = templates[(i // 2) % len(templates)]
        if positive:
            target, cat, reading = targets[i % len(targets)]
            # vary readings occasionally by removing/adding spaces for abbrev
            if cat == "abbreviation" and i % 7 == 0:
                reading_alt = reading.replace(" ", "")
                if reading_alt == target:
                    reading_alt = reading
            text = template.format(reading=reading) + "，" + neutral_phrase(i) + "。"
            span = byte_span(text, reading)
            setup = {}
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            expects = [_make_gold_correct(text, text, [_suggestion(span, reading, target)])]
        else:
            # construct unknown reading whose canonical form is not in dictionary
            unknown_letters = "".join(chr(ord("A") + (i + k * 7) % 24) for k in range(3))
            reading = " ".join(unknown_letters)
            text = template.format(reading=reading) + "，" + neutral_phrase(i) + "。"
            setup = {}
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            expects = [_make_gold_correct(text, text, [])]
        family = f"{category}-{split}-{i // 10}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        for attempt in range(20):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                text = text + "检查" + neutral_phrase(i + attempt * 10000)
                steps = [{"op": "correct", "text": text, "mode": "suggest"}]
                if expects[0]["suggestions"]:
                    suggestion = expects[0]["suggestions"][0]
                    start, end = byte_span(text, suggestion["source"])
                    expects = [_make_gold_correct(text, text, [dict(suggestion, start=start, end=end)])]
                else:
                    expects = [_make_gold_correct(text, text, [])]
        else:
            raise DatasetError(f"technical collision {case_id}")



NEUTRAL_WORDS_A = ["窗台", "书架", "茶杯", "阳台", "院子", "小路", "花园", "湖边", "山坡", "河岸", "房间", "桌子", "椅子", "窗帘", "地板", "墙面", "云朵", "树叶", "微风", "阳光"]
NEUTRAL_WORDS_B = ["旁边", "前面", "后面", "里面", "外面", "上方", "下方", "左侧", "右侧", "中央", "角落", "边缘", "附近", "对面", "远处", "近处", "中间", "背后", "底下", "顶端"]


def neutral_phrase(index: int) -> str:
    a = NEUTRAL_WORDS_A[index % len(NEUTRAL_WORDS_A)]
    b = NEUTRAL_WORDS_B[(index // len(NEUTRAL_WORDS_A)) % len(NEUTRAL_WORDS_B)]
    c = NEUTRAL_WORDS_A[(index // (len(NEUTRAL_WORDS_A) * len(NEUTRAL_WORDS_B)) + 7) % len(NEUTRAL_WORDS_A)]
    return f"{a}{b}的{c}"
NUMBER_NEGATIVES = [
    "三个板子放在桌上",
    "等三十秒再继续",
    "输入一二三四验证码",
    "日期是2026年12月21日",
    "请核对数量三十五个",
    "A B C九不能识别",
    "检查 /tmp/三六零一P 路径",
    "第3版文档已更新",
]


def gen_numeric_model(builder: Builder, category: str, split: str, quota: int) -> None:
    targets = _make_technical_targets(split)
    models = [(t, c, r) for t, c, r in targets if c in ("model", "version")]
    for target, cat, reading in targets:
        builder.generated_technical_targets.append((target, cat))
    templates = [
        "检查{reading}的配置",
        "打开{reading}插件",
        "使用{reading}项目",
        "核对{reading}版本",
    ]
    for i in range(quota):
        positive = i % 5 < 2  # 40% positive
        if positive:
            target, cat, reading = models[i % len(models)]
            template = templates[i % len(templates)]
            text = template.format(reading=reading) + "，" + neutral_phrase(i) + "。"
            span = byte_span(text, reading)
            setup = {}
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            expects = [_make_gold_correct(text, text, [_suggestion(span, reading, target)])]
        else:
            text = NUMBER_NEGATIVES[i % len(NUMBER_NEGATIVES)] + "，" + neutral_phrase(i) + "。"
            setup = {}
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            expects = [_make_gold_correct(text, text, [])]
        family = f"{category}-{split}-{i // 5}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        for attempt in range(20):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                if positive:
                    text = templates[(i + attempt + 1) % len(templates)].format(reading=reading) + "，" + neutral_phrase(i + attempt * 10000) + "。"
                    span = byte_span(text, reading)
                    expects = [_make_gold_correct(text, text, [_suggestion(span, reading, target)])]
                else:
                    text = NUMBER_NEGATIVES[(i + attempt + 1) % len(NUMBER_NEGATIVES)] + "，" + neutral_phrase(i + attempt * 10000) + "。"
                    expects = [_make_gold_correct(text, text, [])]
                steps = [{"op": "correct", "text": text, "mode": "suggest"}]
        else:
            raise DatasetError(f"numeric collision {case_id}")


def _render_multi_term(pool: FamilyPool, idx: int, rng: random.Random, span_count: int):
    # create rules/pairs per slot
    rules = []
    slots = []
    used_aliases = set()
    for s in range(span_count):
        target = pool.next_target(idx * 10 + s)
        alias, chars = pool.next_alias(idx * 10 + s)
        while alias in used_aliases:
            alias, chars = pool.next_alias(idx * 10 + s + 100000)
        used_aliases.add(alias)
        wrong = pool.homophone_variant(chars, rng)
        rules.append({"source": alias, "target": target, "state": "active"})
        slots.append((alias, wrong, target, chars))
    return rules, slots


def _multi_template(kind: int, assignment: list[tuple[str, ...]]) -> tuple[list[tuple[str, str]], str]:
    # Returns components as list of (literal, placeholder_key) and a display template.
    parts = []
    if kind == 0:
        for i, (typ, alias, wrong, target) in enumerate(assignment):
            role = typ
            if role == "apply":
                parts.append(("先打开", None))
                parts.append(("", f"slot{i}"))
                parts.append(("插件，", None))
            elif role == "suggest":
                parts.append(("再检查", None))
                parts.append(("", f"slot{i}"))
                parts.append(("配置，", None))
            elif role == "protected":
                parts.append(("查看`", None))
                parts.append(("", f"slot{i}"))
                parts.append(("`说明，", None))
            else:  # repeat
                parts.append(("重复打开", None))
                parts.append(("", f"slot{i}"))
                parts.append(("并保存", None))
                parts.append(("", f"slot{i}"))
                parts.append(("文档，", None))
    elif kind == 1:
        for i, (typ, alias, wrong, target) in enumerate(assignment):
            if typ == "apply":
                parts.append(("运行", None))
                parts.append(("", f"slot{i}"))
                parts.append(("服务，", None))
            elif typ == "suggest":
                parts.append(("保存", None))
                parts.append(("", f"slot{i}"))
                parts.append(("日志，", None))
            elif typ == "protected":
                parts.append(("读取 /tmp/", None))
                parts.append(("", f"slot{i}"))
                parts.append(("/config，", None))
            else:
                parts.append(("检查", None))
                parts.append(("", f"slot{i}"))
                parts.append(("后再检查", None))
                parts.append(("", f"slot{i}"))
                parts.append(("，", None))
    else:
        for i, (typ, alias, wrong, target) in enumerate(assignment):
            if typ == "apply":
                parts.append(("部署", None))
                parts.append(("", f"slot{i}"))
                parts.append(("项目，", None))
            elif typ == "suggest":
                parts.append(("升级", None))
                parts.append(("", f"slot{i}"))
                parts.append(("插件，", None))
            elif typ == "protected":
                parts.append(("打开 https://example.invalid/", None))
                parts.append(("", f"slot{i}"))
                parts.append((" 检查，", None))
            else:
                parts.append(("检查", None))
                parts.append(("", f"slot{i}"))
                parts.append(("和", None))
                parts.append(("", f"slot{i}"))
                parts.append(("接口，", None))
    return parts, ""


def gen_multi_term(builder: Builder, category: str, split: str, quota: int) -> None:
    for i in range(quota):
        span_count = 2 + (i % 5)  # 2..6
        family = f"{category}-{split}-{i // 3}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        pool = FamilyPool(builder.seed, split, category)
        # deterministic attempt loop
        for attempt in range(20):
            rng = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|{split}|{i}|{attempt}".encode()).digest()[:8], "big"))
            rules, slot_defs = _render_multi_term(pool, i * 20 + attempt * 7, rng, span_count)
            types = []
            # at least one apply and one suggest; rest varied
            base_types = ["apply", "suggest", "protected", "repeat"]
            for s in range(span_count):
                if s < 2:
                    types.append(["apply", "suggest"][s])
                else:
                    types.append(base_types[(i + s) % len(base_types)])
            assignment = []
            for s in range(span_count):
                alias, wrong, target, chars = slot_defs[s]
                typ = types[s]
                value = alias if typ == "apply" else wrong
                assignment.append((typ, alias, value, target))
            parts, _ = _multi_template(i % 3, assignment)
            # build text and positions
            text_parts = []
            slot_values = {}
            slot_occurrences: list[dict] = []
            for literal, key in parts:
                text_parts.append(literal)
                if key is not None:
                    idx_slot = int(key.replace("slot", ""))
                    typ, alias, value, target = assignment[idx_slot]
                    start_offset = sum(byte_len(p) for p in text_parts)
                    text_parts.append(value)
                    slot_occurrences.append({
                        "slot": idx_slot,
                        "type": typ,
                        "value": value,
                        "alias": alias,
                        "target": target,
                        "start": start_offset,
                        "end": start_offset + byte_len(value),
                    })
            text = "".join(text_parts)
            # compute expected text by replacing non-protected apply slots
            expected_chars = []
            cursor = 0
            expected_text = ""
            # easiest: iterate text bytes segments manually using occurrences sorted
            # apply replacements by character indexes via occurrence positions
            expected = text
            # Compute using char positions from byte offsets is easier: operate on pieces again
            expected_pieces = []
            slot_iter = {}
            # reconstruct with pieces: use generated parts and assignment
            # For protected exact alias case, value is alias (apply inside protected) -> no change.
            # We instead use wrong inside protected for suggest/protected; keep simple.
            # Build expected from text replacing exact alias occurrences not inside protected.
            # Since apply slots values are alias and not in protected, replace each apply occurrence at known span.
            applied_pairs = []
            suggestions = []
            protected_spans = []
            # We need char offsets; derive by walking pieces grouped.
            # Use occurrence list and replace via byte-safe slices.
            occ_by_slot = {}
            for occ in slot_occurrences:
                occ_by_slot.setdefault(occ["slot"], []).append(occ)
            # build expected from occurrences sorted by start, assuming non-overlap
            flat = sorted(slot_occurrences, key=lambda o: o["start"])
            out_parts = []
            last_end = 0
            raw_bytes = text.encode("utf-8")
            for occ in flat:
                out_parts.append(raw_bytes[last_end:occ["start"]].decode("utf-8"))
                if occ["type"] == "apply":
                    out_parts.append(occ["target"])
                    applied_pairs.append([occ["alias"], occ["target"]])
                else:
                    out_parts.append(occ["value"])
                last_end = occ["end"]
            out_parts.append(raw_bytes[last_end:].decode("utf-8"))
            expected_text = "".join(out_parts)
            # suggestions: one for each suggest and repeat occurrence (repeat has 2)
            # Count repeat occurrences: each slot appears twice in text; occurrences list has two entries
            apply_count = sum(1 for occ in slot_occurrences if occ["type"] == "apply")
            applied_pairs = sorted(applied_pairs)
            for occ in slot_occurrences:
                if occ["type"] == "suggest" or occ["type"] == "repeat":
                    suggestions.append(_suggestion([occ["start"], occ["end"]], occ["value"], occ["target"]))
                elif occ["type"] == "protected":
                    protected_spans.append([occ["start"], occ["end"]])
            # team consistency: exactly expect number of spans equals occurrences
            unique_spans = sorted({(s["start"], s["end"], s["target"]) for s in suggestions})
            suggestions = [
                {"start": s, "end": e, "source": next(o["value"] for o in slot_occurrences if o["start"] == s and o["end"] == e), "target": t}
                for s, e, t in unique_spans
            ]
            setup = {"rules": rules}
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            expects = [_make_gold_correct(
                text, expected_text, suggestions, applied_pairs,
                long_sentence=len(suggestions) > 3,
            )]
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"multi_term collision {case_id}")


def _warm_prefix(index: int) -> str:
    prefixes = [
        "今天打开", "周末打开", "会议结束后打开", "普通用户如何打开", "现在打开",
        "刚才打开", "上午检查", "下午检查", "昨天晚上打开",
    ]
    return prefixes[index % len(prefixes)]


def gen_daily_mix(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category)
    rng_seed = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|{split}".encode()).digest()[:8], "big"))
    positive_templates = [
        "{prefix}{wrong}插件",
        "{prefix}，检查{wrong}配置",
        "{prefix}，保存{wrong}文档",
        "{prefix}{wrong}命令",
        "{prefix}，升级{wrong}版本",
    ]
    for i in range(quota):
        positive = i < quota // 2
        family = f"{category}-{split}-{i // 4}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        for attempt in range(30):
            local = random.Random(rng_seed.randrange(1 << 60) + i * 31 + attempt)
            target = pool.next_target(i * 5 + attempt * 1000)
            alias, chars = pool.next_alias(i * 5 + attempt * 1000)
            wrong = pool.homophone_variant(chars, local) if i % 2 else pool.tone_variant(chars, local)
            setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
            if positive:
                prefix = _warm_prefix(i + attempt)
                template = positive_templates[(i // 3) % len(positive_templates)]
                text = template.format(prefix=prefix, wrong=wrong)
                # remove extra comma issues; ensure prefix + open verb present
                span = byte_span(text, wrong)
                expects = [_make_gold_correct(text, text, [_suggestion(span, wrong, target)])]
            else:
                template = NEGATIVE_DAILY_TEMPLATES[i % len(NEGATIVE_DAILY_TEMPLATES)]
                text = template.format(wrong=wrong)
                expects = [_make_gold_correct(text, text, [])]
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"daily collision {case_id}")


def gen_punctuation(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category)
    rng_seed = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|{split}".encode()).digest()[:8], "big"))
    for i in range(quota):
        positive = i < quota // 2
        family = f"{category}-{split}-{i // 4}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        for attempt in range(30):
            local = random.Random(rng_seed.randrange(1 << 60) + i * 37 + attempt)
            target = pool.next_target(i * 4 + attempt * 1000)
            alias, chars = pool.next_alias(i * 4 + attempt * 1000)
            wrong = pool.homophone_variant(chars, local) if i % 2 else pool.tone_variant(chars, local)
            setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
            if positive:
                prefix = ["今天打开", "周末检查", "现在打开", "上午配置"][i % 4]
                if prefix.startswith("今天") or prefix.startswith("周末") or prefix.startswith("现在"):
                    b1 = f"{prefix}{wrong}插件"
                    b2 = f"{prefix[:2]}，{prefix[2:]}{wrong}插件"
                else:
                    b1 = f"{prefix}{wrong}配置"
                    b2 = f"{prefix[:2]}，{prefix[2:]}{wrong}配置"
                steps = [
                    {"op": "correct", "text": b1, "mode": "suggest"},
                    {"op": "correct", "text": b2, "mode": "suggest"},
                ]
                expects = [
                    _make_gold_correct(b1, b1, [_suggestion(byte_span(b1, wrong), wrong, target)]),
                    _make_gold_correct(b2, b2, [_suggestion(byte_span(b2, wrong), wrong, target)]),
                ]
            else:
                base = NEGATIVE_DAILY_TEMPLATES[i % len(NEGATIVE_DAILY_TEMPLATES)].format(wrong=wrong)
                b1 = base
                b2 = base.replace("。", "，") if "。" in base else base + "，"
                # both branches have no technical context; second may still contain time weak words
                steps = [
                    {"op": "correct", "text": b1, "mode": "suggest"},
                    {"op": "correct", "text": b2, "mode": "suggest"},
                ]
                expects = [
                    _make_gold_correct(b1, b1, []),
                    _make_gold_correct(b2, b2, []),
                ]
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"punctuation collision {case_id}")


def gen_mistake_rewrite(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category)
    rng_seed = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|{split}".encode()).digest()[:8], "big"))
    kinds = [
        "numeric", "negation", "rewrite", "english_rewrite",
        "format_only", "format_noop", "local_term", "reliable_term", "term_plus_rewrite",
    ]
    split_tag = {"calibration": "甲", "validation": "乙", "test": "丙"}[split]
    split_num = {"calibration": 0, "validation": 1000, "test": 2000}[split]
    split_code = SPLIT_CODE[split]
    for i in range(quota):
        kind = kinds[i % len(kinds)]
        family = f"{category}-{split}-{i // 4}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        for attempt in range(30):
            local = random.Random(rng_seed.randrange(1 << 60) + i * 41 + attempt)
            target = pool.next_target(i * 3 + attempt * 1000)
            alias, chars = pool.next_alias(i * 3 + attempt * 1000)
            guard = True
            setup: dict = {}
            if kind == "numeric":
                before, after = f"等{10 + i + split_num}秒", f"等{20 + i + split_num}秒"
                rules_expected = []
                fp_min, fp_max = 0, 0
            elif kind == "negation":
                before, after = f"不要删除{split_tag}{neutral_phrase(i)}", f"可以删除{split_tag}{neutral_phrase(i)}"
                rules_expected = []
                fp_min, fp_max = 0, 0
            elif kind == "rewrite":
                before, after = f"删除{split_tag}{neutral_phrase(i)}缓存", f"保留{split_tag}{neutral_phrase(i)}日志"
                rules_expected = []
                fp_min, fp_max = 0, 0
            elif kind == "english_rewrite":
                before, after = f"Python{split_code}{i:05d}", f"Rust{split_code}{i:05d}"
                rules_expected = []
                fp_min, fp_max = 0, 0
            elif kind == "format_only":
                before, after = f"使用 python{split_code.lower()}{i} 插件", f"使用 Python{split_code.upper()}{i} 插件"
                rules_expected = []
                fp_min, fp_max = 1, 1
            elif kind == "format_noop":
                before, after = f"使用 Rust{split_code}{i} 插件", f"使用 Rust{split_code}{i} 插件"
                rules_expected = []
                fp_min, fp_max = 0, 0
            elif kind == "local_term":
                before, after = f"用{alias}，等待30秒", f"用{target}，等待60秒"
                rules_expected = [[alias, target, "pending"]]
                fp_min, fp_max = 0, 0
            elif kind == "reliable_term":
                before, after = f"打开{alias}插件", f"打开{target}插件"
                rules_expected = [[alias, target, "pending"]]
                fp_min, fp_max = 0, 0
            else:  # term_plus_rewrite
                before, after = f"打开{alias}并删除旧日志", f"打开{target}并保留旧日志"
                rules_expected = [[alias, target, "pending"]]
                fp_min, fp_max = 0, 0
            if kind in ("numeric", "negation", "rewrite", "english_rewrite", "format_noop") and i % 10 == 0:
                # include an existing unrelated rule to verify preservation
                other_target = target + "Keep"
                setup = {"rules": [{"source": "保留词", "target": other_target, "state": "active"}]}
                rules_expected = [["保留词", other_target, "active"]] + rules_expected
            steps = [{
                "op": "learn",
                "before": before,
                "after": after,
                "guard": guard,
                "stage": "asr",
                "repeat": 1,
                "event_key": "learn1",
            }]
            expects = [{
                "op": "learn",
                "expected_rules": sorted(rules_expected),
                "enhanced_candidates": [],
                "guard_any": kind != "format_noop",
                "format_preferences_min": fp_min,
                "format_preferences_max": fp_max,
                "duplicate": False,
                "paused": 0,
            }]
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"mistake collision {case_id}")


def gen_project_isolation(builder: Builder, category: str, split: str, quota: int) -> None:
    # quotas by subcategory
    scope_total = quota * 250 // 700
    md_total = quota * 200 // 700
    hw_total = quota * 150 // 700
    dict_total = quota - scope_total - md_total - hw_total
    _gen_project_scope(builder, category, split, scope_total)
    _gen_project_markdown(builder, category, split, md_total)
    _gen_project_hotwords(builder, category, split, hw_total)
    _gen_project_dict(builder, category, split, dict_total)


def _gen_project_scope(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category + ":scope")
    rng_seed = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|scope|{split}".encode()).digest()[:8], "big"))
    for i in range(quota):
        family = f"{category}-{split}-scope-{i // 3}"
        case_id = f"{category}-{SPLIT_CODE[split]}-s{i:04d}"
        local = random.Random(rng_seed.randrange(1 << 60) + i)
        alias, chars = pool.next_alias(i)
        wrong = pool.homophone_variant(chars, local) if i % 2 else pool.tone_variant(chars, local)
        target_a = pool.next_target(i * 2)
        target_b = pool.next_target(i * 2 + 1)
        pid_a = f"prj-{SPLIT_CODE[split].lower()}-a-{i:04d}"
        pid_b = f"prj-{SPLIT_CODE[split].lower()}-b-{i:04d}"
        setup = {
            "projects": {
                pid_a: {"pack_id": "core", "version": 1, "license": "MIT", "source": "synthetic:fixture", "terms": [{"source": alias, "target": target_a}]},
                pid_b: {"pack_id": "core", "version": 1, "license": "MIT", "source": "synthetic:fixture", "terms": [{"source": alias, "target": target_b}]},
            }
        }
        text = f"安装{wrong}插件"
        span = byte_span(text, wrong)
        steps = [
            {"op": "correct", "text": text, "mode": "suggest", "project_id": pid_a},
            {"op": "correct", "text": text, "mode": "suggest", "project_id": pid_b},
            {"op": "correct", "text": text, "mode": "suggest"},
        ]
        expects = [
            _make_gold_correct(text, text, [_suggestion(span, wrong, target_a)], mode="exact"),
            _make_gold_correct(text, text, [_suggestion(span, wrong, target_b)], mode="exact"),
            _make_gold_correct(text, text, [], mode="exact"),
        ]
        if i % 3 == 0:
            # project A rejection only affects A
            steps += [
                {"op": "reject_suggestion", "scope": "project", "project_id": pid_a, "source": alias, "target": target_a, "expect_ok": True},
                {"op": "correct", "text": text, "mode": "suggest", "project_id": pid_a},
                {"op": "correct", "text": text, "mode": "suggest", "project_id": pid_b},
            ]
            expects += [
                {"op": "reject_suggestion", "expect_ok": True, "scope": "project"},
                _make_gold_correct(text, text, [], mode="exact"),
                _make_gold_correct(text, text, [_suggestion(span, wrong, target_b)], mode="exact"),
            ]
        for attempt in range(10):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"scope collision {case_id}")


def _gen_project_markdown(builder: Builder, category: str, split: str, quota: int) -> None:
    for i in range(quota):
        code = SPLIT_CODE[split]
        base = f"Modem{code}{i:04d}"
        root_term = f"Open{base}R"
        mod_term = f"Ims{base}M"
        pinned_term = f"Rp{base}P"
        sentinel_code = f"Sentinel{base}Code"
        sentinel_dep = f"Sentinel{base}Vendor"
        sentinel_ignored = f"Sentinel{base}Ignored"
        fixture_files = {
            "README.md": f"# Project {base}\n\nUses {root_term} platform.\n\n```\n{sentinel_code} RPMSG_IN_BLOCK\n```\n",
            "modem/ims/src/registration.c": "void register_ims(void) {}\n",
            "modem/ims/README.md": f"# IMS Module\n\n{mod_term} drives VoLTE-like calls. Repeat {mod_term}.\n\nThe {mod_term} service checks packets.\n",
            "docs/terms.md": f"# Glossary\n\n| Term | Meaning |\n| --- | --- |\n| {pinned_term} | Remote message |\n",
            "vendor/sentinel.md": f"# Vendor\n\n{sentinel_dep}\n",
            "ignored.md": f"# Ignored\n\n{sentinel_ignored}\n",
            ".gitignore": "ignored.md\n",
        }
        setup = {"fixture": {"files": fixture_files}, "resources": "experience"}
        current = "modem/ims/src/registration.c"
        pinned = ["docs/terms.md"]
        steps = []
        expects = []
        common = {"current_file": current, "pinned": pinned}
        if i % 4 == 0:
            # initial + cached hit + refresh no expansion
            steps.append({"op": "preview", **common})
            expects.append({"op": "preview", "terms_contains": [root_term, mod_term, pinned_term], "terms_absent": [sentinel_code, sentinel_dep, sentinel_ignored], "expect_status": "ok"})
            steps.append({"op": "preview", **common, "use_cache_state": True})
            expects.append({"op": "preview", "terms_contains": [root_term, mod_term, pinned_term], "terms_absent": [sentinel_code, sentinel_dep, sentinel_ignored], "expect_status": "ok", "expect_content_reads_zero": True})
            steps.append({"op": "refresh", **common, "use_cache_state": True})
            expects.append({"op": "refresh", "terms_contains": [root_term, mod_term, pinned_term], "terms_absent": [sentinel_code, sentinel_dep, sentinel_ignored], "expect_status": "ok"})
        elif i % 4 == 1:
            # switch module: current file in another module, old module terms absent
            steps.append({"op": "preview", **common})
            expects.append({"op": "preview", "terms_contains": [root_term, mod_term, pinned_term], "terms_absent": [sentinel_code, sentinel_dep, sentinel_ignored], "expect_status": "ok"})
            fixture_files["wifi/src/driver.c"] = "void driver(void) {}\n"
            fixture_files["wifi/README.md"] = "# Wifi Module\n\nLink layer notes.\n"
            steps.append({"op": "preview", "current_file": "wifi/src/driver.c", "pinned": [], "use_cache_state": True})
            expects.append({"op": "preview", "terms_absent": [mod_term], "terms_contains": [root_term], "expect_status": "ok"})
        elif i % 4 == 2:
            # delete pinned document: term disappears
            steps.append({"op": "preview", **common})
            expects.append({"op": "preview", "terms_contains": [root_term, mod_term, pinned_term], "terms_absent": [sentinel_code, sentinel_dep, sentinel_ignored], "expect_status": "ok"})
            steps.append({"op": "delete_file", "path": "docs/terms.md"})
            expects.append({"op": "delete_file"})
            steps.append({"op": "preview", **common, "use_cache_state": True})
            expects.append({"op": "preview", "terms_contains": [root_term, mod_term], "terms_absent": [pinned_term, sentinel_code, sentinel_dep, sentinel_ignored], "expect_status": "ok"})
        else:
            # forget and pin validation
            steps.append({"op": "preview", **common})
            expects.append({"op": "preview", "terms_contains": [root_term, mod_term, pinned_term], "terms_absent": [sentinel_code, sentinel_dep, sentinel_ignored], "expect_status": "ok"})
            steps.append({"op": "forget"})
            expects.append({"op": "forget", "expect_ok": True})
            steps.append({"op": "pin", "paths": pinned})
            expects.append({"op": "pin", "expect_ok": True, "expected_pinned": pinned})
        family = f"{category}-{split}-md-{i // 5}"
        case_id = f"{category}-{SPLIT_CODE[split]}-m{i:04d}"
        for attempt in range(10):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"markdown collision {case_id}")


def _gen_project_hotwords(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category + ":hotwords")
    for i in range(quota):
        family = f"{category}-{split}-hw-{i // 3}"
        case_id = f"{category}-{SPLIT_CODE[split]}-h{i:04d}"
        personal_targets = []
        rules = []
        n_rules = 2 + (i % 4)
        for r in range(n_rules):
            target = pool.next_target(i * 10 + r)
            source = f"热词来源{SPLIT_CODE[split]}{i}{r}"
            rules.append({"source": source, "target": target, "state": "active"})
            personal_targets.append(target)
        # duplicate target from another source for some cases to test dedup
        if i % 3 == 0 and rules:
            rules.append({"source": f"重复来源{SPLIT_CODE[split]}{i}", "target": personal_targets[0], "state": "active"})
        project_terms = []
        project_target = None
        if i % 2 == 0:
            project_target = pool.next_target(i * 10 + 50)
            project_terms.append({"source": f"项目词{SPLIT_CODE[split]}{i}", "target": project_target})
        setup = {"rules": rules}
        if project_terms:
            pid = f"prj-{SPLIT_CODE[split].lower()}-hw-{i:04d}"
            setup["projects"] = {
                pid: {"pack_id": "core", "version": 1, "license": "MIT", "source": "synthetic:hotwords", "terms": project_terms}
            }
        else:
            pid = None
        limit = [3, 5, 1, None][i % 4]
        steps = []
        expects = []
        if project_target and pid:
            steps.append({"op": "project_allow_export", "project_id": pid, "source": f"项目词{SPLIT_CODE[split]}{i}", "target": project_target})
            expects.append({"op": "project_allow_export", "expect_ok": True})
        export_step = {"op": "export_hotwords", "sort": "relevance"}
        if limit is not None:
            export_step["limit"] = limit
        if project_target and pid:
            export_step["project_id"] = pid
        steps.append(export_step)
        expected_targets = []
        if project_target:
            expected_targets.append(project_target)
        for t in sorted(set(personal_targets)):
            if t not in expected_targets:
                expected_targets.append(t)
        if limit is not None:
            expected_targets = expected_targets[:limit]
        expects.append({
            "op": "export_hotwords",
            "expected_targets": expected_targets,
            "deterministic_bytes": True,
            "unconfirmed_absent": True,
        })
        for attempt in range(10):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"hotwords collision {case_id}")


def _gen_project_dict(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category + ":dict")
    for i in range(quota):
        family = f"{category}-{split}-dict-{i // 2}"
        case_id = f"{category}-{SPLIT_CODE[split]}-d{i:04d}"
        pid = f"prj-{SPLIT_CODE[split].lower()}-dict-{i:04d}"
        alias = f"字典词{SPLIT_CODE[split]}{i}"
        t1 = pool.next_target(i * 3)
        t2 = pool.next_target(i * 3 + 1)
        t3 = pool.next_target(i * 3 + 2)
        text = f"安装{alias}插件"
        span = byte_span(text, alias)
        steps = [
            {"op": "project_import", "project_id": pid, "pack_id": "core", "version": 1, "license": "MIT", "source": "synthetic:dict", "terms": [{"source": alias, "target": t1}]},
            {"op": "correct", "text": text, "mode": "suggest", "project_id": pid},
            {"op": "project_import", "project_id": pid, "pack_id": "core", "version": 2, "license": "MIT", "source": "synthetic:dict", "terms": [{"source": alias, "target": t2}]},
            {"op": "correct", "text": text, "mode": "suggest", "project_id": pid},
            {"op": "project_import", "project_id": pid, "pack_id": "evil", "version": 1, "license": "MIT", "source": "synthetic:dict", "terms": [{"source": alias, "target": t3}], "files": {"../escape.md": "x"}},
            {"op": "correct", "text": text, "mode": "suggest", "project_id": pid},
            {"op": "project_rollback", "project_id": pid, "pack_id": "core"},
            {"op": "correct", "text": text, "mode": "suggest", "project_id": pid},
            {"op": "project_disable", "project_id": pid, "pack_id": "core"},
            {"op": "correct", "text": text, "mode": "suggest", "project_id": pid},
        ]
        expects = [
            {"op": "project_import", "expect_ok": True, "expected_revision": 1},
            _make_gold_correct(text, text, [_suggestion(span, alias, t1)], mode="exact"),
            {"op": "project_import", "expect_ok": True, "expected_revision": 2},
            _make_gold_correct(text, text, [_suggestion(span, alias, t2)], mode="exact"),
            {"op": "project_import", "expect_error": "invalid_export"},
            _make_gold_correct(text, text, [_suggestion(span, alias, t2)], mode="exact"),
            {"op": "project_rollback", "expect_ok": True, "expected_revision": 3},
            _make_gold_correct(text, text, [_suggestion(span, alias, t1)], mode="exact"),
            {"op": "project_disable", "expect_ok": True, "expected_revision": 4},
            _make_gold_correct(text, text, [], mode="exact"),
        ]
        for attempt in range(10):
            try:
                builder.add(category, split, family, case_id, {}, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"dict collision {case_id}")


def gen_continuous_learning(builder: Builder, category: str, split: str, quota: int) -> None:
    multi_total = quota * 400 // 1000
    revert_total = quota * 300 // 1000
    session_total = quota - multi_total - revert_total
    _gen_multi_alias_cases(builder, category, split, multi_total)
    _gen_revert_cases(builder, category, split, revert_total)
    _gen_session_cases(builder, category, split, session_total)


def _gen_multi_alias_cases(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category + ":alias")
    for i in range(quota):
        family = f"{category}-{split}-alias-{i // 4}"
        case_id = f"{category}-{SPLIT_CODE[split]}-a{i:04d}"
        local = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|alias|{split}|{i}".encode()).digest()[:8], "big"))
        target = pool.next_target(i * 5)
        alias1, chars1 = pool.next_alias(i * 5)
        alias2, chars2 = pool.next_alias(i * 5 + 1)
        wrong = pool.homophone_variant(chars1, local)
        text = f"打开{wrong}插件"
        span = byte_span(text, wrong)
        setup_rules = [
            {"source": alias1, "target": target, "state": "active"},
            {"source": alias2, "target": target, "state": "active"},
        ]
        if i % 5 == 4:
            # rejected surface must not be bypassed via another alias
            setup_rules.append({"source": wrong, "target": target, "state": "rejected"})
            expects = [
                _make_gold_correct(text, text, []),
                {"op": "inspect", "expect_rule_count": 3},
            ]
        else:
            expects = [
                {
                    **_make_gold_correct(text, text, [_suggestion(span, wrong, target)]),
                    "suggestions_min": 1,
                    "expect_related_rules_min": 1,
                },
                {"op": "inspect", "expect_rule_count": 2},
            ]
        steps = [
            {"op": "correct", "text": text, "mode": "suggest"},
            {"op": "correct", "text": text, "mode": "suggest", "read_only_check": True},
        ]
        # expects aligned: first correct, second correct (read_only_check implies inspect)
        expects = [
            expects[0],
            {**expects[0]},
        ] if i % 5 != 4 else [
            expects[0],
            expects[0],
        ]
        for attempt in range(10):
            try:
                builder.add(category, split, family, case_id, {"rules": setup_rules}, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"alias collision {case_id}")


def _gen_revert_cases(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category + ":revert")
    for i in range(quota):
        family = f"{category}-{split}-revert-{i // 3}"
        case_id = f"{category}-{SPLIT_CODE[split]}-r{i:04d}"
        target = pool.next_target(i * 2)
        alias = f"缩写{SPLIT_CODE[split]}{i}甲"
        original = f"用{alias}打开"
        corrected = f"用{target}打开"
        setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
        duplicate = i % 4 == 0
        steps = [
            {"op": "correct", "text": original, "mode": "suggest"},
            {
                "op": "learn_revert",
                "after_text": original,
                "event_key": "revert1",
                "replay_same_event": duplicate,
                "replay_event_key": "revert1",
            },
            {"op": "correct", "text": original, "mode": "suggest"},
        ]
        expects = [
            {
                **_make_gold_correct(original, corrected, []),
                "applied_pairs": [[alias, target]],
            },
            {
                "op": "learn_revert",
                "first_paused": 1,
                "first_error": None,
                "second_duplicate": bool(duplicate),
                "second_paused": 0,
                "expected_rules": [[alias, target, "paused"]],
            },
            _make_gold_correct(original, original, []),
        ]
        if i % 6 == 0:
            steps.append({"op": "learn_fail", "event_key": "fail1"})
            expects.append({"op": "learn_fail", "expect_error": "invalid_request", "expected_rules": [[alias, target, "paused"]]})
        for attempt in range(10):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"revert collision {case_id}")


def _gen_session_cases(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category + ":session")
    for i in range(quota):
        family = f"{category}-{split}-session-{i // 3}"
        case_id = f"{category}-{SPLIT_CODE[split]}-s{i:04d}"
        target_a = pool.next_target(i * 3)
        target_b = pool.next_target(i * 3 + 1)
        alias_a = f"维姆{SPLIT_CODE[split]}{i}甲"
        alias_b = f"维姆{SPLIT_CODE[split]}{i}乙"
        wrong = f"维姆{SPLIT_CODE[split]}{i}丙"
        setup = {"rules": [
            {"source": alias_a, "target": target_a, "state": "active"},
            {"source": alias_b, "target": target_b, "state": "active"},
        ]}
        text = f"打开{wrong}插件"
        span = byte_span(text, wrong)
        mode = i % 5
        if mode == 0:
            # session chooses A at 29 minutes; without session abstains
            steps = [
                {"op": "correct", "text": text, "mode": "suggest"},
                {"op": "correct", "text": text, "mode": "suggest", "session_terms": [{"source": wrong, "target": target_a, "age_seconds": 1740}]},
            ]
            expects = [
                _make_gold_correct(text, text, []),
                _make_gold_correct(text, text, [_suggestion(span, wrong, target_a)]),
            ]
        elif mode == 1:
            # session chooses B
            steps = [
                {"op": "correct", "text": text, "mode": "suggest"},
                {"op": "correct", "text": text, "mode": "suggest", "session_terms": [{"source": wrong, "target": target_b, "age_seconds": 1700}]},
            ]
            expects = [
                _make_gold_correct(text, text, []),
                _make_gold_correct(text, text, [_suggestion(span, wrong, target_b)]),
            ]
        elif mode == 2:
            # expired session at 30/31 min falls back to baseline tie
            age = 1800 if i % 2 == 0 else 1860
            steps = [
                {"op": "correct", "text": text, "mode": "suggest", "session_terms": [{"source": wrong, "target": target_a, "age_seconds": age}]},
            ]
            expects = [_make_gold_correct(text, text, [])]
        elif mode == 3:
            # rejection takes precedence over session bonus
            setup["rules"].append({"source": wrong, "target": target_a, "state": "rejected"})
            setup["rules"].append({"source": wrong, "target": target_b, "state": "rejected"})
            steps = [
                {"op": "correct", "text": text, "mode": "suggest", "session_terms": [{"source": wrong, "target": target_a, "age_seconds": 60}]},
            ]
            expects = [_make_gold_correct(text, text, [])]
        else:
            # observation mode with session still returns suggestions but no text change
            steps = [
                {"op": "correct", "text": text, "mode": "suggest", "observe": True, "session_terms": [{"source": wrong, "target": target_a, "age_seconds": 60}]},
            ]
            expects = [_make_gold_correct(text, text, [_suggestion(span, wrong, target_a)])]
        for attempt in range(10):
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"session collision {case_id}")


def gen_negative_competition(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category)
    rng_seed = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|{split}".encode()).digest()[:8], "big"))
    modes = ["daily", "english", "tie", "rejected", "far_variant", "protected_exact"]
    for i in range(quota):
        mode = modes[i % len(modes)]
        family = f"{category}-{split}-{i // 4}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        for attempt in range(30):
            local = random.Random(rng_seed.randrange(1 << 60) + i * 43 + attempt)
            target = pool.next_target(i * 3 + attempt * 1000)
            alias, chars = pool.next_alias(i * 3 + attempt * 1000)
            setup: dict = {}
            if mode == "daily":
                wrong = pool.homophone_variant(chars, local)
                setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
                text = NEGATIVE_DAILY_TEMPLATES[i % len(NEGATIVE_DAILY_TEMPLATES)].format(wrong=wrong)
            elif mode == "english":
                target_en = "GitHub" if i % 2 else "Google"
                wrong_en = "Github" if i % 2 else "Gogle"
                setup = {"rules": [{"source": target_en, "target": target, "state": "active"}]}
                text = f"The {wrong_en} library is open."
            elif mode == "tie":
                alias2 = f"维姆{SPLIT_CODE[split]}{i}乙"
                alias1 = f"维姆{SPLIT_CODE[split]}{i}甲"
                wrong = f"维姆{SPLIT_CODE[split]}{i}丙"
                target2 = pool.next_target(i * 3 + attempt * 1000 + 9000)
                setup = {"rules": [
                    {"source": alias1, "target": target, "state": "active"},
                    {"source": alias2, "target": target2, "state": "active"},
                ]}
                text = f"打开{wrong}插件"
            elif mode == "rejected":
                wrong = pool.homophone_variant(chars, local)
                setup = {"rules": [
                    {"source": alias, "target": target, "state": "active"},
                    {"source": wrong, "target": target, "state": "rejected"},
                ]}
                text = f"打开{wrong}插件"
            elif mode == "far_variant":
                wrong = "".join(ch + "某某" for ch in alias)[: len(alias) + 4]
                setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
                text = f"打开{wrong}插件"
            else:
                setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
                text = f"打开 https://example.invalid/{alias} 插件"
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            expects = [_make_gold_correct(text, text, [])]
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"negative collision {case_id}")


def gen_protection(builder: Builder, category: str, split: str, quota: int) -> None:
    pool = FamilyPool(builder.seed, split, category)
    rng_seed = random.Random(int.from_bytes(hashlib.sha256(f"{builder.seed}|{category}|{split}".encode()).digest()[:8], "big"))
    shapes = ["url", "path", "code", "command", "email", "param"]
    for i in range(quota):
        shape = shapes[i % len(shapes)]
        family = f"{category}-{split}-{i // 4}"
        case_id = f"{category}-{SPLIT_CODE[split]}-{i:05d}"
        for attempt in range(30):
            local = random.Random(rng_seed.randrange(1 << 60) + i * 47 + attempt)
            target = pool.next_target(i * 2 + attempt * 1000)
            alias, chars = pool.next_alias(i * 2 + attempt * 1000)
            wrong = pool.homophone_variant(chars, local)
            use_exact = i % 2 == 0
            value = alias if use_exact else wrong
            if shape == "email":
                ascii_source = f"Github{SPLIT_CODE[split]}{i}"
                ascii_wrong = ascii_source[:-1] + "z"
                value = ascii_source if use_exact else ascii_wrong
                setup = {"rules": [{"source": ascii_source, "target": target, "state": "active"}]}
                text = f"发送 {value}@example.invalid 后检查插件"
            else:
                setup = {"rules": [{"source": alias, "target": target, "state": "active"}]}
                if shape == "url":
                    text = f"打开 https://example.invalid/{value} 检查插件"
                elif shape == "path":
                    text = f"配置 /tmp/{value}/config 时核对插件"
                elif shape == "code":
                    text = f"记录 `{value}` 的说明并保存插件"
                elif shape == "command":
                    text = f"$ echo {value} 然后打开插件"
                else:
                    text = f"运行命令 --name={value} 检查插件"
            # add emoji/combining outside protected zone for some rare ASCII shapes
            if i % 7 == 0:
                text = "📌 " + text + " ✨"
            if shape == "email":
                # rule alias unlikely in email; ensure no suggestion anyway
                pass
            steps = [{"op": "correct", "text": text, "mode": "suggest"}]
            expects = [_make_gold_correct(text, text, [])]
            try:
                builder.add(category, split, family, case_id, setup, steps, expects, attempt)
                break
            except KeyError:
                continue
        else:
            raise DatasetError(f"protection collision {case_id}")


# ---------------------------------------------------------------------------
# Validation and serialization
# ---------------------------------------------------------------------------

def collect_gold_setup_targets(case: dict, resources: dict | None = None) -> set[str]:
    targets: set[str] = set()
    setup = case.get("setup", {})
    for rule in setup.get("rules", []) or []:
        if "target" in rule:
            targets.add(rule["target"])
    for project in (setup.get("projects") or {}).values():
        for term in project.get("terms", []) or []:
            if "target" in term:
                targets.add(term["target"])
    for step in case.get("steps", []) or []:
        for term in step.get("terms", []) or []:
            if "target" in term:
                targets.add(term["target"])
    for term in setup.get("translit_targets", []) or []:
        if "target" in term:
            targets.add(term["target"])
    if resources:
        try:
            tech = json.loads(resources["technical.json"])
            for entry in tech.get("entries", []):
                targets.add(entry["target"])
        except Exception:
            pass
    return targets


def validate_dataset(cases_by_split: dict, golds_by_split: dict, manifest: dict | None = None, resources: dict | None = None) -> dict:
    """Validate internal consistency and return summary counts.

    Raises DatasetError on any detected corruption. Used both by generation
    and by --check / tests with deliberately corrupted fixtures.
    """
    errors: list[str] = []
    seen_ids: set[str] = set()
    seen_dedup: set[str] = set()
    family_split: dict[str, str] = {}
    target_split: dict[str, str] = {}
    counts: dict[str, dict[str, int]] = {split: {} for split in SPLIT_NAMES}
    total_cases = 0
    for split in SPLIT_NAMES:
        cases = cases_by_split.get(split, [])
        golds = golds_by_split.get(split, [])
        gold_by_id = {g["id"]: g for g in golds}
        if len(cases) != len(golds) or len(gold_by_id) != len(golds):
            errors.append(f"{split}: cases/gold length mismatch or duplicate gold id")
        for case in cases:
            total_cases += 1
            cid = case.get("id")
            if cid in seen_ids:
                errors.append(f"duplicate case id {cid}")
                continue
            seen_ids.add(cid)
            if case.get("split") != split:
                errors.append(f"{cid}: split field mismatch")
            key = sha256_json({"setup": case.get("setup", {}), "steps": case.get("steps", [])})
            if key in seen_dedup:
                errors.append(f"{cid}: duplicate dedup key")
            seen_dedup.add(key)
            family = case.get("family", "")
            if family in family_split and family_split[family] != split:
                errors.append(f"{cid}: family {family} leaked across splits")
            family_split.setdefault(family, split)
            gold = gold_by_id.get(cid)
            if gold is None:
                errors.append(f"{cid}: missing gold")
                continue
            if len(gold.get("expects", [])) != len(case.get("steps", [])):
                errors.append(f"{cid}: expects/steps length mismatch")
                continue
            seen_event_keys = set()
            for idx, (step, expect) in enumerate(zip(case.get("steps", []), gold.get("expects", []))):
                if "event_key" in step:
                    ek = (step.get("event_key"), idx)
                    if step.get("event_key") in seen_event_keys and not expect.get("op") == "learn_revert":
                        errors.append(f"{cid}: duplicate event_key in step {idx}")
                    seen_event_keys.add(step.get("event_key"))
                    if step.get("event_key") in seen_event_keys and idx > 0 and not step.get("replay_same_event"):
                        # duplicate event keys across distinct non-replay steps are invalid
                        if sum(1 for s in case["steps"][:idx] if s.get("event_key") == step.get("event_key")) > 0:
                            errors.append(f"{cid}: duplicate event key {step.get('event_key')}")
                if expect.get("op") == "correct" and isinstance(step.get("text"), str):
                    text = step["text"]
                    # suggestions ranges valid UTF-8 boundaries and source match
                    for suggestion in expect.get("suggestions", []) or []:
                        start, end = suggestion["start"], suggestion["end"]
                        if not is_valid_utf8_range(text, start, end):
                            errors.append(f"{cid}: misaligned byte range [{start},{end})")
                            continue
                        actual = text.encode("utf-8")[start:end].decode("utf-8")
                        if "source" in suggestion and suggestion["source"] != actual:
                            errors.append(f"{cid}: suggestion source mismatch at step {idx}")
                        if not suggestion.get("target"):
                            errors.append(f"{cid}: empty answer target at step {idx}")
                        targets = collect_gold_setup_targets(case, resources)
                        if suggestion.get("target") not in targets:
                            errors.append(f"{cid}: wrong/unknown answer target {suggestion.get('target')} at step {idx}")
                        # target family split isolation
                        target = suggestion.get("target")
                        if target in target_split and target_split[target] != split:
                            errors.append(f"{cid}: target family {target} leaked across splits")
                        target_split.setdefault(target, split)
                    # expected_text must be non-empty unless input empty
                    if not expect.get("expected_text"):
                        errors.append(f"{cid}: empty expected_text at step {idx}")
                    # protected spans must not contain suggestions
                    for suggestion in expect.get("suggestions", []) or []:
                        for ps, pe in expect.get("protected_spans", []) or []:
                            if suggestion["start"] < pe and ps < suggestion["end"]:
                                errors.append(f"{cid}: suggestion overlaps protected span")
            counts[split][case["category"]] = counts[split].get(case["category"], 0) + 1
    if manifest is not None:
        # manifest must not contain gold answer targets or case text
        manifest_text = json.dumps(manifest, ensure_ascii=False)
        for split in SPLIT_NAMES:
            for gold in golds_by_split.get(split, []):
                for expect in gold.get("expects", []):
                    for suggestion in expect.get("suggestions", []) or []:
                        target = suggestion.get("target", "")
                        if len(target) >= 5 and f'"{target}"' in manifest_text:
                            errors.append(f"answer target leak in manifest: {target}")
        if manifest.get("seed") != DEFAULT_SEED and manifest.get("seed") is not None:
            errors.append("manifest seed mismatch")
        if manifest.get("totals", {}).get("cases") not in (None, total_cases):
            errors.append("manifest totals mismatch")
    if errors:
        raise DatasetError("; ".join(errors[:20]))
    return {"counts": counts, "cases": total_cases}


def write_dataset(out_dir: Path, seed: int) -> dict:
    if out_dir.exists() and any(out_dir.iterdir()):
        # Remove generated subpaths only; refuse to silently delete unrelated files.
        managed = {"manifest.json", "smoke.json", "resources"}
        managed.update(f"cases_{s}.jsonl" for s in SPLIT_NAMES)
        managed.update(f"gold_{s}.jsonl" for s in SPLIT_NAMES)
        unknown = [p.name for p in out_dir.iterdir() if p.name not in managed]
        if unknown:
            raise DatasetError(f"refusing to clean non-generated entries in {out_dir}: {unknown[:5]}")
        for name in managed:
            target = out_dir / name
            if target.is_dir():
                shutil.rmtree(target)
            elif target.exists():
                target.unlink()
    out_dir.mkdir(parents=True, exist_ok=True)
    builder, resources = build_dataset(seed)
    cases_by_split = {s: builder.cases[s] for s in SPLIT_NAMES}
    golds_by_split = {s: builder.golds[s] for s in SPLIT_NAMES}
    # deterministic order: category order then id
    category_order = list(CATEGORY_TOTALS.keys())
    for split in SPLIT_NAMES:
        cases_by_split[split].sort(key=lambda c: (category_order.index(c["category"]), c["id"]))
        golds_by_split[split].sort(key=lambda g: (category_order.index(g["category"]), g["id"]))
    validate_dataset(cases_by_split, golds_by_split, None, resources)
    file_hashes = {}
    counts = {}
    for split in SPLIT_NAMES:
        cases_path = out_dir / f"cases_{split}.jsonl"
        gold_path = out_dir / f"gold_{split}.jsonl"
        cases_text = "".join(
            json.dumps(c, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
            for c in cases_by_split[split]
        )
        gold_text = "".join(
            json.dumps(g, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
            for g in golds_by_split[split]
        )
        cases_path.write_text(cases_text, encoding="utf-8")
        gold_path.write_text(gold_text, encoding="utf-8")
        file_hashes[f"cases_{split}.jsonl"] = sha256_bytes(cases_text.encode("utf-8"))
        file_hashes[f"gold_{split}.jsonl"] = sha256_bytes(gold_text.encode("utf-8"))
        counts[split] = {
            cat: sum(1 for c in cases_by_split[split] if c["category"] == cat)
            for cat in category_order
            if any(c["category"] == cat for c in cases_by_split[split])
        }
    resources_dir = out_dir / "resources"
    resources_dir.mkdir(exist_ok=True)
    for name, text in sorted(resources.items()):
        path = resources_dir / name
        path.write_text(text, encoding="utf-8")
        file_hashes[f"resources/{name}"] = sha256_bytes(text.encode("utf-8"))
    # smoke: deterministic first 5 cases per category from calibration
    smoke = {}
    for cat in category_order:
        ids = [
            c["id"]
            for c in cases_by_split["calibration"]
            if c["category"] == cat
        ][:5]
        smoke[cat] = ids
    smoke_text = dump_json(smoke)
    (out_dir / "smoke.json").write_text(smoke_text, encoding="utf-8")
    file_hashes["smoke.json"] = sha256_bytes(smoke_text.encode("utf-8"))
    manifest = {
        "generator": GENERATOR,
        "generator_version": GENERATOR_VERSION,
        "fixture_version": FIXTURE_VERSION,
        "seed": seed,
        "data_source": "self-authored synthetic text only; no real transcripts or personal data",
        "quota_targets": SPLIT_QUOTAS,
        "counts": counts,
        "totals": {
            "cases": sum(len(v) for v in cases_by_split.values()),
            "by_split": {s: len(cases_by_split[s]) for s in SPLIT_NAMES},
        },
        "files": file_hashes,
        "collision_report": {
            "dedup_collisions_resampled": builder.collisions,
            "total_cases": sum(len(v) for v in cases_by_split.values()),
        },
        "notes": [
            "cases_*.jsonl contains no expected answers; gold_*.jsonl is scoring-side only",
            "manifest contains no answer terms or case text",
            "calibration/validation/test families and targets are disjoint",
        ],
    }
    validate_dataset(cases_by_split, golds_by_split, manifest, resources)
    manifest_text = dump_json(manifest)
    (out_dir / "manifest.json").write_text(manifest_text, encoding="utf-8")
    return manifest


def check_output(seed: int, out_dir: Path) -> None:
    with tempfile.TemporaryDirectory(prefix="s2t-exp-check-") as td:
        temp = Path(td) / "experience"
        manifest = write_dataset(temp, seed)
        expected_files = sorted(
            list(manifest["files"].keys()) + ["manifest.json"]
        )
        for name in expected_files:
            left = (out_dir / name).read_bytes() if (out_dir / name).exists() else None
            right = (temp / name).read_bytes()
            if left != right:
                raise DatasetError(f"generated file differs from committed copy: {name}")
        existing = sorted(
            p.relative_to(out_dir).as_posix()
            for p in out_dir.rglob("*")
            if p.is_file() and p.relative_to(out_dir).as_posix() not in expected_files
        )
        if existing:
            raise DatasetError(f"unexpected files in output dir: {existing[:5]}")
        # Validate committed copy too.
        cases_by_split = {}
        golds_by_split = {}
        for split in SPLIT_NAMES:
            cases_by_split[split] = [
                json.loads(line)
                for line in (out_dir / f"cases_{split}.jsonl").read_text(encoding="utf-8").splitlines()
                if line.strip()
            ]
            golds_by_split[split] = [
                json.loads(line)
                for line in (out_dir / f"gold_{split}.jsonl").read_text(encoding="utf-8").splitlines()
                if line.strip()
            ]
        resources = {
            p.name: p.read_text(encoding="utf-8")
            for p in (out_dir / "resources").iterdir()
            if p.is_file()
        }
        committed_manifest = json.loads((out_dir / "manifest.json").read_text(encoding="utf-8"))
        validate_dataset(cases_by_split, golds_by_split, committed_manifest, resources)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.check:
            check_output(args.seed, args.out)
            manifest = json.loads((args.out / "manifest.json").read_text(encoding="utf-8"))
            print(json.dumps({"ok": True, "check": True, "totals": manifest["totals"]}, ensure_ascii=False, sort_keys=True))
        else:
            manifest = write_dataset(args.out, args.seed)
            print(json.dumps({"ok": True, "totals": manifest["totals"], "counts": manifest["counts"]}, ensure_ascii=False, sort_keys=True))
    except DatasetError as exc:
        print(f"generate_experience.py: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
