//! The map of the place an appointment is held at, under its location in the details card.
//! Locations that name no place (a room, a meeting link) show as text only.
use crate::{i18n::Label as L, state::State, ui::components::*};
use rune::{Color, El, Pixels, SurfaceFit, Tx, el};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// How long a map that failed to load (offline, a server error) waits before it is tried again
/// on the next open.
const RETRY: Duration = Duration::from_secs(60);
/// How long "no place" holds before the engine is asked again; it keeps its own answer for
/// 30 days, so this only lets a long-running app see that answer expire.
const FORGET: Duration = Duration::from_secs(60 * 60);
/// The most maps kept decoded at once (about 320 KiB each); the engine keeps them all on disk.
const KEPT: usize = 24;

/// A location's map, by location and style.
#[derive(Default)]
pub struct PlaceMaps(HashMap<(String, bool), Shown>);

impl PlaceMaps {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Record a location's map (loading or settled), forgetting every other settled map once
    /// [`KEPT`] are held; reopening one reads it back from the engine.
    fn keep(&mut self, key: (String, bool), shown: Shown) {
        if self.0.len() >= KEPT {
            self.0
                .retain(|other, shown| other == &key || matches!(shown, Shown::Loading));
        }
        self.0.insert(key, shown);
    }
}

enum Shown {
    Loading,
    /// The location named no place when asked at this time: it stays text.
    Absent(Instant),
    /// The lookup or drawing failed at this time; the next open after [`RETRY`] tries again.
    Failed(Instant),
    Ready {
        pixels: Pixels,
        link: String,
    },
}

impl State {
    /// Look up and draw the map for `location` in the background, once per location and style.
    fn request_place_map(&mut self, location: String, dark: bool) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let key = (location.clone(), dark);
        if !stale(self.calendar.maps.0.get(&key)) {
            return;
        }
        self.calendar.maps.keep(key.clone(), Shown::Loading);
        let language = crate::i18n::language_tag();
        std::thread::spawn(move || {
            // Ok(None): no place. An error, or a picture that won't decode: try again later.
            let drawn = mail_engine::Engine::open()
                .and_then(|e| e.place_map(&location, language, dark))
                .and_then(|map| {
                    map.map(|map| {
                        let rgba = image::load_from_memory(&map.png)
                            .map_err(mail_core::service("Map"))?
                            .into_rgba8();
                        Ok((
                            rgba.width(),
                            rgba.height(),
                            rgba.into_raw(),
                            map.place.web_link(),
                        ))
                    })
                    .transpose()
                });
            handle.update(move |s, _| {
                let shown = match drawn {
                    Ok(Some((width, height, rgba, link))) => {
                        let pixels = Pixels::new();
                        pixels.set(width, height, rgba);
                        Shown::Ready { pixels, link }
                    }
                    Ok(None) => Shown::Absent(Instant::now()),
                    Err(_) => Shown::Failed(Instant::now()),
                };
                s.calendar.maps.keep(key, shown);
            });
        });
    }
}

/// Whether a location's map should be asked for: never asked, or an answer that has run out.
fn stale(shown: Option<&Shown>) -> bool {
    match shown {
        None => true,
        Some(Shown::Failed(at)) => at.elapsed() >= RETRY,
        Some(Shown::Absent(at)) => at.elapsed() >= FORGET,
        Some(Shown::Loading | Shown::Ready { .. }) => false,
    }
}

/// The map for `location`, or an empty element that asks for it once it shows.
pub(super) fn view(s: &State, p: Palette, location: &str) -> Option<El> {
    if !s.calendar.preferences.show_maps || !mail_engine::places::AVAILABLE || location.is_empty() {
        return None;
    }
    let dark = crate::ui::tags::dark(p);
    let key = (location.to_owned(), dark);
    let shown = s.calendar.maps.0.get(&key);
    match shown {
        _ if stale(shown) => Some(
            el().key(format!("place-map-request-{dark}-{location}"))
                .on_mount(move |s: &mut State, _: &mut Tx| {
                    s.request_place_map(key.0.clone(), key.1)
                }),
        ),
        None | Some(Shown::Absent(_) | Shown::Failed(_)) => None,
        Some(Shown::Loading) => Some(el().key("place-map-loading")),
        Some(Shown::Ready { pixels, link }) => {
            let (width, height) = mail_engine::places::MAP_SIZE;
            let link = link.clone();
            let pin = el()
                .size(16., 16.)
                .radius(8.)
                .fill(p.accent)
                .border(3., Color::WHITE)
                .shadow(2., 6., Color::BLACK.alpha(0.3));
            Some(
                el().key("place-map")
                    .w_full()
                    .h(height as f32 * (404. / width as f32))
                    .radius(10.)
                    .clip_rounded(10.)
                    .border(1., p.line)
                    .pixels_fit(pixels, SurfaceFit::Fill)
                    .center()
                    .child(pin)
                    .child(
                        label(L::MapCredit.get(), FIGURE, p.muted)
                            .px(4.)
                            .radius(3.)
                            .fill(p.card.alpha(0.85))
                            .absolute(6., height as f32 - 22.),
                    )
                    .label(L::OpenMap.get())
                    .help(L::OpenMap.get())
                    .role("link")
                    .focusable(true)
                    .cursor(rune::Cursor::Pointer)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if let Err(e) = tx.open_url(&link) {
                            s.notice = e.to_string();
                        }
                    }),
            )
        }
    }
}

#[cfg(test)]
pub(super) fn show(s: &mut State, location: &str, dark: bool, link: &str) {
    let pixels = Pixels::new();
    pixels.set(2, 2, vec![128; 16]);
    s.calendar.maps.0.insert(
        (location.to_owned(), dark),
        Shown::Ready {
            pixels,
            link: link.to_owned(),
        },
    );
}

#[cfg(test)]
pub(super) fn settle(s: &mut State, location: &str, failed: bool, ago: Duration) {
    for dark in [false, true] {
        let at = Instant::now().checked_sub(ago).unwrap_or_else(Instant::now);
        let shown = if failed {
            Shown::Failed(at)
        } else {
            Shown::Absent(at)
        };
        s.calendar.maps.0.insert((location.to_owned(), dark), shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_map_cache_should_forget_settled_maps_but_keep_loading_ones() {
        let mut maps = PlaceMaps::default();
        maps.0.insert(("Loading".into(), false), Shown::Loading);
        for i in 1..KEPT {
            maps.0
                .insert((format!("Place {i}"), false), Shown::Absent(Instant::now()));
        }
        maps.keep(("New".into(), false), Shown::Loading);
        assert_eq!(maps.0.len(), 2);
        assert!(maps.0.contains_key(&("Loading".into(), false)));
    }

    #[test]
    fn maps_that_finish_together_should_still_stay_within_the_limit() {
        let mut maps = PlaceMaps::default();
        for i in 0..=KEPT {
            maps.keep((format!("Place {i}"), false), Shown::Loading);
        }
        for i in 0..=KEPT {
            maps.keep((format!("Place {i}"), false), Shown::Absent(Instant::now()));
        }
        assert!(maps.0.len() <= KEPT);
    }
}
