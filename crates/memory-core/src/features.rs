use serde::{Deserialize, Serialize};

use crate::boundary::{contains_cjk, has_camel_boundary, is_latin_term};
use crate::learning::latin_normalization;
use crate::matching::{correct, ActiveRule};
use crate::model::{reasons, ByteRange, CoreError, DecisionKind, DetailedAnalysis};

pub const FEATURE_VERSION: i64 = 2;

/// Experimental categories used only by shadow evaluation and promotion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    CaseSeparator,
    TermLike,
    LatinNear,
    CjkHomophone,
}

impl Category {
    pub const ALL: [Category; 4] = [
        Category::CaseSeparator,
        Category::TermLike,
        Category::LatinNear,
        Category::CjkHomophone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Category::CaseSeparator => "case_separator",
            Category::TermLike => "term_like",
            Category::LatinNear => "latin_near",
            Category::CjkHomophone => "cjk_homophone",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "case_separator" => Some(Category::CaseSeparator),
            "term_like" => Some(Category::TermLike),
            "latin_near" => Some(Category::LatinNear),
            "cjk_homophone" => Some(Category::CjkHomophone),
            _ => None,
        }
    }

    pub fn review_votes(self) -> u32 {
        match self {
            Category::CaseSeparator => 1,
            Category::TermLike => 1,
            Category::LatinNear => 2,
            Category::CjkHomophone => 3,
        }
    }

    /// Dynamic strategy auto-promotion thresholds. `None` means auto is forbidden.
    pub fn auto_threshold(self) -> Option<(u32, u32)> {
        match self {
            Category::CaseSeparator => Some((2, 1)),
            Category::TermLike => Some((3, 2)),
            Category::LatinNear => Some((3, 2)),
            Category::CjkHomophone => None,
        }
    }

    /// Categories whose target needs a technical feature or prior manual confirmation.
    pub fn requires_target_eligibility(self) -> bool {
        matches!(self, Category::TermLike | Category::LatinNear)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureDetails {
    pub category: Category,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_distance: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_syllables: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_syllables: Option<Vec<String>>,
    pub target_technical: bool,
    pub auto_allowed: bool,
}

impl FeatureDetails {
    pub fn new(category: Category, target: &str) -> Self {
        let target_technical = is_technical_target(target);
        Self {
            category,
            edit_distance: None,
            source_syllables: None,
            target_syllables: None,
            target_technical,
            auto_allowed: category.auto_threshold().is_some(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureCandidate {
    pub decision_index: usize,
    pub before_range: ByteRange,
    pub after_range: ByteRange,
    pub from: String,
    pub to: String,
    pub details: FeatureDetails,
    /// True when simulating the single candidate with the exact matcher on the
    /// original snapshot finds fully bounded occurrences not claimed by this
    /// utterance's human edits. Such pairs may be reviewed but never promoted
    /// automatically.
    pub extra_hits: bool,
}

/// Safe phrase candidate that does not map to one of the four observation
/// categories. It goes to manual review on first occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewCandidate {
    pub decision_index: usize,
    pub before_range: ByteRange,
    pub after_range: ByteRange,
    pub from: String,
    pub to: String,
    pub reason: String,
    pub extra_hits: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeatureExtraction {
    pub candidates: Vec<FeatureCandidate>,
    pub review_candidates: Vec<ReviewCandidate>,
    pub unknown_reasons: Vec<String>,
}

/// Extract experimental candidates from a detailed v1 analysis. The v1
/// `analyze` decisions are never modified.
pub fn extract_candidates(
    before: &str,
    after: &str,
    detailed: &DetailedAnalysis,
) -> Result<FeatureExtraction, CoreError> {
    let mut out = FeatureExtraction::default();
    for (idx, decision) in detailed.analysis.decisions.iter().enumerate() {
        let Some(range) = detailed.ranges.get(idx) else {
            continue;
        };
        if range.protected {
            continue;
        }
        let from = decision.from.clone().unwrap_or_default();
        let to = decision.to.clone().unwrap_or_default();
        if from.is_empty() || to.is_empty() || from == to {
            continue;
        }
        match decision.kind {
            DecisionKind::Candidate => {
                let category = match decision.reason.as_str() {
                    reasons::CASE_NORMALIZATION | reasons::SEPARATOR_NORMALIZATION => {
                        Some(Category::CaseSeparator)
                    }
                    reasons::TERM_LIKE => Some(Category::TermLike),
                    _ => None,
                };
                if let Some(category) = category {
                    if decision.reason == reasons::TERM_LIKE && !contains_cjk(&from) {
                        out.review_candidates.push(ReviewCandidate {
                            decision_index: idx,
                            before_range: range.before,
                            after_range: range.after,
                            from,
                            to,
                            reason: decision.reason.clone(),
                            extra_hits: false,
                        });
                        continue;
                    }
                    out.candidates.push(FeatureCandidate {
                        decision_index: idx,
                        before_range: range.before,
                        after_range: range.after,
                        from: from.clone(),
                        to: to.clone(),
                        details: FeatureDetails::new(category, &to),
                        extra_hits: false,
                    });
                } else {
                    out.review_candidates.push(ReviewCandidate {
                        decision_index: idx,
                        before_range: range.before,
                        after_range: range.after,
                        from,
                        to,
                        reason: decision.reason.clone(),
                        extra_hits: false,
                    });
                }
            }
            DecisionKind::Skip => match decision.reason.as_str() {
                reasons::ENGLISH_TO_ENGLISH => {
                    if let Some(details) = english_near_features(&from, &to) {
                        out.candidates.push(FeatureCandidate {
                            decision_index: idx,
                            before_range: range.before,
                            after_range: range.after,
                            from,
                            to,
                            details,
                            extra_hits: false,
                        });
                    }
                }
                reasons::SINGLE_GRAPHEME | reasons::NON_TERM_REPLACEMENT => {
                    let (b_range, a_range, b_text, a_text) = if is_han_sequence(&from, 2, 8)
                        && is_han_sequence(&to, 2, 8)
                        && grapheme_len(&from) == grapheme_len(&to)
                    {
                        (range.before, range.after, from.clone(), to.clone())
                    } else if grapheme_len(&from) == 1
                        && grapheme_len(&to) == 1
                        && is_han_char(from.chars().next().unwrap_or(' '))
                        && is_han_char(to.chars().next().unwrap_or(' '))
                    {
                        match expand_cjk_local(before, after, range.before, range.after) {
                            Some((br, ar, bt, at)) => (br, ar, bt, at),
                            None => {
                                out.unknown_reasons
                                    .push("cjk_boundary_ambiguous".to_string());
                                continue;
                            }
                        }
                    } else {
                        continue;
                    };
                    if !is_han_sequence(&b_text, 2, 8)
                        || !is_han_sequence(&a_text, 2, 8)
                        || grapheme_len(&b_text) != grapheme_len(&a_text)
                    {
                        continue;
                    }
                    match homophone_features(&b_text, &a_text) {
                        Ok(details) => out.candidates.push(FeatureCandidate {
                            decision_index: idx,
                            before_range: b_range,
                            after_range: a_range,
                            from: b_text,
                            to: a_text,
                            details,
                            extra_hits: false,
                        }),
                        Err(reason) => out.unknown_reasons.push(reason.to_string()),
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    annotate_extra_hits(before, detailed, &mut out);
    Ok(out)
}

fn annotate_extra_hits(before: &str, detailed: &DetailedAnalysis, out: &mut FeatureExtraction) {
    let mut claimed: Vec<(ByteRange, String)> = Vec::new();
    for (idx, decision) in detailed.analysis.decisions.iter().enumerate() {
        let Some(range) = detailed.ranges.get(idx) else {
            continue;
        };
        if range.protected {
            continue;
        }
        let Some(to) = decision.to.as_ref() else {
            continue;
        };
        if !to.is_empty() {
            claimed.push((range.before, to.clone()));
        }
    }
    for candidate in &mut out.candidates {
        candidate.extra_hits = has_extra_hits(before, &candidate.from, &candidate.to, &claimed);
    }
    for review in &mut out.review_candidates {
        review.extra_hits = has_extra_hits(before, &review.from, &review.to, &claimed);
    }
}

/// Run the exact matcher for one candidate source->target pair over the
/// original snapshot and compare each applied occurrence byte range with the
/// human edits claimed in this utterance. Independent edits are allowed; any
/// unclaimed full bounded hit makes the candidate review-only.
fn has_extra_hits(
    before: &str,
    source: &str,
    target: &str,
    claimed: &[(ByteRange, String)],
) -> bool {
    if source.is_empty() || source == target {
        return false;
    }
    let corrected = correct(
        before,
        &[ActiveRule {
            rule_id: "sim-candidate".to_string(),
            revision: 1,
            source: source.to_string(),
            target: target.to_string(),
            match_mode: Default::default(),
        }],
    );
    corrected.applied.iter().any(|applied| {
        !claimed.iter().any(|(range, to)| {
            *range == applied.source_bytes && to.as_str() == applied.to && applied.to == target
        })
    })
}

/// Pure feature extraction for a complete pair. Used by explain and tests.
pub fn extract_pair_features(from: &str, to: &str) -> Result<FeatureDetails, &'static str> {
    if from == to || from.is_empty() || to.is_empty() {
        return Err("identity");
    }
    if is_latin_term(from) && is_latin_term(to) {
        if latin_normalization(from, to).is_some() {
            return Ok(FeatureDetails::new(Category::CaseSeparator, to));
        }
        if let Some(details) = english_near_features(from, to) {
            return Ok(details);
        }
        return Err("not_feature");
    }
    if contains_cjk(from) && is_latin_term(to) {
        return Ok(FeatureDetails::new(Category::TermLike, to));
    }
    if is_han_sequence(from, 2, 8)
        && is_han_sequence(to, 2, 8)
        && grapheme_len(from) == grapheme_len(to)
    {
        return homophone_features(from, to);
    }
    Err("not_feature")
}

fn english_near_features(from: &str, to: &str) -> Option<FeatureDetails> {
    if !is_full_ascii_identifier(from) || !is_full_ascii_identifier(to) {
        return None;
    }
    let fg = grapheme_len(from);
    let tg = grapheme_len(to);
    if fg < 4 || fg != tg {
        return None;
    }
    let distance = levenshtein(&from.to_ascii_lowercase(), &to.to_ascii_lowercase());
    if distance != 1 {
        return None;
    }
    let mut details = FeatureDetails::new(Category::LatinNear, to);
    details.edit_distance = Some(distance);
    Some(details)
}

fn homophone_features(from: &str, to: &str) -> Result<FeatureDetails, &'static str> {
    let from_syllables = syllables(from)?;
    let to_syllables = syllables(to)?;
    if from_syllables != to_syllables {
        return Err("not_homophone");
    }
    let mut details = FeatureDetails::new(Category::CjkHomophone, to);
    details.source_syllables = Some(from_syllables);
    details.target_syllables = Some(to_syllables);
    Ok(details)
}

fn syllables(text: &str) -> Result<Vec<String>, &'static str> {
    let mut out = Vec::new();
    for c in text.chars() {
        out.push(pinyin_for(c)?);
    }
    Ok(out)
}

pub fn pinyin_for(c: char) -> Result<String, &'static str> {
    if POLYPHONIC_CHARS.contains(c) {
        return Err("polyphonic_or_unknown");
    }
    let mut found: Option<&'static str> = None;
    for (syllable, chars) in SYLLABLE_GROUPS {
        if chars.contains(c) {
            if found.is_some() {
                return Err("polyphonic_or_unknown");
            }
            found = Some(syllable);
        }
    }
    match found {
        Some(s) => Ok(s.to_string()),
        None => Err("missing_pinyin"),
    }
}

pub fn is_han_char(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF
        | 0x20000..=0x2A6DF
        | 0x2A700..=0x2EBEF
        | 0x2F800..=0x2FA1F
        | 0x30000..=0x323AF
    )
}

fn is_han_sequence(text: &str, min: usize, max: usize) -> bool {
    let count = grapheme_len(text);
    (min..=max).contains(&count) && !text.is_empty() && text.chars().all(is_han_char)
}

fn grapheme_len(text: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    text.graphemes(true).count()
}

fn is_full_ascii_identifier(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut has_alpha = false;
    for c in text.chars() {
        if !c.is_ascii() {
            return false;
        }
        if c.is_ascii_alphabetic() {
            has_alpha = true;
        } else if !(c.is_ascii_digit() || matches!(c, '_' | '.' | '+' | '#' | '-')) {
            return false;
        }
    }
    has_alpha
}

/// Target has a digit, internal uppercase, or an identifier separator.
pub fn is_technical_target(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    if text.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    if text
        .chars()
        .any(|c| matches!(c, '.' | '+' | '#' | '-' | '_'))
    {
        return true;
    }
    if text.chars().skip(1).any(|c| c.is_ascii_uppercase()) {
        return true;
    }
    has_camel_boundary(text)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn prev_char(text: &str, pos: usize) -> Option<char> {
    if pos == 0 || !text.is_char_boundary(pos) {
        return None;
    }
    text[..pos].chars().next_back()
}

fn next_char(text: &str, pos: usize) -> Option<char> {
    if pos >= text.len() || !text.is_char_boundary(pos) {
        return None;
    }
    text[pos..].chars().next()
}

/// Expand a single Han-character replacement by one identical Han neighbor on
/// each side. The window is bounded to at most three graphemes and never
/// expands across a whole sentence.
fn expand_cjk_local(
    before: &str,
    after: &str,
    before_range: ByteRange,
    after_range: ByteRange,
) -> Option<(ByteRange, ByteRange, String, String)> {
    if before_range.is_empty() || after_range.is_empty() {
        return None;
    }
    let mut bs = before_range.start;
    let mut be = before_range.end;
    let mut as_ = after_range.start;
    let mut ae = after_range.end;
    let mut expanded = false;
    if let (Some(pb), Some(pa)) = (prev_char(before, bs), prev_char(after, as_)) {
        if pb == pa && is_han_char(pb) {
            bs -= pb.len_utf8();
            as_ -= pa.len_utf8();
            expanded = true;
        }
    }
    if let (Some(nb), Some(na)) = (next_char(before, be), next_char(after, ae)) {
        if nb == na && is_han_char(nb) {
            be += nb.len_utf8();
            ae += na.len_utf8();
            expanded = true;
        }
    }
    if !expanded {
        return None;
    }
    let b_text = before.get(bs..be)?.to_string();
    let a_text = after.get(as_..ae)?.to_string();
    if grapheme_len(&b_text) > 3 || grapheme_len(&a_text) > 3 {
        return None;
    }
    Some((
        ByteRange::new(bs, be),
        ByteRange::new(as_, ae),
        b_text,
        a_text,
    ))
}

/// Conservative, self-authored toneless Mandarin table. Unknown characters and
/// known polyphones return an error instead of guessing a reading.
const POLYPHONIC_CHARS: &str = "中为看听说的地得了着行重长乐数种传还差弹调觉角校降强藏曾称乘处畜度恶分缝供冠观吧薄剥便参单都干更给还和会几假间将教结解禁据卡空量了吗没模难宁片便宜奇曲塞散色少省盛识数宿说似缩提调通吐瓦为系相削血要应与载脏长着正只重转作";

const SYLLABLE_GROUPS: &[(&str, &str)] = &[
    ("a", "啊阿"),
    ("ai", "爱艾挨哀哎矮碍"),
    ("an", "安按案暗岸俺"),
    ("ao", "奥澳傲熬凹"),
    ("ba", "吧八巴拔把爸霸"),
    ("bai", "白百摆败拜"),
    ("ban", "办半班般板版搬伴拌"),
    ("bang", "帮棒榜绑傍"),
    ("bao", "包宝抱报保暴爆"),
    ("bei", "北被备背杯悲贝倍辈"),
    ("ben", "本笨奔"),
    ("bi", "必比笔毕闭币避壁鼻彼逼碧"),
    ("bian", "变边编遍辩辨贬"),
    ("biao", "表标飙"),
    ("bie", "别憋"),
    ("bin", "宾滨"),
    ("bing", "并病冰兵饼丙"),
    ("bo", "波播博伯泊玻"),
    ("bu", "不部步布补捕卜"),
    ("cai", "才材财采彩菜猜"),
    ("can", "参残餐惨"),
    ("cang", "仓苍舱"),
    ("cao", "草操曹槽"),
    ("ce", "册侧测策"),
    ("ceng", "层曾"),
    ("cha", "查茶插察叉差"),
    ("chan", "产铲缠禅"),
    ("chang", "场厂常唱昌"),
    ("chao", "超朝炒抄"),
    ("che", "车彻撤"),
    ("chen", "陈晨沉尘衬称"),
    ("cheng", "成程城称承乘"),
    ("chi", "吃持迟池尺赤"),
    ("chong", "冲充虫"),
    ("chou", "抽愁丑臭"),
    ("chu", "出处初除楚础触"),
    ("chuan", "穿船传川"),
    ("chuang", "床窗创"),
    ("chun", "春纯唇"),
    ("ci", "次此词辞刺磁"),
    ("cong", "从聪匆"),
    ("cu", "粗促醋"),
    ("cui", "催崔脆"),
    ("cun", "存村寸"),
    ("cuo", "错措"),
    ("da", "大打达答搭"),
    ("dai", "带代待袋呆"),
    ("dan", "但单担蛋淡丹"),
    ("dang", "当党挡"),
    ("dao", "到道倒导岛刀"),
    ("de", "德"),
    ("deng", "等灯登邓"),
    ("di", "地第低底弟敌递帝"),
    ("dian", "点电店典垫"),
    ("diao", "掉鸟吊雕"),
    ("die", "爹叠跌"),
    ("ding", "定顶订丁钉"),
    ("dong", "动东冬懂洞董"),
    ("dou", "都斗豆逗兜"),
    ("du", "读度独肚渡杜毒"),
    ("duan", "段短断端"),
    ("dui", "对队堆"),
    ("duo", "多夺朵躲"),
    ("e", "饿额恶鹅"),
    ("er", "二耳儿而"),
    ("fa", "发法罚乏"),
    ("fan", "反饭犯翻烦范"),
    ("fang", "方放房防访"),
    ("fei", "非飞费肥废"),
    ("fen", "分份粉纷芬"),
    ("feng", "风封峰丰疯逢"),
    ("fo", "佛"),
    ("fou", "否"),
    ("fu", "付夫服福副复富负父府附扶"),
    ("gai", "该改盖概"),
    ("gan", "干感敢赶甘肝"),
    ("gang", "刚钢港岗"),
    ("gao", "高告搞稿糕"),
    ("ge", "个各歌格哥割隔"),
    ("gei", "给"),
    ("gen", "根跟"),
    ("geng", "更耕"),
    ("gong", "工公共功供攻宫"),
    ("gou", "够狗构购沟"),
    ("gu", "古故顾谷骨固鼓雇"),
    ("gua", "挂瓜刮"),
    ("guan", "关管观官馆惯"),
    ("guang", "光广"),
    ("gui", "贵归规鬼柜"),
    ("guo", "过国果锅"),
    ("hai", "还海孩害"),
    ("han", "汉含寒喊汗"),
    ("hang", "行航"),
    ("hao", "好号耗豪"),
    ("he", "和合河何喝核"),
    ("hei", "黑"),
    ("hen", "很恨狠"),
    ("heng", "横恒衡"),
    ("hong", "红洪宏"),
    ("hou", "后候厚猴"),
    ("hu", "护户呼湖虎互胡"),
    ("hua", "化话花画划华"),
    ("huai", "坏怀"),
    ("huan", "还换环欢缓"),
    ("huang", "黄皇慌"),
    ("hui", "会回汇灰挥毁"),
    ("hun", "混婚魂"),
    ("huo", "或活火货获伙"),
    ("ji", "及机级记技基集极急几计际既季"),
    ("jia", "加家价假架甲"),
    ("jian", "见件间建简检减坚键"),
    ("jiang", "将讲江奖降"),
    ("jiao", "教叫交角脚较"),
    ("jie", "接界结解介街节"),
    ("jin", "今进金近仅紧尽"),
    ("jing", "经京静精景境警"),
    ("jiu", "就旧九酒久救"),
    ("ju", "局据居举具句"),
    ("jue", "决觉绝"),
    ("kai", "开凯"),
    ("kan", "看刊砍"),
    ("kang", "抗康"),
    ("kao", "考靠烤"),
    ("ke", "可课科客刻克"),
    ("ken", "肯啃"),
    ("keng", "坑"),
    ("kong", "空控恐孔"),
    ("kou", "口扣"),
    ("ku", "苦库哭裤"),
    ("kuai", "快块"),
    ("kuan", "宽款"),
    ("kuang", "况矿框"),
    ("kui", "亏愧"),
    ("kun", "困昆"),
    ("kuo", "扩括"),
    ("la", "拉啦"),
    ("lai", "来赖"),
    ("lan", "蓝兰烂拦栏"),
    ("lang", "浪狼朗"),
    ("lao", "老劳"),
    ("le", "乐了"),
    ("lei", "类累雷泪"),
    ("leng", "冷"),
    ("li", "里理力利立历例离丽"),
    ("lian", "连联脸练恋"),
    ("liang", "两量亮良"),
    ("liao", "了料疗"),
    ("lie", "列烈裂"),
    ("lin", "林临邻"),
    ("ling", "另令领零灵"),
    ("liu", "六流留刘"),
    ("long", "龙隆笼"),
    ("lou", "楼漏"),
    ("lu", "路录陆露炉卢"),
    ("lv", "绿律旅率"),
    ("luan", "乱"),
    ("lun", "论轮"),
    ("luo", "落罗络"),
    ("ma", "吗马妈码骂"),
    ("mai", "买卖麦埋"),
    ("man", "慢满曼"),
    ("mang", "忙盲"),
    ("mao", "毛冒猫帽"),
    ("mei", "没每美妹煤梅"),
    ("men", "门们闷"),
    ("meng", "梦猛蒙"),
    ("mi", "米密迷秘"),
    ("mian", "面免棉"),
    ("miao", "妙苗描"),
    ("mie", "灭"),
    ("min", "民敏"),
    ("ming", "名明命"),
    ("mo", "模末默磨魔莫"),
    ("mou", "某谋"),
    ("mu", "母目木幕姆牧慕"),
    ("na", "那拿哪纳"),
    ("nai", "奶耐"),
    ("nan", "难南男"),
    ("nao", "脑闹"),
    ("ne", "呢"),
    ("nei", "内"),
    ("neng", "能"),
    ("ni", "你尼泥逆"),
    ("nian", "年念"),
    ("niang", "娘"),
    ("niao", "鸟尿"),
    ("nin", "您"),
    ("ning", "宁"),
    ("niu", "牛纽扭"),
    ("nong", "农浓弄"),
    ("nu", "努怒"),
    ("nv", "女"),
    ("nuan", "暖"),
    ("nuo", "诺挪"),
    ("o", "哦"),
    ("ou", "欧偶"),
    ("pa", "怕爬帕"),
    ("pai", "排派拍"),
    ("pan", "判盘盼"),
    ("pang", "旁胖"),
    ("pao", "跑泡炮"),
    ("pei", "配培陪"),
    ("pen", "喷盆"),
    ("peng", "朋碰棚"),
    ("pi", "皮批匹"),
    ("pian", "片篇偏"),
    ("piao", "票飘漂"),
    ("pin", "品拼贫"),
    ("ping", "平评瓶"),
    ("po", "破迫坡"),
    ("pu", "普铺朴"),
    ("qi", "起期气其七奇齐"),
    ("qian", "前钱千签浅欠"),
    ("qiang", "强墙抢枪"),
    ("qiao", "桥巧敲"),
    ("qie", "且切"),
    ("qin", "亲侵琴勤"),
    ("qing", "情请清轻青庆"),
    ("qiong", "穷"),
    ("qiu", "求球秋"),
    ("qu", "去区取曲趣"),
    ("quan", "全权圈劝"),
    ("que", "却确缺"),
    ("qun", "群"),
    ("ran", "然燃染"),
    ("rang", "让嚷"),
    ("rao", "绕扰"),
    ("re", "热惹"),
    ("ren", "人认任忍"),
    ("reng", "仍扔"),
    ("ri", "日"),
    ("rong", "容荣融"),
    ("rou", "肉柔"),
    ("ru", "如入乳"),
    ("ruan", "软"),
    ("rui", "锐"),
    ("run", "润"),
    ("ruo", "若弱"),
    ("sa", "撒洒萨"),
    ("sai", "赛塞"),
    ("san", "三散伞"),
    ("sang", "桑嗓"),
    ("sao", "扫嫂"),
    ("se", "色"),
    ("sen", "森"),
    ("sha", "沙杀刹"),
    ("shai", "晒"),
    ("shan", "山善闪衫"),
    ("shang", "上商伤尚"),
    ("shao", "少烧稍"),
    ("she", "社设蛇射舍"),
    ("shen", "身深神甚审"),
    ("sheng", "生声胜省升"),
    ("shi", "是时事实事十使市试师失世史识"),
    ("shou", "手受收首售"),
    ("shu", "书数输树属术熟"),
    ("shua", "刷耍"),
    ("shuai", "帅摔"),
    ("shuang", "双爽"),
    ("shui", "水睡谁税"),
    ("shun", "顺瞬"),
    ("shuo", "说"),
    ("si", "四死思司丝私"),
    ("song", "送松宋"),
    ("sou", "搜"),
    ("su", "速素诉宿俗苏"),
    ("suan", "算酸"),
    ("sui", "随岁虽碎"),
    ("sun", "孙损"),
    ("suo", "所锁缩"),
    ("ta", "他她它塔踏"),
    ("tai", "太台态抬"),
    ("tan", "谈弹探坦碳"),
    ("tang", "糖汤堂躺"),
    ("tao", "套逃桃讨"),
    ("te", "特"),
    ("teng", "疼腾"),
    ("ti", "体题提替"),
    ("tian", "天田甜添"),
    ("tiao", "条跳调"),
    ("tie", "铁贴"),
    ("ting", "听停挺厅"),
    ("tong", "同通统痛童"),
    ("tou", "头投透"),
    ("tu", "图土突途吐"),
    ("tuan", "团"),
    ("tui", "推退腿"),
    ("tun", "吞屯"),
    ("tuo", "拖脱托"),
    ("wa", "挖娃瓦"),
    ("wai", "外歪"),
    ("wan", "完万晚玩湾碗"),
    ("wang", "王网往忘望"),
    ("wei", "维威微围违伟尾味未位委卫胃慰唯"),
    ("wen", "问文闻温稳"),
    ("weng", "翁"),
    ("wo", "我握卧窝沃"),
    ("wu", "无五物务武屋雾乌"),
    ("xi", "西系细喜息习希洗"),
    ("xia", "下夏吓虾"),
    ("xian", "现先线县限显险鲜"),
    ("xiang", "想向相象像香项"),
    ("xiao", "小笑校消效"),
    ("xie", "写些谢鞋协"),
    ("xin", "新心信"),
    ("xing", "行性形星兴型"),
    ("xiong", "兄胸雄"),
    ("xiu", "修秀休"),
    ("xu", "需许续虚序"),
    ("xuan", "选宣悬"),
    ("xue", "学雪血"),
    ("xun", "训迅寻询"),
    ("ya", "呀压牙雅亚"),
    ("yan", "言眼演严研验烟"),
    ("yang", "样阳养洋央"),
    ("yao", "要药摇咬"),
    ("ye", "也业夜叶页"),
    ("yi", "一以已意义易衣医依伊"),
    ("yin", "因音引银印"),
    ("ying", "应英影赢营映"),
    ("yong", "用永拥勇"),
    ("you", "有又由友油右游邮尤"),
    ("yu", "与于语玉雨预鱼"),
    ("yuan", "员元原远院愿圆"),
    ("yue", "月约越乐"),
    ("yun", "运云允"),
    ("za", "杂砸"),
    ("zai", "在再载灾"),
    ("zan", "赞暂"),
    ("zang", "脏"),
    ("zao", "早造遭"),
    ("ze", "则责择泽"),
    ("zen", "怎"),
    ("zeng", "增"),
    ("zha", "扎炸查"),
    ("zhai", "宅摘窄"),
    ("zhan", "站占战展"),
    ("zhang", "长张章掌"),
    ("zhao", "找照招"),
    ("zhe", "这者着"),
    ("zhen", "真阵针震"),
    ("zheng", "正证整争政"),
    ("zhi", "只知直制指支之值职治"),
    ("zhong", "中种重终众"),
    ("zhou", "周州轴"),
    ("zhu", "主住助注竹逐"),
    ("zhuan", "转专传"),
    ("zhuang", "装状庄"),
    ("zhui", "追"),
    ("zhun", "准"),
    ("zhuo", "桌捉"),
    ("zi", "子自字资"),
    ("zong", "总宗综"),
    ("zou", "走奏"),
    ("zu", "组足族祖"),
    ("zuan", "钻"),
    ("zui", "最嘴罪"),
    ("zun", "尊遵"),
    ("zuo", "做作坐左"),
];
