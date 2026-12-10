//! Server-Sent Events parser for `GET /v1/runs/{id}/events` (research.md R5).
//!
//! Follows the WHATWG event stream format: lines end with LF, CR, or CRLF; a blank line
//! dispatches the event; `data` lines are joined with LF; lines that start with `:` are
//! comments (e.g. keep-alive). Bytes may arrive split at any point, also inside a UTF-8
//! character or between CR and LF.

/// One dispatched event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event` field; `message` if absent.
    pub event: String,
    /// The `data` lines, joined with LF.
    pub data: String,
}

/// Incremental parser. Feed bytes with [`SseParser::push`].
#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    event: String,
    data: Option<String>,
    /// The previous byte was CR: an LF right after it ends no new line.
    skip_lf: bool,
}

impl SseParser {
    /// Parses `bytes` and appends each complete event to `out`.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<SseEvent>) {
        for &b in bytes {
            if std::mem::take(&mut self.skip_lf) && b == b'\n' {
                continue;
            }
            match b {
                b'\n' => self.end_line(out),
                b'\r' => {
                    self.end_line(out);
                    self.skip_lf = true;
                }
                _ => self.line.push(b),
            }
        }
    }

    fn end_line(&mut self, out: &mut Vec<SseEvent>) {
        let raw = std::mem::take(&mut self.line);
        if raw.is_empty() {
            self.dispatch(out);
            return;
        }
        let line = String::from_utf8_lossy(&raw);
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        match field {
            "event" => value.clone_into(&mut self.event),
            "data" => match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            },
            // `id` and `retry` are not needed: the CLI resumes from the last chunk `seq`.
            _ => {}
        }
    }

    fn dispatch(&mut self, out: &mut Vec<SseEvent>) {
        let event = std::mem::take(&mut self.event);
        if let Some(data) = self.data.take() {
            out.push(SseEvent {
                event: if event.is_empty() {
                    "message".to_owned()
                } else {
                    event
                },
                data,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_in_parts(parts: &[&[u8]]) -> Vec<SseEvent> {
        let mut parser = SseParser::default();
        let mut out = Vec::new();
        for part in parts {
            parser.push(part, &mut out);
        }
        out
    }

    fn ev(event: &str, data: &str) -> SseEvent {
        SseEvent {
            event: event.into(),
            data: data.into(),
        }
    }

    #[test]
    fn parses_events_with_lf_crlf_and_cr_line_ends() {
        let body = b"event: chunk\nid: 1\ndata: a\n\nevent: x\r\ndata: b\r\n\r\ndata: c\r\r";
        assert_eq!(
            parse_in_parts(&[body]),
            vec![ev("chunk", "a"), ev("x", "b"), ev("message", "c")]
        );
    }

    #[test]
    fn joins_data_lines_and_skips_comments_and_empty_events() {
        let body = b": keep-alive\n\nevent: state\n\ndata: 1\ndata:2\n\n";
        assert_eq!(parse_in_parts(&[body]), vec![ev("message", "1\n2")]);
    }

    #[test]
    fn handles_bytes_split_anywhere() {
        let body = "event: chunk\r\ndata: h\u{e9}llo\r\n\r\n".as_bytes();
        for cut in 0..body.len() {
            let (a, b) = body.split_at(cut);
            assert_eq!(
                parse_in_parts(&[a, b]),
                vec![ev("chunk", "h\u{e9}llo")],
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn an_unfinished_event_is_not_dispatched() {
        assert_eq!(parse_in_parts(&[b"event: chunk\ndata: a\n"]), vec![]);
    }
}
