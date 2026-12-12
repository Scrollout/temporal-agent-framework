//! Pure token, `runId`, and header rules (spec 002, T037; research.md R4).
//!
//! These functions have no I/O and no async code, so Kani can check them for all inputs up to a
//! bound (P-FN-03, P-FN-04). The token API (`tokens`) and the model proxy (`proxy`) call them.
//! Proofs: the `proofs` module below, only under `cargo kani`. Seeded defects:
//! `tools/verification/mutants/kani.yaml`.

use axum::http::HeaderValue;
use base64::Engine;
/// Kani mutant (spec 002, T036): the token uses the standard alphabet (`+`, `/`).
#[cfg(kani_mutant = "token-standard-alphabet")]
use base64::engine::general_purpose::STANDARD_NO_PAD as TOKEN_ENGINE;
#[cfg(not(kani_mutant = "token-standard-alphabet"))]
use base64::engine::general_purpose::URL_SAFE_NO_PAD as TOKEN_ENGINE;

/// Prefix of run tokens. Telemetry redaction matches it.
pub(crate) const TOKEN_PREFIX: &str = "rtk_";
/// Random bytes per token: 32 bytes = 256 bits → 43 base64url characters.
pub(crate) const TOKEN_BYTES: usize = 32;
/// Longest accepted `runId`.
pub(crate) const MAX_RUN_ID_LEN: usize = 256;

/// The token string of `bytes`: `rtk_` + base64url (no padding).
pub(crate) fn format_token(bytes: &[u8; TOKEN_BYTES]) -> String {
    let mut token = String::with_capacity(TOKEN_PREFIX.len() + 43);
    token.push_str(TOKEN_PREFIX);
    TOKEN_ENGINE.encode_string(bytes, &mut token);
    token
}

/// A `runId` is valid if it holds a non-whitespace character and has at most
/// [`MAX_RUN_ID_LEN`] bytes.
#[cfg(not(any(kani_mutant = "run-id-no-trim", kani_mutant = "run-id-length")))]
pub(crate) fn run_id_is_valid(run_id: &str) -> bool {
    !run_id.trim().is_empty() && run_id.len() <= MAX_RUN_ID_LEN
}

/// Kani mutant (spec 002, T036): a whitespace-only `runId` is valid.
#[cfg(kani_mutant = "run-id-no-trim")]
pub(crate) fn run_id_is_valid(run_id: &str) -> bool {
    !run_id.is_empty() && run_id.len() <= MAX_RUN_ID_LEN
}

/// Kani mutant (spec 002, T036): a `runId` of one byte over the limit is valid.
#[cfg(kani_mutant = "run-id-length")]
pub(crate) fn run_id_is_valid(run_id: &str) -> bool {
    !run_id.trim().is_empty() && run_id.len() <= MAX_RUN_ID_LEN + 1
}

/// The run token of the `x-api-key` header: its text, if the header is set, visible ASCII, and
/// not empty. The proxy checks the token in the database; it never logs or returns it.
pub(crate) fn header_token(value: Option<&HeaderValue>) -> Option<&str> {
    value.and_then(|v| token_text(v.as_bytes()))
}

/// The bytes as text if they are not empty and each is visible ASCII or a tab: the bytes that
/// `HeaderValue::to_str` accepts (test `token_text_accepts_what_to_str_accepts`).
#[cfg(not(any(
    kani_mutant = "header-empty-token",
    kani_mutant = "token-text-last-byte"
)))]
pub(crate) fn token_text(bytes: &[u8]) -> Option<&str> {
    if bytes.is_empty() || !bytes.iter().all(|b| *b == b'\t' || (32..127).contains(b)) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

/// Kani mutant (spec 002, T078; P-FN-04): reads the last byte before the empty check. Same result as
/// `token_text` on each non-empty value, but an empty value overflows `len - 1` and reads out of bounds.
#[cfg(kani_mutant = "token-text-last-byte")]
pub(crate) fn token_text(bytes: &[u8]) -> Option<&str> {
    if bytes[bytes.len() - 1] == 0
        || bytes.is_empty()
        || !bytes.iter().all(|b| *b == b'\t' || (32..127).contains(b))
    {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

/// Kani mutant (spec 002, T036): an empty header value is a token.
#[cfg(kani_mutant = "header-empty-token")]
pub(crate) fn token_text(bytes: &[u8]) -> Option<&str> {
    if !bytes.iter().all(|b| *b == b'\t' || (32..127).contains(b)) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_format_is_prefix_and_43_base64url_characters() {
        let token = format_token(&[0; TOKEN_BYTES]);
        assert_eq!(token, format!("rtk_{}", "A".repeat(43)));
        let token = format_token(&[0xfb; TOKEN_BYTES]);
        assert!(token[TOKEN_PREFIX.len()..].contains(['-', '_']), "{token}");
    }

    #[test]
    fn header_token_rules() {
        assert_eq!(header_token(None), None);
        assert_eq!(header_token(Some(&HeaderValue::from_static(""))), None);
        assert_eq!(
            header_token(Some(&HeaderValue::from_static("rtk_a"))),
            Some("rtk_a")
        );
        let opaque = HeaderValue::from_bytes(b"\xfa").expect("header value");
        assert_eq!(header_token(Some(&opaque)), None);
    }

    #[test]
    fn token_text_accepts_what_to_str_accepts() {
        // Each byte value alone, and with a visible prefix: the same answer as `to_str`.
        for b in 0..=255u8 {
            for bytes in [vec![b], vec![b'r', b]] {
                let Ok(value) = HeaderValue::from_bytes(&bytes) else {
                    continue;
                };
                let expected = value.to_str().ok().filter(|t| !t.is_empty());
                assert_eq!(token_text(&bytes), expected, "byte {b:#04x}");
            }
        }
    }
}

// Bounded exhaustive test of `format_token` (spec 002, P-FN-03, P-FN-04): Kani does not fit its
// budget.
#[cfg(test)]
#[path = "validate_exhaustive.rs"]
mod exhaustive;

// Kani proofs (spec 002, P-FN-03, P-FN-04). Only `cargo kani` builds them.
#[cfg(kani)]
mod proofs {
    //! Each harness checks all inputs up to a bound in bytes (P-FN-04: no panic, no overflow,
    //! no out-of-bounds access). The bound comes from `tools/verification/bounds.yaml`
    //! (`kani_input_bytes`): the Kani runner sets `KANI_INPUT_BYTES_<HARNESS>` at build time.
    //! Without the variable, the bound of profile `pr` applies.

    use super::*;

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

    /// Input bound of the `runId` harnesses (bytes). Profile pr: 8, full: 16 (bounds.yaml has the
    /// reason for the bound below research.md R4).
    const TOKEN_VALIDATION_BYTES: usize =
        bound(option_env!("KANI_INPUT_BYTES_TOKEN_VALIDATION"), 8);
    /// Input bound of the header harness (bytes). Profile pr: 8, full: 16 (bounds.yaml has the
    /// reason for the bound below research.md R4).
    const HEADER_BYTES: usize = bound(option_env!("KANI_INPUT_BYTES_HEADER_EXTRACTION"), 8);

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

    fn is_base64url(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
    }

    /// Symbolic random bytes of the token harness: the first `TOKEN_FORMAT_BYTES` of the 32 are
    /// any value; the rest is `0xfb` (it encodes to `-`, `_`, and letters). Profile pr: 3, full: 32.
    const TOKEN_FORMAT_BYTES: usize = bound(option_env!("KANI_INPUT_BYTES_TOKEN_FORMAT"), 3);

    /// P-FN-03: each token has the `rtk_` prefix and exactly 43 base64url characters. Base64
    /// maps each 3-byte group on its own: any first group gives each of the 64 values at each
    /// position of a group. At the full bound all 32 bytes are any value.
    #[kani::proof]
    #[kani::unwind(50)]
    fn token_format_is_well_formed() {
        let mut bytes = [0xfb; TOKEN_BYTES];
        for b in bytes.iter_mut().take(TOKEN_FORMAT_BYTES) {
            *b = kani::any();
        }
        let token = format_token(&bytes);
        assert!(token.starts_with(TOKEN_PREFIX));
        assert!(token.len() == TOKEN_PREFIX.len() + 43);
        assert!(
            token.as_bytes()[TOKEN_PREFIX.len()..]
                .iter()
                .all(|b| is_base64url(*b))
        );
    }

    /// P-FN-03: an accepted `runId` holds a non-whitespace character; a `runId` with one is
    /// accepted (all `runId` up to the bound, below the length limit).
    #[kani::proof]
    fn run_id_accepts_only_non_blank_values() {
        let mut buf = [0u8; TOKEN_VALIDATION_BYTES];
        let run_id = any_str(&mut buf);
        let non_blank = run_id.chars().any(|c| !c.is_whitespace());
        assert!(run_id_is_valid(run_id) == (non_blank && run_id.len() <= MAX_RUN_ID_LEN));
    }

    /// P-FN-03: the length limit. A `runId` of `MAX_RUN_ID_LEN + 1 - bound` to `MAX_RUN_ID_LEN + 1`
    /// bytes (a fixed text, then any UTF-8 tail) is valid if and only if it has at most
    /// `MAX_RUN_ID_LEN` bytes. The range includes the limit and one byte over it at each bound.
    #[kani::proof]
    fn run_id_length_limit() {
        const HEAD: usize = MAX_RUN_ID_LEN + 1 - TOKEN_VALIDATION_BYTES;
        let mut tail = [0u8; TOKEN_VALIDATION_BYTES];
        let tail = any_str(&mut tail);
        let mut buf = [b'r'; HEAD + TOKEN_VALIDATION_BYTES];
        buf[HEAD..HEAD + tail.len()].copy_from_slice(tail.as_bytes());
        // SAFETY: ASCII followed by a `str` is valid UTF-8.
        let run_id = unsafe { core::str::from_utf8_unchecked(&buf[..HEAD + tail.len()]) };
        assert!(run_id_is_valid(run_id) == (run_id.len() <= MAX_RUN_ID_LEN));
    }

    /// P-FN-03, P-FN-04: the header token is the header text itself, not empty, and visible
    /// ASCII; any other value gives no token (all byte strings up to the bound). `header_token`
    /// passes the header bytes to `token_text`.
    #[kani::proof]
    fn header_token_accepts_only_non_empty_visible_ascii() {
        assert!(header_token(None).is_none());
        let bytes: [u8; HEADER_BYTES] = kani::any();
        let len: usize = kani::any_where(|len| *len <= HEADER_BYTES);
        let raw = &bytes[..len];
        let visible = raw.iter().all(|b| *b == b'\t' || (32..127).contains(b));
        match token_text(raw) {
            Some(token) => {
                assert!(!token.is_empty() && visible);
                assert!(token.as_bytes() == raw);
            }
            None => assert!(raw.is_empty() || !visible),
        }
    }
}
