use super::{EventForm, Period, agenda, editor, sidebar};
use crate::i18n::calendar_locale;
use crate::ui::select::{LightDismiss, backdrop};
use crate::{
    i18n::Label as L,
    state::State,
    ui::{
        components::*,
        tags::{dark, tag_color, tinted_ink},
    },
};
use chrono::{Datelike, Days, Local, NaiveDate};
use mail_core::{
    Uuid,
    calendar::{Appointment, CalendarCollection, MeetingService, When},
};
use mail_engine::tags::TagTarget;
use rune::{Color, El, TextStyle, col, el, row};

glyph!(OPTIONS, "M3 7h8m4 0h6M3 17h3m4 0h11 M13 4v6 M8 14v6");
glyph!(PREV, "M14.5 6l-6 6 6 6");
glyph!(
    TODAY,
    "M4 5h16v15H4z M4 10h16 M8 3v4 M16 3v4 M10 13h4v4h-4z"
);
glyph!(NAVIGATOR, "M3 5h18v14H3z M9 5v14 M5 9h2 M5 12h2");
glyph!(PANEL, "M3 5h18v14H3z M15 5v14");
glyph!(VIDEO, "M3 7h12v10H3z M15 10.5l6-3.5v10l-6-3.5");
/// The calendar's title: large, so the date reads first, with the year after it quieter.
const PERIOD_TITLE: TextStyle = TextStyle::new(22., 650.);
const PERIOD_TITLE_TIGHT: TextStyle = TextStyle::new(18., 650.);
const PERIOD_YEAR: TextStyle = TextStyle::new(22., 450.);
const PERIOD_YEAR_TIGHT: TextStyle = TextStyle::new(18., 450.);
pub(super) const EVENT_TITLE: TextStyle = TextStyle::new(12.5, 620.).lh(16.);
pub(super) const EVENT_TIME: TextStyle = TextStyle::new(11.5, 500.).features("'tnum' 1");

pub(super) fn clock(e: &Appointment) -> String {
    match e.when {
        When::AllDay { .. } => L::AllDay.get().into(),
        When::Timed { start, end } => format!(
            "{}–{}",
            start.with_timezone(&Local).format("%H:%M"),
            end.with_timezone(&Local).format("%H:%M")
        ),
    }
}
pub(super) fn tint(source: Option<Uuid>, p: Palette) -> Color {
    source.map(account_tint).unwrap_or(p.accent)
}
pub(super) fn collection_name(collection: &CalendarCollection) -> &str {
    if collection.name.is_empty() {
        L::UnnamedCalendar.get()
    } else {
        &collection.name
    }
}

pub(super) fn collection_color(account: Uuid, collection: &CalendarCollection) -> Color {
    collection
        .color
        .as_deref()
        .and_then(rune::color::hex)
        .map(|color| color.alpha(1.))
        .unwrap_or_else(|| {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut hash = DefaultHasher::new();
            (account, &collection.id).hash(&mut hash);
            rune::oklch(0.65, 0.12, (hash.finish() % 360) as f32)
        })
}

pub(super) fn calendar_name<'a>(s: &'a State, source: Option<Uuid>, e: &Appointment) -> &'a str {
    if let Some(collection) = s.calendar.collection(source, e) {
        return collection_name(collection);
    }
    s.accounts
        .iter()
        .find(|a| Some(a.id) == source)
        .map_or(L::LocalCalendar.get(), |a| &a.email)
}

/// The first visible tag colors an appointment; untagged ones use their calendar's color.
pub(super) fn event_color(s: &State, source: Option<Uuid>, e: &Appointment, p: Palette) -> Color {
    s.shown_tags(&TagTarget::appointment(source, &e.id))
        .into_iter()
        .find(|t| !s.calendar.preferences.hidden_tags.contains(&t.id))
        .map_or_else(
            || {
                source
                    .and_then(|id| {
                        s.calendar
                            .collection(source, e)
                            .map(|calendar| collection_color(id, calendar))
                    })
                    .unwrap_or_else(|| tint(source, p))
            },
            |t| tag_color(t.color, p),
        )
}
/// The soft surface behind an appointment.
pub(super) fn event_fill(color: Color, p: Palette) -> Color {
    card_inks(color, p, false).fill
}

/// The colors of an appointment card: a pastel mix of its calendar or tag color into the page,
/// a strong tint for its title and a lighter one for its time. A past appointment fades
/// toward the page so the rest of the day stands out.
#[derive(Clone, Copy)]
pub(super) struct CardInks {
    pub fill: Color,
    pub hover: Color,
    pub title: Color,
    pub time: Color,
}

pub(super) fn card_inks(color: Color, p: Palette, past: bool) -> CardInks {
    let dark = dark(p);
    // Colors mix in linear light, where a little of a bright color goes a long way on a dark
    // page, so dark themes take far less of it.
    let (fill, hover) = if dark { (0.055, 0.1) } else { (0.2, 0.28) };
    let title = tinted_ink(color, p);
    let time = color.mix(p.ink, if dark { 0.25 } else { 0.3 });
    if past {
        return CardInks {
            fill: p.bg.mix(color, fill * 0.45),
            hover: p.bg.mix(color, hover * 0.6),
            title: title.mix(p.bg, 0.38),
            time: time.mix(p.bg, 0.45),
        };
    }
    CardInks {
        fill: p.bg.mix(color, fill),
        hover: p.bg.mix(color, hover),
        title,
        time,
    }
}

/// Whether an appointment is over: a timed one has ended, an all-day one's last day is gone.
pub(super) fn is_past(e: &Appointment) -> bool {
    match e.when {
        When::Timed { end, .. } => end <= chrono::Utc::now(),
        When::AllDay { end, .. } => end <= Local::now().date_naive(),
    }
}

pub(super) fn title_of(e: &Appointment) -> &str {
    if e.title.trim().is_empty() {
        L::NoSubject.get()
    } else {
        &e.title
    }
}
/// What a conferencing service is called: its own name, or "Online meeting".
pub(super) fn service_name(service: MeetingService) -> &'static str {
    match service {
        MeetingService::GoogleMeet => "Google Meet",
        MeetingService::Zoom => "Zoom",
        MeetingService::Teams => "Microsoft Teams",
        MeetingService::Webex => "Webex",
        MeetingService::Jitsi => "Jitsi Meet",
        MeetingService::Whereby => "Whereby",
        MeetingService::FaceTime => "FaceTime",
        MeetingService::GoTo => "GoTo Meeting",
        MeetingService::BigBlueButton => "BigBlueButton",
        MeetingService::Discord => "Discord",
        MeetingService::Other => L::OnlineMeeting.get(),
    }
}
/// Where an appointment happens, in a line: its place, or the service it is joined on when
/// its location is only the meeting link.
pub(super) fn where_of(e: &Appointment) -> String {
    let place = e.place();
    if !place.is_empty() {
        return place;
    }
    e.meeting_link()
        .map(|link| service_name(link.service).to_owned())
        .unwrap_or_default()
}
/// The spoken and tooltip description: title, time, place and tags.
pub(super) fn event_hint(s: &State, source: Option<Uuid>, e: &Appointment) -> String {
    let mut hint = format!("{} · {}", title_of(e), clock(e));
    let place = where_of(e);
    if !place.is_empty() {
        hint = format!("{hint} · {place}");
    }
    if let Some(collection) = s.calendar.collection(source, e) {
        hint = format!("{hint} · {}", collection_name(collection));
    }
    for tag in s.shown_tags(&TagTarget::appointment(source, &e.id)) {
        hint = format!("{hint} · {}", tag.name);
    }
    hint
}
pub(super) fn event_key(source: Option<Uuid>, e: &Appointment, day: NaiveDate) -> String {
    format!("event-{}-{}-{day}", source.unwrap_or_default(), e.id)
}
fn open_event(source: Option<Uuid>, event: Appointment) -> impl Fn(&mut State) + 'static {
    move |s| {
        s.calendar.detail = Some((source, event.clone()));
        s.calendar.show_sidebar = false;
    }
}
/// An appointment in lists: a pastel card with its title and time.
pub(super) fn event_link(
    s: &State,
    p: Palette,
    source: Option<Uuid>,
    e: &Appointment,
    day: NaiveDate,
) -> El {
    let color = event_color(s, source, e, p);
    let mut when = clock(e);
    let place = where_of(e);
    if !place.is_empty() {
        when = format!("{when} · {place}");
    }
    let inks = card_inks(color, p, is_past(e));
    press(
        row()
            .w_full()
            .radius(8.)
            .fill(inks.fill)
            .hover(inks.hover)
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .px(12.)
                    .py(8.)
                    .gap(2.)
                    .child(label(title_of(e), NAV_ON, inks.title).wrap())
                    .child(label(when, EVENT_TIME, inks.time).wrap()),
            ),
        event_key(source, e, day),
        &event_hint(s, source, e),
        open_event(source, e.clone()),
    )
}

fn open_new_event(s: &mut State) {
    s.calendar.editor = Some(EventForm::new(s.calendar.date));
    s.calendar.detail = None;
    s.notice.clear();
}

/// Header widths the layout settled on.
#[derive(Clone, Copy)]
struct Fit {
    compact: bool,
    tight: bool,
    /// The left navigator is on screen, so its button is not.
    navigator: bool,
    /// The month's day panel can be shown at this width.
    panel: bool,
    /// Everything fits on one line; otherwise the controls take a second line.
    single_line: bool,
    /// The single line has room to spare, for a day's full month name.
    roomy: bool,
    time_grid: bool,
}

/// The period's title in two parts: the dates in ink and the year after them, quieter, as
/// "Mon 14 December, 2026" or "14 – 20 December, 2026". A year view is only its year.
pub(super) fn period_title(c: &super::Calendar, tight: bool) -> (String, Option<String>) {
    let locale = calendar_locale();
    let year = |d: NaiveDate| Some(d.format("%Y").to_string());
    match c.period {
        Period::Year => (c.date.format("%Y").to_string(), None),
        Period::Month => (
            c.date.format_localized("%B", locale).to_string(),
            year(c.date),
        ),
        Period::Day => (
            format!(
                "{},",
                c.date
                    .format_localized(if tight { "%a %-d %b" } else { "%a %-d %B" }, locale)
            ),
            year(c.date),
        ),
        Period::Week => {
            let Some(range) = c.range() else {
                return (String::new(), year(c.date));
            };
            let start = range.start;
            let last = range.end.pred_opt().unwrap_or(start);
            let first = if start.year() != last.year() {
                "%-d %b %Y"
            } else if start.month() != last.month() {
                "%-d %b"
            } else {
                "%-d"
            };
            let end = "%-d %b";
            (
                format!(
                    "{} – {},",
                    start.format_localized(first, locale),
                    last.format_localized(end, locale)
                ),
                year(last),
            )
        }
    }
}

/// The Day, Week, Month and Year switch.
fn period_switch(s: &State, p: Palette, tight: bool) -> El {
    let c = &s.calendar;
    let mut modes = row()
        .key("calendar-modes")
        .role("radiogroup")
        .label(L::Calendar.get())
        .gap(2.)
        .padding(3.)
        .radius(10.)
        .fill(p.bg.mix(p.side, 0.7))
        .border(1., p.rule)
        .focus_group();
    for (period, key, title) in [
        (Period::Day, "day", L::Day),
        (Period::Week, "week", L::Week),
        (Period::Month, "month", L::Month),
        (Period::Year, "year", L::Year),
    ] {
        let active = c.period == period;
        modes = modes.child(
            press(
                row()
                    .h(28.)
                    .px(if tight { 7. } else { 10. })
                    .center()
                    .radius(7.)
                    .fill(if active { p.card } else { Color::TRANSPARENT })
                    .border(1., if active { p.line } else { Color::TRANSPARENT })
                    .shadow(
                        if active { 1. } else { 0. },
                        if active { 3. } else { 0. },
                        Color::BLACK.alpha(if active { 0.08 } else { 0. }),
                    )
                    .hover(if active { p.card } else { p.hover })
                    .child(label(
                        title.get(),
                        if active { SWITCH_ON } else { SWITCH },
                        if active { p.ink } else { p.muted },
                    )),
                format!("view-{key}"),
                title.get(),
                move |s| s.visit_calendar(s.calendar.date, period),
            )
            .role("radio")
            .checked(active),
        );
    }
    modes
}

const SWITCH: TextStyle = TextStyle::new(13., 500.);
const SWITCH_ON: TextStyle = TextStyle::new(13., 600.);

fn header(s: &State, p: Palette, fit: Fit) -> El {
    let c = &s.calendar;
    let Fit { compact, tight, .. } = fit;
    // A day's full month name only when the toolbar has room for it; a tight window leaves a
    // day's or week's year to the navigator.
    let (dates, year) = period_title(c, tight || !fit.roomy);
    let (dates, year) = match (tight, c.period, year) {
        (true, Period::Day | Period::Week, Some(_)) => {
            (dates.trim_end_matches(',').to_owned(), None)
        }
        (_, _, year) => (dates, year),
    };
    let count = c.shown(&s.tags.book);
    let count = if count == 1 {
        L::OneEvent.get().to_owned()
    } else {
        L::EventCount.get().replace("{count}", &count.to_string())
    };
    let full = match &year {
        Some(year) => format!("{dates} {year}"),
        None => dates.clone(),
    };
    // The count of appointments in view rides along in the title's tooltip and name, so the
    // toolbar stays calm.
    let summary = format!("{full} · {count}");
    let (title_style, year_style) = if tight {
        (PERIOD_TITLE_TIGHT, PERIOD_YEAR_TIGHT)
    } else {
        (PERIOD_TITLE, PERIOD_YEAR)
    };
    let title = row()
        .key("calendar-title")
        .role("heading")
        .label(&summary)
        .help(summary)
        .min_w(0.)
        .shrink()
        .gap(7.)
        .items_end()
        .child(
            label(&dates, title_style, p.ink)
                .min_w(0.)
                .shrink()
                .truncate()
                .a11y_hidden(),
        )
        .children(year.map(|year| {
            label(year, year_style, p.faint)
                .key("calendar-title-year")
                .a11y_hidden()
        }));
    let timed = fit.time_grid;
    let today = if tight {
        outlined_glyph_button(p, "today", L::Today, &TODAY, 32., |s| {
            s.visit_calendar(Local::now().date_naive(), s.calendar.period)
        })
    } else {
        button(p, "today", L::Today, false, |s| {
            s.visit_calendar(Local::now().date_naive(), s.calendar.period)
        })
    };
    let nav = row()
        .key("calendar-steps")
        .gap(6.)
        .center_y()
        .child(outlined_glyph_button(
            p,
            "prev-month",
            L::Previous,
            &PREV,
            32.,
            |s| s.shift_calendar(false),
        ))
        .child(outlined_glyph_button(
            p,
            "next-month",
            L::Next,
            &ARROW,
            32.,
            |s| s.shift_calendar(true),
        ))
        .child(el().w(1.).h(20.).mx(4.).fill(p.line))
        .child(today)
        // A tight window keeps the zoom beside the steps so the second line has room for the
        // period switch.
        .children((timed && tight).then(|| super::timeline::zoom_controls(s, p)));
    let mut tools = row()
        .key("calendar-tools")
        .gap(2.)
        .center_y()
        .children((timed && !tight).then(|| super::timeline::zoom_controls(s, p)))
        .child(super::invites::trigger(s, p))
        .child(icon_button(
            p,
            "calendar-options",
            L::CalendarPreferences,
            &OPTIONS,
            |s| {
                s.calendar.options = Some(s.calendar.preferences.clone());
                s.notice.clear();
            },
        ));
    // The panel closes from its own corner; only a closed panel needs a way back here.
    if fit.panel && c.period == Period::Month && !c.show_agenda {
        tools = tools.child(
            icon_button(p, "toggle-day-panel", L::DayPanel, &PANEL, |s| {
                s.calendar.show_agenda = true
            })
            .expanded(false),
        );
    }
    let new = primary_icon_button(p, "new-event", L::NewEvent, &PLUS, open_new_event);
    let mut heading = row().center_y().gap(6.).min_w(0.);
    if !fit.navigator {
        heading = heading.child(
            icon_button(
                p,
                "show-calendar-sidebar",
                L::CalendarNavigator,
                &NAVIGATOR,
                |s| s.calendar.show_sidebar = true,
            )
            .expanded(false),
        );
    }
    heading = heading.child(title);
    if fit.single_line {
        return row()
            .w_full()
            .h(HEADER_H)
            .center_y()
            .gap(12.)
            .child(heading.shrink())
            .child(nav)
            .child(el().grow(1.))
            .child(tools)
            .child(new)
            .child(period_switch(s, p, tight));
    }
    col()
        .w_full()
        .gap(10.)
        .pt(if compact { 0. } else { 6. })
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(heading.shrink())
                .child(nav),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(if tight { 4. } else { 8. })
                .child(tools)
                .child(el().grow(1.))
                .child(new)
                .child(period_switch(s, p, tight)),
        )
}

/// The dialog's width when it stands beside a proposal.
const DIALOG_W: f32 = 440.;

/// The new-appointment and edit form over the calendar. A new appointment's dialog stands
/// beside the time it proposes on the grid, so the proposal stays in sight; otherwise it's
/// centred.
fn editor_modal(s: &State, p: Palette, form: &EventForm, left: Option<f32>) -> El {
    let scrim = crate::ui::appears_at_once(
        row()
            .key("event-dialog-scrim")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .padding(16.)
            .center_y()
            .fill(Color::BLACK.alpha(if left.is_some() { 0.12 } else { 0.3 })),
    );
    match left {
        Some(x) => scrim.pl(x).child(
            col()
                .w(DIALOG_W)
                .h_full()
                .center_y()
                .child(editor::view(s, p, form)),
        ),
        None => scrim.center().child(editor::view(s, p, form)),
    }
}

/// Where a new timed appointment's dialog starts, in points from the calendar's left edge:
/// beside the proposal's grid column, on whichever side has room. `None` centres it.
fn dialog_left(s: &State, form: &EventForm, layout: (f32, f32, f32)) -> Option<f32> {
    let c = &s.calendar;
    let (grid_left, content, main) = layout;
    if !form.is_new() || !matches!(c.period, Period::Day | Period::Week) || form.all_day {
        return None;
    }
    if c.period == Period::Week && content < 560. {
        return None;
    }
    use super::timeline::{GUTTER, SCROLLBAR};
    let day = form.preview()?.days().0;
    let range = c.range()?;
    let days: Vec<_> = range
        .start
        .iter_days()
        .take_while(|d| *d < range.end)
        .filter(|d| c.show_day(*d))
        .collect();
    let column = days.iter().position(|d| *d == day)?;
    let width = ((content - GUTTER - SCROLLBAR) / days.len() as f32).floor();
    let x0 = grid_left + GUTTER + column as f32 * width;
    let x1 = x0 + width;
    if x1 + 12. + DIALOG_W <= main - 12. {
        Some(x1 + 12.)
    } else if x0 - 12. - DIALOG_W >= 12. {
        Some(x0 - 12. - DIALOG_W)
    } else {
        None
    }
}

/// The widest the appointment details grow.
const DETAIL_WIDTH: f32 = 640.;

/// An appointment's details, centred over the calendar; a click outside closes them.
fn detail_modal(
    s: &State,
    p: Palette,
    (source, event): (Option<mail_core::Uuid>, &Appointment),
    width: f32,
) -> El {
    // The scrim's padding, then the card's own.
    let content = (width - 48.).min(DETAIL_WIDTH) - 48.;
    backdrop(if dark(p) { 0.45 } else { 0.18 })
        .backdrop_blur(3.)
        .key("event-details-scrim")
        .padding(24.)
        .child(
            scroll(super::details::view(s, p, source, event, content))
                .key("event-details")
                .role("dialog")
                .label(title_of(event))
                .w_full()
                .max_w(DETAIL_WIDTH)
                .radius(16.)
                .shadow(12., 40., Color::BLACK.alpha(0.24))
                .light_dismiss(|s: &mut State| {
                    s.calendar.detail = None;
                    s.calendar.delete_prompt = None;
                    s.notice.clear();
                })
                .modal_scope("window")
                .focus_return("calendar-view"),
        )
}

pub fn view(s: &State, p: Palette, width: f32) -> El {
    let c = &s.calendar;
    // The context rail takes the window's right edge.
    let main = (width - 56.).max(0.);
    let compact = main < 664.;
    let tight = main < 464.;
    let month = c.period == Period::Month;
    let panel_fits = !compact && main >= 860.;
    let navigator = if month { main >= 1320. } else { main >= 940. };
    let panel = month && panel_fits && c.show_agenda;
    let pad = if compact { 10. } else { 20. };
    let content = main
        - if navigator { sidebar::WIDTH } else { 0. }
        - 2. * pad
        - if panel { agenda::WIDTH + 16. } else { 0. };
    let fit = Fit {
        compact,
        tight,
        navigator,
        panel: panel_fits,
        single_line: content >= 820.,
        roomy: content < 820. || content >= 940.,
        time_grid: c.period == Period::Day || (c.period == Period::Week && content >= 560.),
    };
    let mut shell = row()
        .key("calendar-shell")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(p.bg);
    if navigator {
        shell = shell.child(sidebar::view(s, p, false));
    } else if c.show_sidebar && c.editor.is_none() && c.detail.is_none() {
        return shell.child(sidebar::view(s, p, true));
    }
    let mut column = col()
        .key("calendar-view")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .gap(if compact { 10. } else { 6. })
        .child(header(s, p, fit));
    if c.pending > 0 {
        column = column.child(label(L::Working.get(), META, p.muted));
    }
    if !c.warnings.is_empty() {
        column = column.child(label(c.warnings.join(" · "), META, p.muted).wrap());
    }
    if !s.notice.is_empty() && c.options.is_none() && c.editor.is_none() && c.detail.is_none() {
        column = column.child(notice(s, p));
    }

    column = column.child(match c.period {
        Period::Month => month_grid(s, p, content, compact),
        Period::Year => year(s, p, content),
        Period::Week if !fit.time_grid => agenda(s, p),
        _ => super::timeline::view(s, p, content),
    });
    let body = row()
        .grow(1.)
        .min_w(0.)
        .h_full()
        .padding(pad)
        .pt(if compact { 10. } else { 8. })
        .gap(16.)
        .child(column)
        .children(panel.then(|| agenda::panel(s, p)));
    let mut shell = shell.child(body);
    if let Some(prefs) = &c.options {
        shell = shell.child(super::options::view(s, p, prefs));
    }
    if let Some(form) = &c.editor {
        let grid_left = if navigator { sidebar::WIDTH } else { 0. } + pad;
        let left = dialog_left(s, form, (grid_left, content, main));
        shell = shell.child(editor_modal(s, p, form, left));
        if let Some((field, picker)) = form.date_picker {
            shell =
                shell.child(
                    picker.view(c, p, field.label(), field.trigger(), move |s, action| {
                        let Some(f) = &mut s.calendar.editor else {
                            return;
                        };
                        match action {
                            super::picker::PickerAction::Pick(date) => f.pick_date(field, date),
                            super::picker::PickerAction::Page(month) => {
                                if let Some((_, picker)) = &mut f.date_picker {
                                    picker.show_month(month);
                                }
                            }
                            super::picker::PickerAction::Dismiss => f.date_picker = None,
                        }
                    }),
                );
        }
    } else if let Some((source, event)) = &c.detail {
        shell = shell.child(detail_modal(s, p, (*source, event), main));
    }
    shell
}

/// The day number, circled in the accent color for today.
pub(super) fn day_number(p: Palette, day: NaiveDate, ink: Color, size: f32) -> El {
    let today = day == Local::now().date_naive();
    let number = label(
        day.day().to_string(),
        TextStyle::new(12.5, if today { 700. } else { 550. }).features("'tnum' 1"),
        if today { p.on_accent } else { ink },
    );
    row()
        .min_w(if today { size } else { 0. })
        .h(size)
        .px(if today { 5. } else { 0. })
        .center()
        .radius(size / 2.)
        .fill(if today { p.accent } else { Color::TRANSPARENT })
        .child(number)
}

const MONTH_TOP: f32 = 34.;
const MONTH_LINE: f32 = 22.;
/// Lines a month cell shows before it summarises the rest as "N more".
const MONTH_LINES: usize = 3;

/// A timed appointment in a month cell: its start in the calendar's color, then its title.
fn month_item(
    s: &State,
    p: Palette,
    source: Option<mail_core::Uuid>,
    event: &Appointment,
    d: NaiveDate,
) -> El {
    let color = event_color(s, source, event, p);
    let time = match event.when {
        When::Timed { start, .. } if event.when.days().0 == d => {
            Some(start.with_timezone(&Local).format("%H:%M").to_string())
        }
        _ => None,
    };
    let open = event.clone();
    let inks = card_inks(color, p, is_past(event));
    press(
        row()
            .w_full()
            .h(MONTH_LINE - 3.)
            .px(6.)
            .gap(5.)
            .center_y()
            .radius(6.)
            .fill(inks.fill)
            .hover(inks.hover)
            .children(time.map(|t| label(t, MONTH_TIME, inks.time)))
            .child(
                label(title_of(event), MONTH_TEXT, inks.title)
                    .min_w(0.)
                    .shrink()
                    .truncate(),
            ),
        format!("month-{}", event_key(source, event, d)),
        &event_hint(s, source, event),
        open_event(source, open),
    )
    .help(event_hint(s, source, event))
}

const MONTH_TIME: TextStyle = TextStyle::new(11.5, 600.).features("'tnum' 1");
const MONTH_TEXT: TextStyle = TextStyle::new(12.5, 550.);

fn month_grid(s: &State, p: Palette, width: f32, compact: bool) -> El {
    let c = &s.calendar;
    let tags = &s.tags.book;
    let Some(range) = c.range() else { return col() };
    let cell_width = ((width - 6.) / 7.).max(1.);
    let mut grid = (if compact {
        col().min_h(300.).h(300.)
    } else {
        col().grow(1.).min_h(0.)
    })
    .key("calendar-month")
    .gap(1.)
    .fill(p.rule)
    .radius(10.)
    .clip_rounded(10.)
    .border(1., p.rule);
    let mut headers = row().gap(1.).fill(p.bg.mix(p.side, 0.6));
    for n in 0..7 {
        let d = range.start + Days::new(n);
        headers = headers.child(
            label(
                d.format_localized("%a", calendar_locale())
                    .to_string()
                    .trim_end_matches('.')
                    .to_owned(),
                TextStyle::new(12.5, 550.),
                p.muted,
            )
            .px(if compact { 4. } else { 10. })
            .py(9.)
            .w(0.)
            .grow(1.)
            .truncate(),
        );
    }
    grid = grid.child(headers);
    for w in 0..6 {
        let week: Vec<NaiveDate> = (0..7).map(|n| range.start + Days::new(w * 7 + n)).collect();
        let bars = if compact {
            vec![]
        } else {
            super::timeline::bars(c, tags, &week)
        };
        let mut days = row().w_full().h_full().gap(1.);
        for (n, &d) in week.iter().enumerate() {
            let outside = d.month() != c.date.month();
            let selected = d == c.date;
            let mut cell = col()
                .w(0.)
                .grow(1.)
                .h_full()
                .min_h(0.)
                .clip_rounded(0.)
                .padding(if compact { 3. } else { 4. })
                .gap(0.)
                .fill(if selected {
                    p.bg.mix(p.accent, if dark(p) { 0.07 } else { 0.05 })
                } else if outside {
                    p.bg.mix(p.side, 0.7)
                } else if d.weekday().num_days_from_monday() >= 5 {
                    p.bg.mix(p.ink, if dark(p) { 0.012 } else { 0.018 })
                } else {
                    p.bg
                })
                .hover(if selected {
                    p.bg.mix(p.accent, if dark(p) { 0.1 } else { 0.08 })
                } else {
                    p.hover
                })
                .child(
                    row()
                        .h(MONTH_TOP - 6.)
                        .px(4.)
                        .center_y()
                        .child(day_number(
                            p,
                            d,
                            if outside {
                                p.faint.mix(p.bg, 0.35)
                            } else {
                                p.ink
                            },
                            24.,
                        ))
                        .children(
                            s.reminders
                                .book
                                .items
                                .iter()
                                .any(|r| r.completed.is_none() && r.date == Some(d))
                                .then(|| {
                                    rune::icon(&REMINDERS, 14.)
                                        .color(p.accent)
                                        .help(L::Reminders.get())
                                        .ml(3.)
                                }),
                        ),
                );
            let mut summary = d
                .format_localized("%A, %-d %B", calendar_locale())
                .to_string();
            let covering: Vec<_> = bars
                .iter()
                .filter(|b| b.first <= n && n <= b.last)
                .collect();
            let lanes = covering.iter().map(|b| b.lane + 1).max().unwrap_or(0);
            let hidden_bars = covering.iter().filter(|b| b.lane >= MONTH_LINES).count();
            for bar in &covering {
                summary.push_str(" · ");
                summary.push_str(title_of(bar.event));
            }
            let mut events = c
                .day_events(d, tags)
                .filter(|(_, e)| compact || !matches!(e.when, When::AllDay { .. }));
            if compact {
                let mut marks = row().gap(2.).px(3.);
                for (src, event) in events.by_ref().take(3) {
                    summary.push_str(" · ");
                    summary.push_str(title_of(event));
                    marks = marks.child(dot(event_color(s, *src, event, p), 5.));
                }
                cell = cell.child(marks);
            } else {
                cell = cell.child(el().h(lanes.min(MONTH_LINES) as f32 * MONTH_LINE));
                for (source, event) in events.by_ref().take(MONTH_LINES.saturating_sub(lanes)) {
                    summary.push_str(" · ");
                    summary.push_str(title_of(event));
                    cell = cell.child(month_item(s, p, *source, event, d));
                }
            }
            let rest = events.count() + hidden_bars;
            // A compact cell's dots already say it holds more than fits.
            if rest > 0 && !compact {
                cell = cell.child(
                    label(format!("{rest} {}", L::MoreEvents.get()), META, p.muted)
                        .key(format!("month-more-{d}"))
                        .px(6.)
                        .pt(2.),
                );
            }
            days = days.child(
                press(cell, format!("day-{d}"), &summary, move |s| {
                    s.visit_calendar(d, Period::Month)
                })
                .on_double_press(move |s: &mut State| s.visit_calendar(d, Period::Day))
                .focus_selected(selected)
                .help(summary),
            );
        }
        let mut week_row = col().w_full().grow(1.).min_h(0.).child(days);
        for bar in bars.iter().filter(|b| b.lane < MONTH_LINES) {
            let color = event_color(s, bar.source, bar.event, p);
            let first = bar.first as f32;
            let span = (bar.last - bar.first + 1) as f32;
            let open = bar.event.clone();
            let source = bar.source;
            let inks = card_inks(color, p, is_past(bar.event));
            week_row = week_row.child(
                press(
                    row()
                        .px(8.)
                        .center_y()
                        .radius(6.)
                        .fill(inks.fill)
                        .hover(inks.hover)
                        .child(
                            label(title_of(bar.event), MONTH_TEXT, inks.title)
                                .min_w(0.)
                                .shrink()
                                .truncate(),
                        ),
                    format!("month-{}", event_key(source, bar.event, week[bar.first])),
                    &event_hint(s, source, bar.event),
                    open_event(source, open),
                )
                .help(event_hint(s, source, bar.event))
                .absolute(
                    first * (cell_width + 1.) + 6.,
                    MONTH_TOP + bar.lane as f32 * MONTH_LINE,
                )
                .size((span * (cell_width + 1.) - 13.).max(1.), MONTH_LINE - 3.),
            );
        }
        grid = grid.child(week_row);
    }
    if !compact {
        return grid;
    }
    scroll(
        col()
            .w_full()
            .gap(16.)
            .child(grid)
            .child(super::agenda::day(
                s,
                p,
                c.date,
                (width - 4.).max(1.),
                false,
            )),
    )
    .grow(1.)
}

/// A narrow week: each day with its appointments, separated by hairlines.
fn agenda(s: &State, p: Palette) -> El {
    let c = &s.calendar;
    let Some(range) = c.range() else { return col() };
    let mut days = col().w_full();
    let today = Local::now().date_naive();
    for n in 0..(range.end - range.start).num_days() {
        let d = range.start + Days::new(n as u64);
        if !c.show_day(d) {
            continue;
        }
        let title = d
            .format_localized("%A, %-d %B", calendar_locale())
            .to_string();
        let mut day = col()
            .w_full()
            .py(10.)
            .gap(6.)
            .border_sides([0., 0., 1., 0.], p.rule)
            .child(press(
                row()
                    .gap(8.)
                    .center_y()
                    .child(day_number(p, d, p.ink, 24.))
                    .child(label(
                        d.format_localized("%A", calendar_locale()).to_string(),
                        STRONG,
                        if d == today { p.accent } else { p.ink },
                    )),
                format!("day-{d}"),
                &title,
                move |s| s.visit_calendar(d, Period::Day),
            ));
        let mut events = c.day_events(d, &s.tags.book).peekable();
        if events.peek().is_none() {
            day = day.child(label(L::NoEvents.get(), META, p.faint).pl(32.));
        }
        for (src, event) in events {
            day = day.child(event_link(s, p, *src, event, d));
        }
        for reminder in s
            .reminders
            .book
            .items
            .iter()
            .filter(|r| r.date == Some(d) && r.completed.is_none())
        {
            day = day.child(crate::reminders::agenda_item(s, p, reminder));
        }
        days = days.child(day);
    }
    scroll(days).grow(1.)
}

fn year(s: &State, p: Palette, width: f32) -> El {
    let c = &s.calendar;
    let Some(range) = c.range() else {
        return col();
    };
    let mut occupied = std::collections::BTreeSet::new();
    for (source, event) in &c.events {
        if !c.visible(&s.tags.book, *source, event) {
            continue;
        }
        let (start, end) = event.when.days();
        let mut day = start.max(range.start);
        let end = end.min(range.end);
        while day < end {
            occupied.insert(day);
            let Some(next) = day.succ_opt() else { break };
            day = next;
        }
    }
    let columns = if width < 520. {
        2
    } else if width < 800. {
        3
    } else {
        4
    };
    let mut grid = col().gap(12.);
    let mut line = row().gap(12.);
    let today = Local::now().date_naive();
    let dark = dark(p);
    for m in 1..=12 {
        let Some(first) = NaiveDate::from_ymd_opt(c.date.year(), m, 1) else {
            continue;
        };
        let current = first.month() == today.month() && first.year() == today.year();
        let mut card = col()
            .key(format!("year-month-{m}"))
            .w(0.)
            .grow(1.)
            .gap(2.)
            .padding(12.)
            .radius(12.)
            .border(
                1.,
                if current {
                    p.bg.mix(p.accent, 0.35)
                } else {
                    p.rule
                },
            )
            .fill(p.bg);
        let month = first.format_localized("%B", calendar_locale()).to_string();
        card = card.child(press(
            label(
                &month,
                STRONG,
                if current {
                    tinted_ink(p.accent, p)
                } else {
                    p.ink
                },
            )
            .pb(6.),
            format!("month-{m}"),
            &month,
            move |s| s.visit_calendar(first, Period::Month),
        ));
        let Some(start) = c.week_start(first) else {
            continue;
        };
        let mut initials = row().a11y_hidden();
        for n in 0..7 {
            let name = (start + Days::new(n))
                .format_localized("%a", calendar_locale())
                .to_string()
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            initials = initials.child(
                row()
                    .w(0.)
                    .grow(1.)
                    .h(18.)
                    .center()
                    .child(label(name, CAPTION, p.faint)),
            );
        }
        card = card.child(initials);
        for week in 0..6 {
            let mut weekrow = row();
            for n in 0..7 {
                let d = start + Days::new(week * 7 + n);
                let has = occupied.contains(&d);
                let inside = d.month() == m;
                let cell = row()
                    .w(0.)
                    .grow(1.)
                    .h(22.)
                    .center()
                    .radius(6.)
                    .fill(if !inside {
                        Color::TRANSPARENT
                    } else if d == today {
                        p.accent
                    } else if has {
                        p.bg.mix(p.accent, if dark { 0.09 } else { 0.15 })
                    } else {
                        Color::TRANSPARENT
                    });
                weekrow = weekrow.child(if inside {
                    press(
                        cell.hover(if d == today { p.accent } else { p.hover })
                            .child(label(
                                d.day().to_string(),
                                FIGURE,
                                if d == today {
                                    p.on_accent
                                } else if has {
                                    tinted_ink(p.accent, p)
                                } else {
                                    p.ink
                                },
                            )),
                        format!("year-day-{d}"),
                        &d.format_localized("%A, %-d %B %Y", calendar_locale())
                            .to_string(),
                        move |s| s.visit_calendar(d, Period::Day),
                    )
                } else {
                    cell.child(label(d.day().to_string(), FIGURE, p.faint.mix(p.bg, 0.4)))
                });
            }
            card = card.child(weekrow);
        }
        line = line.child(card);
        if m % columns == 0 {
            grid = grid.child(line);
            line = row().gap(12.);
        }
    }
    scroll(grid).grow(1.)
}
