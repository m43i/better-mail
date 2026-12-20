mod actions;
mod agenda;
mod details;
pub(crate) mod gesture;
pub(crate) mod invites;
mod native;
mod options;
pub(crate) mod overview;
pub(crate) mod picker;
mod place_map;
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
pub(crate) use editor::frequency_label;
use mail_core::{
    Uuid,
    calendar::{Appointment, CalendarAgenda, CalendarCollection, DateRange},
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
    pub(crate) native: native::Mirror,
    invites: invites::Inbox,
    pub date: NaiveDate,
    pub period: Period,
    pub preferences: CalendarPreferences,
    options: Option<CalendarPreferences>,
    pub events: Vec<(Option<Uuid>, Appointment)>,
    /// Today's appointments while the period in view leaves today out, loaded on their own so
    /// the sidebar can still list them.
    today: Vec<(Option<Uuid>, Appointment)>,
    pub(crate) collections: std::collections::BTreeMap<Uuid, Vec<CalendarCollection>>,
    /// The on-device records behind the period's appointments, keyed by series. Read them
    /// through [`Calendar::local_record`].
    pub local_records: LocalRecords,
    /// The on-device records behind `today`, replaced by today's own load.
    today_records: LocalRecords,
    pub delete_prompt: Option<(Option<Uuid>, String)>,
    pub editor: Option<EventForm>,
    pub detail: Option<(Option<Uuid>, Appointment)>,
    /// A drag on the day or week grid, while the pointer is down.
    pub gesture: Option<gesture::Gesture>,
    /// Narrows every view to appointments whose title or place contains the text.
    pub filter: rune::TextEdit,
    /// The month view's selected-day panel; on unless the person closed it.
    pub show_agenda: bool,
    /// The form whose calendar list is open.
    reconnect_calendar: Option<Uuid>,
    /// Narrow windows show the date navigator in place of the grid.
    pub show_sidebar: bool,
    /// First day of the month the navigator shows when it differs from the selected date's.
    navigator: Option<NaiveDate>,
    zoom: usize,
    time_offset: std::rc::Rc<std::cell::Cell<f32>>,
    request: u64,
    pending: usize,
    warnings: Vec<String>,
    /// Maps of appointment places, drawn on demand.
    maps: place_map::PlaceMaps,
}
impl Default for Calendar {
    fn default() -> Self {
        Self {
            date: Local::now().date_naive(),
            period: Period::Month,
            native: Default::default(),
            invites: Default::default(),
            preferences: CalendarPreferences::default(),
            options: None,
            events: vec![],
            today: vec![],
            collections: Default::default(),
            local_records: Default::default(),
            today_records: Default::default(),
            delete_prompt: None,
            editor: None,
            detail: None,
            gesture: None,
            filter: Default::default(),
            show_agenda: true,
            reconnect_calendar: None,
            show_sidebar: false,
            navigator: None,
            zoom: timeline::DEFAULT_ZOOM,
            time_offset: Default::default(),
            request: 0,
            pending: 0,
            warnings: vec![],
            maps: Default::default(),
        }
    }
}
impl Calendar {
    /// Removes one appointment from both the period's and today's appointments.
    pub(crate) fn forget(&mut self, account: Option<Uuid>, id: &str) {
        for list in [&mut self.events, &mut self.today] {
            list.retain(|(source, e)| *source != account || e.id != id);
        }
    }

    /// Drops every appointment of a removed account.
    pub(crate) fn forget_source(&mut self, account: Option<Uuid>) {
        for list in [&mut self.events, &mut self.today] {
            list.retain(|(source, _)| *source != account);
        }
    }

    /// The on-device record behind the appointment `id`, an occurrence's by its series.
    pub(crate) fn local_record(&self, id: &str) -> Option<&mail_engine::LocalAppointment> {
        let master = mail_engine::LocalAppointment::master_id(id);
        self.local_records
            .get(master)
            .or_else(|| self.today_records.get(master))
    }

    fn replace_today(&mut self, account: Option<Uuid>, rows: Vec<Appointment>) {
        self.refresh_detail(account, &rows);
        let today = today_range();
        self.today.retain(|(source, _)| *source != account);
        self.today.extend(
            rows.into_iter()
                .filter(|e| today.is_some_and(|day| day.contains(e)))
                .map(|e| (account, e)),
        );
    }

    /// Starts loading the period in view: appointments outside it go, except today's, which
    /// move apart while the period leaves today out. Returns the period's range and, in that
    /// case, today's range to load as well.
    fn begin_load(&mut self) -> Option<(DateRange, Option<DateRange>)> {
        let range = self.range()?;
        let day = today_range()?;
        let same = |a: &(Option<Uuid>, Appointment), b: &(Option<Uuid>, Appointment)| {
            a.0 == b.0 && a.1.id == b.1.id
        };
        // What the period showed of today is current; today's own load covers the rest.
        let mut today: Vec<_> = self
            .events
            .iter()
            .filter(|(_, e)| day.contains(e))
            .cloned()
            .collect();
        for kept in std::mem::take(&mut self.today) {
            if !today.iter().any(|shown| same(shown, &kept)) {
                today.push(kept);
            }
        }
        self.events.retain(|(_, e)| range.contains(e));
        let separate = !covers(range, day.start);
        if separate {
            self.today = today;
        } else {
            for kept in today {
                if !self.events.iter().any(|shown| same(shown, &kept)) {
                    self.events.push(kept);
                }
            }
        }
        // The on-device records move with their appointments, so each load replaces exactly
        // the records behind what it shows.
        let records = |rows: &[(Option<Uuid>, Appointment)]| -> LocalRecords {
            rows.iter()
                .filter(|(source, _)| source.is_none())
                .filter_map(|(_, e)| {
                    let id = mail_engine::LocalAppointment::master_id(&e.id);
                    Some((id.to_owned(), self.local_record(id)?.clone()))
                })
                .collect()
        };
        (self.local_records, self.today_records) = (records(&self.events), records(&self.today));
        Some((range, separate.then_some(day)))
    }

    /// Today's visible appointments, whichever period is in view.
    pub(crate) fn todays<'a>(
        &'a self,
        tags: &'a TagBook,
    ) -> impl Iterator<Item = &'a (Option<Uuid>, Appointment)> {
        self.on_today()
            .filter(move |(source, e)| self.visible(tags, *source, e))
    }

    /// Every loaded appointment of today, whichever period is in view.
    fn on_today(&self) -> impl Iterator<Item = &(Option<Uuid>, Appointment)> {
        let today = Local::now().date_naive();
        let list = if self.range().is_some_and(|range| covers(range, today)) {
            &self.events
        } else {
            &self.today
        };
        list.iter().filter(move |(_, e)| on_day(e, today))
    }

    /// Brings the open details up to date with freshly loaded rows, unless they are being edited.
    fn refresh_detail(&mut self, account: Option<Uuid>, rows: &[Appointment]) {
        if self.editor.is_none()
            && let Some((source, detail)) = &mut self.detail
            && *source == account
            && let Some(fresh) = rows.iter().find(|r| r.id == detail.id)
        {
            *detail = fresh.clone();
        }
    }

    fn replace_events(&mut self, account: Option<Uuid>, rows: Vec<Appointment>) {
        self.refresh_detail(account, &rows);
        self.events.retain(|(source, _)| *source != account);
        self.events.extend(rows.into_iter().map(|r| (account, r)));
        self.events.sort_by_cached_key(|(_, e)| match e.when {
            mail_core::calendar::When::AllDay { start, .. } => (start, None),
            mail_core::calendar::When::Timed { start, .. } => {
                (start.with_timezone(&Local).date_naive(), Some(start))
            }
        });
    }

    fn replace_agenda(&mut self, account: Option<Uuid>, agenda: CalendarAgenda) {
        if let Some(id) = account {
            self.collections.insert(id, agenda.collections);
        }
        self.replace_events(account, agenda.events);
    }

    fn collection(
        &self,
        account: Option<Uuid>,
        event: &Appointment,
    ) -> Option<&CalendarCollection> {
        let id = event.calendar_id.as_deref()?;
        self.collections
            .get(&account?)?
            .iter()
            .find(|calendar| calendar.id == id)
    }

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
        self.matches(event) && visible_in(&self.preferences, tags, source, event)
    }
    /// Whether the filter text appears in the appointment's title or place, ignoring case.
    pub fn matches(&self, event: &Appointment) -> bool {
        let needle = self.filter.text.trim();
        needle.is_empty() || {
            let needle = needle.to_lowercase();
            event.title.to_lowercase().contains(&needle)
                || event.location.to_lowercase().contains(&needle)
                || event
                    .scheduling
                    .organizer
                    .as_ref()
                    .is_some_and(|email| email.to_lowercase().contains(&needle))
                || event.scheduling.guests.iter().any(|g| {
                    g.name.to_lowercase().contains(&needle)
                        || g.email.to_lowercase().contains(&needle)
                })
        }
    }
    /// Visible appointments in the current range.
    pub fn shown(&self, tags: &TagBook) -> usize {
        let Some(range) = self.range() else { return 0 };
        self.events
            .iter()
            .filter(|(source, e)| range.contains(e) && self.visible(tags, *source, e))
            .count()
    }
    fn day_events<'a>(
        &'a self,
        day: NaiveDate,
        tags: &'a TagBook,
    ) -> impl Iterator<Item = &'a (Option<Uuid>, Appointment)> {
        self.events
            .iter()
            .filter(move |(source, e)| on_day(e, day) && self.visible(tags, *source, e))
    }
}
fn on_day(e: &Appointment, day: NaiveDate) -> bool {
    let (a, b) = e.when.days();
    day >= a && day < b
}
fn covers(range: DateRange, day: NaiveDate) -> bool {
    range.start <= day && day < range.end
}
fn today_range() -> Option<DateRange> {
    let start = Local::now().date_naive();
    Some(DateRange {
        start,
        end: start.succ_opt()?,
    })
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
        if entering {
            self.check_invitations(false);
        }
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
        let Some((range, today)) = self.calendar.begin_load() else {
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.calendar.request = self.calendar.request.wrapping_add(1);
        let request = self.calendar.request;
        let sources = std::iter::once((None, L::LocalCalendar.get().to_owned()))
            .chain(self.accounts.iter().map(|a| (Some(a.id), a.email.clone())))
            .filter(|(source, _)| !self.calendar.preferences.hidden_sources.contains(source))
            .collect::<Vec<_>>();
        self.calendar.pending = sources.len();
        self.calendar.warnings.clear();
        for (account, name) in sources {
            let handle = handle.clone();
            std::thread::spawn(move || {
                let current = move |s: &State| s.calendar.request == request;
                let mut engine = Engine::open();
                let result = match &mut engine {
                    Ok(e) => load_agenda(e, account, range, |agenda| {
                        handle.update_if(move |s, _| {
                            current(s) && {
                                s.calendar.replace_agenda(account, agenda);
                                true
                            }
                        });
                    }),
                    Err(err) => Err(err.to_string()),
                };
                handle.update(move |s, _| {
                    if !current(s) {
                        return;
                    }
                    let c = &mut s.calendar;
                    c.pending = c.pending.saturating_sub(1);
                    match result {
                        Ok((agenda, warning, local)) => {
                            if let Some(records) = local {
                                c.local_records = records;
                            }
                            c.replace_agenda(account, agenda);
                            if let Some(w) = warning {
                                c.warnings.push(format!("{name} · {w}"));
                            }
                        }
                        Err(err) => c.warnings.push(format!("{name} · {err}")),
                    }
                });
                // Today's appointments, for the sidebar, when the period leaves today out.
                let (Some(day), Ok(e)) = (today, &mut engine) else {
                    return;
                };
                let publish = |agenda: CalendarAgenda| {
                    handle.update_if(move |s, _| {
                        current(s) && {
                            s.calendar.replace_today(account, agenda.events);
                            true
                        }
                    });
                };
                if let Ok((agenda, _, local)) = load_agenda(e, account, day, publish) {
                    handle.update(move |s, _| {
                        if current(s) {
                            if let Some(records) = local {
                                s.calendar.today_records = records;
                            }
                            s.calendar.replace_today(account, agenda.events);
                        }
                    });
                }
            });
        }
    }
}

type LocalRecords = std::collections::HashMap<String, mail_engine::LocalAppointment>;

type Loaded = (CalendarAgenda, Option<String>, Option<LocalRecords>);

/// Loads one source's appointments in `range`, publishing the saved copy first for accounts.
fn load_agenda(
    engine: &mut Engine,
    account: Option<Uuid>,
    range: DateRange,
    publish: impl FnOnce(CalendarAgenda),
) -> Result<Loaded, String> {
    match account {
        Some(id) => engine
            .calendar_agenda_with_saved(id, range, |agenda| publish(agenda.clone()))
            .map(|s| (s.value, s.warning, None)),
        None => engine.local_agenda(range).map(|v| {
            (
                CalendarAgenda {
                    events: v.events,
                    ..Default::default()
                },
                None,
                Some(v.records),
            )
        }),
    }
    .map_err(|err| err.to_string())
}
impl State {
    /// Saves a visibility change made outside the options dialog.
    pub fn change_calendar_preferences(&mut self, change: impl FnOnce(&mut CalendarPreferences)) {
        let mut prefs = self.calendar.preferences.clone();
        change(&mut prefs);
        let apply = |s: &mut State, prefs: CalendarPreferences| {
            let reload = s.calendar.preferences.hidden_sources != prefs.hidden_sources;
            let publishing_changed =
                reload || s.calendar.preferences.hidden_collections != prefs.hidden_collections;
            s.calendar.preferences = prefs;
            if publishing_changed && s.calendar.preferences.publish_to_desktop {
                s.sync_native_calendar(true);
            }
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
        if c.invites.open {
            if event.key == Key::Escape {
                self.calendar.invites.open = false;
                return true;
            }
            return false;
        }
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

pub(crate) fn visible_in(
    preferences: &CalendarPreferences,
    tags: &TagBook,
    source: Option<Uuid>,
    event: &Appointment,
) -> bool {
    if preferences.hidden_sources.contains(&source)
        || source
            .is_some_and(|id| !preferences.collection_visible(id, event.calendar_id.as_deref()))
    {
        return false;
    }
    let on = tags.on(&TagTarget::appointment(source, &event.id));
    on.is_empty() || on.iter().any(|t| !preferences.hidden_tags.contains(&t.id))
}
