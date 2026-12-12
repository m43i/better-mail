use super::*;
use crate::{
    calendar::{
        Period,
        timeline::{HOUR, TOP},
        views::event_key,
    },
    state::Screen,
};
use mail_engine::{CalendarZone, Frequency, Recurrence};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

/// A Wednesday with nothing else on it.
fn wednesday() -> NaiveDate {
    date("2026-12-09")
}

fn at(day: NaiveDate, h: i64, m: i64) -> DateTime<Utc> {
    local_instant(day, h * 60 + m).unwrap()
}

fn timed(id: &str, day: NaiveDate, (h, m): (i64, i64), minutes: i64) -> Appointment {
    let start = at(day, h, m);
    Appointment {
        calendar_id: None,
        id: id.into(),
        title: id.into(),
        location: String::new(),
        scheduling: Default::default(),
        meeting: None,
        when: When::Timed {
            start,
            end: start + Duration::minutes(minutes),
        },
    }
}

fn frames(rt: &mut Runtime<State>) {
    for _ in 0..12 {
        rt.frame(1. / 60.);
    }
}

fn runtime(period: Period, events: Vec<(Option<Uuid>, Appointment)>) -> Runtime<State> {
    let mut state = State {
        screen: Screen::Calendar,
        ..Default::default()
    };
    state.calendar.date = wednesday();
    state.calendar.period = period;
    state.calendar.events = events;
    let mut rt = Runtime::new(state, crate::ui::view, (1280., 900.), Env::new(true, 1.));
    rt.frame(0.);
    frames(&mut rt);
    rt
}

/// Presses at `from`, moves in steps to `to` (checking `during` halfway), and releases.
fn drag(
    rt: &mut Runtime<State>,
    from: (f32, f32),
    to: (f32, f32),
    during: impl FnOnce(&mut Runtime<State>),
) {
    rt.pointer_down(from.0, from.1);
    rt.frame(1. / 60.);
    let steps = 6;
    let mut during = Some(during);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        rt.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        rt.frame(1. / 60.);
        if i == steps / 2 + 1
            && let Some(check) = during.take()
        {
            check(rt);
        }
    }
    rt.pointer_up(to.0, to.1);
    frames(rt);
}

/// The drawn rect of the element keyed `key`.
fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.rect)
        .expect(key)
}

/// The window point of `minute` after midnight in grid column `column`.
fn grid_point(rt: &Runtime<State>, column: usize, minute: i64, columns: usize) -> (f32, f32) {
    let [x, y, w, _] = rect(rt, "calendar-grid");
    let width = w / columns as f32;
    (
        x + width * (column as f32 + 0.5),
        y + TOP + minute as f32 * HOUR / 60.,
    )
}

fn shown(rt: &Runtime<State>, id: &str) -> When {
    rt.state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.id == id)
        .unwrap()
        .1
        .when
        .clone()
}

fn span(day: NaiveDate, (h1, m1): (i64, i64), (h2, m2): (i64, i64)) -> When {
    When::Timed {
        start: at(day, h1, m1),
        end: at(day, h2, m2),
    }
}

#[test]
fn a_move_keeps_the_elapsed_length_and_a_resize_never_crosses_the_other_edge() {
    let day = wednesday();
    let meeting = span(day, (10, 0), (11, 0));
    assert_eq!(
        adjusted(&meeting, Edge::Move, 1, 30),
        Some(span(day.succ_opt().unwrap(), (10, 30), (11, 30)))
    );
    assert_eq!(
        adjusted(&meeting, Edge::End, 0, 45),
        Some(span(day, (10, 0), (11, 45)))
    );
    assert_eq!(
        adjusted(&meeting, Edge::End, 0, -240),
        Some(span(day, (10, 0), (10, 15))),
        "a resize leaves a quarter hour"
    );
    assert_eq!(
        adjusted(&meeting, Edge::Start, 0, 120),
        Some(span(day, (10, 45), (11, 0)))
    );
    let holiday = When::AllDay {
        start: day,
        end: day + Days::new(2),
    };
    assert_eq!(
        adjusted(&holiday, Edge::Move, -3, 0),
        Some(When::AllDay {
            start: day - Days::new(3),
            end: day - Days::new(1),
        })
    );
    assert_eq!(adjusted(&holiday, Edge::End, 0, 30), None);
}

#[test]
fn a_click_proposes_an_hour_from_its_half_hour_and_a_drag_covers_the_quarters_it_crossed() {
    assert_eq!(create_span(10 * 60 + 40, 10 * 60 + 40, true), (630, 690));
    assert_eq!(create_span(23 * 60 + 50, 0, true), (1380, 1440));
    assert_eq!(create_span(17 * 60 + 20, 16 * 60 + 5, false), (960, 1050));
    assert_eq!(
        create_span(600, 600, false),
        (600, 615),
        "never shorter than 15 minutes"
    );
}

#[test]
fn dragging_across_empty_time_proposes_that_span_and_opens_the_form_over_the_grid() {
    let mut rt = runtime(Period::Day, vec![]);
    let from = grid_point(&rt, 0, 16 * 60 + 5, 1);
    let to = grid_point(&rt, 0, 17 * 60 + 25, 1);
    let preview = format!("calendar-new-preview-{}", wednesday());
    drag(&mut rt, from, to, |rt| {
        assert!(rt.find(&preview).is_some(), "the span shows while dragging");
        assert!(rt.state.calendar.editor.is_none());
    });
    let form = rt
        .state
        .calendar
        .editor
        .as_ref()
        .expect("form opens on release");
    assert_eq!(
        (form.start_time.text.as_str(), form.end_time.text.as_str()),
        ("16:00", "17:30")
    );
    assert_eq!(form.start_date.text, wednesday().to_string());
    // The form is a dialog over the calendar, which stays mounted behind it with the proposal.
    assert!(rt.find("event-dialog").is_some());
    assert!(rt.find("calendar-grid").is_some());
    assert!(rt.find(&preview).is_some());
    // Return in the title field saves; without a title the form says what's missing.
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    frames(&mut rt);
    assert_eq!(rt.state.notice, L::BadEvent.get());
    // Escape cancels and leaves no proposal behind.
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    frames(&mut rt);
    assert!(rt.state.calendar.editor.is_none());
    assert!(rt.find("event-dialog").is_none());
    assert!(rt.find(&preview).is_none());
}

#[test]
fn a_click_on_empty_time_proposes_an_hour_and_the_typed_title_is_kept() {
    let mut rt = runtime(Period::Day, vec![]);
    let (x, y) = grid_point(&rt, 0, 10 * 60 + 40, 1);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(&mut rt);
    let form = rt.state.calendar.editor.as_ref().expect("form");
    assert_eq!(
        (form.start_time.text.as_str(), form.end_time.text.as_str()),
        ("10:30", "11:30")
    );
    // The title field has the keyboard.
    rt.key(KeyEvent {
        key: Key::Text("Review".into()),
        mods: Mods::default(),
    });
    frames(&mut rt);
    let form = rt.state.calendar.editor.as_ref().unwrap();
    assert_eq!(form.title.text, "Review");
    assert_eq!(form.preview(), Some(span(wednesday(), (10, 30), (11, 30))));
}

#[test]
fn dragging_an_appointment_moves_it_by_snapped_quarter_hours_and_shows_where_it_lands() {
    let day = wednesday();
    let meeting = timed(&Uuid::new_v4().to_string(), day, (10, 0), 60);
    let id = meeting.id.clone();
    let key = event_key(None, &meeting, day);
    let mut rt = runtime(Period::Day, vec![(None, meeting)]);
    let (x, y) = rt.find(&key).unwrap();
    // 1 h 35 min down snaps to 1 h 30 min.
    let dy = 95. * HOUR / 60.;
    drag(&mut rt, (x, y), (x, y + dy), |rt| {
        assert!(rt.state.calendar.gesture.is_some());
        assert!(
            rt.find(&format!("calendar-drag-preview-{day}")).is_some(),
            "the new time shows while dragging"
        );
    });
    assert_eq!(shown(&rt, &id), span(day, (11, 30), (12, 30)));
    assert!(rt.state.calendar.gesture.is_none());
    assert!(
        rt.state.calendar.detail.is_none(),
        "a drag doesn't open the appointment"
    );
    assert!(rt.find(&format!("calendar-drag-preview-{day}")).is_none());
    // A plain click still opens it.
    let (x, y) = rt.find(&key).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frames(&mut rt);
    assert!(rt.find("event-details").is_some());
    assert_eq!(shown(&rt, &id), span(day, (11, 30), (12, 30)));
}

#[test]
fn a_dragged_appointment_should_keep_its_meeting_link() {
    let day = wednesday();
    let meeting = Appointment {
        scheduling: Default::default(),
        meeting: Some("https://meet.google.com/abc-defg-hij".into()),
        ..timed(&Uuid::new_v4().to_string(), day, (10, 0), 60)
    };
    let id = meeting.id.clone();
    let key = event_key(None, &meeting, day);
    let mut rt = runtime(Period::Day, vec![(None, meeting)]);
    let (x, y) = rt.find(&key).unwrap();
    drag(&mut rt, (x, y), (x, y + HOUR), |_| {});
    let (_, moved) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.id == id)
        .unwrap();
    assert_eq!(moved.when, span(day, (11, 0), (12, 0)));
    assert_eq!(
        moved.meeting.as_deref(),
        Some("https://meet.google.com/abc-defg-hij")
    );
}

#[test]
fn dragging_an_edge_changes_the_length_but_leaves_at_least_a_quarter_hour() {
    let day = wednesday();
    let meeting = timed(&Uuid::new_v4().to_string(), day, (10, 0), 60);
    let id = meeting.id.clone();
    let key = event_key(None, &meeting, day);
    let mut rt = runtime(Period::Day, vec![(None, meeting)]);
    let (x, y) = rt.find(&format!("{key}-end")).unwrap();
    drag(&mut rt, (x, y), (x, y + HOUR / 2.), |_| {});
    assert_eq!(shown(&rt, &id), span(day, (10, 0), (11, 30)));
    let (x, y) = rt.find(&format!("{key}-start")).unwrap();
    drag(&mut rt, (x, y), (x, y - HOUR / 2.), |_| {});
    assert_eq!(shown(&rt, &id), span(day, (9, 30), (11, 30)));
    let (x, y) = rt.find(&format!("{key}-end")).unwrap();
    drag(&mut rt, (x, y), (x, y - 5. * HOUR), |_| {});
    assert_eq!(shown(&rt, &id), span(day, (9, 30), (9, 45)));
}

#[test]
fn in_the_week_a_sideways_drag_moves_an_appointment_to_another_day() {
    let day = wednesday();
    let meeting = timed(&Uuid::new_v4().to_string(), day, (13, 0), 45);
    let id = meeting.id.clone();
    let key = event_key(None, &meeting, day);
    let mut rt = runtime(Period::Week, vec![(None, meeting)]);
    let [_, _, w, _] = rect(&rt, "calendar-grid");
    let column = w / 7.;
    let (x, y) = rt.find(&key).unwrap();
    drag(&mut rt, (x, y), (x + column, y + HOUR / 4.), |_| {});
    let thursday = day.succ_opt().unwrap();
    assert_eq!(shown(&rt, &id), span(thursday, (13, 15), (14, 0)));
}

#[test]
fn escape_during_a_drag_puts_the_appointment_back() {
    let day = wednesday();
    let meeting = timed(&Uuid::new_v4().to_string(), day, (10, 0), 60);
    let id = meeting.id.clone();
    let key = event_key(None, &meeting, day);
    let mut rt = runtime(Period::Day, vec![(None, meeting)]);
    let (x, y) = rt.find(&key).unwrap();
    rt.pointer_down(x, y);
    for i in 1..=4 {
        rt.pointer_move(x, y + i as f32 * 20.);
        rt.frame(1. / 60.);
    }
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(1. / 60.);
    rt.pointer_up(x, y + 80.);
    frames(&mut rt);
    assert_eq!(shown(&rt, &id), span(day, (10, 0), (11, 0)));
    assert!(rt.state.calendar.gesture.is_none());
}

#[test]
fn read_only_calendars_and_repeated_appointments_explain_why_they_dont_move() {
    let day = wednesday();
    let server = mail_core::Account {
        id: Uuid::new_v4(),
        email: "team@example.net".into(),
        provider: mail_core::Provider::ExchangeServer {
            endpoint: "https://mail.example.net/EWS/Exchange.asmx".into(),
            username: "team".into(),
        },
    };
    let shared = timed("shared", day, (10, 0), 60);
    let master = timed(&Uuid::new_v4().to_string(), day, (13, 0), 30);
    let series = Appointment {
        calendar_id: None,
        id: format!("{}/{day}", master.id),
        ..master.clone()
    };
    let mut rt = runtime(
        Period::Day,
        vec![(Some(server.id), shared.clone()), (None, series.clone())],
    );
    rt.update(|s, _| {
        s.accounts.push(server.clone());
        s.calendar.local_records.insert(
            master.id.clone(),
            LocalAppointment {
                event: master.clone(),
                notes: String::new(),
                recurrence: Some(Recurrence {
                    frequency: Frequency::Weekly,
                    until: None,
                    timezone: CalendarZone::UTC,
                }),
            },
        );
    });
    frames(&mut rt);
    for (source, event, reason) in [
        (Some(server.id), &shared, L::ReadOnlyCalendar),
        (None, &series, L::SeriesDragHint),
    ] {
        let key = event_key(source, event, day);
        assert!(rt.find(&format!("{key}-end")).is_none(), "no resize handle");
        let (x, y) = rt.find(&key).unwrap();
        drag(&mut rt, (x, y), (x, y + HOUR), |rt| {
            assert!(rt.state.calendar.gesture.is_none());
        });
        assert_eq!(shown(&rt, &event.id), event.when);
        assert_eq!(rt.state.notice, reason.get());
    }
}

#[test]
fn a_moved_on_device_appointment_is_saved_with_its_notes() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::open_at(dir.path()).unwrap();
    let day = wednesday();
    let meeting = timed(&Uuid::new_v4().to_string(), day, (10, 0), 60);
    engine
        .save_local_appointment(&LocalAppointment {
            event: meeting.clone(),
            notes: "Bring proofs".into(),
            recurrence: None,
        })
        .unwrap();
    let moved = Appointment {
        when: adjusted(&meeting.when, Edge::Move, 1, 30).unwrap(),
        ..meeting.clone()
    };
    let saved = persist(&mut engine, None, &meeting, &moved).unwrap();
    assert_eq!(saved.value, moved);
    let range = mail_core::calendar::DateRange {
        start: day,
        end: day + Days::new(3),
    };
    let agenda = engine.local_agenda(range).unwrap();
    assert_eq!(agenda.events, std::slice::from_ref(&moved));
    assert_eq!(agenda.records[&meeting.id].notes, "Bring proofs");
    // An occurrence of a series is never saved over its master.
    let occurrence = Appointment {
        calendar_id: None,
        id: format!("{}/{day}", meeting.id),
        ..moved.clone()
    };
    assert!(persist(&mut engine, None, &occurrence, &occurrence).is_err());
}
