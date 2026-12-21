#![allow(clippy::needless_range_loop)]
use std::collections::{BTreeMap, BTreeSet};

use unicode_segmentation::UnicodeSegmentation;

use crate::nlp::personal::PersonalLexicon;

pub type SubstitutionPair = (char, char);

pub fn normalized_pair(a: char, b: char) -> SubstitutionPair {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Derive a bounded confusion model from explicitly confirmed same-target
/// aliases. Only unique contiguous differences with at least one shared
/// anchor are counted; every comparison is scoped inside one target group.
#[derive(Debug, Clone, Default)]
pub struct ConfusionModel {
    local: BTreeMap<String, BTreeMap<SubstitutionPair, u32>>,
    support_targets: BTreeMap<SubstitutionPair, BTreeSet<String>>,
    skipped_groups: BTreeSet<String>,
}

impl ConfusionModel {
    pub const MAX_GROUP_ALIASES: usize = 16;

    pub fn from_lexicon(lexicon: &PersonalLexicon) -> Self {
        let mut aliases_by_target: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        // Group only positive confirmed alias sources, deduplicated per target
        // so repeated teaching cannot amplify counts.
        for form in lexicon.all_known_forms() {
            if form.origin != crate::nlp::personal::OriginKind::Personal {
                continue;
            }
            if let Some(alias) = &form.source_alias {
                aliases_by_target
                    .entry(form.target.clone())
                    .or_default()
                    .insert(alias.clone());
            }
        }
        let mut model = Self::default();
        for (target, aliases) in aliases_by_target {
            if aliases.len() > Self::MAX_GROUP_ALIASES {
                model.skipped_groups.insert(target);
                continue;
            }
            let list: Vec<String> = aliases.into_iter().collect();
            for i in 0..list.len() {
                for j in (i + 1)..list.len() {
                    let Some(pairs) = confusable_substitutions(&list[i], &list[j]) else {
                        continue;
                    };
                    for pair in pairs {
                        *model
                            .local
                            .entry(target.clone())
                            .or_default()
                            .entry(pair)
                            .or_insert(0) += 1;
                        model
                            .support_targets
                            .entry(pair)
                            .or_default()
                            .insert(target.clone());
                    }
                }
            }
        }
        model
    }

    pub fn is_skipped(&self, target: &str) -> bool {
        self.skipped_groups.contains(target)
    }

    pub fn local_count(&self, target: &str, pair: SubstitutionPair) -> u32 {
        self.local
            .get(target)
            .and_then(|pairs| pairs.get(&pair))
            .copied()
            .unwrap_or(0)
    }

    pub fn support_count(&self, pair: SubstitutionPair) -> usize {
        self.support_targets
            .get(&pair)
            .map(BTreeSet::len)
            .unwrap_or(0)
    }

    pub fn can_cross_word(&self, pair: SubstitutionPair) -> bool {
        self.support_count(pair) >= 2
    }

    pub fn is_observed(&self, target: &str, pair: SubstitutionPair) -> bool {
        self.local_count(target, pair) > 0 || self.can_cross_word(pair)
    }

    pub fn local_pairs(&self, target: &str) -> BTreeMap<SubstitutionPair, u32> {
        self.local.get(target).cloned().unwrap_or_default()
    }

    pub fn observed_substitution_count(
        &self,
        target: &str,
        substitutions: &[SubstitutionPair],
    ) -> u32 {
        substitutions
            .iter()
            .filter(|pair| self.is_observed(target, **pair))
            .count() as u32
    }
}

/// Return the normalized substitution pairs for a pair of aliases when their
/// difference is a single contiguous short segment (at most 2 graphemes)
/// with at least one shared anchor.
pub fn confusable_substitutions(a: &str, b: &str) -> Option<Vec<SubstitutionPair>> {
    let ag: Vec<&str> = a.graphemes(true).collect();
    let bg: Vec<&str> = b.graphemes(true).collect();
    if ag.len() != bg.len() || ag.len() < 2 {
        return None;
    }
    if !ag.iter().all(|g| g.chars().count() == 1) || !bg.iter().all(|g| g.chars().count() == 1) {
        return None;
    }
    let len = ag.len();
    let mut prefix = 0;
    while prefix < len && ag[prefix] == bg[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < len - prefix && ag[len - 1 - suffix] == bg[len - 1 - suffix] {
        suffix += 1;
    }
    if prefix + suffix == 0 {
        return None;
    }
    let diff_len = len - prefix - suffix;
    if diff_len == 0 || diff_len > 2 {
        return None;
    }
    let mut pairs = Vec::new();
    for i in prefix..(len - suffix) {
        let ca = ag[i].chars().next().unwrap();
        let cb = bg[i].chars().next().unwrap();
        if ca != cb {
            pairs.push(normalized_pair(ca, cb));
        }
    }
    if pairs.is_empty() {
        None
    } else {
        Some(pairs)
    }
}

/// Deterministic unit-cost Levenshtein alignment extracting aligned
/// substitution pairs. Insertions/deletions are not substitution evidence.
pub fn aligned_substitutions(a: &str, b: &str) -> Vec<SubstitutionPair> {
    let ag: Vec<&str> = a.graphemes(true).collect();
    let bg: Vec<&str> = b.graphemes(true).collect();
    let n = ag.len();
    let m = bg.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in 0..=n {
        dp[i][0] = i;
    }
    for j in 0..=m {
        dp[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = dp[i - 1][j - 1] + usize::from(ag[i - 1] != bg[j - 1]);
            dp[i][j] = sub.min(dp[i - 1][j] + 1).min(dp[i][j - 1] + 1);
        }
    }
    let mut i = n;
    let mut j = m;
    let mut pairs = Vec::new();
    while i > 0 && j > 0 {
        let sub = dp[i - 1][j - 1] + usize::from(ag[i - 1] != bg[j - 1]);
        if ag[i - 1] == bg[j - 1] && dp[i][j] == dp[i - 1][j - 1] {
            i -= 1;
            j -= 1;
        } else if dp[i][j] == sub {
            if ag[i - 1].chars().count() == 1 && bg[j - 1].chars().count() == 1 {
                let ca = ag[i - 1].chars().next().unwrap();
                let cb = bg[j - 1].chars().next().unwrap();
                if ca != cb {
                    pairs.push(normalized_pair(ca, cb));
                }
            }
            i -= 1;
            j -= 1;
        } else if dp[i][j] == dp[i - 1][j] + 1 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    pairs.reverse();
    pairs
}
