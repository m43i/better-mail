use crate::{
    state::State,
    ui::inline_media::{ReaderImages, preview},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mail_engine::Engine;
use reqwest::blocking::Client;
use std::{
    hash::{Hash, Hasher},
    io::Read,
    net::{IpAddr, ToSocketAddrs},
    time::{Duration, Instant},
};
use url::Url;

const ONE_IMAGE: usize = 5 * 1024 * 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn https_image(src: &str) -> Option<Url> {
    let url = if src.starts_with("//") {
        Url::parse(&format!("https:{src}"))
    } else {
        Url::parse(src)
    }
    .ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443))
    .then_some(url)
}
pub(super) fn data_image(src: &str, images: &mut ReaderImages, pixels: &mut u64) -> Option<String> {
    let (kind, data) = src.split_once(',')?;
    if !matches!(
        kind.to_ascii_lowercase().as_str(),
        "data:image/png;base64"
            | "data:image/jpeg;base64"
            | "data:image/gif;base64"
            | "data:image/webp;base64"
    ) || data.len() > ONE_IMAGE * 4 / 3
    {
        return None;
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut hash);
    let key = format!("data-image-{:x}", hash.finish());
    if !images.contains(&key) {
        images.insert(key.clone(), preview(&STANDARD.decode(data).ok()?, pixels)?);
    }
    Some(key)
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (18..=19).contains(&b))
                || (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99))))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            // Only ordinary global unicast. Exclude transition and documentation ranges.
            (s[0] & 0xe000) == 0x2000
                && s[0] != 0x2002
                && !(s[0] == 0x2001 && (s[1] < 0x200 || s[1] == 0xdb8))
                && s[0] != 0x3fff
        }
    }
}

fn download(src: &str, limit: usize, deadline: Instant) -> Option<Vec<u8>> {
    let mut url = https_image(src)?;
    for _ in 0..4 {
        let host = url.host_str()?.trim_matches(['[', ']']);
        let addrs: Vec<_> = (host, 443).to_socket_addrs().ok()?.collect();
        if addrs.is_empty() || addrs.iter().any(|a| !public_ip(a.ip())) {
            return None;
        }
        // Bind the checked addresses to this connection, including on each redirect.
        let client = Client::builder()
            .no_proxy()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(host, &addrs)
            .timeout(
                deadline
                    .checked_duration_since(Instant::now())?
                    .min(Duration::from_secs(8)),
            )
            .build()
            .ok()?;
        let res = client
            .get(url.clone())
            .header("Accept", "image/png,image/jpeg,image/gif,image/webp")
            .send()
            .ok()?;
        if res.status().is_redirection() {
            let next = url
                .join(res.headers().get("Location")?.to_str().ok()?)
                .ok()?;
            url = https_image(next.as_str())?;
            continue;
        }
        if !res.status().is_success() || res.content_length().is_some_and(|n| n > limit as u64) {
            return None;
        }
        let mut bytes = Vec::new();
        res.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
        return (bytes.len() <= limit).then_some(bytes);
    }
    None
}

impl State {
    pub(crate) fn image_sender(&self) -> Option<(mail_core::Uuid, String)> {
        Some((
            self.selected_key.as_ref()?.account,
            self.selected.as_ref()?.1.from_address()?,
        ))
    }

    pub(crate) fn sender_images_allowed(&self) -> bool {
        self.image_sender().is_some_and(|(account, address)| {
            self.preferences
                .mailboxes
                .get(&account.to_string())
                .is_some_and(|p| p.allowed_image_senders.contains(&address))
        })
    }

    pub(crate) fn set_sender_images(
        &mut self,
        account: mail_core::Uuid,
        address: String,
        allow: bool,
    ) {
        self.change_mail_preferences(move |prefs| {
            let senders = &mut prefs
                .mailboxes
                .entry(account.to_string())
                .or_default()
                .allowed_image_senders;
            if allow {
                senders.insert(address);
            } else {
                senders.remove(&address);
            }
        });
    }

    pub(crate) fn cancel_image_load(&mut self) {
        if let Some(doc) = &mut self.reader.document {
            doc.loading = None;
        }
    }

    pub(crate) fn load_mail_images(&mut self) {
        let (Some(doc), Some(key), Some(handle)) = (
            &mut self.reader.document,
            self.selected_key.clone(),
            self.handle.clone(),
        ) else {
            return;
        };
        if doc.loading.is_some() {
            return;
        }
        let urls: Vec<_> = doc
            .remote
            .iter()
            .filter(|url| !self.reader_images.contains(url))
            .cloned()
            .collect();
        if urls.is_empty() {
            return;
        }
        let token = std::sync::Arc::new(());
        let request = std::sync::Arc::downgrade(&token);
        doc.loading = Some(token);
        doc.failed = false;
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut pixels = 12_000_000;
            let mut remaining = MAX_BYTES;
            let mut db = Engine::open().ok();
            for url in urls {
                if request.strong_count() == 0
                    || remaining == 0
                    || pixels == 0
                    || Instant::now() >= deadline
                {
                    break;
                }
                let Some(data) = download(&url, remaining.min(ONE_IMAGE), deadline) else {
                    continue;
                };
                if request.strong_count() == 0 {
                    break;
                }
                remaining -= data.len();
                let Some(image) = preview(&data, &mut pixels) else {
                    continue;
                };
                if let Some(db) = &mut db {
                    let _ = db.store_remote_image(&key, &url, &data);
                }
                let target = key.clone();
                let update = request.clone();
                handle.update(move |s, _| {
                    if update.strong_count() != 0 && s.selected_key.as_ref() == Some(&target) {
                        s.reader_images.insert(url, image);
                    }
                });
            }
            handle.update(move |s, _| {
                if request.strong_count() != 0
                    && s.selected_key.as_ref() == Some(&key)
                    && let Some(doc) = &mut s.reader.document
                {
                    doc.loading = None;
                    doc.failed = doc.remote.iter().any(|url| !s.reader_images.contains(url));
                    if let Some((width, scale, _)) = doc.requested {
                        s.layout_mail(width as f32, scale);
                    }
                }
            });
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Exercise the same HTTPS and raster decoder used by Load images against a public test asset.
    #[test]
    #[ignore = "requires network access to the Rust website"]
    fn a_public_newsletter_image_can_be_downloaded_and_decoded() {
        let bytes = download(
            "https://www.rust-lang.org/logos/rust-logo-64x64.png",
            ONE_IMAGE,
            Instant::now() + Duration::from_secs(30),
        )
        .expect("public PNG");
        assert_eq!(preview(&bytes, &mut 12_000_000).unwrap().size(), (64, 64));
    }

    #[test]
    fn only_public_https_image_destinations_are_eligible() {
        for s in [
            "file:///etc/hosts",
            "data:text/html,test",
            "http://example.org/a",
            "https://u:p@example.org/",
            "https://example.org:9443/a",
        ] {
            assert!(https_image(s).is_none());
        }
        for ip in [
            "127.0.0.1",
            "169.254.1.1",
            "10.0.0.2",
            "::1",
            "fc00::1",
            "::ffff:127.0.0.1",
            "2002:7f00:1::1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()));
        }
        assert!(public_ip("1.1.1.1".parse().unwrap()));
        assert!(https_image("//example.org/image").is_some());
    }
}
