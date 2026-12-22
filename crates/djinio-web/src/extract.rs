//! HTML to text for the model: the main content of the page, as light Markdown
//! (headings, paragraphs, lists, code blocks, tables, quotes and links), with the
//! whitespace normalized. Menus, footers, scripts, forms, hidden elements and the
//! usual clutter (cookie banners, share buttons, sidebars, comments) are left out.
//!
//! The content is taken from the page's single `<article>` or its `<main>` when
//! they hold most of the text, otherwise from the whole body without the clutter;
//! when that removed nearly everything, the body is read with lighter filters.

use std::sync::LazyLock;

use scraper::{ElementRef, Html, Node, Selector};
use url::Url;

use crate::{merge::clean_url, squash};

pub(crate) struct Extracted {
    pub title: Option<String>,
    pub text: String,
    /// Where a `<meta http-equiv="refresh">` sends the reader at once, as a browser would go.
    pub refresh: Option<Url>,
}

/// Turns an HTML page into text; `url` is where the page was found, for its links,
/// written `[text](url)` when `links` is on, as their text only otherwise.
pub(crate) fn html_to_text(html: &str, url: &Url, links: bool) -> Extracted {
    let page = Html::parse_document(html);
    let base = base_url(&page, url);
    Extracted {
        title: title(&page),
        text: main_text(&page, &Context { base: &base, links }),
        refresh: refresh_target(&page, &base),
    }
}

/// A refresh later than this is a page that reloads itself (news, scores), not a redirect.
const REFRESH_MAX_DELAY: f64 = 5.0;

/// The target of `<meta http-equiv="refresh" content="0; url=/next">`, when the page
/// moves on within [`REFRESH_MAX_DELAY`] seconds to an http(s) address. Some sites
/// redirect this way instead of with a status code (a "latest release" page, say).
fn refresh_target(page: &Html, base: &Url) -> Option<Url> {
    let content = page
        .select(&META_REFRESH)
        .find(|meta| meta.attr("http-equiv").is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh")))?
        .attr("content")?;
    let (delay, rest) = content.split_once([';', ','])?;
    let delay: f64 = delay.trim().parse().ok()?;
    if !(0.0..=REFRESH_MAX_DELAY).contains(&delay) {
        return None;
    }
    let rest = rest.trim_start();
    let target = match rest.get(..3) {
        Some(prefix) if prefix.eq_ignore_ascii_case("url") => {
            let after = rest[3..].trim_start();
            after.strip_prefix('=').unwrap_or(after)
        }
        _ => rest,
    };
    let target = target.trim().trim_matches(['\'', '"']).trim();
    if target.is_empty() {
        return None;
    }
    base.join(target).ok().filter(|url| matches!(url.scheme(), "http" | "https"))
}

/// What every rendering of a page shares.
struct Context<'a> {
    base: &'a Url,
    links: bool,
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("valid selector")
}

static TITLE: LazyLock<Selector> = LazyLock::new(|| selector("title"));
static OG_TITLE: LazyLock<Selector> = LazyLock::new(|| selector(r#"meta[property="og:title"]"#));
static H1: LazyLock<Selector> = LazyLock::new(|| selector("h1"));
static BASE: LazyLock<Selector> = LazyLock::new(|| selector("base[href]"));
static META_REFRESH: LazyLock<Selector> = LazyLock::new(|| selector("meta[http-equiv]"));
static BODY: LazyLock<Selector> = LazyLock::new(|| selector("body"));
static ARTICLE: LazyLock<Selector> = LazyLock::new(|| selector("article"));
static MAIN: LazyLock<Selector> = LazyLock::new(|| selector(r#"main, [role="main"]"#));
static LANDMARK: LazyLock<Selector> = LazyLock::new(|| selector(r#"main, article, [role="main"]"#));
static TABLE: LazyLock<Selector> = LazyLock::new(|| selector("table"));
static ROW: LazyLock<Selector> = LazyLock::new(|| selector("tr"));

fn title(page: &Html) -> Option<String> {
    let text = |el: ElementRef| squash(&el.text().collect::<String>());
    let non_empty = |t: &String| !t.is_empty();
    page.select(&TITLE)
        .next()
        .map(text)
        .filter(non_empty)
        .or_else(|| page.select(&OG_TITLE).next().and_then(|m| m.attr("content")).map(squash).filter(non_empty))
        .or_else(|| page.select(&H1).next().map(text).filter(non_empty))
}

/// Where relative links start from: `<base href>` when the page sets one.
fn base_url(page: &Html, url: &Url) -> Url {
    page.select(&BASE)
        .next()
        .and_then(|b| b.attr("href"))
        .and_then(|href| url.join(href.trim()).ok())
        .filter(|b| matches!(b.scheme(), "http" | "https"))
        .unwrap_or_else(|| url.clone())
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

fn main_text(page: &Html, context: &Context) -> String {
    let body = page.select(&BODY).next().unwrap_or_else(|| page.root_element());
    let mut best = render(body, context, Mode::Strict, false);
    let whole = chars(&best);
    // The page's single article, or else its main part, unless it holds only a
    // small part of the text (a teaser, a comment…).
    let articles: Vec<ElementRef> = page.select(&ARTICLE).filter(|a| !inside(*a, "article")).collect();
    let candidates = (articles.len() == 1).then(|| articles[0]).into_iter().chain(page.select(&MAIN).next());
    for root in candidates {
        let focused = render(root, context, Mode::Strict, true);
        let n = chars(&focused);
        if n > 0 && (n >= 1000 || n * 2 >= whole) {
            best = focused;
            break;
        }
    }
    let kept = chars(&best);
    if kept < 1000 {
        // Almost nothing left: the filters may have taken the content for clutter.
        let lenient = render(body, context, Mode::Lenient, false);
        if kept * 10 < chars(&lenient) {
            return lenient;
        }
    }
    best
}

/// Whether an ancestor of `el` is a `name` element.
fn inside(el: ElementRef, name: &str) -> bool {
    el.ancestors().filter_map(ElementRef::wrap).any(|a| a.value().name() == name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Leaves out navigation, sidebars, footers and anything that looks like clutter.
    Strict,
    /// Only leaves out what is never content: scripts, forms, hidden elements…
    Lenient,
}

fn render(root: ElementRef, context: &Context, mode: Mode, root_is_content: bool) -> String {
    let mut walker =
        Walker { context, mode, out: Writer::new(false), in_content: usize::from(root_is_content), lists: 0 };
    walker.children(root, 0);
    walker.out.finish()
}

/// Deeper than this, an element is read as plain text (the walk is recursive).
const MAX_DEPTH: usize = 128;

/// Never content.
const SKIPPED: &[&str] = &[
    "script", "style", "noscript", "template", "svg", "canvas", "iframe", "frame", "frameset", "object", "embed",
    "applet", "audio", "video", "source", "track", "picture", "img", "map", "area", "input", "button", "select",
    "option", "optgroup", "textarea", "datalist", "progress", "meter", "head", "link", "meta", "title", "base",
    "param", "slot", "dialog",
];

/// Class or id words that mark clutter wherever they appear.
const NOISE: &[&str] = &[
    "cookie",
    "consent",
    "gdpr",
    "newsletter",
    "sr-only",
    "visually-hidden",
    "screen-reader",
    "screenreader",
    "editsection",
    "skip-link",
    "skiplink",
    "mw-jump",
    "noprint",
    "advert",
    "ad-slot",
    "adslot",
    "ad-container",
    "catlinks",
    "printfooter",
    "navbox",
    "reflist",
    "refbegin",
    "mw-references",
    "mw-portlet",
];

/// Class or id words that mark clutter unless a word of [`MAYBE_CONTENT`] is there too
/// (the lists of Mozilla's Readability).
const UNLIKELY: &[&str] = &[
    "-ad-",
    "banner",
    "breadcrumb",
    "combx",
    "comment",
    "community",
    "disqus",
    "extra",
    "footer",
    "legends",
    "menu",
    "navbar",
    "navigation",
    "pager",
    "pagination",
    "popup",
    "modal",
    "promo",
    "related",
    "remark",
    "replies",
    "rss",
    "share",
    "shoutbox",
    "sidebar",
    "skyscraper",
    "social",
    "sponsor",
    "subscribe",
    "supplemental",
    "toolbar",
    "widget",
    "dropdown",
];

const MAYBE_CONTENT: &[&str] = &["article", "body", "column", "content", "main", "shadow"];

/// Blocks separated by a blank line.
const PARAGRAPHS: &[&str] = &["p", "figure", "address", "fieldset", "details"];

/// Blocks on their own lines.
const BLOCKS: &[&str] = &[
    "div",
    "section",
    "header",
    "footer",
    "nav",
    "aside",
    "form",
    "center",
    "hgroup",
    "figcaption",
    "summary",
    "dl",
    "dt",
    "tr",
    "caption",
    "legend",
    "html",
    "body",
    "noframes",
    "search",
    "tbody",
    "thead",
    "tfoot",
    "dir",
];

struct Walker<'a> {
    context: &'a Context<'a>,
    mode: Mode,
    out: Writer,
    /// Inside an `<article>` or `<main>`, where `<header>` is the article's own.
    in_content: usize,
    /// Nesting of lists.
    lists: usize,
}

impl Walker<'_> {
    fn children(&mut self, el: ElementRef, depth: usize) {
        for child in el.children() {
            match child.value() {
                Node::Text(text) => self.out.text(text),
                Node::Element(_) => {
                    if let Some(child) = ElementRef::wrap(child) {
                        self.element(child, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    fn accepts(&self, el: ElementRef) -> bool {
        let name = el.value().name();
        !(SKIPPED.contains(&name) || self.hidden(el) || (self.mode == Mode::Strict && self.clutter(el, name)))
    }

    fn hidden(&self, el: ElementRef) -> bool {
        let value = el.value();
        if value.attr("hidden").is_some() {
            return true;
        }
        if let Some(style) = value.attr("style") {
            let style: String = style.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
            if style.contains("display:none") || style.contains("visibility:hidden") {
                return true;
            }
        }
        self.mode == Mode::Strict && value.attr("aria-hidden").is_some_and(|v| v.trim() == "true")
    }

    fn clutter(&self, el: ElementRef, name: &str) -> bool {
        match name {
            "nav" | "aside" | "footer" => return true,
            "header" => return self.in_content == 0,
            "html" | "body" | "main" | "article" | "a" | "tr" | "td" | "th" | "thead" | "tbody" | "tfoot" | "pre"
            | "code" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => return false,
            _ => {}
        }
        let value = el.value();
        if let Some(role) = value.attr("role")
            && matches!(
                role.trim(),
                "navigation"
                    | "banner"
                    | "contentinfo"
                    | "complementary"
                    | "search"
                    | "menu"
                    | "menubar"
                    | "toolbar"
                    | "dialog"
                    | "alertdialog"
            )
        {
            return true;
        }
        let hints = format!("{} {}", value.attr("class").unwrap_or_default(), value.attr("id").unwrap_or_default())
            .to_ascii_lowercase();
        if hints.trim().is_empty() {
            return false;
        }
        // Footnote calls: "[12]".
        if name == "sup" && hints.contains("reference") {
            return true;
        }
        let noise = NOISE.iter().any(|w| hints.contains(w));
        let unlikely = !MAYBE_CONTENT.iter().any(|w| hints.contains(w))
            && (UNLIKELY.iter().any(|w| hints.contains(w)) || (self.in_content == 0 && hints.contains("header")));
        // A layout block around the page's main part ("layout--with-sidebar") is not clutter.
        (noise || unlikely) && el.select(&LANDMARK).next().is_none()
    }

    fn element(&mut self, el: ElementRef, depth: usize) {
        if !self.accepts(el) {
            return;
        }
        if depth > MAX_DEPTH {
            self.out.text(&el.text().collect::<String>());
            return;
        }
        let name = el.value().name();
        match name {
            "br" => self.out.line_break(),
            "hr" => {
                self.out.block(2);
                self.out.raw("---");
                self.out.block(2);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = usize::from(name.as_bytes()[1] - b'0');
                self.heading(el, depth, level);
            }
            "pre" => self.code_block(el),
            "code" | "kbd" | "samp" | "tt" => self.inline_code(el, depth),
            "a" => self.link(el, depth),
            "ul" | "ol" | "menu" => self.list(el, depth, name == "ol"),
            "li" => self.item(el, depth, "- ".into()),
            "blockquote" => self.indented(el, depth, "> ", 2),
            "dd" => self.indented(el, depth, "  ", 1),
            "table" => self.table(el, depth),
            "td" | "th" => {
                self.children(el, depth);
                self.out.space();
            }
            "article" | "main" => {
                self.in_content += 1;
                self.block(el, depth, 1);
                self.in_content -= 1;
            }
            _ if PARAGRAPHS.contains(&name) => self.block(el, depth, 2),
            _ if BLOCKS.contains(&name) => self.block(el, depth, 1),
            _ => self.children(el, depth),
        }
    }

    fn block(&mut self, el: ElementRef, depth: usize, lines: u8) {
        self.out.block(lines);
        self.children(el, depth);
        self.out.block(lines);
    }

    /// The text of `el` on one line, with whether it started or ended with a space.
    fn inline(&mut self, el: ElementRef, depth: usize) -> (String, bool, bool) {
        let outer = std::mem::replace(&mut self.out, Writer::new(true));
        self.children(el, depth);
        let inner = std::mem::replace(&mut self.out, outer);
        inner.finish_inline()
    }

    fn heading(&mut self, el: ElementRef, depth: usize, level: usize) {
        let (text, _, _) = self.inline(el, depth);
        if text.is_empty() {
            return;
        }
        if self.out.inline {
            self.out.space();
            self.out.raw(&text);
            self.out.space();
            return;
        }
        self.out.block(2);
        self.out.raw(&format!("{} {text}", "#".repeat(level)));
        self.out.block(2);
    }

    fn link(&mut self, el: ElementRef, depth: usize) {
        let (text, before, after) = self.inline(el, depth);
        if text.is_empty() {
            return;
        }
        if before {
            self.out.space();
        }
        match self.target(el).filter(|_| self.context.links) {
            Some(url) if url != text => self.out.raw(&format!("[{}]({url})", text.replace(['[', ']'], ""))),
            _ => self.out.raw(&text),
        }
        if after {
            self.out.space();
        }
    }

    /// Where a link leads, as an absolute `http(s)` URL without tracking parameters;
    /// `None` for links inside the page, scripts, e-mail addresses…
    fn target(&self, el: ElementRef) -> Option<String> {
        let href = el.attr("href")?.trim();
        if href.is_empty() || href.starts_with('#') {
            return None;
        }
        let base = self.context.base;
        let url = clean_url(base.join(href).ok()?.as_str())?;
        let mut here = base.clone();
        here.set_fragment(None);
        (url != here).then(|| url.to_string())
    }

    fn inline_code(&mut self, el: ElementRef, depth: usize) {
        let (text, before, after) = self.inline(el, depth);
        if text.is_empty() {
            return;
        }
        if before {
            self.out.space();
        }
        let ticks = if text.contains('`') { "``" } else { "`" };
        let pad = if ticks.len() > 1 { " " } else { "" };
        self.out.raw(&format!("{ticks}{pad}{text}{pad}{ticks}"));
        if after {
            self.out.space();
        }
    }

    fn code_block(&mut self, el: ElementRef) {
        let mut code = String::new();
        for node in el.descendants() {
            match node.value() {
                Node::Text(text) => code.push_str(text),
                Node::Element(e) if e.name() == "br" => code.push('\n'),
                _ => {}
            }
        }
        let code = code.replace("\r\n", "\n");
        let code = code.trim_end().trim_start_matches('\n');
        if code.trim().is_empty() {
            return;
        }
        if self.out.inline {
            self.out.space();
            self.out.text(code);
            self.out.space();
            return;
        }
        let mut fence = "```".to_owned();
        while code.contains(&fence) {
            fence.push('`');
        }
        self.out.block(2);
        self.out.raw(&format!("{fence}{}", code_language(el)));
        for line in code.lines() {
            self.out.line(line.trim_end());
        }
        self.out.line(&fence);
        self.out.block(2);
    }

    fn list(&mut self, el: ElementRef, depth: usize, ordered: bool) {
        if self.out.inline {
            self.children(el, depth);
            return;
        }
        let mut number: i64 =
            if ordered { el.attr("start").and_then(|s| s.trim().parse().ok()).unwrap_or(1) } else { 0 };
        let spacing = if self.lists == 0 { 2 } else { 1 };
        self.out.block(spacing);
        self.lists += 1;
        for child in el.children() {
            match ElementRef::wrap(child) {
                Some(item) if item.value().name() == "li" => {
                    if !self.accepts(item) {
                        continue;
                    }
                    let marker = if ordered { format!("{number}. ") } else { "- ".into() };
                    number += 1;
                    self.item(item, depth + 1, marker);
                }
                Some(other) => self.element(other, depth + 1),
                None => {
                    if let Node::Text(text) = child.value() {
                        self.out.text(text);
                    }
                }
            }
        }
        self.lists -= 1;
        self.out.block(spacing);
    }

    fn item(&mut self, el: ElementRef, depth: usize, marker: String) {
        if self.out.inline {
            self.children(el, depth);
            self.out.space();
            return;
        }
        self.out.block(1);
        let indent = " ".repeat(marker.chars().count());
        self.out.prefixes.push(Prefix { first: marker, rest: indent, used: false });
        self.children(el, depth);
        self.out.prefixes.pop();
        self.out.block(1);
    }

    fn indented(&mut self, el: ElementRef, depth: usize, prefix: &str, lines: u8) {
        if self.out.inline {
            self.children(el, depth);
            return;
        }
        self.out.block(lines);
        self.out.prefixes.push(Prefix { first: prefix.into(), rest: prefix.into(), used: false });
        self.children(el, depth);
        self.out.prefixes.pop();
        self.out.block(lines);
    }

    /// Data tables become Markdown tables; layout tables (nested tables, long
    /// cells) are read as blocks.
    fn table(&mut self, el: ElementRef, depth: usize) {
        if self.out.inline || !is_data_table(el) {
            self.block(el, depth, 1);
            return;
        }
        let mut caption = None;
        let mut rows: Vec<Vec<String>> = Vec::new();
        for child in el.child_elements() {
            if child.value().name() == "caption" {
                caption = Some(self.inline(child, depth).0);
            }
        }
        for row in el.select(&ROW) {
            if !self.accepts(row) {
                continue;
            }
            let mut cells = Vec::new();
            for cell in row.child_elements() {
                if matches!(cell.value().name(), "td" | "th") && self.accepts(cell) {
                    cells.push(self.inline(cell, depth + 1).0.replace('|', "\\|"));
                }
            }
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return;
        }
        self.out.block(2);
        if let Some(caption) = caption.filter(|c| !c.is_empty()) {
            self.out.raw(&caption);
            self.out.block(1);
        }
        for (i, row) in rows.iter().enumerate() {
            let cells: Vec<&str> = (0..width).map(|c| row.get(c).map_or("", String::as_str)).collect();
            self.out.line(&format!("| {} |", cells.join(" | ")));
            if i == 0 {
                self.out.line(&format!("|{}", " --- |".repeat(width)));
            }
        }
        self.out.block(2);
    }
}

/// A table of data rather than of layout: no table inside, short cells, more than
/// one cell, and not marked as presentation.
fn is_data_table(table: ElementRef) -> bool {
    if matches!(table.attr("role").map(str::trim), Some("presentation" | "none"))
        || table.select(&TABLE).next().is_some()
    {
        return false;
    }
    let mut cells = 0;
    for row in table.select(&ROW) {
        for cell in row.child_elements().filter(|c| matches!(c.value().name(), "td" | "th")) {
            cells += 1;
            if cell.text().map(|t| t.trim().chars().count()).sum::<usize>() > 300 {
                return false;
            }
        }
    }
    cells > 1
}

/// "rust" for `<pre class="language-rust">` or `<pre><code class="lang-rust">`.
fn code_language(pre: ElementRef) -> String {
    let code = pre.child_elements().find(|c| c.value().name() == "code");
    for el in std::iter::once(pre).chain(code) {
        if let Some(lang) = el.attr("data-lang") {
            return clean_language(lang);
        }
        for class in el.value().classes() {
            if let Some(lang) = class.strip_prefix("language-").or_else(|| class.strip_prefix("lang-")) {
                return clean_language(lang);
            }
        }
    }
    String::new()
}

fn clean_language(lang: &str) -> String {
    lang.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '-' | '_')).take(20).collect()
}

/// Characters with no visible width: soft hyphen, zero-width spaces and joiners, BOM.
fn invisible(c: char) -> bool {
    matches!(c, '\u{00ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{feff}')
}

/// A marker written at the start of the lines of a block: `"- "` then `"  "` for a
/// list item, `"> "` for a quote.
struct Prefix {
    first: String,
    rest: String,
    used: bool,
}

/// Builds the text: collapses whitespace, separates blocks with at most one blank
/// line, and writes the list and quote markers at the start of each line. In inline
/// mode (link texts, table cells), blocks and line breaks become spaces.
struct Writer {
    out: String,
    inline: bool,
    pending_space: bool,
    pending_newlines: u8,
    line_start: bool,
    prefixes: Vec<Prefix>,
    leading_space: bool,
}

impl Writer {
    fn new(inline: bool) -> Self {
        Self {
            out: String::new(),
            inline,
            pending_space: false,
            pending_newlines: 0,
            line_start: true,
            prefixes: Vec::new(),
            leading_space: false,
        }
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_whitespace() {
                if self.out.is_empty() {
                    self.leading_space = true;
                }
                self.space();
            } else if !invisible(c) {
                self.flush();
                self.out.push(c);
            }
        }
    }

    /// A space before what comes next, unless a line starts there.
    fn space(&mut self) {
        if !self.out.is_empty() {
            self.pending_space = true;
        }
    }

    /// Ends the current block: `lines` is 1 for a line break, 2 for a blank line.
    /// At the very start of a list item or quote, the break already made stays.
    fn block(&mut self, lines: u8) {
        if self.inline {
            self.space();
        } else if !self.out.is_empty() && self.prefixes.last().is_none_or(|p| p.used) {
            self.pending_newlines = self.pending_newlines.max(lines);
        }
    }

    fn line_break(&mut self) {
        if self.inline {
            self.space();
        } else if !self.out.is_empty() {
            self.pending_newlines = (self.pending_newlines + 1).min(2);
        }
    }

    /// Writes `text` as it is, after any pending space or line break.
    fn raw(&mut self, text: &str) {
        if !text.is_empty() {
            self.flush();
            self.out.push_str(text);
        }
    }

    /// Writes `text` as it is on a line of its own (code, table rows).
    fn line(&mut self, text: &str) {
        if self.inline {
            self.space();
            self.raw(text);
            return;
        }
        if !self.out.is_empty() {
            self.pending_newlines = self.pending_newlines.max(1);
        }
        self.pending_space = false;
        self.flush();
        self.out.push_str(text);
    }

    fn flush(&mut self) {
        if self.pending_newlines > 0 {
            for _ in 0..self.pending_newlines {
                self.out.push('\n');
            }
            self.pending_newlines = 0;
            self.line_start = true;
        }
        if self.line_start {
            for prefix in &mut self.prefixes {
                if prefix.used {
                    self.out.push_str(&prefix.rest);
                } else {
                    self.out.push_str(&prefix.first);
                    prefix.used = true;
                }
            }
            self.line_start = false;
            self.pending_space = false;
        } else if self.pending_space {
            self.out.push(' ');
            self.pending_space = false;
        }
    }

    fn finish(self) -> String {
        self.out.trim_end().to_owned()
    }

    fn finish_inline(self) -> (String, bool, bool) {
        let trailing = self.pending_space;
        (self.out.trim().to_owned(), self.leading_space, trailing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(html: &str) -> String {
        html_to_text(html, &Url::parse("https://example.com/blog/post").unwrap(), true).text
    }

    #[test]
    fn structure_becomes_light_markdown() {
        let html = r#"<html><head><title> My   page </title></head><body><main>
            <h1>Main <em>title</em></h1>
            <p>First   paragraph,
               on two lines, with <strong>bold</strong> and <code>inline_code()</code>.</p>
            <h2>Lists</h2>
            <ul><li>one</li><li>two <ul><li>two.a</li><li>two.b</li></ul></li><li><p>three</p></li></ul>
            <ol start="3"><li>third</li><li>fourth</li></ol>
            <blockquote><p>Quoted line one<br>line two</p></blockquote>
            <pre class="language-rust"><code>fn main() {
    println!("hi");
}
</code></pre>
            <dl><dt>Term</dt><dd>Definition</dd></dl>
            <hr><p>After&nbsp;the rule&#8203;.</p>
        </main></body></html>"#;
        let page = html_to_text(html, &Url::parse("https://example.com/").unwrap(), true);
        assert_eq!(page.title.as_deref(), Some("My page"));
        let expected = "# Main title\n\n\
First paragraph, on two lines, with bold and `inline_code()`.\n\n\
## Lists\n\n\
- one\n- two\n  - two.a\n  - two.b\n- three\n\n\
3. third\n4. fourth\n\n\
> Quoted line one\n> line two\n\n\
```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\n\
Term\n  Definition\n\n\
---\n\n\
After the rule.";
        assert_eq!(page.text, expected);
    }

    #[test]
    fn links_are_absolute_and_clean() {
        let html = r##"<body><article><p>See <a href="/docs/intro?utm_source=x#part">the intro</a>,
            <a href="https://other.example/">https://other.example/</a>, <a href="#top">top</a>,
            <a href="javascript:void(0)">click</a>, <a href="mailto:a@b.c">mail</a>,
            <a href="post">this page</a>, <a href="../x"><img src="i.png" alt="pic"></a>and
            <a href=" next ">  spaced  </a>end.</p></article></body>"##;
        assert_eq!(
            text_of(html),
            "See [the intro](https://example.com/docs/intro), https://other.example/, top, click, mail, \
this page, and [spaced](https://example.com/blog/next) end."
        );
        let html = r#"<head><base href="https://cdn.example.org/root/"></head><body><p><a href="a">A</a></p></body>"#;
        assert_eq!(text_of(html), "[A](https://cdn.example.org/root/a)");
        // Without links: their text only.
        let html = r#"<body><p>See <a href="/docs">the docs</a>.</p></body>"#;
        let page = html_to_text(html, &Url::parse("https://example.com/").unwrap(), false);
        assert_eq!(page.text, "See the docs.");
    }

    #[test]
    fn clutter_is_left_out() {
        let html = r#"<html><body>
            <header><a href="/">Site name</a><nav><a href="/a">A</a> <a href="/b">B</a></nav></header>
            <div id="cookie-banner">We use cookies. <button>Accept</button></div>
            <div class="layout">
              <div class="sidebar"><h3>Popular</h3><ul><li><a href="/p">Post</a></li></ul></div>
              <div class="post-content"><h1>Real title</h1>
                <p>The real content of the page, long enough to be the content.</p>
                <div class="share-buttons">Share on X</div>
                <p hidden>Hidden text</p><p style="display: none">Invisible</p>
                <span class="sr-only">Screen reader only</span><span aria-hidden="true">★</span>
                <form><label>Email <input type="email"></label><button>Subscribe</button></form>
                <script>var tracking = 1;</script><style>p { color: red }</style><noscript>Enable JS</noscript>
                <svg><text>svg text</text></svg><template><p>Template</p></template>
              </div>
              <div id="comments"><p>First comment!</p></div>
            </div>
            <aside>Related links</aside>
            <footer>© 2026 Example — <a href="/legal">Legal</a></footer>
            </body></html>"#;
        assert_eq!(
            text_of(html),
            "# Real title\n\nThe real content of the page, long enough to be the content.\n\nEmail"
        );
    }

    #[test]
    fn the_article_is_preferred_when_it_holds_the_text() {
        let paragraph = "This sentence belongs to the article and is repeated to make it long. ".repeat(20);
        let html = format!(
            r#"<body><div class="top">Site banner text that is not clutter by its name</div>
            <article><header><h1>Article title</h1><p class="byline">By someone</p></header>
            <p>{paragraph}</p></article>
            <div class="more">Other things around the article</div></body>"#
        );
        let text = text_of(&html);
        assert!(text.starts_with("# Article title\n\nBy someone\n\nThis sentence"), "{text}");
        assert!(!text.contains("Site banner") && !text.contains("Other things"), "{text}");

        // A small article (a teaser) among other text: the whole body is read.
        let html =
            format!(r#"<body><article><p>Teaser</p></article><div class="story"><p>{paragraph}</p></div></body>"#);
        let text = text_of(&html);
        assert!(text.starts_with("Teaser\n\nThis sentence"), "{text}");
    }

    #[test]
    fn layout_blocks_around_the_main_part_are_kept() {
        let paragraph = "The documentation itself. ".repeat(50);
        let html = format!(
            r##"<body><ul class="a11y-menu"><li><a href="#content">Skip to main content</a></li></ul>
            <div class="layout--with-sidebar"><nav class="left-sidebar"><a href="/x">X</a></nav>
            <main><h1>Array.map()</h1><p>{paragraph}<sup class="reference"><a href="#cite-1">[1]</a></sup></p></main>
            <div class="sidebar-ads">Ad</div></div></body>"##
        );
        let text = text_of(&html);
        assert!(text.starts_with("# Array.map()\n\nThe documentation itself."), "{text}");
        assert!(text.ends_with("itself."), "{text}");
    }

    #[test]
    fn filters_relax_when_they_removed_everything() {
        // Everything sits in a "sidebar-layout" block: the strict filters keep nothing.
        let paragraph = "Useful text in an unusual layout. ".repeat(10);
        let html = format!(r#"<body><div class="sidebar-layout"><p>{paragraph}</p></div></body>"#);
        assert_eq!(text_of(&html), paragraph.trim());
    }

    #[test]
    fn tables() {
        let html = r#"<body><table><caption>Prices</caption>
            <thead><tr><th>Item</th><th>Price</th></tr></thead>
            <tbody><tr><td>Tea <b>cup</b></td><td>2 €</td></tr><tr><td>A|B</td></tr></tbody></table>
            <table role="presentation"><tr><td><p>Layout cell one</p></td><td>cell two</td></tr></table></body>"#;
        assert_eq!(
            text_of(html),
            "Prices\n| Item | Price |\n| --- | --- |\n| Tea cup | 2 € |\n| A\\|B |  |\n\nLayout cell one\n\ncell two"
        );
    }

    #[test]
    fn titles_fall_back_and_pages_without_body_still_read() {
        let page = html_to_text(
            r#"<head><meta property="og:title" content="From OG"></head><body><h1>Heading</h1></body>"#,
            &Url::parse("https://example.com/").unwrap(),
            true,
        );
        assert_eq!(page.title.as_deref(), Some("From OG"));
        let page = html_to_text("<h1>Only a heading</h1>text", &Url::parse("https://example.com/").unwrap(), true);
        assert_eq!(page.title.as_deref(), Some("Only a heading"));
        assert_eq!(page.text, "# Only a heading\n\ntext");
        let page = html_to_text("", &Url::parse("https://example.com/").unwrap(), true);
        assert_eq!((page.title, page.text.as_str()), (None, ""));
    }

    #[test]
    fn deep_and_odd_markup_does_not_break() {
        let deep = format!("<body>{}deep text{}</body>", "<div>".repeat(5000), "</div>".repeat(5000));
        assert_eq!(text_of(&deep), "deep text");
        let code = "<pre>```\ninside\n```</pre>";
        assert_eq!(text_of(code), "````\n```\ninside\n```\n````");
        let unclosed = "<body><p>one<p>two<li>three";
        assert_eq!(text_of(unclosed), "one\n\ntwo\n\n- three");
    }
}
