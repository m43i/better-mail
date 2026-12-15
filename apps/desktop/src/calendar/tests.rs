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

/// Scrolls the sidebar until `key` shows, for rows below today's appointments.
fn reveal(rt: &mut Runtime<State>, key: &str) {
    rt.set_wheel_glide(false);
    for _ in 0..12 {
        let ([x, y, w, h], _) = rt.presented("calendar-sidebar-scroll").expect("sidebar");
        let Some((_, at)) = rt.find(key) else { return };
        if at > y + 4. && at < y + h - 4. {
            return;
        }
        rt.wheel(x + w / 2., y + h / 2., if at < y { 240. } else { -240. });
        frame(rt);
    }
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
fn an_appointment_in_a_read_only_collection_should_be_locked() {
    let rt = runtime(1280., Period::Week);
    let mut state = rt.state;
    let (source, event) = state
        .calendar
        .events
        .iter()
        .find(|(_, appointment)| appointment.calendar_id.as_deref() == Some("client-work"))
        .unwrap()
        .clone();
    assert!(state.can_edit_appointment(source, &event));
    state
        .calendar
        .collections
        .get_mut(&source.unwrap())
        .unwrap()[0]
        .writable = false;
    assert!(!state.can_edit_appointment(source, &event));
}
#[test]
fn hiding_a_synced_calendar_should_keep_other_calendars_from_the_same_account_visible() {
    let mut rt = runtime(1280., Period::Week);
    let account = rt.state.accounts[1].id;
    let c = &rt.state.calendar;
    let row = |id: &str| {
        c.events
            .iter()
            .find(|(owner, e)| *owner == Some(account) && e.calendar_id.as_deref() == Some(id))
            .unwrap()
            .1
            .clone()
    };
    let work = row("client-work");
    let travel = row("travel");
    let palette =
        crate::ui::components::Palette::from_colors(&rt.state.appearance.colors(true, None, false));
    assert_ne!(
        views::event_color(&rt.state, Some(account), &work, palette),
        views::event_color(&rt.state, Some(account), &travel, palette),
    );
    let key = format!("sidebar-collection-{account}-client-work");
    reveal(&mut rt, &key);
    click(&mut rt, &key);
    assert!(
        !rt.state
            .calendar
            .visible(&rt.state.tags.book, Some(account), &work)
    );
    assert!(
        rt.state
            .calendar
            .visible(&rt.state.tags.book, Some(account), &travel)
    );
}

#[test]
fn the_week_grid_should_scroll_through_all_twenty_four_hours() {
    let mut rt = runtime(1280., Period::Week);
    rt.update(|s, _| s.calendar.date = NaiveDate::from_ymd_opt(2001, 1, 3).unwrap());
    frame(&mut rt);
    let ([_, _, _, height], _) = rt.presented("calendar-grid").unwrap();
    assert!(height >= 24. * super::timeline::HOUR);
    let viewport = rt.presented("calendar-time-scroll").unwrap().0;
    rt.set_wheel_glide(false);
    let (x, y) = (viewport[0] + 20., viewport[1] + 50.);
    rt.wheel(x, y, 1500.);
    frame(&mut rt);
    let (_, at_start) = rt.scroll_offset_f64("calendar-time-scroll").unwrap();
    assert_eq!(at_start, 0.);
    rt.wheel(x, y, -1500.);
    frame(&mut rt);
    let (_, last_hour_y) = rt.find("calendar-hour-23").unwrap();
    assert!((viewport[1]..viewport[1] + viewport[3]).contains(&last_hour_y));
}

#[test]
fn zooming_the_week_should_keep_the_time_at_the_top_of_the_view() {
    let mut rt = runtime(1280., Period::Week);
    let scroll = "calendar-time-scroll";
    rt.update(|_, tx| tx.scroll_to_instant(scroll, 0., super::timeline::TOP + 10. * 72.));
    frame(&mut rt);
    click(&mut rt, "calendar-zoom-in");
    let (_, after) = rt.scroll_offset_f64(scroll).unwrap();
    assert_eq!(after, f64::from(super::timeline::TOP) + 10. * 96.);
    click(&mut rt, "calendar-zoom-out");
    let (_, after) = rt.scroll_offset_f64(scroll).unwrap();
    assert_eq!(after, f64::from(super::timeline::TOP) + 10. * 72.);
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
    assert!(rt.find("calendar-zoom-in").is_none());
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
    // Creating the tag closed the picker; it opens again to choose.
    click(&mut rt, "event-tags");
    click(&mut rt, &format!("event-tag-{}", tag.id));
    assert!(rt.state.tags.book.has(&target, tag.id));
    // The picker stays open for more tags until Escape closes it.
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    frame(&mut rt);
    assert!(rt.state.tags.picker.is_none());
    click(&mut rt, "back-calendar");
    assert!(rt.find(&key).is_some());
    reveal(&mut rt, &format!("sidebar-tag-{}", tag.id));
    click(&mut rt, &format!("sidebar-tag-{}", tag.id));
    assert!(rt.state.calendar.preferences.hidden_tags.contains(&tag.id));
    assert!(
        rt.find(&key).is_none(),
        "the appointment's only tag is hidden"
    );
    click(&mut rt, &format!("sidebar-tag-{}", tag.id));
    assert!(rt.find(&key).is_some());
    // Hiding a calendar from the sidebar takes its appointments away too.
    reveal(&mut rt, &format!("sidebar-calendar-{}", source.unwrap()));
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
    reveal(&mut rt, &format!("edit-tag-{}", tag.id));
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

fn press_key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    frame(rt);
}

#[test]
fn a_month_click_selects_the_day_for_the_panel_and_a_double_click_opens_it() {
    let mut rt = runtime(1280., Period::Month);
    let date = rt.state.calendar.date;
    let other = if date.day() > 15 {
        date - Days::new(3)
    } else {
        date + Days::new(3)
    };
    assert!(rt.find("calendar-day-panel").is_some());
    click(&mut rt, &format!("day-{other}"));
    assert_eq!(rt.state.calendar.date, other);
    assert_eq!(rt.state.calendar.period, Period::Month);
    let heading = other
        .format_localized("%A, %-d %B", crate::i18n::calendar_locale())
        .to_string();
    let panel = rt.elements();
    assert!(
        panel
            .iter()
            .any(|e| e.key.as_deref() == Some("calendar-agenda")
                && e.label.as_deref() == Some(heading.as_str())),
        "the panel follows the selection"
    );
    // The panel closes from its own corner and comes back from the header.
    click(&mut rt, "close-day-panel");
    assert!(rt.find("calendar-day-panel").is_none());
    click(&mut rt, "toggle-day-panel");
    assert!(rt.find("calendar-day-panel").is_some());
    let (x, y) = rt.find(&format!("day-{other}")).unwrap();
    for _ in 0..2 {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
    }
    frame(&mut rt);
    assert_eq!(rt.state.calendar.period, Period::Day);
}

#[test]
fn free_working_time_in_the_panel_blocks_focus_time_in_the_form() {
    let mut state = State {
        screen: crate::state::Screen::Calendar,
        ..Default::default()
    };
    let later = Local::now().date_naive() + Days::new(9);
    state.calendar.date = later;
    state.calendar.period = Period::Month;
    let mut rt = Runtime::new(state, crate::ui::view, (1280., 800.), Env::new(true, 1.));
    frame(&mut rt);
    click(&mut rt, "block-focus-540");
    let form = rt.state.calendar.editor.as_ref().expect("form");
    assert_eq!(form.title.text, crate::i18n::Label::FocusTime.get());
    assert_eq!(
        (form.start_time.text.as_str(), form.end_time.text.as_str()),
        ("09:00", "18:00")
    );
    assert_eq!(form.start_date.text, later.to_string());
}

#[test]
fn the_filter_narrows_every_view_to_matching_titles_and_places() {
    let mut rt = runtime(1280., Period::Month);
    let all = rt.state.calendar.shown(&rt.state.tags.book);
    let (x, y) = rt.find("search").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(&mut rt);
    rt.key(KeyEvent {
        key: Key::Text("studio".into()),
        mods: Mods::default(),
    });
    frame(&mut rt);
    click(&mut rt, "scope-calendar");
    click(&mut rt, "search-in-view");
    assert_eq!(rt.state.calendar.filter.text, "studio");
    assert_eq!(
        rt.state.calendar.period,
        Period::Month,
        "typing isn't a shortcut"
    );
    let some = rt.state.calendar.shown(&rt.state.tags.book);
    assert!(some > 0 && some < all, "{some} of {all}");
    click(&mut rt, "clear-mail-search");
    assert_eq!(rt.state.calendar.shown(&rt.state.tags.book), all);
}

#[test]
fn the_new_appointment_form_is_a_dialog_over_the_calendar_with_keyboard_save_and_cancel() {
    let mut rt = runtime(1280., Period::Month);
    click(&mut rt, "new-event");
    assert!(rt.find("event-dialog").is_some());
    assert!(
        rt.find("calendar-month").is_some(),
        "the calendar stays behind it"
    );
    // Ctrl or Cmd+Return saves from any field; an empty title is refused in place.
    press_key(
        &mut rt,
        Key::Enter,
        Mods {
            ctrl: true,
            ..Mods::default()
        },
    );
    assert_eq!(rt.state.notice, crate::i18n::Label::BadEvent.get());
    assert!(rt.state.calendar.editor.is_some());
    press_key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.calendar.editor.is_none());
    assert!(rt.find("event-dialog").is_none());
    // An appointment in a month cell opens its details over the grid; a click outside closes them.
    let (source, event) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.title == "Photo review")
        .cloned()
        .unwrap();
    let day = event.when.days().0;
    click(
        &mut rt,
        &format!("month-{}", super::views::event_key(source, &event, day)),
    );
    assert!(rt.find("event-details").is_some());
    rt.pointer_down(4., 790.);
    rt.pointer_up(4., 790.);
    frame(&mut rt);
    assert!(rt.state.calendar.detail.is_none());
}

#[test]
fn an_appointment_with_a_meeting_link_should_join_and_copy_it() {
    let mut rt = runtime(1280., Period::Week);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let (source, event) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.title == "Winter issue proofs")
        .cloned()
        .unwrap();
    click(
        &mut rt,
        &super::views::event_key(source, &event, event.when.days().0),
    );
    click(&mut rt, "join-meeting");
    assert_eq!(
        rt.take_url_requests(),
        ["https://meet.google.com/rju-wrdr-oeo"]
    );
    click(&mut rt, "copy-meeting-link");
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        "https://meet.google.com/rju-wrdr-oeo"
    );
}

fn open_event(rt: &mut Runtime<State>, title: &str) {
    let (source, event) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.title == title)
        .cloned()
        .unwrap();
    click(
        rt,
        &super::views::event_key(source, &event, event.when.days().0),
    );
}

#[test]
fn a_place_should_show_its_map_and_open_it_on_openstreetmap() {
    let mut rt = runtime(1280., Period::Week);
    let link = "https://www.openstreetmap.org/?mlat=52.5&mlon=13.4#map=16/52.5/13.4";
    super::place_map::show(&mut rt.state, "Studio", true, link);
    super::place_map::show(&mut rt.state, "Studio", false, link);
    open_event(&mut rt, "Editorial stand-up");
    if !mail_engine::places::AVAILABLE {
        // Builds without the map renderer show the place as text.
        assert!(rt.find("place-map").is_none());
        return;
    }
    click(&mut rt, "place-map");
    assert_eq!(rt.take_url_requests(), [link]);
}

#[test]
fn a_meeting_link_in_an_on_device_appointments_notes_should_be_joined() {
    let mut rt = runtime(1280., Period::Week);
    let (_, event) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(source, e)| source.is_none() && e.title == "Caption pass with Morgan")
        .cloned()
        .unwrap();
    rt.state.calendar.local_records.insert(
        event.id.clone(),
        mail_engine::LocalAppointment {
            event,
            notes: "Call in: https://jitsi.example.org/Captions".into(),
            recurrence: None,
        },
    );
    open_event(&mut rt, "Caption pass with Morgan");
    click(&mut rt, "join-meeting");
    assert_eq!(
        rt.take_url_requests(),
        ["https://jitsi.example.org/Captions"]
    );
}

#[test]
fn a_meeting_link_alone_should_not_be_looked_up_as_a_place() {
    let mut rt = runtime(1280., Period::Week);
    open_event(&mut rt, "Winter issue proofs");
    assert!(rt.find("join-meeting").is_some());
    assert!(rt.find("place-map").is_none());
    assert!(rt.state.calendar.maps.is_empty());
}

#[test]
fn turning_maps_off_should_show_the_place_as_text_only() {
    let mut rt = runtime(1280., Period::Week);
    let link = "https://www.openstreetmap.org/";
    super::place_map::show(&mut rt.state, "Studio", true, link);
    super::place_map::show(&mut rt.state, "Studio", false, link);
    rt.state.calendar.preferences.show_maps = false;
    open_event(&mut rt, "Editorial stand-up");
    assert!(rt.find("place-map").is_none());
}

#[test]
fn a_map_that_failed_or_named_no_place_should_be_asked_for_again_after_a_while() {
    if !mail_engine::places::AVAILABLE {
        return;
    }
    let opened = |failed: bool, ago: u64| {
        let mut rt = runtime(1280., Period::Week);
        let ago = std::time::Duration::from_secs(ago);
        super::place_map::settle(&mut rt.state, "Studio", failed, ago);
        open_event(&mut rt, "Editorial stand-up");
        [false, true].iter().any(|dark| {
            rt.find(&format!("place-map-request-{dark}-Studio"))
                .is_some()
        })
    };
    assert!(!opened(true, 0), "a fresh failure waits");
    assert!(opened(true, 120), "an old failure is tried again");
    assert!(!opened(false, 120), "no place holds for a while");
    assert!(opened(false, 2 * 60 * 60), "then the engine is asked again");
}

#[test]
fn the_now_line_should_cross_the_whole_week_at_the_current_time() {
    let mut rt = runtime(1280., Period::Week);
    let before = Local::now();
    frame(&mut rt);
    let after = Local::now();
    let ([grid_x, grid_y, grid_w, _], _) = rt.presented("calendar-grid").unwrap();
    let ([x, y, w, h], _) = rt.presented("calendar-now").unwrap();
    let at = |t: chrono::DateTime<Local>| {
        use chrono::Timelike;
        let minute = (t.hour() * 60 + t.minute()) as f32;
        grid_y + super::timeline::TOP + minute * super::timeline::HOUR / 60.
    };
    let centre = y + h / 2.;
    assert!(
        (centre - at(before)).abs() < 1. || (centre - at(after)).abs() < 1.,
        "the line sits at the current minute"
    );
    assert_eq!((x, w), (grid_x, grid_w), "the line spans every day");
    let ([_, pill_y, _, pill_h], _) = rt.presented("calendar-now-time").unwrap();
    assert!(
        (pill_y + pill_h / 2. - centre).abs() < 1.,
        "the time pill sits on the line"
    );
}

#[test]
fn the_now_line_should_stay_away_from_weeks_without_today() {
    let mut rt = runtime(1280., Period::Week);
    click(&mut rt, "next-month");
    assert!(rt.presented("calendar-now").is_none());
    assert!(rt.presented("calendar-now-time").is_none());
}

#[test]
fn a_past_appointment_should_fade_toward_the_page() {
    use mail_core::calendar::When;
    let mut event = rt_event("Editorial stand-up");
    let hour = chrono::Duration::hours(1);
    let now = chrono::Utc::now();
    event.when = When::Timed {
        start: now - hour * 2,
        end: now - hour,
    };
    assert!(views::is_past(&event));
    event.when = When::Timed {
        start: now + hour,
        end: now + hour * 2,
    };
    assert!(!views::is_past(&event));
    let p = crate::ui::components::Palette::from_colors(
        &crate::themes::Appearance::default().colors(false, None, false),
    );
    let color = rune::oklch(0.63, 0.15, 255.);
    let distance =
        |a: rune::Color, b: rune::Color| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs();
    let (live, past) = (
        views::card_inks(color, p, false),
        views::card_inks(color, p, true),
    );
    assert!(distance(past.title, p.bg) < distance(live.title, p.bg));
    assert!(distance(past.fill, p.bg) < distance(live.fill, p.bg));
}

fn rt_event(title: &str) -> mail_core::calendar::Appointment {
    let mut state = State::default();
    crate::scenes::calendar(&mut state);
    state
        .calendar
        .events
        .into_iter()
        .find(|(_, e)| e.title == title)
        .unwrap()
        .1
}

#[test]
fn the_details_should_open_as_a_dialog_that_closes_on_escape_and_from_its_corner() {
    let mut rt = runtime(1280., Period::Week);
    open_event(&mut rt, "Coastal archive visit");
    assert!(rt.find("event-details").is_some());
    assert!(rt.find("event-breadcrumb").is_some());
    assert!(
        rt.find("calendar-timeline").is_some(),
        "the calendar stays behind it"
    );
    press_key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.calendar.detail.is_none());
    assert!(rt.find("event-details").is_none());
    open_event(&mut rt, "Coastal archive visit");
    click(&mut rt, "back-calendar");
    assert!(rt.state.calendar.detail.is_none());
}

#[test]
fn the_details_should_sum_up_how_many_guests_replied() {
    use mail_core::calendar::Guest;
    let mut rt = runtime(1280., Period::Week);
    let (source, mut event) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.title == "Coastal archive visit")
        .cloned()
        .unwrap();
    event.scheduling.organizer = Some("mira@example.org".into());
    event.scheduling.guests = vec![
        Guest::new("mira@example.org".into(), "Mira Novak".into(), "accepted"),
        Guest::new("lee@example.org".into(), "Lee Chen".into(), "accepted"),
        Guest::new("ana@example.org".into(), "Ana Ruiz".into(), "accepted"),
        Guest::new("sam@example.org".into(), String::new(), "needsAction"),
    ];
    rt.update(move |s, _| s.calendar.detail = Some((source, event.clone())));
    frame(&mut rt);
    let summary = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("event-summary-guests"))
        .and_then(|e| e.label.clone())
        .unwrap();
    assert_eq!(summary, "Guests · 4 people · 3 accepted · 1 pending");
    assert!(rt.find("guest-sam@example.org").is_some());
    let organizer = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("event-summary-organizer"))
        .and_then(|e| e.label.clone())
        .unwrap();
    assert_eq!(organizer, "Organizer · Mira Novak · mira@example.org");
}

/// Keys of the sidebar's list of today's appointments.
fn today_list(rt: &Runtime<State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key.filter(|k| k.starts_with("sidebar-today-")))
        .collect()
}

fn keeps_today_while_browsing(period: Period) {
    let mut rt = runtime(1280., period);
    let today = today_list(&rt);
    assert!(!today.is_empty());
    click(&mut rt, "next-month");
    assert_ne!(rt.state.calendar.date, chrono::Local::now().date_naive());
    assert_eq!(today_list(&rt), today);
}

#[test]
fn today_s_appointments_should_stay_listed_while_tomorrow_is_shown() {
    keeps_today_while_browsing(Period::Day);
}

#[test]
fn today_s_appointments_should_stay_listed_while_next_week_is_shown() {
    keeps_today_while_browsing(Period::Week);
}

#[test]
fn coming_back_to_today_should_show_today_s_appointments_in_the_grid() {
    let mut rt = runtime(1280., Period::Day);
    let title = rt
        .state
        .calendar
        .todays(&rt.state.tags.book)
        .next()
        .unwrap()
        .1
        .id
        .clone();
    click(&mut rt, "next-month");
    click(&mut rt, "prev-month");
    assert!(rt.state.calendar.events.iter().any(|(_, e)| e.id == title));
}

#[test]
fn narrow_details_should_stack_the_summary_so_nothing_is_cut_short() {
    use mail_core::calendar::Guest;
    let mut rt = runtime(390., Period::Week);
    let (source, mut event) = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.title == "Coastal archive visit")
        .cloned()
        .unwrap();
    event.scheduling.organizer = Some("studio.archive@example.org".into());
    event.scheduling.guests = vec![
        Guest::new("mira@example.org".into(), "Mira Novak".into(), "accepted"),
        Guest::new("lee@example.org".into(), "Lee Chen".into(), "tentative"),
        Guest::new("sam@example.org".into(), String::new(), "needsAction"),
    ];
    rt.update(move |s, _| s.calendar.detail = Some((source, event.clone())));
    frame(&mut rt);
    let rect = |key: &str| rt.presented(key).expect(key).0;
    let [x, y, w, _] = rect("event-summary-when");
    let [x2, y2, w2, _] = rect("event-summary-organizer");
    let [x3, y3, w3, _] = rect("event-summary-guests");
    let [_, _, full, _] = rect("event-summary");
    assert!(x == x2 && x2 == x3, "columns should share their left edge");
    assert!(y < y2 && y2 < y3, "columns should stack");
    assert!(
        w == full && w2 == full && w3 == full,
        "each column should take the width"
    );
}

#[test]
fn narrow_details_should_put_the_join_button_under_the_meeting_link() {
    let mut rt = runtime(390., Period::Week);
    let detail = rt
        .state
        .calendar
        .events
        .iter()
        .find(|(_, e)| e.meeting.is_some() || e.title == "Winter issue proofs")
        .cloned()
        .unwrap();
    rt.update(move |s, _| s.calendar.detail = Some(detail.clone()));
    frame(&mut rt);
    let title = rt.presented("event-meeting").expect("meeting card").0;
    let address = rt.presented("meeting-address").expect("address").0;
    let join = rt.presented("join-meeting").expect("join").0;
    assert!(
        join[1] > address[1],
        "the join button should follow the address"
    );
    assert_eq!(
        join[2],
        title[2] - 32.,
        "the join button should span the card"
    );
}

#[test]
fn a_changed_reply_on_today_s_appointment_should_reach_its_open_details_from_another_week() {
    use mail_core::calendar::Guest;
    let mut rt = runtime(1280., Period::Week);
    let (source, event) = rt
        .state
        .calendar
        .todays(&rt.state.tags.book)
        .last()
        .cloned()
        .unwrap();
    click(&mut rt, "next-month");
    rt.update({
        let event = event.clone();
        move |s, _| s.calendar.detail = Some((source, event.clone()))
    });
    frame(&mut rt);
    let mut fresh = event.clone();
    fresh.scheduling.guests = vec![Guest::new(
        "lee@example.org".into(),
        "Lee Chen".into(),
        "declined",
    )];
    rt.state.calendar.replace_today(source, vec![fresh.clone()]);
    let open = &rt.state.calendar.detail.as_ref().unwrap().1;
    assert_eq!(open.scheduling.guests, fresh.scheduling.guests);
}

#[test]
fn a_context_shortcut_should_wait_while_an_appointment_is_being_edited() {
    let mut rt = runtime(1280., Period::Week);
    rt.on_key = Some(crate::shortcut);
    open_event(&mut rt, "Coastal archive visit");
    let detail = rt.state.calendar.detail.clone();
    assert!(matches!(detail, Some((Some(_), _))), "a cloud appointment");
    click(&mut rt, "edit-event");
    assert!(rt.find("event-dialog").is_some());
    for digit in ['1', '2'] {
        press_key(
            &mut rt,
            Key::Command(digit),
            Mods {
                cmd: true,
                ..Mods::default()
            },
        );
        assert!(
            rt.state.screen == crate::state::Screen::Calendar,
            "Ctrl+{digit}"
        );
        assert!(rt.state.calendar.editor.is_some(), "Ctrl+{digit}");
        assert!(rt.state.calendar.detail == detail, "Ctrl+{digit}");
    }
}

/// A state showing today's day with one on-device appointment today, an occurrence of the
/// series `series`, and its record with notes.
fn today_with_on_device_series() -> (State, String) {
    let mut state = State::default();
    state.screen = crate::state::Screen::Calendar;
    let today = Local::now().date_naive();
    state.calendar.date = today;
    state.calendar.period = Period::Day;
    let series = Uuid::new_v4().to_string();
    let master = Appointment {
        calendar_id: None,
        id: series.clone(),
        title: "Caption pass".into(),
        location: String::new(),
        scheduling: Default::default(),
        meeting: None,
        when: mail_core::calendar::When::AllDay {
            start: today,
            end: today.succ_opt().unwrap(),
        },
    };
    let mut occurrence = master.clone();
    occurrence.id = format!("{series}/{today}");
    state.calendar.events.push((None, occurrence));
    state.calendar.local_records.insert(
        series.clone(),
        mail_engine::LocalAppointment {
            event: master,
            notes: "Important notes".into(),
            recurrence: None,
        },
    );
    (state, format!("{series}/{today}"))
}

#[test]
fn leaving_today_should_keep_the_record_behind_todays_appointment_until_todays_load_returns() {
    let (mut state, occurrence) = today_with_on_device_series();
    let tomorrow = state.calendar.date.succ_opt().unwrap();
    state.visit_calendar(tomorrow, Period::Day);
    // Tomorrow's load returns first, without today's appointment.
    state.calendar.local_records = Default::default();
    let record = state
        .calendar
        .local_record(&occurrence)
        .expect("its record");
    assert_eq!(record.notes, "Important notes");
}

#[test]
fn a_series_todays_load_left_out_should_not_back_its_occurrence_when_the_period_load_failed() {
    let (mut state, occurrence) = today_with_on_device_series();
    let tomorrow = state.calendar.date.succ_opt().unwrap();
    state.visit_calendar(tomorrow, Period::Day);
    // Tomorrow's load fails; today's returns without the deleted series.
    state.calendar.today_records = Default::default();
    assert!(state.calendar.local_record(&occurrence).is_none());
}

#[test]
fn returning_to_today_should_bring_the_record_back_to_the_period() {
    let (mut state, occurrence) = today_with_on_device_series();
    let today = state.calendar.date;
    state.visit_calendar(today.succ_opt().unwrap(), Period::Day);
    state.visit_calendar(today, Period::Day);
    assert!(state.calendar.today_records.is_empty());
    assert!(state.calendar.local_record(&occurrence).is_some());
}
