//! Pixel buffer rendering backend using `tiny-skia` for drawing and
//! `cosmic-text` for font shaping and glyph rasterization.
//!
//! Gated behind the `pixbuf` feature flag.

use std::cell::RefCell;
use std::collections::{hash_map::Entry, HashMap};
use std::rc::Rc;

use cosmic_text::{Attrs, Family, Metrics, Shaping, Style, Weight};
use tiny_skia::{
    FillRule, GradientStop, Paint, PathBuilder, Rect, Shader, SpreadMode, Stroke, StrokeDash,
    Transform,
};

use crate::{
    BackgroundLayer, BackgroundRepeat, BorderRadiuses, BorderStyle, Borders, Color, ColorPoint,
    ConicGradient, DocumentContainer, DrawContext, FontDescription, FontHandle, FontMetrics,
    FontStyle, LinearGradient, ListMarker, ListStyleType, MediaFeatures, MediaType, Position,
    RadialGradient, Size, TextDecorationLine, TextTransform,
};

mod fallback;

/// Better Mail: a layout thread keeps one font database, glyph cache and set of shaped words.
/// `FontSystem::new` scans every installed font, and litehtml measures and draws each word
/// separately, so per-document copies made every opened message pay for the font scan and shape
/// the same words again.
#[derive(Clone)]
struct Shared {
    fonts: Rc<RefCell<cosmic_text::FontSystem>>,
    glyphs: Rc<RefCell<cosmic_text::SwashCache>>,
    faces: Rc<RefCell<HashMap<FaceKey, Rc<Face>>>>,
    fallbacks: Rc<RefCell<fallback::Fallbacks>>,
}

#[derive(PartialEq, Eq, Hash, Clone)]
struct FaceKey {
    family: String,
    size: u32,
    letter_spacing: u32,
    weight: u16,
    italic: bool,
}

/// A font at one physical size, with the words shaped in it so far.
struct Face {
    font: InstalledFont,
    size: f32,
    letter_spacing: f32,
    /// Metrics for one CSS pixel of font size.
    unit: UnitMetrics,
    words: RefCell<HashMap<Box<str>, Rc<Word>>>,
}

/// Better Mail: the installed font closest to what a style asks for. cosmic-text only takes a
/// family that has the exact weight and style, and otherwise changes the family.
#[derive(Clone)]
struct InstalledFont {
    id: cosmic_text::fontdb::ID,
    family: String,
    weight: Weight,
    style: Style,
    stretch: cosmic_text::Stretch,
    /// Drawn heavier or slanted, because the family has no such font.
    is_emboldened: bool,
    is_slanted: bool,
}

impl InstalledFont {
    fn new(face: &cosmic_text::fontdb::FaceInfo, weight: u16, italic: bool) -> Self {
        Self {
            id: face.id,
            family: face
                .families
                .first()
                .map(|(name, _)| name.clone())
                .unwrap_or_default(),
            weight: face.weight,
            style: face.style,
            stretch: face.stretch,
            is_emboldened: weight >= 600 && face.weight.0 < 600,
            is_slanted: italic && face.style == Style::Normal,
        }
    }

    /// The font of `family` with the closest style and weight, as CSS Fonts 4, 5.2 orders them.
    fn closest(
        db: &cosmic_text::fontdb::Database,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> Option<Self> {
        db.faces()
            .filter(|face| face.families.iter().any(|(name, _)| name == family))
            .min_by_key(|face| {
                (
                    face.stretch.to_number().abs_diff(5),
                    (face.style != Style::Normal) != italic,
                    weight_distance(weight, face.weight.0),
                    face.id,
                )
            })
            .map(|face| Self::new(face, weight, italic))
    }

    fn attrs(&self, letter_spacing: f32) -> Attrs<'_> {
        Attrs::new()
            .family(Family::Name(&self.family))
            .letter_spacing(letter_spacing)
            .weight(self.weight)
            .style(self.style)
            .stretch(self.stretch)
            .cache_key_flags(if self.is_slanted {
                cosmic_text::CacheKeyFlags::FAKE_ITALIC
            } else {
                cosmic_text::CacheKeyFlags::empty()
            })
    }
}

/// How far the weight `has` is from `wanted`: a normal weight looks up to medium first, a lighter
/// one for the lighter fonts and a bolder one for the bolder ones.
fn weight_distance(wanted: u16, has: u16) -> (u8, u16) {
    let rank = match wanted {
        400..=500 if has < wanted => 1,
        400..=500 if has > 500 => 2,
        ..400 if has > wanted => 1,
        501.. if has < wanted => 1,
        _ => 0,
    };
    (rank, wanted.abs_diff(has))
}

#[derive(Clone, Copy)]
struct UnitMetrics {
    ascent: f32,
    descent: f32,
    leading: f32,
    x_height: f32,
    ch_width: f32,
}

/// A shaped run: what measuring needs and what drawing needs.
struct Word {
    width: f32,
    glyphs: Vec<cosmic_text::LayoutGlyph>,
    /// How far the fonts that stand in for missing letters reach above and below the baseline in a
    /// line of normal height, for one CSS pixel of font size.
    fallback: Option<UnitMetrics>,
}

impl UnitMetrics {
    fn of(font: &cosmic_text::Font) -> Self {
        let swash = font.as_swash();
        let m = swash.metrics(&[]).scale(1.);
        Self {
            ascent: m.ascent,
            descent: m.descent,
            leading: m.leading,
            x_height: if m.x_height > 0. {
                m.x_height
            } else {
                m.ascent * 0.56
            },
            ch_width: 0.6,
        }
    }

    /// The space above and below the baseline in a line of normal height at `size`, in the whole
    /// pixels browsers use.
    fn line_extent(&self, size: f32) -> (f32, f32) {
        let (ascent, descent) = ((self.ascent * size).round(), (self.descent * size).round());
        let leading = (self.leading * size).round();
        let above = (leading / 2.).floor();
        (ascent + above, descent + leading - above)
    }
}

// Bounds for the per-thread caches; clearing is cheaper than tracking recency.
const MAX_WORDS: usize = 8 * 1024;
const MAX_FACES: usize = 256;
const MAX_GLYPHS: usize = 16 * 1024;

/// Physical pixels an image may be scaled to ahead of drawing.
const MAX_SCALED: u64 = 8_000_000;

/// Better Mail: an image whose pixels stay with their owner until it is drawn. Layout needs
/// only its size, and drawing scales it straight from there.
struct Picture {
    width: u32,
    height: u32,
    read: Box<ReadPixels>,
}

/// Receives an image's width, height and straight RGBA rows.
type PixelReader<'a> = dyn FnMut(u32, u32, &[u8]) + 'a;
/// Lends an image's pixels to the given reader, or never calls it when there are none.
type ReadPixels = dyn Fn(&mut PixelReader);

impl Picture {
    /// The premultiplied pixels at `width` x `height`.
    fn scaled(&self, width: u32, height: u32) -> Option<tiny_skia::Pixmap> {
        let mut scaled = None;
        (self.read)(&mut |w, h, rgba| {
            if rgba.len() as u64 != u64::from(w) * u64::from(h) * 4 {
                return;
            }
            // An opaque picture, as most are, already is premultiplied.
            if is_opaque(rgba) {
                scaled = resample((w, h), rgba, width, height);
            } else if let Some(source) = premultiply((w, h), rgba) {
                scaled = resample((w, h), &source, width, height);
            }
        });
        scaled
    }
}

fn is_opaque(rgba: &[u8]) -> bool {
    const ALPHA: u32 = u32::from_ne_bytes([0, 0, 0, 255]);
    // In runs, so that a transparent picture is known early and an opaque one is still checked
    // several pixels at a time.
    rgba.chunks(4096).all(|run| {
        let pixels = run.as_chunks::<4>().0.iter();
        pixels.fold(ALPHA, |all, pixel| all & u32::from_ne_bytes(*pixel)) == ALPHA
    })
}

fn premultiply(size: (u32, u32), rgba: &[u8]) -> Option<Vec<u8>> {
    use fast_image_resize as fir;
    let mut pixels = vec![0; rgba.len()];
    let from = fir::images::ImageRef::new(size.0, size.1, rgba, fir::PixelType::U8x4).ok()?;
    let mut to =
        fir::images::Image::from_slice_u8(size.0, size.1, &mut pixels, fir::PixelType::U8x4)
            .ok()?;
    fir::MulDiv::new().multiply_alpha(&from, &mut to).ok()?;
    Some(pixels)
}

thread_local! {
    static SHARED: Shared = Shared {
        fonts: Rc::new(RefCell::new(font_system())),
        glyphs: Rc::new(RefCell::new(cosmic_text::SwashCache::new())),
        faces: Rc::new(RefCell::new(HashMap::new())),
        fallbacks: Rc::default(),
    };
}

/// The installed fonts, with the generic families set to the ones the system's browsers use.
/// cosmic-text names fonts that are often missing and then falls back by script.
fn font_system() -> cosmic_text::FontSystem {
    let mut fonts = cosmic_text::FontSystem::new();
    let db = fonts.db_mut();
    for (generic, preferred) in [
        (
            "sans-serif",
            ["Arial", "Helvetica", "Liberation Sans", "DejaVu Sans"],
        ),
        (
            "serif",
            [
                "Times New Roman",
                "Times",
                "Liberation Serif",
                "DejaVu Serif",
            ],
        ),
        (
            "monospace",
            [
                "Courier New",
                "Courier",
                "Liberation Mono",
                "DejaVu Sans Mono",
            ],
        ),
    ] {
        let installed = |name: &str| {
            db.faces()
                .flat_map(|face| &face.families)
                .any(|(family, _)| family == name)
        };
        let Some(family) = system_family(generic)
            .filter(|name| installed(name))
            .or_else(|| {
                preferred
                    .iter()
                    .find(|name| installed(name))
                    .map(|n| n.to_string())
            })
        else {
            continue;
        };
        match generic {
            "sans-serif" => db.set_sans_serif_family(family),
            "serif" => db.set_serif_family(family),
            _ => db.set_monospace_family(family),
        }
    }
    fonts
}

/// What fontconfig resolves a generic family to. Other systems have fixed defaults.
#[cfg(all(unix, not(target_os = "macos")))]
fn system_family(generic: &str) -> Option<String> {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", generic])
        .output()
        .ok()?;
    String::from_utf8(output.stdout)
        .ok()
        .filter(|name| !name.is_empty())
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn system_family(_generic: &str) -> Option<String> {
    None
}

impl Shared {
    fn face(&self, key: FaceKey, size: f32, letter_spacing: f32) -> Rc<Face> {
        if let Some(face) = self.faces.borrow().get(&key) {
            return Rc::clone(face);
        }
        let mut fonts = self.fonts.borrow_mut();
        let font = installed_font(fonts.db(), &key);
        let mut face = Face {
            font,
            size,
            letter_spacing,
            unit: UnitMetrics {
                ascent: 0.8,
                descent: 0.2,
                leading: 0.,
                x_height: 0.5,
                ch_width: 0.6,
            },
            words: RefCell::default(),
        };
        // The font itself sets the line, also when it lacks digits.
        if let Some(font) = fonts.get_font(face.font.id) {
            face.unit = UnitMetrics::of(&font);
        }
        if let Some(zero) = face.shape(&mut fonts, None, "0").glyphs.first() {
            face.unit.ch_width = zero.w / size - letter_spacing;
        }
        let face = Rc::new(face);
        let mut faces = self.faces.borrow_mut();
        if faces.len() >= MAX_FACES {
            faces.clear();
        }
        faces.insert(key, Rc::clone(&face));
        face
    }
}

/// The font a style asks for, or the plain sans-serif one when its family has none.
fn installed_font(db: &cosmic_text::fontdb::Database, key: &FaceKey) -> InstalledFont {
    let family = font_family(&key.family);
    let named = db.family_name(&family);
    InstalledFont::closest(db, named, key.weight, key.italic)
        .or_else(|| {
            let plain = db.family_name(&Family::SansSerif);
            InstalledFont::closest(db, plain, key.weight, key.italic)
        })
        .or_else(|| {
            db.faces()
                .next()
                .map(|face| InstalledFont::new(face, key.weight, key.italic))
        })
        .unwrap_or_else(|| InstalledFont {
            id: cosmic_text::fontdb::ID::dummy(),
            family: key.family.clone(),
            weight: Weight(key.weight),
            style: Style::Normal,
            stretch: cosmic_text::Stretch::Normal,
            is_emboldened: false,
            is_slanted: false,
        })
}

impl Face {
    /// `fallbacks` finds the fonts for letters this one lacks; without it, cosmic-text does.
    fn shape(
        &self,
        fonts: &mut cosmic_text::FontSystem,
        fallbacks: Option<&mut fallback::Fallbacks>,
        text: &str,
    ) -> Word {
        // The line height only spaces lines, and a word is always one.
        let metrics = Metrics::new(self.size, self.size.max(1.));
        let mut buffer = cosmic_text::Buffer::new(fonts, metrics);
        // No width, so cosmic-text neither wraps (litehtml already broke the lines) nor moves
        // right-to-left text to a far right edge.
        buffer.set_size(fonts, None, None);
        let attrs = self.font.attrs(self.letter_spacing);
        // A separator inside a word shows as a space; cosmic-text would end the line there.
        let separated;
        let text = if text.contains(['\u{2028}', '\u{2029}']) {
            separated = text.replace(['\u{2028}', '\u{2029}'], " ");
            separated.as_str()
        } else {
            text
        };
        let runs = match fallbacks {
            Some(fallbacks) if !text.is_ascii() => fallbacks.split(fonts.db(), &self.font, text),
            _ => Vec::new(),
        };
        if runs.is_empty() {
            buffer.set_text(fonts, text, &attrs, Shaping::Advanced);
        } else {
            let spans = runs.iter().map(|(part, font)| {
                let font = font.as_ref().unwrap_or(&self.font);
                (*part, font.attrs(self.letter_spacing))
            });
            buffer.set_rich_text(fonts, spans, &attrs, Shaping::Advanced, None);
        }
        buffer.shape_until_scroll(fonts, false);
        let mut word = Word {
            width: 0.,
            glyphs: Vec::new(),
            fallback: None,
        };
        for run in buffer.layout_runs() {
            word.width += run.line_w.max(0.);
            word.glyphs.extend_from_slice(run.glyphs);
            if !runs.is_empty() {
                order_rtl_glyphs(&mut word.glyphs, run.rtl);
            }
        }
        if !text.is_ascii() {
            word.fallback = self.fallback_metrics(fonts, &word.glyphs);
        }
        if text.len() > 1 && text.contains(' ') && text.is_ascii() {
            word.width = self.width_across_spaces(fonts, text).unwrap_or(word.width);
        }
        word
    }

    /// The width of text with spaces in it. cosmic-text shapes the words on their own and loses the
    /// kerning at their edges.
    fn width_across_spaces(&self, fonts: &mut cosmic_text::FontSystem, text: &str) -> Option<f32> {
        let font = fonts.get_font(self.font.id)?;
        let face = font.rustybuzz();
        let mut buffer = cosmic_text::rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        let shaped = cosmic_text::rustybuzz::shape(face, &[], buffer);
        let advance: i32 = shaped.glyph_positions().iter().map(|p| p.x_advance).sum();
        let em =
            advance as f32 / face.units_per_em() as f32 + self.letter_spacing * shaped.len() as f32;
        Some(em * self.size)
    }

    /// The tallest of the other fonts among `glyphs`.
    fn fallback_metrics(
        &self,
        fonts: &mut cosmic_text::FontSystem,
        glyphs: &[cosmic_text::LayoutGlyph],
    ) -> Option<UnitMetrics> {
        let mut seen = self.font.id;
        let mut tallest: Option<UnitMetrics> = None;
        for glyph in glyphs {
            if glyph.font_id == self.font.id || glyph.font_id == seen {
                continue;
            }
            seen = glyph.font_id;
            let Some(font) = fonts.get_font(glyph.font_id) else {
                continue;
            };
            let unit = UnitMetrics::of(&font);
            tallest = Some(match tallest {
                Some(other) => UnitMetrics {
                    ascent: other.ascent.max(unit.ascent),
                    descent: other.descent.max(unit.descent),
                    leading: other.leading.max(unit.leading),
                    ..other
                },
                None => unit,
            });
        }
        tallest
    }

    /// `text` shaped in this face, from an earlier answer when there is one.
    fn word(&self, shared: &Shared, text: &str) -> Rc<Word> {
        if let Some(word) = self.words.borrow().get(text) {
            return Rc::clone(word);
        }
        let word = Rc::new(self.shape(
            &mut shared.fonts.borrow_mut(),
            Some(&mut shared.fallbacks.borrow_mut()),
            text,
        ));
        let mut words = self.words.borrow_mut();
        if words.len() >= MAX_WORDS {
            words.clear();
        }
        words.insert(text.into(), Rc::clone(&word));
        word
    }
}

/// cosmic-text turns a right-to-left word around as a whole, which swaps its parts when they are in
/// different fonts (a full stop after an Arabic word). Put the glyphs in the order of their letters.
fn order_rtl_glyphs(glyphs: &mut [cosmic_text::LayoutGlyph], is_rtl_line: bool) {
    for run in glyphs.chunk_by_mut(|a, b| a.level.is_rtl() == b.level.is_rtl()) {
        let first = &run[0];
        if !first.level.is_rtl() {
            continue;
        }
        if is_rtl_line {
            let mut right = first.x + first.w;
            run.sort_by_key(|glyph| glyph.start);
            for glyph in run {
                right -= glyph.w;
                glyph.x = right;
            }
        } else {
            let mut left = first.x;
            run.sort_by_key(|glyph| std::cmp::Reverse(glyph.start));
            for glyph in run {
                glyph.x = left;
                left += glyph.w;
            }
        }
    }
}

/// Internal font data associated with a font handle.
struct FontData {
    face: Rc<Face>,
    metrics: FontMetrics,
    decoration: TextDecorationLine,
    decoration_color: Color,
}

impl FontData {
    /// Better Mail: litehtml draws one word or space at a time. Use the glyph baseline
    /// and the full laid-out width so the rule continues through spaces on the same line.
    fn draw_decorations(
        &self,
        pixmap: &mut tiny_skia::Pixmap,
        clip: Option<&tiny_skia::Mask>,
        pos: Position,
        scale: f32,
        top: i32,
        baseline_y: i32,
    ) {
        let baseline = (top + baseline_y) as f32;
        let left = (pos.x * scale).trunc();
        let right = ((pos.x + pos.width) * scale).trunc();
        let thickness = (self.face.size / 16.).round().max(1.);
        let paint = PixbufContainer::solid_paint(self.decoration_color);
        let mut rule = |line, y: f32| {
            if !self.decoration.contains(line) {
                return;
            }
            if let Some(rect) = Rect::from_ltrb(left, y, right, y + thickness) {
                pixmap.fill_rect(rect, &paint, Transform::identity(), clip);
            }
        };
        rule(TextDecorationLine::UNDERLINE, baseline + thickness);
        rule(TextDecorationLine::OVERLINE, top as f32);
        rule(
            TextDecorationLine::LINE_THROUGH,
            baseline - (self.metrics.x_height * scale / 2.).round(),
        );
    }
}

/// A pixel buffer rendering backend that implements [`DocumentContainer`].
///
/// Uses `tiny-skia` for 2D drawing primitives and `cosmic-text` for text
/// shaping, layout, and glyph rasterization. All rendering happens on the
/// CPU into an in-memory RGBA pixel buffer.
pub struct PixbufContainer {
    pixmap: tiny_skia::Pixmap,
    // RefCell because `text_width` takes `&self` but cosmic-text needs `&mut`
    shared: Shared,
    fonts: Rc<RefCell<HashMap<usize, FontData>>>,
    next_font_id: usize,
    clip_stack: Vec<(Position, BorderRadiuses)>,
    cached_clip_mask: Option<tiny_skia::Mask>,
    clip_mask_dirty: bool,
    // The stack `cached_clip_mask` was built for, and the previous mask. Elements set and
    // remove the same clip around each draw call; each mask covers the whole surface.
    clip_key: Vec<(Position, BorderRadiuses)>,
    spare_clip: Option<(Vec<(Position, BorderRadiuses)>, tiny_skia::Mask)>,
    images: HashMap<String, Picture>,
    /// Images scaled to the physical size they are drawn at, for the tiles that share them.
    scaled: HashMap<(String, u32, u32), tiny_skia::Pixmap>,
    pending_images: Vec<(String, bool)>,
    /// URLs that have already been handed off for fetching. Prevents the same
    /// URL from being re-added to `pending_images` across document rebuilds.
    requested_images: std::collections::HashSet<String>,
    viewport: Position,
    base_url: String,
    caption: String,
    scale_factor: f32,
    /// Physical rows above the surface: drawing lands this far up, so one laid-out document can
    /// be drawn a tile at a time.
    origin: f32,
    ignore_overflow_clips: bool,
    last_anchor_click: Option<String>,
    current_cursor: String,
}

impl PixbufContainer {
    /// Create a new pixel buffer container with the given dimensions.
    ///
    /// Initializes a transparent pixmap and loads system fonts via cosmic-text.
    pub fn new(width: u32, height: u32) -> Self {
        Self::new_with_scale(width, height, 1.0)
    }

    /// Create a new pixel buffer container with the given logical dimensions
    /// and a display scale factor for HiDPI rendering.
    ///
    /// The internal pixmap is allocated at physical dimensions
    /// (`width * scale_factor`, `height * scale_factor`), while the viewport
    /// stores the logical size. At scale 1.0 this behaves identically to `new()`.
    pub fn new_with_scale(width: u32, height: u32, scale_factor: f32) -> Self {
        let phys_w = ((width as f32) * scale_factor).ceil() as u32;
        let phys_h = ((height as f32) * scale_factor).ceil() as u32;
        let pixmap =
            tiny_skia::Pixmap::new(phys_w.max(1), phys_h.max(1)).expect("failed to create pixmap");
        let shared = SHARED.with(Shared::clone);
        let glyphs = shared.glyphs.borrow().image_cache.len();
        if glyphs >= MAX_GLYPHS {
            shared.glyphs.borrow_mut().image_cache.clear();
        }
        Self {
            pixmap,
            shared,
            clip_key: Vec::new(),
            spare_clip: None,
            fonts: Rc::new(RefCell::new(HashMap::new())),
            next_font_id: 1,
            clip_stack: Vec::new(),
            cached_clip_mask: None,
            clip_mask_dirty: false,
            images: HashMap::new(),
            scaled: HashMap::new(),
            pending_images: Vec::new(),
            requested_images: std::collections::HashSet::new(),
            viewport: Position {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
            },
            base_url: String::new(),
            caption: String::new(),
            scale_factor,
            origin: 0.0,
            ignore_overflow_clips: false,
            last_anchor_click: None,
            current_cursor: String::new(),
        }
    }

    /// Better Mail: paint the whole surface opaque before drawing, so the result needs no
    /// compositing pass afterwards.
    pub fn fill(&mut self, color: Color) {
        self.pixmap.fill(tiny_skia::Color::from_rgba8(
            color.r, color.g, color.b, color.a,
        ));
    }

    /// Better Mail: take the rendered pixels, leaving a blank surface of the same size.
    pub fn take_pixels(&mut self) -> Vec<u8> {
        let blank = tiny_skia::Pixmap::new(self.width(), self.height());
        match blank {
            Some(blank) => std::mem::replace(&mut self.pixmap, blank).take(),
            None => self.pixmap.data().to_vec(),
        }
    }

    /// Get the rendered pixel data as premultiplied RGBA bytes.
    pub fn pixels(&self) -> &[u8] {
        self.pixmap.data()
    }

    /// Get the pixmap width.
    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    /// Get the pixmap height.
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Load an image from raw bytes, decoded with the `image` crate.
    ///
    /// The decoded pixels are stored internally and referenced by `url` during
    /// subsequent draw calls.
    pub fn load_image_data(&mut self, url: &str, data: &[u8]) {
        let Ok(img) = image::load_from_memory(data) else {
            return;
        };
        let rgba = img.into_rgba8();
        let (w, h) = (rgba.width(), rgba.height());
        let rgba = rgba.into_raw();
        self.load_image_with(url, w, h, move |reader| reader(w, h, &rgba));
    }

    /// Better Mail: load an image of `width` x `height` CSS pixels whose pixels the caller keeps.
    /// `read` lends them as width, height and straight RGBA rows when the image is drawn, so
    /// one that never comes into view costs nothing and may not even be decoded. They may have
    /// another resolution than the image's size.
    pub fn load_image_with(
        &mut self,
        url: &str,
        width: u32,
        height: u32,
        read: impl Fn(&mut PixelReader) + 'static,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        self.scaled.retain(|(name, ..), _| name != url);
        self.images.insert(
            url.to_string(),
            Picture {
                width,
                height,
                read: Box::new(read),
            },
        );
    }

    /// Draw selection highlight rectangles as a semi-transparent overlay.
    ///
    /// Call this **after** `doc.draw()` to render the selection on top.
    pub fn draw_selection_rects(&mut self, rects: &[crate::Position]) {
        self.ensure_clip_mask();
        let highlight = tiny_skia::Color::from_rgba8(100, 150, 255, 80);
        let paint = Paint {
            shader: Shader::SolidColor(highlight),
            anti_alias: false,
            ..Paint::default()
        };
        let transform = self.transform();
        for rect in rects {
            if let Some(r) = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height) {
                self.pixmap
                    .fill_rect(r, &paint, transform, self.cached_clip_mask.as_ref());
            }
        }
    }

    /// Get the current display scale factor.
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// Better Mail: draw from `rows` physical rows down the document, so the surface holds the
    /// tile starting there. Positions are scaled before the shift, so tiles meet without seams
    /// and fixed-position elements stay at the top of the document.
    pub fn set_origin(&mut self, rows: u32) {
        self.origin = rows as f32;
        self.cached_clip_mask = None;
        self.clip_key.clear();
        self.spare_clip = None;
        self.clip_mask_dirty = !self.clip_stack.is_empty();
    }

    /// Better Mail: the viewport litehtml lays out against (media queries, viewport units),
    /// independent of the surface allocated for drawing.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport.width = width;
        self.viewport.height = height;
    }

    /// Logical document coordinates to the surface.
    fn transform(&self) -> Transform {
        Transform::from_row(
            self.scale_factor,
            0.0,
            0.0,
            self.scale_factor,
            0.0,
            -self.origin,
        )
    }

    /// Better Mail: a box in document coordinates as the whole surface pixels it covers. Edges
    /// round one by one, as browsers snap backgrounds and borders, so boxes that share an edge
    /// share it exactly, without a seam or a blurred row between them.
    fn snapped(&self, pos: &Position) -> PixelRect {
        let (s, o) = (self.scale_factor, self.origin);
        PixelRect {
            left: (pos.x * s).round() as i32,
            top: (pos.y * s).round() as i32 - o as i32,
            right: ((pos.x + pos.width) * s).round() as i32,
            bottom: ((pos.y + pos.height) * s).round() as i32 - o as i32,
        }
    }

    /// Better Mail: the surface pixels the current clips leave, or `None` when a clip has
    /// rounded corners and only the mask describes it.
    fn clip_rect(&self) -> Option<PixelRect> {
        let mut area = PixelRect {
            left: 0,
            top: 0,
            right: self.pixmap.width() as i32,
            bottom: self.pixmap.height() as i32,
        };
        for (pos, radii) in &self.clip_stack {
            if is_rounded(radii) {
                return None;
            }
            area = area.intersect(&self.snapped(pos));
        }
        Some(area)
    }

    /// Better Mail: fill whole surface pixels. Skipping the path rasteriser and, for square
    /// clips, the mask turns the many flat boxes of a designed letter into memory fills.
    fn fill_pixels(&mut self, rect: PixelRect, color: Color) {
        if color.a == 0 {
            return;
        }
        let (rect, masked) = match self.clip_rect() {
            Some(clip) => (rect.intersect(&clip), false),
            None => {
                self.ensure_clip_mask();
                (rect, true)
            }
        };
        let Some(rect) = rect.to_rect() else {
            return;
        };
        let paint = Paint {
            anti_alias: false,
            ..Self::solid_paint(color)
        };
        let mask = self.cached_clip_mask.as_ref().filter(|_| masked);
        self.pixmap
            .fill_rect(rect, &paint, Transform::identity(), mask);
    }

    /// Better Mail: the solid sides of a box with square corners, in whole surface pixels. Sides
    /// of one colour are plain bands; sides of different colours meet on the corner's diagonal,
    /// which is also what makes the triangles designers build from borders.
    fn draw_square_borders(&mut self, borders: &Borders, pos: &Position) {
        let sides = [&borders.top, &borders.right, &borders.bottom, &borders.left];
        let widths = sides.map(|side| match side.style {
            BorderStyle::None | BorderStyle::Hidden => 0,
            _ if side.width <= 0.0 => 0,
            // A side never disappears: browsers round its width down, but to a pixel at least.
            _ => ((side.width * self.scale_factor) as i32).max(1),
        });
        let outer = self.snapped(pos);
        let inset = |by: [i32; 4]| PixelRect {
            left: outer.left + by[3],
            top: outer.top + by[0],
            right: outer.right - by[1],
            bottom: outer.bottom - by[2],
        };
        let double = sides
            .iter()
            .zip(widths)
            .all(|(side, width)| width == 0 || (side.style == BorderStyle::Double && width >= 3));
        if double {
            let line = widths.map(|width| (width + 1) / 3);
            let second = [0, 1, 2, 3].map(|side| widths[side] - line[side]);
            let colors = sides.map(|side| side.color);
            self.draw_border_bands(colors, outer, inset(line));
            self.draw_border_bands(colors, inset(second), inset(widths));
            return;
        }
        let shades = [0, 1, 2, 3].map(|side| SideShades::of(sides[side], side, widths[side]));
        let [outside, inside] = [
            |shades: &SideShades| shades.outer,
            |shades: &SideShades| shades.inner,
        ]
        .map(|color| [0, 1, 2, 3].map(|side| color(&shades[side])));
        if outside == inside {
            self.draw_border_bands(outside, outer, inset(widths));
            return;
        }
        // The halves of an odd width: the first from the top or left is the wider one.
        let half = [0, 1, 2, 3].map(|side| match side {
            0 | 3 => (widths[side] + 1) / 2,
            _ => widths[side] / 2,
        });
        self.draw_border_bands(outside, outer, inset(half));
        self.draw_border_bands(inside, inset(half), inset(widths));
    }

    /// Fill the band between two nested boxes, each side in its colour.
    fn draw_border_bands(&mut self, sides: [Color; 4], outer: PixelRect, inner: PixelRect) {
        let present = [
            inner.top > outer.top,
            inner.right < outer.right,
            inner.bottom < outer.bottom,
            inner.left > outer.left,
        ];
        let mut colors = (0..4).filter(|side| present[*side]).map(|side| sides[side]);
        let Some(first) = colors.next() else {
            return;
        };
        if colors.all(|color| color == first) {
            let bands = [
                PixelRect {
                    bottom: inner.top,
                    ..outer
                },
                PixelRect {
                    top: inner.bottom,
                    ..outer
                },
                PixelRect {
                    top: inner.top,
                    right: inner.left,
                    bottom: inner.bottom,
                    ..outer
                },
                PixelRect {
                    top: inner.top,
                    left: inner.right,
                    bottom: inner.bottom,
                    ..outer
                },
            ];
            for band in bands {
                self.fill_pixels(band, first);
            }
            return;
        }
        self.ensure_clip_mask();
        let corners = |rect: PixelRect| {
            [
                (rect.left, rect.top),
                (rect.right, rect.top),
                (rect.right, rect.bottom),
                (rect.left, rect.bottom),
            ]
            .map(|(x, y)| (x as f32, y as f32))
        };
        let (outside, inside) = (corners(outer), corners(inner));
        for side in 0..4 {
            if !present[side] || sides[side].a == 0 {
                continue;
            }
            let next = (side + 1) % 4;
            let mut path = PathBuilder::new();
            path.move_to(outside[side].0, outside[side].1);
            for corner in [outside[next], inside[next], inside[side]] {
                path.line_to(corner.0, corner.1);
            }
            path.close();
            if let Some(path) = path.finish() {
                self.pixmap.fill_path(
                    &path,
                    &Self::solid_paint(sides[side]),
                    FillRule::Winding,
                    Transform::identity(),
                    self.cached_clip_mask.as_ref(),
                );
            }
        }
    }

    /// When enabled, CSS overflow clips (`set_clip`/`del_clip`) are ignored
    /// during drawing. This allows a full-document render where no content
    /// is clipped by `overflow: hidden` or `overflow: auto` containers.
    pub fn set_ignore_overflow_clips(&mut self, ignore: bool) {
        self.ignore_overflow_clips = ignore;
    }

    /// Take the last anchor click URL, if any.
    ///
    /// Returns `Some(url)` when `on_anchor_click` was triggered by litehtml
    /// (via `Document::on_lbutton_up`), clearing the stored value.
    pub fn take_anchor_click(&mut self) -> Option<String> {
        self.last_anchor_click.take()
    }

    /// Drain and return image URLs discovered during layout that haven't been
    /// loaded yet. The consumer is responsible for fetching the data and calling
    /// `load_image_data` with the result.
    pub fn take_pending_images(&mut self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.pending_images)
    }

    /// Clear all pending/requested image tracking. Call on navigation so
    /// the new page's images are discovered fresh.
    pub fn clear_pending_images(&mut self) {
        self.pending_images.clear();
        self.requested_images.clear();
    }

    /// Get the current CSS cursor value set by litehtml (e.g. `"pointer"`, `"default"`).
    pub fn cursor(&self) -> &str {
        &self.current_cursor
    }

    /// Resize the pixmap, clearing all existing content.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.resize_with_scale(width, height, self.scale_factor);
    }

    /// Resize the pixmap with a new scale factor, clearing all existing content.
    pub fn resize_with_scale(&mut self, width: u32, height: u32, scale_factor: f32) {
        self.scale_factor = scale_factor;
        let phys_w = ((width as f32) * scale_factor).ceil() as u32;
        let phys_h = ((height as f32) * scale_factor).ceil() as u32;
        self.pixmap =
            tiny_skia::Pixmap::new(phys_w.max(1), phys_h.max(1)).expect("failed to create pixmap");
        self.scaled.clear();
        self.viewport.width = width as f32;
        self.viewport.height = height as f32;
        self.cached_clip_mask = None;
        self.clip_key.clear();
        self.spare_clip = None;
        self.clip_mask_dirty = !self.clip_stack.is_empty();
    }

    /// Rebuild the cached clip mask if the clip stack has changed since the
    /// last build. After this call `self.cached_clip_mask` is up to date and
    /// can be passed to draw operations via `self.cached_clip_mask.as_ref()`.
    fn ensure_clip_mask(&mut self) {
        if !self.clip_mask_dirty {
            return;
        }
        self.clip_mask_dirty = false;

        if self.clip_stack.is_empty() {
            if let Some(mask) = self.cached_clip_mask.take() {
                self.spare_clip = Some((std::mem::take(&mut self.clip_key), mask));
            }
            return;
        }
        if self.cached_clip_mask.is_some() && self.clip_key == self.clip_stack {
            return;
        }
        let previous = self
            .cached_clip_mask
            .take()
            .map(|mask| (std::mem::take(&mut self.clip_key), mask));
        if let Some((key, mask)) = self.spare_clip.take() {
            if key == self.clip_stack {
                self.clip_key = key;
                self.cached_clip_mask = Some(mask);
                self.spare_clip = previous;
                return;
            }
        }
        self.spare_clip = previous;
        self.cached_clip_mask = self.build_clip_mask();
        self.clip_key = self.clip_stack.clone();
    }

    fn build_clip_mask(&self) -> Option<tiny_skia::Mask> {
        let w = self.pixmap.width();
        let h = self.pixmap.height();
        let mut mask = tiny_skia::Mask::new(w, h)?;
        let s = self.scale_factor;
        let o = self.origin;
        if let Some(area) = self.clip_rect() {
            // Rectangular clips intersect to one rectangle: fill only its area.
            for row in area.top..area.bottom {
                let start = row as usize * w as usize;
                mask.data_mut()[start + area.left as usize..start + area.right as usize].fill(255);
            }
            return Some(mask);
        }

        // Intersect each clip rect (scale logical positions to physical)
        for (index, (pos, radii)) in self.clip_stack.iter().enumerate() {
            let scaled_radii = BorderRadiuses {
                top_left_x: radii.top_left_x * s,
                top_left_y: radii.top_left_y * s,
                top_right_x: radii.top_right_x * s,
                top_right_y: radii.top_right_y * s,
                bottom_right_x: radii.bottom_right_x * s,
                bottom_right_y: radii.bottom_right_y * s,
                bottom_left_x: radii.bottom_left_x * s,
                bottom_left_y: radii.bottom_left_y * s,
            };
            let path = build_rounded_rect_path(
                pos.x * s,
                pos.y * s - o,
                pos.width * s,
                pos.height * s,
                &scaled_radii,
            );
            if index == 0 {
                if let Some(path) = path {
                    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
                }
                continue;
            }
            let Some(mut clip_mask) = tiny_skia::Mask::new(w, h) else {
                continue;
            };
            if let Some(path) = path {
                clip_mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
            }
            intersect_masks(&mut mask, &clip_mask);
        }
        Some(mask)
    }

    /// Create a `Paint` with a solid color.
    fn solid_paint(color: Color) -> Paint<'static> {
        Paint {
            shader: Shader::SolidColor(tiny_skia::Color::from_rgba8(
                color.r, color.g, color.b, color.a,
            )),
            anti_alias: true,
            ..Paint::default()
        }
    }

    /// Return a closure that measures text width for a given font handle.
    ///
    /// The closure captures shared references to the font system and font map,
    /// so it can be used independently of `&self` (e.g. passed into litehtml
    /// callbacks).
    pub fn text_measure_fn(&self) -> impl Fn(&str, FontHandle) -> f32 {
        let fonts = Rc::clone(&self.fonts);
        let shared = self.shared.clone();
        let scale_factor = self.scale_factor;
        move |text: &str, font: FontHandle| -> f32 {
            let fonts_ref = fonts.borrow();
            let Some(font_data) = fonts_ref.get(&font.0) else {
                return text.len() as f32 * 8.0;
            };
            font_data.face.word(&shared, text).width / scale_factor
        }
    }
}

/// Better Mail: litehtml supplies a CSS family list. Pick one installed family for
/// measurement and drawing, keeping the font database's spelling for cosmic-text.
fn resolve_family(list: &str) -> String {
    thread_local! {
        static FAMILIES: HashMap<String, String> = SHARED.with(|shared| {
            shared.fonts.borrow().db().faces()
                .flat_map(|face| &face.families)
                .map(|(name, _)| (name.to_lowercase(), name.clone()))
                .collect()
        });
    }
    let installed = |name: &str| FAMILIES.with(|families| families.get(name).cloned());
    for name in list.split(',') {
        let name = name.trim().trim_matches(['"', '\'']).to_lowercase();
        if !matches!(font_family(&name), Family::Name(_)) {
            return name;
        }
        let found = installed(&name).or_else(|| {
            metric_aliases(&name)
                .iter()
                .find_map(|alias| installed(alias))
        });
        if let Some(installed) = found {
            return installed;
        }
    }
    "sans-serif".into()
}

/// Families with the same letter widths as a common one that may be missing, as browsers
/// substitute them. Mail is laid out for these fonts, so a generic one breaks lines elsewhere.
fn metric_aliases(name: &str) -> &'static [&'static str] {
    match name {
        "arial" | "helvetica" => &[
            "arial",
            "helvetica",
            "liberation sans",
            "arimo",
            "nimbus sans",
        ],
        "times new roman" | "times" => &[
            "times new roman",
            "times",
            "liberation serif",
            "tinos",
            "nimbus roman",
        ],
        "courier new" | "courier" => &[
            "courier new",
            "courier",
            "liberation mono",
            "cousine",
            "nimbus mono ps",
        ],
        "arial narrow" => &["liberation sans narrow"],
        "calibri" => &["carlito"],
        "cambria" => &["caladea"],
        "georgia" => &["gelasio"],
        _ => &[],
    }
}

fn font_family(name: &str) -> Family<'_> {
    match name {
        "serif" => Family::Serif,
        "sans-serif" | "sans serif" | "system-ui" | "ui-sans-serif" => Family::SansSerif,
        "monospace" | "ui-monospace" => Family::Monospace,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        name => Family::Name(name),
    }
}

/// Whole surface pixels, from `left`, `top` up to but not including `right`, `bottom`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PixelRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl PixelRect {
    /// The shared area; empty (never inverted) when the two do not meet.
    fn intersect(&self, other: &Self) -> Self {
        let (left, top) = (self.left.max(other.left), self.top.max(other.top));
        Self {
            left,
            top,
            right: self.right.min(other.right).max(left),
            bottom: self.bottom.min(other.bottom).max(top),
        }
    }

    fn to_rect(self) -> Option<Rect> {
        if self.right <= self.left || self.bottom <= self.top {
            return None;
        }
        Rect::from_ltrb(
            self.left as f32,
            self.top as f32,
            self.right as f32,
            self.bottom as f32,
        )
    }
}

/// Copy `image` over `area`, repeated from `origin`. Both already have the same scale, so this
/// is a row copy where the image is opaque; `area` lies within the surface.
fn copy_tiled(
    surface: &mut tiny_skia::Pixmap,
    image: &tiny_skia::Pixmap,
    origin: (i32, i32),
    area: PixelRect,
) {
    let stride = surface.width() as usize * 4;
    let (width, height) = (image.width() as i32, image.height() as i32);
    let (source, target) = (image.data(), surface.data_mut());
    for y in area.top..area.bottom {
        let row = (y - origin.1).rem_euclid(height) as usize * width as usize * 4;
        let mut x = area.left;
        while x < area.right {
            let skip = (x - origin.0).rem_euclid(width);
            let count = (width - skip).min(area.right - x) as usize * 4;
            let from = row + skip as usize * 4;
            let to = y as usize * stride + x as usize * 4;
            copy_over(&mut target[to..to + count], &source[from..from + count]);
            x += width - skip;
        }
    }
}

/// Draw one run of premultiplied pixels over another, copying opaque stretches whole.
fn copy_over(target: &mut [u8], source: &[u8]) {
    let (target, source) = (target.as_chunks_mut::<4>().0, source.as_chunks::<4>().0);
    let mut at = 0;
    while at < source.len() {
        let opaque = source[at..].iter().take_while(|p| p[3] == 255).count();
        if opaque > 0 {
            target[at..at + opaque].copy_from_slice(&source[at..at + opaque]);
            at += opaque;
            continue;
        }
        let alpha = source[at][3];
        if alpha > 0 {
            let rest = u32::from(255 - alpha);
            for (to, from) in target[at].iter_mut().zip(source[at]) {
                *to = from.saturating_add(((u32::from(*to) * rest + 127) / 255) as u8);
            }
        }
        at += 1;
    }
}

/// Resample premultiplied pixels to exactly `width` x `height`. Averages when shrinking, where
/// sampling a pattern per pixel skips source rows and shimmers.
fn resample(size: (u32, u32), pixels: &[u8], width: u32, height: u32) -> Option<tiny_skia::Pixmap> {
    use fast_image_resize as fir;
    let mut out = tiny_skia::Pixmap::new(width, height)?;
    if size == (width, height) {
        out.data_mut().copy_from_slice(pixels);
        return Some(out);
    }
    let from = fir::images::ImageRef::new(size.0, size.1, pixels, fir::PixelType::U8x4).ok()?;
    let mut to =
        fir::images::Image::from_slice_u8(width, height, out.data_mut(), fir::PixelType::U8x4)
            .ok()?;
    // Bilinear weighs every source pixel under a shrunk one and never overshoots, so colours
    // stay within their alpha.
    let options = fir::ResizeOptions::new()
        .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::Bilinear))
        .use_alpha(false);
    fir::Resizer::new().resize(&from, &mut to, &options).ok()?;
    Some(out)
}

/// Intersect two masks by taking the minimum alpha of each pixel.
fn intersect_masks(dst: &mut tiny_skia::Mask, src: &tiny_skia::Mask) {
    let dst_data = dst.data_mut();
    let src_data = src.data();
    let len = dst_data.len().min(src_data.len());
    for i in 0..len {
        dst_data[i] = dst_data[i].min(src_data[i]);
    }
}

/// Whether any corner of `radii` is rounded.
fn is_rounded(radii: &BorderRadiuses) -> bool {
    [
        radii.top_left_x,
        radii.top_left_y,
        radii.top_right_x,
        radii.top_right_y,
        radii.bottom_right_x,
        radii.bottom_right_y,
        radii.bottom_left_x,
        radii.bottom_left_y,
    ]
    .iter()
    .any(|r| *r > 0.0)
}

/// Better Mail: CSS shrinks every radius by one factor when the radii along any side add up
/// to more than that side (Backgrounds 3, "Overlapping Curves"). Clamping each radius to half
/// its own side instead stretches an unfitted pill (`border-radius: 999px`) into an ellipse.
fn fit_radii(radii: &BorderRadiuses, w: f32, h: f32) -> BorderRadiuses {
    // A corner with either radius zero (or negative) is square.
    let corner = |x: f32, y: f32| {
        if x > 0.0 && y > 0.0 {
            (x, y)
        } else {
            (0.0, 0.0)
        }
    };
    let (tl_x, tl_y) = corner(radii.top_left_x, radii.top_left_y);
    let (tr_x, tr_y) = corner(radii.top_right_x, radii.top_right_y);
    let (br_x, br_y) = corner(radii.bottom_right_x, radii.bottom_right_y);
    let (bl_x, bl_y) = corner(radii.bottom_left_x, radii.bottom_left_y);
    let fit = |side: f32, sum: f32| {
        if sum > side && sum > 0.0 {
            side.max(0.0) / sum
        } else {
            1.0
        }
    };
    let f = fit(w, tl_x + tr_x)
        .min(fit(w, bl_x + br_x))
        .min(fit(h, tl_y + bl_y))
        .min(fit(h, tr_y + br_y));
    BorderRadiuses {
        top_left_x: tl_x * f,
        top_left_y: tl_y * f,
        top_right_x: tr_x * f,
        top_right_y: tr_y * f,
        bottom_right_x: br_x * f,
        bottom_right_y: br_y * f,
        bottom_left_x: bl_x * f,
        bottom_left_y: bl_y * f,
    }
}

/// Better Mail: the radii of an edge `inset` inside a rounded edge (top, right, bottom, left):
/// each radius less the inset along its axis, as CSS derives the padding edge from the border
/// edge. A corner whose inset is deeper than its radius is square.
fn inset_radii(radii: &BorderRadiuses, [top, right, bottom, left]: [f32; 4]) -> BorderRadiuses {
    BorderRadiuses {
        top_left_x: (radii.top_left_x - left).max(0.0),
        top_left_y: (radii.top_left_y - top).max(0.0),
        top_right_x: (radii.top_right_x - right).max(0.0),
        top_right_y: (radii.top_right_y - top).max(0.0),
        bottom_right_x: (radii.bottom_right_x - right).max(0.0),
        bottom_right_y: (radii.bottom_right_y - bottom).max(0.0),
        bottom_left_x: (radii.bottom_left_x - left).max(0.0),
        bottom_left_y: (radii.bottom_left_y - bottom).max(0.0),
    }
}

/// Build a rounded rectangle path. Falls back to a plain rect if all radii
/// are zero.
fn build_rounded_rect_path(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radii: &BorderRadiuses,
) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    push_rounded_rect(&mut pb, x, y, w, h, radii);
    pb.finish()
}

/// Append a closed rounded rectangle to `pb`, fitting its radii to the box as CSS does.
fn push_rounded_rect(pb: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, radii: &BorderRadiuses) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    if !is_rounded(radii) {
        if let Some(rect) = Rect::from_xywh(x, y, w, h) {
            pb.push_rect(rect);
        }
        return;
    }
    let BorderRadiuses {
        top_left_x: tl_x,
        top_left_y: tl_y,
        top_right_x: tr_x,
        top_right_y: tr_y,
        bottom_right_x: br_x,
        bottom_right_y: br_y,
        bottom_left_x: bl_x,
        bottom_left_y: bl_y,
    } = fit_radii(radii, w, h);

    // Magic number for approximating a quarter circle with a cubic bezier
    const K: f32 = 0.552_284_8;

    // Start at top-left, after the TL corner
    pb.move_to(x + tl_x, y);

    // Top edge -> top-right corner
    pb.line_to(x + w - tr_x, y);
    if tr_x > 0.0 && tr_y > 0.0 {
        pb.cubic_to(
            x + w - tr_x * (1.0 - K),
            y,
            x + w,
            y + tr_y * (1.0 - K),
            x + w,
            y + tr_y,
        );
    }

    // Right edge -> bottom-right corner
    pb.line_to(x + w, y + h - br_y);
    if br_x > 0.0 && br_y > 0.0 {
        pb.cubic_to(
            x + w,
            y + h - br_y * (1.0 - K),
            x + w - br_x * (1.0 - K),
            y + h,
            x + w - br_x,
            y + h,
        );
    }

    // Bottom edge -> bottom-left corner
    pb.line_to(x + bl_x, y + h);
    if bl_x > 0.0 && bl_y > 0.0 {
        pb.cubic_to(
            x + bl_x * (1.0 - K),
            y + h,
            x,
            y + h - bl_y * (1.0 - K),
            x,
            y + h - bl_y,
        );
    }

    // Left edge -> top-left corner
    pb.line_to(x, y + tl_y);
    if tl_x > 0.0 && tl_y > 0.0 {
        pb.cubic_to(
            x,
            y + tl_y * (1.0 - K),
            x + tl_x * (1.0 - K),
            y,
            x + tl_x,
            y,
        );
    }

    pb.close();
}

/// Convert a litehtml color + offset pair to tiny-skia gradient stops.
fn color_points_to_stops(points: &[ColorPoint]) -> Vec<GradientStop> {
    points
        .iter()
        .map(|cp| {
            let pos = cp.offset.clamp(0.0, 1.0);
            let color =
                tiny_skia::Color::from_rgba8(cp.color.r, cp.color.g, cp.color.b, cp.color.a);
            GradientStop::new(pos, color)
        })
        .collect()
}

impl DocumentContainer for PixbufContainer {
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn create_font(&mut self, descr: &FontDescription) -> (FontHandle, FontMetrics) {
        let size = descr.size();
        let s = self.scale_factor;
        let physical_size = size * s;

        let letter_spacing = descr.letter_spacing() / size.max(1.);
        let key = FaceKey {
            family: resolve_family(descr.family()),
            size: physical_size.to_bits(),
            letter_spacing: letter_spacing.to_bits(),
            weight: descr.weight() as u16,
            italic: descr.style() == FontStyle::Italic,
        };
        // Better Mail: cosmic-text takes tracking in em, independent of display scale.
        let face = self.shared.face(key, physical_size, letter_spacing);

        // Better Mail: a line is as tall as the font says, rounded the way browsers round it, so
        // `line-height: normal` takes the same room. In CSS pixels, to lay out alike at any scale.
        let unit = face.unit;
        let (ascent, descent) = ((unit.ascent * size).round(), (unit.descent * size).round());
        let leading = (unit.leading * size).round();
        let metrics = FontMetrics {
            font_size: size,
            height: ascent + descent + leading,
            ascent,
            descent,
            x_height: unit.x_height * size,
            ch_width: unit.ch_width * size,
            draw_spaces: true,
            sub_shift: size / 5. + 1.,
            super_shift: size / 3. + 1.,
        };

        let id = self.next_font_id;
        self.next_font_id += 1;
        self.fonts.borrow_mut().insert(
            id,
            FontData {
                face,
                metrics,
                decoration: descr.decoration_line(),
                decoration_color: descr.decoration_color(),
            },
        );

        (FontHandle(id), metrics)
    }

    fn delete_font(&mut self, font: FontHandle) {
        self.fonts.borrow_mut().remove(&font.0);
    }

    fn text_width(&self, text: &str, font: FontHandle) -> f32 {
        let fonts = self.fonts.borrow();
        let Some(font_data) = fonts.get(&font.0) else {
            return text.len() as f32 * 8.0;
        };
        font_data.face.word(&self.shared, text).width / self.scale_factor
    }

    fn fallback_extent(&self, text: &str, font: FontHandle) -> Option<(f32, f32)> {
        let fonts = self.fonts.borrow();
        let font_data = fonts.get(&font.0)?;
        let word = font_data.face.word(&self.shared, text);
        Some(word.fallback?.line_extent(font_data.metrics.font_size))
    }

    fn draw_text(
        &mut self,
        _hdc: DrawContext,
        text: &str,
        font: FontHandle,
        color: Color,
        pos: Position,
    ) {
        self.ensure_clip_mask();
        let fonts = self.fonts.borrow();
        let Some(font_data) = fonts.get(&font.0) else {
            return;
        };

        let word = font_data.face.word(&self.shared, text);
        let mut fs = self.shared.fonts.borrow_mut();
        let mut swash = self.shared.glyphs.borrow_mut();

        // Scale logical positions from litehtml to physical pixel coords
        let draw_x = pos.x * self.scale_factor;
        let draw_y = (pos.y * self.scale_factor) as i32 - self.origin as i32;
        let baseline_y = (font_data.metrics.ascent * self.scale_factor).round() as i32;
        let pix_w = self.pixmap.width() as i32;
        let pix_h = self.pixmap.height() as i32;

        if font_data.decoration != TextDecorationLine::NONE {
            font_data.draw_decorations(
                &mut self.pixmap,
                self.cached_clip_mask.as_ref(),
                pos,
                self.scale_factor,
                draw_y,
                baseline_y,
            );
        }
        // A family without a bold font is drawn twice, a little apart.
        let passes: &[f32] = if font_data.face.font.is_emboldened {
            &[0., 1. / 28.]
        } else {
            &[0.]
        };
        for pass in passes {
            let draw_x = draw_x + pass * font_data.face.size;
            for glyph in &word.glyphs {
                // Words start between pixels; the glyph cache keeps a few offsets of each glyph.
                let physical = glyph.physical((draw_x, 0.0), 1.0);

                if let Some(image) = swash.get_image(&mut fs, physical.cache_key).as_ref() {
                    let gx = physical.x + image.placement.left;
                    let gy = draw_y + baseline_y + physical.y - image.placement.top;

                    match image.content {
                        cosmic_text::SwashContent::Mask => {
                            blend_glyph(
                                &mut self.pixmap,
                                self.cached_clip_mask.as_ref(),
                                (gx, gy),
                                (image.placement.width, &image.data),
                                color,
                            );
                        }
                        cosmic_text::SwashContent::Color => {
                            // RGBA color glyphs (emoji, etc.)
                            let mut i = 0;
                            for off_y in 0..image.placement.height as i32 {
                                for off_x in 0..image.placement.width as i32 {
                                    let px = gx + off_x;
                                    let py = gy + off_y;
                                    if px >= 0 && px < pix_w && py >= 0 && py < pix_h {
                                        let r = image.data[i];
                                        let g = image.data[i + 1];
                                        let b = image.data[i + 2];
                                        let a = image.data[i + 3];
                                        if a > 0 {
                                            blend_pixel(
                                                self.pixmap.data_mut(),
                                                pix_w as u32,
                                                px as u32,
                                                py as u32,
                                                r,
                                                g,
                                                b,
                                                a,
                                                self.cached_clip_mask.as_ref(),
                                            );
                                        }
                                    }
                                    i += 4;
                                }
                            }
                        }
                        cosmic_text::SwashContent::SubpixelMask => {
                            // Not supported, treat as regular mask using luminance
                            let mut i = 0;
                            for off_y in 0..image.placement.height as i32 {
                                for off_x in 0..image.placement.width as i32 {
                                    let px = gx + off_x;
                                    let py = gy + off_y;
                                    if px >= 0 && px < pix_w && py >= 0 && py < pix_h {
                                        // Use green channel as alpha approximation
                                        let alpha = if i + 2 < image.data.len() {
                                            image.data[i + 1]
                                        } else {
                                            0
                                        };
                                        if alpha > 0 {
                                            let a = (alpha as u32 * color.a as u32 + 127) / 255;
                                            blend_pixel(
                                                self.pixmap.data_mut(),
                                                pix_w as u32,
                                                px as u32,
                                                py as u32,
                                                color.r,
                                                color.g,
                                                color.b,
                                                a as u8,
                                                self.cached_clip_mask.as_ref(),
                                            );
                                        }
                                    }
                                    i += 3;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn draw_list_marker(&mut self, _hdc: DrawContext, marker: &ListMarker) {
        let marker_type = marker.marker_type();

        // Numbered markers delegate to draw_text (which manages its own clip mask)
        match marker_type {
            ListStyleType::None
            | ListStyleType::Circle
            | ListStyleType::Disc
            | ListStyleType::Square => {}
            _ => {
                let idx = marker.index();
                let text = format!("{}.", idx);
                let font_id = marker.font();
                let color = marker.color();
                let pos = marker.pos();
                self.draw_text(DrawContext::default(), &text, font_id, color, pos);
                return;
            }
        }

        self.ensure_clip_mask();
        let pos = marker.pos();
        let color = marker.color();
        let paint = Self::solid_paint(color);
        let transform = self.transform();

        match marker_type {
            ListStyleType::Disc => {
                let cx = pos.x + pos.width / 2.0;
                let cy = pos.y + pos.height / 2.0;
                let r = pos.width.min(pos.height) / 2.0;
                if let Some(path) = build_circle_path(cx, cy, r) {
                    self.pixmap.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        transform,
                        self.cached_clip_mask.as_ref(),
                    );
                }
            }
            ListStyleType::Circle => {
                let cx = pos.x + pos.width / 2.0;
                let cy = pos.y + pos.height / 2.0;
                let r = pos.width.min(pos.height) / 2.0;
                if let Some(path) = build_circle_path(cx, cy, r) {
                    let stroke = Stroke {
                        width: 1.0,
                        ..Stroke::default()
                    };
                    self.pixmap.stroke_path(
                        &path,
                        &paint,
                        &stroke,
                        transform,
                        self.cached_clip_mask.as_ref(),
                    );
                }
            }
            ListStyleType::Square => {
                if let Some(rect) = Rect::from_xywh(pos.x, pos.y, pos.width, pos.height) {
                    self.pixmap
                        .fill_rect(rect, &paint, transform, self.cached_clip_mask.as_ref());
                }
            }
            _ => {}
        }
    }

    fn load_image(&mut self, src: &str, _baseurl: &str, redraw_on_ready: bool) {
        if src.is_empty() || self.images.contains_key(src) || self.requested_images.contains(src) {
            return;
        }
        self.requested_images.insert(src.to_string());
        self.pending_images.push((src.to_string(), redraw_on_ready));
    }

    fn get_image_size(&self, src: &str, _baseurl: &str) -> Size {
        if let Some(pm) = self.images.get(src) {
            Size {
                width: pm.width as f32,
                height: pm.height as f32,
            }
        } else {
            Size::default()
        }
    }

    fn draw_image(
        &mut self,
        _hdc: DrawContext,
        layer: &BackgroundLayer,
        url: &str,
        _base_url: &str,
    ) {
        // Better Mail: draw the image into the box litehtml computed (`origin_box` holds an
        // `<img>`'s content box or a background tile after background-size and -position),
        // tiled per background-repeat within the clip box. Upstream drew the decoded pixels
        // at their natural size, so a 716 px logo in a 140 px cell showed only its corner.
        let radii = layer.border_radius();
        let clip_rect = self.clip_rect().filter(|_| !is_rounded(&radii));
        if clip_rect.is_none() {
            self.ensure_clip_mask();
        }
        let origin = layer.origin_box();
        if origin.width <= 0.0 || origin.height <= 0.0 {
            return;
        }
        let tile = self.snapped(&origin);
        let mut area = self.snapped(&layer.clip_box());
        let repeat = layer.repeat();
        if matches!(
            repeat,
            BackgroundRepeat::NoRepeat | BackgroundRepeat::RepeatY
        ) {
            area.left = area.left.max(tile.left);
            area.right = area.right.min(tile.right);
        }
        if matches!(
            repeat,
            BackgroundRepeat::NoRepeat | BackgroundRepeat::RepeatX
        ) {
            area.top = area.top.max(tile.top);
            area.bottom = area.bottom.min(tile.bottom);
        }
        let area = area.intersect(&clip_rect.unwrap_or(PixelRect {
            left: 0,
            top: 0,
            right: self.pixmap.width() as i32,
            bottom: self.pixmap.height() as i32,
        }));
        let Some(rect) = area.to_rect() else {
            return;
        };
        // Scale once to whole surface pixels, then copy: each tile of a long letter, and each
        // repetition of a background, reuses the result.
        let Some(picture) = self.images.get(url) else {
            return;
        };
        let width = (tile.right - tile.left).max(1) as u32;
        let height = (tile.bottom - tile.top).max(1) as u32;
        // One too large to keep scaled stays at its own size, and the pattern below scales it.
        let size = if u64::from(width) * u64::from(height) <= MAX_SCALED {
            (width, height)
        } else {
            (picture.width, picture.height)
        };
        let img = match self.scaled.entry((url.to_owned(), size.0, size.1)) {
            Entry::Occupied(kept) => kept.into_mut(),
            Entry::Vacant(free) => {
                let Some(scaled) = picture.scaled(size.0, size.1) else {
                    return;
                };
                free.insert(scaled)
            }
        };
        let (sx, sy) = (width as f32 / size.0 as f32, height as f32 / size.1 as f32);
        if clip_rect.is_some() && sx == 1. && sy == 1. {
            copy_tiled(&mut self.pixmap, img, (tile.left, tile.top), area);
            return;
        }
        let quality = if sx == 1. && sy == 1. {
            tiny_skia::FilterQuality::Nearest
        } else {
            tiny_skia::FilterQuality::Bilinear
        };
        let spread = if repeat == BackgroundRepeat::NoRepeat {
            SpreadMode::Pad
        } else {
            SpreadMode::Repeat
        };
        let paint = Paint {
            shader: tiny_skia::Pattern::new(
                img.as_ref(),
                spread,
                quality,
                1.0,
                Transform::from_row(sx, 0.0, 0.0, sy, tile.left as f32, tile.top as f32),
            ),
            anti_alias: false,
            ..Paint::default()
        };
        let border = layer.border_box();
        if !is_rounded(&radii) {
            let mask = self.cached_clip_mask.as_ref();
            self.pixmap.fill_rect(
                rect,
                &paint,
                Transform::identity(),
                mask.filter(|_| clip_rect.is_none()),
            );
            return;
        }
        let (s, o) = (self.scale_factor, self.origin);
        // Rounded corners (avatars, cards): fill the rounded border box within the painted area.
        // The path is in surface pixels because the pattern already maps image to surface.
        let scaled = BorderRadiuses {
            top_left_x: radii.top_left_x * s,
            top_left_y: radii.top_left_y * s,
            top_right_x: radii.top_right_x * s,
            top_right_y: radii.top_right_y * s,
            bottom_right_x: radii.bottom_right_x * s,
            bottom_right_y: radii.bottom_right_y * s,
            bottom_left_x: radii.bottom_left_x * s,
            bottom_left_y: radii.bottom_left_y * s,
        };
        let Some(path) = build_rounded_rect_path(
            border.x * s,
            border.y * s - o,
            border.width * s,
            border.height * s,
            &scaled,
        ) else {
            return;
        };
        let Some(mut mask) = tiny_skia::Mask::new(self.pixmap.width(), self.pixmap.height()) else {
            return;
        };
        mask.fill_path(
            &PathBuilder::from_rect(rect),
            FillRule::Winding,
            false,
            Transform::identity(),
        );
        if let Some(existing) = &self.cached_clip_mask {
            intersect_masks(&mut mask, existing);
        }
        self.pixmap.fill_path(
            &path,
            &Paint {
                anti_alias: true,
                ..paint
            },
            FillRule::Winding,
            Transform::identity(),
            Some(&mask),
        );
    }

    fn draw_solid_fill(&mut self, _hdc: DrawContext, layer: &BackgroundLayer, color: Color) {
        if color.a == 0 {
            return;
        }
        let border = layer.border_box();
        let radii = layer.border_radius();
        if !is_rounded(&radii) {
            let rect = self.snapped(&border);
            self.fill_pixels(rect, color);
            return;
        }
        let paint = Self::solid_paint(color);
        self.ensure_clip_mask();
        let transform = self.transform();

        if let Some(path) =
            build_rounded_rect_path(border.x, border.y, border.width, border.height, &radii)
        {
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                transform,
                self.cached_clip_mask.as_ref(),
            );
        }
    }

    fn draw_linear_gradient(
        &mut self,
        _hdc: DrawContext,
        layer: &BackgroundLayer,
        gradient: &LinearGradient,
    ) {
        let points = gradient.color_points();
        let stops = color_points_to_stops(&points);

        if stops.len() < 2 {
            if let Some(cp) = points.first() {
                self.draw_solid_fill(DrawContext::default(), layer, cp.color);
            }
            return;
        }

        self.ensure_clip_mask();
        let border = layer.border_box();
        let radii = layer.border_radius();
        let start = gradient.start();
        let end = gradient.end();
        let transform = self.transform();

        let shader = tiny_skia::LinearGradient::new(
            // Better Mail: litehtml places the endpoints in document coordinates already.
            tiny_skia::Point::from_xy(start.x, start.y),
            tiny_skia::Point::from_xy(end.x, end.y),
            stops,
            SpreadMode::Pad,
            // Better Mail: the fill below maps document to surface coordinates for the shader
            // too, so the gradient is built in document coordinates.
            Transform::identity(),
        );

        if let Some(shader) = shader {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };

            if let Some(path) =
                build_rounded_rect_path(border.x, border.y, border.width, border.height, &radii)
            {
                self.pixmap.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    transform,
                    self.cached_clip_mask.as_ref(),
                );
            }
        }
    }

    fn draw_radial_gradient(
        &mut self,
        _hdc: DrawContext,
        layer: &BackgroundLayer,
        gradient: &RadialGradient,
    ) {
        let points = gradient.color_points();
        let stops = color_points_to_stops(&points);

        if stops.len() < 2 {
            if let Some(cp) = points.first() {
                self.draw_solid_fill(DrawContext::default(), layer, cp.color);
            }
            return;
        }

        self.ensure_clip_mask();
        let border = layer.border_box();
        let radii = layer.border_radius();
        let center = gradient.position();
        let radius = gradient.radius();
        let transform = self.transform();

        // Better Mail: litehtml places the center in document coordinates already.
        let center = tiny_skia::Point::from_xy(center.x, center.y);
        let r = radius.x.max(radius.y).max(0.001);

        let shader = tiny_skia::RadialGradient::new(
            center,
            center,
            r,
            stops,
            SpreadMode::Pad,
            // Better Mail: the fill below maps document to surface coordinates for the shader
            // too, so the gradient is built in document coordinates.
            Transform::identity(),
        );

        if let Some(shader) = shader {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };

            if let Some(path) =
                build_rounded_rect_path(border.x, border.y, border.width, border.height, &radii)
            {
                self.pixmap.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    transform,
                    self.cached_clip_mask.as_ref(),
                );
            }
        }
    }

    fn draw_conic_gradient(
        &mut self,
        _hdc: DrawContext,
        layer: &BackgroundLayer,
        gradient: &ConicGradient,
    ) {
        // Conic gradients are not natively supported by tiny-skia.
        // Fill with the first color stop as a fallback.
        let points = gradient.color_points();
        if let Some(cp) = points.first() {
            self.draw_solid_fill(DrawContext::default(), layer, cp.color);
        }
    }

    fn draw_borders(
        &mut self,
        _hdc: DrawContext,
        borders: &Borders,
        draw_pos: Position,
        _root: bool,
    ) {
        let uniform = [&borders.right, &borders.bottom, &borders.left]
            .iter()
            .all(|side| **side == borders.top);
        if uniform && borders.top.width <= 0.0 {
            return;
        }
        self.ensure_clip_mask();
        let transform = self.transform();
        if is_rounded(&borders.radius) {
            draw_rounded_borders(
                &mut self.pixmap,
                self.cached_clip_mask.as_ref(),
                borders,
                draw_pos,
                transform,
            );
            return;
        }
        if [&borders.top, &borders.right, &borders.bottom, &borders.left]
            .iter()
            .all(|side| !matches!(side.style, BorderStyle::Dashed | BorderStyle::Dotted))
        {
            self.draw_square_borders(borders, &draw_pos);
            return;
        }
        let x = draw_pos.x;
        let y = draw_pos.y;
        let w = draw_pos.width;
        let h = draw_pos.height;

        // Draw each border side
        draw_border_side(
            &mut self.pixmap,
            self.cached_clip_mask.as_ref(),
            &borders.top,
            x,
            y,
            w,
            borders.top.width,
            true,
            transform,
        );

        draw_border_side(
            &mut self.pixmap,
            self.cached_clip_mask.as_ref(),
            &borders.bottom,
            x,
            y + h - borders.bottom.width,
            w,
            borders.bottom.width,
            true,
            transform,
        );

        draw_border_side(
            &mut self.pixmap,
            self.cached_clip_mask.as_ref(),
            &borders.left,
            x,
            y,
            borders.left.width,
            h,
            false,
            transform,
        );

        draw_border_side(
            &mut self.pixmap,
            self.cached_clip_mask.as_ref(),
            &borders.right,
            x + w - borders.right.width,
            y,
            borders.right.width,
            h,
            false,
            transform,
        );
    }

    fn set_caption(&mut self, caption: &str) {
        self.caption = caption.to_string();
    }

    fn set_base_url(&mut self, base_url: &str) {
        self.base_url = base_url.to_string();
    }

    fn on_anchor_click(&mut self, url: &str) {
        self.last_anchor_click = Some(url.to_string());
    }

    fn set_cursor(&mut self, cursor: &str) {
        self.current_cursor = cursor.to_string();
    }

    fn set_clip(&mut self, pos: Position, radius: BorderRadiuses) {
        if self.ignore_overflow_clips {
            return;
        }
        self.clip_stack.push((pos, radius));
        self.clip_mask_dirty = true;
    }

    fn del_clip(&mut self) {
        if self.ignore_overflow_clips {
            return;
        }
        self.clip_stack.pop();
        self.clip_mask_dirty = true;
    }

    fn get_viewport(&self) -> Position {
        self.viewport
    }

    fn get_media_features(&self) -> MediaFeatures {
        MediaFeatures {
            media_type: MediaType::Screen,
            width: self.viewport.width,
            height: self.viewport.height,
            device_width: self.viewport.width * self.scale_factor,
            device_height: self.viewport.height * self.scale_factor,
            color: 8,
            color_index: 0,
            monochrome: 0,
            resolution: 96.0 * self.scale_factor,
        }
    }

    fn transform_text(&self, text: &str, tt: TextTransform) -> String {
        match tt {
            TextTransform::Uppercase => text.to_uppercase(),
            TextTransform::Lowercase => text.to_lowercase(),
            TextTransform::Capitalize => {
                let mut result = String::with_capacity(text.len());
                let mut capitalize_next = true;
                for ch in text.chars() {
                    if capitalize_next && ch.is_alphabetic() {
                        for upper in ch.to_uppercase() {
                            result.push(upper);
                        }
                        capitalize_next = false;
                    } else {
                        result.push(ch);
                        if ch.is_whitespace() {
                            capitalize_next = true;
                        }
                    }
                }
                result
            }
            TextTransform::None => text.to_string(),
        }
    }
}

/// Better Mail: draw one glyph's coverage, `width` wide with its top left corner `at`, in
/// `color`. Text is most of what a letter draws, so this works row by row.
fn blend_glyph(
    surface: &mut tiny_skia::Pixmap,
    clip: Option<&tiny_skia::Mask>,
    at: (i32, i32),
    (width, coverage): (u32, &[u8]),
    color: Color,
) {
    if width == 0 {
        return;
    }
    let (surface_width, surface_height) = (surface.width() as i32, surface.height() as i32);
    let from = (-at.0).clamp(0, width as i32) as usize;
    let to = (surface_width - at.0).clamp(0, width as i32) as usize;
    if from >= to {
        return;
    }
    let pixels = surface.data_mut().as_chunks_mut::<4>().0;
    let ink = [color.r, color.g, color.b, 255].map(u32::from);
    for (y, row) in (at.1..).zip(coverage.chunks_exact(width as usize)) {
        if y < 0 || y >= surface_height {
            continue;
        }
        let start = y as usize * surface_width as usize + (at.0 + from as i32) as usize;
        let range = start..start + (to - from);
        let clip = clip.map(|mask| &mask.data()[range.clone()]);
        for (index, (pixel, coverage)) in pixels[range].iter_mut().zip(&row[from..to]).enumerate() {
            let mut alpha = u32::from(*coverage);
            if alpha == 0 {
                continue;
            }
            if color.a != 255 {
                alpha = (alpha * u32::from(color.a) + 127) / 255;
            }
            if let Some(clip) = clip {
                alpha = (alpha * u32::from(clip[index]) + 127) / 255;
            }
            for (channel, ink) in pixel.iter_mut().zip(ink) {
                *channel = ((ink * alpha + u32::from(*channel) * (255 - alpha) + 127) / 255) as u8;
            }
        }
    }
}

/// Blend a single pixel onto the pixmap data using source-over compositing.
///
/// The pixmap stores premultiplied RGBA, so we convert accordingly.
#[allow(clippy::too_many_arguments)]
fn blend_pixel(
    data: &mut [u8],
    width: u32,
    x: u32,
    y: u32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
    mask: Option<&tiny_skia::Mask>,
) {
    if a == 0 {
        return;
    }

    // Apply clip mask
    let pixel_offset = y as usize * width as usize + x as usize;
    let effective_a = if let Some(mask) = mask {
        let mask_data = mask.data();
        if pixel_offset >= mask_data.len() {
            return;
        }
        let mask_val = mask_data[pixel_offset];
        if mask_val == 0 {
            return;
        }
        ((a as u32 * mask_val as u32 + 127) / 255) as u8
    } else {
        a
    };

    if effective_a == 0 {
        return;
    }

    let idx = pixel_offset * 4;
    if idx + 3 >= data.len() {
        return;
    }

    // Source in premultiplied alpha
    let sa = effective_a as u32;
    let sr = (r as u32 * sa + 127) / 255;
    let sg = (g as u32 * sa + 127) / 255;
    let sb = (b as u32 * sa + 127) / 255;

    // Destination (already premultiplied)
    let dr = data[idx] as u32;
    let dg = data[idx + 1] as u32;
    let db = data[idx + 2] as u32;
    let da = data[idx + 3] as u32;

    // Source-over: out = src + dst * (1 - src_alpha)
    let inv_sa = 255 - sa;
    data[idx] = (sr + (dr * inv_sa + 127) / 255).min(255) as u8;
    data[idx + 1] = (sg + (dg * inv_sa + 127) / 255).min(255) as u8;
    data[idx + 2] = (sb + (db * inv_sa + 127) / 255).min(255) as u8;
    data[idx + 3] = (sa + (da * inv_sa + 127) / 255).min(255) as u8;
}

/// Better Mail: a rounded box draws its border as the ring between the rounded border edge
/// and the padding edge, whose radii are the outer radii less the border widths. Drawing
/// straight side rectangles instead leaves square corners around a rounded background.
fn draw_rounded_borders(
    pixmap: &mut tiny_skia::Pixmap,
    clip: Option<&tiny_skia::Mask>,
    borders: &Borders,
    pos: Position,
    transform: Transform,
) {
    let sides = [&borders.top, &borders.right, &borders.bottom, &borders.left];
    // A side without a style takes no room, so the padding edge meets the outer edge there.
    let width = |border: &crate::Border| match border.style {
        BorderStyle::None | BorderStyle::Hidden => 0.0,
        _ => border.width.max(0.0),
    };
    let visible = |border: &crate::Border| width(border) > 0.0 && border.color.a > 0;
    let widths = sides.map(width);
    let [top, right, bottom, left] = widths;
    let (x, y, w, h) = (pos.x, pos.y, pos.width, pos.height);
    let outer = fit_radii(&borders.radius, w, h);

    let Some(outer_path) = build_rounded_rect_path(x, y, w, h, &outer) else {
        return;
    };
    // The padding edge. Its radii are fitted to the padding box, so in a short or narrow box
    // its corners are tighter than the outer ones and may reach past the outer edge.
    let (iw, ih) = ((w - left - right).max(0.0), (h - top - bottom).max(0.0));
    let inner_radii = fit_radii(&inset_radii(&outer, widths), iw, ih);
    // Every border paint keeps to the ring: inside the outer edge and not inside the padding
    // edge (and inside the current clip).
    let Some(mut ring) = tiny_skia::Mask::new(pixmap.width(), pixmap.height()) else {
        return;
    };
    ring.fill_path(&outer_path, FillRule::Winding, true, transform);
    if let Some(inner_path) = build_rounded_rect_path(x + left, y + top, iw, ih, &inner_radii) {
        if let Some(mut inner) = tiny_skia::Mask::new(pixmap.width(), pixmap.height()) {
            inner.fill_path(&inner_path, FillRule::Winding, true, transform);
            subtract_mask(&mut ring, &inner);
        }
    }
    if let Some(clip) = clip {
        intersect_masks(&mut ring, clip);
    }
    // The line midway through each side, for dashed and dotted strokes, and the distance along
    // it to the middle of each side's straight part, where that side centres its pattern.
    let half = widths.map(|width| width / 2.0);
    let (mx, my, mw, mh) = (
        x + half[3],
        y + half[0],
        w - half[1] - half[3],
        h - half[0] - half[2],
    );
    let middle_radii = fit_radii(&inset_radii(&outer, half), mw, mh);
    let midline = build_rounded_rect_path(mx, my, mw, mh, &middle_radii);
    let centres = side_centres(mw, mh, &middle_radii);

    let paint_side =
        |pixmap: &mut tiny_skia::Pixmap, index: usize, mask: Option<&tiny_skia::Mask>| {
            let border = sides[index];
            let paint = Paint {
                shader: Shader::SolidColor(tiny_skia::Color::from_rgba8(
                    border.color.r,
                    border.color.g,
                    border.color.b,
                    border.color.a,
                )),
                anti_alias: true,
                ..Paint::default()
            };
            let (on, off) = match border.style {
                BorderStyle::Dashed => (border.width * 3.0, border.width * 3.0),
                BorderStyle::Dotted => (0.001, border.width * 2.0),
                _ => (0.0, 0.0),
            };
            // A dash (or dot) sits on the middle of the side, so both ends of it match.
            let dash = StrokeDash::new(
                vec![on, off],
                (on / 2.0 - centres[index]).rem_euclid(on + off),
            );
            // The ring mask already carries the anti-aliased edges, so solid fills and dashes
            // reach past the band and let the mask cut them; anti-aliasing both would fade the
            // edges. Dots keep their size to stay round.
            match (dash, &midline) {
                (Some(dash), Some(midline)) => {
                    let dotted = border.style == BorderStyle::Dotted;
                    let stroke = Stroke {
                        width: border.width + if dotted { 0.0 } else { 2.0 },
                        line_cap: if dotted {
                            tiny_skia::LineCap::Round
                        } else {
                            tiny_skia::LineCap::Butt
                        },
                        dash: Some(dash),
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(midline, &paint, &stroke, transform, mask);
                }
                _ => {
                    if let Some(rect) = Rect::from_xywh(x - 1.0, y - 1.0, w + 2.0, h + 2.0) {
                        pixmap.fill_rect(rect, &paint, transform, mask);
                    }
                }
            }
        };

    // Four identical visible sides paint the whole ring, or stroke the whole midline, at once.
    if visible(sides[0]) && sides.iter().all(|border| **border == *sides[0]) {
        paint_side(pixmap, 0, Some(&ring));
        return;
    }
    // Otherwise each visible side paints its own part of the ring: the quad between its outer
    // corners and, at each end, where the line from the outer corner through the padding-edge
    // corner meets the chord of that corner's inner curve (as browsers split border sides).
    // Neighbours share that line exactly, and a side's whole band lies inside its quad. A
    // dashed or dotted side is stroked at its own width, so its stroke stops at the ring
    // where a missing or thinner neighbour begins.
    // Per corner (top left, top right, bottom right, bottom left): outer point, padding-edge
    // point, the inner curve's radii and the direction into the box.
    let corners = [
        (
            (x, y),
            (x + left, y + top),
            (inner_radii.top_left_x, inner_radii.top_left_y),
            (1.0, 1.0),
        ),
        (
            (x + w, y),
            (x + left + iw, y + top),
            (inner_radii.top_right_x, inner_radii.top_right_y),
            (-1.0, 1.0),
        ),
        (
            (x + w, y + h),
            (x + left + iw, y + top + ih),
            (inner_radii.bottom_right_x, inner_radii.bottom_right_y),
            (-1.0, -1.0),
        ),
        (
            (x, y + h),
            (x + left, y + top + ih),
            (inner_radii.bottom_left_x, inner_radii.bottom_left_y),
            (1.0, -1.0),
        ),
    ];
    let splits = corners.map(|(outer, inner, (rx, ry), (sx, sy))| {
        if rx > 0.0 && ry > 0.0 {
            corner_split(
                outer,
                inner,
                (inner.0 + sx * rx, inner.1),
                (inner.0, inner.1 + sy * ry),
            )
        } else {
            inner
        }
    });
    for (index, border) in sides.iter().enumerate() {
        if !visible(border) {
            continue;
        }
        // The side runs clockwise from corner `index` to corner `index + 1`.
        let next = (index + 1) % 4;
        let region = [
            corners[index].0,
            corners[next].0,
            splits[next],
            splits[index],
        ];
        let Some(mut mask) = tiny_skia::Mask::new(pixmap.width(), pixmap.height()) else {
            continue;
        };
        let Some((&(x0, y0), rest)) = region.split_first() else {
            continue;
        };
        let mut polygon = PathBuilder::new();
        polygon.move_to(x0, y0);
        for &(px, py) in rest {
            polygon.line_to(px, py);
        }
        polygon.close();
        let Some(polygon) = polygon.finish() else {
            continue;
        };
        mask.fill_path(&polygon, FillRule::Winding, true, transform);
        intersect_masks(&mut mask, &ring);
        paint_side(pixmap, index, Some(&mask));
    }
}

/// Remove `src` from `dst`: each pixel keeps its coverage outside `src`.
fn subtract_mask(dst: &mut tiny_skia::Mask, src: &tiny_skia::Mask) {
    for (d, s) in dst.data_mut().iter_mut().zip(src.data()) {
        *d = ((u16::from(*d) * u16::from(255 - *s) + 127) / 255) as u8;
    }
}

/// Distances along a rounded rectangle's outline, from the start of its top edge and going
/// clockwise, to the middle of each straight side (top, right, bottom, left). The radii `r` must
/// already fit the box. Corners count as quarter ellipses (Ramanujan's approximation).
fn side_centres(w: f32, h: f32, r: &BorderRadiuses) -> [f32; 4] {
    let arc = |a: f32, b: f32| {
        std::f32::consts::FRAC_PI_4 * (3.0 * (a + b) - ((3.0 * a + b) * (a + 3.0 * b)).sqrt())
    };
    let sides = [
        w - r.top_left_x - r.top_right_x,
        h - r.top_right_y - r.bottom_right_y,
        w - r.bottom_left_x - r.bottom_right_x,
        h - r.top_left_y - r.bottom_left_y,
    ];
    // The corner after each side: top right, bottom right, bottom left, top left.
    let corners = [
        arc(r.top_right_x, r.top_right_y),
        arc(r.bottom_right_x, r.bottom_right_y),
        arc(r.bottom_left_x, r.bottom_left_y),
    ];
    let mut start = 0.0;
    let mut centres = [0.0; 4];
    for index in 0..4 {
        centres[index] = start + sides[index] / 2.0;
        if index < 3 {
            start += sides[index] + corners[index];
        }
    }
    centres
}

/// Where the line from a box's `outer` corner through its padding-edge corner `inner` meets the
/// chord from `start` to `end` across that corner's inner curve, or `inner` when they are
/// parallel.
fn corner_split(
    outer: (f32, f32),
    inner: (f32, f32),
    start: (f32, f32),
    end: (f32, f32),
) -> (f32, f32) {
    let (dx, dy) = (inner.0 - outer.0, inner.1 - outer.1);
    let (ex, ey) = (end.0 - start.0, end.1 - start.1);
    let det = dx * ey - dy * ex;
    if det.abs() < 1e-6 {
        return inner;
    }
    let s = ((start.0 - outer.0) * ey - (start.1 - outer.1) * ex) / det;
    (outer.0 + dx * s, outer.1 + dy * s)
}

/// Better Mail: the colours a side of a box shows. `inset`, `outset`, `groove` and `ridge` light
/// the box from the top left, with the shades browsers use.
struct SideShades {
    outer: Color,
    inner: Color,
}

impl SideShades {
    /// `side` counts from the top clockwise; `width` is in surface pixels.
    fn of(border: &crate::Border, side: usize, width: i32) -> Self {
        let (dark, light) = border_shades(border.color);
        let faces_light = matches!(side, 0 | 3);
        let (outer, inner) = match border.style {
            BorderStyle::Outset if faces_light => (light, light),
            BorderStyle::Outset => (dark, dark),
            BorderStyle::Inset if faces_light => (dark, dark),
            BorderStyle::Inset => (light, light),
            BorderStyle::Groove | BorderStyle::Ridge if width > 1 => {
                if (border.style == BorderStyle::Groove) == faces_light {
                    (dark, light)
                } else {
                    (light, dark)
                }
            }
            _ => (border.color, border.color),
        };
        Self { outer, inner }
    }
}

/// The dark and the light shade of a border colour. A colour too dark to darken gets two lighter
/// shades instead.
fn border_shades(color: Color) -> (Color, Color) {
    /// How far a shade is from its colour, of the brightest channel.
    const STEP: f32 = 0.33 * 255.0;
    let shade = |color: Color, step: f32| {
        let brightest = f32::from(color.r.max(color.g).max(color.b));
        if brightest == 0.0 {
            let grey = step.max(0.0).round() as u8;
            return Color {
                r: grey,
                g: grey,
                b: grey,
                a: color.a,
            };
        }
        let scale = (brightest + step).clamp(0.0, 255.0) / brightest;
        let channel = |value: u8| (f32::from(value) * scale).round().min(255.0) as u8;
        Color {
            r: channel(color.r),
            g: channel(color.g),
            b: channel(color.b),
            a: color.a,
        }
    };
    let linear = |value: u8| match f32::from(value) / 255.0 {
        value if value <= 0.04045 => value / 12.92,
        value => ((value + 0.055) / 1.055).powf(2.4),
    };
    let luminance = 0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b);
    let lighter = shade(color, STEP);
    if luminance < 0.0149 {
        (lighter, shade(lighter, STEP))
    } else if luminance > 0.83 {
        (shade(color, -STEP), color)
    } else {
        (shade(color, -STEP), lighter)
    }
}

/// Draw a single border side (top, bottom, left, or right).
#[allow(clippy::too_many_arguments)]
fn draw_border_side(
    pixmap: &mut tiny_skia::Pixmap,
    mask: Option<&tiny_skia::Mask>,
    border: &crate::Border,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    horizontal: bool,
    transform: Transform,
) {
    if border.width <= 0.0 || matches!(border.style, BorderStyle::None | BorderStyle::Hidden) {
        return;
    }

    let paint = Paint {
        shader: Shader::SolidColor(tiny_skia::Color::from_rgba8(
            border.color.r,
            border.color.g,
            border.color.b,
            border.color.a,
        )),
        anti_alias: true,
        ..Paint::default()
    };

    match border.style {
        BorderStyle::Solid
        | BorderStyle::Double
        | BorderStyle::Groove
        | BorderStyle::Ridge
        | BorderStyle::Inset
        | BorderStyle::Outset => {
            if let Some(rect) = Rect::from_xywh(x, y, w.max(0.001), h.max(0.001)) {
                pixmap.fill_rect(rect, &paint, transform, mask);
            }
        }
        BorderStyle::Dashed => {
            let mut pb = PathBuilder::new();
            if horizontal {
                let mid_y = y + h / 2.0;
                pb.move_to(x, mid_y);
                pb.line_to(x + w, mid_y);
            } else {
                let mid_x = x + w / 2.0;
                pb.move_to(mid_x, y);
                pb.line_to(mid_x, y + h);
            }
            if let Some(path) = pb.finish() {
                let dash_len = border.width * 3.0;
                let stroke = Stroke {
                    width: border.width,
                    dash: StrokeDash::new(vec![dash_len, dash_len], 0.0),
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, transform, mask);
            }
        }
        BorderStyle::Dotted => {
            let mut pb = PathBuilder::new();
            if horizontal {
                let mid_y = y + h / 2.0;
                pb.move_to(x, mid_y);
                pb.line_to(x + w, mid_y);
            } else {
                let mid_x = x + w / 2.0;
                pb.move_to(mid_x, y);
                pb.line_to(mid_x, y + h);
            }
            if let Some(path) = pb.finish() {
                let dot = border.width;
                let stroke = Stroke {
                    width: border.width,
                    line_cap: tiny_skia::LineCap::Round,
                    dash: StrokeDash::new(vec![0.001, dot * 2.0], 0.0),
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, transform, mask);
            }
        }
        BorderStyle::None | BorderStyle::Hidden => {}
    }
}

/// Build a circle path approximated with cubic beziers.
fn build_circle_path(cx: f32, cy: f32, r: f32) -> Option<tiny_skia::Path> {
    if r <= 0.0 {
        return None;
    }

    const K: f32 = 0.552_284_8;
    let mut pb = PathBuilder::new();

    pb.move_to(cx + r, cy);
    pb.cubic_to(cx + r, cy + r * K, cx + r * K, cy + r, cx, cy + r);
    pb.cubic_to(cx - r * K, cy + r, cx - r, cy + r * K, cx - r, cy);
    pb.cubic_to(cx - r, cy - r * K, cx - r * K, cy - r, cx, cy - r);
    pb.cubic_to(cx + r * K, cy - r, cx + r, cy - r * K, cx + r, cy);
    pb.close();
    pb.finish()
}

/// Render HTML to an RGBA pixel buffer.
///
/// This is a convenience function that creates a container, parses the HTML,
/// lays it out, and draws it, returning the raw pixel data.
pub fn render_to_rgba(html: &str, width: u32, height: u32) -> Vec<u8> {
    let mut container = PixbufContainer::new(width, height);
    if let Ok(mut doc) = crate::Document::from_html(html, &mut container, None, None) {
        let _ = doc.render(width as f32);
        doc.draw(
            crate::DrawContext::default(),
            0.0,
            0.0,
            Some(Position {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
            }),
        );
    }
    container.pixels().to_vec()
}

/// Render HTML to an RGBA pixel buffer at a given scale factor.
///
/// `width` and `height` are logical dimensions. The returned buffer has
/// physical dimensions (`width * scale_factor`, `height * scale_factor`).
pub fn render_to_rgba_scaled(html: &str, width: u32, height: u32, scale_factor: f32) -> Vec<u8> {
    let mut container = PixbufContainer::new_with_scale(width, height, scale_factor);
    if let Ok(mut doc) = crate::Document::from_html(html, &mut container, None, None) {
        let _ = doc.render(width as f32);
        doc.draw(
            crate::DrawContext::default(),
            0.0,
            0.0,
            Some(Position {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
            }),
        );
    }
    container.pixels().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uniform(r: f32) -> BorderRadiuses {
        BorderRadiuses {
            top_left_x: r,
            top_left_y: r,
            top_right_x: r,
            top_right_y: r,
            bottom_right_x: r,
            bottom_right_y: r,
            bottom_left_x: r,
            bottom_left_y: r,
        }
    }

    #[test]
    fn a_pill_radius_should_shrink_to_half_the_shorter_side_on_both_axes() {
        assert_eq!(fit_radii(&uniform(999.0), 200.0, 40.0), uniform(20.0));
    }

    #[test]
    fn overlapping_radii_should_all_shrink_by_the_same_factor() {
        let radii = BorderRadiuses {
            top_left_x: 30.0,
            top_left_y: 30.0,
            bottom_left_x: 10.0,
            bottom_left_y: 10.0,
            ..BorderRadiuses::default()
        };
        let fitted = fit_radii(&radii, 100.0, 32.0);
        assert_eq!((fitted.top_left_x, fitted.top_left_y), (24.0, 24.0));
        assert_eq!((fitted.bottom_left_x, fitted.bottom_left_y), (8.0, 8.0));
    }

    #[test]
    fn radii_that_fit_should_stay_as_written() {
        assert_eq!(fit_radii(&uniform(6.0), 120.0, 40.0), uniform(6.0));
    }

    #[test]
    fn a_corner_with_one_zero_radius_should_be_square() {
        let radii = BorderRadiuses {
            top_left_x: 12.0,
            ..uniform(0.0)
        };
        assert_eq!(fit_radii(&radii, 100.0, 40.0), uniform(0.0));
    }

    #[test]
    fn the_padding_edge_radius_should_be_the_outer_radius_less_the_border_width() {
        let inner = inset_radii(&uniform(8.0), [1.0, 2.0, 3.0, 10.0]);
        assert_eq!((inner.top_left_x, inner.top_left_y), (0.0, 7.0));
        assert_eq!((inner.top_right_x, inner.top_right_y), (6.0, 7.0));
        assert_eq!((inner.bottom_right_x, inner.bottom_right_y), (6.0, 5.0));
        assert_eq!((inner.bottom_left_x, inner.bottom_left_y), (0.0, 5.0));
    }

    #[test]
    fn a_square_outline_should_put_each_side_centre_halfway_along_it() {
        assert_eq!(
            side_centres(100.0, 40.0, &uniform(0.0)),
            [50.0, 120.0, 190.0, 260.0]
        );
    }

    #[test]
    fn a_rounded_outline_should_count_its_corners_as_quarter_circles() {
        let quarter = std::f32::consts::FRAC_PI_2 * 10.0;
        let centres = side_centres(100.0, 40.0, &uniform(10.0));
        assert!((centres[1] - (80.0 + quarter + 10.0)).abs() < 0.01);
    }

    #[test]
    fn a_corner_should_split_where_its_diagonal_meets_the_inner_chord() {
        // Equal 4px borders, inner radius 8: the chord runs from (12, 4) to (4, 12).
        let split = corner_split((0.0, 0.0), (4.0, 4.0), (12.0, 4.0), (4.0, 12.0));
        assert_eq!(split, (8.0, 8.0));
    }
}
