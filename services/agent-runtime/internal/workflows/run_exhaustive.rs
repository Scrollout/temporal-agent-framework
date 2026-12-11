//! Bounded exhaustive test of `sanitize_reason` (spec 002, User Story 3, P-FN-02, P-FN-04).
//!
//! Kani cannot check `sanitize_reason` within the pr budget, even at a 1-byte message
//! (`tools/verification/kani.yaml`, check `kani-sanitize-reason`, `blocked`). This test checks
//! the same property as the Kani harnesses, for every raw message of up to `n` symbols over a
//! small alphabet. It is not a proof for all inputs: `tools/verification/properties.yaml` records
//! the status `bounded`, with the alphabet and the bound.
//!
//! - Alphabet ([`SYMBOLS`]): the letters of the markers, one other letter, a digit, a space, a
//!   tab, a non-ASCII space (U+3000), a non-ASCII letter, and each marker as one symbol.
//! - Labels ([`labels`]): both reason labels of the workflow, and a label of
//!   `MAX_FAILURE_REASON_CHARS - 4` characters, so that the cut applies.
//! - Bound: `EXHAUSTIVE_LENGTH_SANITIZE_REASON` (set by `tools/verification/exhaustive_check.py`
//!   from `tools/verification/bounds.yaml`, `exhaustive_length.sanitize_reason`). Unset: the pr
//!   bound.
//! - Property: no reason holds `rtk_` or `sk-ant-`; each reason has at most
//!   `MAX_FAILURE_REASON_CHARS` characters and starts with its label, or with the cut label.
//!   No call panics.
//! - Seeded defects: `kani_mutant = "sanitize-reason-no-sk-ant"` and
//!   `kani_mutant = "sanitize-reason-no-truncate"` (`tools/verification/mutants/exhaustive.yaml`).

use super::{EXECUTE_TEXT, ISSUE_TOKEN_TEXT, MAX_FAILURE_REASON_CHARS, sanitize_reason};

/// The alphabet of the raw message. One symbol is one character, or one marker.
const SYMBOLS: [&str; 16] = [
    "r", "t", "k", "_", "s", "-", "a", "n", "x", "7", " ", "\t", "\u{3000}", "é", "rtk_", "sk-ant-",
];

/// The pr bound (symbols), if `EXHAUSTIVE_LENGTH_SANITIZE_REASON` is unset.
const PR_LENGTH: usize = 4;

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

/// The labels: both workflow labels, and a label of `MAX_FAILURE_REASON_CHARS - 4` characters: a
/// raw message of 3 or more characters makes the reason too long, so the cut applies.
fn labels() -> Vec<String> {
    vec![
        ISSUE_TOKEN_TEXT.to_owned(),
        EXECUTE_TEXT.to_owned(),
        "w".repeat(MAX_FAILURE_REASON_CHARS - 4),
    ]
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

/// P-FN-02, P-FN-04: each reason hides each marker and keeps the length limit, for every raw
/// message up to the bound and each label.
#[test]
fn sanitize_reason_hides_markers_and_cuts_up_to_the_bound() {
    let max = length("SANITIZE_REASON", PR_LENGTH);
    let labels = labels();
    let count = each_string(&SYMBOLS, max, |raw| {
        for what in &labels {
            let reason = sanitize_reason(what, raw);
            let fail = |why: &str| -> ! {
                panic!(
                    "{why}; label of {} characters, raw message (escaped hex): {}",
                    what.chars().count(),
                    hex(raw)
                )
            };
            if reason.contains("rtk_") || reason.contains("sk-ant-") {
                fail("a secret marker is in the reason");
            }
            if reason.chars().count() > MAX_FAILURE_REASON_CHARS {
                fail("the reason is over the limit");
            }
            let kept = what
                .chars()
                .take(MAX_FAILURE_REASON_CHARS - 3)
                .collect::<String>();
            if !reason.starts_with(&kept) {
                fail("the reason does not start with its label");
            }
        }
    });
    println!(
        "exhaustive sanitize_reason: {count} raw messages, up to {max} symbols of {}, {} labels",
        SYMBOLS.len(),
        labels.len()
    );
}
