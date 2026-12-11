//! Kani proofs of `redact` and `is_sensitive_field` (spec 002, User Story 3, research.md R4).
//!
//! Only `cargo kani` builds this module (`#[cfg(kani)]`). Run: `task telemetry:kani`.
//! Each harness checks all UTF-8 inputs up to a bound in bytes (P-FN-04: no panic, no overflow,
//! no out-of-bounds access). The bound comes from `tools/verification/bounds.yaml`
//! (`kani_input_bytes`): the Kani runner sets `KANI_INPUT_BYTES_<HARNESS>` at build time.
//! Without the variable, the bound of profile `pr` applies.
//! Seeded defects: `tools/verification/mutants/kani.yaml`.

use super::{RUN_TOKEN_PREFIX, SENSITIVE_NAMES, is_sensitive_field, is_word, redact};

/// Parse a decimal bound at build time. A bad value stops the build.
const fn bound(value: Option<&str>, default: usize) -> usize {
    let Some(text) = value else {
        return default;
    };
    let b = text.as_bytes();
    assert!(!b.is_empty(), "empty Kani input bound");
    let mut n = 0;
    let mut i = 0;
    while i < b.len() {
        assert!(b[i].is_ascii_digit(), "Kani input bound is not a number");
        n = n * 10 + (b[i] - b'0') as usize;
        i += 1;
    }
    n
}

/// Input bound of the `redact` harness (bytes). Profile pr: 12, full: 20.
const REDACT_BYTES: usize = bound(option_env!("KANI_INPUT_BYTES_REDACT"), 12);

/// True if the first `len` bytes of `b` are valid UTF-8 (Unicode 15, Table 3-7). Cheaper for
/// Kani than `str::from_utf8`; `utf8_rule_matches_core` checks that both agree.
fn is_utf8<const N: usize>(b: &[u8; N], len: usize) -> bool {
    let (mut need, mut lo, mut hi) = (0u8, 0x80u8, 0xbfu8);
    for (k, c) in b.iter().copied().enumerate() {
        if k >= len {
            break;
        }
        if need > 0 {
            if c < lo || c > hi {
                return false;
            }
            (need, lo, hi) = (need - 1, 0x80, 0xbf);
            continue;
        }
        (need, lo, hi) = match c {
            0x00..=0x7f => (0, 0x80, 0xbf),
            0xc2..=0xdf => (1, 0x80, 0xbf),
            0xe0 => (2, 0xa0, 0xbf),
            0xe1..=0xec | 0xee..=0xef => (2, 0x80, 0xbf),
            0xed => (2, 0x80, 0x9f),
            0xf0 => (3, 0x90, 0xbf),
            0xf1..=0xf3 => (3, 0x80, 0xbf),
            0xf4 => (3, 0x80, 0x8f),
            _ => return false,
        };
    }
    need == 0
}

/// Any valid UTF-8 string of at most `N` bytes, stored in `buf`.
fn any_str<const N: usize>(buf: &mut [u8; N]) -> &str {
    *buf = kani::any();
    let len: usize = kani::any_where(|len| *len <= N);
    kani::assume(is_utf8(buf, len));
    // SAFETY: `is_utf8` holds, and `utf8_rule_matches_core` proves it equals `from_utf8`.
    unsafe { core::str::from_utf8_unchecked(&buf[..len]) }
}

/// The UTF-8 rule of `any_str` equals `str::from_utf8` (all inputs up to 4 bytes: each
/// UTF-8 sequence has at most 4 bytes).
#[kani::proof]
#[kani::unwind(6)]
fn utf8_rule_matches_core() {
    let buf: [u8; 4] = kani::any();
    let len: usize = kani::any_where(|len| *len <= 4);
    assert!(is_utf8(&buf, len) == core::str::from_utf8(&buf[..len]).is_ok());
}

/// Stub of `core::slice::memchr::memchr`: the same result, as a plain loop. The word-at-a-time
/// original is costly for Kani; `str::find` with a `char` calls it.
fn memchr_stub(x: u8, text: &[u8]) -> Option<usize> {
    text.iter().position(|b| *b == x)
}

/// `memchr_stub` equals the original for all inputs up to 8 bytes.
#[kani::proof]
#[kani::unwind(10)]
fn memchr_stub_matches_core() {
    let text: [u8; 8] = kani::any();
    let len: usize = kani::any_where(|len| *len <= 8);
    let x: u8 = kani::any();
    assert!(memchr_stub(x, &text[..len]) == core::slice::memchr::memchr(x, &text[..len]));
}

/// True if a word of `out` (a run of `is_word` bytes) starts with `sk-ant-`, or with `rtk_`
/// and one more word byte. A word is never part of a longer word, as in the fuzz target.
fn has_secret_word(out: &[u8]) -> bool {
    let mut i = 0;
    while i < out.len() {
        if is_word(out[i]) && (i == 0 || !is_word(out[i - 1])) {
            let rest = &out[i..];
            let token = RUN_TOKEN_PREFIX.len();
            if rest.starts_with(b"sk-ant-")
                || (rest.starts_with(RUN_TOKEN_PREFIX.as_bytes())
                    && rest.len() > token
                    && is_word(rest[token]))
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// P-FN-01, P-FN-04: no output word is an API key or a run token, for all inputs up to the
/// bound. An unchanged output is the input itself.
///
/// Not run by `task verify:kani` (tools/verification/kani.yaml, check `kani-redact`, `blocked`):
/// measured 2026-12-11 with Kani 0.68, even a 1-byte input needs more than 4 GiB and 5 minutes.
/// Each symbolic index makes every scanner loop unwind to the limit, and the loops nest.
/// The bounded exhaustive test `exhaustive::redact_hides_every_marker_up_to_the_bound`
/// (src/exhaustive.rs) checks the same property instead (spec 002, FR-007).
/// Stub for `is_sensitive_field` and `is_generic_secret` in the `redact` harness: any answer.
/// This over-approximates the real rule, so a proof with it holds for the real rule too.
/// `is_sensitive_field` has its own harnesses below.
fn any_answer(_: &str) -> bool {
    kani::any()
}

#[kani::proof]
#[kani::stub(core::slice::memchr::memchr, memchr_stub)]
#[kani::stub(is_sensitive_field, any_answer)]
#[kani::stub(super::is_generic_secret, any_answer)]
fn redact_keeps_no_secret_word() {
    let mut buf = [0u8; REDACT_BYTES];
    let input = any_str(&mut buf);
    let out = redact(input);
    assert!(
        !has_secret_word(out.as_bytes()),
        "redact kept an API key or a run token"
    );
    if let std::borrow::Cow::Borrowed(same) = out {
        assert!(same.as_ptr() == input.as_ptr() && same.len() == input.len());
    }
}

/// `name` with any casing, `-` for `_`, after any ASCII byte, is a sensitive field name.
fn matches_in_any_casing<const L: usize>(name: &[u8; L]) {
    let mut text = [0u8; 16];
    text[0] = kani::any_where(|b: &u8| b.is_ascii());
    for (i, b) in name.iter().enumerate() {
        text[i + 1] = match (*b, kani::any::<bool>()) {
            (b'_', true) => b'-',
            (b, true) => b.to_ascii_uppercase(),
            (b, false) => b,
        };
    }
    // SAFETY: all bytes are ASCII.
    let text = unsafe { core::str::from_utf8_unchecked(&text[..L + 1]) };
    assert!(is_sensitive_field(text));
}

/// Research.md R4: each sensitive name matches in any casing, with `-` for `_`, after any
/// ASCII prefix byte. One harness per name keeps each formula small.
macro_rules! casing_harness {
    ($($harness:ident: $name:literal),* $(,)?) => {
        $(
            #[kani::proof]
            #[kani::unwind(16)]
            fn $harness() {
                matches_in_any_casing($name);
            }
        )*

        /// The casing harnesses cover each sensitive name.
        #[kani::proof]
        #[kani::unwind(16)]
        fn casing_harnesses_cover_each_name() {
            let names: &[&[u8]] = &[$($name),*];
            assert!(names.len() == SENSITIVE_NAMES.len());
            for (name, needle) in names.iter().zip(SENSITIVE_NAMES) {
                assert!(*name == needle.as_bytes());
            }
        }
    };
}

casing_harness! {
    casing_password: b"password",
    casing_secret: b"secret",
    casing_token: b"token",
    casing_api_key: b"api_key",
    casing_apikey: b"apikey",
    casing_authorization: b"authorization",
    casing_credential: b"credential",
}
