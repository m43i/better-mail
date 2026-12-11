use super::{Period, State};
use crate::i18n::calendar_locale;
use crate::ui::select::LightDismiss;
use crate::{i18n::Label as L, ui::components::*};
use chrono::{Datelike, Days};
use mail_core::Uuid;
use mail_engine::{CalendarPreferences, WeekStart};
use rune::{Color, El, col, el, icon, row};

glyph!(COPY_SUBSCRIPTION, "M8 8h12v13H8z M15 5V3H4v13h1");

glyph!(TICK, "M4 12l5 5L20 6");

fn toggle(
    p: Palette,
    key: String,
    name: &str,
    source_color: Option<Color>,
    checked: bool,
    action: impl Fn(&mut CalendarPreferences) + 'static,
) -> El {
    let mut line = row()
        .w_full()
        .min_h(34.)
        .center_y()
        .px(6.)
        .gap(8.)
        .radius(6.)
        .hover(p.hover);
    if let Some(color) = source_color {
        line = line.child(dot(color, 7.));
    }
    let check = row()
        .size(17., 17.)
        .center()
        .radius(4.)
        .fill(if checked {
            p.selected
        } else {
            Color::TRANSPARENT
        })
        .border(1., if checked { p.accent } else { p.line });
    let check = if checked {
        check.child(icon(&TICK, 12.).color(p.accent))
    } else {
        check
    };
    press(
        line.child(label(name, NAV, p.ink).grow(1.).min_w(0.).wrap())
            .child(check),
        key,
        name,
        move |s| {
            if let Some(opts) = &mut s.calendar.options {
                action(opts)
            }
        },
    )
    .role("checkbox")
    .checked(checked)
}

pub(super) fn view(s: &State, p: Palette, prefs: &CalendarPreferences) -> El {
    let header = row()
        .center_y()
        .gap(6.)
        .child(
            label(L::CalendarPreferences.get(), HEADING, p.ink)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        )
        .child(icon_button(
            p,
            "dismiss-calendar-options",
            L::Cancel,
            &CLOSE,
            |s| s.calendar.options = None,
        ));
    let mut fields =
        col()
            .w_full()
            .gap(5.)
            .child(label(L::VisibleCalendars.get(), CAPTION, p.muted));
    let sources = std::iter::once((None, L::LocalCalendar.get()))
        .chain(s.accounts.iter().map(|a| (Some(a.id), a.email.as_str())));
    for (source, name) in sources {
        fields = fields.child(toggle(
            p,
            format!("calendar-visible-{}", source.unwrap_or(Uuid::nil())),
            name,
            Some(super::views::tint(source, p)),
            !prefs.hidden_sources.contains(&source),
            move |opts| {
                if !opts.hidden_sources.remove(&source) {
                    opts.hidden_sources.insert(source);
                }
            },
        ));
        let Some(account) = source else { continue };
        let Some(collections) = s.calendar.collections.get(&account) else {
            continue;
        };
        let shown = !prefs.hidden_sources.contains(&source);
        for calendar in collections {
            let id = calendar.id.clone();
            fields = fields.child(
                toggle(
                    p,
                    format!("calendar-collection-{account}-{id}"),
                    super::views::collection_name(calendar),
                    Some(super::views::collection_color(account, calendar)),
                    shown && prefs.collection_visible(account, Some(&id)),
                    move |prefs| prefs.toggle_collection(account, &id),
                )
                .ml(16.)
                .disabled(!shown),
            );
        }
    }
    let mut days = row()
        .role("radiogroup")
        .label(L::FirstWeekday.get())
        .gap(2.)
        .padding(2.)
        .radius(6.)
        .fill(p.side);
    let this_monday =
        s.calendar.date - Days::new(u64::from(s.calendar.date.weekday().num_days_from_monday()));
    for (first, key, day) in [
        (WeekStart::Monday, "monday", this_monday),
        (WeekStart::Sunday, "sunday", this_monday + Days::new(6)),
    ] {
        let active = prefs.week_start == first;
        let name = day.format_localized("%A", calendar_locale()).to_string();
        days = days.child(
            press(
                row()
                    .h(28.)
                    .px(8.)
                    .center()
                    .radius(4.)
                    .fill(if active {
                        p.selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(p.hover)
                    .child(label(&name, META, if active { p.ink } else { p.muted })),
                format!("week-start-{key}"),
                &name,
                move |s| {
                    if let Some(opts) = &mut s.calendar.options {
                        opts.week_start = first
                    }
                },
            )
            .role("radio")
            .checked(active),
        );
    }
    fields = fields
        .child(el().w_full().h(1.).fill(p.rule))
        .child(
            col()
                .gap(4.)
                .py(3.)
                .child(label(L::FirstWeekday.get(), CAPTION, p.muted))
                .child(row().child(days)),
        )
        .child(toggle(
            p,
            "calendar-weekends".into(),
            L::ShowWeekends.get(),
            None,
            prefs.show_weekends,
            |o| o.show_weekends = !o.show_weekends,
        ))
        .child(toggle(
            p,
            "calendar-full-day".into(),
            L::FullDayTimeline.get(),
            None,
            prefs.full_day,
            |o| o.full_day = !o.full_day,
        ));
    fields = fields.child(el().w_full().h(1.).fill(p.rule)).child(toggle(
        p,
        "calendar-native".into(),
        L::NativeCalendar.get(),
        None,
        prefs.publish_to_desktop,
        |o| o.publish_to_desktop = !o.publish_to_desktop,
    ));
    if mail_engine::places::AVAILABLE {
        fields = fields
            .child(toggle(
                p,
                "calendar-place-maps".into(),
                L::ShowPlaceMaps.get(),
                None,
                prefs.show_maps,
                |o| o.show_maps = !o.show_maps,
            ))
            .child(label(L::PlaceMapsHint.get(), META, p.muted).wrap());
    }
    if prefs.publish_to_desktop {
        fields = fields.child(label(L::NativeCalendarHint.get(), META, p.muted).wrap());
        if let Some(address) = s.calendar.native.address.clone() {
            fields = fields.child(
                row()
                    .gap(6.)
                    .center_y()
                    .child(
                        button(
                            p,
                            "calendar-native-connect",
                            L::NativeCalendarConnect,
                            false,
                            State::connect_desktop_calendar,
                        )
                        .disabled(s.calendar.native.registering),
                    )
                    .child(
                        icon_button(
                            p,
                            "calendar-native-copy",
                            L::CopyLink,
                            &COPY_SUBSCRIPTION,
                            |_| {},
                        )
                        .on_press(
                            move |_: &mut State, tx: &mut rune::Tx| {
                                tx.copy(address.clone());
                            },
                        ),
                    ),
            );
        }
        if let Some(warning) = &s.calendar.native.warning {
            fields = fields.child(label(warning, META, p.muted).wrap_anywhere());
        }
    }
    let actions = row()
        .center_y()
        .gap(4.)
        .child(icon_button(
            p,
            "refresh-calendar",
            L::Refresh,
            &REFRESH,
            |s| {
                s.calendar.options = None;
                s.mirror_calendar_edit();
                s.reload_calendar();
            },
        ))
        .child(el().grow(1.))
        .child(
            primary_icon_button(
                p,
                "save-calendar-options",
                L::Save,
                &TICK,
                State::apply_calendar_options,
            )
            .default_button(),
        );
    let mut card = col()
        .key("calendar-options-dialog")
        .role("dialog")
        .label(L::CalendarPreferences.get())
        .w_full()
        .max_w(360.)
        .shrink()
        .min_h(0.)
        .padding(14.)
        .gap(10.)
        .radius(10.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(8., 24., Color::BLACK.alpha(0.20))
        .child(header)
        .child(scroll(fields))
        .child(actions);
    if !s.notice.is_empty() || s.busy.is_some() {
        card = card.child(notice(s, p));
    }
    col()
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .padding(10.)
        .center()
        .fill(Color::BLACK.alpha(0.24))
        .child(
            card.light_dismiss(|s: &mut State| {
                if s.busy.is_none() {
                    s.calendar.options = None;
                }
            })
            .focus_return("calendar-options"),
        )
}

impl State {
    fn apply_calendar_options(&mut self) {
        let Some(prefs) = self.calendar.options.as_ref().cloned() else {
            return;
        };
        if self.handle.is_none() {
            self.calendar.preferences = prefs;
            self.calendar.options = None;
            return;
        }
        self.run(
            L::Working,
            move |e| {
                e.set_calendar_preferences(&prefs)?;
                Ok(prefs)
            },
            |s, prefs| {
                let old_week_start = s.calendar.preferences.week_start;
                let source_changed = s.calendar.preferences.hidden_sources != prefs.hidden_sources;
                let range_changed = old_week_start != prefs.week_start
                    && matches!(s.calendar.period, Period::Week | Period::Month);
                let collections_changed =
                    s.calendar.preferences.hidden_collections != prefs.hidden_collections;
                let changed = s.calendar.preferences.publish_to_desktop != prefs.publish_to_desktop;
                s.calendar.native.connect_when_ready = changed && prefs.publish_to_desktop;
                s.calendar.preferences = prefs;
                if changed
                    || ((source_changed || collections_changed)
                        && s.calendar.preferences.publish_to_desktop)
                {
                    s.sync_native_calendar(true);
                }
                s.calendar.options = None;
                if range_changed || source_changed {
                    s.reload_calendar();
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rune::{Env, Runtime};

    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).expect(key);
        assert!(
            x > 0. && x < 375. && y > 0. && y < 680.,
            "{key} is outside the window at {x},{y}"
        );
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..3 {
            rt.frame(1. / 60.);
        }
    }

    #[test]
    fn narrow_calendar_options_apply_visibility_week_start_and_hours() {
        let mut state = State::default();
        crate::scenes::calendar(&mut state);
        state.calendar.period = Period::Week;
        let mut rt = Runtime::new(state, crate::ui::view, (375., 680.), Env::new(true, 1.));
        for _ in 0..3 {
            rt.frame(1. / 60.);
        }
        click(&mut rt, "calendar-options");
        let account = rt.state.accounts[0].id;
        click(&mut rt, &format!("calendar-visible-{account}"));
        click(&mut rt, "calendar-weekends");
        click(&mut rt, "calendar-full-day");
        assert!(!rt.state.calendar.preferences.publish_to_desktop);
        click(&mut rt, "calendar-native");
        click(&mut rt, "week-start-sunday");
        click(&mut rt, "save-calendar-options");
        let cal = &rt.state.calendar;
        assert!(cal.options.is_none());
        assert_eq!(cal.preferences.week_start, WeekStart::Sunday);
        assert!(cal.preferences.full_day);
        assert!(cal.preferences.publish_to_desktop);
        assert!(cal.preferences.hidden_sources.contains(&Some(account)));
        assert!(
            cal.day_events(cal.date, &rt.state.tags.book)
                .all(|(source, _)| *source != Some(account))
        );
        assert_eq!(cal.range().unwrap().start.weekday(), chrono::Weekday::Sun);
        assert!(!cal.show_day(NaiveDate::from_ymd_opt(2026, 12, 12).unwrap()));
        assert!(cal.show_day(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()));
        click(&mut rt, "calendar-options");
        click(&mut rt, "calendar-full-day");
        click(&mut rt, "dismiss-calendar-options");
        assert!(rt.state.calendar.preferences.full_day);
    }
}
