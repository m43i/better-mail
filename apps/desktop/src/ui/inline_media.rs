//! Static, bounded previews of raster attachments referenced by this message's HTML.
use crate::state::State;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use mail_core::{BodyKind, Letter};
use rune::{El, Pixels, SurfaceFit, el};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

#[derive(Clone, Default)]
pub(crate) struct ReaderImages(HashMap<String, Pixels>);

impl ReaderImages {
    // The mailbox worker builds these alongside the Letter. Rune pixels are cheap to
    // share with the UI and disappear when the reader switches to another message.
    pub(crate) fn from_letter(letter: &Letter) -> Self {
        let wanted: HashSet<_> = letter
            .blocks
            .iter()
            .filter_map(|block| match &block.kind {
                BodyKind::InlineImage { cid } => Some(cid.as_str()),
                _ => None,
            })
            .collect();
        let mut images = HashMap::new();
        let mut bytes_left = 16 * 1024 * 1024;
        let mut pixels_left = 12_000_000;
        for image in &letter.inline_images {
            if images.len() >= 12 {
                break;
            }
            if !wanted.contains(image.cid.as_str()) || images.contains_key(&image.cid) {
                continue;
            }
            let Some(attachment) = letter.attachments.get(image.attachment) else {
                continue;
            };
            let data = &attachment.bytes;
            if data.len() > bytes_left.min(8 * 1024 * 1024) {
                continue;
            }
            bytes_left -= data.len();
            if let Some(pixels) = preview(data, &mut pixels_left) {
                images.insert(image.cid.clone(), pixels);
            }
        }
        Self(images)
    }

    pub(crate) fn restore(&mut self, saved: Vec<(String, Vec<u8>)>) {
        let mut remaining = 12_000_000;
        for (src, data) in saved {
            if let Some(pixels) = preview(&data, &mut remaining) {
                self.insert(src, pixels);
            }
        }
    }
    pub(super) fn insert(&mut self, key: String, pixels: Pixels) {
        self.0.insert(key, pixels);
    }
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(super) fn get(&self, key: &str) -> Option<&Pixels> {
        self.0.get(key)
    }
    pub(super) fn hosted(&self) -> impl Iterator<Item = (&String, &Pixels)> {
        self.0.iter().filter(|(k, _)| k.starts_with("https://"))
    }
    pub(super) fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
    pub(crate) fn element(&self, cid: &str, alt: &str) -> Option<El> {
        self.sized_element(cid, alt, None, None)
    }

    pub(super) fn sized_element(
        &self,
        cid: &str,
        alt: &str,
        width: Option<f32>,
        height: Option<f32>,
    ) -> Option<El> {
        let pixels = self.0.get(cid)?;
        let (w, h) = pixels.size();
        let ratio = w as f32 / h as f32;
        Some(
            el().role("image")
                .label(alt)
                .w_full()
                .max_w(
                    width
                        .or_else(|| height.map(|h| h * ratio))
                        .unwrap_or_else(|| (w as f32).min(640.).min(320. * ratio))
                        .clamp(1., 1200.),
                )
                .aspect_ratio(ratio)
                .pixels_fit(pixels, SurfaceFit::Fit),
        )
    }
}

pub(super) fn preview(data: &[u8], pixels_left: &mut u64) -> Option<Pixels> {
    let format = image::guess_format(data).ok()?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
    ) {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(48 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    let area = u64::from(w) * u64::from(h);
    if area == 0 || area > (*pixels_left).min(8_000_000) || decoder.total_bytes() > 48 * 1024 * 1024
    {
        return None;
    }
    *pixels_left -= area;
    let orientation = decoder.orientation().ok()?;
    let mut raster = DynamicImage::from_decoder(decoder).ok()?;
    raster.apply_orientation(orientation);
    if raster.width() > 1024 || raster.height() > 768 {
        raster = raster.thumbnail(1024, 768);
    }
    let rgba = raster.into_rgba8();
    let pixels = Pixels::new();
    pixels.set(rgba.width(), rgba.height(), rgba.into_raw());
    Some(pixels)
}

pub(super) fn image(s: &State, cid: &str, alt: &str) -> Option<El> {
    s.reader_images.element(cid, alt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::{Attachment, BodyBlock, InlineImage};

    #[test]
    fn only_a_referenced_decodable_raster_within_budget_produces_native_pixels() {
        let mut data = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(8, 4)
            .write_to(&mut data, ImageFormat::Png)
            .unwrap();
        let attachment = Attachment {
            name: "stamp.png".into(),
            bytes: data.into_inner(),
        };
        assert!(preview(&attachment.bytes, &mut 12).is_none());
        let refs = ["visible", "missing", "corrupt", "vector"];
        let letter = Letter {
            attachments: vec![
                attachment,
                Attachment {
                    name: "broken.png".into(),
                    bytes: vec![0; 8],
                },
                Attachment {
                    name: "logo.svg".into(),
                    bytes: b"<svg/>".to_vec(),
                },
            ],
            blocks: refs
                .iter()
                .map(|id| BodyBlock {
                    range: 0..0,
                    kind: BodyKind::InlineImage { cid: (*id).into() },
                    quote_depth: 0,
                })
                .collect(),
            inline_images: [
                ("visible", 0),
                ("hidden", 0),
                ("missing", 7),
                ("corrupt", 1),
                ("vector", 2),
            ]
            .into_iter()
            .map(|(cid, attachment)| InlineImage {
                cid: cid.into(),
                attachment,
            })
            .collect(),
            ..Default::default()
        };
        let images = ReaderImages::from_letter(&letter);
        assert_eq!(images.0.len(), 1);
        assert_eq!(images.0["visible"].size(), (8, 4));
        for id in ["hidden", "missing", "corrupt", "vector"] {
            assert!(images.element(id, "Alternative description").is_none());
        }
    }
}
