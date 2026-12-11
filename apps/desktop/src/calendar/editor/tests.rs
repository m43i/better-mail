use super::*;
use crate::state::State;
use rune::{Env, Runtime};

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
}

#[test]
fn editing_a_later_occurrence_uses_the_master_date_notes_and_series_delete_confirmation() {
    let mut state = State::default();
    state.screen = crate::state::Screen::Calendar;
    let day: NaiveDate = "2026-03-03".parse().unwrap();
    let event = Appointment {
        calendar_id: None,
        id: Uuid::new_v4().to_string(),
        title: "Editorial review".into(),
        location: "Studio".into(),
        meeting: None,
        when: When::AllDay {
            start: day,
            end: day.succ_opt().unwrap(),
        },
    };
    let record = LocalAppointment {
        event: event.clone(),
        notes: "Bring proofs".into(),
        recurrence: Some(Recurrence {
            frequency: Frequency::Weekly,
            timezone: CalendarZone::UTC,
            until: None,
        }),
    };
    let later: NaiveDate = "2026-03-10".parse().unwrap();
    let occurrence = Appointment {
        calendar_id: None,
        id: format!("{}/{}", event.id, later),
        when: When::AllDay {
            start: later,
            end: later.succ_opt().unwrap(),
        },
        ..event.clone()
    };
    state
        .calendar
        .local_records
        .insert(event.id.clone(), record);
    state.calendar.detail = Some((None, occurrence));
    let mut rt = Runtime::new(state, crate::ui::view, (520., 840.), Env::new(true, 1.));
    for _ in 0..20 {
        rt.frame(1. / 60.);
    }
    click(&mut rt, "edit-event");
    let form = rt.state.calendar.editor.as_ref().unwrap();
    assert_eq!(form.start_date.text, "2026-03-03");
    assert_eq!(form.notes.text, "Bring proofs");
    assert_eq!(form.frequency, Some(Frequency::Weekly));
    assert_eq!(
        form.local_record(form.appointment().unwrap())
            .ok()
            .unwrap()
            .event
            .id,
        event.id
    );
    click(&mut rt, "repeat-monthly");
    assert_eq!(
        rt.state.calendar.editor.as_ref().unwrap().frequency,
        Some(Frequency::Monthly)
    );
    click(&mut rt, "cancel-event");
    click(&mut rt, "delete-event");
    assert!(rt.find("confirm-calendar-delete").is_some());
    click(&mut rt, "cancel-calendar-delete");
    assert!(rt.state.calendar.delete_prompt.is_none());
    assert!(rt.state.calendar.detail.is_some());
}

#[test]
fn a_new_appointment_should_carry_the_calendar_chosen_for_it() {
    let mut form = EventForm::new("2026-03-03".parse().unwrap());
    form.title = TextEdit::new("Dinner");
    form.calendar = Some("family".into());
    assert_eq!(
        form.appointment().unwrap().calendar_id.as_deref(),
        Some("family")
    );
}
