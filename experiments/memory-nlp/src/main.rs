use memory_nlp::{cli, LightweightSegmenter, Segmenter};

fn main() {
    let code = cli::run_with(
        std::env::args().skip(1).collect(),
        None,
        |lexicon, _hmm| -> Result<Box<dyn Segmenter>, String> {
            Ok(Box::new(LightweightSegmenter::new(lexicon.clone())))
        },
    );
    std::process::exit(code);
}
