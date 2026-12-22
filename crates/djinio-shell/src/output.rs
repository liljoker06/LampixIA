//! What a command prints, as plain text: colour codes left out, progress bars reduced to
//! their last state, and only its beginning and its end kept when there is a lot.

use std::collections::VecDeque;

/// The beginning kept: the first error of a build is often there.
const HEAD_BYTES: usize = 64 * 1024;
/// The end kept: how it ended is there.
const TAIL_BYTES: usize = 256 * 1024;
/// A line without an end is cut: one line of minified code could take everything.
const MAX_LINE: usize = 4_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stream {
    Out,
    Err,
}

/// Some bytes a command printed, on one of its two outputs.
#[derive(Debug)]
pub struct Chunk {
    stream: Stream,
    bytes: Vec<u8>,
}

impl Chunk {
    pub(crate) fn new(stream: Stream, bytes: &[u8]) -> Self {
        Self { stream, bytes: bytes.to_vec() }
    }
}

/// The two outputs of a command, in the order their lines came.
#[derive(Debug, Default)]
pub struct Output {
    head: String,
    head_lines: usize,
    head_full: bool,
    tail: VecDeque<String>,
    tail_bytes: usize,
    /// Lines that neither the beginning nor the end holds.
    lost_lines: usize,
    address: Option<String>,
    out: Line,
    err: Line,
}

impl Output {
    pub fn push(&mut self, chunk: &Chunk) {
        let Chunk { stream, bytes } = chunk;
        let mut line = std::mem::take(match stream {
            Stream::Out => &mut self.out,
            Stream::Err => &mut self.err,
        });
        line.push(bytes, |text| self.add(text));
        match stream {
            Stream::Out => self.out = line,
            Stream::Err => self.err = line,
        }
    }

    /// The command ended: a last line without its end counts too.
    pub fn close(&mut self) {
        for mut line in [std::mem::take(&mut self.out), std::mem::take(&mut self.err)] {
            line.text.push_str(&decode(&std::mem::take(&mut line.partial)));
            if !line.text.is_empty() {
                self.add(line.text);
            }
        }
    }

    fn add(&mut self, mut line: String) {
        if self.address.is_none() {
            self.address = local_address(&line);
        }
        line.push('\n');
        if !self.head_full && self.head.len() + line.len() <= HEAD_BYTES {
            self.head.push_str(&line);
            self.head_lines += 1;
            return;
        }
        self.head_full = true;
        self.tail_bytes += line.len();
        self.tail.push_back(line);
        while self.tail_bytes > TAIL_BYTES
            && let Some(first) = self.tail.pop_front()
        {
            self.tail_bytes -= first.len();
            self.lost_lines += 1;
        }
    }

    /// Nothing worth reading so far.
    pub fn is_empty(&self) -> bool {
        self.lines() == 0 && self.pending().is_empty()
    }

    /// How many whole lines it printed so far.
    pub fn lines(&self) -> usize {
        self.head_lines + self.lost_lines + self.tail.len()
    }

    /// The address on this computer it told of first: that of the server it started, usually.
    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }

    /// The last `max` bytes at most, from the start of a line, and whether some came before.
    pub fn end(&self, max: usize) -> (String, bool) {
        let mut text = self.pending();
        let mut lines = self.tail.iter().rev().map(String::as_str).chain(if self.lost_lines == 0 {
            self.head.split_inclusive('\n').rev().collect()
        } else {
            Vec::new()
        });
        let mut cut = self.lost_lines > 0;
        let mut kept = Vec::new();
        let mut room = max.saturating_sub(text.len());
        for line in lines.by_ref() {
            if line.len() > room {
                cut = true;
                break;
            }
            room -= line.len();
            kept.push(line);
        }
        let end: String = kept.into_iter().rev().collect();
        text.insert_str(0, &end);
        (text.trim_end().to_owned(), cut)
    }

    /// Everything in `max` bytes: when it is longer, its beginning and mostly its end, with
    /// how much is missing between them.
    pub fn for_model(&self, max: usize) -> String {
        let (all, cut) = self.end(max);
        if !cut {
            return all;
        }
        let mut start = String::new();
        for line in self.head.split_inclusive('\n') {
            if start.len() + line.len() > max / 4 {
                break;
            }
            start.push_str(line);
        }
        let (end, _) = self.end(max - max / 4);
        let lines = |text: &str| text.lines().count();
        let total = self.lines() + lines(&self.pending());
        let missing = total.saturating_sub(lines(&start) + lines(&end));
        format!("{start}[... {missing} lines not shown ...]\n{end}")
    }

    /// What came after its first `seen` lines, in `max` bytes: when it is longer, its end, with
    /// how much is missing before it.
    pub fn since(&self, seen: usize, max: usize) -> String {
        let pending = self.pending();
        let mut room = max.saturating_sub(pending.len());
        let mut missing = self.lines().saturating_sub(seen);
        let mut kept = Vec::new();
        let head = if self.lost_lines == 0 { self.head.as_str() } else { "" };
        for line in self.tail.iter().rev().map(String::as_str).chain(head.split_inclusive('\n').rev()) {
            if missing == 0 || line.len() > room {
                break;
            }
            missing -= 1;
            room -= line.len();
            kept.push(line);
        }
        let mut text = if missing > 0 { format!("[... {missing} lines not shown ...]\n") } else { String::new() };
        text.extend(kept.into_iter().rev());
        text.push_str(&pending);
        text.trim_end().to_owned()
    }

    /// The lines still being written.
    fn pending(&self) -> String {
        [&self.out.text, &self.err.text].into_iter().filter(|text| !text.is_empty()).cloned().collect::<Vec<_>>().join("\n")
    }
}

/// The first address of a web server on this computer that `line` holds, as a browser opens it.
fn local_address(line: &str) -> Option<String> {
    const HOSTS: [&str; 5] = ["localhost", "127.0.0.1", "0.0.0.0", "[::1]", "[::]"];
    let schemes = ["http://", "https://"];
    let mut found: Vec<_> = schemes.iter().flat_map(|scheme| line.match_indices(scheme)).collect();
    found.sort_unstable();
    found.into_iter().find_map(|(at, scheme)| {
        let rest = &line[at + scheme.len()..];
        let host = HOSTS.into_iter().find(|host| rest.starts_with(host))?;
        let rest = rest[host.len()..].strip_prefix(':')?;
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let port: u16 = rest[..digits].parse().ok().filter(|port| *port > 0)?;
        let path = Some(&rest[digits..]).filter(|path| path.starts_with('/')).unwrap_or_default();
        let end = path.find(|c: char| c.is_whitespace() || c.is_control() || "\"'`<>()[]{}|\\^".contains(c));
        let path = path[..end.unwrap_or(path.len())].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        // Listening everywhere: a browser needs a name.
        let host = if matches!(host, "0.0.0.0" | "[::]") { "localhost" } else { host };
        Some(format!("{scheme}{host}:{port}{path}")).filter(|address| address.len() <= 300)
    })
}

/// The line one of the outputs is writing.
#[derive(Debug, Default)]
struct Line {
    text: String,
    /// The bytes of a character whose rest has not come yet.
    partial: Vec<u8>,
    escape: Escape,
    /// A carriage return came: what follows writes over the line, unless it ends it.
    rewind: bool,
}

/// Where we are in a terminal code (colours, cursor moves, window titles).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Escape {
    #[default]
    None,
    Started,
    /// `ESC [`, up to a letter.
    Control,
    /// `ESC ]`, up to a bell or `ESC \`.
    Title,
}

impl Line {
    fn push(&mut self, bytes: &[u8], mut done: impl FnMut(String)) {
        let mut bytes = [std::mem::take(&mut self.partial), bytes.to_vec()].concat();
        // The start of a character at the very end waits for its rest.
        if let Err(error) = std::str::from_utf8(&bytes)
            && error.error_len().is_none()
        {
            self.partial = bytes.split_off(error.valid_up_to());
        }
        for c in decode(&bytes).chars() {
            self.write(c, &mut done);
        }
    }

    fn write(&mut self, c: char, done: &mut impl FnMut(String)) {
        match (self.escape, c) {
            (Escape::None, '\x1b') => self.escape = Escape::Started,
            (Escape::None, _) => self.print(c, done),
            (Escape::Started, '[') => self.escape = Escape::Control,
            (Escape::Started, ']') => self.escape = Escape::Title,
            (Escape::Started, _) => self.escape = Escape::None,
            (Escape::Control, '\x40'..='\x7e') | (Escape::Title, '\x07') => self.escape = Escape::None,
            (Escape::Title, '\x1b') => self.escape = Escape::Started,
            // A code never spans lines: this one was broken.
            (_, '\n') => {
                self.escape = Escape::None;
                self.print(c, done);
            }
            _ => {}
        }
    }

    fn print(&mut self, c: char, done: &mut impl FnMut(String)) {
        match c {
            '\n' => {
                self.rewind = false;
                done(std::mem::take(&mut self.text));
            }
            '\r' => self.rewind = true,
            '\x08' => {
                self.text.pop();
            }
            c if c.is_control() && c != '\t' => {}
            c => {
                if std::mem::take(&mut self.rewind) {
                    self.text.clear();
                }
                if self.text.len() < MAX_LINE {
                    self.text.push(c);
                } else if !self.text.ends_with('…') {
                    self.text.push('…');
                }
            }
        }
    }
}

/// The text of `bytes`: UTF-8, except where they are not. On Windows, the shell and older
/// programs write accents in the system's own code page.
fn decode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            text.push_str(&legacy(chunk.invalid()));
        }
    }
    text
}

#[cfg(windows)]
fn legacy(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};

    let mut wide = [0u16; 8];
    // SAFETY: both buffers are given with their length; an invalid chunk is 3 bytes at most.
    let count = unsafe {
        MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), wide.len() as i32)
    };
    match usize::try_from(count) {
        Ok(count @ 1..) => String::from_utf16_lossy(&wide[..count]),
        _ => '\u{fffd}'.into(),
    }
}

#[cfg(not(windows))]
fn legacy(_: &[u8]) -> String {
    '\u{fffd}'.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(parts: &[&[u8]]) -> Output {
        let mut output = Output::default();
        for part in parts {
            output.push(&Chunk::new(Stream::Out, part));
        }
        output
    }

    #[test]
    fn colours_titles_and_progress_bars_are_left_out() {
        let text = output(&[b"\x1b[1m\x1b[32mok\x1b[0m\r\n", b"\x1b]0;title\x07done\n", b" 10%\r 50%\r100%\n"]);
        assert_eq!(text.end(1_000), ("ok\ndone\n100%".into(), false));
        // A code cut between two reads.
        assert_eq!(output(&[b"a\x1b[3", b"1mb\n"]).end(100).0, "ab");
    }

    #[test]
    fn characters_cut_between_two_reads_are_whole() {
        let bytes = "é€\n".as_bytes();
        for cut in 0..bytes.len() {
            assert_eq!(output(&[&bytes[..cut], &bytes[cut..]]).end(100).0, "é€");
        }
        // Not UTF-8: read as the system's code page or replaced, and the rest still shows.
        let old = output(&[b"\x82 ok\n"]).end(100).0;
        assert!(old.ends_with(" ok") && old.chars().count() == 4, "{old}");
    }

    #[test]
    fn a_line_being_written_shows_already() {
        let mut both = output(&[b"tests ..."]);
        both.push(&Chunk::new(Stream::Err, b"warning\n"));
        assert_eq!(both.end(100).0, "warning\ntests ...");
        both.close();
        assert_eq!(both.end(100).0, "warning\ntests ...");
        assert_eq!(both.for_model(100), "warning\ntests ...");
    }

    #[test]
    fn a_long_output_keeps_its_beginning_and_its_end() {
        let mut long = Output::default();
        for i in 0..100_000 {
            long.push(&Chunk::new(Stream::Out, format!("line {i}\n").as_bytes()));
        }
        let text = long.for_model(4_000);
        assert!(text.len() < 4_200, "{}", text.len());
        assert!(text.starts_with("line 0\nline 1\n") && text.ends_with("line 99998\nline 99999"), "{text}");
        let shown = text.lines().count() - 1;
        assert!(text.contains(&format!("[... {} lines not shown ...]", 100_000 - shown)), "{text}");
        assert!(long.head.len() <= HEAD_BYTES && long.tail_bytes <= TAIL_BYTES);

        assert_eq!(long.lines(), 100_000);
        assert_eq!(long.since(99_998, 1_000), "line 99998\nline 99999");
        let recent = long.since(1_000, 100);
        assert!(recent.starts_with("[... 98") && recent.ends_with("line 99999"), "{recent}");
        assert_eq!(long.since(100_000, 1_000), "");

        let (end, cut) = long.end(50);
        assert!(cut && end.ends_with("line 99999") && end.starts_with("line 999"), "{end}");
        let endless = "x".repeat(50_000);
        assert!(output(&[endless.as_bytes(), b"\n"]).end(100_000).0.chars().count() <= MAX_LINE + 1);
    }

    #[test]
    fn tells_what_is_new() {
        let mut text = output(&[b"one\ntwo\nthr"]);
        assert_eq!((text.lines(), text.since(0, 100).as_str()), (2, "one\ntwo\nthr"));
        assert_eq!(text.since(1, 100), "two\nthr");
        // A line being written counts as new until it is whole.
        assert_eq!(text.since(2, 100), "thr");
        text.push(&Chunk::new(Stream::Out, b"ee\n"));
        assert_eq!(text.since(2, 100), "three");
        assert_eq!(text.since(3, 100), "");
        assert_eq!(text.since(0, 7), "[... 2 lines not shown ...]\nthree");
    }

    #[test]
    fn finds_the_address_of_a_local_server() {
        let found = |line: &str| local_address(line);
        for (line, address) in [
            ("  ➜  Local:   http://localhost:5173/", "http://localhost:5173/"),
            ("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ...", "http://localhost:8000/"),
            (" * Running on http://127.0.0.1:5000.", "http://127.0.0.1:5000"),
            ("see https://vite.dev/config, then http://[::1]:3000/a/b?c=1, ok", "http://[::1]:3000/a/b?c=1"),
            ("listening on https://localhost:8443", "https://localhost:8443"),
        ] {
            assert_eq!(found(line).as_deref(), Some(address), "{line}");
        }
        for line in ["http://localhost/", "http://localhost:/", "http://example.org:80/", "http://localhost.evil.org:80", "http://127.0.0.1:99999/", "localhost:3000"] {
            assert_eq!(found(line), None, "{line}");
        }
        // The colours a server writes inside its address don't break it.
        let vite = output(&[b"  \x1b[32m->\x1b[39m  Local: \x1b[36mhttp://localhost:\x1b[1m5173\x1b[22m/\x1b[39m\n"]);
        assert_eq!(vite.address(), Some("http://localhost:5173/"));
    }

    #[test]
    fn nothing_printed_is_an_empty_text() {
        assert_eq!(output(&[]).end(100), (String::new(), false));
        assert_eq!(output(&[b"\n\n"]).for_model(100), "");
    }
}
