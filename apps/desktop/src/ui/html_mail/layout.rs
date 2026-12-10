use super::{
    ReaderImages,
    source::{Role, Source},
};
use crate::{state::State, ui::components::label};
use image::{
    ExtendedColorType, ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use litehtml::{Document, DrawContext, Position, pixbuf::PixbufContainer};
use rune::{Color, El, Pixels, SurfaceFit, TextStyle, col, el};

pub(super) struct Layout {
    pub height: f32,
    tiles: Vec<(Pixels, f32)>,
    regions: Vec<(Role, Position, f32)>,
    pub hosts: Vec<String>,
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
        // document is drawn as is after its surface grows to the content height.
        let mut canvas = PixbufContainer::new_with_scale(width, 1, display_scale);
        for key in &source.images {
            if let Some(image) = images.get(key) {
                load(&mut canvas, &format!("bm-inline:{key}"), image);
            }
        }
        // Background images requested by CSS use their original absolute URLs.
        for (url, image) in images.hosted() {
            load(&mut canvas, url, image);
        }
        let mut document = Document::from_html(&source.html, &mut canvas, None, None).ok()?;
        let _ = document.render(width as f32);
        let mut paper_width = document.width().ceil().max(width as f32);
        let mut height = document.height().ceil().max(1.);
        let mut attempts = 0;
        let (regions, fit, scale) = loop {
            let area = height * paper_width;
            if !current() || attempts >= 3 || !area.is_finite() || area > 12_000_000. {
                return None;
            }
            attempts += 1;
            // Fit layouts with a minimum intrinsic width into the pane, including their links.
            let fit = width as f32 / paper_width;
            let scale = (display_scale * fit).min((12_000_000. / area).sqrt());
            let surface = document
                .container_mut()
                .as_any_mut()?
                .downcast_mut::<PixbufContainer>()?;
            let rescaled = surface.scale_factor() != scale;
            surface.resize_with_scale(paper_width as u32, height as u32, scale);
            // Mail is authored for a white page; transparent areas show that page.
            surface.fill(litehtml::Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            });
            if rescaled {
                // Fonts are created at the surface scale, so a narrower fit lays out again.
                drop(document);
                document = Document::from_html(&source.html, &mut canvas, None, None).ok()?;
                let _ = document.render(width as f32);
                // Media queries and font metrics can change with the final surface size.
                let measured_width = document.width().ceil().max(width as f32);
                let measured_height = document.height().ceil().max(1.);
                if measured_width > paper_width || measured_height > height {
                    paper_width = paper_width.max(measured_width);
                    height = measured_height;
                    continue;
                }
                height = measured_height;
            }
            if !current() {
                return None;
            }
            let regions = interaction_regions(&document, source, fit);
            document.draw(
                DrawContext::default(),
                0.,
                0.,
                Some(Position {
                    x: 0.,
                    y: 0.,
                    width: paper_width,
                    height,
                }),
            );
            break (regions, fit, scale);
        };
        drop(document);
        let hosts = canvas
            .take_pending_images()
            .into_iter()
            .filter_map(|(url, _)| super::images::https_image(&url).map(|u| u.to_string()))
            .take(32)
            .collect();
        let physical_width = canvas.width();
        let stride = physical_width as usize * 4;
        let rows = ((height * scale).ceil() as usize).min(canvas.height() as usize);
        let tiles = canvas.pixels()[..rows * stride]
            .chunks(stride * 768)
            .map(|tile| {
                // The surface is opaque, so premultiplied and straight RGBA are the same bytes.
                let rows = (tile.len() / stride) as u32;
                (
                    Pixels::from_rgba(physical_width, rows, tile.to_vec()),
                    rows as f32 * fit / scale,
                )
            })
            .collect();
        Some(Self {
            height: height * fit,
            regions,
            tiles,
            hosts,
        })
    }

    pub fn view(&self) -> El {
        let mut body = col()
            .key("mail-layout")
            .w_full()
            .h(self.height)
            .clip_soft(0.)
            .selection_group(true)
            .children(
                self.tiles
                    .iter()
                    .map(|(pixels, h)| el().w_full().h(*h).pixels_fit(pixels, SurfaceFit::Fill)),
            );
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
