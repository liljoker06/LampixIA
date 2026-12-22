//! Markdown, as models write it, cut in the blocks a page is made of.

use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// Words with their style.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    pub marks: Vec<(Range<usize>, Mark)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Bold,
    Italic,
    Strike,
    Code,
    Link(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// 1 to 6.
    Heading(u8, Rich),
    Words(Rich),
    Code(String),
    Table(Table),
    Rule,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub columns: Vec<Side>,
    pub head: Vec<Rich>,
    pub rows: Vec<Vec<Rich>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Start,
    Middle,
    End,
}

/// Markers of the items of a list of things to do.
pub const DONE: &str = "☑";
pub const TO_DO: &str = "☐";

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: Kind,
    /// How many lists it is in.
    pub depth: usize,
    /// What stands before it: a bullet, a number.
    pub marker: Option<String>,
    /// How many quotes it is in.
    pub quotes: usize,
    /// Right after the item before it, as in a list without blank lines.
    pub tight: bool,
}

pub fn blocks(markdown: &str) -> Vec<Block> {
    // Characters no font draws, and tabs, whose width a page doesn't know.
    let markdown: String = markdown
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .collect::<String>()
        .replace('\t', "    ");
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut builder = Builder::default();
    for event in Parser::new_ext(whole(&markdown), options) {
        builder.take(event);
    }
    builder.flush();
    builder.blocks
}

/// Models often put the document they were asked for in a code block: its content is the document.
fn whole(markdown: &str) -> &str {
    let text = markdown.trim();
    let inside = ["```markdown\n", "```md\n"].iter().find_map(|start| text.strip_prefix(start)?.strip_suffix("\n```"));
    // Another block closed inside: it isn't one block from start to end.
    inside.filter(|inside| inside.matches("\n```").count() % 2 == 0).unwrap_or(markdown)
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    words: Rich,
    open: Vec<(usize, Mark)>,
    /// The next number of each list open; `None`: bullets.
    lists: Vec<Option<u64>>,
    marker: Option<String>,
    quotes: usize,
    heading: Option<u8>,
    code: Option<String>,
    table: Option<Table>,
    row: Vec<Rich>,
    in_paragraph: bool,
}

impl Builder {
    fn push(&mut self, kind: Kind, tight: bool) {
        let block = Block { kind, depth: self.lists.len(), marker: self.marker.take(), quotes: self.quotes, tight };
        self.blocks.push(block);
    }

    fn words(&mut self) -> Rich {
        let mut words = std::mem::take(&mut self.words);
        words.text.truncate(words.text.trim_end().len());
        let end = words.text.len();
        words.marks.retain_mut(|(range, _)| {
            range.end = range.end.min(end);
            range.start < range.end
        });
        words
    }

    /// Ends the words gathered so far, in an item of a list without blank lines.
    fn flush(&mut self) {
        if self.table.is_none() && (!self.words.text.trim().is_empty() || self.marker.is_some()) {
            let words = self.words();
            self.push(Kind::Words(words), true);
        }
    }

    fn open(&mut self, mark: Mark) {
        self.open.push((self.words.text.len(), mark));
    }

    fn close(&mut self) {
        if let Some((start, mark)) = self.open.pop() {
            self.words.marks.push((start..self.words.text.len(), mark));
        }
    }

    fn take(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some(code) => code.push_str(&text),
                None => self.words.text.push_str(&text),
            },
            Event::Code(text) => {
                self.open(Mark::Code);
                self.words.text.push_str(&text);
                self.close();
            }
            Event::SoftBreak => self.words.text.push(' '),
            Event::HardBreak => self.words.text.push('\n'),
            Event::InlineHtml(html) if html.to_ascii_lowercase().starts_with("<br") => self.words.text.push('\n'),
            Event::Rule => self.push(Kind::Rule, false),
            Event::TaskListMarker(done) => self.marker = Some(if done { DONE } else { TO_DO }.into()),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => self.in_paragraph = true,
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level as u8);
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quotes += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.code = Some(String::new());
                let _: CodeBlockKind<'_> = kind;
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                let inside = self.lists.len() > 1;
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ if inside => "◦".into(),
                    _ => "•".into(),
                });
            }
            Tag::Table(columns) => {
                self.flush();
                let side = |column| match column {
                    Alignment::Center => Side::Middle,
                    Alignment::Right => Side::End,
                    Alignment::None | Alignment::Left => Side::Start,
                };
                self.table = Some(Table { columns: columns.into_iter().map(side).collect(), ..Table::default() });
            }
            Tag::Emphasis => self.open(Mark::Italic),
            Tag::Strong => self.open(Mark::Bold),
            Tag::Strikethrough => self.open(Mark::Strike),
            Tag::Link { dest_url, .. } => self.open(Mark::Link(dest_url.into_string())),
            Tag::Image { .. } => self.open(Mark::Italic),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.in_paragraph = false;
                let words = self.words();
                if !words.text.is_empty() {
                    self.push(Kind::Words(words), false);
                }
            }
            TagEnd::Heading(_) => {
                let level = self.heading.take().unwrap_or(1);
                let words = self.words();
                self.push(Kind::Heading(level, words), false);
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                self.push(Kind::Code(code.trim_end_matches('\n').to_owned()), false);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => self.flush(),
            TagEnd::TableCell => {
                let words = self.words();
                self.row.push(words);
            }
            TagEnd::TableHead => {
                let row = std::mem::take(&mut self.row);
                if let Some(table) = &mut self.table {
                    table.head = row;
                }
            }
            TagEnd::TableRow => {
                let row = std::mem::take(&mut self.row);
                if let Some(table) = &mut self.table {
                    table.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.push(Kind::Table(table), false);
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image => self.close(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(markdown: &str) -> Vec<(String, usize, Option<String>)> {
        let words = |kind: &Kind| match kind {
            Kind::Heading(level, words) => format!("h{level} {}", words.text),
            Kind::Words(words) => words.text.clone(),
            Kind::Code(code) => format!("code {code}"),
            Kind::Table(table) => format!("table {}×{}", table.head.len(), table.rows.len()),
            Kind::Rule => "rule".into(),
        };
        blocks(markdown).into_iter().map(|b| (words(&b.kind), b.depth, b.marker)).collect()
    }

    #[test]
    fn lists_keep_their_marks_and_their_depth() {
        let list = shown("Before\n\n1. one\n   - inside\n2. two\n\n   more\n- [x] done");
        let expected = [
            ("Before", 0, None),
            ("one", 1, Some("1.")),
            ("inside", 2, Some("◦")),
            ("two", 1, Some("2.")),
            ("more", 1, None),
            ("done", 1, Some("☑")),
        ];
        let expected: Vec<_> = expected.iter().map(|(t, d, m)| (t.to_string(), *d, m.map(str::to_owned))).collect();
        assert_eq!(list, expected);
    }

    #[test]
    fn styles_cover_their_words() {
        let blocks = blocks("A **bold *and* word**, `code`, [link](https://example.org)  ");
        let Kind::Words(words) = &blocks[0].kind else { panic!("{blocks:?}") };
        let of = |mark: &Mark| words.marks.iter().find(|(_, m)| m == mark).map(|(range, _)| &words.text[range.clone()]);
        assert_eq!(of(&Mark::Bold), Some("bold and word"));
        assert_eq!(of(&Mark::Italic), Some("and"));
        assert_eq!(of(&Mark::Code), Some("code"));
        assert_eq!(of(&Mark::Link("https://example.org".into())), Some("link"));
    }

    #[test]
    fn a_document_in_a_code_block_is_the_document() {
        assert_eq!(shown("```markdown\n# Title\n\nWords\n```")[0].0, "h1 Title");
        assert_eq!(shown("```md\n# T\n\n```sh\nls\n```\n```").len(), 2);
        assert!(shown("```markdown\n# Title\n```\n\nAnd more").len() > 1);
        assert_eq!(shown("| a | b |\n|---|--:|\n| 1 | 2 |")[0].0, "table 2×1");
        assert_eq!(shown("a\u{7}b\n---x\n\n---"), [("ab ---x".into(), 0, None), ("rule".into(), 0, None)]);
    }
}
