use memory_nlp::segment::{validate_tokens, SegmentToken};
use memory_nlp::{cli, Lexicon, Segmenter, Variant};

struct JiebaSeg {
    jieba: jieba_rs::Jieba,
    hmm: bool,
}

impl Segmenter for JiebaSeg {
    fn name(&self) -> &'static str {
        if self.hmm {
            "jieba-full-hmm"
        } else {
            "jieba-full-nohmm"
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

fn dict_hit() -> i32 {
    use std::io::BufRead;
    let jieba = jieba_rs::Jieba::new();
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(word) = line else {
            return 2;
        };
        let word = word.trim_end_matches('\r').to_string();
        if word.is_empty() {
            continue;
        }
        println!("{}\t{}", word, jieba.has_word(&word));
    }
    0
}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.first().map(String::as_str) == Some("dict-hit") {
        std::process::exit(dict_hit());
    }
    let code = cli::run_with(
        raw_args,
        Some(Variant::E),
        |lexicon, hmm| -> Result<Box<dyn Segmenter>, String> {
            let mut jieba = jieba_rs::Jieba::new();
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
