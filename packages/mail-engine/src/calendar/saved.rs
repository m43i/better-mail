//! Reuse previously fetched date ranges, including when switching between calendar views.
use super::*;
use mail_core::service;
use rusqlite::params;
use std::collections::BTreeMap;

impl Engine {
    pub(super) fn saved_calendar_range(
        &self,
        account: Uuid,
        revision: &str,
        range: DateRange,
    ) -> Result<Option<Vec<Appointment>>> {
        let sql =
            "SELECT resource,data FROM cache WHERE account=?1 AND kind='calendar' AND folder=?2
            AND substr(resource,1,instr(resource,'/')-1) < ?3
            AND substr(resource,instr(resource,'/')+1) > ?4 ORDER BY rowid DESC";
        let db = |error| service("Calendar cache")(error);
        let mut query = self.db.prepare_cached(sql).map_err(db)?;
        let mut rows = query
            .query(params![
                account.to_string(),
                revision,
                range.end.to_string(),
                range.start.to_string()
            ])
            .map_err(db)?;
        let mut covered: Vec<DateRange> = Vec::new();
        let mut missing = vec![range];
        let mut events = BTreeMap::new();
        while !missing.is_empty()
            && let Some(row) = rows.next().map_err(db)?
        {
            let resource: String = row.get(0).map_err(db)?;
            let Some((start, end)) = resource.split_once('/') else {
                continue;
            };
            let (Ok(start), Ok(end)) = (start.parse(), end.parse()) else {
                continue;
            };
            let page = DateRange { start, end };
            if !missing.iter().any(|r| r.start < end && r.end > start) {
                continue;
            }
            let bytes: Vec<u8> = row.get(1).map_err(db)?;
            let items: Vec<Appointment> =
                serde_json::from_slice(&bytes).map_err(service("Saved appointments"))?;
            for item in items {
                if range.contains(&item) && !covered.iter().any(|r| r.contains(&item)) {
                    events.entry(item.id.clone()).or_insert(item);
                }
            }
            // Even an empty newer page supersedes previously cached events on its dates.
            missing = missing
                .into_iter()
                .flat_map(|r| {
                    [
                        DateRange {
                            start: r.start,
                            end: r.end.min(start),
                        },
                        DateRange {
                            start: r.start.max(end),
                            end: r.end,
                        },
                    ]
                })
                .filter(|r| r.start < r.end)
                .collect();
            covered.push(page);
        }
        Ok((!covered.is_empty()).then(|| events.into_values().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_months_open_as_days_and_newer_empty_days_remove_stale_appointments() {
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        let account = Uuid::new_v4();
        db.db
            .execute(
                "INSERT INTO accounts VALUES(?, 'cal@example.org','{}')",
                [account.to_string()],
            )
            .unwrap();
        let event = Appointment {
            id: "1".into(),
            title: "Review".into(),
            location: String::new(),
            when: When::from_provider("2026-03-26", "2026-03-27", true).unwrap(),
        };
        let add = |resource, events: &[Appointment]| {
            db.db.execute("INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'calendar','',?,?)",
                params![account.to_string(),resource,serde_json::to_vec(events).unwrap()]).unwrap();
        };
        let day = DateRange {
            start: "2026-03-26".parse().unwrap(),
            end: "2026-03-27".parse().unwrap(),
        };
        let month = DateRange {
            start: "2026-03-01".parse().unwrap(),
            end: "2026-04-01".parse().unwrap(),
        };
        add("2026-03-01/2026-04-01", std::slice::from_ref(&event));
        assert_eq!(
            db.saved_calendar_range(account, "", day).unwrap(),
            Some(vec![event])
        );
        add("2026-03-26/2026-03-27", &[]);
        drop(db);
        let db = Engine::open_at(dir.path()).unwrap();
        assert_eq!(
            db.saved_calendar_range(account, "", month).unwrap(),
            Some(vec![])
        );
        assert_eq!(db.saved_calendar_range(account, "old", day).unwrap(), None);
    }
}
