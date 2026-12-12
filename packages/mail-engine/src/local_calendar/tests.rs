use super::*;
use chrono::Utc;

fn day(value: &str) -> NaiveDate {
    value.parse().unwrap()
}
fn range(a: &str, b: &str) -> DateRange {
    DateRange {
        start: day(a),
        end: day(b),
    }
}
fn series(when: When, frequency: Frequency) -> LocalAppointment {
    LocalAppointment {
        event: Appointment {
            calendar_id: None,
            id: Uuid::new_v4().to_string(),
            title: "Proofs".into(),
            location: "Library".into(),
            scheduling: Default::default(),
            meeting: None,
            when,
        },
        notes: "Bring marked copies.".into(),
        recurrence: Some(Recurrence {
            frequency,
            until: None,
            timezone: chrono_tz::Europe::Berlin,
        }),
    }
}
fn all_day(a: &str, b: &str) -> When {
    When::AllDay {
        start: day(a),
        end: day(b),
    }
}
fn starts(record: &LocalAppointment, a: &str, b: &str) -> Vec<String> {
    let mut items = Vec::new();
    record.occurrences(range(a, b), &mut items);
    items
        .into_iter()
        .map(|e| match e.when {
            When::AllDay { start, .. } => start.to_string(),
            When::Timed { start, .. } => start.format("%F %R").to_string(),
        })
        .collect()
}

#[test]
fn monthly_series_skip_missing_month_days_and_include_the_last_start() {
    let mut record = series(all_day("2024-01-31", "2024-02-02"), Frequency::Monthly);
    record.recurrence.as_mut().unwrap().until = Some(day("2024-03-31"));
    assert_eq!(
        starts(&record, "2024-02-01", "2024-05-01"),
        ["2024-01-31", "2024-03-31"]
    );
    assert_eq!(starts(&record, "2024-04-01", "2024-04-02"), ["2024-03-31"]);
    assert!(starts(&record, "2024-04-02", "2024-04-03").is_empty());
}
#[test]
fn timed_series_follow_berlin_wall_time_skip_spring_gaps_and_choose_first_fall_offset() {
    let start = Utc.with_ymd_and_hms(2026, 3, 28, 1, 30, 0).unwrap();
    let record = series(
        When::Timed {
            start,
            end: start + Duration::minutes(30),
        },
        Frequency::Daily,
    );
    let mut spring = Vec::new();
    record.occurrences(range("2026-03-26", "2026-04-02"), &mut spring);
    let at = |date: &str| {
        spring
            .iter()
            .find(|e| e.id.ends_with(date))
            .map(|e| &e.when)
    };
    assert_eq!(
        at("/2026-03-28"),
        Some(&When::Timed {
            start,
            end: start + Duration::minutes(30)
        })
    );
    assert!(at("/2026-03-29").is_none());
    assert_eq!(
        at("/2026-03-30"),
        Some(&When::from_provider("2026-03-30T00:30:00Z", "2026-03-30T01:00:00Z", false).unwrap())
    );
    let mut items = Vec::new();
    record.occurrences(range("2026-10-24", "2026-10-28"), &mut items);
    let at = items
        .iter()
        .find(|e| e.id.ends_with("/2026-10-25"))
        .unwrap();
    assert_eq!(
        at.when,
        When::from_provider("2026-10-25T00:30:00Z", "2026-10-25T01:00:00Z", false).unwrap()
    );
    assert!(items.iter().any(|e| e.when
        == When::from_provider("2026-10-26T01:30:00Z", "2026-10-26T02:00:00Z", false).unwrap()));
}
#[test]
fn local_master_edits_and_deletes_apply_to_every_instance_and_legacy_rows_still_load() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::open_at(dir.path()).unwrap();
    let mut record = series(all_day("2025-01-01", "2025-01-02"), Frequency::Weekly);
    e.db.execute(
        "INSERT INTO appointments(id,data) VALUES(?,?)",
        params![record.event.id, serde_json::to_vec(&record.event).unwrap()],
    )
    .unwrap();
    let window = range("2025-01-01", "2025-01-22");
    let legacy = e.local_agenda(window).unwrap();
    assert_eq!(legacy.events.len(), 1);
    assert!(legacy.records[&record.event.id].notes.is_empty());
    record.recurrence.as_mut().unwrap().until = Some(day("2025-01-15"));
    e.save_local_appointment(&record).unwrap();
    drop(e);
    let e = Engine::open_at(dir.path()).unwrap();
    let agenda = e.local_agenda(window).unwrap();
    assert_eq!(agenda.events.len(), 3);
    assert_eq!(agenda.records.len(), 1);
    let instance = &agenda.events[1];
    let id = LocalAppointment::master_id(&instance.id);
    assert_eq!(
        agenda.records[id].event.when,
        all_day("2025-01-01", "2025-01-02")
    );
    assert_eq!(agenda.records[id].notes, "Bring marked copies.");
    assert!(e.remove_appointment(&instance.id).is_err());
    record.event.title = "Updated proofs".into();
    e.save_appointment(&record.event).unwrap();
    assert!(
        e.local_appointments(window)
            .unwrap()
            .iter()
            .all(|e| e.title == "Updated proofs")
    );
    assert_eq!(
        e.local_agenda(window).unwrap().records[id].notes,
        record.notes
    );
    e.remove_appointment(id).unwrap();
    assert!(e.local_appointments(window).unwrap().is_empty());
}

#[test]
fn searching_saved_appointments_should_find_a_series_once_by_its_notes() {
    let dir = tempfile::tempdir().unwrap();
    let record = series(all_day("2032-05-01", "2032-05-02"), Frequency::Weekly);
    Engine::open_at(dir.path())
        .unwrap()
        .save_local_appointment(&record)
        .unwrap();
    let e = Engine::open_at(dir.path()).unwrap();
    let mut matches = Vec::new();
    e.search_saved_calendar(
        &crate::universal::Query::new("marked copies"),
        |_, source, event| matches.push((source, event)),
    )
    .unwrap();
    assert_eq!(matches, [(None, record.event)]);
}
