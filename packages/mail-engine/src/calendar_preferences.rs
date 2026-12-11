use crate::Engine;
use mail_core::{Result, Uuid, service};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum WeekStart {
    #[default]
    Monday,
    Sunday,
}

/// Display settings on this device. A source of `None` denotes its local calendar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarPreferences {
    pub publish_to_desktop: bool,
    pub week_start: WeekStart,
    pub show_weekends: bool,
    pub full_day: bool,
    pub hidden_sources: BTreeSet<Option<Uuid>>,
    pub hidden_collections: BTreeMap<Uuid, BTreeSet<String>>,
    /// Appointments whose tags are all hidden stay out of view. Untagged appointments always show.
    pub hidden_tags: BTreeSet<Uuid>,
    /// Appointment places are looked up on OpenStreetMap and shown on a map.
    pub show_maps: bool,
}

impl Default for CalendarPreferences {
    fn default() -> Self {
        Self {
            publish_to_desktop: false,
            week_start: WeekStart::Monday,
            show_weekends: true,
            full_day: false,
            hidden_sources: BTreeSet::new(),
            hidden_collections: BTreeMap::new(),
            hidden_tags: BTreeSet::new(),
            show_maps: true,
        }
    }
}

impl CalendarPreferences {
    pub fn collection_visible(&self, account: Uuid, collection: Option<&str>) -> bool {
        !collection.is_some_and(|id| {
            self.hidden_collections
                .get(&account)
                .is_some_and(|ids| ids.contains(id))
        })
    }

    pub fn toggle_collection(&mut self, account: Uuid, collection: &str) {
        let hidden = self.hidden_collections.entry(account).or_default();
        if !hidden.remove(collection) {
            hidden.insert(collection.to_owned());
        } else if hidden.is_empty() {
            self.hidden_collections.remove(&account);
        }
    }
}

impl Engine {
    pub fn calendar_preferences(&self) -> Result<CalendarPreferences> {
        let data: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT data FROM calendar_preferences WHERE id=1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(service("Load calendar preferences"))?;
        match data {
            Some(data) => serde_json::from_slice(&data).map_err(service("Calendar preferences")),
            None => Ok(CalendarPreferences::default()),
        }
    }

    pub fn set_calendar_preferences(&self, preferences: &CalendarPreferences) -> Result<()> {
        self.db.execute("INSERT INTO calendar_preferences(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
            [serde_json::to_vec(preferences).map_err(service("Calendar preferences"))?])
            .map_err(service("Save calendar preferences"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_preferences_round_trip_in_existing_store() {
        let directory = tempfile::tempdir().unwrap();
        let db = Engine::open_at(directory.path()).unwrap();
        assert_eq!(
            db.calendar_preferences().unwrap(),
            CalendarPreferences::default()
        );
        let prefs = CalendarPreferences {
            publish_to_desktop: true,
            week_start: WeekStart::Sunday,
            show_weekends: false,
            full_day: true,
            hidden_sources: [None, Some(Uuid::new_v4())].into_iter().collect(),
            hidden_collections: [(Uuid::new_v4(), BTreeSet::from(["work".into()]))].into(),
            hidden_tags: [Uuid::new_v4()].into_iter().collect(),
            show_maps: false,
        };
        db.set_calendar_preferences(&prefs).unwrap();
        drop(db);
        assert_eq!(
            Engine::open_at(directory.path())
                .unwrap()
                .calendar_preferences()
                .unwrap(),
            prefs
        );
    }
}
