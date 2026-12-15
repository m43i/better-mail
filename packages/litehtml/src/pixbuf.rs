//! Pixel buffer rendering backend using `tiny-skia` for drawing and
//! `cosmic-text` for font shaping and glyph rasterization.
//!
//! Gated behind the `pixbuf` feature flag.

use std::cell::RefCell;
use std::collections::HashMap;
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

/// Better Mail: a layout thread keeps one font database, glyph cache and text-width cache.
/// `FontSystem::new` scans every installed font, and litehtml measures each word separately,
/// so per-document copies made every opened message pay for the font scan and reshape the
/// same words again.
#[derive(Clone)]
struct Shared {
    fonts: Rc<RefCell<cosmic_text::FontSystem>>,
    glyphs: Rc<RefCell<cosmic_text::SwashCache>>,
    widths: Rc<RefCell<HashMap<WidthKey, f32>>>,
}

#[derive(PartialEq, Eq, Hash)]
struct WidthKey {
    text: String,
    family: String,
    size: u32,
    line_height: u32,
    letter_spacing: u32,
    weight: u16,
    italic: bool,
}

// Bounds for the per-thread caches; clearing is cheaper than tracking recency.
const MAX_WIDTHS: usize = 64 * 1024;
const MAX_GLYPHS: usize = 16 * 1024;

thread_local! {
    static SHARED: Shared = Shared {
        fonts: Rc::new(RefCell::new(cosmic_text::FontSystem::new())),
        glyphs: Rc::new(RefCell::new(cosmic_text::SwashCache::new())),
        widths: Rc::new(RefCell::new(HashMap::new())),
    };
}

/// Measure `text` at its physical size, reusing earlier answers for the same word and font.
fn shaped_width(
    fs: &RefCell<cosmic_text::FontSystem>,
    widths: &RefCell<HashMap<WidthKey, f32>>,
    text: &str,
    font: &FontData,
    line_height: f32,
) -> f32 {
    let key = WidthKey {
        text: text.to_owned(),
        family: font.family.clone(),
        size: font.size.to_bits(),
        line_height: line_height.to_bits(),
        letter_spacing: font.letter_spacing.to_bits(),
        weight: font.weight.0,
        italic: font.style != Style::Normal,
    };
    if let Some(width) = widths.borrow().get(&key) {
        return *width;
    }
    let mut fs = fs.borrow_mut();
    let metrics = Metrics::new(font.size, line_height);
    let mut buffer = cosmic_text::Buffer::new(&mut fs, metrics);
    buffer.set_size(&mut fs, Some(f32::MAX), Some(line_height));
    let attrs = attrs_from_font(font);
    buffer.set_text(&mut fs, text, &attrs, Shaping::Advanced);
    buffer.shape_until_scroll(&mut fs, false);
    let width = buffer
        .layout_runs()
        .map(|run| run.line_w)
        .sum::<f32>()
        .max(0.);
    let mut widths = widths.borrow_mut();
    if widths.len() >= MAX_WIDTHS {
        widths.clear();
    }
    widths.insert(key, width);
    width
}

/// Internal font data associated with a font handle.
struct FontData {
    family: String,
    size: f32,
    weight: Weight,
    style: Style,
    metrics: FontMetrics,
    letter_spacing: f32,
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
        let thickness = (self.size / 16.).round().max(1.);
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
    font_system: Rc<RefCell<cosmic_text::FontSystem>>,
    swash_cache: Rc<RefCell<cosmic_text::SwashCache>>,
    widths: Rc<RefCell<HashMap<WidthKey, f32>>>,
    fonts: Rc<RefCell<HashMap<usize, FontData>>>,
    next_font_id: usize,
    clip_stack: Vec<(Position, BorderRadiuses)>,
    cached_clip_mask: Option<tiny_skia::Mask>,
    clip_mask_dirty: bool,
    // The stack `cached_clip_mask` was built for, and the previous mask. Elements set and
    // remove the same clip around each draw call; each mask covers the whole surface.
    clip_key: Vec<(Position, BorderRadiuses)>,
    spare_clip: Option<(Vec<(Position, BorderRadiuses)>, tiny_skia::Mask)>,
    images: HashMap<String, tiny_skia::Pixmap>,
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
            font_system: shared.fonts,
            swash_cache: shared.glyphs,
            widths: shared.widths,
            clip_key: Vec::new(),
            spare_clip: None,
            fonts: Rc::new(RefCell::new(HashMap::new())),
            next_font_id: 1,
            clip_stack: Vec::new(),
            cached_clip_mask: None,
            clip_mask_dirty: false,
            images: HashMap::new(),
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
        let rgba = img.to_rgba8();
        let (w, h) = (rgba.width(), rgba.height());

        // tiny-skia expects premultiplied alpha
        let mut premul = rgba.into_raw();
        for chunk in premul.as_chunks_mut::<4>().0 {
            let a = chunk[3] as u32;
            chunk[0] = ((chunk[0] as u32 * a + 127) / 255) as u8;
            chunk[1] = ((chunk[1] as u32 * a + 127) / 255) as u8;
            chunk[2] = ((chunk[2] as u32 * a + 127) / 255) as u8;
        }

        if let Some(pm) = tiny_skia::Pixmap::from_vec(
            premul,
            tiny_skia::IntSize::from_wh(w, h).expect("invalid image size"),
        ) {
            self.images.insert(url.to_string(), pm);
        }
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
        let square = |r: &BorderRadiuses| {
            [
                r.top_left_x,
                r.top_left_y,
                r.top_right_x,
                r.top_right_y,
                r.bottom_right_x,
                r.bottom_right_y,
                r.bottom_left_x,
                r.bottom_left_y,
            ]
            .iter()
            .all(|v| *v <= 0.0)
        };
        if self.clip_stack.iter().all(|(_, r)| square(r)) {
            // Rectangular clips intersect to one rectangle: fill only its area.
            let (mut x0, mut y0, mut x1, mut y1) = (0.0f32, 0.0f32, w as f32, h as f32);
            for (pos, _) in &self.clip_stack {
                x0 = x0.max(pos.x * s);
                y0 = y0.max(pos.y * s - o);
                x1 = x1.min((pos.x + pos.width) * s);
                y1 = y1.min((pos.y + pos.height) * s - o);
            }
            if let Some(rect) = Rect::from_ltrb(x0, y0, x1, y1) {
                mask.fill_path(
                    &PathBuilder::from_rect(rect),
                    FillRule::Winding,
                    true,
                    Transform::identity(),
                );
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

    /// Measure a string of text using cosmic-text, returning total width.
    fn measure_text(&self, text: &str, font: &FontData) -> f32 {
        let line_height = font.metrics.height * self.scale_factor;
        shaped_width(&self.font_system, &self.widths, text, font, line_height)
    }

    /// Return a closure that measures text width for a given font handle.
    ///
    /// The closure captures shared references to the font system and font map,
    /// so it can be used independently of `&self` (e.g. passed into litehtml
    /// callbacks).
    pub fn text_measure_fn(&self) -> impl Fn(&str, FontHandle) -> f32 {
        let fonts = Rc::clone(&self.fonts);
        let font_system = Rc::clone(&self.font_system);
        let widths = Rc::clone(&self.widths);
        let scale_factor = self.scale_factor;
        move |text: &str, font: FontHandle| -> f32 {
            let fonts_ref = fonts.borrow();
            let Some(font_data) = fonts_ref.get(&font.0) else {
                return text.len() as f32 * 8.0;
            };
            let line_height = font_data.metrics.height * scale_factor;
            shaped_width(&font_system, &widths, text, font_data, line_height) / scale_factor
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
    for name in list.split(',') {
        let name = name.trim().to_lowercase();
        if !matches!(font_family(&name), Family::Name(_)) {
            return name;
        }
        if let Some(installed) = FAMILIES.with(|families| families.get(&name).cloned()) {
            return installed;
        }
    }
    "sans-serif".into()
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

/// Create cosmic-text `Attrs` from internal font data.
fn attrs_from_font(font: &FontData) -> Attrs<'_> {
    Attrs::new()
        .family(font_family(&font.family))
        .letter_spacing(font.letter_spacing)
        .weight(font.weight)
        .style(font.style)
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
        let family_str = resolve_family(descr.family());
        let size = descr.size();
        let s = self.scale_factor;
        let physical_size = size * s;

        let weight = Weight(descr.weight() as u16);
        let style = match descr.style() {
            FontStyle::Italic => Style::Italic,
            _ => Style::Normal,
        };

        let id = self.next_font_id;
        self.next_font_id += 1;

        // Use cosmic-text to measure reference characters for metrics.
        // Font is created at physical size; metrics are divided back to logical.
        let line_height = (physical_size * 1.2).ceil();
        let ct_metrics = Metrics::new(physical_size, line_height);

        let attrs = Attrs::new()
            .family(font_family(&family_str))
            .weight(weight)
            .style(style);

        let mut fs = self.font_system.borrow_mut();

        // Measure "x" for x_height
        let x_height = {
            let mut buf = cosmic_text::Buffer::new(&mut fs, ct_metrics);
            buf.set_size(&mut fs, Some(f32::MAX), Some(line_height));
            buf.set_text(&mut fs, "x", &attrs, Shaping::Advanced);
            buf.shape_until_scroll(&mut fs, false);

            let mut h = size * 0.5; // fallback
            if let Some(run) = buf.layout_runs().next() {
                if let Some(glyph) = run.glyphs.iter().next() {
                    let physical = glyph.physical((0.0, 0.0), 1.0);
                    let mut sc = self.swash_cache.borrow_mut();
                    if let Some(img) = sc.get_image(&mut fs, physical.cache_key) {
                        h = img.placement.height as f32;
                    }
                }
            }
            h
        };

        // Measure "0" for ch_width
        let ch_width = {
            let mut buf = cosmic_text::Buffer::new(&mut fs, ct_metrics);
            buf.set_size(&mut fs, Some(f32::MAX), Some(line_height));
            buf.set_text(&mut fs, "0", &attrs, Shaping::Advanced);
            buf.shape_until_scroll(&mut fs, false);

            buf.layout_runs()
                .flat_map(|run| run.glyphs.iter())
                .map(|g| g.w)
                .next()
                .unwrap_or(size * 0.6)
        };

        let ascent = physical_size * 0.8;
        let descent = physical_size * 0.2;

        // Return logical metrics to litehtml (divided by scale_factor)
        let metrics = FontMetrics {
            font_size: size,
            height: (size * 1.2).ceil(),
            ascent: ascent / s,
            descent: descent / s,
            x_height: x_height / s,
            ch_width: ch_width / s,
            draw_spaces: true,
            sub_shift: size * 0.3,
            super_shift: size * 0.4,
        };

        self.fonts.borrow_mut().insert(
            id,
            FontData {
                family: family_str,
                size: physical_size,
                weight,
                style,
                metrics,
                // Better Mail: cosmic-text takes tracking in em, independent of display scale.
                letter_spacing: descr.letter_spacing() / size,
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
        self.measure_text(text, font_data) / self.scale_factor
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

        let line_height = font_data.metrics.height * self.scale_factor;
        let ct_metrics = Metrics::new(font_data.size, line_height);
        let attrs = attrs_from_font(font_data);

        let mut fs = self.font_system.borrow_mut();
        let mut buffer = cosmic_text::Buffer::new(&mut fs, ct_metrics);
        // Use unconstrained width so cosmic-text doesn't re-wrap. litehtml
        // already sized and positioned each text run; rounding in pos.round()
        // can shave fractional pixels off pos.width, causing the last glyph(s)
        // to wrap onto an invisible second line.
        buffer.set_size(&mut fs, Some(f32::MAX), Some(line_height));
        buffer.set_text(&mut fs, text, &attrs, Shaping::Advanced);
        buffer.shape_until_scroll(&mut fs, false);

        let mut swash = self.swash_cache.borrow_mut();

        // Scale logical positions from litehtml to physical pixel coords
        let draw_x = (pos.x * self.scale_factor) as i32;
        let draw_y = (pos.y * self.scale_factor) as i32 - self.origin as i32;
        let pix_w = self.pixmap.width() as i32;
        let pix_h = self.pixmap.height() as i32;

        for run in buffer.layout_runs() {
            let baseline_y = run.line_y as i32;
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
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, 0.0), 1.0);

                if let Some(image) = swash.get_image(&mut fs, physical.cache_key).as_ref() {
                    let gx = draw_x + physical.x + image.placement.left;
                    let gy = draw_y + baseline_y + physical.y - image.placement.top;

                    match image.content {
                        cosmic_text::SwashContent::Mask => {
                            // Alpha mask: blend using the text color
                            let mut i = 0;
                            for off_y in 0..image.placement.height as i32 {
                                for off_x in 0..image.placement.width as i32 {
                                    let px = gx + off_x;
                                    let py = gy + off_y;
                                    if px >= 0 && px < pix_w && py >= 0 && py < pix_h {
                                        let alpha = image.data[i];
                                        if alpha > 0 {
                                            // Blend with text color at this alpha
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
                                    i += 1;
                                }
                            }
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
                width: pm.width() as f32,
                height: pm.height() as f32,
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
        self.ensure_clip_mask();
        let Some(img) = self.images.get(url) else {
            return;
        };
        let origin = layer.origin_box();
        if origin.width <= 0.0 || origin.height <= 0.0 || img.width() == 0 || img.height() == 0 {
            return;
        }
        let s = self.scale_factor;
        let o = self.origin;
        let clip = layer.clip_box();
        let tile = (
            origin.x * s,
            origin.y * s - o,
            (origin.x + origin.width) * s,
            (origin.y + origin.height) * s - o,
        );
        let mut area = (
            clip.x * s,
            clip.y * s - o,
            (clip.x + clip.width) * s,
            (clip.y + clip.height) * s - o,
        );
        let repeat = layer.repeat();
        if matches!(
            repeat,
            BackgroundRepeat::NoRepeat | BackgroundRepeat::RepeatY
        ) {
            area.0 = area.0.max(tile.0);
            area.2 = area.2.min(tile.2);
        }
        if matches!(
            repeat,
            BackgroundRepeat::NoRepeat | BackgroundRepeat::RepeatX
        ) {
            area.1 = area.1.max(tile.1);
            area.3 = area.3.min(tile.3);
        }
        let Some(rect) = Rect::from_ltrb(area.0, area.1, area.2, area.3) else {
            return;
        };
        let sx = (tile.2 - tile.0) / img.width() as f32;
        let sy = (tile.3 - tile.1) / img.height() as f32;
        let quality = if (sx - 1.0).abs() < 1e-3 && (sy - 1.0).abs() < 1e-3 {
            tiny_skia::FilterQuality::Nearest
        } else {
            tiny_skia::FilterQuality::Bicubic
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
                Transform::from_row(sx, 0.0, 0.0, sy, tile.0, tile.1),
            ),
            anti_alias: false,
            ..Paint::default()
        };
        let radii = layer.border_radius();
        let border = layer.border_box();
        if !is_rounded(&radii) {
            self.pixmap.fill_rect(
                rect,
                &paint,
                Transform::identity(),
                self.cached_clip_mask.as_ref(),
            );
            return;
        }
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
