use std::collections::{BTreeMap, BTreeSet};

use memory_storage::SuggestionSnapshot;
use serde::Serialize;

use crate::packs::DictionaryPack;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    ConfirmedAlias = 0,
    PersonalTarget = 1,
    Dictionary = 2,
}

impl Layer {
    pub fn as_str(self) -> &'static str {
        match self {
            Layer::ConfirmedAlias => "confirmed_alias",
            Layer::PersonalTarget => "personal_target",
            Layer::Dictionary => "dictionary",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LexiconEntry {
    pub term: String,
    pub alias: Option<String>,
    pub layer: Layer,
    pub pack: Option<String>,
    pub context: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Lexicon {
    pub entries: Vec<LexiconEntry>,
    pub protection_phrases: Vec<String>,
    pub by_term: BTreeMap<String, Vec<String>>,
}

fn builtin_context(term: &str) -> Vec<String> {
    let key = term.trim().to_ascii_lowercase();
    let words: &[&str] = match key.as_str() {
        "neovim" => &["插件", "配置", "lua", "init.lua", "编辑器"],
        "vim" => &["插件", "配置", "vimrc", "编辑器"],
        "claude" => &["模型", "提示词", "anthropic", "ai"],
        "claude code" => &["提示词", "编辑器", "ai", "终端"],
        "google" => &["搜索", "公司", "google.com"],
        "google cloud" => &["云服务", "gcp", "计算"],
        "go" => &["golang", "goroutine", "并发", "语言", "编译"],
        "rust" => &["cargo", "rustc", "borrow", "语言", "内存安全", "编译"],
        "react" => &["组件", "前端", "jsx"],
        "view" => &["视图", "界面"],
        "tmux" => &["终端", "会话", "窗格"],
        "cmux" => &["终端", "多路复用"],
        "python" => &["解释器", "脚本", "pip"],
        "cursor" => &["编辑器", "补全"],
        "docker" => &["容器", "镜像"],
        "vue" => &["前端", "组件"],
        "java" => &["虚拟机", "字节码", "jvm"],
        "javascript" => &["前端", "脚本", "node", "浏览器"],
        "node.js" | "node" => &["运行时", "npm", "脚本"],
        "deno" => &["运行时", "typescript"],
        "swift" => &["苹果", "移动端", "ios", "macos"],
        "svelte" => &["前端", "组件"],
        "git" => &["提交", "仓库", "分支", "commit"],
        "github" => &["提交", "仓库", "pr", "issue"],
        "pytorch" => &["脚本", "解释器", "训练", "模型"],
        _ => &[],
    };
    words.iter().map(|word| word.to_string()).collect()
}

fn merge_context(target: &mut Vec<String>, extra: &[String]) {
    for keyword in extra {
        if !target.iter().any(|existing| existing == keyword) {
            target.push(keyword.clone());
        }
    }
}

pub fn build_lexicon(
    snapshot: Option<&SuggestionSnapshot>,
    packs: &[(DictionaryPack, crate::packs::PackMeta)],
) -> Lexicon {
    let mut banned_pairs = BTreeSet::new();
    let mut paused_sources = BTreeSet::new();
    let mut entries: Vec<LexiconEntry> = Vec::new();
    let mut context_by_term: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut protection_phrases: Vec<String> = Vec::new();
    let mut seen_protection: BTreeSet<String> = BTreeSet::new();

    if let Some(snapshot) = snapshot {
        for pair in &snapshot.banned_pairs {
            banned_pairs.insert(pair.clone());
        }
        for source in &snapshot.paused_sources {
            paused_sources.insert(source.clone());
        }
        for alias in &snapshot.confirmed_aliases {
            if paused_sources.contains(&alias.source)
                || banned_pairs.contains(&(alias.source.clone(), alias.target.clone()))
            {
                continue;
            }
            let mut context = builtin_context(&alias.target);
            merge_context(
                &mut context,
                context_by_term
                    .get(&alias.target)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
            );
            context_by_term
                .entry(alias.target.clone())
                .or_default()
                .extend(context.clone());
            entries.push(LexiconEntry {
                term: alias.target.clone(),
                alias: Some(alias.source.clone()),
                layer: Layer::ConfirmedAlias,
                pack: None,
                context,
            });
        }
        for target in &snapshot.personal_targets {
            let mut context = builtin_context(target);
            merge_context(
                &mut context,
                context_by_term
                    .get(target)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
            );
            entries.push(LexiconEntry {
                term: target.clone(),
                alias: None,
                layer: Layer::PersonalTarget,
                pack: None,
                context,
            });
        }
    }

    for (pack, _) in packs {
        for phrase in &pack.protection_phrases {
            if seen_protection.insert(phrase.clone()) {
                protection_phrases.push(phrase.clone());
            }
        }
        let mut pack_context: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (term, keywords) in &pack.context {
            pack_context.insert(term.clone(), keywords.clone());
        }
        for term in &pack.terms {
            let mut context = builtin_context(term);
            merge_context(
                &mut context,
                pack_context.get(term).map(Vec::as_slice).unwrap_or(&[]),
            );
            merge_context(
                &mut context,
                context_by_term.get(term).map(Vec::as_slice).unwrap_or(&[]),
            );
            entries.push(LexiconEntry {
                term: term.clone(),
                alias: None,
                layer: Layer::Dictionary,
                pack: Some(pack.name.clone()),
                context,
            });
        }
        for alias in &pack.aliases {
            if paused_sources.contains(&alias.alias)
                || banned_pairs.contains(&(alias.alias.clone(), alias.term.clone()))
            {
                continue;
            }
            let mut context = builtin_context(&alias.term);
            merge_context(
                &mut context,
                pack_context
                    .get(&alias.term)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
            );
            merge_context(
                &mut context,
                context_by_term
                    .get(&alias.term)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
            );
            entries.push(LexiconEntry {
                term: alias.term.clone(),
                alias: Some(alias.alias.clone()),
                layer: Layer::Dictionary,
                pack: Some(pack.name.clone()),
                context,
            });
        }
    }

    // Deduplicate identical entry shapes deterministically.
    entries.sort_by(|a, b| {
        a.layer
            .cmp(&b.layer)
            .then_with(|| a.term.cmp(&b.term))
            .then_with(|| a.alias.cmp(&b.alias))
            .then_with(|| a.pack.cmp(&b.pack))
    });
    entries.dedup_by(|a, b| {
        a.layer == b.layer && a.term == b.term && a.alias == b.alias && a.pack == b.pack
    });
    protection_phrases.sort();
    Lexicon {
        entries,
        protection_phrases,
        by_term: context_by_term,
    }
}

impl Lexicon {
    pub fn context_for(&self, term: &str) -> Vec<String> {
        let mut out = builtin_context(term);
        if let Some(extra) = self.by_term.get(term) {
            merge_context(&mut out, extra);
        }
        for entry in self.entries.iter().filter(|entry| entry.term == term) {
            merge_context(&mut out, &entry.context);
        }
        out
    }
}
