//! Pointer gestures on the day and week grid: drag across empty time to create an appointment,
//! drag a writable appointment to move it, or drag its top or bottom edge to change its length.
//! Times snap to quarter hours of local wall-clock time; lengths are kept in elapsed time so a
//! move across a daylight-saving change keeps the meeting as long as it was.
use super::{EventForm, editor::wall_text};
use crate::{i18n::Label as L, state::State};
use chrono::{DateTime, Days, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use mail_core::{
    MailError, Result, Uuid,
    calendar::{Appointment, When},
};
use mail_engine::{Engine, LocalAppointment, Snapshot};

/// Minutes a gesture snaps to.
pub(crate) const SNAP: i64 = 15;
/// The shortest appointment a resize leaves.
pub(crate) const SHORTEST: i64 = 15;
/// A click on empty time proposes this long an appointment.
pub(crate) const CLICK_LENGTH: i64 = 60;
const DAY: i64 = 24 * 60;

/// Which part of an appointment a drag holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Move,
    Start,
    End,
}

/// The gesture in progress on the time grid, if any.
#[derive(Clone, Debug, PartialEq)]
pub enum Gesture {
    /// Dragging across empty time on `day`; minutes after local midnight.
    Create {
        day: NaiveDate,
        anchor: i64,
        current: i64,
    },
    /// Moving or resizing an existing appointment by whole days and snapped minutes.
    Adjust {
        source: Option<Uuid>,
        original: Box<Appointment>,
        edge: Edge,
        days: i64,
        minutes: i64,
        /// The minute offsets this edge may travel while staying on its day.
        bounds: (i64, i64),
    },
}

impl Gesture {
    /// The proposed time while the gesture lasts.
    pub fn preview(&self) -> Option<When> {
        match self {
            Self::Create {
                day,
                anchor,
                current,
            } => {
                let (start, end) = create_span(*anchor, *current, false);
                Some(When::Timed {
                    start: local_instant(*day, start)?,
                    end: local_instant(*day, end)?,
                })
            }
            Self::Adjust {
                original,
                edge,
                days,
                minutes,
                ..
            } => adjusted(&original.when, *edge, *days, *minutes),
        }
    }
    /// Whether this gesture is holding `event` from `source`.
    pub fn holds(&self, source: Option<Uuid>, event: &Appointment) -> bool {
        matches!(self, Self::Adjust { source: s, original, .. } if *s == source && original.id == event.id)
    }
}

/// Rounds a minute offset to the snap grid.
pub(crate) fn snap(minutes: f32) -> i64 {
    (minutes / SNAP as f32).round() as i64 * SNAP
}

/// The span a create gesture covers. A click proposes an hour from the half hour it landed in;
/// a drag covers the quarter hours it crossed.
pub(crate) fn create_span(anchor: i64, current: i64, click: bool) -> (i64, i64) {
    if click {
        let start = (anchor.div_euclid(30) * 30).clamp(0, DAY - CLICK_LENGTH);
        return (start, start + CLICK_LENGTH);
    }
    let low = anchor.min(current).div_euclid(SNAP) * SNAP;
    let high = (anchor.max(current) + SNAP - 1).div_euclid(SNAP) * SNAP;
    let low = low.clamp(0, DAY - SHORTEST);
    (low, high.clamp(low + SHORTEST, DAY))
}

/// The instant `minutes` after local midnight on `day`. A wall time inside a spring-forward gap
/// moves on to the first time that exists.
pub(crate) fn local_instant(day: NaiveDate, minutes: i64) -> Option<DateTime<Utc>> {
    let wall = day.and_hms_opt(0, 0, 0)? + Duration::minutes(minutes);
    from_wall(wall)
}

fn from_wall(wall: NaiveDateTime) -> Option<DateTime<Utc>> {
    (0..=2)
        .find_map(|h| {
            Local
                .from_local_datetime(&(wall + Duration::hours(h)))
                .earliest()
        })
        .map(|t| t.to_utc())
}

fn shift(t: DateTime<Utc>, by: Duration) -> Option<DateTime<Utc>> {
    from_wall(t.with_timezone(&Local).naive_local() + by)
}

/// The appointment's time after moving it by `days` and `minutes`, or after moving one edge
/// by `minutes`. Edges never cross: a resize leaves at least [`SHORTEST`] minutes. All-day
/// appointments only move by whole days.
pub fn adjusted(when: &When, edge: Edge, days: i64, minutes: i64) -> Option<When> {
    match *when {
        When::AllDay { start, end } => {
            if edge != Edge::Move {
                return None;
            }
            let move_by = |d: NaiveDate| {
                if days >= 0 {
                    d.checked_add_days(Days::new(days as u64))
                } else {
                    d.checked_sub_days(Days::new(days.unsigned_abs()))
                }
            };
            Some(When::AllDay {
                start: move_by(start)?,
                end: move_by(end)?,
            })
        }
        When::Timed { start, end } => {
            let shortest = Duration::minutes(SHORTEST);
            let (start, end) = match edge {
                Edge::Move => {
                    let moved = shift(start, Duration::days(days) + Duration::minutes(minutes))?;
                    (moved, moved + (end - start))
                }
                Edge::Start => {
                    let moved = shift(start, Duration::minutes(minutes))?;
                    (moved.min(end - shortest), end)
                }
                Edge::End => {
                    let moved = shift(end, Duration::minutes(minutes))?;
                    (start, moved.max(start + shortest))
                }
            };
            Some(When::Timed { start, end })
        }
    }
}

/// Why an appointment can't be dragged, or `None` when it can.
pub(crate) fn locked(s: &State, source: Option<Uuid>, event: &Appointment) -> Option<L> {
    if !s.can_edit_appointment(source, event) {
        return Some(L::ReadOnlyCalendar);
    }
    let series = source.is_none()
        && (LocalAppointment::master_id(&event.id) != event.id
            || s.calendar
                .local_record(&event.id)
                .is_some_and(|r| r.recurrence.is_some()));
    series.then_some(L::SeriesDragHint)
}

/// Saves a moved or resized appointment to where it lives. The on-device calendar keeps the
/// appointment's notes; a cloud calendar receives an update of that single appointment.
pub(crate) fn persist(
    engine: &mut Engine,
    source: Option<Uuid>,
    original: &Appointment,
    edited: &Appointment,
) -> Result<Snapshot<Appointment>> {
    match source {
        Some(account) => engine.update_cloud_appointment(account, original, edited),
        None => {
            if LocalAppointment::master_id(&edited.id) != edited.id {
                return Err(MailError::Invalid(L::SeriesDragHint.get().to_owned()));
            }
            engine.save_appointment(edited)?;
            Ok(Snapshot {
                value: edited.clone(),
                warning: None,
            })
        }
    }
}

impl EventForm {
    /// A new appointment on `day` from `start` to `end` minutes after local midnight.
    pub fn slot(day: NaiveDate, start: i64, end: i64) -> Self {
        let mut form = Self::new(day);
        for (minutes, date, time) in [
            (start, &mut form.start_date, &mut form.start_time),
            (end, &mut form.end_date, &mut form.end_time),
        ] {
            let wall = day.and_hms_opt(0, 0, 0).unwrap_or_default() + Duration::minutes(minutes);
            let (d, t) = wall_text(wall);
            *date = d;
            *time = t;
        }
        form
    }
}

impl State {
    /// Starts, follows or ends a drag across empty time on `day` (minutes after midnight).
    /// Ending it opens the new appointment form with the span it covered.
    pub(crate) fn create_gesture(&mut self, day: NaiveDate, minute: f32, phase: Phase) {
        let minute = (minute as i64).clamp(0, DAY);
        match phase {
            Phase::Down => {
                if self.busy.is_some() || self.calendar.editor.is_some() {
                    return;
                }
                self.calendar.gesture = Some(Gesture::Create {
                    day,
                    anchor: minute,
                    current: minute,
                });
            }
            Phase::Move => {
                if let Some(Gesture::Create { current, .. }) = &mut self.calendar.gesture {
                    *current = minute;
                }
            }
            Phase::Up { cancelled, moved } => {
                let Some(Gesture::Create { day, anchor, .. }) = self.calendar.gesture.take() else {
                    return;
                };
                if cancelled {
                    return;
                }
                let (start, end) = create_span(anchor, minute, !moved);
                self.calendar.editor = Some(EventForm::slot(day, start, end));
                self.calendar.detail = None;
                self.notice.clear();
            }
        }
    }

    /// Starts, follows or ends a drag on an appointment. Ending it saves the new time.
    pub(crate) fn adjust_gesture(
        &mut self,
        source: Option<Uuid>,
        event: &Appointment,
        edge: Edge,
        bounds: (i64, i64),
        (days, minutes): (i64, f32),
        phase: Phase,
    ) {
        match phase {
            Phase::Down => {
                if self.busy.is_some() {
                    return;
                }
                self.calendar.gesture = Some(Gesture::Adjust {
                    source,
                    original: Box::new(event.clone()),
                    edge,
                    days: 0,
                    minutes: 0,
                    bounds,
                });
            }
            Phase::Move | Phase::Up { .. } => {
                if let Some(Gesture::Adjust {
                    days: d,
                    minutes: m,
                    bounds: (low, high),
                    edge,
                    ..
                }) = &mut self.calendar.gesture
                {
                    *d = if *edge == Edge::Move { days } else { 0 };
                    *m = snap(minutes).clamp(*low, (*high).max(*low));
                }
                let Phase::Up { cancelled, .. } = phase else {
                    return;
                };
                let Some(gesture) = self.calendar.gesture.take() else {
                    return;
                };
                if cancelled {
                    return;
                }
                if let Some(when) = gesture.preview() {
                    self.reschedule(source, event.clone(), when);
                }
            }
        }
    }

    /// Shows the new time at once and saves it; a failed save puts the old time back.
    pub fn reschedule(&mut self, source: Option<Uuid>, original: Appointment, when: When) {
        if when == original.when || !when.valid() {
            return;
        }
        if let Some(reason) = locked(self, source, &original) {
            self.notice = reason.get().into();
            return;
        }
        if self.busy.is_some() {
            return;
        }
        let edited = Appointment {
            when,
            ..original.clone()
        };
        self.place(source, &edited);
        let restore = original.clone();
        self.run_with_result(
            L::Working,
            move |engine| persist(engine, source, &original, &edited),
            move |s, result| match result {
                Ok(saved) => {
                    s.place(source, &saved.value);
                    s.notice = saved.warning.unwrap_or_default();
                    s.mirror_calendar_edit();
                    s.reload_calendar();
                }
                Err(err) => {
                    s.place(source, &restore);
                    s.notice = err.to_string();
                    s.reload_calendar();
                }
            },
        );
    }

    /// Replaces the shown copy of an appointment (and the open details) with `event`.
    fn place(&mut self, source: Option<Uuid>, event: &Appointment) {
        let c = &mut self.calendar;
        for (s, e) in &mut c.events {
            if *s == source && e.id == event.id {
                *e = event.clone();
            }
        }
        if source.is_none() {
            for records in [&mut c.local_records, &mut c.today_records] {
                if let Some(record) = records.get_mut(&event.id) {
                    record.event = event.clone();
                }
            }
        }
        if let Some((s, e)) = &mut c.detail
            && *s == source
            && e.id == event.id
        {
            *e = event.clone();
        }
    }
}

/// A drag phase with what the handler learned at release.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Phase {
    Down,
    Move,
    Up { cancelled: bool, moved: bool },
}

impl Phase {
    pub(crate) fn of(drag: &rune::Drag) -> Self {
        match drag.phase {
            rune::Phase::Down => Self::Down,
            rune::Phase::Move => Self::Move,
            rune::Phase::Up => Self::Up {
                cancelled: drag.cancelled(),
                moved: drag.dx.abs() > 3. || drag.dy.abs() > 3.,
            },
        }
    }
}

#[cfg(test)]
mod tests;
