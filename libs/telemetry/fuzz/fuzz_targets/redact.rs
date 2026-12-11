//! Fuzz target: `redact` never panics and leaves no API key or run token that stands as
//! its own word. Idempotence is not checked here: on random quotes the JSON heuristic can
//! pair them differently after a replacement (the property test checks it on plain text).
#![no_main]

use libfuzzer_sys::fuzz_target;
use telemetry::redact;

/// Words as `redact` sees them: runs of `[A-Za-z0-9_\-+/=.]`.
fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !(c.is_ascii_alphanumeric() || "_-+/=.".contains(c)))
}

fn is_secret(word: &str) -> bool {
    (word.starts_with("sk-ant-") && word.len() > "sk-ant-".len())
        || (word.starts_with("rtk_") && word.len() > "rtk_".len())
}

fuzz_target!(|input: &str| {
    let once = redact(input).into_owned();
    // Compare whole words: `krtk_=` is not a run token, although it contains `rtk_=`.
    for word in words(&once) {
        assert!(!is_secret(word), "kept {word:?}");
    }
});
