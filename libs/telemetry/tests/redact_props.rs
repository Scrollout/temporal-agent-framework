//! Property tests of `redact`: generated secrets in generated text never survive.

use proptest::prelude::*;
use telemetry::redact;

/// A credential-shaped value: an API key, a run token, or a generic token (32+ characters).
fn secret() -> impl Strategy<Value = String> {
    prop_oneof![
        "[A-Za-z0-9_-]{16,64}".prop_map(|s| format!("sk-ant-api03-{s}")),
        "[A-Za-z0-9_-]{8,64}".prop_map(|s| format!("rtk_{s}")),
        ("[A-Za-z]{16,32}", "[0-9]{16,32}").prop_map(|(a, d)| format!("{a}{d}")),
    ]
}

/// A character that ends a word, so the secret is its own word.
fn separator() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        " ", "\n", "\t", ",", ";", "(", ")", "[", "]", "'", "\"", "<", ">",
    ])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_secret_never_survives(
        before in any::<String>(),
        open in separator(),
        secret in secret(),
        close in separator(),
        after in any::<String>(),
    ) {
        let input = format!("{before}{open}{secret}{close}{after}");
        let out = redact(&input);
        prop_assert!(!out.contains(&secret), "secret kept in: {out:?}");
    }

    #[test]
    fn a_secret_after_a_header_or_bearer_never_survives(
        prefix in prop::sample::select(vec![
            "Authorization: Bearer ", "authorization: ", "x-api-key: ", "X-Api-Key:",
            "Bearer ", "api_key=", "token=", "\"password\":\"", "\"api_key\": \"",
        ]),
        // A bare `Bearer <value>` needs 8+ characters, so prose like "bearer bonds" stays.
        value in "[A-Za-z0-9_-]{8,40}",
        after in "[ ,;\n]{1}[a-z ]{0,20}",
    ) {
        let input = format!("{prefix}{value}{after}");
        let out = redact(&input);
        prop_assert!(!out.contains(&value), "value kept in: {out:?}");
    }

    #[test]
    fn redaction_is_idempotent(input in any::<String>()) {
        let once = redact(&input).into_owned();
        let twice = redact(&once).into_owned();
        prop_assert_eq!(once, twice);
    }

    #[test]
    fn plain_prose_is_unchanged(input in "[a-z ,.!?]{0,200}") {
        prop_assume!(!input.contains("bearer"));
        let out = redact(&input);
        prop_assert_eq!(out.as_ref(), input.as_str());
    }
}

/// Found by `a_secret_after_a_header_or_bearer_never_survives`: a JSON value with no closing quote.
#[test]
fn an_unclosed_sensitive_json_value_is_redacted() {
    let out = redact("{\"password\":\"aAAAa00A\n");
    assert!(!out.contains("aAAAa00A"), "{out}");
}

// Boundary cases from mutation testing (cargo-mutants): each pins one comparison in `redact`.

#[test]
fn a_bare_run_token_prefix_is_not_a_secret() {
    assert_eq!(redact("see rtk_ here"), "see rtk_ here");
    assert_eq!(redact("see rtk_x here"), "see [REDACTED] here");
}

#[test]
fn a_sensitive_name_with_an_empty_value_is_kept() {
    assert_eq!(redact("token= next"), "token= next");
    assert_eq!(redact("token=x next"), "token=[REDACTED] next");
}

#[test]
fn a_json_name_longer_than_64_bytes_is_not_a_sensitive_field() {
    let name = format!("{}token", "a".repeat(70));
    let input = format!("{{\"{name}\":\"value\"}}");
    assert_eq!(redact(&input), input.as_str());
}

#[test]
fn whitespace_between_json_name_colon_and_value_is_skipped() {
    let out = redact("{\"password\" :  \"hunter22\"}");
    assert!(!out.contains("hunter22"), "{out}");
}

/// Found by fuzzing (`fuzz/`): a token after a second `name=` in one value segment.
#[test]
fn a_token_after_a_nested_name_is_redacted() {
    let token = format!("rtk_{}", "A".repeat(43));
    let out = redact(&format!("q=a.b={token}.c")).into_owned();
    assert_eq!(out, "q=a.b=[REDACTED].c");
    assert_eq!(redact(&out), out);
}

/// Found by fuzzing: a sensitive `name:` at the end of a `name=value` word.
#[test]
fn a_sensitive_name_after_a_value_is_redacted() {
    let out = redact("q=a.api_token: s3cret").into_owned();
    assert_eq!(out, "q=a.api_token: [REDACTED]");
    assert_eq!(redact(&out), out);
}

/// Found by fuzzing: a run token inside a sensitive JSON name.
#[test]
fn a_token_inside_a_sensitive_json_name_is_redacted() {
    let token = format!("rtk_{}", "A".repeat(43));
    let out = redact(&format!(r#"{{"{token}/token":"v"}}"#)).into_owned();
    assert_eq!(out, r#"{"[REDACTED]":"[REDACTED]"}"#);
    assert_eq!(redact(&out), out);
}

/// Found by Kani (spec 002, P-FN-01): a key or a run token glued to a letter, a digit, or
/// another word character before it. Each marker is hidden from its first byte to the end of
/// its word; the text before the marker stays.
#[test]
fn a_marker_glued_to_a_preceding_word_character_is_redacted() {
    for (input, expected) in [
        ("xsk-ant-abc", "x[REDACTED]"),
        ("key 7sk-ant-abc next", "key 7[REDACTED] next"),
        ("krtk_abc", "k[REDACTED]"),
        ("id 9rtk_abc9 next", "id 9[REDACTED] next"),
        ("x.rtk_.y", "x.[REDACTED]"),
        ("a_rtk_z", "a_[REDACTED]"),
        ("xsk-ant-", "x[REDACTED]"),
    ] {
        let out = redact(input).into_owned();
        assert_eq!(out, expected, "{input}");
        assert_eq!(redact(&out), out, "not idempotent: {input}");
    }
    // A bare run token prefix at the end of a word is no token.
    assert_eq!(redact("krtk_ next"), "krtk_ next");
}
