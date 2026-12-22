use std::collections::{BTreeMap, BTreeSet};

use memory_core::ActiveRule;
use memory_storage::{
    MemorySnapshot, SnapshotRule, STATE_ACTIVE, STATE_DISABLED, STATE_PAUSED, STATE_REJECTED,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormKind {
    Alias,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OriginKind {
    Personal,
    Project,
    Document,
    Session,
    Technical,
    Dictionary,
}

impl OriginKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OriginKind::Personal => "personal",
            OriginKind::Project => "project",
            OriginKind::Document => "document",
            OriginKind::Session => "session",
            OriginKind::Technical => "technical",
            OriginKind::Dictionary => "dictionary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownForm {
    pub form: String,
    pub target: String,
    pub kind: FormKind,
    /// Confirmed source alias that led to this form. Target strings have no
    /// source alias; alias forms use themselves.
    pub source_alias: Option<String>,
    pub origin: OriginKind,
    pub rule_id: Option<String>,
    pub revision: Option<u64>,
}

/// Rebuilt from a single storage snapshot on every request. Nothing in this
/// structure is persisted: no sentences, context, derived lexicon, or
/// confusion records are stored in SQLite.
#[derive(Debug, Clone)]
pub struct PersonalLexicon {
    pub generation: String,
    pub rules: Vec<SnapshotRule>,
    pub known_forms: Vec<KnownForm>,
    by_target: BTreeMap<String, Vec<KnownForm>>,
    by_form: BTreeMap<String, Vec<KnownForm>>,
    suppressed_pairs: BTreeSet<(String, String)>,
    project_suppressed_pairs: BTreeSet<(String, String)>,
    paused_sources: BTreeSet<String>,
    pub active_rules: Vec<ActiveRule>,
}

impl PersonalLexicon {
    pub fn from_snapshot(snapshot: &MemorySnapshot) -> Self {
        Self::from_rules(snapshot.generation.clone(), snapshot.rules.clone())
    }

    pub fn from_rules(generation: String, mut rules: Vec<SnapshotRule>) -> Self {
        rules.sort_by(|a, b| a.id.cmp(&b.id));
        let mut by_target: BTreeMap<String, Vec<KnownForm>> = BTreeMap::new();
        let mut by_form: BTreeMap<String, Vec<KnownForm>> = BTreeMap::new();
        let mut suppressed_pairs = BTreeSet::new();
        let mut paused_sources = BTreeSet::new();
        let mut active_rules = Vec::new();
        let mut seen_forms: BTreeSet<(String, String, FormKind)> = BTreeSet::new();

        for rule in &rules {
            if rule.state == STATE_REJECTED || rule.state == STATE_DISABLED {
                suppressed_pairs.insert((rule.source.clone(), rule.target.clone()));
            }
            if rule.state == STATE_PAUSED {
                paused_sources.insert(rule.source.clone());
            }
            if rule.state == STATE_ACTIVE {
                active_rules.push(ActiveRule {
                    rule_id: rule.id.clone(),
                    revision: rule.revision,
                    source: rule.source.clone(),
                    target: rule.target.clone(),
                    match_mode: rule.match_mode,
                });
            }
            if !rule.is_positive_evidence() {
                continue;
            }
            let alias = KnownForm {
                form: rule.source.clone(),
                target: rule.target.clone(),
                kind: FormKind::Alias,
                source_alias: Some(rule.source.clone()),
                origin: OriginKind::Personal,
                rule_id: Some(rule.id.clone()),
                revision: Some(rule.revision),
            };
            if seen_forms.insert((alias.form.clone(), alias.target.clone(), alias.kind)) {
                by_target
                    .entry(alias.target.clone())
                    .or_default()
                    .push(alias.clone());
                by_form.entry(alias.form.clone()).or_default().push(alias);
            }
            let target_form = KnownForm {
                form: rule.target.clone(),
                target: rule.target.clone(),
                kind: FormKind::Target,
                source_alias: None,
                origin: OriginKind::Personal,
                rule_id: Some(rule.id.clone()),
                revision: Some(rule.revision),
            };
            if seen_forms.insert((
                target_form.form.clone(),
                target_form.target.clone(),
                target_form.kind,
            )) {
                by_target
                    .entry(target_form.target.clone())
                    .or_default()
                    .push(target_form.clone());
                by_form
                    .entry(target_form.form.clone())
                    .or_default()
                    .push(target_form);
            }
        }
        active_rules.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));
        let mut known_forms = Vec::new();
        for forms in by_target.values() {
            known_forms.extend(forms.iter().cloned());
        }
        known_forms.sort_by(|a, b| {
            a.target
                .cmp(&b.target)
                .then_with(|| a.kind.cmp(&b.kind))
                .then_with(|| a.form.cmp(&b.form))
        });
        for forms in by_target.values_mut() {
            forms.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.form.cmp(&b.form)));
        }
        Self {
            generation,
            rules,
            known_forms,
            by_target,
            by_form,
            suppressed_pairs,
            project_suppressed_pairs: BTreeSet::new(),
            paused_sources,
            active_rules,
        }
    }

    /// 在保持个人基线不变的前提下追加项目、文档或会话候选词形与项目作用域
    /// 拒绝表；所有推断只读、不写库。
    pub fn with_experience_data(
        &self,
        additions: Vec<KnownForm>,
        project_suppressed: BTreeSet<(String, String)>,
    ) -> Self {
        let mut next = self.clone();
        next.project_suppressed_pairs = project_suppressed;
        let mut seen: BTreeSet<(String, String, FormKind, OriginKind)> = next
            .known_forms
            .iter()
            .map(|form| {
                (
                    form.form.clone(),
                    form.target.clone(),
                    form.kind,
                    form.origin,
                )
            })
            .collect();
        let mut by_target = next.by_target.clone();
        let mut by_form = next.by_form.clone();
        for form in additions {
            if form.form.is_empty() || form.target.is_empty() {
                continue;
            }
            // 个人词形仍仅来自已确认规则；词库标准词（target）需要保留在
            // 已知词形中供拼写/规范化/拼音通道生成只读建议，但它们不会被
            // 当作确认别名或自动替换证据。
            let allow_dictionary_target =
                form.kind == FormKind::Target && form.origin == OriginKind::Dictionary;
            if form.form == form.target && !allow_dictionary_target {
                continue;
            }
            if next.is_pair_suppressed(&form.form, &form.target) {
                continue;
            }
            if let Some(alias) = &form.source_alias {
                if next.is_pair_suppressed(alias, &form.target) {
                    continue;
                }
            }
            let key = (
                form.form.clone(),
                form.target.clone(),
                form.kind,
                form.origin,
            );
            if !seen.insert(key) {
                continue;
            }
            by_target
                .entry(form.target.clone())
                .or_default()
                .push(form.clone());
            by_form
                .entry(form.form.clone())
                .or_default()
                .push(form.clone());
            next.known_forms.push(form);
        }
        for forms in by_target.values_mut() {
            forms.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.form.cmp(&b.form)));
        }
        for forms in by_form.values_mut() {
            forms.sort_by(|a, b| {
                a.target
                    .cmp(&b.target)
                    .then_with(|| a.kind.cmp(&b.kind))
                    .then_with(|| a.form.cmp(&b.form))
            });
        }
        next.known_forms.sort_by(|a, b| {
            a.target
                .cmp(&b.target)
                .then_with(|| a.kind.cmp(&b.kind))
                .then_with(|| a.form.cmp(&b.form))
                .then_with(|| a.origin.cmp(&b.origin))
        });
        next.by_target = by_target;
        next.by_form = by_form;
        next
    }

    fn is_pair_suppressed(&self, surface: &str, target: &str) -> bool {
        self.suppressed_pairs
            .contains(&(surface.to_string(), target.to_string()))
            || self
                .project_suppressed_pairs
                .contains(&(surface.to_string(), target.to_string()))
    }

    pub fn project_suppressed_pairs(&self) -> &BTreeSet<(String, String)> {
        &self.project_suppressed_pairs
    }

    pub fn has_positive_target(&self, target: &str) -> bool {
        self.by_target.contains_key(target)
    }

    pub fn forms_for_target(&self, target: &str) -> &[KnownForm] {
        self.by_target.get(target).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn forms_matching(&self, form: &str) -> &[KnownForm] {
        self.by_form.get(form).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn all_known_forms(&self) -> &[KnownForm] {
        &self.known_forms
    }

    pub fn positive_aliases_for_target<'a>(
        &'a self,
        target: &'a str,
    ) -> impl Iterator<Item = &'a str> + 'a {
        self.forms_for_target(target)
            .iter()
            .filter(|f| f.kind == FormKind::Alias)
            .map(|f| f.form.as_str())
    }

    /// Rejected/disabled rules filter by word pair; paused rules filter by
    /// source. Both the surfaced candidate and the confirmed alias that
    /// produced it are checked.
    pub fn is_suppressed(&self, surface: &str, target: &str, matched_alias: Option<&str>) -> bool {
        if self
            .suppressed_pairs
            .contains(&(surface.to_string(), target.to_string()))
        {
            return true;
        }
        if self
            .project_suppressed_pairs
            .contains(&(surface.to_string(), target.to_string()))
        {
            return true;
        }
        if let Some(alias) = matched_alias {
            if self
                .suppressed_pairs
                .contains(&(alias.to_string(), target.to_string()))
            {
                return true;
            }
            if self
                .project_suppressed_pairs
                .contains(&(alias.to_string(), target.to_string()))
            {
                return true;
            }
        }
        if self.paused_sources.contains(surface) {
            return true;
        }
        if let Some(alias) = matched_alias {
            if self.paused_sources.contains(alias) {
                return true;
            }
        }
        false
    }

    /// Suppression check for normalized comparison channels. Both the raw
    /// surface/alias and their normalization comparison keys are checked so a
    /// fullwidth or compatibility spelling cannot bypass a rejected mapping.
    #[allow(clippy::too_many_arguments)]
    pub fn is_suppressed_normalized(
        &self,
        raw_surface: &str,
        normalized_surface: &str,
        target: &str,
        matched_alias: Option<&str>,
        normalized_alias: Option<&str>,
    ) -> bool {
        let surfaces = [raw_surface, normalized_surface];
        let aliases = [matched_alias, normalized_alias];
        for surface in surfaces {
            if self
                .suppressed_pairs
                .contains(&(surface.to_string(), target.to_string()))
            {
                return true;
            }
            if self
                .project_suppressed_pairs
                .contains(&(surface.to_string(), target.to_string()))
            {
                return true;
            }
            if self.paused_sources.contains(surface) {
                return true;
            }
        }
        for alias in aliases.into_iter().flatten() {
            if self
                .suppressed_pairs
                .contains(&(alias.to_string(), target.to_string()))
            {
                return true;
            }
            if self
                .project_suppressed_pairs
                .contains(&(alias.to_string(), target.to_string()))
            {
                return true;
            }
            if self.paused_sources.contains(alias) {
                return true;
            }
        }
        false
    }

    pub fn suppressed_pairs(&self) -> &BTreeSet<(String, String)> {
        &self.suppressed_pairs
    }

    pub fn paused_sources(&self) -> &BTreeSet<String> {
        &self.paused_sources
    }

    pub fn without_target(&self, target: &str) -> Self {
        let mut next = self.clone();
        next.by_target.remove(target);
        next.known_forms.retain(|form| form.target != target);
        for forms in next.by_form.values_mut() {
            forms.retain(|form| form.target != target);
        }
        next.by_form.retain(|_, forms| !forms.is_empty());
        next
    }
}
