use crate::{Credentials, Engine, Snapshot};
use mail_core::{MailError, Provider, Result, Uuid, calendar::*, service};
use mail_oauth::Cloud;
use rusqlite::{OptionalExtension, TransactionBehavior, params};

pub fn writable_calendar(provider: &Provider) -> bool {
    match provider {
        Provider::Gmail | Provider::Exchange => true,
        Provider::Imap { incoming, .. } => {
            mail_caldav::Service::from_imap(&incoming.host).is_some()
        }
        Provider::ExchangeServer { .. } => false,
    }
}

fn validated(event: &Appointment) -> Result<()> {
    if event.title.trim().is_empty() || !event.when.valid() {
        return Err(MailError::Invalid(
            "Enter a title and a valid time range.".into(),
        ));
    }
    Ok(())
}

impl Engine {
    fn calendar_writer(&mut self, account: Uuid) -> Result<Box<dyn CalendarWriter>> {
        let account = self.account(account)?;
        if let Provider::Imap {
            incoming, username, ..
        } = &account.provider
        {
            let Credentials::Passwords {
                incoming: password, ..
            } = self.credentials(&account)?
            else {
                return Err(crate::mismatch());
            };
            return Ok(Box::new(super::caldav(
                &incoming.host,
                account.email.clone(),
                username.clone(),
                password,
            )?));
        }
        let cloud = match &account.provider {
            Provider::Gmail => Cloud::Google,
            Provider::Exchange => Cloud::Microsoft,
            _ => return Err(MailError::Invalid("This calendar is read-only.".into())),
        };
        let Credentials::OAuth { tokens, .. } = self.credentials(&account)? else {
            return Err(crate::mismatch());
        };
        if !tokens.can_edit_calendar(cloud) {
            return Err(MailError::CalendarConsent(account.email));
        }
        match cloud {
            Cloud::Google => Ok(Box::new(mail_gmail::GoogleCalendar::new(tokens.access)?)),
            Cloud::Microsoft => Ok(Box::new(mail_exchange::Exchange::new(tokens.access)?)),
        }
    }

    /// The request UUID identifies a single creation attempt across network retries.
    pub fn create_cloud_appointment(
        &mut self,
        account: Uuid,
        request: Uuid,
        event: &Appointment,
    ) -> Result<Snapshot<Appointment>> {
        validated(event)?;
        let writer = self.calendar_writer(account)?;
        let id = writer.create(request, event)?;
        let saved = Appointment {
            calendar_id: event
                .calendar_id
                .clone()
                .or_else(|| writer.created_collection(&id)),
            id,
            ..event.clone()
        };
        let warning = self
            .cache_calendar_edit(account, &saved.id, Some(&saved))
            .err()
            .map(|e| e.to_string());
        Ok(Snapshot {
            value: saved,
            warning,
        })
    }

    pub fn update_cloud_appointment(
        &mut self,
        account: Uuid,
        original: &Appointment,
        edited: &Appointment,
    ) -> Result<Snapshot<Appointment>> {
        validated(edited)?;
        if original.id.is_empty() || original.id != edited.id {
            return Err(MailError::StaleMailbox);
        }
        self.calendar_writer(account)?.update(original, edited)?;
        let edited = Appointment {
            calendar_id: original.calendar_id.clone(),
            ..edited.clone()
        };
        let warning = self
            .cache_calendar_edit(account, &original.id, Some(&edited))
            .err()
            .map(|e| e.to_string());
        Ok(Snapshot {
            value: edited,
            warning,
        })
    }

    pub fn delete_cloud_appointment(&mut self, account: Uuid, id: &str) -> Result<Snapshot<()>> {
        self.calendar_writer(account)?.delete(id)?;
        let warning = self
            .cache_calendar_edit(account, id, None)
            .and_then(|()| crate::tags::forget_appointment(&self.db, Some(account), id))
            .err()
            .map(|e| e.to_string());
        Ok(Snapshot { value: (), warning })
    }

    pub(super) fn calendar_version(&self, account: Uuid) -> Result<String> {
        self.db
            .query_row(
                "SELECT version FROM calendar_versions WHERE account=?",
                [account.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map(|v| v.unwrap_or_default())
            .map_err(service("Calendar cache"))
    }

    // Version the cached ranges to isolate a slower in-flight list request from a later edit.
    // Carry forward all previously fetched ranges so offline week/month views remain usable.
    fn cache_calendar_edit(
        &mut self,
        account: Uuid,
        id: &str,
        updated: Option<&Appointment>,
    ) -> Result<()> {
        fn cache(err: rusqlite::Error) -> MailError {
            service("Calendar cache")(err)
        }
        let account = account.to_string();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(cache)?;
        let old: String = tx
            .query_row(
                "SELECT version FROM calendar_versions WHERE account=?",
                [&account],
                |r| r.get(0),
            )
            .optional()
            .map_err(cache)?
            .unwrap_or_default();
        let revision = Uuid::new_v4().to_string();
        tx.execute(
            "DELETE FROM cache WHERE account=? AND kind='calendar' AND folder!=?",
            params![account, old],
        )
        .map_err(cache)?;
        let mut stmt = tx.prepare(
            "SELECT rowid,resource,data FROM cache WHERE account=? AND kind='calendar' AND folder=?"
        ).map_err(cache)?;
        let records = stmt
            .query_map(params![account, old], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(cache)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(cache)?;
        drop(stmt);
        for (rowid, resource, data) in records {
            let range = resource.split_once('/').and_then(|(a, b)| {
                Some(DateRange {
                    start: a.parse().ok()?,
                    end: b.parse().ok()?,
                })
            });
            let (Some(range), Ok(mut agenda)) =
                (range, serde_json::from_slice::<CalendarAgenda>(&data))
            else {
                tx.execute("DELETE FROM cache WHERE rowid=?", [rowid])
                    .map_err(cache)?;
                continue;
            };
            agenda.events.retain(|e| e.id != id);
            if let Some(event) = updated.filter(|e| range.contains(e)) {
                agenda.events.push(event.clone());
            }
            tx.execute(
                "UPDATE cache SET folder=?,data=? WHERE rowid=?",
                params![
                    revision,
                    serde_json::to_vec(&agenda).map_err(service("Calendar cache"))?,
                    rowid
                ],
            )
            .map_err(cache)?;
        }

        tx.execute("INSERT INTO calendar_versions(account,version) VALUES(?,?) ON CONFLICT(account) DO UPDATE SET version=excluded.version",params![account,revision]).map_err(cache)?;
        tx.commit().map_err(cache)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_and_delete_update_only_target_calendar_across_cached_ranges_and_late_reads() {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Engine::open_at(dir.path()).unwrap();
        let target = Uuid::new_v4();
        let other = Uuid::new_v4();
        let keys = ["2026-03-01/2026-04-01", "2026-04-01/2026-05-01"];
        let event = Appointment {
            calendar_id: Some("family".into()),
            id: "same-id".into(),
            title: "Deadline".into(),
            location: "Desk".into(),
            scheduling: Default::default(),
            meeting: None,
            when: When::from_provider("2026-03-26", "2026-03-27", true).unwrap(),
        };
        let moved = Appointment {
            when: When::from_provider("2026-04-08", "2026-04-09", true).unwrap(),
            ..event.clone()
        };
        let old_page = serde_json::to_vec(&vec![event.clone()]).unwrap();
        for id in [target, other] {
            e.db.execute(
                "INSERT INTO accounts(id,email,profile) VALUES(?,?,'{}')",
                params![id.to_string(), format!("{id}@example.org")],
            )
            .unwrap();
            for (resource, data) in [(keys[0], old_page.clone()), (keys[1], b"[]".to_vec())] {
                e.db.execute("INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'calendar','',?,?)",params![id.to_string(),resource,data]).unwrap();
            }
        }
        let cached = |e: &Engine, account: Uuid, range: &str| -> Vec<Appointment> {
            let version = e.calendar_version(account).unwrap();
            let data: Vec<u8>=e.db.query_row("SELECT data FROM cache WHERE account=? AND kind='calendar' AND folder=? AND resource=?",params![account.to_string(),version,range],|r|r.get(0)).unwrap();
            serde_json::from_slice::<CalendarAgenda>(&data)
                .unwrap()
                .events
        };
        e.cache_calendar_edit(target, &event.id, Some(&moved))
            .unwrap();
        // Simulate a pre-edit fetch completing under the old cache generation.
        e.db.execute(
            "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'calendar','',?,?)",
            params![target.to_string(), keys[0], old_page],
        )
        .unwrap();
        assert!(cached(&e, target, keys[0]).is_empty());
        assert_eq!(cached(&e, target, keys[1]), vec![moved]);
        assert_eq!(cached(&e, other, keys[0]), vec![event.clone()]);
        e.cache_calendar_edit(target, &event.id, None).unwrap();
        assert!(cached(&e, target, keys[1]).is_empty());
        assert_eq!(cached(&e, other, keys[0]), vec![event]);
    }
}
