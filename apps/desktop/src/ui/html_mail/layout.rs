//! Lay a letter out once, then draw it in tiles of fixed physical height. A letter within the
//! raster budget draws every tile before it shows. A longer one keeps its laid-out document on
//! the layout worker and draws tiles as they come near the viewport, dropping those far away.
use super::{
    ReaderImages,
    source::{Role, Source},
};
use crate::{state::State, ui::components::label};
use image::{
    ExtendedColorType, ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use litehtml::{Document, DrawContext, OwnedDocument, Position, pixbuf::PixbufContainer};
use rune::{Color, El, IntersectionSpec, Pixels, SurfaceFit, TextStyle, col, el};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};

/// Physical rows in one tile. Whole rows keep tile edges seamless at any scale.
const TILE_ROWS: u32 = 1024;
/// Physical pixels a letter may draw before it shows; longer letters draw tiles on demand.
const EAGER_PIXELS: f32 = 12_000_000.;
/// Tiles a long letter draws before it shows: its first screens.
const FIRST_TILES: u32 = 3;
/// Layout area in CSS pixels beyond which a letter uses the structured reader.
const MAX_AREA: f32 = 120_000_000.;
/// The reader height litehtml lays out against, for media queries and viewport units.
const VIEWPORT_HEIGHT: f32 = 800.;
/// How far beyond the viewport, in points, tiles of a long letter stay drawn.
const LOOKAHEAD: f32 = 1200.;
/// Mail is authored for a white page; transparent areas show that page.
const PAPER: litehtml::Color = litehtml::Color {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

pub(super) struct Layout {
    pub height: f32,
    tiles: Vec<Tile>,
    regions: Vec<(Role, Position, f32)>,
    pub hosts: Vec<String>,
    /// Names this layout's tiles, and its document kept on the layout worker.
    id: u64,
    /// Whether the worker keeps the document to draw tiles on demand.
    live: bool,
}

struct Tile {
    height: f32,
    pixels: Option<Pixels>,
    near: bool,
    pending: bool,
}

/// A laid-out document kept for drawing more tiles.
struct Live {
    document: OwnedDocument<PixbufContainer>,
    paper_width: f32,
    /// The document height in CSS pixels.
    height: f32,
    scale: f32,
    rows: u32,
}

thread_local! {
    // Kept until their layout drops, so a superseded render never takes the one on screen.
    static LIVE: RefCell<HashMap<u64, Live>> = RefCell::new(HashMap::new());
}
static NEXT_LAYOUT: AtomicU64 = AtomicU64::new(1);

impl Live {
    fn draw(&mut self, index: u32) -> Option<Pixels> {
        let top = index
            .checked_mul(TILE_ROWS)
            .filter(|top| *top < self.rows)?;
        // In whole CSS pixels covering the tile: litehtml rounds the clip it gives the page's
        // root background, which would otherwise leave a seam at fractional scales.
        let (from, to) = (
            (top as f32 / self.scale).floor(),
            ((top + TILE_ROWS) as f32 / self.scale)
                .ceil()
                .min(self.height),
        );
        let clip = Position {
            x: 0.,
            y: from,
            width: self.paper_width,
            height: to - from,
        };
        let canvas = self.document.container();
        canvas.set_origin(top);
        canvas.fill(PAPER);
        self.document
            .draw(DrawContext::default(), 0., 0., Some(clip));
        let canvas = self.document.container();
        let rows = TILE_ROWS.min(self.rows - top).min(canvas.height());
        let stride = canvas.width() as usize * 4;
        // The surface is opaque, so premultiplied and straight RGBA are the same bytes.
        Some(Pixels::from_rgba(
            canvas.width(),
            rows,
            canvas.pixels()[..rows as usize * stride].to_vec(),
        ))
    }
}

/// A surface tall enough for one tile at `scale`.
fn tile_surface(scale: f32) -> u32 {
    (TILE_ROWS as f32 / scale).ceil() as u32
}

impl Layout {
    pub fn render(
        source: &Source,
        images: &ReaderImages,
        width: u32,
        scale: f32,
        current: impl Fn() -> bool,
    ) -> Option<Self> {
        // A bad message must not take down the shared layout worker for subsequent mail.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Self::paint(source, images, width, scale, current)
        }))
        .unwrap_or(None)
    }

    fn paint(
        source: &Source,
        images: &ReaderImages,
        width: u32,
        scale: f32,
        current: impl Fn() -> bool,
    ) -> Option<Self> {
        let display_scale = scale.clamp(1., 3.);
        // Lay out at the display scale from the start: most mail fits the pane, so the measured
        // document is drawn as is.
        let mut canvas =
            PixbufContainer::new_with_scale(width, tile_surface(display_scale), display_scale);
        // The tile surface depends on the scale; the layout must not.
        canvas.set_viewport(width as f32, VIEWPORT_HEIGHT);
        for key in &source.images {
            if let Some(image) = images.get(key) {
                load(&mut canvas, &format!("bm-inline:{key}"), image);
            }
        }
        // Background images requested by CSS use their original absolute URLs.
        for (url, image) in images.hosted() {
            load(&mut canvas, url, image);
        }
        let mut document = OwnedDocument::from_html(&source.html, canvas, None, None).ok()?;
        let _ = document.render(width as f32);
        let mut paper_width = document.document().width().ceil().max(width as f32);
        let mut height = document.document().height().ceil().max(1.);
        let mut attempts = 0;
        let (fit, scale) = loop {
            let area = height * paper_width;
            if !current() || attempts >= 3 || !area.is_finite() || area > MAX_AREA {
                return None;
            }
            attempts += 1;
            // Fit layouts with a minimum intrinsic width into the pane, including their links.
            let fit = width as f32 / paper_width;
            let scale = display_scale * fit;
            if document.container().scale_factor() == scale {
                break (fit, scale);
            }
            // Fonts are created at the surface scale, so a narrower fit lays out again.
            let mut canvas = document.into_container();
            canvas.resize_with_scale(paper_width as u32, tile_surface(scale), scale);
            canvas.set_viewport(paper_width, VIEWPORT_HEIGHT);
            document = OwnedDocument::from_html(&source.html, canvas, None, None).ok()?;
            let _ = document.render(width as f32);
            // Media queries and font metrics can change with the final surface size.
            let measured_width = document.document().width().ceil().max(width as f32);
            let measured_height = document.document().height().ceil().max(1.);
            if measured_width > paper_width || measured_height > height {
                paper_width = paper_width.max(measured_width);
                height = measured_height;
                continue;
            }
            height = measured_height;
            break (fit, scale);
        };
        if !current() {
            return None;
        }
        let regions = interaction_regions(document.document(), source, fit);
        let rows = (height * scale).ceil() as u32;
        let eager = rows as f32 * document.container().width() as f32 <= EAGER_PIXELS;
        let mut live = Live {
            document,
            paper_width,
            height,
            scale,
            rows,
        };
        let tiles = (0..rows.div_ceil(TILE_ROWS))
            .map(|index| {
                let drawn = eager || index < FIRST_TILES;
                Tile {
                    height: TILE_ROWS.min(rows - index * TILE_ROWS) as f32 / display_scale,
                    pixels: if drawn { live.draw(index) } else { None },
                    near: drawn,
                    pending: false,
                }
            })
            .collect();
        let hosts = live
            .document
            .container()
            .take_pending_images()
            .into_iter()
            .filter_map(|(url, _)| super::images::https_image(&url).map(|u| u.to_string()))
            .take(32)
            .collect();
        let id = NEXT_LAYOUT.fetch_add(1, Ordering::Relaxed);
        if !eager {
            LIVE.with_borrow_mut(|kept| kept.insert(id, live));
        }
        Some(Self {
            height: height * fit,
            regions,
            tiles,
            hosts,
            id,
            live: !eager,
        })
    }

    /// Draw one tile of the long letter `live`, on the thread that laid it out.
    pub fn draw_tile(live: u64, index: usize) -> Option<Pixels> {
        let index = u32::try_from(index).ok()?;
        std::panic::catch_unwind(|| LIVE.with_borrow_mut(|kept| kept.get_mut(&live)?.draw(index)))
            .unwrap_or(None)
    }

    /// Record whether a tile is near the viewport. Returns the long letter whose tile needs
    /// drawing; a tile that moved away gives up its pixels.
    pub fn near_tile(&mut self, index: usize, near: bool) -> Option<u64> {
        let live = self.live.then_some(self.id)?;
        let tile = self.tiles.get_mut(index)?;
        tile.near = near;
        if near && tile.pixels.is_none() && !tile.pending {
            tile.pending = true;
            return Some(live);
        }
        if !near {
            tile.pixels = None;
        }
        None
    }

    pub fn has_tile(&self, index: usize) -> bool {
        self.tiles
            .get(index)
            .is_some_and(|tile| tile.pixels.is_some())
    }

    #[cfg(test)]
    pub fn drawn_tiles(&self) -> (Vec<usize>, usize) {
        let drawn = self.tiles.iter().enumerate();
        let drawn = drawn.filter(|(_, tile)| tile.pixels.is_some());
        (drawn.map(|(index, _)| index).collect(), self.tiles.len())
    }

    /// Install a tile drawn for the long letter `live`. False when this layout is not that letter.
    pub fn install_tile(&mut self, live: u64, index: usize, pixels: Option<Pixels>) -> bool {
        if !self.live || self.id != live {
            return false;
        }
        let Some(tile) = self.tiles.get_mut(index) else {
            return false;
        };
        tile.pending = false;
        tile.pixels = pixels.filter(|_| tile.near);
        true
    }

    pub fn view(&self) -> El {
        let mut body = col()
            .key("mail-layout")
            .w_full()
            .h(self.height)
            .clip_soft(0.)
            .selection_group(true)
            .children(self.tiles.iter().enumerate().map(|(index, tile)| {
                // Keyed by layout, so a new layout observes its tiles afresh where the reader is.
                let item = el()
                    .key(format!("mail-tile-{}-{index}", self.id))
                    .w_full()
                    .h(tile.height);
                let item = match &tile.pixels {
                    Some(pixels) => item.pixels_fit(pixels, SurfaceFit::Fill),
                    None => item.fill(Color::WHITE),
                };
                if !self.live {
                    return item;
                }
                // Measured against the reader's scroll viewport so the lookahead reaches past its clip.
                let ahead = IntersectionSpec::new()
                    .root(super::READER_SCROLL)
                    .root_margin([LOOKAHEAD, 0., LOOKAHEAD, 0.]);
                item.on_intersection(ahead, move |s: &mut State, seen, tx| {
                    if !s.near_mail_tile(index, seen.is_intersecting) {
                        tx.live_only();
                    }
                })
            }));
        let mut link_counts = std::collections::HashMap::<&str, usize>::new();
        // Links are on top of the selectable text layer, in source order for keyboard traversal.
        for (role, r, size) in self
            .regions
            .iter()
            .filter(|(r, ..)| !matches!(r, Role::Link { .. }))
            .chain(
                self.regions
                    .iter()
                    .filter(|(r, ..)| matches!(r, Role::Link { .. })),
            )
        {
            let item = match role {
                Role::Text(content) => {
                    label(content, TextStyle::new(*size, 400.), Color::TRANSPARENT)
                        .wrap_anywhere()
                        .selectable(true)
                }
                Role::Image(alt) => el().role("image").label(alt),
                Role::Link { url, label } => {
                    let open = url.clone();
                    let menu = url.clone();
                    let occurrence = link_counts.entry(url).or_default();
                    let key = if *occurrence == 0 {
                        url.clone()
                    } else {
                        format!("mail-link-{occurrence}-{url}")
                    };
                    *occurrence += 1;
                    el().key(key)
                        .role("link")
                        .label(label)
                        .focusable(true)
                        .help(url)
                        .cursor(rune::Cursor::Pointer)
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            crate::ui::link_prompt::request(s, &open, tx)
                        })
                        .on_secondary_press(move |s: &mut State, p, tx| {
                            crate::ui::context_menu::link_menu(s, &menu, p, tx)
                        })
                }
            };
            body = body.child(item.absolute(r.x, r.y).size(r.width, r.height));
        }
        body
    }
}
fn interaction_regions(
    document: &Document<'_>,
    source: &Source,
    fit: f32,
) -> Vec<(Role, Position, f32)> {
    let mut regions = Vec::new();
    if let Some(root) = document.root() {
        for (index, role) in source.regions.iter().enumerate() {
            let Some(element) = root.select_one(&format!("[data-bm='{index}']")) else {
                continue;
            };
            let mut boxes = if matches!(role, Role::Link { .. }) {
                element.inline_boxes()
            } else {
                Vec::new()
            };
            if boxes.is_empty() {
                boxes.push(element.placement())
            }
            for mut rect in boxes {
                if rect.width > 0. && rect.height > 0. {
                    rect.x *= fit;
                    rect.y *= fit;
                    rect.width *= fit;
                    rect.height *= fit;
                    regions.push((role.clone(), rect, element.font_size() * fit));
                }
            }
        }
    }
    regions
}

fn load(canvas: &mut PixbufContainer, src: &str, pixels: &Pixels) {
    // Feed the renderer only the bounded, decoded raster that passed the mail reader's policy.
    let _ = pixels.with_rgba(|w, h, rgba| {
        let mut png = Vec::new();
        if PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::NoFilter)
            .write_image(rgba, w, h, ExtendedColorType::Rgba8)
            .is_ok()
        {
            canvas.load_image_data(src, &png);
        }
    });
}

impl Drop for Layout {
    fn drop(&mut self) {
        let id = self.id;
        // Kept on the thread that laid it out: the layout worker, or a test without one.
        if self.live && LIVE.with_borrow_mut(|kept| kept.remove(&id)).is_none() {
            super::queue_layout(Box::new(move || {
                LIVE.with_borrow_mut(|kept| kept.remove(&id));
            }));
        }
    }
}
