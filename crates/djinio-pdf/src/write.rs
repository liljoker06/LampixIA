//! Makes a PDF from Markdown: A4 pages, the fonts of the computer (each script finds one that
//! has its letters), and as few rules as a letter or a report needs.

use std::{borrow::Cow, collections::HashMap, ops::Range};

use krilla::{
    Document,
    action::LinkAction,
    annotation::{Annotation, LinkAnnotation, Target},
    color::rgb,
    geom::{PathBuilder, Point, Rect},
    metadata::Metadata,
    num::NormalizedF32,
    page::PageSettings,
    paint::Fill,
    surface::Surface,
    text::{Font, GlyphId, KrillaGlyph, Tag},
};
use parley::{
    Alignment, FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight, GenericFamily, Layout, LayoutContext,
    LineHeight, OverflowWrap, StyleProperty,
};

use crate::{
    Error,
    blocks::{Block, DONE, Kind, Mark, Rich, Side, TO_DO, Table, blocks},
};

const PAGE: (f32, f32) = (595.28, 841.89);
const MARGIN: f32 = 62.0;
const WIDTH: f32 = PAGE.0 - 2.0 * MARGIN;
const BOTTOM: f32 = PAGE.1 - MARGIN;
const SIZE: f32 = 10.5;
const SMALL: f32 = 9.0;
/// How far a list, or a quote, stands from the margin.
const STEP: f32 = 18.0;
const CELL: (f32, f32) = (6.0, 4.5);

const INK: [u8; 3] = [28, 28, 32];
const SOFT: [u8; 3] = [98, 98, 106];
const LINK: [u8; 3] = [24, 84, 170];
const LINE: [u8; 3] = [208, 208, 214];
const SHADE: [u8; 3] = [244, 244, 246];

/// The fonts people read documents in, on each system; the first one there is taken, and any
/// other of the computer for the letters it lacks.
const SANS: [&str; 6] = ["Segoe UI", "Helvetica Neue", "Noto Sans", "Liberation Sans", "DejaVu Sans", "Arial"];
const MONO: [&str; 6] = ["Consolas", "Menlo", "Noto Sans Mono", "Liberation Mono", "DejaVu Sans Mono", "Courier New"];

/// How a letter is drawn, besides its font.
#[derive(Debug, Clone, Default, PartialEq)]
struct Ink {
    color: [u8; 3],
    link: Option<String>,
    strike: bool,
}

/// What goes on a page.
enum Stroke {
    Box(Rect, [u8; 3]),
    Text { font: Font, size: f32, at: Point, glyphs: Vec<KrillaGlyph>, text: std::rc::Rc<str>, color: [u8; 3] },
    Link(Rect, String),
}

/// The PDF of a text in Markdown. `title`: what readers show for it, when it has no heading.
pub fn write(markdown: &str, title: &str) -> Result<Vec<u8>, Error> {
    crate::guarded(|| {
        let blocks = blocks(markdown);
        let heading = blocks.iter().find_map(|block| match &block.kind {
            Kind::Heading(_, words) if !words.text.is_empty() => Some(words.text.clone()),
            _ => None,
        });
        let mut press = Press::new();
        press.blocks(&blocks);
        press.number();
        press.bind(heading.unwrap_or_else(|| title.to_owned()))
    })
}

struct Press {
    fonts: FontContext,
    layouts: LayoutContext<Ink>,
    /// Fonts already read, by the id of their file, their place in it, and how they were varied.
    known: HashMap<(u64, u32, String), Option<Font>>,
    pages: Vec<Vec<Stroke>>,
    y: f32,
}

impl Press {
    fn new() -> Self {
        Self {
            fonts: FontContext::new(),
            layouts: LayoutContext::new(),
            known: HashMap::new(),
            pages: vec![Vec::new()],
            y: MARGIN,
        }
    }

    fn page(&mut self) -> &mut Vec<Stroke> {
        self.pages.last_mut().expect("there is always a page")
    }

    /// Goes to the next page unless `height` still fits on this one.
    fn need(&mut self, height: f32) {
        if self.y + height > BOTTOM && self.y > MARGIN {
            self.pages.push(Vec::new());
            self.y = MARGIN;
        }
    }

    fn space(&mut self, height: f32) {
        // Not at the top of a page.
        if self.y > MARGIN {
            self.y += height;
        }
    }

    fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, color: [u8; 3]) {
        if let Some(rect) = Rect::from_xywh(x, y, width, height) {
            self.page().push(Stroke::Box(rect, color));
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for (index, block) in blocks.iter().enumerate() {
            let before = index.checked_sub(1).map(|index| &blocks[index]);
            let listed = |block: &Block| block.tight && block.depth > 0;
            let above = self.y;
            self.space(match &block.kind {
                Kind::Heading(1, _) => 16.0,
                Kind::Heading(2, _) => 14.0,
                Kind::Heading(..) => 11.0,
                _ if listed(block) && before.is_some_and(listed) => 2.5,
                _ if matches!(before.map(|before| &before.kind), Some(Kind::Heading(..))) => 5.0,
                _ => 8.0,
            });
            let left = MARGIN + (block.depth + block.quotes) as f32 * STEP;
            // From the foot of the paragraph before, in the same quote.
            let top = if before.is_some_and(|before| before.quotes > 0) { above } else { self.y };
            let page = self.pages.len();
            match &block.kind {
                Kind::Heading(level, words) => {
                    let size = [20.0, 15.5, 13.0, 11.5, SIZE, SIZE][usize::from(*level).clamp(1, 6) - 1];
                    // Never alone at the foot of a page.
                    self.need(size * 1.3 + 40.0);
                    self.words(words, size, INK, true, left, block.marker.as_deref());
                }
                Kind::Words(words) => {
                    let color = if block.quotes > 0 { SOFT } else { INK };
                    self.words(words, SIZE, color, false, left, block.marker.as_deref());
                }
                Kind::Code(code) => self.code(code, left),
                Kind::Table(table) => self.table(table, left),
                Kind::Rule => {
                    self.need(6.0);
                    let y = self.y + 3.0;
                    self.fill(MARGIN, y, WIDTH, 0.75, LINE);
                    self.y += 6.0;
                }
            }
            if block.quotes > 0 {
                self.bar(page, top, MARGIN + block.depth as f32 * STEP + 4.0);
            }
        }
    }

    /// The line along a quote, from where it started to here.
    fn bar(&mut self, page: usize, top: f32, x: f32) {
        let last = self.pages.len();
        let foot = self.y;
        for number in page..=last {
            let from = if number == page { top } else { MARGIN };
            let to = if number == last { foot } else { BOTTOM };
            if let Some(rect) = Rect::from_xywh(x, from, 2.0, (to - from).max(0.1)) {
                self.pages[number - 1].push(Stroke::Box(rect, LINE));
            }
        }
    }

    fn words(&mut self, words: &Rich, size: f32, color: [u8; 3], bold: bool, left: f32, marker: Option<&str>) {
        let layout = self.lay(words, size, color, bold, Some(MARGIN + WIDTH - left), Side::Start);
        let text = words.text.as_str().into();
        if let Some(done) = marker.and_then(ticked) {
            self.need(size * 1.45);
            let y = self.y + size * 0.36;
            self.tick(left - 15.0, y, done);
        } else if let Some(marker) = marker {
            let marker = Rich { text: marker.into(), marks: Vec::new() };
            let sign = self.lay(&marker, size, color, false, None, Side::Start);
            self.need(layout.lines().next().map_or(size, |line| line.metrics().line_height));
            let (x, y) = (left - sign.full_width() - 6.0, self.y);
            self.draw(&sign, &marker.text.as_str().into(), 0..1, x, y);
        }
        for number in 0..layout.len() {
            let height = layout.get(number).map_or(0.0, |line| line.metrics().line_height);
            self.need(height);
            let y = self.y;
            self.draw(&layout, &text, number..number + 1, left, y);
            self.y += height;
        }
    }

    /// A box to tick: few fonts have one.
    fn tick(&mut self, x: f32, y: f32, done: bool) {
        let side = 8.0;
        self.fill(x, y, side, side, SOFT);
        self.fill(x + 0.8, y + 0.8, side - 1.6, side - 1.6, [255; 3]);
        if done {
            self.fill(x + 2.2, y + 2.2, side - 4.4, side - 4.4, INK);
        }
    }

    fn code(&mut self, code: &str, left: f32) {
        let all = 0..code.len();
        let words = Rich { text: code.to_owned(), marks: vec![(all, Mark::Code)] };
        let width = MARGIN + WIDTH - left;
        let layout = self.lay(&words, SMALL, INK, false, Some(width - 20.0), Side::Start);
        let text = words.text.as_str().into();
        let pad = 7.0;
        let mut first = true;
        for number in 0..layout.len() {
            let height = layout.get(number).map_or(0.0, |line| line.metrics().line_height);
            self.need(height + pad);
            if first || self.y <= MARGIN {
                let y = self.y;
                self.fill(left, y, width, pad, SHADE);
                self.y += pad;
                first = false;
            }
            let y = self.y;
            // A hair taller: no white line shows between two of them.
            self.fill(left, y - 0.2, width, height + 0.4, SHADE);
            self.draw(&layout, &text, number..number + 1, left + 10.0, y);
            self.y += height;
        }
        let y = self.y;
        self.fill(left, y - 0.2, width, pad + 0.2, SHADE);
        self.y += pad;
    }

    fn table(&mut self, table: &Table, left: f32) {
        let count = table.columns.len().max(1);
        let room = MARGIN + WIDTH - left;
        let widths = self.widths(table, count, room);
        self.row(table, &table.head, &widths, left, true);
        for row in &table.rows {
            self.row(table, row, &widths, left, false);
        }
    }

    /// Each column takes what it needs; when that is too much, the longest ones give way.
    fn widths(&mut self, table: &Table, count: usize, room: f32) -> Vec<f32> {
        let mut wanted = vec![24.0f32; count];
        let mut least = vec![24.0f32; count];
        for row in std::iter::once(&table.head).chain(&table.rows) {
            for (index, cell) in row.iter().enumerate().take(count) {
                let layout = self.lay(cell, SMALL + 0.5, INK, true, None, Side::Start);
                let content = layout.calculate_content_widths();
                wanted[index] = wanted[index].max(content.max + 2.0 * CELL.0 + 1.0);
                least[index] = least[index].max((content.min + 2.0 * CELL.0 + 1.0).min(room / count as f32));
            }
        }
        let total: f32 = wanted.iter().sum();
        if total <= room {
            // A table nearly as wide as the page takes all of it.
            let spare = if total > room * 0.7 { (room - total) / count as f32 } else { 0.0 };
            return wanted.iter().map(|width| width + spare).collect();
        }
        let floor: f32 = least.iter().sum();
        let share = ((room - floor) / (total - floor).max(1.0)).clamp(0.0, 1.0);
        let widths: Vec<f32> = wanted.iter().zip(&least).map(|(want, least)| least + (want - least).max(0.0) * share).collect();
        let scale = room / widths.iter().sum::<f32>().max(1.0);
        widths.iter().map(|width| width * scale).collect()
    }

    fn row(&mut self, table: &Table, cells: &[Rich], widths: &[f32], left: f32, head: bool) {
        let layouts: Vec<_> = cells
            .iter()
            .zip(widths)
            .enumerate()
            .map(|(index, (cell, width))| {
                let side = table.columns.get(index).copied().unwrap_or_default();
                self.lay(cell, SMALL + 0.5, INK, head, Some(width - 2.0 * CELL.0), side)
            })
            .collect();
        let tallest = layouts.iter().map(Layout::height).fold(SMALL * 1.4, f32::max);
        let height = (tallest + 2.0 * CELL.1).min(BOTTOM - MARGIN);
        let pages = self.pages.len();
        self.need(if head { height + 30.0 } else { height });
        if !head && self.pages.len() > pages {
            // The names of the columns again, on the new page.
            self.row(table, &table.head, widths, left, true);
        }
        let (top, whole) = (self.y, widths.iter().sum::<f32>());
        if head {
            self.fill(left, top, whole, height, SHADE);
        }
        let mut x = left;
        for ((layout, cell), width) in layouts.iter().zip(cells).zip(widths) {
            self.draw(layout, &cell.text.as_str().into(), 0..layout.len(), x + CELL.0, top + CELL.1);
            x += width;
        }
        self.fill(left, top + height - 0.5, whole, 0.5, LINE);
        self.y += height;
    }

    /// Breaks words into lines at most `width` wide.
    fn lay(&mut self, words: &Rich, size: f32, color: [u8; 3], bold: bool, width: Option<f32>, side: Side) -> Layout<Ink> {
        let ink = Ink { color, ..Ink::default() };
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, &words.text, 1.0, false);
        builder.push_default(StyleProperty::Brush(ink.clone()));
        builder.push_default(StyleProperty::FontFamily(family(&SANS, GenericFamily::SansSerif)));
        builder.push_default(StyleProperty::FontSize(size));
        builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(if bold { 1.3 } else { 1.45 })));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        if bold {
            builder.push_default(StyleProperty::FontWeight(FontWeight::BOLD));
        }
        for (range, mark) in &words.marks {
            let range = range.clone();
            match mark {
                Mark::Bold => builder.push(StyleProperty::FontWeight(FontWeight::BOLD), range),
                Mark::Italic => builder.push(StyleProperty::FontStyle(FontStyle::Italic), range),
                Mark::Strike => builder.push(StyleProperty::Brush(Ink { strike: true, ..ink.clone() }), range),
                Mark::Code => {
                    builder.push(StyleProperty::FontFamily(family(&MONO, GenericFamily::Monospace)), range.clone());
                    builder.push(StyleProperty::FontSize(size * 0.94), range);
                }
                // The others lead into the user's own files, or run something.
                Mark::Link(url) if ["https://", "http://", "mailto:"].iter().any(|start| url.starts_with(start)) => {
                    let ink = Ink { color: LINK, link: Some(url.clone()), strike: false };
                    builder.push(StyleProperty::Brush(ink), range);
                }
                Mark::Link(_) => {}
            }
        }
        let mut layout = builder.build(&words.text);
        let alignment = match side {
            Side::Start => Alignment::Start,
            Side::Middle => Alignment::Center,
            Side::End => Alignment::End,
        };
        layout.set_alignment(alignment, Default::default());
        layout.break_all_lines(width);
        layout
    }

    /// Puts some lines on the page, the first one at `top`.
    fn draw(&mut self, layout: &Layout<Ink>, text: &std::rc::Rc<str>, lines: Range<usize>, left: f32, top: f32) {
        let mut origin = None;
        for number in lines {
            let Some(line) = layout.get(number) else { continue };
            let metrics = line.metrics();
            let line_top = metrics.baseline - metrics.line_height * 0.75;
            let shift = top - *origin.get_or_insert(line_top);
            let baseline = metrics.baseline + shift;
            let mut x = left + metrics.offset;
            for run in line.runs() {
                let Some(font) = self.font(&run) else {
                    x += run.advance();
                    continue;
                };
                let size = run.font_size();
                let mut group: Vec<KrillaGlyph> = Vec::new();
                let (mut style, mut start) = (None, x);
                for cluster in run.visual_clusters() {
                    if cluster.is_ligature_continuation() {
                        if let Some(glyph) = group.last_mut() {
                            glyph.text_range.end = glyph.text_range.end.max(cluster.text_range().end);
                        }
                        continue;
                    }
                    for glyph in cluster.glyphs() {
                        if style.is_some_and(|style| style != cluster.style_index()) {
                            let glyphs = std::mem::take(&mut group);
                            self.put(layout, style, &font, size, (start, x, baseline), glyphs, text);
                            start = x;
                        }
                        style = Some(cluster.style_index());
                        group.push(KrillaGlyph::new(
                            GlyphId::new(glyph.id),
                            glyph.advance / size,
                            glyph.x / size,
                            glyph.y / size,
                            0.0,
                            cluster.text_range(),
                            None,
                        ));
                        x += glyph.advance;
                    }
                }
                self.put(layout, style, &font, size, (start, x, baseline), group, text);
            }
        }
    }

    /// Letters of one style, from `start` to `end`, with the lines that go under or through them.
    #[allow(clippy::too_many_arguments)] // all of it comes from the loop above
    fn put(
        &mut self,
        layout: &Layout<Ink>,
        style: Option<u16>,
        font: &Font,
        size: f32,
        (start, end, y): (f32, f32, f32),
        glyphs: Vec<KrillaGlyph>,
        text: &std::rc::Rc<str>,
    ) {
        let Some(ink) = style.and_then(|style| layout.styles().get(usize::from(style))).map(|style| style.brush.clone())
        else {
            return;
        };
        if glyphs.is_empty() {
            return;
        }
        if let Some(url) = ink.link {
            self.fill(start, y + size * 0.12, end - start, 0.5, ink.color);
            if let Some(rect) = Rect::from_xywh(start, y - size, (end - start).max(0.1), size * 1.3) {
                self.page().push(Stroke::Link(rect, url));
            }
        }
        if ink.strike {
            self.fill(start, y - size * 0.28, end - start, 0.6, ink.color);
        }
        let mark = Stroke::Text {
            font: font.clone(),
            size,
            at: Point::from_xy(start, y),
            glyphs,
            text: text.clone(),
            color: ink.color,
        };
        self.page().push(mark);
    }

    fn font(&mut self, run: &parley::layout::Run<'_, Ink>) -> Option<Font> {
        let data = run.font();
        let settings: Vec<(Tag, f32)> = run
            .synthesis()
            .variation_settings()
            .map(|(tag, value)| (Tag::new(&tag.to_bytes()), value))
            .collect();
        let key = (data.data.id(), data.index, format!("{settings:?}"));
        self.known
            .entry(key)
            .or_insert_with(|| {
                let (bytes, _) = data.data.clone().into_raw_parts();
                Font::new_variable(bytes.into(), data.index, &settings)
            })
            .clone()
    }

    /// Numbers the pages, when there are several.
    fn number(&mut self) {
        let count = self.pages.len();
        if count < 2 {
            return;
        }
        let pages = std::mem::take(&mut self.pages);
        for (index, page) in pages.into_iter().enumerate() {
            self.pages.push(page);
            let number = Rich { text: format!("{} / {count}", index + 1), marks: Vec::new() };
            let layout = self.lay(&number, 8.5, SOFT, false, None, Side::Start);
            let x = (PAGE.0 - layout.full_width()) / 2.0;
            self.draw(&layout, &number.text.as_str().into(), 0..1, x, PAGE.1 - MARGIN * 0.62);
        }
    }

    fn bind(self, title: String) -> Result<Vec<u8>, Error> {
        let mut document = Document::new();
        document.set_metadata(Metadata::new().title(title).creator("Djinio".into()));
        let size = PageSettings::from_wh(PAGE.0, PAGE.1).ok_or(Error::Unreadable)?;
        for marks in self.pages {
            let mut page = document.start_page_with(size.clone());
            let mut links = Vec::new();
            let mut surface = page.surface();
            for mark in marks {
                match mark {
                    Stroke::Box(rect, color) => {
                        ink(&mut surface, color);
                        let mut path = PathBuilder::new();
                        path.push_rect(rect);
                        if let Some(path) = path.finish() {
                            surface.draw_path(&path);
                        }
                    }
                    Stroke::Text { font, size, at, glyphs, text, color } => {
                        ink(&mut surface, color);
                        surface.draw_glyphs(at, &glyphs, font, &text, size, false);
                    }
                    Stroke::Link(rect, url) => links.push((rect, url)),
                }
            }
            surface.finish();
            for (rect, url) in links {
                let link = LinkAnnotation::new(rect, Target::Action(LinkAction::new(url).into()));
                page.add_annotation(Annotation::new_link(link, None));
            }
            page.finish();
        }
        document.finish().map_err(|_| Error::Unreadable)
    }
}

/// Whether a marker is a box to tick, and ticked.
fn ticked(marker: &str) -> Option<bool> {
    [(DONE, true), (TO_DO, false)].into_iter().find_map(|(sign, done)| (marker == sign).then_some(done))
}

fn ink(surface: &mut Surface<'_>, [red, green, blue]: [u8; 3]) {
    let paint = rgb::Color::new(red, green, blue).into();
    surface.set_fill(Some(Fill { paint, opacity: NormalizedF32::ONE, rule: Default::default() }));
}

fn family(names: &'static [&'static str], generic: GenericFamily) -> FontFamily<'static> {
    let named = names.iter().map(|name| FontFamilyName::Named(Cow::Borrowed(name)));
    FontFamily::List(named.chain([FontFamilyName::Generic(generic)]).collect::<Vec<_>>().into())
}
