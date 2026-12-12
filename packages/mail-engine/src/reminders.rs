//! Device-local lists and scheduled alerts. Edits are applied to the latest saved book,
//! including when the same reminder is completed from the calendar.
use crate::{Engine, Frequency, tags::TagColor};
use chrono::{DateTime, Days, Local, Months, NaiveDate, NaiveTime, TimeZone, Utc};
use mail_core::{
    MailError, Result, Uuid,
    calendar::{DateRange, When},
    service,
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS reminder_book(id INTEGER PRIMARY KEY CHECK(id=1), data BLOB NOT NULL);
    CREATE TABLE IF NOT EXISTS delivered_alerts(target TEXT, due INTEGER, PRIMARY KEY(target,due));";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderBook {
    pub lists: Vec<ReminderList>,
    pub items: Vec<Reminder>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderList {
    pub id: Uuid,
    pub name: String,
    pub color: TagColor,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: Uuid,
    /// None is the built-in list, whose name follows the interface language.
    pub list: Option<Uuid>,
    pub title: String,
    pub notes: String,
    #[serde(default)]
    pub message: Option<Box<crate::threads::MessageLink>>,
    pub date: Option<NaiveDate>,
    pub time: Option<NaiveTime>,
    #[serde(default)]
    pub snoozed_until: Option<DateTime<Utc>>,
    pub repeat: Option<Frequency>,
    pub flagged: bool,
    pub priority: u8,
    pub completed: Option<DateTime<Utc>>,
    pub subtasks: Vec<Subtask>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subtask {
    pub id: Uuid,
    pub title: String,
    pub done: bool,
}

pub enum Edit {
    Save(Reminder),
    Delete(Uuid),
    Toggle(Uuid),
    Flag(Uuid),
    Check(Uuid, Uuid),
    Alert(Uuid, i64, AlertAction),
    SaveList(ReminderList),
    RemoveList(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertAction {
    Complete,
    Snooze,
}

impl ReminderBook {
    pub fn list(&self, id: Option<Uuid>) -> Option<&ReminderList> {
        self.lists.iter().find(|l| Some(l.id) == id)
    }

    pub fn change(&mut self, edit: Edit) -> Result<()> {
        let invalid = || MailError::Invalid("Invalid reminder or list.".into());
        match edit {
            Edit::Save(mut item) => {
                item.title = item.title.trim().into();
                if item.id.is_nil()
                    || item.title.is_empty()
                    || item.priority > 3
                    || (item.date.is_none() && (item.time.is_some() || item.repeat.is_some()))
                    || (item.list.is_some() && self.list(item.list).is_none())
                {
                    return Err(invalid());
                }
                if let Some(old) = self.items.iter_mut().find(|r| r.id == item.id) {
                    // The editor can stay open while a notification action is applied.
                    item.completed = old.completed;
                    if old.completed.is_some() {
                        item.repeat = None;
                    }
                    item.snoozed_until = if (old.date, old.time) == (item.date, item.time) {
                        old.snoozed_until
                    } else {
                        None
                    };
                    *old = item;
                } else {
                    self.items.push(item);
                }
            }
            Edit::SaveList(mut list) => {
                list.name = list.name.trim().into();
                if list.name.is_empty() || list.id.is_nil() {
                    return Err(invalid());
                }
                if let Some(old) = self.lists.iter_mut().find(|l| l.id == list.id) {
                    *old = list;
                } else {
                    self.lists.push(list);
                }
            }
            Edit::RemoveList(id) => {
                self.lists.retain(|l| l.id != id);
                for item in &mut self.items {
                    if item.list == Some(id) {
                        item.list = None;
                    }
                }
            }
            Edit::Delete(id) => self.items.retain(|r| r.id != id),
            Edit::Alert(id, trigger, action) => {
                // A notification may still be visible after editing or completing the task.
                let Some(item) = self.items.iter_mut().find(|r| {
                    r.id == id
                        && r.completed.is_none()
                        && r.trigger().is_some_and(|t| t.timestamp() == trigger)
                }) else {
                    return Ok(());
                };
                match action {
                    AlertAction::Complete => return self.change(Edit::Toggle(id)),
                    AlertAction::Snooze => {
                        item.snoozed_until = Some(Utc::now() + chrono::Duration::minutes(10))
                    }
                }
            }
            Edit::Toggle(id) => {
                let item = self
                    .items
                    .iter_mut()
                    .find(|r| r.id == id)
                    .ok_or_else(invalid)?;
                item.snoozed_until = None;
                if item.completed.take().is_none() {
                    let next = item.next();
                    item.completed = Some(Utc::now());
                    // Reopening a completed occurrence must not spawn a duplicate series.
                    item.repeat = None;
                    if let Some(next) = next {
                        self.items.push(next);
                    }
                }
            }
            Edit::Flag(id) => {
                let item = self
                    .items
                    .iter_mut()
                    .find(|r| r.id == id)
                    .ok_or_else(invalid)?;
                item.flagged = !item.flagged;
            }
            Edit::Check(id, sub) => {
                let task = self
                    .items
                    .iter_mut()
                    .find(|r| r.id == id)
                    .and_then(|r| r.subtasks.iter_mut().find(|t| t.id == sub))
                    .ok_or_else(invalid)?;
                task.done = !task.done;
            }
        }
        Ok(())
    }
}

impl Reminder {
    fn trigger(&self) -> Option<DateTime<Utc>> {
        self.snoozed_until
            .or_else(|| local_time(self.date?, self.time))
    }

    fn next(&self) -> Option<Self> {
        let date = self.date?;
        let next = match self.repeat? {
            Frequency::Daily => date.succ_opt(),
            Frequency::Weekly => date.checked_add_days(Days::new(7)),
            Frequency::Monthly => date.checked_add_months(Months::new(1)),
        }?;
        let mut item = self.clone();
        item.date = Some(next);
        item.id = Uuid::new_v4();
        for t in &mut item.subtasks {
            t.done = false;
        }
        Some(item)
    }
}

pub struct DueAlert {
    pub title: String,
    pub day: NaiveDate,
    pub reminder: Option<Uuid>,
    pub trigger: DateTime<Utc>,
    target: String,
}

fn local_time(day: NaiveDate, time: Option<NaiveTime>) -> Option<DateTime<Utc>> {
    let wall = day.and_time(time.or_else(|| NaiveTime::from_hms_opt(9, 0, 0))?);
    // A spring-forward gap rings at the next representable minute.
    (0..=120)
        .find_map(|m| {
            Local
                .from_local_datetime(&wall.checked_add_signed(chrono::Duration::minutes(m))?)
                .earliest()
        })
        .map(|t| t.to_utc())
}

impl Engine {
    pub fn reminders(&self) -> Result<ReminderBook> {
        self.db
            .query_row("SELECT data FROM reminder_book WHERE id=1", [], |r| {
                r.get::<_, Vec<u8>>(0)
            })
            .optional()
            .map_err(service("Reminders"))?
            .map(|data| serde_json::from_slice(&data).map_err(service("Reminders")))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub fn edit_reminders(&self, edit: Edit) -> Result<ReminderBook> {
        let tx = rusqlite::Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)
            .map_err(service("Reminders"))?;
        let mut book = self.reminders()?;
        book.change(edit)?;
        tx.execute(
            "INSERT OR REPLACE INTO reminder_book VALUES(1,?)",
            [serde_json::to_vec(&book).map_err(service("Reminders"))?],
        )
        .map_err(service("Reminders"))?;
        tx.commit().map_err(service("Reminders"))?;
        Ok(book)
    }

    /// Allow the next check to retry a notification the system refused to queue.
    pub fn release_alert(&self, alert: &DueAlert) -> Result<()> {
        self.db
            .execute(
                "DELETE FROM delivered_alerts WHERE target=? AND due=?",
                params![alert.target, alert.trigger.timestamp()],
            )
            .map_err(service("Alerts"))?;
        Ok(())
    }

    /// The one-day catch-up window includes sleep and restarts. The unique claim also
    /// prevents a second window or a repeated wall-clock hour from posting twice.
    pub fn due_alerts(&self, now: DateTime<Utc>) -> Result<Vec<DueAlert>> {
        let since = now - chrono::Duration::days(1);
        let today = now.with_timezone(&Local).date_naive();
        let range = DateRange {
            start: since.with_timezone(&Local).date_naive(),
            end: today + Days::new(3),
        };
        let mut candidates = Vec::new();
        for r in self.reminders()?.items {
            if let Some(day) = r.date
                && r.completed.is_none()
                && let Some(due) = r.trigger()
            {
                candidates.push(DueAlert {
                    target: r.id.to_string(),
                    trigger: due,
                    title: r.title,
                    day,
                    reminder: Some(r.id),
                });
            }
        }
        let mut appointment = |source: Option<Uuid>, event: mail_core::calendar::Appointment| {
            let Some(minutes) = event.scheduling.alert else {
                return;
            };
            let day = event.when.days().0;
            let start = match event.when {
                When::Timed { start, .. } => start,
                When::AllDay { .. } => {
                    let Some(start) = local_time(day, None) else {
                        return;
                    };
                    start
                }
            };
            let Some(due) = start.checked_sub_signed(chrono::Duration::minutes(minutes.into()))
            else {
                return;
            };
            let target = match source {
                Some(id) => format!("calendar/{id}/{}", event.id),
                None => format!("event/{}", event.id),
            };
            candidates.push(DueAlert {
                target,
                trigger: due,
                title: event.title,
                day,
                reminder: None,
            });
        };
        for event in self.local_appointments(range)? {
            appointment(None, event);
        }
        // Checking an alarm must work offline and never wait for a provider. Only use
        // explicit alerts from the latest saved ranges, skipping declined invitations.
        if let (Ok(accounts), Ok(prefs)) = (self.accounts(), self.calendar_preferences()) {
            for account in accounts {
                if prefs.hidden_sources.contains(&Some(account.id)) {
                    continue;
                }
                let Ok(events) = self.saved_appointments_in(&account, range) else {
                    continue;
                };
                for event in events {
                    if prefs.collection_visible(account.id, event.calendar_id.as_deref())
                        && !event.scheduling.guests.iter().any(|g| {
                            g.reply == Some(mail_core::invitations::Rsvp::Decline)
                                && g.email.eq_ignore_ascii_case(&account.email)
                        })
                    {
                        appointment(Some(account.id), event);
                    }
                }
            }
        }
        let mut alerts = Vec::new();
        self.db
            .execute(
                "DELETE FROM delivered_alerts WHERE due<?",
                [since.timestamp()],
            )
            .map_err(service("Alerts"))?;
        for alert in candidates {
            let due = alert.trigger;
            if due > since
                && due <= now
                && self
                    .db
                    .execute(
                        "INSERT OR IGNORE INTO delivered_alerts VALUES(?,?)",
                        params![alert.target, due.timestamp()],
                    )
                    .map_err(service("Alerts"))?
                    == 1
            {
                alerts.push(alert);
            }
        }
        Ok(alerts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use mail_core::calendar::{Appointment, Scheduling};
    fn reminder() -> Reminder {
        Reminder {
            id: Uuid::new_v4(),
            title: "Pick up prints".into(),
            date: Some("2026-03-05".parse().unwrap()),
            ..Default::default()
        }
    }

    #[test]
    fn upgrading_an_existing_store_should_keep_reminders_when_their_list_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        db.db
            .execute_batch(
                "DROP TABLE reminder_book; DROP TABLE delivered_alerts; PRAGMA user_version=7;",
            )
            .unwrap();
        drop(db);
        let db = Engine::open_at(dir.path()).unwrap();
        let id = Uuid::new_v4();
        db.edit_reminders(Edit::SaveList(ReminderList {
            id,
            name: "Work".into(),
            color: TagColor::Purple,
        }))
        .unwrap();
        let item = Reminder {
            list: Some(id),
            ..reminder()
        };
        db.edit_reminders(Edit::Save(item.clone())).unwrap();
        db.edit_reminders(Edit::RemoveList(id)).unwrap();
        drop(db);
        let book = Engine::open_at(dir.path()).unwrap().reminders().unwrap();
        assert_eq!(book.items, [Reminder { list: None, ..item }]);
        assert!(book.lists.is_empty());
    }
    #[test]
    fn completing_a_repeat_should_preserve_history_and_reset_the_next_checklist() {
        let mut book = ReminderBook::default();
        let item = Reminder {
            repeat: Some(Frequency::Weekly),
            subtasks: vec![Subtask {
                id: Uuid::new_v4(),
                title: "Call".into(),
                done: true,
            }],
            ..reminder()
        };
        let id = item.id;
        book.change(Edit::Save(item)).unwrap();
        book.change(Edit::Toggle(id)).unwrap();
        assert_eq!(book.items.len(), 2);
        assert!(book.items[0].completed.is_some());
        assert_eq!(book.items[1].date, Some("2026-03-12".parse().unwrap()));
        assert!(!book.items[1].subtasks[0].done);
        book.change(Edit::Toggle(id)).unwrap();
        book.change(Edit::Toggle(id)).unwrap();
        assert_eq!(book.items.len(), 2);
    }
    #[test]
    fn only_a_failed_post_should_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        let item = reminder();
        let now = item.trigger().unwrap();
        db.edit_reminders(Edit::Save(item)).unwrap();
        db.edit_reminders(Edit::Save(reminder())).unwrap();
        let alerts = db.due_alerts(now).unwrap();
        assert_eq!(alerts.len(), 2);
        db.release_alert(&alerts[1]).unwrap();
        let retry = db.due_alerts(now).unwrap();
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0].reminder, alerts[1].reminder);
    }

    #[test]
    fn alerts_should_fire_once_across_restarts_and_skip_completed_reminders() {
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        let item = reminder();
        let now = local_time(item.date.unwrap(), None).unwrap();
        let id = item.id;
        db.edit_reminders(Edit::Save(item)).unwrap();
        db.edit_reminders(Edit::Save(Reminder {
            completed: Some(now),
            ..reminder()
        }))
        .unwrap();
        assert!(
            db.due_alerts(now - Duration::seconds(1))
                .unwrap()
                .is_empty()
        );
        let alerts = db.due_alerts(now).unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].reminder, Some(id));
        drop(db);
        assert!(
            Engine::open_at(dir.path())
                .unwrap()
                .due_alerts(now + Duration::minutes(1))
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn a_snooze_should_keep_the_due_date_and_ignore_actions_from_the_previous_alert() {
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        let item = reminder();
        let now = item.trigger().unwrap();
        db.edit_reminders(Edit::Save(item.clone())).unwrap();
        let id = item.id;
        let trigger = db.due_alerts(now).unwrap()[0].trigger.timestamp();
        let book = db
            .edit_reminders(Edit::Alert(id, trigger, AlertAction::Snooze))
            .unwrap();
        assert_eq!(book.items[0].date, item.date);
        let next = book.items[0].snoozed_until.unwrap();
        let book = db
            .edit_reminders(Edit::Alert(id, trigger, AlertAction::Complete))
            .unwrap();
        assert!(book.items[0].completed.is_none());
        assert!(
            db.due_alerts(next - Duration::seconds(1))
                .unwrap()
                .is_empty()
        );
        let trigger = db.due_alerts(next).unwrap()[0].trigger.timestamp();
        for _ in 0..2 {
            let book = db
                .edit_reminders(Edit::Alert(id, trigger, AlertAction::Complete))
                .unwrap();
            assert!(book.items[0].completed.is_some());
        }
    }

    #[test]
    fn saved_calendar_alerts_should_work_offline_and_skip_declined_meetings() {
        use mail_core::{Account, Provider, calendar::Guest};
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        let account = Account::new("person@example.org", Provider::Gmail).unwrap();
        let id = account.id.to_string();
        db.db
            .execute(
                "INSERT INTO accounts VALUES(?,?,?)",
                params![id, account.email, serde_json::to_string(&account).unwrap()],
            )
            .unwrap();
        let start = reminder().trigger().unwrap();
        let event = Appointment {
            id: "standup".into(),
            calendar_id: None,
            title: "Standup".into(),
            location: String::new(),
            meeting: None,
            when: When::Timed {
                start,
                end: start + Duration::hours(1),
            },
            scheduling: Scheduling {
                alert: Some(10),
                ..Default::default()
            },
        };
        let mut declined = Appointment {
            id: "review".into(),
            ..event.clone()
        };
        declined.scheduling.guests.push(Guest::new(
            account.email.clone(),
            String::new(),
            "declined",
        ));
        db.db.execute("INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'calendar','','2026-03-01/2026-04-01',?)",
            params![id,serde_json::to_vec(&[event,declined]).unwrap()]).unwrap();
        let alerts = db.due_alerts(start - Duration::minutes(10)).unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Standup");
        assert!(db.due_alerts(start).unwrap().is_empty());
    }

    #[test]
    fn an_appointment_alert_can_fall_on_the_previous_day() {
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        let start = local_time(
            reminder().date.unwrap(),
            Some(NaiveTime::from_hms_opt(0, 5, 0).unwrap()),
        )
        .unwrap();
        db.save_appointment(&Appointment {
            id: Uuid::new_v4().to_string(),
            calendar_id: None,
            title: "Midnight".into(),
            meeting: None,
            location: String::new(),
            when: When::Timed {
                start,
                end: start + Duration::hours(1),
            },
            scheduling: Scheduling {
                alert: Some(15),
                ..Default::default()
            },
        })
        .unwrap();
        assert!(
            db.due_alerts(start - Duration::minutes(16))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            db.due_alerts(start - Duration::minutes(15)).unwrap()[0].title,
            "Midnight"
        );
    }
}
