//! The map of the place an appointment is held at, under its location in the details card.
//! Locations that name no place (a room, a meeting link) show as text only.
use crate::{i18n::Label as L, state::State, ui::components::*};
use rune::{Color, El, Pixels, SurfaceFit, Tx, el};
use std::collections::HashMap;

/// A location's map, by location and style.
#[derive(Default)]
pub struct PlaceMaps(HashMap<(String, bool), Shown>);

impl PlaceMaps {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

enum Shown {
    Loading,
    /// The location names no place, or its map couldn't be drawn: it stays text.
    Absent,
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
        if self.calendar.maps.0.contains_key(&key) {
            return;
        }
        self.calendar.maps.0.insert(key.clone(), Shown::Loading);
        let language = crate::i18n::language_tag();
        std::thread::spawn(move || {
            let drawn = mail_engine::Engine::open()
                .and_then(|e| e.place_map(&location, language, dark))
                .ok()
                .flatten()
                .and_then(|map| {
                    let rgba = image::load_from_memory(&map.png).ok()?.into_rgba8();
                    Some((
                        rgba.width(),
                        rgba.height(),
                        rgba.into_raw(),
                        map.place.web_link(),
                    ))
                });
            handle.update(move |s, _| {
                let shown = match drawn {
                    Some((width, height, rgba, link)) => {
                        let pixels = Pixels::new();
                        pixels.set(width, height, rgba);
                        Shown::Ready { pixels, link }
                    }
                    None => Shown::Absent,
                };
                s.calendar.maps.0.insert(key, shown);
            });
        });
    }
}

/// The map for `location`, or an empty element that asks for it once it shows.
pub(super) fn view(s: &State, p: Palette, location: &str) -> Option<El> {
    if !s.calendar.preferences.show_maps || !mail_engine::places::AVAILABLE || location.is_empty() {
        return None;
    }
    let dark = crate::ui::tags::dark(p);
    let key = (location.to_owned(), dark);
    match s.calendar.maps.0.get(&key) {
        Some(Shown::Absent) => None,
        Some(Shown::Loading) => Some(el().key("place-map-loading")),
        None => Some(
            el().key(format!("place-map-request-{dark}-{location}"))
                .on_mount(move |s: &mut State, _: &mut Tx| {
                    s.request_place_map(key.0.clone(), key.1)
                }),
        ),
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
