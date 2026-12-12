//! Publish the selected calendars once for all native readers. One worker coalesces
//! edits and refreshes the rolling window even when the mail window is in the tray.
mod feed;
mod register;

use crate::{i18n::Label as L, state::State};
use chrono::{Datelike, Local, Months, Utc};
use feed::{Feed, write_private};
use mail_core::{
    Result,
    calendar::{DateRange, subscription_calendar},
    service,
};
use mail_engine::{CalendarPreferences, Engine};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    time::Duration,
};

pub(super) const FILE: &str = "Better Mail.ics";
const INTERVAL: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(crate) struct Mirror {
    wake: Option<SyncSender<()>>,
    scope: Arc<AtomicU64>,
    pub(super) address: Option<String>,
    pub(super) warning: Option<String>,
    pub(super) registering: bool,
    pub(super) connect_when_ready: bool,
}

fn directory() -> io::Result<PathBuf> {
    directories::ProjectDirs::from("", "Better Mail", "better-mail")
        .map(|p| p.data_local_dir().join("calendar-subscription"))
        .ok_or_else(|| io::Error::other("Calendar data directory unavailable"))
}

fn publish(
    engine: &mut Engine,
    prefs: &CalendarPreferences,
    dir: &Path,
    revision: u64,
    scope: &Arc<AtomicU64>,
    feed: &mut Option<Feed>,
) -> Result<Option<String>> {
    let path = dir.join(FILE);
    if !prefs.publish_to_desktop {
        if path.try_exists().map_err(service("Desktop calendar"))? {
            // File resources stay subscribed across disabling and re-enabling.
            let empty = subscription_calendar(&Default::default(), Utc::now());
            if fs::read(&path).map_err(service("Desktop calendar"))? != empty.as_bytes() {
                write_private(&path, empty.as_bytes()).map_err(service("Desktop calendar"))?;
            }
        }
        // Existing subscribers need one empty calendar to remove their cached events.
        // On a device that has never opted in there is no endpoint and no listener.
        if feed.is_none() && dir.join("subscription.json").is_file() {
            *feed =
                Some(Feed::start(dir, scope.clone()).map_err(service("Calendar subscription"))?);
        }
        if let Some(feed) = feed {
            feed.published.store(revision, Ordering::Release);
        }
        return Ok(None);
    }
    let month = Local::now()
        .date_naive()
        .with_day(1)
        .ok_or_else(|| service("Desktop calendar")("Invalid date"))?;
    let range = DateRange {
        start: month - Months::new(1),
        end: month + Months::new(12),
    };
    let snapshot = engine.desktop_calendar(range, prefs)?;
    if scope.load(Ordering::Acquire) != revision {
        return Ok(None);
    }
    // Preserve the timestamp and avoid waking native file watchers on unchanged refreshes.
    let stamp = fs::metadata(&path)
        .and_then(|m| m.modified())
        .map(Into::into)
        .unwrap_or_else(|_| Utc::now());
    let previous = fs::read(&path).ok();
    let calendar = subscription_calendar(&snapshot.value, stamp);
    if previous.as_deref() != Some(calendar.as_bytes()) {
        let calendar = subscription_calendar(&snapshot.value, Utc::now());
        write_private(&path, calendar.as_bytes()).map_err(service("Desktop calendar"))?;
    }
    if feed.is_none() {
        *feed = Some(Feed::start(dir, scope.clone()).map_err(service("Calendar subscription"))?);
    }
    if let Some(feed) = feed {
        feed.published.store(revision, Ordering::Release);
    }
    Ok(snapshot.warning)
}

impl State {
    pub(crate) fn sync_native_calendar(&mut self, changed_scope: bool) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let mirror = &mut self.calendar.native;
        if changed_scope {
            mirror.scope.fetch_add(1, Ordering::AcqRel);
            mirror.address = None;
            mirror.warning = None;
        }
        if let Some(wake) = &mirror.wake {
            let _ = wake.try_send(());
            return;
        }
        let (wake, queue) = mpsc::sync_channel(1);
        let scope = mirror.scope.clone();
        mirror.wake = Some(wake);
        std::thread::spawn(move || {
            let mut feed = None;
            loop {
                let revision = scope.load(Ordering::Acquire);
                let mut enabled = true;
                let result = Engine::open().and_then(|mut engine| {
                    let prefs = engine.calendar_preferences()?;
                    enabled = prefs.publish_to_desktop;
                    publish(
                        &mut engine,
                        &prefs,
                        &directory().map_err(service("Desktop calendar"))?,
                        revision,
                        &scope,
                        &mut feed,
                    )
                });
                let address = feed.as_ref().filter(|_| enabled).map(|f| f.address.clone());
                let warning = result.unwrap_or_else(|err| Some(err.to_string()));
                handle.update(move |s, _| {
                    let mirror = &mut s.calendar.native;
                    if mirror.scope.load(Ordering::Acquire) == revision {
                        mirror.warning = warning;
                        mirror.address = address;
                        if mirror.address.is_some()
                            && std::mem::take(&mut mirror.connect_when_ready)
                        {
                            s.connect_desktop_calendar();
                        }
                    }
                });
                if enabled {
                    if queue.recv_timeout(INTERVAL) == Err(RecvTimeoutError::Disconnected) {
                        break;
                    }
                } else if queue.recv().is_err() {
                    break;
                }
            }
        });
    }

    pub(super) fn mirror_calendar_edit(&mut self) {
        if self.calendar.preferences.publish_to_desktop {
            self.sync_native_calendar(false);
        }
    }

    pub(super) fn connect_desktop_calendar(&mut self) {
        let (Some(handle), Some(address)) =
            (self.handle.clone(), self.calendar.native.address.clone())
        else {
            return;
        };
        if self.calendar.native.registering {
            return;
        }
        self.calendar.native.registering = true;
        std::thread::spawn(move || {
            let result = directory().and_then(|dir| register::connect(&dir, &address));
            handle.update(move |s, _| {
                s.calendar.native.registering = false;
                s.notice = result.map_or_else(|e| e.to_string(), |label| label.get().to_owned());
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::calendar::{Appointment, When};
    use mail_engine::{CalendarPreferences, LocalAppointment};
    use reqwest::blocking::Client;
    use std::collections::BTreeSet;

    #[test]
    fn native_calendar_reader_sees_edits_deletes_scope_changes_and_a_stable_subscription() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("store");
        let dir = temp.path().join("publication");
        let mut engine = Engine::open_at(&data).unwrap();
        let scope = Arc::new(AtomicU64::default());
        let mut feed = None;
        let refresh = |engine: &mut Engine, feed: &mut Option<Feed>| {
            publish(
                engine,
                &engine.calendar_preferences().unwrap(),
                &dir,
                scope.load(Ordering::Acquire),
                &scope,
                feed,
            )
            .unwrap();
        };
        refresh(&mut engine, &mut feed);
        assert!(feed.is_none() && !dir.exists());
        let mut prefs = CalendarPreferences {
            publish_to_desktop: true,
            ..Default::default()
        };
        engine.set_calendar_preferences(&prefs).unwrap();
        let today = Local::now().date_naive();
        let mut record = LocalAppointment::from(Appointment {
            calendar_id: None,
            id: mail_core::Uuid::new_v4().to_string(),
            title: "Native sync test".into(),
            location: "Desk".into(),
            scheduling: Default::default(),
            meeting: None,
            when: When::AllDay {
                start: today,
                end: today.succ_opt().unwrap(),
            },
        });
        engine.save_local_appointment(&record).unwrap();
        refresh(&mut engine, &mut feed);
        let address = feed.as_ref().unwrap().address.clone();
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let read = |stage: &str| {
            client
                .get(&address)
                .send()
                .unwrap_or_else(|e| panic!("{stage}: {e:?}"))
                .error_for_status()
                .unwrap()
                .text()
                .unwrap()
        };
        assert!(read("initial").contains("SUMMARY:Native sync test"));
        let head = client.head(&address).send().unwrap();
        assert_eq!(head.status(), 200);
        assert!(head.bytes().unwrap().is_empty());
        assert_eq!(
            client
                .get(address.replace("better-mail.ics", "other"))
                .send()
                .unwrap()
                .status(),
            404
        );
        assert_eq!(
            client
                .get(&address)
                .header("host", "somewhere.invalid")
                .send()
                .unwrap()
                .status(),
            404
        );
        assert_eq!(client.post(&address).send().unwrap().status(), 405);
        record.event.title = "Renamed event".into();
        engine.save_local_appointment(&record).unwrap();
        refresh(&mut engine, &mut feed);
        assert!(read("renamed").contains("SUMMARY:Renamed event"));
        prefs.hidden_sources = BTreeSet::from([None]);
        engine.set_calendar_preferences(&prefs).unwrap();
        scope.fetch_add(1, Ordering::AcqRel);
        assert_eq!(client.get(&address).send().unwrap().status(), 503);
        refresh(&mut engine, &mut feed);
        assert!(!read("hidden").contains("VEVENT"));
        prefs.hidden_sources.clear();
        engine.set_calendar_preferences(&prefs).unwrap();
        refresh(&mut engine, &mut feed);
        assert!(read("visible").contains("SUMMARY:Renamed event"));
        engine.remove_appointment(&record.event.id).unwrap();
        refresh(&mut engine, &mut feed);
        assert!(!read("deleted").contains("VEVENT"));
        engine.save_local_appointment(&record).unwrap();
        refresh(&mut engine, &mut feed);
        assert!(read("before disabling").contains("VEVENT"));
        prefs.publish_to_desktop = false;
        engine.set_calendar_preferences(&prefs).unwrap();
        refresh(&mut engine, &mut feed);
        assert!(!read("disabled").contains("VEVENT"));
        drop(feed.take());
        assert!(
            !fs::read_to_string(dir.join(FILE))
                .unwrap()
                .contains("VEVENT")
        );
        drop(engine);
        let mut engine = Engine::open_at(&data).unwrap();
        prefs.publish_to_desktop = true;
        engine.set_calendar_preferences(&prefs).unwrap();
        refresh(&mut engine, &mut feed);
        assert_eq!(feed.as_ref().unwrap().address, address);
        assert!(read("restarted").contains("BEGIN:VCALENDAR"));
    }
}
