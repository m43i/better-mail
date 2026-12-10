mod actions;
mod details;
mod options;
pub(crate) mod picker;
mod sidebar;
mod timeline;
mod views;
pub use views::view;
mod editor;
use crate::{
    i18n::Label as L,
    state::{Screen, State},
};
use chrono::{Datelike, Days, Local, Months, NaiveDate};
pub use editor::EventForm;
use mail_core::{
    Uuid,
    calendar::{Appointment, DateRange},
};
use mail_engine::{
    CalendarPreferences, Engine, WeekStart,
    tags::{TagBook, TagTarget},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
    Year,
}
pub struct Calendar {
    pub date: NaiveDate,
    pub period: Period,
    pub preferences: CalendarPreferences,
    options: Option<CalendarPreferences>,
    pub events: Vec<(Option<Uuid>, Appointment)>,
    pub local_records: std::collections::HashMap<String, mail_engine::LocalAppointment>,
    pub delete_prompt: Option<(Option<Uuid>, String)>,
    pub editor: Option<EventForm>,
    pub detail: Option<(Option<Uuid>, Appointment)>,
    choosing_destination: Option<String>,
    reconnect_calendar: Option<Uuid>,
    /// Narrow windows show the date navigator in place of the grid.
    pub show_sidebar: bool,
    /// First day of the month the navigator shows when it differs from the selected date's.
    navigator: Option<NaiveDate>,
    request: u64,
    pending: usize,
    warnings: Vec<String>,
}
impl Default for Calendar {
    fn default() -> Self {
        Self {
            date: Local::now().date_naive(),
            period: Period::Month,
            preferences: CalendarPreferences::default(),
            options: None,
            events: vec![],
            local_records: Default::default(),
            delete_prompt: None,
            editor: None,
            detail: None,
            choosing_destination: None,
            reconnect_calendar: None,
            show_sidebar: false,
            navigator: None,
            request: 0,
            pending: 0,
            warnings: vec![],
        }
    }
}
impl Calendar {
    pub fn message_date(&self, date: chrono::DateTime<chrono::Utc>) -> String {
        let date = date.with_timezone(&Local);
        let today = Local::now().date_naive();
        date.format_localized(
            if date.date_naive() == today {
                "%H:%M"
            } else if date.year() == today.year() {
                "%e %b"
            } else {
                "%x"
            },
            crate::i18n::calendar_locale(),
        )
        .to_string()
    }
    pub fn range(&self) -> Option<DateRange> {
        let d = self.date;
        let month = d.with_day(1)?;
        let (start, days) = match self.period {
            Period::Year => {
                let start = month.with_month(1)?;
                return Some(DateRange {
                    start,
                    end: start.checked_add_months(Months::new(12))?,
                });
            }
            Period::Month => (self.week_start(month)?, 42),
            Period::Week => (self.week_start(d)?, 7),
            Period::Day => (d, 1),
        };
        Some(DateRange {
            start,
            end: start.checked_add_days(Days::new(days))?,
        })
    }
    fn week_start(&self, date: NaiveDate) -> Option<NaiveDate> {
        let offset = match self.preferences.week_start {
            WeekStart::Monday => date.weekday().num_days_from_monday(),
            WeekStart::Sunday => date.weekday().num_days_from_sunday(),
        };
        date.checked_sub_days(Days::new(offset.into()))
    }

    fn show_day(&self, day: NaiveDate) -> bool {
        self.period != Period::Week
            || self.preferences.show_weekends
            || day.weekday().num_days_from_monday() < 5
    }
    /// Hidden calendars stay out of view, as do appointments whose tags are all hidden.
    pub fn visible(&self, tags: &TagBook, source: Option<Uuid>, event: &Appointment) -> bool {
        if self.preferences.hidden_sources.contains(&source) {
            return false;
        }
        let on = tags.on(&TagTarget::appointment(source, &event.id));
        on.is_empty()
            || on
                .iter()
                .any(|t| !self.preferences.hidden_tags.contains(&t.id))
    }
    fn day_events<'a>(
        &'a self,
        day: NaiveDate,
        tags: &'a TagBook,
    ) -> impl Iterator<Item = &'a (Option<Uuid>, Appointment)> {
        self.events.iter().filter(move |(source, e)| {
            let (a, b) = e.when.days();
            day >= a && day < b && self.visible(tags, *source, e)
        })
    }
}
impl State {
    pub fn visit_calendar(&mut self, day: NaiveDate, period: Period) {
        let before = self.calendar.range();
        let entering = self.screen != Screen::Calendar;
        self.screen = Screen::Calendar;
        self.calendar.date = day;
        self.calendar.period = period;
        self.calendar.navigator = None;
        self.calendar.detail = None;
        self.calendar.delete_prompt = None;
        if entering || before != self.calendar.range() {
            self.reload_calendar();
        }
    }
    pub fn shift_calendar(&mut self, forward: bool) {
        let c = &self.calendar;
        let date = match c.period {
            Period::Month | Period::Year => {
                let n = Months::new(if c.period == Period::Month { 1 } else { 12 });
                if forward {
                    c.date.checked_add_months(n)
                } else {
                    c.date.checked_sub_months(n)
                }
            }
            Period::Day | Period::Week => {
                let n = Days::new(if c.period == Period::Day { 1 } else { 7 });
                if forward {
                    c.date.checked_add_days(n)
                } else {
                    c.date.checked_sub_days(n)
                }
            }
        };
        if let Some(date) = date {
            self.visit_calendar(date, c.period);
        }
    }
    pub fn reload_calendar(&mut self) {
        let (Some(handle), Some(range)) = (self.handle.clone(), self.calendar.range()) else {
            return;
        };
        self.calendar.request = self.calendar.request.wrapping_add(1);
        let request = self.calendar.request;
        let sources = std::iter::once((None, L::LocalCalendar.get().to_owned()))
            .chain(
                self.accounts
                    .iter()
                    .filter(|a| mail_engine::has_calendar(&a.provider))
                    .map(|a| (Some(a.id), a.email.clone())),
            )
            .filter(|(source, _)| !self.calendar.preferences.hidden_sources.contains(source))
            .collect::<Vec<_>>();
        self.calendar.pending = sources.len();
        self.calendar.warnings.clear();
        self.calendar
            .events
            .retain(|(_, event)| range.contains(event));
        for (account, name) in sources {
            let handle = handle.clone();
            std::thread::spawn(move || {
                let result = Engine::open().and_then(|mut e| match account {
                    Some(id) => e
                        .appointments(id, range)
                        .map(|s| (s.value, s.warning, None)),
                    None => e
                        .local_agenda(range)
                        .map(|v| (v.events, None, Some(v.records))),
                });
                handle.update(move |s, _| {
                    let c = &mut s.calendar;
                    if c.request != request {
                        return;
                    }
                    c.pending = c.pending.saturating_sub(1);
                    match result {
                        Ok((rows, warning, local)) => {
                            if let Some(records) = local {
                                c.local_records = records;
                            }
                            c.events.retain(|(source, _)| *source != account);
                            c.events.extend(rows.into_iter().map(|r| (account, r)));
                            c.events.sort_by_cached_key(|(_, e)| match e.when {
                                mail_core::calendar::When::AllDay { start, .. } => (start, None),
                                mail_core::calendar::When::Timed { start, .. } => {
                                    (start.with_timezone(&Local).date_naive(), Some(start))
                                }
                            });
                            if let Some(w) = warning {
                                c.warnings.push(format!("{name} · {w}"));
                            }
                        }
                        Err(err) => c.warnings.push(format!("{name} · {err}")),
                    }
                });
            });
        }
    }
}
impl State {
    /// Saves a visibility change made outside the options dialog.
    pub fn change_calendar_preferences(&mut self, change: impl FnOnce(&mut CalendarPreferences)) {
        let mut prefs = self.calendar.preferences.clone();
        change(&mut prefs);
        let apply = |s: &mut State, prefs: CalendarPreferences| {
            let reload = s.calendar.preferences.hidden_sources != prefs.hidden_sources;
            s.calendar.preferences = prefs;
            if reload {
                s.reload_calendar();
            }
        };
        if self.handle.is_none() {
            apply(self, prefs);
            return;
        }
        self.run(
            L::Working,
            move |e| {
                e.set_calendar_preferences(&prefs)?;
                Ok(prefs)
            },
            apply,
        );
    }
}
impl State {
    /// Calendar shortcuts on the grid: T today, D/W/M/Y periods, J/K next and previous,
    /// Ctrl or Cmd+N a new appointment. Dialogs and forms keep their keys.
    pub fn calendar_key(&mut self, event: &rune::KeyEvent) -> bool {
        use rune::Key;
        let c = &self.calendar;
        if c.editor.is_some()
            || c.detail.is_some()
            || c.options.is_some()
            || self.tags.editor.is_some()
            || self.busy.is_some()
        {
            return false;
        }
        match &event.key {
            Key::Command('n') => {
                self.calendar.editor = Some(EventForm::new(self.calendar.date));
                self.notice.clear();
            }
            Key::Text(t) if !event.mods.cmd && !event.mods.alt => {
                let period = self.calendar.period;
                match t.to_lowercase().as_str() {
                    "t" => self.visit_calendar(Local::now().date_naive(), period),
                    "d" => self.visit_calendar(self.calendar.date, Period::Day),
                    "w" => self.visit_calendar(self.calendar.date, Period::Week),
                    "m" => self.visit_calendar(self.calendar.date, Period::Month),
                    "y" => self.visit_calendar(self.calendar.date, Period::Year),
                    "j" | "n" => self.shift_calendar(true),
                    "k" | "p" => self.shift_calendar(false),
                    _ => return false,
                }
            }
            Key::Escape if self.calendar.show_sidebar => self.calendar.show_sidebar = false,
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests;
