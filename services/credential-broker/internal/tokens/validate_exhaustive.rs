//! Bounded exhaustive test of `format_token` (spec 002, User Story 3, P-FN-03, P-FN-04).
//!
//! Kani cannot check `format_token` within the pr budget, even with 3 symbolic bytes
//! (`tools/verification/kani.yaml`, check `kani-token-format`, `blocked`). This test checks the
//! same property as the Kani harness on a bounded set of inputs. It is not a proof for all
//! inputs: `tools/verification/properties.yaml` records the status `bounded`, with the bound.
//!
//! - Inputs: each value of the first `n` random bytes (256^n), with the other bytes `0xfb`
//!   (it encodes to `-`, `_`, and letters), as in the Kani harness. Base64 encodes each 3-byte
//!   group on its own, so `n = 3` gives each value of one whole group. Also each value of each
//!   single byte, with the other bytes `0x00` and then `0xff`.
//! - Bound: `EXHAUSTIVE_LENGTH_TOKEN_FORMAT` (set by `tools/verification/exhaustive_check.py`
//!   from `tools/verification/bounds.yaml`, `exhaustive_length.token_format`). Unset: the pr
//!   bound.
//! - Property: each token is `rtk_` and 43 base64url characters (`[A-Za-z0-9_-]`), and it
//!   decodes (base64url, no padding) to its bytes. No call panics.
//! - Seeded defect: `kani_mutant = "token-standard-alphabet"`
//!   (`tools/verification/mutants/exhaustive.yaml`).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use super::{TOKEN_BYTES, TOKEN_PREFIX, format_token};

/// The pr bound (bytes), if `EXHAUSTIVE_LENGTH_TOKEN_FORMAT` is unset.
const PR_LENGTH: usize = 2;

/// The bound: `EXHAUSTIVE_LENGTH_<KEY>`, else `default`. A bad value fails the test.
fn length(key: &str, default: usize) -> usize {
    match std::env::var(format!("EXHAUSTIVE_LENGTH_{key}")) {
        Ok(v) => v
            .parse()
            .unwrap_or_else(|_| panic!("EXHAUSTIVE_LENGTH_{key} is not a number")),
        Err(_) => default,
    }
}

/// Escaped hex of a failing input (FR-016a: never the raw token).
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\x{b:02x}")).collect()
}

/// Check the token of `bytes`; panic with the bytes as escaped hex.
fn check(bytes: &[u8; TOKEN_BYTES]) {
    let token = format_token(bytes);
    let body = token.strip_prefix(TOKEN_PREFIX);
    let well_formed = body.is_some_and(|b| {
        b.len() == 43
            && b.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            && URL_SAFE_NO_PAD.decode(b).is_ok_and(|d| d == bytes)
    });
    if !well_formed {
        panic!(
            "the token is not well formed; bytes (escaped hex): {}",
            hex(bytes)
        );
    }
}

/// P-FN-03, P-FN-04: each token is well formed, for each input of the bound.
#[test]
fn format_token_is_well_formed_up_to_the_bound() {
    let n = length("TOKEN_FORMAT", PR_LENGTH);
    assert!(
        n <= 4,
        "EXHAUSTIVE_LENGTH_TOKEN_FORMAT above 4 takes too long"
    );
    let mut count = 0u64;
    let mut bytes = [0xfb; TOKEN_BYTES];
    for v in 0..1u64 << (8 * n) {
        for (i, b) in bytes.iter_mut().take(n).enumerate() {
            *b = (v >> (8 * i)) as u8;
        }
        check(&bytes);
        count += 1;
    }
    for rest in [0x00, 0xff] {
        for at in 0..TOKEN_BYTES {
            let mut bytes = [rest; TOKEN_BYTES];
            for v in 0..=255u8 {
                bytes[at] = v;
                check(&bytes);
                count += 1;
            }
        }
    }
    println!("exhaustive format_token: {count} inputs, first {n} bytes any value");
}
