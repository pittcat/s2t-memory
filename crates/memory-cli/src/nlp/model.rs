use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct LexiconDoc {
    #[allow(dead_code)]
    pub version: u32,
    #[allow(dead_code)]
    pub seed: u64,
    pub words: Vec<LexiconWord>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LexiconWord {
    pub word: String,
    pub freq: u64,
}
