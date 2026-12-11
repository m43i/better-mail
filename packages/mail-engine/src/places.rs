//! Maps of appointment places. A location is looked up on OpenStreetMap once, whether or not
//! it names a place, and each place's map is drawn once per style.
use crate::Engine;
use mail_core::{Result, service};
pub use mail_maps::{AVAILABLE, Place};
use rusqlite::{OptionalExtension, params};

pub(crate) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS places(
        location TEXT PRIMARY KEY COLLATE NOCASE, place TEXT, checked INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS place_maps(
        location TEXT NOT NULL REFERENCES places(location) ON DELETE CASCADE,
        style TEXT NOT NULL, png BLOB NOT NULL, PRIMARY KEY(location,style));";

/// A location that named no place is asked about again after this long: OpenStreetMap grows.
const RECHECK_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// The size maps are drawn at, in points: the appointment card's width.
pub const MAP_SIZE: (u32, u32) = (404, 200);

/// The map of the place an appointment's location names.
pub struct PlaceMap {
    pub place: Place,
    pub png: Vec<u8>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Engine {
    /// The place `location` names: saved, or looked up and saved. `None` for text that names
    /// no place, such as a room or a meeting link.
    pub fn locate(&self, location: &str, language: &str) -> Result<Option<Place>> {
        let location = location.trim();
        let saved: Option<(Option<String>, i64)> = self
            .db
            .query_row(
                "SELECT place,checked FROM places WHERE location=?",
                [location],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(service("Places"))?;
        match saved {
            Some((Some(place), _)) => {
                return serde_json::from_str(&place).map_err(service("Saved place"));
            }
            Some((None, checked)) if now_ms() - checked < RECHECK_MS => return Ok(None),
            _ => {}
        }
        let place = mail_maps::locate(location, language)?;
        self.save_place(location, place.as_ref())?;
        Ok(place)
    }

    pub(crate) fn save_place(&self, location: &str, place: Option<&Place>) -> Result<()> {
        let place = place
            .map(serde_json::to_string)
            .transpose()
            .map_err(service("Saved place"))?;
        self.db
            .execute(
                "INSERT INTO places(location,place,checked) VALUES(?,?,?)
                 ON CONFLICT(location) DO UPDATE SET place=excluded.place,checked=excluded.checked",
                params![location.trim(), place, now_ms()],
            )
            .map_err(service("Places"))?;
        Ok(())
    }

    /// The map of the place `location` names, drawn in the light or dark style.
    pub fn place_map(
        &self,
        location: &str,
        language: &str,
        dark: bool,
    ) -> Result<Option<PlaceMap>> {
        if !mail_maps::AVAILABLE {
            return Ok(None);
        }
        let Some(place) = self.locate(location, language)? else {
            return Ok(None);
        };
        let location = location.trim();
        let style = if dark { "dark" } else { "light" };
        let saved: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT png FROM place_maps WHERE location=? AND style=?",
                [location, style],
                |r| r.get(0),
            )
            .optional()
            .map_err(service("Place maps"))?;
        if let Some(png) = saved {
            return Ok(Some(PlaceMap { place, png }));
        }
        let cache = self
            .db
            .path()
            .and_then(|p| std::path::Path::new(p).parent())
            .map_or_else(std::env::temp_dir, std::path::Path::to_path_buf)
            .join("maps");
        let png = mail_maps::draw(&place, dark, MAP_SIZE.0, MAP_SIZE.1, &cache)?;
        self.db
            .execute(
                "INSERT OR REPLACE INTO place_maps(location,style,png) VALUES(?,?,?)",
                params![location, style, png],
            )
            .map_err(service("Place maps"))?;
        Ok(Some(PlaceMap { place, png }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_place_should_be_answered_without_asking_again() {
        let directory = tempfile::tempdir().unwrap();
        let engine = Engine::open_at(directory.path()).unwrap();
        let gate = Place {
            latitude: 52.516275,
            longitude: 13.377704,
            zoom: 16,
        };
        engine
            .save_place("Pariser Platz 1, Berlin", Some(&gate))
            .unwrap();
        engine.save_place("Meeting room 2", None).unwrap();
        assert_eq!(
            engine.locate(" pariser platz 1, berlin ", "en").unwrap(),
            Some(gate)
        );
        assert_eq!(engine.locate("Meeting room 2", "en").unwrap(), None);
    }
}
