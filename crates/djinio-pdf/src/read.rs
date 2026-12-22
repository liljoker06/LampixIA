//! Reads the pages: hayro interprets them, and hands each letter with its place to a [`Listener`].

use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
    time::{Duration, Instant},
};

use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
        InterpreterSettings, SoftMask,
        font::{Glyph, GlyphRun},
        hayro_cmap::BfString,
        interpret_page,
        util::TransformExt,
    },
    hayro_syntax::{LoadPdfError, Pdf, page::Page as PdfPage},
    kurbo::{BezPath, Point, Rect},
    render,
    vello_cpu::color::palette::css::WHITE,
};

use crate::{
    Error, guarded,
    layout::{self, Letter},
};

/// A page as a model reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub text: String,
    /// It shows something, but holds no text worth reading: a scan, a photo.
    pub scanned: bool,
}

/// A page as it looks.
pub struct Picture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Pages read at most: beyond, no model could hold them anyway.
const MAX_PAGES: usize = 2_000;
/// A document made to be slow must not hold the app: what was read by then is kept.
const MAX_TIME: Duration = Duration::from_secs(20);
/// Fewer letters than this on a page with a picture: a page number, a stamp.
const FEW_LETTERS: usize = 25;

/// The text of each page, in reading order.
pub fn read(bytes: Vec<u8>) -> Result<Vec<Page>, Error> {
    guarded(|| {
        let pdf = open(bytes)?;
        let cache = InterpreterCache::new();
        let settings = InterpreterSettings::default();
        let started = Instant::now();
        let mut pages = Vec::new();
        for page in pdf.pages().iter().take(MAX_PAGES) {
            if started.elapsed() > MAX_TIME {
                break;
            }
            // One broken page doesn't take the others away.
            let read = catch_unwind(AssertUnwindSafe(|| listen(page, &cache, &settings)));
            pages.push(read.unwrap_or_default());
        }
        if pages.is_empty() { Err(Error::Unreadable) } else { Ok(pages) }
    })
}

/// What a page looks like (`index` from 0), `side` pixels on its longest side.
pub fn picture(bytes: Vec<u8>, index: usize, side: u16) -> Result<Picture, Error> {
    guarded(|| {
        let pdf = open(bytes)?;
        let page = pdf.pages().get(index).ok_or(Error::Unreadable)?;
        let (width, height) = page.render_dimensions();
        let scale = f32::from(side) / width.max(height).max(1.0);
        let settings = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let cache = RenderCache::new();
        let pixmap = render(page, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &settings);
        let (width, height) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
        if width == 0 || height == 0 {
            return Err(Error::Unreadable);
        }
        Ok(Picture { png: pixmap.into_png().map_err(|_| Error::Unreadable)?, width, height })
    })
}


fn open(bytes: Vec<u8>) -> Result<Pdf, Error> {
    Pdf::new(bytes).map_err(|error| match error {
        LoadPdfError::Decryption(_) => Error::Locked,
        LoadPdfError::Invalid => Error::Unreadable,
    })
}

fn listen<'a>(page: &'a PdfPage<'a>, cache: &InterpreterCache<'a>, settings: &InterpreterSettings) -> Page {
    let (width, height) = page.render_dimensions();
    let area = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    let turned = page.initial_transform(true).to_kurbo();
    let mut context = Context::new(turned, area, cache, page.xref(), settings.clone());
    let mut heard = Listener { area, ..Listener::default() };
    interpret_page(page, &mut context, &mut heard);

    let letters = heard.letters.iter().filter(|letter| !letter.text.trim().is_empty()).count();
    // Letters that only have a shape: as good as a picture.
    let lost = heard.unknown > letters;
    let scanned = (heard.pictures && letters < FEW_LETTERS) || (lost && heard.unknown >= FEW_LETTERS);
    Page { text: layout::text(heard.letters), scanned }
}

/// Keeps the letters a page draws, and lets the rest go.
#[derive(Default)]
struct Listener {
    area: Rect,
    letters: Vec<Letter>,
    seen: HashSet<(String, i32, i32)>,
    unknown: usize,
    pictures: bool,
}

impl Listener {
    fn hear(&mut self, glyph: &Glyph<'_>, place: hayro::kurbo::Affine) {
        let start = place * Point::ZERO;
        if !self.area.inflate(2.0, 2.0).contains(start) {
            return; // left out of the page: crop marks, notes to the printer
        }
        let text = match glyph.as_unicode() {
            Some(BfString::Char(char)) => char.to_string(),
            Some(BfString::String(text)) => text,
            None => {
                self.unknown += 1;
                return;
            }
        };
        let text: String = text.chars().filter(|c| !c.is_control() && !is_private(*c)).collect();
        if text.is_empty() {
            self.unknown += 1;
            return;
        }
        // Fonts are drawn on a square of 1000 units; those made of drawings have their own.
        let units = 1_000.0;
        let size = ((place * Point::new(0.0, units)) - start).hypot();
        let size = if (1.0..=300.0).contains(&size) { size } else { 10.0 };
        let along = (place * Point::new(units, 0.0)) - start;
        let advance = match glyph {
            Glyph::Outline(glyph) => glyph.advance_width(),
            Glyph::Type3(glyph) => glyph.advance_width(),
        };
        let width = advance.map_or(size / 2.0, |advance| along.hypot() * f64::from(advance) / units);
        // Bold is sometimes the same letter drawn twice, a hair apart.
        let near = |at: f64| (at / (size * 0.15)).round() as i32;
        if !text.trim().is_empty() && !self.seen.insert((text.clone(), near(start.x), near(start.y))) {
            return;
        }
        let level = along.hypot() > 0.0 && along.x > 0.0 && along.y.abs() < along.x * 0.2;
        self.letters.push(Letter { text, x: start.x, y: start.y, width: width.clamp(0.0, size * 4.0), size, level });
    }
}

/// Codes that fonts give to their own drawings (bullets, logos): they mean nothing elsewhere.
fn is_private(char: char) -> bool {
    matches!(char, '\u{e000}'..='\u{f8ff}' | '\u{fffd}')
}

impl<'a> Device<'a> for Listener {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            self.hear(glyph, props.transform * glyph.transform());
        }
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {
        self.pictures = true;
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
