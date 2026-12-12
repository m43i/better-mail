use super::*;
use crate::calendar::Calendar;
use chrono::{Days, TimeZone};
use mail_engine::tags::{Tag, TagColor, TagTarget};

fn day(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn all_day(id: &str, start: &str, days: u64) -> (Option<Uuid>, Appointment) {
    (
        None,
        Appointment {
            calendar_id: None,
            id: id.into(),
            title: id.into(),
            location: String::new(),
            scheduling: Default::default(),
            meeting: None,
            when: When::AllDay {
                start: day(start),
                end: day(start) + Days::new(days),
            },
        },
    )
}

fn timed(id: &str, date: &str, (h, m): (u32, u32), minutes: i64) -> (Option<Uuid>, Appointment) {
    let start = Local
        .from_local_datetime(&day(date).and_hms_opt(h, m, 0).unwrap())
        .earliest()
        .unwrap()
        .to_utc();
    (
        None,
        Appointment {
            calendar_id: None,
            id: id.into(),
            title: id.into(),
            location: String::new(),
            scheduling: Default::default(),
            meeting: None,
            when: When::Timed {
                start,
                end: start + chrono::Duration::minutes(minutes),
            },
        },
    )
}

#[test]
fn all_day_bars_span_visible_columns_and_stack_only_when_they_overlap() {
    let c = Calendar {
        events: vec![
            all_day("retreat", "2026-12-07", 2),
            all_day("deadline", "2026-12-08", 1),
            all_day("market", "2026-12-12", 1),
            all_day("trip", "2026-12-03", 6),
        ],
        ..Default::default()
    };
    let tags = TagBook::default();
    let week: Vec<_> = (0..5).map(|n| day("2026-12-07") + Days::new(n)).collect();
    let bars = bars(&c, &tags, &week);
    let find = |id: &str| bars.iter().find(|b| b.event.id == id);
    // A trip that began last week is clipped to the first visible column.
    let trip = find("trip").unwrap();
    assert_eq!((trip.first, trip.last, trip.lane), (0, 1, 0));
    let retreat = find("retreat").unwrap();
    assert_eq!((retreat.first, retreat.last, retreat.lane), (0, 1, 1));
    let deadline = find("deadline").unwrap();
    assert_eq!((deadline.first, deadline.last, deadline.lane), (1, 1, 2));
    // Saturday is not among the visible weekdays.
    assert!(find("market").is_none());
}

#[test]
fn overlapping_appointments_share_lanes_within_their_group() {
    let c = Calendar {
        events: vec![
            timed("proofs", "2026-12-10", (14, 0), 90),
            timed("captions", "2026-12-10", (14, 30), 45),
            timed("late", "2026-12-10", (15, 15), 30),
            timed("stand-up", "2026-12-10", (9, 0), 45),
        ],
        ..Default::default()
    };
    let tags = TagBook::default();
    let slots = slots(&c, &tags, day("2026-12-10"));
    let lane = |id: &str| {
        let s = slots.iter().find(|s| s.event.id == id).unwrap();
        (s.start, s.end, s.lane, s.lanes)
    };
    assert_eq!(lane("stand-up"), (540, 585, 0, 1));
    assert_eq!(lane("proofs"), (840, 930, 0, 2));
    assert_eq!(lane("captions"), (870, 915, 1, 2));
    // Starts once captions ended, so it reuses the second lane of the same group.
    assert_eq!(lane("late"), (915, 945, 1, 2));
}

#[test]
fn appointments_hide_only_when_every_tag_is_hidden() {
    let mut c = Calendar::default();
    let mut tags = TagBook::default();
    let [work, home] = [1, 2].map(Uuid::from_u128);
    for (id, name) in [(work, "Work"), (home, "Home")] {
        tags.upsert(Tag {
            id,
            name: name.into(),
            color: TagColor::Blue,
        });
    }
    c.events = vec![
        timed("both", "2026-12-10", (9, 0), 30),
        timed("home", "2026-12-10", (10, 0), 30),
        timed("plain", "2026-12-10", (11, 0), 30),
    ];
    tags.set(&TagTarget::appointment(None, "both"), work, true);
    tags.set(&TagTarget::appointment(None, "both"), home, true);
    tags.set(&TagTarget::appointment(None, "home"), home, true);
    c.preferences.hidden_tags.insert(home);
    let shown: Vec<_> = c
        .day_events(day("2026-12-10"), &tags)
        .map(|(_, e)| e.id.as_str())
        .collect();
    assert_eq!(shown, ["both", "plain"]);
    c.preferences.hidden_sources.insert(None);
    assert_eq!(c.day_events(day("2026-12-10"), &tags).count(), 0);
}
