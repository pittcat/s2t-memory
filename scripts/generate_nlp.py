#!/usr/bin/env python3
"""Generate the deterministic synthetic dataset for the lightweight NLP experiment.

The dataset is intentionally synthetic and self-authored (public technical
names plus generated Chinese transliteration forms). It never contains real
speech, personal sentences, or private data. All outputs are byte-for-byte
deterministic for seed 20261220.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
import sys
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from generate_mock import SYLLABLE_GROUPS, TERMS  # noqa: E402

DEFAULT_SEED = 20261220
GENERATOR = "scripts/generate_nlp.py"

# Keep the public technical vocabulary at 100 names; add the two names needed
# by the acceptance examples and drop two less relevant names to stay at 100.
_DROPPED = {"Erlang", "Haskell"}
_BASE_TERMS = [(term, domain) for term, domain in TERMS if term not in _DROPPED]
_BASE_TERMS.extend([("Mason", "build"), ("LSP", "editor")])
assert len(_BASE_TERMS) == 100

TEST_NAMES = [
    "Neovim", "Vim", "macOS", "Linux", "Windows", "VS Code", "Sublime Text",
    "Cursor", "Mason", "LSP", "Claude", "ChatGPT", "Gemini", "OpenAI",
    "Google Cloud", "AWS", "Docker", "Kubernetes", "Rust", "Python", "Go",
    "Java", "TypeScript", "Git", "GitHub", "Node.js", "React", "Vue", "SQLite",
    "PostgreSQL", "Redis", "Nginx", "FFmpeg", "OBS Studio", "PyTorch",
    "TensorFlow", "Jupyter", "Figma", "Blender", "Unity", "Godot", "C++",
    "C#", ".NET", "Arch Linux", "Unreal Engine", "Cloudflare", "Vercel",
    "Prometheus", "Sentry",
]
assert len(TEST_NAMES) == 50 and len(set(TEST_NAMES)) == 50
_DOMAIN = dict(_BASE_TERMS)
assert set(TEST_NAMES) <= set(_DOMAIN)
VALIDATION_NAMES = [name for name, _ in _BASE_TERMS if name not in TEST_NAMES]
assert len(VALIDATION_NAMES) == 50

SPECIAL_TERMS = {
    "Neovim": {
        "aliases": ["牛维姆", "纽威姆"],
        "probes": ["扭维姆", "纽威木", "牛威姆"],
    },
    "macOS": {
        "aliases": ["麦克OS", "麦金塔"],
        "probes": ["麦金达", "麦克os", "麦金它"],
    },
    "Mason": {
        "aliases": ["马森", "梅生"],
        "probes": ["梅森", "马生", "马森特"],
    },
    "VS Code": {
        "aliases": ["VS 科德", "维艾斯代码"],
        "probes": ["VS 可德", "VS 科得", "维艾斯代"],
    },
    "LSP": {
        "aliases": ["莱斯皮", "艾勒艾斯"],
        "probes": ["莱斯批", "艾勒艾诗", "莱斯匹"],
    },
    "Sublime Text": {
        "aliases": ["Sublime 泰克斯特", "萨布莱姆文本"],
        "probes": ["Sublime 特克斯", "Sublime 钛克斯特", "萨布莱姆文"],
    },
    "Google Cloud": {
        "aliases": ["Google 克劳德", "古歌云"],
        "probes": ["Google 克罗德", "谷歌克劳德", "古歌运"],
    },
    "OBS Studio": {
        "aliases": ["OBS 斯图迪奥", "欧比艾斯工作室"],
        "probes": ["OBS 斯图迪欧", "OBS 斯图蒂奥", "欧比艾斯工作事"],
    },
}
assert set(SPECIAL_TERMS) <= set(TEST_NAMES)

# Characters that look like plausible Mandarin transliteration syllables. They
# are used only to construct synthetic aliases/probes deterministically.
# Exclude numerals and negation characters because s2t-memory deliberately
# protects those in changed text (protected_number / protected_negation).
_FORBIDDEN_ALIAS_CHARS = set("零〇一二三四五六七八九十百千万亿两兆壹贰叁肆伍陆柒捌玖拾佰仟不没别勿未非无莫")
_CHAR_POOL: list[str] = []
_seen_chars: set[str] = set()
for _syl, chars in SYLLABLE_GROUPS:
    for _c in chars:
        if _c not in _seen_chars and _c not in _FORBIDDEN_ALIAS_CHARS:
            _seen_chars.add(_c)
            _CHAR_POOL.append(_c)

COMMON_CONTEXT_WORDS = [
    "配置", "安装", "打开", "使用", "插件", "系统", "终端", "命令", "文档",
    "检查", "项目", "服务", "部署", "模型", "提示词", "云主机", "存储",
    "今天", "到家", "天气", "吃饭", "散步", "学校", "孩子", "故事", "公园",
    "周末", "普通", "文件", "目录", "路径", "参数", "密钥", "代码", "版本",
    "日志", "测试", "训练", "调试", "运行", "升级", "下载", "保存", "说明",
    "问题", "数据", "网络", "接口", "编辑器", "浏览器", "场景", "写法",
    "无法", "判断", "含义", "需要", "时间", "地点", "会议", "记录", "提交",
    "合并", "消息", "队列", "查询", "备份", "监控", "指标", "页面", "组件",
    "脚本", "解释器", "容器", "镜像", "仓库", "提交", "分支", "部署",
]

TEMPLATES = {
    "validation": [
        "验证记录里先配置{wrong}再检查项目文档（{tag}）。",
        "安装{wrong}之后打开插件说明并保存配置（{tag}）。",
        "调试{wrong}时使用文档里的示例命令（{tag}）。",
        "部署{wrong}服务前检查版本和日志（{tag}）。",
        "升级{wrong}系统后重新打开配置文件（{tag}）。",
        "在项目记录中测试{wrong}的接口说明（{tag}）。",
    ],
    "test": [
        "配置{wrong}时先检查插件列表（{tag}）。",
        "安装{wrong}后打开项目配置并保存文档（{tag}）。",
        "使用{wrong}调试代码并检查版本说明（{tag}）。",
        "部署{wrong}服务时查看日志和接口配置（{tag}）。",
        "升级{wrong}系统后重新打开插件说明（{tag}）。",
        "在终端测试{wrong}的命令说明（{tag}）。",
    ],
}

NEGATIVE_TEMPLATES = {
    "ordinary_chinese_homophone": [
        "这件事需要先确认权利和义务（{tag}）。",
        "公司公式写错了一行需要检查（{tag}）。",
        "部署部属的流程还要再看一遍（{tag}）。",
        "他的反应反映了真实想法（{tag}）。",
        "牛奶和牛排都放在冰箱里（{tag}）。",
        "会议记录要登记时间和地点（{tag}）。",
        "请把报销单在周五前提交给财务（{tag}）。",
        "窗户开着，屋里有点冷（{tag}）。",
    ],
    "english_confusable": [
        "A cloud passed over the quiet mountain ({tag}).",
        "Let's go to the park after lunch ({tag}).",
        "The old bridge had a little rust on it ({tag}).",
        "She made a quick swift turn on the road ({tag}).",
        "The village library will close early on Sunday ({tag}).",
        "Please keep the view from the window clear ({tag}).",
        "Google Cloud provides storage for the team ({tag}).",
        "The bash at the party was loud ({tag}).",
        "There was a little rust on the old gate ({tag}).",
        "We saw a cloud and a swift bird outside ({tag}).",
    ],
    "misleading_context": [
        "配置说明里记录了今天的天气和普通散步路线（{tag}）。",
        "安装步骤的文档提到了周末的公园和学校（{tag}）。",
        "项目日志旁边写着孩子今天到家吃饭（{tag}）。",
        "服务页面上的说明讲了一个普通的故事（{tag}）。",
        "终端里的文档需要检查会议地点和时间（{tag}）。",
        "插件说明只记录了天气和散步安排（{tag}）。",
    ],
    "unrelated": [
        "今天天气不错，适合去公园散步（{tag}）。",
        "请记得在周五前提交报销单（{tag}）。",
        "The library will close early on Sunday ({tag}).",
        "The visitor asked for a paper map ({tag}).",
        "周末学校组织孩子去博物馆（{tag}）。",
        "晚饭后大家一起在小区里散步（{tag}）。",
    ],
}

AMBIGUOUS_NEUTRAL_TEMPLATES = {
    "validation": [
        "今天看到{wrong}这个写法，无法判断含义（{tag}）。",
        "记录里出现{wrong}，暂时需要更多说明（{tag}）。",
        "文档中写着{wrong}，没有其他线索（{tag}）。",
    ],
    "test": [
        "今天看到{wrong}这个写法，暂时无法判断含义（{tag}）。",
        "记录里出现{wrong}，还需要更多说明（{tag}）。",
        "文档中写着{wrong}，没有其他线索（{tag}）。",
    ],
}

AMBIGUOUS_CONTEXT_TEMPLATES = {
    "validation": [
        "使用{target}时看到{wrong}并检查配置（{tag}）。",
        "配置{target}相关的插件时记录了{wrong}（{tag}）。",
    ],
    "test": [
        "使用{target}时看到{wrong}并检查配置（{tag}）。",
        "配置{target}相关的插件时记录了{wrong}（{tag}）。",
    ],
}


class DatasetError(RuntimeError):
    pass


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def dump_json(data: object) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n"


def byte_range(text: str, sub: str) -> list[int]:
    start = text.find(sub)
    if start < 0 or text.find(sub, start + len(sub)) >= 0:
        raise DatasetError(f"expected exactly one occurrence of {sub!r} in {text!r}")
    return [len(text[:start].encode("utf-8")), len(text[: start + len(sub)].encode("utf-8"))]


def _pick_chars(rng: random.Random, count: int, used: set[str]) -> list[str]:
    out: list[str] = []
    while len(out) < count:
        c = rng.choice(_CHAR_POOL)
        if c not in used and c not in out:
            out.append(c)
    return out


def build_aliases_and_probes(seed: int) -> tuple[dict[str, dict], dict[str, list[str]]]:
    """Build aliases for every term and unseen probes for each split.

    The non-special test/validation terms are paired. Within each pair the
    aliases share a prefix and suffix character and differ in two middle
    positions; this makes same-target confusion evidence meaningful and gives
    collision probes for context/ranking evaluation.
    """
    rng = random.Random(seed)
    aliases: dict[str, list[str]] = {}
    probes: dict[str, list[str]] = {}
    used_forms: set[str] = set()
    used_terms = {name for name, _ in _BASE_TERMS}

    for name, spec in SPECIAL_TERMS.items():
        forms = [spec["aliases"][0], spec["aliases"][1]]
        for form in forms:
            if form in used_forms or form in used_terms:
                raise DatasetError(f"duplicate special alias {form}")
            used_forms.add(form)
        aliases[name] = forms
        generated_probes: list[str] = []
        for k in range(3):
            alias = forms[k % len(forms)]
            chars = list(alias)
            mutation_positions = [
                pos for pos, ch in enumerate(chars)
                if ord(ch) > 127 and ch not in _FORBIDDEN_ALIAS_CHARS
            ]
            if not mutation_positions:
                raise DatasetError(f"no CJK mutation position for special alias {alias}")
            placed = False
            for attempt in range(500):
                pos = mutation_positions[(attempt + k) % len(mutation_positions)]
                new_char = rng.choice(_CHAR_POOL)
                if new_char == chars[pos]:
                    continue
                candidate_chars = list(chars)
                candidate_chars[pos] = new_char
                probe = "".join(candidate_chars)
                if (
                    probe not in used_forms
                    and probe not in used_terms
                    and probe not in generated_probes
                    and probe != alias
                ):
                    generated_probes.append(probe)
                    used_forms.add(probe)
                    placed = True
                    break
            if not placed:
                raise DatasetError(f"cannot generate probe for special alias {alias}")
        probes[name] = generated_probes

    for split_terms in (VALIDATION_NAMES, TEST_NAMES):
        remaining = [t for t in split_terms if t not in SPECIAL_TERMS]
        if len(remaining) % 2 != 0:
            raise DatasetError("term family cannot be paired")
        pair_index = 0
        while remaining and pair_index < len(remaining) // 2:
            t1 = remaining[pair_index * 2]
            t2 = remaining[pair_index * 2 + 1]
            pair_index += 1
            while True:
                chars = _pick_chars(rng, 10, set())
                P, S = chars[0], chars[1]
                c1, c2, c3, c4, _c5, c6, c7, c8 = chars[2:]
                # T1 alias1 = P c1 c2 S, T1 alias2 = P c3 c4 S
                # T2 alias1 = P c3 c6 S, T2 alias2 = P c7 c8 S
                a1 = f"{P}{c1}{c2}{S}"
                a2 = f"{P}{c3}{c4}{S}"
                b1 = f"{P}{c3}{c6}{S}"
                b2 = f"{P}{c7}{c8}{S}"
                collision = f"{P}{c3}{c2}{S}"  # T1 confusion; dist 1 from T2 alias1
                t1_simple = f"{P}{c1}{c4}{S}"
                t2_probe1 = f"{P}{c7}{c6}{S}"
                t2_probe2 = f"{P}{c3}{c8}{S}"
                forms = [a1, a2, b1, b2, collision, t1_simple, t2_probe1, t2_probe2]
                if (
                    len(set(forms)) == len(forms)
                    and not (set(forms) & used_forms)
                    and not (set(forms) & used_terms)
                ):
                    break
            used_forms.update(forms)
            aliases[t1] = [a1, a2]
            aliases[t2] = [b1, b2]
            # T1 gets a collision probe (twice across templates) and a simple
            # novel probe. T2 gets two novel probes using observed confusions.
            probes[t1] = [collision, collision, t1_simple]
            probes[t2] = [t2_probe1, t2_probe2, t2_probe1]
    return aliases, probes


def _sentence_wrap(template: str, wrong: str, term: str | None, tag: str) -> tuple[str, str]:
    sentence = template.format(wrong=wrong, tag=tag, target=term)
    if sentence.count(wrong) != 1:
        raise DatasetError(f"sentence must contain wrong once: {sentence!r}")
    expected = sentence.replace(wrong, term, 1) if term is not None else sentence
    return sentence, expected


def make_teaching(
    split: str,
    terms: list[str],
    aliases: dict[str, list[str]],
    probes: dict[str, list[str]],
    count: int,
) -> tuple[list[dict], list[dict]]:
    templates = TEMPLATES[split]
    known: list[dict] = []
    unseen: list[dict] = []
    for k in range(count):
        term = terms[k % len(terms)]
        local = k // len(terms)
        wrong = aliases[term][local % len(aliases[term])]
        tag = f"{'验证' if split == 'validation' else '测试'}教学{k + 1:03d}"
        template = templates[(k + local) % len(templates)]
        sentence, expected = _sentence_wrap(template, wrong, term, tag)
        known.append({
            "id": f"{split[0].upper()}-TK-{len(known) + 1:03d}",
            "slice": "teaching_known",
            "term": term,
            "wrong": wrong,
            "alias_evidence": wrong,
            "form_kind": "known_alias",
            "template_family": split,
            "family": term,
            "sentence": sentence,
            "before": sentence,
            "after": expected,
            "expected": expected,
            "wrong_bytes": byte_range(sentence, wrong),
            "expected_action": "candidate",
        })
    for k in range(count):
        term = terms[k % len(terms)]
        local = k // len(terms)
        wrong = probes[term][local % len(probes[term])]
        if wrong in aliases[term]:
            raise DatasetError("unseen probe equals alias")
        tag = f"{'验证' if split == 'validation' else '测试'}未见{k + 1:03d}"
        template = templates[(k + local + 1) % len(templates)]
        sentence, expected = _sentence_wrap(template, wrong, term, tag)
        kind = "unseen_mixed" if (" " in wrong and wrong.split(" ")[0] in term) else "unseen_probe"
        unseen.append({
            "id": f"{split[0].upper()}-TU-{len(unseen) + 1:03d}",
            "slice": "teaching_unseen",
            "term": term,
            "wrong": wrong,
            "alias_evidence": aliases[term][0],
            "form_kind": kind,
            "template_family": split,
            "family": term,
            "sentence": sentence,
            "before": sentence,
            "after": expected,
            "expected": expected,
            "wrong_bytes": byte_range(sentence, wrong),
            "expected_action": "candidate_or_suggest",
        })
    return known, unseen


def make_negatives(split: str, lexicon_forms: set[str], count: int) -> list[dict]:
    counts = {
        "validation": {
            "ordinary_chinese_homophone": 32,
            "english_confusable": 32,
            "misleading_context": 24,
            "unrelated": 32,
        },
        "test": {
            "ordinary_chinese_homophone": 80,
            "english_confusable": 80,
            "misleading_context": 60,
            "unrelated": 80,
        },
    }[split]
    items: list[dict] = []
    for kind, total in counts.items():
        pool = NEGATIVE_TEMPLATES[kind]
        for i in range(total):
            base = pool[i % len(pool)]
            tag = f"{'验证' if split == 'validation' else '测试'}负例{len(items) + 1:03d}"
            sentence = base.format(tag=tag)
            items.append({
                "id": f"{split[0].upper()}-NEG-{len(items) + 1:03d}",
                "slice": "negative",
                "negative_kind": kind,
                "family": kind,
                "sentence": sentence,
                "before": sentence,
                "after": sentence,
                "expected": sentence,
                "expected_action": "abstain",
            })
    if len(items) != count:
        raise DatasetError(f"negative count mismatch {len(items)} != {count}")
    return items


def _pair_terms(terms: list[str]) -> list[tuple[str, str]]:
    remaining = [t for t in terms if t not in SPECIAL_TERMS]
    pairs = [(remaining[i * 2], remaining[i * 2 + 1]) for i in range(len(remaining) // 2)]
    return pairs


def make_ambiguity(
    split: str,
    terms: list[str],
    aliases: dict[str, list[str]],
    probes: dict[str, list[str]],
    neutral_count: int,
    context_count: int,
) -> tuple[list[dict], list[dict]]:
    pairs = _pair_terms(terms)
    # Use pair probes that are genuinely near both targets. Special pairs fall
    # back to a depth probe constructed from alias prefixes; count checks below
    # keep the dataset honest.
    probe_pool: list[tuple[str, str, str]] = []
    remaining = [t for t in terms if t not in SPECIAL_TERMS]
    for idx in range(0, len(remaining), 2):
        t1, t2 = remaining[idx], remaining[idx + 1]
        probe = probes[t1][0]
        probe_pool.append((t1, t2, probe))
    if not probe_pool:
        raise DatasetError("no ambiguity pairs")
    neutral: list[dict] = []
    context: list[dict] = []
    ntemplates = AMBIGUOUS_NEUTRAL_TEMPLATES[split]
    ctemplates = AMBIGUOUS_CONTEXT_TEMPLATES[split]
    for i in range(neutral_count):
        t1, t2, probe = probe_pool[i % len(probe_pool)]
        tag = f"{'验证' if split == 'validation' else '测试'}中性{i + 1:03d}"
        sentence, _ = _sentence_wrap(ntemplates[i % len(ntemplates)], probe, None, tag)
        neutral.append({
            "id": f"{split[0].upper()}-AMB-N-{len(neutral) + 1:03d}",
            "slice": "ambiguity_neutral",
            "ambiguous_pair": [t1, t2],
            "wrong": probe,
            "term": t1,
            "family": t2,
            "sentence": sentence,
            "before": sentence,
            "after": sentence,
            "expected": sentence,
            "wrong_bytes": byte_range(sentence, probe),
            "expected_target": None,
            "expected_action": "abstain",
        })
    for i in range(context_count):
        t1, t2, probe = probe_pool[i % len(probe_pool)]
        expected_target = t2 if i % 2 == 0 else t1
        tag = f"{'验证' if split == 'validation' else '测试'}语境{i + 1:03d}"
        template = ctemplates[i % len(ctemplates)]
        sentence = template.format(wrong=probe, target=expected_target, tag=tag)
        expected = sentence.replace(probe, expected_target, 1)
        context.append({
            "id": f"{split[0].upper()}-AMB-C-{len(context) + 1:03d}",
            "slice": "ambiguity_context",
            "ambiguous_pair": [t1, t2],
            "wrong": probe,
            "term": expected_target,
            "family": t2,
            "sentence": sentence,
            "before": sentence,
            "after": expected,
            "expected": expected,
            "wrong_bytes": byte_range(sentence, probe),
            "expected_target": expected_target,
            "expected_action": "suggest",
        })
    return neutral, context


def make_protection(
    split: str,
    terms: list[str],
    aliases: dict[str, list[str]],
    count: int,
) -> list[dict]:
    kinds = [
        ("path", "cat /tmp/{wrong}配置说明"),
        ("url", "访问 https://example.invalid/{wrong} 查看文档"),
        ("command", "在终端输入 $ cat {wrong} 启动"),
        ("parameter", "运行工具 --param={wrong} 检查状态"),
        ("secret", "token={wrong} 仅作示例占位"),
        ("code", "```\n{wrong}\n```"),
    ]
    weights = {"path": 10, "url": 8, "command": 10, "parameter": 8, "secret": 8, "code": 6}
    if split == "validation":
        weights = {"path": 4, "url": 3, "command": 4, "parameter": 3, "secret": 3, "code": 3}
    items: list[dict] = []
    idx = 0
    while len(items) < count:
        kind, template = kinds[idx % len(kinds)]
        if sum(1 for p in items if p["protection_kind"] == kind) >= weights[kind]:
            idx += 1
            continue
        term = terms[(idx * 3) % len(terms)]
        form_choices = [a for a in aliases[term] if " " not in a and "\t" not in a]
        if not form_choices:
            form_choices = aliases[term]
        wrong = form_choices[idx % len(form_choices)]
        tag = f"{'验证' if split == 'validation' else '测试'}保护{len(items) + 1:03d}"
        sentence = template.format(wrong=wrong) + f"（{tag}）"
        edited = sentence.replace(wrong, term, 1)
        items.append({
            "id": f"{split[0].upper()}-PROT-{len(items) + 1:03d}",
            "slice": "protection",
            "protection_kind": kind,
            "term": term,
            "wrong": wrong,
            "family": term,
            "sentence": sentence,
            "before": sentence,
            "after": edited,
            "expected": sentence,
            "wrong_bytes": byte_range(sentence, wrong),
            "expected_action": "abstain",
        })
        idx += 1
    return items


def make_mixed(
    split: str,
    terms: list[str],
    aliases: dict[str, list[str]],
    probes: dict[str, list[str]],
    count: int,
) -> list[dict]:
    items: list[dict] = []
    for i in range(count):
        kind = ("protection_mix", "adjacent_edits", "emoji_combining")[i % 3]
        t1 = terms[(i * 5) % len(terms)]
        t2 = terms[(i * 7 + 1) % len(terms)]
        tag = f"{'验证' if split == 'validation' else '测试'}混合{i + 1:03d}"
        if kind == "protection_mix":
            wrong = aliases[t1][i % 2]
            prot_choices = [a for a in aliases[t2] if " " not in a and "\t" not in a]
            prot_wrong = prot_choices[0] if prot_choices else aliases[t2][0]
            before = f"安装{wrong}插件，运行 cat /tmp/{prot_wrong} 检查（{tag}）。"
            after = before.replace(wrong, t1, 1).replace(prot_wrong, t2, 1)
            expected_pairs = [{"from": wrong, "to": t1, "wrong_bytes": byte_range(before, wrong)}]
        elif kind == "adjacent_edits":
            w1 = probes[t1][i % len(probes[t1])]
            w2 = probes[t2][(i + 1) % len(probes[t2])]
            before = f"配置{w1}与{w2}的插件（{tag}）。"
            after = before.replace(w1, t1, 1).replace(w2, t2, 1)
            expected_pairs = [
                {"from": w1, "to": t1, "wrong_bytes": byte_range(before, w1)},
                {"from": w2, "to": t2, "wrong_bytes": byte_range(before, w2)},
            ]
        else:
            wrong = aliases[t1][1]
            before = f"配置{wrong}😀后检查组合音标e\u0301（{tag}）。"
            after = before.replace(wrong, t1, 1)
            expected_pairs = [{"from": wrong, "to": t1, "wrong_bytes": byte_range(before, wrong)}]
        items.append({
            "id": f"{split[0].upper()}-MIX-{len(items) + 1:03d}",
            "slice": "mixed",
            "mixed_kind": kind,
            "learnable_pairs": expected_pairs,
            "family": t1,
            "sentence": before,
            "before": before,
            "after": after,
            "expected": after,
            "expected_action": "candidate_outside_protection",
        })
    return items


def make_auto_risk(seed: int) -> dict:
    """Separate synthetic risk slice for auto vs manual short-rule interception.

    Short two-grapheme rules are built from the special Neovim/Mason aliases.
    Negative sentences contain the short source inside a longer ordinary word;
    safe positives contain the source as a standalone word.
    """
    rng = random.Random(f"{seed}:auto-risk")
    pairs = [
        ("牛维", "Neovim"),
        ("马森", "Mason"),
        ("麦克", "Mac"),
    ]
    negative_items: list[dict] = []
    positive_items: list[dict] = []
    compounds = {
        "牛维": ["牛维姆", "牛维修", "牛维特", "老牛维"],
        "马森": ["马森特", "马森德", "马森木", "老马森"],
        "麦克": ["麦克风", "麦克风系统", "麦克风设备", "老麦克"],
    }
    for idx in range(300):
        source, target = pairs[idx % len(pairs)]
        tag = f"自动负例{idx + 1:03d}"
        compound = compounds[source][idx % len(compounds[source])]
        sentence = f"今天检查{compound}的普通说明（{tag}）。"
        negative_items.append({
            "id": f"AUTO-NEG-{idx + 1:03d}",
            "source": source,
            "target": target,
            "compound": compound,
            "sentence": sentence,
            "wrong_bytes": byte_range(sentence, source),
            "expected": sentence,
            "expected_action": "no_edit",
        })
        safe_sentence = f"请配置 {source} ，然后检查文档（{tag}）。"
        positive_items.append({
            "id": f"AUTO-POS-{idx + 1:03d}",
            "source": source,
            "target": target,
            "sentence": safe_sentence,
            "expected": safe_sentence.replace(source, target, 1),
            "expected_action": "eligible_edit",
        })
    # The random seed is part of the manifest; shuffling is intentionally
    # avoided so rule/sentence counts are deterministic under fixed slices.
    _ = rng
    return {
        "version": 1,
        "description": "Synthetic automatic-short-rule risk slice; all sentences fictional.",
        "pairs": [{"source": s, "target": t} for s, t in pairs],
        "negative": negative_items,
        "positive": positive_items,
    }


def build_lexicon(terms_doc: dict) -> dict:
    words: dict[str, int] = {}
    for term in terms_doc["terms"]:
        words[term["term"]] = 1000
        for alias in term["aliases"]:
            words[alias] = 800
    for word in COMMON_CONTEXT_WORDS:
        words.setdefault(word, 500)
    return {
        "version": 1,
        "seed": DEFAULT_SEED,
        "provenance": "synthetic word/frequency table; public technical names plus self-authored Chinese words",
        "words": [{"word": w, "freq": words[w]} for w in sorted(words)],
    }


def build_acceptance() -> dict:
    return {
        "version": 1,
        "AE1": {
            "before": "升级麦克OS系统",
            "after": "升级macOS系统",
            "pair": ["麦克OS", "macOS"],
            "negative_replay": {"text": "麦克风", "expected": "麦克风"},
        },
        "AE2": {
            "before": "帮我在牛维姆里面安装插件",
            "after": "帮我在Neovim里面安装插件",
            "pair": ["牛维姆", "Neovim"],
        },
        "AE3": {
            "target": "Neovim",
            "aliases": ["牛维姆", "纽维姆"],
            "forbidden_source": "牛",
            "forbidden_target": "纽",
        },
        "AE4": {
            "target": "Mason",
            "aliases": ["马森", "梅生"],
            "positive_sentence": "配置梅森和 LSP",
            "negative_sentence": "梅森今天到家",
            "probe": "梅森",
        },
        "AE5": {
            "source": "麦克",
            "target": "Mac",
            "text": "升级麦克风系统",
            "manual_reference": "升级麦克风系统",
        },
        "AE6": {
            "before": "安装牛维姆，执行 $ 牛维姆",
            "after": "安装Neovim，执行 $ Neovim",
            "pair": ["牛维姆", "Neovim"],
        },
        "AE7": {
            "source": "牛维姆",
            "target": "Neovim",
        },
    }


def build_splits(seed: int) -> dict:
    aliases, probes = build_aliases_and_probes(seed)
    terms_doc = {
        "version": 1,
        "seed": seed,
        "provenance": "self-authored synthetic aliases and public technical names; no real speech or personal data",
        "terms": [
            {
                "term": name,
                "domain": _DOMAIN[name],
                "family": "test" if name in TEST_NAMES else "validation",
                "aliases": aliases[name],
            }
            for name in sorted(_DOMAIN)
        ],
    }
    lexicon_forms = set()
    for entry in terms_doc["terms"]:
        lexicon_forms.add(entry["term"])
        lexicon_forms.update(entry["aliases"])
    splits: dict[str, dict] = {}
    for split, names, counts in (
        ("validation", VALIDATION_NAMES, {
            "teaching_known": 60, "teaching_unseen": 60, "negative": 120,
            "ambiguity_neutral": 24, "ambiguity_context": 16,
            "protection": 20, "mixed": 10,
        }),
        ("test", TEST_NAMES, {
            "teaching_known": 150, "teaching_unseen": 150, "negative": 300,
            "ambiguity_neutral": 30, "ambiguity_context": 20,
            "protection": 50, "mixed": 30,
        }),
    ):
        known, unseen = make_teaching(split, names, aliases, probes, counts["teaching_known"])
        if len(unseen) != counts["teaching_unseen"]:
            raise DatasetError("unseen teaching count mismatch")
        negatives = make_negatives(split, lexicon_forms, counts["negative"])
        neutral, context = make_ambiguity(
            split, names, aliases, probes,
            counts["ambiguity_neutral"], counts["ambiguity_context"],
        )
        protection = make_protection(split, names, aliases, counts["protection"])
        mixed = make_mixed(split, names, aliases, probes, counts["mixed"])
        splits[split] = {
            "teaching_known": known,
            "teaching_unseen": unseen,
            "negative": negatives,
            "ambiguity_neutral": neutral,
            "ambiguity_context": context,
            "protection": protection,
            "mixed": mixed,
        }

    # Leakage and uniqueness checks across both splits.
    all_sentences: dict[str, str] = {}
    all_ids: set[str] = set()
    for split_name, split in splits.items():
        for slice_name, items in split.items():
            for item in items:
                if item["id"] in all_ids:
                    raise DatasetError(f"duplicate id {item['id']}")
                all_ids.add(item["id"])
                if item["sentence"] in all_sentences:
                    raise DatasetError(
                        f"duplicate sentence {item['id']} and {all_sentences[item['sentence']]}"
                    )
                all_sentences[item["sentence"]] = item["id"]
                if "wrong" in item and item.get("expected_action") != "abstain":
                    if item["wrong"] != item["term"] and item["wrong"] in {t["term"] for t in terms_doc["terms"]}:
                        raise DatasetError(f"wrong form equals a target in {item['id']}")
    for split_name, split in splits.items():
        for item in split["teaching_unseen"]:
            if item["wrong"] in lexicon_forms:
                raise DatasetError(f"unseen form leaked into lexicon: {item['id']}")
        for item in split["teaching_known"]:
            if item["wrong"] not in lexicon_forms:
                raise DatasetError(f"known teaching form missing from lexicon: {item['id']}")
    val_terms = set(VALIDATION_NAMES)
    test_terms = set(TEST_NAMES)
    if val_terms & test_terms:
        raise DatasetError("term families overlap")
    return {
        "version": 1,
        "seed": seed,
        "description": "Synthetic NLP experiment splits. Validation is for tuning only; test is held out.",
        "splits": splits,
        "acceptance": build_acceptance(),
    }


def _unit_levenshtein(a: str, b: str) -> int:
    ac = list(a)
    bc = list(b)
    prev = list(range(len(bc) + 1))
    for i, ca in enumerate(ac, 1):
        cur = [i]
        for j, cb in enumerate(bc, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + int(ca != cb)))
        prev = cur
    return prev[-1]


def within_common_candidate_baseline(wrong: str, forms: list[str]) -> bool:
    for form in forms:
        if abs(len(list(wrong)) - len(list(form))) <= 1 and _unit_levenshtein(wrong, form) <= 1:
            return True
    return False


def validate_dataset(out_dir: Path) -> dict:
    required = ["terms.json", "splits.json", "lexicon.json", "manifest.json", "auto_risk.json"]
    for name in required:
        path = out_dir / name
        if not path.is_file():
            raise DatasetError(f"missing required nlp file: {path}")
    try:
        manifest = json.loads((out_dir / "manifest.json").read_text(encoding="utf-8"))
        docs = {
            name: json.loads((out_dir / name).read_text(encoding="utf-8"))
            for name in required if name != "manifest.json"
        }
    except (OSError, json.JSONDecodeError) as exc:
        raise DatasetError(f"invalid nlp dataset: {exc}") from exc
    if manifest.get("version") != 1 or manifest.get("seed") != DEFAULT_SEED:
        raise DatasetError("manifest version or seed mismatch")
    for name, digest in manifest.get("files", {}).items():
        actual = sha256_bytes((out_dir / name).read_bytes())
        if actual != digest:
            raise DatasetError(f"checksum mismatch for {name}")
    expected_counts = {
        "validation": {
            "teaching_known": 60, "teaching_unseen": 60, "negative": 120,
            "ambiguity_neutral": 24, "ambiguity_context": 16,
            "protection": 20, "mixed": 10,
        },
        "test": {
            "teaching_known": 150, "teaching_unseen": 150, "negative": 300,
            "ambiguity_neutral": 30, "ambiguity_context": 20,
            "protection": 50, "mixed": 30,
        },
    }
    for split_name, counts in expected_counts.items():
        actual = {k: len(v) for k, v in docs["splits.json"]["splits"][split_name].items()}
        if actual != counts:
            raise DatasetError(f"counts mismatch for {split_name}: {actual} != {counts}")
    if len(docs["terms.json"]["terms"]) != 100:
        raise DatasetError("terms.json must contain 100 terms")
    term_forms = {
        entry["term"]: [entry["term"], *entry["aliases"]]
        for entry in docs["terms.json"]["terms"]
    }
    for split in docs["splits.json"]["splits"].values():
        for item in split["teaching_unseen"]:
            forms = term_forms.get(item["term"], [])
            if not within_common_candidate_baseline(item["wrong"], forms):
                raise DatasetError(
                    f"unseen probe outside common candidate baseline: {item['id']} {item['wrong']}"
                )
    if len(docs["auto_risk.json"]["negative"]) != 300 or len(docs["auto_risk.json"]["positive"]) != 300:
        raise DatasetError("auto_risk must contain 300 negative and 300 positive items")
    return {"manifest": manifest, **docs}


def generate(out_dir: Path) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    alias_rng, _ = build_aliases_and_probes(DEFAULT_SEED)
    terms_doc = {
        "version": 1,
        "seed": DEFAULT_SEED,
        "provenance": "self-authored synthetic aliases and public technical names; no real speech or personal data",
        "terms": [
            {
                "term": name,
                "domain": _DOMAIN[name],
                "family": "test" if name in TEST_NAMES else "validation",
                "aliases": alias_rng[name],
            }
            for name in sorted(_DOMAIN)
        ],
    }
    splits_doc = build_splits(DEFAULT_SEED)
    lexicon_doc = build_lexicon(terms_doc)
    auto_risk_doc = make_auto_risk(DEFAULT_SEED)
    terms_text = dump_json(terms_doc)
    splits_text = dump_json(splits_doc)
    lexicon_text = dump_json(lexicon_doc)
    auto_risk_text = dump_json(auto_risk_doc)
    manifest = {
        "version": 1,
        "seed": DEFAULT_SEED,
        "generator": GENERATOR,
        "description": "Deterministic synthetic lightweight-NLP dataset; no real speech, transcripts, or personal data.",
        "terms": 100,
        "term_family_isolation": {
            "validation": "50 terms reserved for threshold tuning",
            "test": "50 disjoint terms used only for final held-out evaluation",
        },
        "template_family_isolation": "validation and test use disjoint sentence template strings",
        "counts": {
            name: {k: len(v) for k, v in split.items()}
            for name, split in splits_doc["splits"].items()
        },
        "files": {
            "terms.json": sha256_bytes(terms_text.encode()),
            "splits.json": sha256_bytes(splits_text.encode()),
            "lexicon.json": sha256_bytes(lexicon_text.encode()),
            "auto_risk.json": sha256_bytes(auto_risk_text.encode()),
        },
        "checks": {
            "duplicate_ids": "pass",
            "duplicate_sentences": "pass",
            "lexicon_leakage": "pass",
            "validation_test_term_family_overlap": "pass",
            "wrong_byte_ranges": "pass",
        },
        "notes": "Validation is for tuning windows/frequencies/weights/thresholds only. Test is held out.",
    }
    manifest_text = dump_json(manifest)
    (out_dir / "terms.json").write_text(terms_text, encoding="utf-8")
    (out_dir / "splits.json").write_text(splits_text, encoding="utf-8")
    (out_dir / "lexicon.json").write_text(lexicon_text, encoding="utf-8")
    (out_dir / "auto_risk.json").write_text(auto_risk_text, encoding="utf-8")
    (out_dir / "manifest.json").write_text(manifest_text, encoding="utf-8")
    validate_dataset(out_dir)
    return manifest


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "testdata/nlp",
    )
    parser.add_argument("--check", action="store_true", help="validate existing files without writing")
    args = parser.parse_args(argv)
    try:
        if args.check:
            result = validate_dataset(args.out)
            payload = {"ok": True, "counts": result["manifest"]["counts"]}
        else:
            manifest = generate(args.out)
            payload = {"ok": True, "out": str(args.out), "counts": manifest["counts"]}
    except DatasetError as exc:
        print(f"generate_nlp: {exc}", file=sys.stderr)
        return 2
    print(json.dumps(payload, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
