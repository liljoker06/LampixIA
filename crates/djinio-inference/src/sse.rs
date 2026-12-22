//! Minimal Server-Sent Events reader for OpenAI-style streams.
//!
//! Every `data:` line is treated as one payload: OpenAI-compatible servers always
//! send one JSON object per line, and some of them skip the blank line that ends
//! an event in the SSE spec.

#[derive(Debug, Default)]
pub(crate) struct SseParser {
    buffer: Vec<u8>,
}

impl SseParser {
    /// Feeds raw bytes; returns the `data:` payloads completed by this chunk.
    /// Bytes are kept until a full line arrives, so a UTF-8 character split
    /// across two chunks is decoded correctly.
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buffer.extend_from_slice(chunk);
        let mut payloads = Vec::new();
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            payloads.extend(data_of(&line));
        }
        payloads
    }

    /// Returns the last payload if the stream ended without a newline.
    pub(crate) fn finish(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.buffer);
        data_of(&rest)
    }
}

fn data_of(line: &[u8]) -> Option<String> {
    let line = String::from_utf8_lossy(line);
    let line = line.trim_end_matches(['\r', '\n']);
    let data = line.strip_prefix("data:")?;
    Some(data.strip_prefix(' ').unwrap_or(data).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_across_chunks() {
        let mut p = SseParser::default();
        assert!(p.push(b"data: {\"a\"").is_empty());
        assert_eq!(p.push(b":1}\n\ndata: [DONE]\n\n"), vec!["{\"a\":1}", "[DONE]"]);
    }

    #[test]
    fn handles_crlf_comments_and_other_fields() {
        let mut p = SseParser::default();
        let out = p.push(b": keep-alive\r\nevent: message\r\ndata:x\r\n\r\n");
        assert_eq!(out, vec!["x"]);
    }

    #[test]
    fn keeps_multibyte_characters_split_between_chunks() {
        let mut p = SseParser::default();
        let text = "data: é\n".as_bytes();
        let (a, b) = text.split_at(7); // splits inside "é"
        assert!(p.push(a).is_empty());
        assert_eq!(p.push(b), vec!["é"]);
    }

    #[test]
    fn finish_returns_trailing_payload() {
        let mut p = SseParser::default();
        assert!(p.push(b"data: last").is_empty());
        assert_eq!(p.finish().as_deref(), Some("last"));
        assert_eq!(p.finish(), None);
    }
}
