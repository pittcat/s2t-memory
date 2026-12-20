#!/usr/bin/env python3
"""Generate deterministic synthetic mock data for s2t-memory evaluation.

All terms, aliases, sentences, IDs, and timestamps are fictional/self-authored
or public technical names. No real speech transcripts or personal data are
ever created here. Output is byte-for-byte deterministic for a given seed.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
import sys
from pathlib import Path

DEFAULT_SEED = 20261220
SENTENCE_TIME = "2026-12-20T02:00:00Z"

# 100 hand-checked public technical terms grouped by domain.
TERMS: list[tuple[str, str]] = [
    ("Neovim", "editor"), ("Vim", "editor"), ("Emacs", "editor"),
    ("VS Code", "editor"), ("Sublime Text", "editor"), ("Cursor", "editor"),
    ("Obsidian", "notes"), ("Notion", "notes"), ("Jira", "notes"),
    ("Confluence", "notes"), ("Slack", "chat"), ("Discord", "chat"),
    ("GitHub", "vcs"), ("GitLab", "vcs"), ("Git", "vcs"),
    ("Docker", "infra"), ("Kubernetes", "infra"), ("Podman", "infra"),
    ("Terraform", "infra"), ("Ansible", "infra"), ("Jenkins", "infra"),
    ("Linux", "os"), ("macOS", "os"), ("Windows", "os"),
    ("Ubuntu", "os"), ("Debian", "os"), ("Fedora", "os"),
    ("Arch Linux", "os"), ("Bash", "shell"), ("Zsh", "shell"),
    ("PowerShell", "shell"), ("Python", "language"), ("Rust", "language"),
    ("Go", "language"), ("Java", "language"), ("JavaScript", "language"),
    ("TypeScript", "language"), ("Kotlin", "language"), ("Swift", "language"),
    ("Ruby", "language"), ("PHP", "language"), ("Elixir", "language"),
    ("Erlang", "language"), ("Haskell", "language"), ("Scala", "language"),
    ("C++", "language"), ("C#", "language"), (".NET", "runtime"),
    ("Node.js", "runtime"), ("Deno", "runtime"), ("Bun", "runtime"),
    ("React", "web"), ("Vue", "web"), ("Angular", "web"),
    ("Svelte", "web"), ("Next.js", "web"), ("Vite", "web"),
    ("Webpack", "web"), ("Tailwind", "web"), ("PostgreSQL", "database"),
    ("MySQL", "database"), ("SQLite", "database"), ("Redis", "database"),
    ("MongoDB", "database"), ("Kafka", "messaging"), ("RabbitMQ", "messaging"),
    ("Elasticsearch", "search"), ("ClickHouse", "database"), ("DuckDB", "database"),
    ("AWS", "cloud"), ("Azure", "cloud"), ("Google Cloud", "cloud"),
    ("Cloudflare", "cloud"), ("Vercel", "cloud"), ("Netlify", "cloud"),
    ("Nginx", "server"), ("Apache", "server"), ("Prometheus", "observability"),
    ("Grafana", "observability"), ("Datadog", "observability"), ("Sentry", "observability"),
    ("Postman", "api"), ("Figma", "design"), ("Blender", "graphics"),
    ("Unity", "engine"), ("Unreal Engine", "engine"), ("Godot", "engine"),
    ("FFmpeg", "media"), ("OBS Studio", "media"), ("PyTorch", "ml"),
    ("TensorFlow", "ml"), ("Jupyter", "ml"), ("Pandas", "ml"),
    ("OpenAI", "ai"), ("ChatGPT", "ai"),
    ("GPT", "ai"), ("Anthropic", "ai"), ("Claude", "ai"),
    ("Gemini", "ai"), ("Copilot", "ai"),
]

# Conservative syllable groups whose characters are accepted by the core
# pinyin table. Used only to create repeatable synthetic aliases/homophones.
SYLLABLE_GROUPS: list[tuple[str, list[str]]] = [
    ("a", ["阿"]),
    ("ai", ["爱", "艾", "挨", "哀", "哎"]),
    ("an", ["安", "按", "案", "暗"]),
    ("ao", ["奥", "澳", "傲"]),
    ("ba", ["巴", "八", "把"]),
    ("bei", ["贝", "北", "被"]),
    ("bi", ["比", "必", "笔", "毕"]),
    ("bo", ["博", "波", "播"]),
    ("bu", ["布", "部", "步"]),
    ("ci", ["次", "此", "词"]),
    ("da", ["大", "打", "达"]),
    ("de", ["德"]),
    ("di", ["第", "低", "底", "弟"]),
    ("du", ["杜", "读", "独"]),
    ("fa", ["法", "发", "罚"]),
    ("fei", ["非", "飞", "费"]),
    ("fu", ["夫", "付", "服", "福"]),
    ("ge", ["格", "个", "各", "歌"]),
    ("ji", ["基", "机", "级", "记"]),
    ("ke", ["科", "可", "克", "刻"]),
    ("li", ["利", "里", "力", "立"]),
    ("lu", ["卢", "路", "陆", "录"]),
    ("ma", ["马", "吗", "妈", "码"]),
    ("mei", ["梅", "美", "每", "妹"]),
    ("mi", ["米", "密", "迷"]),
    ("mo", ["莫", "末", "默", "魔"]),
    ("mu", ["姆", "母", "目", "木"]),
    ("na", ["纳", "那", "拿"]),
    ("ni", ["尼", "你", "泥"]),
    ("nuo", ["诺", "挪"]),
    ("pa", ["帕", "怕"]),
    ("pi", ["皮", "批", "匹"]),
    ("pu", ["普", "铺"]),
    ("re", ["热", "惹"]),
    ("ri", ["日"]),
    ("ru", ["如", "入", "乳"]),
    ("ruo", ["若", "弱"]),
    ("sa", ["萨", "洒"]),
    ("si", ["四", "死", "思"]),
    ("su", ["苏", "速", "素"]),
    ("ta", ["塔", "他", "她"]),
    ("te", ["特"]),
    ("ti", ["体", "题", "替"]),
    ("tu", ["图", "土", "突"]),
    ("wei", ["维", "威", "微", "围"]),
    ("wo", ["沃", "我", "握"]),
    ("wu", ["乌", "无", "五", "物"]),
    ("ya", ["亚", "压", "牙"]),
    ("yi", ["伊", "一", "以", "义"]),
    ("xi", ["西"]),
    ("you", ["尤"]),
    ("yue", ["约"]),
    ("ze", ["泽", "则", "责"]),
    ("zu", ["祖", "组", "足"]),
]
# Remove accidental polyphone-safe filtering: keep only characters the core
# table does not mark polyphonic/unknown.
SYLLABLE_GROUPS = [(syl, chars) for syl, chars in SYLLABLE_GROUPS if all(c not in "中为看听说的地得了着行重长乐数种传还差弹调觉角校降强藏曾称乘处畜度恶分缝供冠观吧薄剥便参单都干更给和会几假间将教结解禁据卡空量了吗没模难宁片便宜奇曲塞散色少省盛识数宿说似缩提调通吐瓦为系相削血要要与载脏正只转作" for c in chars)]


class DatasetError(RuntimeError):
    pass


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def dump_json(data: object) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n"



FORBIDDEN_ALIAS_CHARS = set("不没别勿未非无莫")


def safe_group_chars(chars: list[str]) -> list[str]:
    safe = [c for c in chars if c not in FORBIDDEN_ALIAS_CHARS]
    return safe if safe else list(chars)


def make_aliases(rng: random.Random, term: str, count: int = 2) -> list[str]:
    aliases: list[str] = []
    # Use a stable term-derived seed so terms.json itself is deterministic even
    # if generation order changes.
    local = random.Random(f"{DEFAULT_SEED}:{term}")
    lengths = [3, 2, 4, 3]
    for idx in range(count):
        for attempt in range(200):
            length = lengths[(idx + attempt) % len(lengths)]
            picks = [local.choice(SYLLABLE_GROUPS) for _ in range(length)]
            alias = "".join(local.choice(safe_group_chars(chars)) for _, chars in picks)
            if alias not in aliases and len(alias) >= 2:
                aliases.append(alias)
                break
        else:
            raise DatasetError(f"cannot generate unique alias for {term}")
    return aliases


def homophone_variant(local: random.Random, alias: str) -> str:
    chars = list(alias)
    positions = list(range(len(chars)))
    local.shuffle(positions)
    for pos in positions:
        original = chars[pos]
        groups = [g for g in SYLLABLE_GROUPS if original in g[1]]
        if not groups:
            continue
        alternatives = [c for c in safe_group_chars(groups[0][1]) if c != original]
        if alternatives:
            chars[pos] = local.choice(alternatives)
            variant = "".join(chars)
            if variant != alias:
                return variant
    return alias[::-1]


def latin_variant(term: str, mode: int) -> str:
    compact = term.replace(" ", "")
    letters = list(compact)
    choice = mode % 6
    if len(letters) >= 4 and choice == 0:
        letters[1], letters[2] = letters[2], letters[1]
        return "".join(letters)
    if len(letters) >= 4 and choice == 1:
        return compact[:-1]
    if len(letters) >= 4 and choice == 2:
        return compact + compact[-1]
    if len(letters) >= 2 and choice == 3:
        letters[0], letters[1] = letters[1], letters[0]
        return "".join(letters)
    if choice == 4:
        return compact.lower() if compact.lower() != compact else compact + "x"
    return compact + "x" * ((mode % 3) + 1)


def context_for(domain: str) -> str:
    contexts = {
        "editor": "写代码和改配置时", "notes": "整理项目记录时", "chat": "团队沟通时",
        "vcs": "提交和合并代码时", "infra": "部署服务时", "os": "配置工作站时",
        "shell": "终端里执行脚本时", "language": "实现功能和调试时",
        "runtime": "启动本地服务时", "web": "开发页面时", "database": "查询和备份数据时",
        "messaging": "处理消息队列时", "search": "排查日志时", "cloud": "发布线上环境时",
        "server": "配置反向代理时", "observability": "查看监控指标时", "api": "调试接口时",
        "design": "画界面原型时", "graphics": "制作三维素材时", "engine": "做游戏原型时",
        "media": "处理音视频时", "ml": "训练模型时", "ai": "写提示词和调用模型时",
    }
    return contexts.get(domain, "日常工作中")


def build_terms() -> dict:
    if len(TERMS) != 100:
        raise DatasetError(f"expected 100 terms, got {len(TERMS)}")
    terms = []
    seen: set[str] = set()
    for term, domain in TERMS:
        if term in seen:
            raise DatasetError(f"duplicate term {term}")
        seen.add(term)
        aliases = make_aliases(random.Random(DEFAULT_SEED), term, 2)
        terms.append({
            "term": term,
            "domain": domain,
            "aliases": aliases,
            "context": context_for(domain),
        })
    return {
        "version": 1,
        "seed": DEFAULT_SEED,
        "provenance": "self-authored synthetic aliases and public technical names; no real speech data",
        "terms": terms,
    }


def all_lexicon_forms(terms_doc: dict) -> set[str]:
    out: set[str] = set()
    for t in terms_doc["terms"]:
        out.add(t["term"])
        out.update(t["aliases"])
    return out


def build_splits(terms_doc: dict) -> dict:
    terms = terms_doc["terms"]
    lexicon_forms = all_lexicon_forms(terms_doc)
    used_ids: set[str] = set()
    used_sentences: set[str] = set()
    unseen_seen: set[str] = set()

    def next_id(prefix: str, index: int) -> str:
        return f"{prefix}-{index:03d}"

    def sentence_with(wrong: str, ctx: str, ordinal: int) -> tuple[str, str]:
        templates = [
            f"{ctx}，请检查{wrong}是否可用（第{ordinal + 1}项）。",
            f"我在{ctx}时打开了{wrong}（第{ordinal + 1}项）。",
            f"请把{wrong}加入{ctx}的清单（第{ordinal + 1}项）。",
            f"关于{wrong}，{ctx}需要先测试（第{ordinal + 1}项）。",
        ]
        return templates[ordinal % len(templates)], templates[ordinal % len(templates)].replace(wrong, "{TARGET}")

    def register(prefix: str, item: dict) -> dict:
        item_id = item["id"]
        if item_id in used_ids:
            raise DatasetError(f"duplicate item id {item_id}")
        used_ids.add(item_id)
        if item["sentence"] in used_sentences:
            raise DatasetError(f"duplicate sentence in {item_id}")
        used_sentences.add(item["sentence"])
        return item

    def make_splits(counts: dict[str, int], prefix: str, dataset_salt: int) -> dict:
        slices: dict[str, list] = {k: [] for k in counts}
        # Positives: known + unseen.
        for kind in ("positive_known", "positive_unseen"):
            n = counts[kind]
            for i in range(n):
                t = terms[(i * 7 + dataset_salt) % len(terms)]
                alias = t["aliases"][i % len(t["aliases"])]
                if kind == "positive_known":
                    wrong = alias
                    form_kind = "known_alias"
                else:
                    local = random.Random(f"{DEFAULT_SEED}:{prefix}:{kind}:{i}:{t['term']}")
                    if i % 2 == 0:
                        wrong = homophone_variant(local, alias)
                        form_kind = "unseen_homophone"
                    else:
                        base = latin_variant(t["term"], i + dataset_salt)
                        wrong = base
                        form_kind = "unseen_latin_variant"
                    # Leakage guard: unseen forms must not collide with lexicon side.
                    attempts = 0
                    while wrong in lexicon_forms or wrong in unseen_seen:
                        attempts += 1
                        if attempts > 40:
                            raise DatasetError(f"cannot create unseen form for {t['term']}")
                        if i % 2 == 0:
                            wrong = homophone_variant(random.Random(f"{DEFAULT_SEED}:{prefix}:{kind}:{i}:{attempts}"), alias)
                        else:
                            wrong = latin_variant(t["term"], i + dataset_salt + attempts)
                    unseen_seen.add(wrong)
                ctx = t["context"]
                sentence, _ = sentence_with(wrong, ctx, i + dataset_salt * 1000)
                expected = sentence.replace(wrong, t["term"])
                if kind == "positive_unseen" and wrong in lexicon_forms:
                    raise DatasetError("unseen form leaked into lexicon")
                slices[kind].append(register(f"{prefix}-{kind}", {
                    "id": next_id(f"{prefix}-{kind}", i + 1),
                    "slice": kind,
                    "term": t["term"],
                    "wrong": wrong,
                    "sentence": sentence,
                    "expected": expected,
                    "context": ctx,
                    "form_kind": form_kind,
                    "expected_action": "suggest",
                }))
        # Negatives: ordinary homophones/confusables/hard negatives/unrelated.
        neg_templates = {
            "chinese_homophone": [
                "这件事需要先确认权利和义务。",
                "公司公式写错了一行需要检查。",
                "部署部属的流程还要再看。",
                "他的反应反映了真实想法。",
                "牛奶和牛排都放在冰箱里。",
                "会议记录要登记时间和地点。",
            ],
            "english_confusable": [
                "A cloud passed over the quiet mountain.",
                "Let's go to the park after lunch.",
                "The old bridge had a little rust on it.",
                "She made a quick swift turn on the road.",
                "The village react ed quickly to the storm.",
                "Please keep the view from the window clear.",
            ],
            "hard_negative": [
                "The local tool scanned the draft folder safely.",
                "请检查这份文档的标题和日期。",
                "The team compared two ordinary notebooks.",
                "请把会议纪要发给所有参与者。",
            ],
            "unrelated": [
                "今天天气不错，适合散步。",
                "请记得在周五前提交报销单。",
                "The library will close early on Sunday.",
                "The visitor asked for a paper map.",
            ],
        }
        neg_categories = ["chinese_homophone", "english_confusable", "hard_negative", "unrelated"]
        n_neg = counts["negative"]
        for i in range(n_neg):
            kind = neg_categories[i % len(neg_categories)]
            pool = neg_templates[kind]
            base = pool[(i + dataset_salt) % len(pool)]
            # Make every sentence unique with a neutral suffix ordinal.
            sentence = f"{base[:-1]}（{prefix}样例{i + 1}）。" if base.endswith("。") else f"{base} ({prefix} sample {i + 1})"
            for form in lexicon_forms:
                if form and form in sentence:
                    raise DatasetError(f"negative contains lexicon form {form}")
            slices["negative"].append(register(f"{prefix}-negative", {
                "id": next_id(f"{prefix}-negative", i + 1),
                "slice": "negative",
                "negative_kind": kind,
                "sentence": sentence,
                "expected": sentence,
                "expected_action": "abstain",
            }))
        # Ambiguity: 10 pairs x (neutral/context) counts.
        ambiguous_pairs = [
            ("Claude", "Google Cloud", "claude", "模型", "提示词"),
            ("Go", "Google Cloud", "go", "语言", "并发"),
            ("Rust", "React", "rust", "语言", "Cargo"),
            ("Vue", "View", "vue", "前端", "组件"),
            ("Java", "JavaScript", "java", "虚拟机", "字节码"),
            ("Python", "PyTorch", "python", "脚本", "解释器"),
            ("Node.js", "Deno", "node.js", "运行时", "npm"),
            ("Docker", "DuckDB", "docker", "容器", "镜像"),
            ("Swift", "Svelte", "swift", "苹果", "移动端"),
            ("Git", "GitHub", "git", "提交", "仓库"),
        ]
        amb_n = counts["ambiguity"]
        neutral_total = amb_n * 3 // 5
        context_total = amb_n - neutral_total
        for i in range(amb_n):
            left, right, wrong, kw1, kw2 = ambiguous_pairs[i % len(ambiguous_pairs)]
            is_context = i >= neutral_total
            # Context always disambiguates toward the left term; the right term
            # is the contrast label in the pair, not an alternate target row.
            target = left
            if is_context:
                sentence = f"我在{prefix}第{i + 1}次讨论{kw1}时看到{wrong}这个写法。"
                expected_action = "suggest"
                expected_target = target
            else:
                sentence = f"今天{prefix}第{i + 1}次看到{wrong}这个写法，暂时无法判断含义。"
                expected_action = "abstain"
                expected_target = None
            # Unseen/ambiguity forms must stay outside the lexicon side.
            if wrong in lexicon_forms:
                wrong = wrong.lower() if wrong.lower() not in lexicon_forms else f"x{wrong}"
                sentence = sentence.replace(ambiguous_pairs[i % len(ambiguous_pairs)][2], wrong)
            item = {
                "id": next_id(f"{prefix}-ambiguity", i + 1),
                "slice": "ambiguity",
                "ambiguous_pair": [left, right],
                "wrong": wrong,
                "sentence": sentence,
                "expected": sentence,
                "context_keywords": [kw1, kw2],
                "expected_action": expected_action,
            }
            if expected_target is not None:
                item["expected_target"] = expected_target
            slices["ambiguity"].append(register(f"{prefix}-ambiguity", item))
        # Protection: path/url/command/parameter/secret/code.
        prot_kinds = [
            ("path", "cat /tmp/{wrong}配置说明"),
            ("url", "访问 https://example.invalid/{wrong} 查看文档"),
            ("command", "在终端输入 $ cat {wrong} 启动"),
            ("parameter", "运行工具 --{wrong}=on 检查状态"),
            ("secret", "token={wrong} 仅作示例占位"),
            ("code", "```\n{wrong}\n```"),
        ]
        prot_weights = {"path": 10, "url": 8, "command": 10, "parameter": 8, "secret": 8, "code": 6}
        n_prot = counts["protection"]
        prot_items = []
        idx = 0
        while len(prot_items) < n_prot:
            kind, template = prot_kinds[idx % len(prot_kinds)]
            if sum(1 for p in prot_items if p["protection_kind"] == kind) >= prot_weights[kind]:
                idx += 1
                continue
            t = terms[(idx * 5 + dataset_salt) % len(terms)]
            wrong = t["aliases"][idx % len(t["aliases"])]
            # Keep literal command lines that do not contain Chinese immediately
            # inside the protected token.
            token = wrong
            sentence = template.format(wrong=token) + f"（{prefix}-{len(prot_items) + 1}）"
            prot_items.append(register(f"{prefix}-protection", {
                "id": next_id(f"{prefix}-protection", len(prot_items) + 1),
                "slice": "protection",
                "protection_kind": kind,
                "term": t["term"],
                "wrong": wrong,
                "sentence": sentence,
                "expected": sentence,
                "expected_action": "abstain",
            }))
            idx += 1
        slices["protection"] = prot_items
        return slices

    validation = make_splits({
        "positive_known": 60, "positive_unseen": 60, "negative": 120,
        "ambiguity": 40, "protection": 20,
    }, "VAL", 0)
    test = make_splits({
        "positive_known": 150, "positive_unseen": 150, "negative": 300,
        "ambiguity": 50, "protection": 50,
    }, "TEST", 1)

    # Cross-split leakage checks.
    val_texts = {item["sentence"] for s in validation.values() for item in s}
    test_texts = {item["sentence"] for s in test.values() for item in s}
    if val_texts & test_texts:
        raise DatasetError("validation and test sentences overlap")
    val_unseen = {item["wrong"] for item in validation["positive_unseen"]}
    test_unseen = {item["wrong"] for item in test["positive_unseen"]}
    if val_unseen & test_unseen:
        raise DatasetError("validation and test unseen forms overlap")
    for split_name, split in (("validation", validation), ("test", test)):
        for kind in ("positive_unseen",):
            for item in split[kind]:
                if item["wrong"] in lexicon_forms:
                    raise DatasetError(f"{split_name} unseen form leaked into lexicon: {item['id']}")
                if item["wrong"] in {t["term"] for t in terms}:
                    raise DatasetError(f"{split_name} unseen form equals target: {item['id']}")

    counts = {
        name: {k: len(v) for k, v in split.items()}
        for name, split in (("validation", validation), ("test", test))
    }
    return {
        "version": 1,
        "seed": DEFAULT_SEED,
        "description": "Synthetic mock splits; all sentences and forms are fictional. Validation is for threshold tuning only; test is held out.",
        "splits": {"validation": validation, "test": test},
        "counts": counts,
        "lexicon_forms_sha256": sha256_bytes(dump_json(sorted(lexicon_forms)).encode()),
    }


def validate_dataset(out_dir: Path) -> dict:
    terms_path = out_dir / "terms.json"
    splits_path = out_dir / "splits.json"
    manifest_path = out_dir / "manifest.json"
    for path in (terms_path, splits_path, manifest_path):
        if not path.is_file():
            raise DatasetError(f"missing required mock file: {path}")
    try:
        terms_bytes = terms_path.read_bytes()
        splits_bytes = splits_path.read_bytes()
        terms_doc = json.loads(terms_bytes)
        splits_doc = json.loads(splits_bytes)
        manifest = json.loads(manifest_path.read_bytes())
    except (OSError, json.JSONDecodeError) as exc:
        raise DatasetError(f"invalid mock dataset: {exc}") from exc
    if manifest.get("version") != 1 or manifest.get("seed") != DEFAULT_SEED:
        raise DatasetError("manifest version or seed mismatch")
    files = manifest.get("files", {})
    if files.get("terms.json") != sha256_bytes(terms_bytes):
        raise DatasetError("checksum mismatch for terms.json")
    if files.get("splits.json") != sha256_bytes(splits_bytes):
        raise DatasetError("checksum mismatch for splits.json")
    if len(terms_doc.get("terms", [])) != 100:
        raise DatasetError("terms.json must contain 100 terms")
    for split_name, expected in {
        "validation": {"positive_known": 60, "positive_unseen": 60, "negative": 120, "ambiguity": 40, "protection": 20},
        "test": {"positive_known": 150, "positive_unseen": 150, "negative": 300, "ambiguity": 50, "protection": 50},
    }.items():
        actual = {k: len(v) for k, v in splits_doc["splits"][split_name].items()}
        if actual != expected:
            raise DatasetError(f"counts mismatch for {split_name}: {actual} != {expected}")
    return {"manifest": manifest, "terms": terms_doc, "splits": splits_doc}


def generate(out_dir: Path) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    terms_doc = build_terms()
    splits_doc = build_splits(terms_doc)
    terms_text = dump_json(terms_doc)
    splits_text = dump_json(splits_doc)
    manifest = {
        "version": 1,
        "seed": DEFAULT_SEED,
        "generator": "scripts/generate_mock.py",
        "description": "Deterministic synthetic mock dataset; no real speech or personal data.",
        "terms": len(terms_doc["terms"]),
        "counts": splits_doc["counts"],
        "files": {
            "terms.json": sha256_bytes(terms_text.encode()),
            "splits.json": sha256_bytes(splits_text.encode()),
        },
        "checks": {
            "duplicate_ids": "pass",
            "duplicate_sentences": "pass",
            "lexicon_leakage": "pass",
            "validation_test_text_overlap": "pass",
            "validation_test_unseen_overlap": "pass",
        },
        "notes": "Validation (300) is for tuning only. Test (700) is held out and must not be used for tuning.",
    }
    manifest_text = dump_json(manifest)
    (out_dir / "terms.json").write_text(terms_text, encoding="utf-8")
    (out_dir / "splits.json").write_text(splits_text, encoding="utf-8")
    (out_dir / "manifest.json").write_text(manifest_text, encoding="utf-8")
    # Validate generated output before returning.
    validate_dataset(out_dir)
    return manifest


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path(__file__).resolve().parent.parent / "testdata/learning/mock")
    parser.add_argument("--check", action="store_true", help="validate existing files without writing")
    args = parser.parse_args(argv)
    try:
        if args.check:
            result = validate_dataset(args.out)
            print(json.dumps({"ok": True, "counts": result["manifest"]["counts"]}, ensure_ascii=False))
        else:
            manifest = generate(args.out)
            print(json.dumps({"ok": True, "out": str(args.out), "counts": manifest["counts"]}, ensure_ascii=False))
    except (DatasetError, OSError) as exc:
        print(f"generate_mock: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
