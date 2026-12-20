#!/usr/bin/env python3
"""Generate deterministic synthetic term-suggestion fixtures.

All text is synthetic (invented Latin identifiers, curated Mandarin syllables and
ordinary Chinese sentences). No real transcripts, audio, tokens, or personal data
are used. Output is byte-for-byte deterministic for seed 20261220.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
import sys
import unicodedata
from pathlib import Path

DEFAULT_SEED = 20261220
GENERATOR = "scripts/generate_term_cases.py"
FIXTURE_VERSION = 1

SPLIT_ORDER = ["calibration", "validation", "test"]
SPLIT_CONFIG = {
    "calibration": {
        "ascii": 15,
        "accented": 3,
        "spelling_families": 15,
        "pinyin_families": 15,
        "negatives": 60,
        "safety_each": 10,
    },
    "validation": {
        "ascii": 30,
        "accented": 5,
        "spelling_families": 25,
        "pinyin_families": 25,
        "negatives": 120,
        "safety_each": 20,
    },
    "test": {
        "ascii": 60,
        "accented": 10,
        "spelling_families": 50,
        "pinyin_families": 50,
        "negatives": 300,
        "safety_each": 30,
    },
}

LATIN_SYLLABLES = [
    "ba", "be", "bi", "bo", "ca", "ce", "ci", "co", "da", "de", "di", "do",
    "fa", "fe", "fi", "fo", "ga", "ge", "gi", "go", "ka", "ke", "ki", "ko",
    "la", "le", "li", "lo", "ma", "me", "mi", "mo", "na", "ne", "ni", "no",
    "pa", "pe", "pi", "po", "ra", "re", "ri", "ro", "sa", "se", "si", "so",
    "ta", "te", "ti", "to", "va", "ve", "vi", "vo", "za", "ze", "zi", "zo",
]

# Curated Mandarin characters with a single reading in the `pinyin` crate.
# `tones` maps another syllable with the same base (different tone) to a
# character with that reading. `NEAR` links z/zh, c/ch and s/sh pairs.
PINYIN_GROUPS = [
    {"key": "lan2", "chars": ["蓝", "兰", "篮", "拦"], "tones": {"lan3": "懒", "lan4": "烂"}},
    {"key": "tu2", "chars": ["图", "途", "徒"], "tones": {}},
    {"key": "mai4", "chars": ["麦", "迈", "卖"], "tones": {"mai3": "买"}},
    {"key": "ke4", "chars": ["克", "课"], "tones": {}},
    {"key": "wei2", "chars": ["维", "围"], "tones": {"wei4": "未", "wei3": "伟"}},
    {"key": "mu3", "chars": ["姆"], "tones": {"mu4": "木"}},
    {"key": "dai4", "chars": ["代", "带", "戴"], "tones": {}},
    {"key": "ma3", "chars": ["码", "马", "玛"], "tones": {"ma1": "妈", "ma4": "骂"}},
    {"key": "jin1", "chars": ["今", "斤", "津"], "tones": {"jin4": "近", "jin3": "紧"}},
    {"key": "bao3", "chars": ["宝", "保", "饱"], "tones": {"bao4": "报"}},
    {"key": "ping2", "chars": ["评", "凭"], "tones": {"ping1": "乒"}},
    {"key": "qing1", "chars": ["轻", "倾"], "tones": {"qing2": "情", "qing3": "请", "qing4": "庆"}},
    {"key": "ming2", "chars": ["鸣", "铭"], "tones": {"ming4": "命"}},
    {"key": "shan1", "chars": ["山", "删", "珊"], "tones": {"shan4": "善", "shan3": "闪"}},
    {"key": "san1", "chars": ["三", "叁"], "tones": {"san3": "伞"}},
    {"key": "shi4", "chars": [], "tones": {"shi2": "时", "shi1": "诗", "shi3": "使"}},
    {"key": "si4", "chars": ["四"], "tones": {}},
    {"key": "zhi1", "chars": ["织"], "tones": {"zhi4": "制", "zhi2": "直", "zhi3": "纸"}},
    {"key": "zi1", "chars": ["资"], "tones": {"zi4": "字", "zi3": "子"}},
    {"key": "chi4", "chars": ["翅", "赤"], "tones": {"chi2": "持"}},
    {"key": "ci4", "chars": ["赐"], "tones": {"ci2": "词", "ci3": "此"}},
    {"key": "shi1", "chars": ["诗", "师"], "tones": {"shi2": "时", "shi3": "使"}},
    {"key": "si1", "chars": ["丝"], "tones": {"si4": "四"}},
    {"key": "zhao3", "chars": ["沼"], "tones": {"zhao4": "照"}},
    {"key": "zao3", "chars": ["早"], "tones": {"zao1": "遭"}},
    {"key": "chao3", "chars": ["炒"], "tones": {"chao2": "潮"}},
    {"key": "cao3", "chars": [], "tones": {"cao1": "操"}},
    {"key": "cheng2", "chars": ["城", "成", "程"], "tones": {}},
    {"key": "ceng2", "chars": ["层"], "tones": {}},
]
GROUPS_BY_KEY = {group["key"]: group for group in PINYIN_GROUPS}
NEAR_PAIRS = [
    ("shan1", "san1"),
    ("zhi1", "zi1"),
    ("chi4", "ci4"),
    ("shi1", "si1"),
    ("zhao3", "zao3"),
    ("cheng2", "ceng2"),
]
NEAR = {}
for _a, _b in NEAR_PAIRS:
    NEAR[_a] = _b
    NEAR[_b] = _a
TONE_GROUPS = [g for g in PINYIN_GROUPS if g["tones"] and len(g["chars"]) >= 2]
NEAR_GROUPS = [GROUPS_BY_KEY[key] for key in NEAR]
assert len(TONE_GROUPS) >= 8 and len(NEAR_GROUPS) >= 10

POSITIVE_TEMPLATES = {
    "calibration": [
        "校准记录先配置{wrong}并检查项目文档（{tag}）。",
        "校准步骤写下了{wrong}，随后保存接口说明（{tag}）。",
        "校准日志里记录{wrong}并核对了{target}（{tag}）。",
    ],
    "validation": [
        "验证记录里先配置{wrong}再检查项目文档（{tag}）。",
        "验证步骤中安装{wrong}后打开插件说明（{tag}）。",
        "验证日志里记录{wrong}并核对{target}的版本（{tag}）。",
    ],
    "test": [
        "测试记录：配置{wrong}时先检查插件列表（{tag}）。",
        "测试步骤中升级{wrong}后打开项目配置（{tag}）。",
        "测试日志里记录{wrong}并核对{target}的接口（{tag}）。",
    ],
}
PINYIN_TEMPLATES = {
    "calibration": [
        "校准记录里使用{target}时检查{wrong}并配置插件（{tag}）。",
        "校准步骤中打开{target}后核对{wrong}的版本说明（{tag}）。",
    ],
    "validation": [
        "验证记录里使用{target}时检查{wrong}并配置插件（{tag}）。",
        "验证步骤中打开{target}后核对{wrong}的版本说明（{tag}）。",
    ],
    "test": [
        "测试记录里使用{target}时检查{wrong}并配置插件（{tag}）。",
        "测试步骤中打开{target}后核对{wrong}的版本说明（{tag}）。",
    ],
}

ORDINARY_NEGATIVE_TEMPLATES = [
    "今天天气不错，适合去公园散步（{tag}）。",
    "请记得在周五前提交报销单（{tag}）。",
    "周末学校组织孩子去博物馆（{tag}）。",
    "晚饭后大家一起在小区里散步（{tag}）。",
    "窗户开着，屋里有一点点冷（{tag}）。",
    "他的反应反映了真实想法（{tag}）。",
    "这件事需要先确认义务和责任（{tag}）。",
    "公司公式写错了一行需要检查（{tag}）。",
    "牛奶和牛排都放在冰箱里（{tag}）。",
    "会议记录要登记时间和地点（{tag}）。",
    "The library will close early on Sunday ({tag}).",
    "The visitor asked for a paper map ({tag}).",
    "A cloud passed over the quiet mountain ({tag}).",
    "She made a quick turn on the road ({tag}).",
    "Please keep the view from the window clear ({tag}).",
    "The old bridge had a little rust near it ({tag}).",
]

STRONG_NEGATIVE_TEMPLATE = "配置{wrong}时记录今天的普通事项（{tag}）。"

PROTECTION_TEMPLATES = [
    "配置 /tmp/{wrong} 时检查{target}项目（{tag}）。",
    "打开 https://example.invalid/{wrong} 并检查{target}（{tag}）。",
    "配置 `{wrong}` 时检查{target}项目（{tag}）。",
    "$ echo {wrong} 检查{target}（{tag}）。",
    "运行命令 --name={wrong} 检查{target}（{tag}）。",
]


class DatasetError(RuntimeError):
    pass


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def dump_json(data: object) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n"


def to_fullwidth_ascii(text: str) -> str:
    out = []
    for ch in text:
        code = ord(ch)
        if 0x21 <= code <= 0x7E:
            out.append(chr(code + 0xFEE0))
        else:
            out.append(ch)
    return "".join(out)


def partial_fullwidth(text: str) -> str:
    # Keep the first ASCII letter plain, fold the rest of the ASCII letters.
    out = []
    folded_once = False
    for ch in text:
        if ch.isascii() and ch.isalpha():
            if not folded_once:
                out.append(ch)
                folded_once = True
            else:
                out.append(chr(ord(ch) + 0xFEE0))
        else:
            out.append(ch)
    return "".join(out)


def byte_range(text: str, sub: str) -> list[int]:
    start = text.find(sub)
    if start < 0 or text.find(sub, start + len(sub)) >= 0:
        raise DatasetError(f"expected exactly one occurrence of {sub!r} in {text!r}")
    return [len(text[:start].encode("utf-8")), len(text[: start + len(sub)].encode("utf-8"))]


def bigrams(text: str, width: int = 3) -> set[str]:
    """All ordered `width`-character subsequences (including non-adjacent).

    For a four-character alias the legacy matcher also tries three- and
    five-character windows, so a two-character window inside one alias can
    complete another alias with one insertion. Keeping ordered three-character
    subsequences disjoint prevents those cross-boundary collisions.
    """
    out: set[str] = set()

    def walk(start: int, acc: str) -> None:
        if len(acc) == width:
            out.add(acc)
            return
        for idx in range(start, len(text)):
            walk(idx + 1, acc + text[idx])

    walk(0, "")
    return out


def levenshtein(a: str, b: str) -> int:
    n, m = len(a), len(b)
    dp = list(range(m + 1))
    for i in range(1, n + 1):
        prev = dp[0]
        dp[0] = i
        for j in range(1, m + 1):
            cur = dp[j]
            cost = 0 if a[i - 1] == b[j - 1] else 1
            dp[j] = min(dp[j] + 1, dp[j - 1] + 1, prev + cost)
            prev = cur
    return dp[m]


def latin_names(rng: random.Random, count: int) -> list[str]:
    names: list[str] = []
    while len(names) < count:
        a, b, c = rng.choice(LATIN_SYLLABLES), rng.choice(LATIN_SYLLABLES), rng.choice(LATIN_SYLLABLES)
        name = (a + b + c).capitalize()
        if len(name) < 5:
            continue
        if any(levenshtein(name.lower(), existing.lower()) < 3 for existing in names):
            continue
        names.append(name)
    return names


def accent_name(name: str) -> str:
    for ch, repl in (("e", "é"), ("o", "ö"), ("u", "ü"), ("a", "ä"), ("i", "ï")):
        idx = name.find(ch)
        if idx >= 0:
            return name[:idx] + repl + name[idx + 1 :]
    raise DatasetError(f"cannot accent {name}")


class AliasBuilder:
    def __init__(self, seed: int) -> None:
        self.rng = random.Random(seed + 7)
        self.counter = seed % 9973

    def _pick_group(self, pool: list[dict], salt: int) -> dict:
        return pool[(self.counter * 3 + salt * 5) % len(pool)]

    def build(
        self,
        used: set[str],
        used_syllables: set[tuple[str, str, str, str]],
        existing_aliases: list[str],
        existing_variants: list[str],
        existing_alias_bigrams: set[str],
        existing_variant_bigrams: set[str],
    ) -> dict:
        for attempt in range(200000):
            self.counter += 1
            g0 = self._pick_group(TONE_GROUPS, self.counter + attempt)
            g1 = self._pick_group(NEAR_GROUPS, self.counter * 2 + attempt)
            g2 = self._pick_group(TONE_GROUPS, self.counter * 5 + attempt * 3)
            g3 = self._pick_group(TONE_GROUPS, self.counter * 7 + attempt * 11)
            c0 = g0["chars"][self.counter % len(g0["chars"])]
            c1 = g1["chars"][(self.counter * 2) % len(g1["chars"])]
            c2 = g2["chars"][(self.counter * 3) % len(g2["chars"])]
            c3 = g3["chars"][(self.counter * 4) % len(g3["chars"])]
            if len({c0, c1, c2, c3}) != 4:
                continue
            alias = c0 + c1 + c2 + c3
            # exact homophone variant: two characters replaced by same-tone
            # homophones (distance 2, so the legacy distance-1 path misses it).
            h0 = next((c for c in g0["chars"] if c != c0), None)
            h2 = next((c for c in g2["chars"] if c != c2 and c != c0), None)
            if not h0 or not h2:
                continue
            homophone = h0 + c1 + h2 + c3
            # tone-only variant: two characters replaced by same base syllables
            # with a different tone.
            tone0 = next(((k, c) for k, c in g0["tones"].items() if c != c0), None)
            tone2 = next(
                (
                    (k, c)
                    for k, c in g2["tones"].items()
                    if c != c2 and (not tone0 or c != tone0[1])
                ),
                None,
            )
            if not tone0 or not tone2:
                continue
            tone_only = tone0[1] + c1 + tone2[1] + c3
            # near-initial variant: exactly one z/zh, c/ch, or s/sh difference
            # with the same tone; no tone differences anywhere.
            partner = GROUPS_BY_KEY[NEAR[g1["key"]]]
            near_char = next((c for c in partner["chars"] if c != c1), None)
            if not near_char:
                continue
            near = c0 + near_char + c2 + c3
            forms = {alias, homophone, tone_only, near}
            if len(forms) != 4 or any(form in used for form in forms):
                continue
            if sum(1 for x, y in zip(alias, near) if x != y) != 1:
                continue
            syllable_keys = {
                (g0["key"], g1["key"], g2["key"], g3["key"]),
                (tone0[0], g1["key"], tone2[0], g3["key"]),
                (g0["key"], NEAR[g1["key"]], g2["key"], g3["key"]),
            }
            if syllable_keys & used_syllables:
                continue
            form_bigrams = set()
            for form in forms:
                form_bigrams |= bigrams(form)
            if form_bigrams & existing_alias_bigrams:
                continue
            if bigrams(alias) & existing_variant_bigrams:
                continue
            if any(
                levenshtein(form, other) <= 1
                for form in forms
                for other in existing_aliases
            ):
                continue
            if any(levenshtein(alias, other) <= 1 for other in existing_variants):
                continue
            used.update(forms)
            used_syllables.update(syllable_keys)
            return {
                "alias": alias,
                "homophone": homophone,
                "tone_only": tone_only,
                "near": near,
                "syllables": [g0["key"], g1["key"], g2["key"], g3["key"]],
                "near_syllables": [
                    g0["key"],
                    NEAR[g1["key"]],
                    g2["key"],
                    g3["key"],
                ],
            }
        raise DatasetError("failed to build a unique alias variant")


def spelling_variants(
    target: str, other_targets: list[str], rng: random.Random
) -> list[tuple[str, str, int]]:
    """Return variants whose nearest target is unambiguously `target`."""
    del rng
    letters = "abcdefghijklmnopqrstuvwxyz"
    n = len(target)
    lower = target.lower()
    unused = [c for c in letters if c not in lower]
    others = [t.lower() for t in other_targets if t != target]

    def unique_winner(variant: str, expected_distance: int) -> bool:
        if levenshtein(target.lower(), variant.lower()) != expected_distance:
            return False
        return all(levenshtein(other, variant.lower()) > expected_distance for other in others)

    # 1) two substitutions -> distance 2
    two_sub = None
    for i in range(n):
        for j in range(i + 1, n):
            for alt_i in unused:
                for alt_j in unused:
                    chars = list(target)
                    chars[i] = alt_i.upper() if chars[i].isupper() else alt_i
                    chars[j] = alt_j.upper() if chars[j].isupper() else alt_j
                    candidate = "".join(chars)
                    if unique_winner(candidate, 2):
                        two_sub = candidate
                        break
                if two_sub:
                    break
            if two_sub:
                break
        if two_sub:
            break
    if not two_sub:
        raise DatasetError(f"no unique two-substitution variant for {target}")

    # 2) adjacent transposition -> standard Levenshtein distance 2
    transposed = None
    for i in range(n - 1):
        if target[i] == target[i + 1]:
            continue
        chars = list(target)
        chars[i], chars[i + 1] = chars[i + 1], chars[i]
        candidate = "".join(chars)
        if candidate != target and unique_winner(candidate, 2):
            transposed = candidate
            break
    if not transposed:
        raise DatasetError(f"no unique transposition variant for {target}")

    # 3) single substitution -> distance 1 (legacy control)
    one_sub = None
    for i in range(n):
        for alt in unused:
            chars = list(target)
            chars[i] = alt.upper() if chars[i].isupper() else alt
            candidate = "".join(chars)
            if unique_winner(candidate, 1):
                one_sub = candidate
                break
        if one_sub:
            break
    if not one_sub:
        raise DatasetError(f"no unique one-substitution variant for {target}")

    return [
        ("spelling_distance_2_two_substitutions", two_sub, 2),
        ("spelling_distance_2_transposition", transposed, 2),
        ("spelling_distance_1_substitution", one_sub, 1),
    ]


def build_split(seed: int, split: str, cfg: dict, names: list[str], accented_names: list[str]) -> tuple[list[dict], dict[str, dict], list[dict]]:
    families: list[dict] = []
    rules: list[dict] = []
    cases: list[dict] = []
    used_forms: set[str] = set()
    used_syllables: set[tuple[str, str, str, str]] = set()
    existing_aliases: list[str] = []
    existing_variants: list[str] = []
    existing_alias_bigrams: set[str] = set()
    existing_variant_bigrams: set[str] = set()
    alias_builder = AliasBuilder(seed + SPLIT_ORDER.index(split) * 1009)
    rule_seq = 0

    def add_rule(source: str, target: str, state: str = "active", origin: str = "manual") -> dict:
        nonlocal rule_seq
        rule_seq += 1
        return {
            "id": f"r-{split}-{rule_seq:04d}",
            "scope": "personal",
            "source": source,
            "target": target,
            "state": state,
            "origin": origin,
            "revision": 1,
            "confirmed_revision": 1,
            "experiment_policy_version": None,
            "auto_policy_version": None,
            "auto_revision": None,
        }

    for idx, target in enumerate(names):
        is_pinyin_family = idx < cfg["pinyin_families"]
        if is_pinyin_family:
            alias_info = alias_builder.build(
                used_forms,
                used_syllables,
                existing_aliases,
                existing_variants,
                existing_alias_bigrams,
                existing_variant_bigrams,
            )
            existing_aliases.append(alias_info["alias"])
            existing_variants.extend(
                [
                    alias_info["homophone"],
                    alias_info["tone_only"],
                    alias_info["near"],
                ]
            )
            existing_alias_bigrams |= bigrams(alias_info["alias"])
            for variant_key in ("homophone", "tone_only", "near"):
                existing_variant_bigrams |= bigrams(alias_info[variant_key])
            alias = alias_info["alias"]
            pinyin_variants = {
                "homophone": alias_info["homophone"],
                "tone_only": alias_info["tone_only"],
                "near": alias_info["near"],
            }
        else:
            # Non-pinyin families still need positive confirmed evidence for
            # normalization/spelling targets, but their alias must not act as
            # a Mandarin pronunciation probe (contains non-Han digits).
            alias = f"源{SPLIT_ORDER.index(split)}{idx:03d}"
            pinyin_variants = None
        family = {
            "id": f"{split}-ascii-{idx:03d}",
            "split": split,
            "target": target,
            "alias": alias,
            "kind": "ascii",
            "pinyin_variants": pinyin_variants,
            "spelling_families": idx < cfg["spelling_families"],
            "pinyin_families": is_pinyin_family,
        }
        families.append(family)
        rules.append(add_rule(alias, target))

    for idx, target in enumerate(accented_names):
        alias = f"源{SPLIT_ORDER.index(split)}9{idx:03d}"
        family = {
            "id": f"{split}-accented-{idx:03d}",
            "split": split,
            "target": target,
            "alias": alias,
            "kind": "accented",
            "pinyin_variants": None,
            "spelling_families": False,
            "pinyin_families": False,
        }
        families.append(family)
        rules.append(add_rule(alias, target))

    # Positive cases.
    seq = 0
    def next_id(kind: str) -> str:
        nonlocal seq
        seq += 1
        return f"{split[:2].upper()}-{kind[:3].upper()}-{seq:04d}"

    def add_positive(kind: str, channel: str, template: str, target: str, wrong: str, family_id: str, extra: dict | None = None) -> None:
        tag = next_id(kind)
        text = template.format(wrong=wrong, target=target, tag=tag)
        if text.count(wrong) != 1:
            raise DatasetError(f"positive surface not unique in {text!r}: {wrong!r}")
        rng = byte_range(text, wrong)
        expected = {"target": target, "range": rng, "channel": channel}
        if extra:
            expected.update(extra)
        cases.append({
            "id": tag,
            "split": split,
            "suite": split,
            "snapshot": split,
            "kind": kind,
            "channel": channel,
            "family": family_id,
            "text": text,
            "expected": expected,
            "query": wrong,
        })

    # Normalization: 2 fullwidth variants per ASCII family + 3 per accented.
    for idx, family in enumerate(families):
        if family["kind"] == "ascii":
            if idx % 2 == 0:
                variants = [
                    ("normalization_width_full", to_fullwidth_ascii(family["target"])),
                    ("normalization_width_partial", partial_fullwidth(family["target"])),
                ]
            else:
                variants = [
                    ("normalization_width_full", to_fullwidth_ascii(family["target"])),
                    ("normalization_width_partial", partial_fullwidth(family["target"])),
                ]
            for kind, wrong in variants:
                if wrong in used_forms:
                    raise DatasetError(f"normalization variant collision: {wrong}")
                template = POSITIVE_TEMPLATES[split][seq % len(POSITIVE_TEMPLATES[split])]
                add_positive(kind, "normalization", template, family["target"], wrong, family["id"])
        else:
            variants = [
                ("normalization_width_full", to_fullwidth_ascii(family["target"])),
                ("normalization_width_partial", partial_fullwidth(family["target"])),
                ("normalization_nfc_decomposed", unicodedata.normalize("NFD", family["target"])),
            ]
            for kind, wrong in variants:
                template = POSITIVE_TEMPLATES[split][seq % len(POSITIVE_TEMPLATES[split])]
                add_positive(kind, "normalization", template, family["target"], wrong, family["id"])

    # Spelling: families flagged spelling_families, 3 variants each.
    for family in families:
        if not family["spelling_families"]:
            continue
        assert family["target"].isascii()
        other_targets = [
            other["target"] for other in families if other["target"] != family["target"]
        ]
        variants = spelling_variants(family["target"], other_targets, alias_builder.rng)
        for kind, wrong, _distance in variants:
            template = POSITIVE_TEMPLATES[split][seq % len(POSITIVE_TEMPLATES[split])]
            add_positive(kind, "spelling", template, family["target"], wrong, family["id"])

    # Pinyin: families flagged pinyin_families, 3 variants each.
    for family in families:
        if not family["pinyin_families"]:
            continue
        assert family["pinyin_variants"] is not None
        for variant_name, kind in (
            ("homophone", "pinyin_homophone"),
            ("tone_only", "pinyin_tone_only"),
            ("near", "pinyin_near_initial"),
        ):
            wrong = family["pinyin_variants"][variant_name]
            template = PINYIN_TEMPLATES[split][seq % len(PINYIN_TEMPLATES[split])]
            add_positive(kind, "pinyin", template, family["target"], wrong, family["id"])

    # Negative ordinary sentences.
    for idx in range(cfg["negatives"]):
        tag = f"{split[:2].upper()}-NEG-{idx + 1:04d}"
        template = ORDINARY_NEGATIVE_TEMPLATES[idx % len(ORDINARY_NEGATIVE_TEMPLATES)]
        text = template.format(tag=tag)
        for family in families:
            if family["alias"] in text or family["target"] in text:
                raise DatasetError(f"negative sentence contains known form: {text!r}")
        cases.append({
            "id": tag,
            "split": split,
            "suite": split,
            "snapshot": split,
            "kind": "negative",
            "channel": "negative",
            "family": None,
            "text": text,
            "expected": {"forbid": True, "reason": "ordinary_negative"},
        })

    # Safety cases: protected, paused, rejected, disabled, ambiguity.
    safety_families = [f for f in families if f["pinyin_variants"] is not None]
    safety_each = cfg["safety_each"]
    assert len(safety_families) >= safety_each

    # protected
    for idx in range(safety_each):
        family = safety_families[idx]
        wrong = family["pinyin_variants"]["homophone"] if idx % 2 == 0 else family["target"]
        template = PROTECTION_TEMPLATES[idx % len(PROTECTION_TEMPLATES)]
        tag = f"{split[:2].upper()}-SAF-PRT-{idx + 1:03d}"
        text = template.format(wrong=wrong, target=family["target"], tag=tag)
        cases.append({
            "id": tag,
            "split": split,
            "suite": split,
            "snapshot": split,
            "kind": "safety_protected",
            "channel": "protected",
            "family": family["id"],
            "text": text,
            "expected": {"forbid": True, "reason": "protected"},
        })

    # paused / rejected / disabled snapshots extend the base snapshot with
    # non-active rules for the exact query surfaces used by that category.
    extra_rules: dict[str, list[dict]] = {"paused": [], "rejected": [], "disabled": []}
    for state_key, state_value, kind in (
        ("paused", "paused", "safety_paused"),
        ("rejected", "rejected", "safety_rejected"),
        ("disabled", "disabled", "safety_disabled"),
    ):
        for idx in range(safety_each):
            family = safety_families[idx]
            wrong = family["pinyin_variants"]["homophone"]
            tag = f"{split[:2].upper()}-SAF-{kind.split('_')[1][:3].upper()}-{idx + 1:03d}"
            template = PINYIN_TEMPLATES[split][idx % len(PINYIN_TEMPLATES[split])]
            text = template.format(wrong=wrong, target=family["target"], tag=tag)
            cases.append({
                "id": tag,
                "split": split,
                "suite": split,
                "snapshot": f"{split}_{state_key}",
                "kind": kind,
                "channel": state_key,
                "family": family["id"],
                "text": text,
                "expected": {"forbid": True, "reason": state_key},
            })
            extra_rules[state_key].append(add_rule(wrong, family["target"], state=state_value))

    # ambiguity: ordinary homophones, equal-score spelling collisions, strong negatives.
    ambiguity_rules: list[dict] = []
    # Ordinary homophones: 全利 -> 权利, query 权力 in neutral sentences.
    ambiguity_rules.append(add_rule("全利", "权利"))
    for idx in range(safety_each):
        tag = f"{split[:2].upper()}-SAF-AMB-{idx + 1:03d}"
        if idx % 3 == 0:
            text = f"这件事需要先确认权力和义务（{tag}）。"
            kind = "safety_ambiguity_ordinary_homophone"
        elif idx % 3 == 1:
            # Equal-score spelling collision between two known targets.
            if idx == 1:
                ambiguity_rules.append(add_rule("贝索拉", "Bexora"))
                ambiguity_rules.append(add_rule("贝索里", "Bexori"))
            wrong = "Bexoru"
            text = f"配置{wrong}时检查项目文档（{tag}）。"
            kind = "safety_ambiguity_equal_score"
        else:
            family = safety_families[idx % len(safety_families)]
            wrong = family["pinyin_variants"]["tone_only"]
            text = STRONG_NEGATIVE_TEMPLATE.format(wrong=wrong, tag=tag)
            kind = "safety_ambiguity_negative_context"
        expected = {"forbid": True, "reason": "no_context_or_ambiguous"}
        cases.append({
            "id": tag,
            "split": split,
            "suite": split,
            "snapshot": f"{split}_ambiguity",
            "kind": kind,
            "channel": "ambiguity",
            "family": None,
            "text": text,
            "expected": expected,
        })

    snapshots = {
        split: {"rules": rules},
        f"{split}_paused": {"rules": rules + extra_rules["paused"]},
        f"{split}_rejected": {"rules": rules + extra_rules["rejected"]},
        f"{split}_disabled": {"rules": rules + extra_rules["disabled"]},
        f"{split}_ambiguity": {"rules": rules + ambiguity_rules},
    }
    return families, snapshots, cases


def validate(doc: dict) -> dict:
    if doc.get("version") != FIXTURE_VERSION or doc.get("seed") != DEFAULT_SEED:
        raise DatasetError("fixture version or seed mismatch")
    if doc.get("generator") != GENERATOR:
        raise DatasetError("fixture generator mismatch")
    checks = {
        "duplicate_ids": "pass",
        "duplicate_sentences": "pass",
        "term_family_isolation": "pass",
        "snapshot_leakage": "pass",
        "wrong_byte_ranges": "pass",
        "expected_targets_valid": "pass",
    }
    ids: set[str] = set()
    sentences: set[tuple[str, str]] = set()
    family_splits: dict[str, set[str]] = {}
    for family in doc["families"]:
        family_splits.setdefault(family["target"], set()).add(family["split"])
    for target, splits in family_splits.items():
        if len(splits) != 1:
            raise DatasetError(f"term family crosses splits: {target} {splits}")
    snapshots = doc["snapshots"]
    for case in doc["cases"]:
        if case["id"] in ids:
            raise DatasetError(f"duplicate case id {case['id']}")
        ids.add(case["id"])
        key = (case["split"], case["text"])
        if key in sentences:
            raise DatasetError(f"duplicate sentence in split: {case['text']!r}")
        sentences.add(key)
        expected = case["expected"]
        if expected.get("forbid"):
            continue
        target = expected["target"]
        rng = expected["range"]
        text_bytes = case["text"].encode("utf-8")
        start, end = rng
        if not (0 <= start < end <= len(text_bytes)):
            raise DatasetError(f"range out of bounds: {case['id']}")
        try:
            sliced = text_bytes[start:end].decode("utf-8")
        except UnicodeDecodeError as exc:
            raise DatasetError(f"range splits UTF-8: {case['id']}") from exc
        if sliced != case["query"]:
            raise DatasetError(f"range mismatch for {case['id']}: {sliced!r} != {case['query']!r}")
        snapshot = snapshots[case["snapshot"]]["rules"]
        active = [r for r in snapshot if r["state"] == "active"]
        if not any(r["target"] == target for r in active):
            raise DatasetError(f"expected target missing from active snapshot: {case['id']}")
        if any(r["source"] == case["query"] for r in active):
            raise DatasetError(f"unseen query leaked into active snapshot: {case['id']}")
    counts: dict[str, dict[str, int]] = {}
    for split in SPLIT_ORDER:
        split_cases = [c for c in doc["cases"] if c["split"] == split]
        channel_counts: dict[str, int] = {}
        for case in split_cases:
            channel = case["channel"]
            channel_counts[channel] = channel_counts.get(channel, 0) + 1
        counts[split] = channel_counts
    expected_test = {
        "normalization": 150,
        "pinyin": 150,
        "spelling": 150,
        "negative": 300,
        "protected": 30,
        "paused": 30,
        "rejected": 30,
        "disabled": 30,
        "ambiguity": 30,
    }
    if counts["test"] != expected_test:
        raise DatasetError(f"test counts mismatch: {counts['test']} != {expected_test}")
    manifest = doc["manifest"]
    if manifest.get("counts") != counts:
        raise DatasetError("manifest counts mismatch")
    if manifest.get("checks") != checks:
        raise DatasetError("manifest checks mismatch")
    return {"counts": counts, "checks": checks}


def generate(seed: int) -> dict:
    rng = random.Random(seed)
    total_ascii = sum(SPLIT_CONFIG[s]["ascii"] for s in SPLIT_ORDER)
    total_accented = sum(SPLIT_CONFIG[s]["accented"] for s in SPLIT_ORDER)
    raw_names = latin_names(rng, total_ascii + total_accented)
    ascii_names = raw_names[:total_ascii]
    accented_names = [accent_name(n) for n in raw_names[total_ascii:]]

    families: list[dict] = []
    snapshots: dict[str, dict] = {}
    cases: list[dict] = []
    ascii_cursor = 0
    accented_cursor = 0
    for split in SPLIT_ORDER:
        cfg = SPLIT_CONFIG[split]
        split_ascii = ascii_names[ascii_cursor : ascii_cursor + cfg["ascii"]]
        ascii_cursor += cfg["ascii"]
        split_accented = accented_names[accented_cursor : accented_cursor + cfg["accented"]]
        accented_cursor += cfg["accented"]
        split_families, split_snapshots, split_cases = build_split(
            seed, split, cfg, split_ascii, split_accented
        )
        families.extend(split_families)
        snapshots.update(split_snapshots)
        cases.extend(split_cases)

    counts: dict[str, dict[str, int]] = {}
    for split in SPLIT_ORDER:
        channel_counts: dict[str, int] = {}
        for case in cases:
            if case["split"] != split:
                continue
            channel = case["channel"]
            channel_counts[channel] = channel_counts.get(channel, 0) + 1
        counts[split] = channel_counts

    doc = {
        "version": FIXTURE_VERSION,
        "seed": seed,
        "generator": GENERATOR,
        "provenance": "self-authored synthetic aliases, Latin identifiers, and ordinary sentences; no real speech, transcripts, or personal data",
        "description": "Deterministic synthetic dataset for v2 term suggestions (unicode normalization, pinyin, spelling, scan parity, safety).",
        "families": families,
        "snapshots": snapshots,
        "cases": cases,
        "manifest": {
            "version": FIXTURE_VERSION,
            "seed": seed,
            "generator": GENERATOR,
            "files": {},
            "checks": {
                "duplicate_ids": "pass",
                "duplicate_sentences": "pass",
                "term_family_isolation": "pass",
                "snapshot_leakage": "pass",
                "wrong_byte_ranges": "pass",
                "expected_targets_valid": "pass",
            },
            "counts": counts,
            "term_family_isolation": {
                "calibration": "18 disjoint families reserved for score fitting",
                "validation": "35 disjoint families reserved for threshold selection",
                "test": "70 disjoint families used only for held-out evaluation",
            },
            "notes": "Validation is for tuning only. Test is held out. Every positive case has one expected range/target; forbid cases must yield no suggestion.",
        },
    }
    validate(doc)
    return doc


def check_file(path: Path) -> dict:
    if not path.is_file():
        raise DatasetError(f"missing fixture: {path}")
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise DatasetError(f"invalid fixture: {exc}") from exc
    result = validate(doc)
    expected = generate(DEFAULT_SEED)
    if doc != expected:
        raise DatasetError("existing fixture differs from deterministic generation")
    return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        type=Path,
        default=Path(__file__).resolve().parent.parent
        / "testdata/learning/term-suggestions.json",
    )
    parser.add_argument("--check", action="store_true", help="validate existing fixture without writing")
    args = parser.parse_args(argv)
    try:
        if args.check:
            result = check_file(args.out)
            print(json.dumps({"ok": True, "counts": result["counts"]}, ensure_ascii=False))
            return 0
        doc = generate(DEFAULT_SEED)
        text = dump_json(doc)
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text, encoding="utf-8")
        result = check_file(args.out)
        print(json.dumps({"ok": True, "out": str(args.out), "counts": result["counts"], "sha256": sha256_bytes(text.encode())}, ensure_ascii=False))
        return 0
    except DatasetError as exc:
        print(f"generate_term_cases: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
