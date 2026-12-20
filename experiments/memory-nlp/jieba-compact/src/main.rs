use memory_nlp::segment::{validate_tokens, SegmentToken};
use memory_nlp::{cli, Lexicon, Segmenter, Variant};

struct JiebaSeg {
    jieba: jieba_rs::Jieba,
    hmm: bool,
}

impl Segmenter for JiebaSeg {
    fn name(&self) -> &'static str {
        if self.hmm {
            "jieba-compact-hmm"
        } else {
            "jieba-compact-nohmm"
        }
    }

    fn tokenize(&self, text: &str) -> Vec<SegmentToken> {
        self.jieba
            .cut(text, self.hmm)
            .into_iter()
            .map(|t| SegmentToken {
                byte_start: t.byte_start,
                byte_end: t.byte_end,
            })
            .collect()
    }
}

fn main() {
    let code = cli::run_with(
        std::env::args().skip(1).collect(),
        Some(Variant::D),
        |lexicon, hmm| -> Result<Box<dyn Segmenter>, String> {
            let mut jieba = jieba_rs::Jieba::empty();
            for (word, freq) in &lexicon.entries {
                jieba.add_word(word, Some(*freq as usize), None);
            }
            let seg = JiebaSeg { jieba, hmm };
            let probe = seg.tokenize("测试");
            validate_tokens("测试", &probe).map_err(|e| e.to_string())?;
            Ok(Box::new(seg))
        },
    );
    let _ = std::marker::PhantomData::<Lexicon>;
    std::process::exit(code);
}
