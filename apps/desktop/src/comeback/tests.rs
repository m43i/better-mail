use super::*;
use crate::i18n::Label;

fn at(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").expect("a time")
}

fn offered(now: &str) -> Vec<(&'static str, String)> {
    presets(at(now))
        .into_iter()
        .map(|(name, time)| {
            let name = match name {
                Label::LaterToday => "later",
                Label::Tomorrow => "tomorrow",
                Label::ThisWeekend => "weekend",
                Label::NextWeek => "week",
                _ => "other",
            };
            (name, time.format("%Y-%m-%d %H:%M").to_string())
        })
        .collect()
}

fn names(now: &str) -> Vec<&'static str> {
    offered(now).into_iter().map(|(name, _)| name).collect()
}

#[test]
fn a_weekday_morning_offers_every_time() {
    // A Tuesday.
    assert_eq!(
        offered("2026-12-08 09:20"),
        [
            ("later", "2026-12-08 13:00".to_owned()),
            ("tomorrow", "2026-12-09 08:00".to_owned()),
            ("weekend", "2026-12-12 09:00".to_owned()),
            ("week", "2026-12-14 08:00".to_owned()),
        ]
    );
}

#[test]
fn an_evening_does_not_offer_a_time_late_at_night() {
    assert!(names("2026-12-08 18:00").contains(&"later"));
    for late in ["2026-12-08 18:01", "2026-12-08 21:30", "2026-12-08 23:59"] {
        assert!(!names(late).contains(&"later"), "{late}");
    }
}

#[test]
fn days_that_tomorrow_already_names_are_not_offered_twice() {
    assert_eq!(names("2026-12-11 22:00"), ["tomorrow", "week"], "Friday");
    assert_eq!(names("2026-12-12 22:00"), ["tomorrow", "week"], "Saturday");
    assert_eq!(names("2026-12-13 22:00"), ["tomorrow"], "Sunday");
}

#[test]
fn every_offered_time_is_still_to_come() {
    for hour in 0..24 {
        let now = at(&format!("2026-12-09 {hour:02}:30"));
        assert!(presets(now).into_iter().all(|(_, time)| time > now));
    }
}

#[test]
fn a_typed_time_counts_only_while_it_is_to_come() {
    let typed = |date: String, time: &str| CustomTime {
        date: TextEdit::new(date),
        time: TextEdit::new(time),
        picker: None,
    };
    let tomorrow = (Local::now().date_naive() + Days::new(1)).to_string();
    assert!(typed(tomorrow.clone(), "07:30").moment().is_some());
    assert!(typed(tomorrow, "7 am").moment().is_none());
    assert!(typed("2020-01-01".into(), "08:00").moment().is_none());
}
