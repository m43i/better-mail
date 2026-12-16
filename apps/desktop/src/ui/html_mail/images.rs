use crate::{
    state::State,
    ui::inline_media::{Picture, ReaderImages},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mail_engine::Engine;
use reqwest::blocking::Client;
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    io::Read,
    net::{IpAddr, ToSocketAddrs},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use url::Url;

const ONE_IMAGE: usize = 5 * 1024 * 1024;
/// Downloads at the same time, as browsers do per host.
const PARALLEL: usize = 6;
/// How long arriving images wait for each other, so a letter lays out again for several.
const BATCH: Duration = Duration::from_millis(120);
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
        images.insert(
            key.clone(),
            Picture::open(&STANDARD.decode(data).ok()?, pixels)?,
        );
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

/// One letter's image downloads. Images of a letter mostly share a host, so its checked
/// addresses and its connections are kept for the next one.
struct Downloads {
    clients: Mutex<HashMap<String, Client>>,
    deadline: Instant,
}

impl Downloads {
    fn new(within: Duration) -> Self {
        Self {
            clients: Mutex::default(),
            deadline: Instant::now() + within,
        }
    }

    /// A client bound to the host's addresses, all of them public.
    fn client(&self, url: &Url) -> Option<Client> {
        let host = url.host_str()?;
        let lock = || self.clients.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(client) = lock().get(host) {
            return Some(client.clone());
        }
        let name = host.trim_matches(['[', ']']);
        let addrs: Vec<_> = (name, 443).to_socket_addrs().ok()?.collect();
        if addrs.is_empty() || addrs.iter().any(|a| !public_ip(a.ip())) {
            return None;
        }
        let client = Client::builder()
            .no_proxy()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(name, &addrs)
            .build()
            .ok()?;
        Some(lock().entry(host.to_owned()).or_insert(client).clone())
    }

    fn image(&self, src: &str) -> Option<Vec<u8>> {
        let mut url = https_image(src)?;
        for _ in 0..4 {
            // Each redirect goes to a checked host too.
            let res = self
                .client(&url)?
                .get(url.clone())
                .header("Accept", "image/png,image/jpeg,image/gif,image/webp")
                .timeout(
                    self.deadline
                        .checked_duration_since(Instant::now())?
                        .min(Duration::from_secs(8)),
                )
                .send()
                .ok()?;
            if res.status().is_redirection() {
                let next = url
                    .join(res.headers().get("Location")?.to_str().ok()?)
                    .ok()?;
                url = https_image(next.as_str())?;
                continue;
            }
            if !res.status().is_success()
                || res.content_length().is_some_and(|n| n > ONE_IMAGE as u64)
            {
                return None;
            }
            let mut bytes = Vec::new();
            res.take(ONE_IMAGE as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            return (bytes.len() <= ONE_IMAGE).then_some(bytes);
        }
        None
    }
}

/// Download `urls` several at a time, from the top of the letter down, and hand over what has
/// arrived every [`BATCH`]. Stops when `wanted` ends or `batch` returns false.
fn fetch_in_batches(
    urls: &[String],
    fetch: impl Fn(&str) -> Option<Vec<u8>> + Sync,
    wanted: impl Fn() -> bool + Sync,
    mut batch: impl FnMut(Vec<(String, Vec<u8>)>) -> bool,
) {
    let next = AtomicUsize::new(0);
    let (sender, arrived) = mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..PARALLEL.min(urls.len()) {
            let sender = sender.clone();
            let (next, fetch, wanted) = (&next, &fetch, &wanted);
            scope.spawn(move || {
                while wanted()
                    && let Some(url) = urls.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    if let Some(data) = fetch(url)
                        && sender.send((url.clone(), data)).is_err()
                    {
                        break;
                    }
                }
            });
        }
        drop(sender);
        // The receiver moves in here, so leaving early also ends the downloads.
        let arrived = arrived;
        while let Ok(first) = arrived.recv() {
            let due = Instant::now() + BATCH;
            let mut images = vec![first];
            while let Some(left) = due.checked_duration_since(Instant::now())
                && let Ok(image) = arrived.recv_timeout(left)
            {
                images.push(image);
            }
            if !wanted() || !batch(images) {
                break;
            }
        }
    });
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
            let mut pixels = 12_000_000;
            let mut remaining = MAX_BYTES;
            let db = Engine::open().ok();
            let downloads = Downloads::new(Duration::from_secs(30));
            fetch_in_batches(
                &urls,
                |url| downloads.image(url),
                || request.strong_count() != 0 && Instant::now() < downloads.deadline,
                |arrived| {
                    let mut images = Vec::new();
                    for (url, data) in arrived {
                        if data.len() > remaining {
                            continue;
                        }
                        let Some(picture) = Picture::open(&data, &mut pixels) else {
                            continue;
                        };
                        remaining -= data.len();
                        if let Some(db) = &db {
                            let _ = db.store_remote_image(&key, &url, &data);
                        }
                        images.push((url, picture));
                    }
                    let target = key.clone();
                    let update = request.clone();
                    handle.update(move |s, _| {
                        if update.strong_count() != 0 && s.selected_key.as_ref() == Some(&target) {
                            for (url, picture) in images {
                                s.reader_images.insert(url, picture);
                            }
                            s.layout_mail_again();
                        }
                    });
                    remaining > 0 && pixels > 0
                },
            );
            handle.update(move |s, _| {
                if request.strong_count() != 0
                    && s.selected_key.as_ref() == Some(&key)
                    && let Some(doc) = &mut s.reader.document
                {
                    doc.loading = None;
                    doc.failed = doc.remote.iter().any(|url| !s.reader_images.contains(url));
                    s.layout_mail_again();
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
        let bytes = Downloads::new(Duration::from_secs(30))
            .image("https://www.rust-lang.org/logos/rust-logo-64x64.png")
            .expect("public PNG");
        let picture = Picture::open(&bytes, &mut 12_000_000).unwrap();
        assert_eq!(picture.size(), (64, 64));
        assert!(picture.pixels().is_some());
    }

    #[test]
    fn images_that_arrive_together_should_come_in_one_batch() {
        let urls: Vec<String> = (0..20).map(|n| format!("image-{n}")).collect();
        let mut batches = Vec::new();
        fetch_in_batches(
            &urls,
            |url| (url != "image-3").then(|| url.as_bytes().to_vec()),
            || true,
            |images| {
                batches.push(images);
                true
            },
        );
        assert!(batches.len() < 10, "{} batches", batches.len());
        let mut arrived: Vec<String> = batches.into_iter().flatten().map(|(url, _)| url).collect();
        arrived.sort();
        let mut expected = urls;
        expected.remove(3);
        expected.sort();
        assert_eq!(arrived, expected);
    }

    #[test]
    fn downloads_should_end_when_nobody_wants_more() {
        let urls: Vec<String> = (0..100).map(|n| n.to_string()).collect();
        let fetched = AtomicUsize::new(0);
        let fetch = |_: &str| {
            fetched.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(20));
            Some(Vec::new())
        };
        // The letter is full after the first batch.
        fetch_in_batches(&urls, fetch, || true, |_| false);
        assert!(fetched.load(Ordering::Relaxed) < urls.len());
        // The reader moved on to another letter.
        fetched.store(0, Ordering::Relaxed);
        fetch_in_batches(&urls, fetch, || false, |_| true);
        assert_eq!(fetched.load(Ordering::Relaxed), 0);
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
