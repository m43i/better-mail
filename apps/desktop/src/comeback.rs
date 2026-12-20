//! When a conversation filed in Reply later or Set aside returns to the inbox: the menu that
//! asks for the time, and the check that returns the ones that are due.
use crate::{
    calendar::picker::DatePicker,
    i18n::{Label as L, calendar_locale},
    selection::Filing,
    state::{Screen, State},
    triage::Step,
};
use chrono::{
    DateTime, Datelike, Days, Duration, Local, NaiveDateTime, NaiveTime, Timelike, Weekday,
};
use mail_engine::{
    Engine,
    threads::{MessageKey, Pile, ThreadEdit},
};
use rune::{PointerPress, TextEdit};

/// What the open menu files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The conversation of a message.
    Message(MessageKey),
    /// The chosen rows of the list.
    Selection,
}

/// Where the menu opens.
#[derive(Clone, Debug)]
pub enum Anchor {
    /// Below the control with this key.
    Control(&'static str),
    /// At the pointer, giving the keyboard back to the element with this key.
    Point(PointerPress, String),
}

pub struct ReturnMenu {
    pub pile: Pile,
    pub target: Target,
    pub anchor: Anchor,
    /// Whether it asks for a date and time ([`State::return_time`]) instead of listing times.
    pub custom: bool,
}

/// The date and time the menu's form holds.
#[derive(Default)]
pub struct CustomTime {
    pub date: TextEdit,
    pub time: TextEdit,
    pub picker: Option<DatePicker>,
}

impl CustomTime {
    /// The typed moment in Unix milliseconds, while it is still to come.
    pub fn moment(&self) -> Option<i64> {
        let date = self.date.text.trim().parse::<chrono::NaiveDate>().ok()?;
        let time = NaiveTime::parse_from_str(self.time.text.trim(), "%H:%M").ok()?;
        millis(date.and_time(time)).filter(|at| *at > chrono::Utc::now().timestamp_millis())
    }
}

/// A local wall-clock time in Unix milliseconds. A time the clocks skip becomes the hour after.
fn millis(time: NaiveDateTime) -> Option<i64> {
    time.and_local_timezone(Local)
        .earliest()
        .or_else(|| {
            (time + Duration::hours(1))
                .and_local_timezone(Local)
                .earliest()
        })
        .map(|t| t.timestamp_millis())
}

/// The times the menu offers, soonest first. A day that another choice already names is left
/// out: the weekend from Friday on, and next week on Sunday.
fn presets(now: NaiveDateTime) -> Vec<(L, NaiveDateTime)> {
    let at = |days: u32, hour: u32| {
        now.date()
            .checked_add_days(Days::new(days.into()))?
            .and_hms_opt(hour, 0, 0)
    };
    let weekday = now.weekday().num_days_from_monday();
    let saturday = Weekday::Sat.num_days_from_monday();
    // At least three hours from now, on the full hour, while that is still this evening.
    let later = (now + Duration::hours(3)).hour() + u32::from(now.minute() > 0);
    let later = (now.hour() + 3 < 24 && later <= 21)
        .then(|| at(0, later))
        .flatten();
    [
        (L::LaterToday, later),
        (L::Tomorrow, at(1, 8)),
        (
            L::ThisWeekend,
            (weekday + 1 < saturday)
                .then(|| at(saturday - weekday, 9))
                .flatten(),
        ),
        (
            L::NextWeek,
            (weekday != 6).then(|| at(7 - weekday, 8)).flatten(),
        ),
    ]
    .into_iter()
    .filter_map(|(name, time)| Some((name, time?)))
    .collect()
}

/// The menu's times from now on, in Unix milliseconds.
pub fn choices() -> Vec<(L, i64)> {
    presets(Local::now().naive_local())
        .into_iter()
        .filter_map(|(name, time)| Some((name, millis(time)?)))
        .collect()
}

/// The moment one of the menu's choices stands for, beside its name.
pub fn time_of(name: L, at: i64) -> String {
    let format = match name {
        L::LaterToday | L::Tomorrow => "%H:%M",
        _ => "%a %H:%M",
    };
    DateTime::from_timestamp_millis(at)
        .map(|t| {
            t.with_timezone(&Local)
                .format_localized(format, calendar_locale())
                .to_string()
        })
        .unwrap_or_default()
}

/// A return time in few words: the clock time today, the day and time within a week, else the
/// date and time.
pub fn returns(at: i64) -> String {
    let Some(time) = DateTime::from_timestamp_millis(at).map(|t| t.with_timezone(&Local)) else {
        return String::new();
    };
    let today = Local::now().date_naive();
    let days = (time.date_naive() - today).num_days();
    let clock = time.format("%H:%M");
    match days {
        0 => clock.to_string(),
        1 => format!("{} {clock}", L::Tomorrow.get()),
        2..=6 => format!("{} {clock}", time.format_localized("%a", calendar_locale())),
        _ => format!(
            "{} {clock}",
            time.format_localized(
                if time.year() == today.year() {
                    "%-d %b"
                } else {
                    "%-d %b %Y"
                },
                calendar_locale()
            )
        ),
    }
}

/// Conversations that will return by themselves.
pub struct Waiting {
    pub count: usize,
    pub next: i64,
    /// Where the next one waits.
    pub pile: Pile,
}

impl State {
    pub fn open_return_menu(&mut self, pile: Pile, target: Target, anchor: Anchor) {
        self.return_menu = Some(ReturnMenu {
            pile,
            target,
            anchor,
            custom: false,
        });
    }

    /// Offers times for the message the reader shows or opens.
    pub fn file_open_message(&mut self, pile: Pile) {
        if let Some(key) = self.selected_key.clone() {
            let control = if pile == Pile::ReplyLater {
                "file-later"
            } else {
                "file-aside"
            };
            self.open_return_menu(pile, Target::Message(key), Anchor::Control(control));
        }
    }

    /// Files what the open menu is for, returning at `until`, or staying without one.
    pub fn file_until(&mut self, pile: Pile, until: Option<i64>) {
        let Some(menu) = self.return_menu.take() else {
            return;
        };
        match menu.target {
            Target::Selection => self.file_selection(Filing::PileUntil(pile, until)),
            Target::Message(key) => self.file_message(&key, pile, until),
        }
    }

    /// Files the conversation of a message, going on to the next one when Power through is at it.
    fn file_message(&mut self, key: &MessageKey, pile: Pile, until: Option<i64>) {
        if self.stepping_at(key) {
            self.triage(Step::File(pile, until));
        } else {
            self.edit_thread_for(key, ThreadEdit::File(pile, until));
        }
    }

    /// Keeps the open conversation in the inbox and is done with its return: a returned one no
    /// longer waits for attention, and a waiting one is back early.
    pub fn settle_open_message(&mut self) {
        if let Some(key) = self.selected_key.clone() {
            self.file_message(&key, Pile::Inbox, None);
        }
    }

    /// Asks for a date and time of the user's own, starting from tomorrow morning.
    pub fn choose_return_time(&mut self) {
        if let Some(menu) = &mut self.return_menu {
            menu.custom = true;
            let tomorrow = Local::now().date_naive() + Days::new(1);
            self.return_time = CustomTime {
                date: TextEdit::new(tomorrow.to_string()),
                time: TextEdit::new("08:00"),
                picker: None,
            };
        }
    }

    pub fn file_until_custom_time(&mut self) {
        let pile = self.return_menu.as_ref().map(|menu| menu.pile);
        if let (Some(pile), Some(at)) = (pile, self.return_time.moment()) {
            self.file_until(pile, Some(at));
        }
    }

    /// The menu by keyboard: a number picks a time, and the key that opened the menu in Power
    /// through, pressed again, files without one.
    pub fn return_key(&mut self, event: &rune::KeyEvent) -> bool {
        let Some(menu) = self.return_menu.as_ref().filter(|m| !m.custom) else {
            return false;
        };
        let (pile, rune::Key::Text(text)) = (menu.pile, &event.key) else {
            return false;
        };
        if event.mods.cmd || self.screen != Screen::Mail {
            return false;
        }
        if text.eq_ignore_ascii_case(pile_key(pile)) {
            self.file_until(pile, None);
            return true;
        }
        let choices = choices();
        match text.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) {
            Some(n) if n < choices.len() => self.file_until(pile, Some(choices[n].1)),
            Some(n) if n == choices.len() => self.choose_return_time(),
            _ => return false,
        }
        true
    }

    /// How many conversations return by themselves, and the next one.
    pub fn waiting(&self) -> Option<Waiting> {
        let mut waiting: Vec<_> = self
            .book
            .conversations()
            .filter_map(|t| Some((self.returns_at(t)?, self.shown_pile(t))))
            .collect();
        waiting.sort_by_key(|(at, _)| *at);
        let &(next, pile) = waiting.first()?;
        Some(Waiting {
            count: waiting.len(),
            next,
            pile,
        })
    }

    /// Returns the conversations whose time has come and shows them in the inbox.
    pub fn return_due(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let now = chrono::Utc::now().timestamp_millis();
            match Engine::open().and_then(|e| e.return_due(now)) {
                Ok(0) => {}
                Ok(_) => handle.update(|s, _| s.reload_book()),
                Err(err) => eprintln!("Returning conversations: {err}"),
            }
        });
    }
}

/// The letter that files in a pile during Power through.
pub fn pile_key(pile: Pile) -> &'static str {
    if pile == Pile::ReplyLater { "L" } else { "A" }
}

#[cfg(test)]
mod tests;
