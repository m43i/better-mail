use super::*;
use crate::state::State;
use chrono::Datelike;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn frame(rt: &mut Runtime<State>) {
    rt.frame(0.);
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(rt);
}

fn runtime(width: f32, period: Period) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::calendar(&mut state);
    state.calendar.period = period;
    let mut rt = Runtime::new(state, crate::ui::view, (width, 800.), Env::new(true, 1.));
    frame(&mut rt);
    rt
}

#[test]
fn the_desktop_navigator_pages_months_and_selects_a_day_in_the_current_view() {
    let mut rt = runtime(1280., Period::Week);
    let date = rt.state.calendar.date;
    assert!(rt.find("calendar-sidebar").is_some());
    assert!(rt.find("all-day-lane").is_some());
    click(&mut rt, "navigator-next");
    assert_eq!(
        rt.state.calendar.date, date,
        "paging the navigator keeps the grid"
    );
    let next = date
        .with_day(1)
        .unwrap()
        .checked_add_months(Months::new(1))
        .unwrap();
    assert_eq!(super::sidebar::month(&rt.state), next);
    let target = next + Days::new(14);
    click(&mut rt, &format!("navigator-day-{target}"));
    assert_eq!(rt.state.calendar.date, target);
    assert_eq!(rt.state.calendar.period, Period::Week);
    assert_eq!(super::sidebar::month(&rt.state), next);
    let range = rt.state.calendar.range().unwrap();
    assert!(range.start <= target && target < range.end);
}

#[test]
fn a_narrow_calendar_opens_the_navigator_on_request_and_returns_after_a_pick() {
    let mut rt = runtime(390., Period::Day);
    assert!(rt.find("calendar-sidebar").is_none());
    assert!(rt.find("calendar-timeline").is_some());
    click(&mut rt, "show-calendar-sidebar");
    assert!(rt.find("calendar-navigator").is_some());
    assert!(rt.find("calendar-timeline").is_none());
    let date = rt.state.calendar.date;
    let pick = if date.day() > 1 {
        date.pred_opt().unwrap()
    } else {
        date.succ_opt().unwrap()
    };
    click(&mut rt, &format!("navigator-day-{pick}"));
    assert_eq!(rt.state.calendar.date, pick);
    assert!(!rt.state.calendar.show_sidebar);
    assert!(rt.find("calendar-timeline").is_some());
}

#[test]
fn a_new_tag_is_assigned_to_the_open_appointment_and_hiding_it_filters_the_week() {
    let mut rt = runtime(1280., Period::Week);
    let (source, event) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.title == "Photo review")
        .cloned()
        .unwrap();
    let key = super::views::event_key(source, &event, event.when.days().0);
    let target = TagTarget::appointment(source, &event.id);
    assert!(rt.state.tags.book.on(&target).is_empty());
    click(&mut rt, &key);
    assert!(rt.state.calendar.detail.is_some());
    click(&mut rt, "event-tags");
    assert!(rt.find("event-tag-picker").is_some());
    click(&mut rt, "event-new-tag");
    assert!(rt.find("tag-dialog").is_some());
    // An empty name is refused in place.
    click(&mut rt, "save-tag");
    assert!(!rt.state.tags.editor.as_ref().unwrap().error.is_empty());
    // The name field has focus when the dialog opens.
    rt.key(KeyEvent {
        key: Key::Text("  Photo   desk ".into()),
        mods: Mods::default(),
    });
    frame(&mut rt);
    click(&mut rt, "tag-color-green");
    click(&mut rt, "save-tag");
    assert!(rt.state.tags.editor.is_none());
    let tag = rt
        .state
        .tags
        .book
        .tags()
        .iter()
        .find(|t| t.name == "Photo desk")
        .cloned()
        .unwrap();
    assert_eq!(tag.color, mail_engine::tags::TagColor::Green);
    assert!(rt.state.tags.book.has(&target, tag.id));
    click(&mut rt, &format!("event-remove-tag-{}", tag.id));
    assert!(!rt.state.tags.book.has(&target, tag.id));
    click(&mut rt, &format!("event-tag-{}", tag.id));
    assert!(rt.state.tags.book.has(&target, tag.id));
    click(&mut rt, "back-calendar");
    assert!(rt.find(&key).is_some());
    click(&mut rt, &format!("sidebar-tag-{}", tag.id));
    assert!(rt.state.calendar.preferences.hidden_tags.contains(&tag.id));
    assert!(
        rt.find(&key).is_none(),
        "the appointment's only tag is hidden"
    );
    click(&mut rt, &format!("sidebar-tag-{}", tag.id));
    assert!(rt.find(&key).is_some());
    // Hiding a calendar from the sidebar takes its appointments away too.
    click(&mut rt, &format!("sidebar-calendar-{}", source.unwrap()));
    assert!(
        rt.state
            .calendar
            .preferences
            .hidden_sources
            .contains(&source)
    );
    assert!(rt.find(&key).is_none());
}

#[test]
fn deleting_a_tag_from_the_sidebar_removes_it_everywhere_after_confirmation() {
    let mut rt = runtime(1280., Period::Week);
    let tag = rt.state.tags.book.tags()[0].clone();
    assert!(rt.state.tags.book.count(tag.id) > 0);
    click(&mut rt, &format!("edit-tag-{}", tag.id));
    assert_eq!(rt.state.tags.editor.as_ref().unwrap().name.text, tag.name);
    click(&mut rt, "delete-tag");
    assert!(rt.find("confirm-tag-delete").is_some());
    click(&mut rt, "confirm-tag-delete");
    assert!(rt.state.tags.book.get(tag.id).is_none());
    assert_eq!(rt.state.tags.book.count(tag.id), 0);
    assert!(rt.find(&format!("sidebar-tag-{}", tag.id)).is_none());
}

#[test]
fn grid_shortcuts_switch_periods_and_step_through_time() {
    let mut rt = runtime(1280., Period::Month);
    let date = rt.state.calendar.date;
    let key = |text: &str| KeyEvent {
        key: Key::Text(text.into()),
        mods: Mods::default(),
    };
    assert!(rt.state.calendar_key(&key("w")));
    assert_eq!(rt.state.calendar.period, Period::Week);
    assert!(rt.state.calendar_key(&key("j")));
    assert_eq!(rt.state.calendar.date, date + Days::new(7));
    assert!(rt.state.calendar_key(&key("k")));
    assert!(rt.state.calendar_key(&key("d")));
    assert!(rt.state.calendar_key(&key("j")));
    assert_eq!(rt.state.calendar.date, date + Days::new(1));
    assert!(rt.state.calendar_key(&key("t")));
    assert_eq!(rt.state.calendar.date, Local::now().date_naive());
    assert!(!rt.state.calendar_key(&key("q")));
    rt.update(|s, _| s.new_tag(None, "calendar-new-tag"));
    assert!(
        !rt.state.calendar_key(&key("m")),
        "the tag dialog keeps typed letters"
    );
    assert_eq!(rt.state.calendar.period, Period::Day);
    frame(&mut rt);
}
