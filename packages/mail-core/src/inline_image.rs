//! A CID reference points into the letter's existing attachment bytes.
use mail_parser::{Message, MimeHeaders};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InlineImage {
    pub cid: String,
    pub attachment: usize,
}

impl InlineImage {
    /// Decode the Content-ID in an RFC 2392 URL. External sources have no local attachment.
    pub fn content_id(src: &str) -> Option<String> {
        let (scheme, address) = src.trim().split_once(':')?;
        if !scheme.eq_ignore_ascii_case("cid") {
            return None;
        }
        let decoded = percent_encoding::percent_decode_str(address)
            .decode_utf8()
            .ok()?;
        let id = decoded
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .unwrap_or(&decoded);
        (!id.is_empty()
            && id.len() <= 998
            && !id.chars().any(|c| c.is_whitespace() || c.is_control()))
        .then(|| id.to_owned())
    }

    pub(crate) fn for_message(msg: &Message<'_>) -> Vec<Self> {
        msg.attachments()
            .enumerate()
            .filter_map(|(attachment, part)| {
                let mime = part.content_type()?;
                if !mime.c_type.eq_ignore_ascii_case("image")
                    || !["png", "jpeg", "gif", "webp"].iter().any(|kind| {
                        mime.c_subtype
                            .as_deref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(kind))
                    })
                {
                    return None;
                }
                let cid = part.content_id()?;
                Some(Self {
                    cid: cid.to_owned(),
                    attachment,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Letter;

    #[test]
    fn embedded_images_reference_the_original_attachment_and_remote_images_have_no_cid() {
        let mail = concat!(
            "MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=m\r\n\r\n",
            "--m\r\nContent-Type: text/html; charset=utf-8\r\n\r\n",
            "<p><img src='cid:logo%40example.org' alt='Bild aus Köln'><img src='https://example.org/pixel' alt='Remote'></p>\r\n",
            "--m\r\nContent-Type: image/png; name=logo.png\r\nContent-ID: <logo@example.org>\r\n",
            "Content-Disposition: inline; filename=logo.png\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n",
            "--m\r\nContent-Type: image/svg+xml\r\nContent-ID: <vector>\r\n\r\n<svg/>\r\n--m--\r\n"
        );
        let letter = Letter::parse(mail.as_bytes()).unwrap();
        assert_eq!(letter.inline_images.len(), 1);
        let image = &letter.inline_images[0];
        assert_eq!(
            InlineImage::content_id("CID:logo%40example.org").as_deref(),
            Some(image.cid.as_str())
        );
        let block = letter.blocks.iter().find(|block| matches!(&block.kind, crate::BodyKind::InlineImage { cid } if *cid == image.cid)).unwrap();
        assert_eq!(&letter.body[block.range.clone()], "Bild aus Köln");
        assert!(letter.body.contains("Remote"));
        assert_eq!(letter.attachments[image.attachment].name, "logo.png");
        assert_eq!(
            letter.attachments[image.attachment].bytes.as_slice(),
            b"\x89PNG\r\n\x1a\n"
        );
        assert_eq!(letter.attachments.len(), 2);
        for src in [
            "https://example.org/pixel",
            "file:///tmp/image.png",
            "cid:",
            "cid:bad%00id",
        ] {
            assert!(InlineImage::content_id(src).is_none());
        }
    }
}
