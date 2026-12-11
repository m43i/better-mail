//! Maps of appointment places: a location's text found on OpenStreetMap (Nominatim) and drawn
//! as a street map with MapLibre Native from OpenFreeMap's tiles.
//!
//! Only a location that reads as a real place gets a map. Text such as "Meeting room 2" or
//! "Studio" finds no place, so it stays text.
use mail_core::{MailError, Result, service};
use serde::{Deserialize, Serialize};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

#[cfg(not(target_os = "windows"))]
mod render;

/// Where places are looked up by name.
const SEARCH_SERVER: &str = "https://nominatim.openstreetmap.org/search";
/// Nominatim's usage policy: at most one search a second, from a named application.
const SEARCH_INTERVAL: Duration = Duration::from_secs(1);
const USER_AGENT: &str = concat!("Better Mail/", env!("CARGO_PKG_VERSION"));

/// A place a location names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
    /// How close the map is drawn: street level for an address, wider for a town.
    pub zoom: u8,
}

impl Place {
    /// The place on OpenStreetMap's website, to open in the browser.
    pub fn web_link(&self) -> String {
        format!(
            "https://www.openstreetmap.org/?mlat={lat:.6}&mlon={lon:.6}#map={zoom}/{lat:.6}/{lon:.6}",
            lat = self.latitude,
            lon = self.longitude,
            zoom = self.zoom
        )
    }
}

/// One answer from Nominatim's search.
#[derive(Deserialize)]
struct Found {
    lat: String,
    lon: String,
    display_name: String,
    /// The place's own name, which leads `display_name`; empty for a plain address.
    #[serde(default)]
    name: String,
    #[serde(default)]
    addresstype: String,
    /// How well known the place is, from 0 to 1.
    #[serde(default)]
    importance: f64,
}

/// Settlements and regions: a one-word location ("Berlin") counts only when it names one.
const AREAS: [&str; 12] = [
    "city",
    "town",
    "village",
    "hamlet",
    "municipality",
    "suburb",
    "borough",
    "quarter",
    "county",
    "state",
    "region",
    "country",
];

fn zoom(addresstype: &str) -> u8 {
    match addresstype {
        "country" => 5,
        "state" | "region" => 7,
        "county" => 9,
        "city" | "municipality" => 11,
        "town" | "borough" => 12,
        "village" | "suburb" | "quarter" | "hamlet" => 14,
        _ => 16,
    }
}

/// A location's words, lower case: letters and digits, without punctuation.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// How well known a landmark must be for its name alone to count ("Brandenburger Tor").
const LANDMARK: f64 = 0.45;

/// Whether `word` from a location appears among `answer`'s words, an abbreviation such as
/// "str" as the start of one.
fn mentions(answer: &[String], word: &str) -> bool {
    answer
        .iter()
        .any(|a| a == word || (word.len() >= 3 && a.starts_with(word)))
}

/// Whether an answer is the place the location names, not just something that shares its
/// words. Most of the location's words must appear in the answer, and the location must place
/// it: a word from its address (street, town) rather than only its name, unless it names a
/// settlement or a well-known landmark. OpenStreetMap has rooms called "Meeting room 2" all
/// over the world; a location of only those words places none of them.
fn names(location: &str, found: &Found) -> bool {
    let (numbers, asked): (Vec<String>, Vec<String>) = words(location)
        .into_iter()
        .partition(|w| w.chars().any(|c| c.is_ascii_digit()));
    if asked.is_empty() {
        return false;
    }
    let answer = words(&found.display_name);
    // House numbers and postcodes must match exactly: number 5 is not number 50.
    if !numbers.iter().all(|n| answer.contains(n)) {
        return false;
    }
    let matched = asked.iter().filter(|w| mentions(&answer, w)).count();
    if matched * 3 < asked.len() * 2 {
        return false;
    }
    let area = AREAS.contains(&found.addresstype.as_str());
    let landmark = found.importance >= LANDMARK;
    let address = words(
        found
            .display_name
            .strip_prefix(found.name.as_str())
            .unwrap_or(&found.display_name),
    );
    let placed = asked.len() + numbers.len() > 1 && asked.iter().any(|w| mentions(&address, w));
    area || landmark || placed
}

/// Ways to ask for a location, most specific first: the whole text, then without its leading
/// part ("Meeting room 2, Hauptstraße 5, Berlin" → "Hauptstraße 5, Berlin"). The shorter
/// question is asked only while it still holds a house number (up to four digits, perhaps
/// with a letter; a postcode is longer), so a street address never falls back to its town or
/// postcode area.
fn queries(location: &str) -> Vec<String> {
    let parts: Vec<&str> = location
        .split([',', ';', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let mut asked = vec![parts.join(", ")];
    let house_number = |word: &String| {
        let digits = word.chars().take_while(char::is_ascii_digit).count();
        (1..=4).contains(&digits) && word.chars().skip(digits).all(char::is_alphabetic)
    };
    let street = |part: &&str| words(part).iter().any(house_number);
    if parts.len() >= 3 && street(&parts[1]) {
        asked.push(parts[1..].join(", "));
    }
    asked
}

/// The location without web addresses, with or without a scheme: a meeting link beside an
/// address isn't part of it.
fn without_links(location: &str) -> String {
    let mut text = location.to_owned();
    for (range, _) in mail_core::calendar::web_links(location).into_iter().rev() {
        text.replace_range(range, "");
    }
    text
}

/// Words that mark dial-in details. A location carrying them is never sent anywhere.
const CONFERENCE_WORDS: [&str; 21] = [
    "passcode",
    "password",
    "passwort",
    "kennwort",
    "kenncode",
    "zugangscode",
    "pin",
    "pwd",
    "code",
    "accès",
    "acces",
    "dial",
    "einwahl",
    "tel",
    "tél",
    "phone",
    "telefon",
    "téléphone",
    "sip",
    "callto",
    "facetime",
];

/// Whether a location carries conference details: a passcode, a meeting ID or a phone number.
/// A street address has at most a house number and a postcode, so ten digits are a number to
/// call or a meeting to enter.
fn conference_details(location: &str) -> bool {
    let words = words(location);
    let meeting_id = words.windows(2).any(|pair| {
        matches!(
            pair[0].as_str(),
            "meeting" | "conference" | "konferenz" | "besprechungs"
        ) && matches!(pair[1].as_str(), "id" | "code" | "nummer" | "number")
    });
    let digits = location.chars().filter(char::is_ascii_digit).count();
    // Seven digits in one run of digits, spaces, dashes, dots, slashes or brackets are a phone
    // number ("555-0123", "030 1234 567"); a house number and postcode are split by a comma
    // or a name.
    let dialled = location
        .split(|c: char| !(c.is_ascii_digit() || " -./()".contains(c)))
        .any(|run| run.chars().filter(char::is_ascii_digit).count() >= 7);
    let phone = location
        .split('+')
        .skip(1)
        .any(|rest| rest.trim_start().starts_with(|c: char| c.is_ascii_digit()));
    meeting_id
        || phone
        || dialled
        || digits >= 10
        || words.iter().any(|w| CONFERENCE_WORDS.contains(&w.as_str()))
}

/// What may be asked about a location, most specific first; nothing for text that names no
/// place or carries conference details, so those make no request at all.
fn lookups(location: &str) -> Vec<String> {
    let location = without_links(location);
    if conference_details(&location)
        || words(&location)
            .iter()
            .all(|w| !w.chars().any(char::is_alphabetic))
    {
        return Vec::new();
    }
    queries(&location)
}

/// The time the last search went out, so searches leave a second between them.
static LAST_SEARCH: Mutex<Option<Instant>> = Mutex::new(None);

fn search(client: &reqwest::blocking::Client, query: &str, language: &str) -> Result<Vec<Found>> {
    {
        let mut last = LAST_SEARCH
            .lock()
            .map_err(|_| MailError::Invalid("Place search is unavailable.".into()))?;
        if let Some(wait) = last.map(|t| SEARCH_INTERVAL.saturating_sub(t.elapsed())) {
            std::thread::sleep(wait);
        }
        *last = Some(Instant::now());
    }
    let mut url = url::Url::parse(SEARCH_SERVER).map_err(service("Place search"))?;
    url.query_pairs_mut()
        .append_pair("format", "jsonv2")
        .append_pair("limit", "3")
        .append_pair("q", query)
        .append_pair("accept-language", language);
    client
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .and_then(reqwest::blocking::Response::json)
        .map_err(service("Place search"))
}

/// The place a location names, or `None` when it names none (a room, a link, a nickname).
/// `language` is a BCP 47 tag for the names Nominatim compares against.
pub fn locate(location: &str, language: &str) -> Result<Option<Place>> {
    let asked = lookups(location);
    if asked.is_empty() {
        return Ok(None);
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(service("HTTP client"))?;
    for query in asked {
        for found in search(&client, &query, language)? {
            if !names(&query, &found) {
                continue;
            }
            let (Ok(latitude), Ok(longitude)) = (found.lat.parse(), found.lon.parse()) else {
                continue;
            };
            return Ok(Some(Place {
                latitude,
                longitude,
                zoom: zoom(&found.addresstype),
            }));
        }
    }
    Ok(None)
}

/// A street map around `place`, `width` × `height` points, as PNG.
#[cfg(not(target_os = "windows"))]
pub fn draw(
    place: &Place,
    dark: bool,
    width: u32,
    height: u32,
    cache: &std::path::Path,
) -> Result<Vec<u8>> {
    render::draw(place, dark, width, height, cache)
}

/// Windows draws no maps yet; places show as text.
#[cfg(target_os = "windows")]
pub fn draw(_: &Place, _: bool, _: u32, _: u32, _: &std::path::Path) -> Result<Vec<u8>> {
    Err(MailError::Invalid(
        "Maps are not available on this system.".into(),
    ))
}

/// Whether this build draws maps at all.
pub const AVAILABLE: bool = cfg!(not(target_os = "windows"));

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, kind: &str) -> Found {
        Found {
            lat: "52.5".into(),
            lon: "13.4".into(),
            name: name.split(", ").next().unwrap_or_default().into(),
            display_name: name.into(),
            addresstype: kind.into(),
            importance: 0.0001,
        }
    }

    #[test]
    fn an_address_should_name_the_place_nominatim_finds_for_it() {
        let address = Found {
            name: String::new(),
            ..found(
                "5, Hauptstraße, Schöneberg, Berlin, 10827, Deutschland",
                "building",
            )
        };
        assert!(names("Hauptstr. 5, 10827 Berlin", &address));
        assert!(names(
            "Café Einstein, Berlin",
            &found(
                "Café Einstein, 58, Kurfürstenstraße, Berlin, Deutschland",
                "amenity"
            )
        ));
    }

    #[test]
    fn a_room_or_a_word_that_happens_to_match_should_name_no_place() {
        assert!(!names(
            "Meeting room 2",
            &found(
                "Meeting room 2, Mahalakshmi, Mumbai, Maharashtra, India",
                "commercial"
            )
        ));
        assert!(!names(
            "Meeting room 2",
            &found("Room 2, Old Kent Road, London, United Kingdom", "building")
        ));
        assert!(!names(
            "Studio",
            &found("Studio, Main Street, Springfield", "shop")
        ));
        assert!(!names("2", &found("2, Main Street", "building")));
    }

    #[test]
    fn a_well_known_landmark_should_count_by_its_name_alone() {
        let gate = Found {
            importance: 0.55,
            ..found(
                "Brandenburger Tor, 1, Pariser Platz, Berlin, Deutschland",
                "historic",
            )
        };
        assert!(names("Brandenburger Tor", &gate));
        assert!(names("Pariser Platz 1, Berlin", &gate));
    }

    #[test]
    fn a_town_on_its_own_should_name_the_town_and_be_drawn_wider() {
        let berlin = found("Berlin, Deutschland", "city");
        assert!(names("Berlin", &berlin));
        assert!(zoom(&berlin.addresstype) < zoom("building"));
    }

    #[test]
    fn a_location_with_a_room_in_front_should_also_be_asked_without_it() {
        assert_eq!(
            queries("Meeting room 2, Hauptstraße 5, Berlin"),
            [
                "Meeting room 2, Hauptstraße 5, Berlin",
                "Hauptstraße 5, Berlin"
            ]
        );
        assert_eq!(queries("Café Einstein; Berlin"), ["Café Einstein, Berlin"]);
    }

    #[test]
    fn a_street_address_should_never_fall_back_to_its_town() {
        assert_eq!(
            queries("Hauptstraße 5, Berlin, Germany"),
            ["Hauptstraße 5, Berlin, Germany"]
        );
        assert_eq!(
            queries("Hauptstraße 5, 10115 Berlin, Germany"),
            ["Hauptstraße 5, 10115 Berlin, Germany"]
        );
        assert!(lookups("Hauptstraße 5, 10115 Berlin").len() == 1);
    }

    #[test]
    fn a_house_number_or_postcode_must_match_exactly() {
        let at = |display: &str| Found {
            name: String::new(),
            ..found(display, "building")
        };
        assert!(names(
            "Hauptstraße 5",
            &at("5, Hauptstraße, Schöneberg, Berlin, 10827, Deutschland")
        ));
        assert!(!names(
            "Hauptstraße 5, Berlin",
            &at("50, Hauptstraße, Schöneberg, Berlin, 10827, Deutschland")
        ));
        assert!(!names(
            "Hauptstraße 5, 10115 Berlin",
            &at("5, Hauptstraße, Schöneberg, Berlin, 10827, Deutschland")
        ));
    }

    #[test]
    fn links_and_dial_in_details_should_never_be_looked_up() {
        for location in [
            "meet.google.com/abc-defg-hij",
            "https://us02web.zoom.us/j/42?pwd=secret",
            "Zoom 812 3456 7890, Passcode 123456",
            "Dial-in +49 30 1234567, PIN 9876",
            "Meeting ID 812 3456 7890",
            "Salle Paris, code d’accès 4821",
            "Room A, tel:555-0123",
            "Room A, 555-0123",
        ] {
            assert!(lookups(location).is_empty(), "{location}");
        }
        assert_eq!(
            lookups("Pariser Platz 1, Berlin, meet.google.com/abc-defg-hij"),
            ["Pariser Platz 1, Berlin"]
        );
        assert_eq!(
            lookups("Meeting room 2, Hauptstraße 5, 10827 Berlin"),
            [
                "Meeting room 2, Hauptstraße 5, 10827 Berlin",
                "Hauptstraße 5, 10827 Berlin"
            ]
        );
    }

    #[test]
    fn a_meeting_link_beside_an_address_should_be_left_out_of_the_search() {
        assert_eq!(
            queries(&without_links(
                "Pariser Platz 1, Berlin, https://meet.google.com/abc"
            )),
            ["Pariser Platz 1, Berlin"]
        );
    }

    #[test]
    fn a_meeting_link_should_not_be_looked_up() {
        assert_eq!(
            locate("https://meet.google.com/abc-defg-hij", "en").unwrap(),
            None
        );
    }

    #[test]
    fn the_web_link_should_center_on_the_place() {
        let place = Place {
            latitude: 52.516275,
            longitude: 13.377704,
            zoom: 16,
        };
        assert_eq!(
            place.web_link(),
            "https://www.openstreetmap.org/?mlat=52.516275&mlon=13.377704#map=16/52.516275/13.377704"
        );
    }

    #[test]
    #[ignore = "asks OpenStreetMap's Nominatim"]
    fn nominatim_should_find_an_address_but_not_a_room() {
        assert!(locate("Pariser Platz 1, Berlin", "de").unwrap().is_some());
        assert_eq!(locate("Meeting room 2", "en").unwrap(), None);
    }
}
