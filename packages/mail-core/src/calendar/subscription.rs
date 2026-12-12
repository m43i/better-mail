//! A display-only iCalendar projection. Provider identifiers are namespaced per account.
use super::{Appointment, When};
use crate::Uuid;
use chrono::{DateTime, Utc};
use icalendar::{Calendar, Component, Event, EventLike};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Device appointments use the absent account key.
pub type CalendarEventsBySource = BTreeMap<Option<Uuid>, Vec<Appointment>>;

pub fn subscription_calendar(sources: &CalendarEventsBySource, updated: DateTime<Utc>) -> String {
    let mut calendar = Calendar::new();
    calendar.name("Better Mail");
    for (account, events) in sources {
        // Providers may return the same occurrence more than once or in a different order.
        let ordered: BTreeMap<_, _> = events.iter().map(|e| (e.id.as_str(), e)).collect();
        for (id, appointment) in ordered {
            let uid = Sha256::new()
                .chain_update(account.unwrap_or_default().as_bytes())
                .chain_update(id.as_bytes())
                .finalize();
            let mut event = Event::new();
            event
                .uid(&format!("{uid:x}@better-mail.local"))
                .timestamp(updated)
                .summary(&appointment.title.replace('\r', ""))
                .location(&appointment.location.replace('\r', ""));
            match appointment.when {
                When::Timed { start, end } => event.starts(start).ends(end),
                When::AllDay { start, end } => event.starts(start).ends(end),
            };
            calendar.push(event);
        }
    }
    calendar.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use icalendar::CalendarComponent;

    #[test]
    fn subscription_preserves_dates_and_namespaces_stable_event_ids() {
        let start = chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        let event = Appointment {
            calendar_id: None,
            id: "private-server-path".into(),
            title: "Meet, plan; finish\nRésumé".into(),
            location: "Desk".into(),
            scheduling: Default::default(),
            meeting: None,
            when: When::AllDay {
                start,
                end: start.succ_opt().unwrap(),
            },
        };
        let mut sources = BTreeMap::from([
            (None, vec![event.clone(), event.clone()]),
            (Some(Uuid::new_v4()), vec![event.clone()]),
        ]);
        let stamp = Utc::now();
        let raw = subscription_calendar(&sources, stamp);
        assert!(!raw.contains(&event.id));
        let parsed: Calendar = raw.parse().unwrap();
        let mut ids = Vec::new();
        for component in &parsed.components {
            let CalendarComponent::Event(item) = component else {
                panic!()
            };
            ids.push(item.get_uid().unwrap());
            assert_eq!(item.get_summary(), Some(event.title.as_str()));
            assert_eq!(
                crate::invitations::event_time(item).unwrap(),
                Some(event.when.clone())
            );
        }
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        sources.get_mut(&None).unwrap().last_mut().unwrap().title = "Renamed".into();
        let changed = subscription_calendar(&sources, stamp);
        for id in ids {
            assert!(icalendar::parser::unfold(&changed).contains(id));
        }
    }
}
