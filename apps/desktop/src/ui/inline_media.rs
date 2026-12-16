//! Static, bounded previews of raster attachments referenced by this message's HTML.
use crate::state::State;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use mail_core::{BodyKind, Letter};
use rune::{El, Pixels, SurfaceFit, el};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Default)]
pub(crate) struct ReaderImages(HashMap<String, Picture>);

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
            if let Some(picture) = Picture::open(data, &mut pixels_left) {
                images.insert(image.cid.clone(), picture);
            }
        }
        Self(images)
    }

    pub(crate) fn restore(&mut self, saved: Vec<(String, Vec<u8>)>) {
        let mut remaining = 12_000_000;
        for (src, data) in saved {
            if let Some(picture) = Picture::open(&data, &mut remaining) {
                self.insert(src, picture);
            }
        }
    }

    /// Decode every picture now. The structured reader shows them all, and its view must not
    /// decode any on the UI thread.
    pub(crate) fn decode(&self) {
        for picture in self.0.values() {
            let _ = picture.pixels();
        }
    }
    pub(super) fn insert(&mut self, key: String, picture: impl Into<Picture>) {
        self.0.insert(key, picture.into());
    }
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(super) fn get(&self, key: &str) -> Option<&Picture> {
        self.0.get(key)
    }
    pub(super) fn hosted(&self) -> impl Iterator<Item = (&String, &Picture)> {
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
        let picture = self.0.get(cid)?;
        let pixels = picture.pixels()?;
        let (w, h) = picture.size();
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

/// A picture within the reader's budget: its header is read, its pixels are decoded when it is
/// first drawn.
#[derive(Clone)]
pub(crate) struct Picture {
    size: (u32, u32),
    data: Arc<[u8]>,
    pixels: Arc<OnceLock<Option<Pixels>>>,
}

impl Picture {
    /// Accepts a supported raster whose decoded area fits `pixels_left`, and takes it from there.
    pub(super) fn open(data: &[u8], pixels_left: &mut u64) -> Option<Self> {
        let mut decoder = decoder(data)?;
        let (mut w, mut h) = decoder.dimensions();
        let area = u64::from(w) * u64::from(h);
        if area == 0 || area > (*pixels_left).min(8_000_000) || decoder.total_bytes() > MAX_DECODED
        {
            return None;
        }
        use image::metadata::Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
        if let Rotate90 | Rotate90FlipH | Rotate270 | Rotate270FlipH = decoder.orientation().ok()? {
            (w, h) = (h, w);
        }
        *pixels_left -= area;
        Some(Self {
            size: (w, h),
            data: data.into(),
            pixels: Arc::default(),
        })
    }

    /// Its natural size, which the decoded pixels may be smaller than.
    pub(super) fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The decoded pixels. Decodes on the first call, so that one belongs on a worker.
    pub(super) fn pixels(&self) -> Option<&Pixels> {
        self.pixels.get_or_init(|| decode(&self.data)).as_ref()
    }
}

#[cfg(test)]
impl Picture {
    pub(super) fn is_decoded(&self) -> bool {
        self.pixels.get().is_some()
    }
}

#[cfg(test)]
impl From<Pixels> for Picture {
    fn from(pixels: Pixels) -> Self {
        Self {
            size: pixels.size(),
            data: Arc::default(),
            pixels: Arc::new(OnceLock::from(Some(pixels))),
        }
    }
}

const MAX_DECODED: u64 = 48 * 1024 * 1024;
/// The longest side kept after decoding; a full-width picture on a 2x display fits.
const MAX_SIDE: u32 = 2048;

fn decoder(data: &[u8]) -> Option<impl ImageDecoder + '_> {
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
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    reader.into_decoder().ok()
}

fn decode(data: &[u8]) -> Option<Pixels> {
    let mut decoder = decoder(data)?;
    let orientation = decoder.orientation().ok()?;
    let mut raster = DynamicImage::from_decoder(decoder).ok()?;
    raster.apply_orientation(orientation);
    if raster.width() > MAX_SIDE || raster.height() > MAX_SIDE {
        raster = raster.thumbnail(MAX_SIDE, MAX_SIDE);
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
    fn a_picture_should_be_decoded_when_first_asked_for() {
        let mut data = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(3000, 300)
            .write_to(&mut data, ImageFormat::Png)
            .unwrap();
        let picture = Picture::open(&data.into_inner(), &mut 12_000_000).unwrap();
        let copy = picture.clone();
        assert!(!picture.is_decoded());
        assert_eq!(picture.size(), (3000, 300));
        assert_eq!(picture.pixels().unwrap().size(), (2048, 205));
        assert!(copy.is_decoded(), "copies share the decoded pixels");
    }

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
        assert!(Picture::open(&attachment.bytes, &mut 12).is_none());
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
