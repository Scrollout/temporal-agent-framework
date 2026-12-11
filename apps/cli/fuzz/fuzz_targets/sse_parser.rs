//! Fuzz target: the SSE parser gives the same events however the bytes are split.
//! The first input byte picks the split point; the rest is the stream.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../src/sse.rs"]
#[allow(dead_code)]
mod sse;

fuzz_target!(|input: &[u8]| {
    let Some((&split, stream)) = input.split_first() else {
        return;
    };
    let mut whole = Vec::new();
    sse::SseParser::default().push(stream, &mut whole);

    let at = usize::from(split) % (stream.len() + 1);
    let mut parts = Vec::new();
    let mut parser = sse::SseParser::default();
    parser.push(&stream[..at], &mut parts);
    parser.push(&stream[at..], &mut parts);
    assert_eq!(whole, parts, "split at {at}");

    let mut bytewise = Vec::new();
    let mut parser = sse::SseParser::default();
    for b in stream {
        parser.push(std::slice::from_ref(b), &mut bytewise);
    }
    assert_eq!(whole, bytewise, "byte by byte");
});
