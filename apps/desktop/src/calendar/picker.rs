//! Month chooser shared by forms that also accept a typed calendar date.
use super::Calendar;
use crate::i18n::calendar_locale;
use crate::ui::select::LightDismiss;
use crate::{i18n::Label, state::State, ui::components::*};
use chrono::{Datelike, Days, Local, Months, NaiveDate};
use rune::{Color, El, Icon, col, el, row};

glyph!(PREV_MONTH, "M14.5 6l-6 6 6 6");

#[derive(Clone, Copy, Debug)]
pub(crate) struct DatePicker {
    month: NaiveDate,
    selected: Option<NaiveDate>,
    min: Option<NaiveDate>,
    max: Option<NaiveDate>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum PickerAction {
    Page(NaiveDate),
    Pick(NaiveDate),
    Dismiss,
}

impl DatePicker {
    pub(crate) fn new(
        selected: Option<NaiveDate>,
        fallback: NaiveDate,
        min: Option<NaiveDate>,
        max: Option<NaiveDate>,
    ) -> Self {
        let earliest = min.unwrap_or(NaiveDate::MIN);
        let latest = max.unwrap_or(NaiveDate::MAX).max(earliest);
        let date = selected.unwrap_or(fallback).clamp(earliest, latest);
        Self {
            month: date.with_day(1).unwrap_or(date),
            selected,
            min,
            max,
        }
    }

    pub(crate) fn show_month(&mut self, date: NaiveDate) {
        self.month = date.with_day(1).unwrap_or(date);
    }

    fn accepts(&self, date: NaiveDate) -> bool {
        self.min.is_none_or(|d| date >= d) && self.max.is_none_or(|d| date <= d)
    }

    fn adjacent(&self, forward: bool) -> Option<NaiveDate> {
        let candidate = if forward {
            self.month.checked_add_months(Months::new(1))
        } else {
            self.month.checked_sub_months(Months::new(1))
        }?;
        let last = candidate
            .checked_add_months(Months::new(1))
            .and_then(|d| d.pred_opt())
            .unwrap_or(NaiveDate::MAX);
        (self.min.is_none_or(|d| last >= d) && self.max.is_none_or(|d| candidate <= d))
            .then_some(candidate)
    }

    pub(crate) fn view(
        &self,
        cal: &Calendar,
        p: Palette,
        field_label: Label,
        trigger: &'static str,
        action: impl Fn(&mut State, PickerAction) + Copy + 'static,
    ) -> El {
        let month = self
            .month
            .format_localized("%B %Y", calendar_locale())
            .to_string();
        let change = |forward: bool, key: &str, name: Label, glyph: &'static Icon| {
            let next = self.adjacent(forward);
            icon_button(p, key, name, glyph, move |s| {
                if let Some(date) = next {
                    action(s, PickerAction::Page(date));
                }
            })
            .disabled(next.is_none())
        };
        let mut card = col()
            .key("date-picker")
            .role("dialog")
            .label(field_label.get())
            .w_full()
            .max_w(292.)
            .padding(10.)
            .gap(5.)
            .radius(10.)
            .border(1., p.line)
            .fill(p.card)
            .shadow(8., 22., Color::BLACK.alpha(0.18))
            .child(
                row()
                    .center_y()
                    .child(label(&month, HEADING, p.ink).grow(1.).min_w(0.).truncate())
                    .child(change(
                        false,
                        "date-picker-prev",
                        Label::Previous,
                        &PREV_MONTH,
                    ))
                    .child(change(true, "date-picker-next", Label::Next, &ARROW))
                    .child(icon_button(
                        p,
                        "date-picker-close",
                        Label::Cancel,
                        &CLOSE,
                        move |s| action(s, PickerAction::Dismiss),
                    )),
            );
        let Some(first) = cal.week_start(self.month) else {
            return el();
        };
        let mut weekdays = row();
        for n in 0..7 {
            let Some(d) = first.checked_add_days(Days::new(n)) else {
                continue;
            };
            weekdays = weekdays.child(
                row().w(0.).grow(1.).center().child(
                    label(
                        d.format_localized("%a", calendar_locale()).to_string(),
                        META,
                        p.muted,
                    )
                    .truncate(),
                ),
            );
        }
        card = card.child(weekdays);
        let today = Local::now().date_naive();
        for w in 0..6 {
            if w > 0
                && first
                    .checked_add_days(Days::new(w * 7))
                    .is_none_or(|day| day.month() != self.month.month())
            {
                break;
            }
            let mut days = row();
            for n in 0..7 {
                let cell = row().w(0.).grow(1.).h(30.).center().radius(5.);
                let Some(d) = first
                    .checked_add_days(Days::new(w * 7 + n))
                    .filter(|d| d.month() == self.month.month())
                else {
                    days = days.child(cell);
                    continue;
                };
                let selected = self.selected == Some(d);
                let enabled = self.accepts(d);
                let name = d
                    .format_localized("%A, %-d %B %Y", calendar_locale())
                    .to_string();
                let mut day = press(
                    cell.fill(if selected {
                        p.selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(p.hover)
                    .child(label(
                        d.day().to_string(),
                        FIGURE,
                        if !enabled {
                            p.faint
                        } else if selected || d == today {
                            p.accent
                        } else {
                            p.ink
                        },
                    )),
                    format!("date-picker-{d}"),
                    &name,
                    move |s| {
                        if enabled {
                            action(s, PickerAction::Pick(d));
                        }
                    },
                )
                .disabled(!enabled)
                .role("radio")
                .checked(selected);
                if selected && enabled {
                    day = day.autofocus();
                }
                days = days.child(day);
            }
            card = card.child(days);
        }
        col()
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .padding(8.)
            .center()
            .fill(Color::BLACK.alpha(0.22))
            .child(
                card.light_dismiss(move |s: &mut State| action(s, PickerAction::Dismiss))
                    .focus_return(trigger),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        calendar::{EventForm, Period},
        state::Screen,
    };
    use rune::{Env, Key, KeyEvent, Runtime};

    fn frame(rt: &mut Runtime<State>) {
        for _ in 0..15 {
            rt.frame(1. / 60.);
        }
    }

    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).expect(key);
        assert!(
            x > 0. && x < 375. && y > 0. && y < 900.,
            "{key} outside the window at {x},{y}"
        );
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        frame(rt);
    }

    #[test]
    fn narrow_picker_pages_selects_bounds_and_dismisses_without_changing_text() {
        let first = NaiveDate::from_ymd_opt(2026, 1, 29).unwrap();
        let mut state = State {
            screen: Screen::Calendar,
            ..Default::default()
        };
        state.calendar.date = first;
        state.calendar.period = Period::Day;
        state.calendar.editor = Some(EventForm::new(first));
        let mut rt = Runtime::new(state, crate::ui::view, (375., 900.), Env::new(true, 1.));
        frame(&mut rt);
        click(&mut rt, "choose-start-date");
        click(&mut rt, "date-picker-next");
        click(&mut rt, "date-picker-2026-02-02");
        let (start, end) = {
            let form = rt.state.calendar.editor.as_ref().unwrap();
            (form.start_date.text.as_str(), form.end_date.text.as_str())
        };
        assert_eq!((start, end), ("2026-02-02", "2026-02-02"));
        click(&mut rt, "choose-end-date");
        click(&mut rt, "date-picker-2026-02-01");
        assert!(rt.find("date-picker-close").is_some());
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        frame(&mut rt);
        assert!(rt.find("date-picker-close").is_none());
        assert_eq!(
            rt.state.calendar.editor.as_ref().unwrap().end_date.text,
            "2026-02-02"
        );
        click(&mut rt, "repeat-weekly");
        click(&mut rt, "choose-repeat-until");
        click(&mut rt, "date-picker-next");
        click(&mut rt, "date-picker-2026-03-03");
        click(&mut rt, "choose-repeat-until");
        let (_, picker) = rt
            .state
            .calendar
            .editor
            .as_ref()
            .unwrap()
            .date_picker
            .unwrap();
        assert_eq!(picker.selected.unwrap().to_string(), "2026-03-03");
    }
}
