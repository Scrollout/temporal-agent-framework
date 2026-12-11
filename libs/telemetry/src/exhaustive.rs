//! Bounded exhaustive test of `redact` (spec 002, User Story 3, P-FN-01, P-FN-04).
//!
//! Kani cannot check `redact` within the pr budget, even at a 1-byte input
//! (`tools/verification/kani.yaml`, check `kani-redact`, `blocked`). This test checks the same
//! property as the Kani harness, for every string of up to `n` symbols over a small alphabet.
//! It is not a proof for all inputs: `tools/verification/properties.yaml` records the status
//! `bounded`, with the alphabet and the bound.
//!
//! - Alphabet ([`SYMBOLS`]): the letters of the markers, one other letter, a digit, a space, a
//!   non-ASCII character, the bytes that the scanner branches on, each marker as one symbol, and
//!   the sensitive name `token` as one symbol.
//! - Bound: `EXHAUSTIVE_LENGTH_REDACT` (set by `tools/verification/exhaustive_check.py` from
//!   `tools/verification/bounds.yaml`, `exhaustive_length.redact`). Unset: the pr bound.
//! - Property: no output holds `sk-ant-`, or `rtk_` and a word byte (`[A-Za-z0-9_\-+/=.]`).
//!   An output that is borrowed is the input itself. No call panics.
//! - Seeded defect: `kani_mutant = "redact-no-sk-ant"` (`tools/verification/mutants/exhaustive.yaml`).

use super::{RUN_TOKEN_PREFIX, is_word, redact};

/// The alphabet. One symbol is one character, or one marker.
const SYMBOLS: [&str; 19] = [
    "r", "t", "k", "_", "s", "-", "a", "n", "x", "7", " ", "é", "=", ":", "\"", ".", "rtk_",
    "sk-ant-", "token",
];

/// The pr bound (symbols), if `EXHAUSTIVE_LENGTH_REDACT` is unset.
const PR_LENGTH: usize = 5;

/// The bound: `EXHAUSTIVE_LENGTH_<KEY>`, else `default`. A bad value fails the test.
fn length(key: &str, default: usize) -> usize {
    match std::env::var(format!("EXHAUSTIVE_LENGTH_{key}")) {
        Ok(v) => v
            .parse()
            .unwrap_or_else(|_| panic!("EXHAUSTIVE_LENGTH_{key} is not a number")),
        Err(_) => default,
    }
}

/// Call `f` with each string of 0 to `max` symbols of `symbols`. Return the number of strings.
fn each_string(symbols: &[&str], max: usize, mut f: impl FnMut(&str)) -> u64 {
    let mut count = 0;
    let mut digits: Vec<usize> = Vec::with_capacity(max);
    let mut text = String::new();
    loop {
        text.clear();
        for d in &digits {
            text.push_str(symbols[*d]);
        }
        f(&text);
        count += 1;
        // Next string: count up in base `symbols.len()`; one more symbol after the last one.
        let mut k = digits.len();
        loop {
            if k == 0 {
                if digits.len() == max {
                    return count;
                }
                digits.iter_mut().for_each(|d| *d = 0);
                digits.push(0);
                break;
            }
            k -= 1;
            digits[k] += 1;
            if digits[k] < symbols.len() {
                break;
            }
            digits[k] = 0;
        }
    }
}

/// The byte index of a key or a run token in `out`, if any: `sk-ant-`, or `rtk_` and a word byte.
fn secret_marker(out: &[u8]) -> Option<usize> {
    let token = RUN_TOKEN_PREFIX.len();
    (0..out.len()).find(|&i| {
        let rest = &out[i..];
        rest.starts_with(b"sk-ant-")
            || (rest.starts_with(RUN_TOKEN_PREFIX.as_bytes())
                && rest.get(token).is_some_and(|b| is_word(*b)))
    })
}

/// Escaped hex of a failing input (FR-016a: never the raw text).
fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("\\x{b:02x}")).collect()
}

#[test]
fn enumeration_counts_each_string_once() {
    let mut seen = std::collections::HashSet::new();
    let n = each_string(&["a", "b", "c"], 3, |s| {
        assert!(seen.insert(s.to_owned()), "{s}")
    });
    assert_eq!(n, 1 + 3 + 9 + 27);
    assert!(seen.contains("") && seen.contains("cab"));
}

#[test]
fn secret_marker_finds_each_marker() {
    assert_eq!(secret_marker(b"xsk-ant-"), Some(1));
    assert_eq!(secret_marker(b"a krtk_."), Some(3));
    assert_eq!(secret_marker(b"rtk_ rtk_"), None);
    assert_eq!(secret_marker(b"[REDACTED]"), None);
}

/// P-FN-01, P-FN-04: `redact` hides each marker in every string up to the bound.
#[test]
fn redact_hides_every_marker_up_to_the_bound() {
    let max = length("REDACT", PR_LENGTH);
    let count = each_string(&SYMBOLS, max, |input| {
        let out = redact(input);
        if let Some(i) = secret_marker(out.as_bytes()) {
            panic!(
                "redact kept a marker at byte {i}; input (escaped hex): {}",
                hex(input)
            );
        }
        if let std::borrow::Cow::Borrowed(same) = out {
            assert!(same.as_ptr() == input.as_ptr() && same.len() == input.len());
        }
    });
    println!(
        "exhaustive redact: {count} strings, up to {max} symbols of {}",
        SYMBOLS.len()
    );
}
