use super::components::*;
use crate::{
    i18n::Label as L,
    search::{Criterion, DateBound},
    state::State,
};
use mail_core::MailSearch;
use rune::{Color, El, Icon, col, icon, row};

glyph!(FILTERS, "M3 7h8m4 0h6M3 17h3m4 0h11 M11 4v6m-5 4v6");

pub(crate) fn shortcut(s: &mut State, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if !matches!(event.key, rune::Key::Command('k' | 'f'))
        || event.mods.shift
        || event.mods.alt
        || s.busy.is_some()
        || s.pending_send.is_some()
        || s.composer.confirm_close
        || (super::select::modal_open()
            && s.universal.session.is_none()
            && s.settings.origin.is_none()
            && !(s.screen == crate::state::Screen::Calendar
                && s.calendar.detail.is_some()
                && s.calendar.delete_prompt.is_none()))
        || s.filters.open
        || s.open_select.is_some()
        || s.login.manual_open && s.screen == crate::state::Screen::Accounts
    {
        return false;
    }
    s.begin_search();
    s.search.set_selection(0, s.search.text.len());
    tx.focus("search", true);
    true
}

pub(super) fn controls(s: &State, p: Palette) -> El {
    use super::select::LightDismiss;
    use crate::state::Screen;
    let title = L::SearchEverywhere.get();
    let open = s.universal.session.is_some();
    let field = s.search_field();
    let input = edit_line(field, NAV.lh(20.), 20., 0.)
        .key("search")
        .label(title)
        .placeholder(title, p.muted)
        .px(0.)
        .grow(1.)
        .min_w(0.)
        .color(p.ink)
        .caret(p.ink, p.selected)
        .disabled(s.busy.is_some())
        .on_edit(|s: &mut State| &mut s.search)
        .on_input_press(|s: &mut State, _, _| {
            s.begin_search();
            false
        })
        .on_input_change(|s: &mut State, tx| {
            let scope = s
                .universal
                .session
                .as_ref()
                .and_then(|session| session.chosen_scope);
            s.update_search(scope);
            tx.scroll_to_y("universal-results", 0.);
        })
        .on_input_key(State::search_key)
        .on_submit(|s: &mut State, _| {
            if s.busy.is_none() && !s.search.text.trim().is_empty() {
                let scope = s
                    .universal
                    .session
                    .as_ref()
                    .and_then(|session| session.scope());
                if scope.is_some() {
                    s.search_in_view(scope);
                }
            }
        });
    let focus = |s: &mut State, tx: &mut rune::Tx| {
        s.begin_search();
        tx.focus("search", false);
    };
    let mut bar = row()
        .key("mail-search-bar")
        .h(36.)
        .w_full()
        .max_w(690.)
        .pl(10.)
        .pr(3.)
        .gap(8.)
        .center_y()
        .radius(8.)
        .fill(p.bg)
        .border(1., if open { p.accent } else { p.line })
        .on_background_press(focus)
        .child(icon(&SEARCH, 16.).color(p.muted))
        .child(input);
    if !field.text.is_empty() || (s.screen == Screen::Mail && !s.query.is_empty()) {
        bar = bar.child(glyph_button(
            p,
            "clear-mail-search",
            L::ClearSearch,
            &CLOSE,
            26.,
            |s| {
                s.dismiss_search();
                match s.screen {
                    Screen::Calendar => s.calendar.filter = Default::default(),
                    Screen::Reminders => s.reminders.query = Default::default(),
                    Screen::Contacts => s.contacts.query = Default::default(),
                    Screen::Mail if !s.query.is_empty() => s.submit_query(MailSearch::default()),
                    _ => {}
                }
            },
        ));
    } else {
        let hint = if cfg!(target_os = "macos") {
            L::SearchShortcutMac
        } else {
            L::SearchShortcut
        };
        bar = bar.child(label(hint.get(), META, p.faint));
    }
    bar = bar.child(
        glyph_button(
            p,
            "toggle-mail-filters",
            L::MailFilters,
            &FILTERS,
            30.,
            State::toggle_filters,
        )
        .expanded(s.filters.open)
        .fill(if s.filters.open {
            p.selected
        } else {
            Color::TRANSPARENT
        }),
    );
    if s.filters.open {
        super::select::float(
            super::select::popover_card(
                "toggle-mail-filters",
                rune::Align::End,
                410.,
                p,
                State::toggle_filters,
            )
            .label(L::MailFilters.get())
            .child(panel(s, p)),
        );
        if let Some(picker) = date_overlay(s, p) {
            super::select::float(picker);
        }
    }
    if let Some(session) = &s.universal.session {
        super::select::float(super::universal::panel(s, session, p));
        bar = bar.light_dismiss(State::dismiss_search).label(title);
    }
    row()
        .key("universal-search")
        .w_full()
        .h(48.)
        .px(12.)
        .center()
        .fill(p.rail)
        .border_sides([0., 0., 1., 0.], p.rule)
        .child(bar)
}
fn date_overlay(s: &State, p: Palette) -> Option<El> {
    use crate::calendar::picker::PickerAction;
    let (field, picker) = s.filters.picker?;
    let (title, trigger) = match field {
        DateBound::Since => (L::FilterAfter, "pick-filter-after"),
        DateBound::Before => (L::FilterBefore, "pick-filter-before"),
    };
    Some(picker.view(
        &s.calendar,
        p,
        title,
        trigger,
        move |s, event| match event {
            PickerAction::Page(date) => {
                if let Some((_, picker)) = &mut s.filters.picker {
                    picker.show_month(date);
                }
            }
            PickerAction::Pick(date) => {
                let edit = match field {
                    DateBound::Since => &mut s.filters.after,
                    DateBound::Before => &mut s.filters.before,
                };
                *edit = rune::TextEdit::new(date.to_string());
                s.filters.picker = None;
                s.filters.error.clear();
            }
            PickerAction::Dismiss => s.filters.picker = None,
        },
    ))
}
fn chip(
    p: Palette,
    key: &str,
    name: &str,
    glyph: &'static Icon,
    checked: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .h(28.)
            .min_w(0.)
            .px(8.)
            .center_y()
            .gap(5.)
            .radius(6.)
            .fill(if checked { p.selected } else { p.card })
            .border(1., if checked { p.accent } else { p.line })
            .child(icon(glyph, 13.).color(if checked { p.accent } else { p.muted }))
            .child(label(name, META, p.ink).truncate().shrink()),
        key,
        name,
        action,
    )
    .checked(checked)
    .help(name)
}
fn panel(s: &State, p: Palette) -> El {
    let f = &s.filters;
    let mut form = col().w_full().gap(7.);
    let toggles = row()
        .flex_wrap()
        .gap(4.)
        .child(chip(
            p,
            "filter-unread",
            L::FilterUnread.get(),
            &MAIL,
            f.unread,
            |s| s.filters.unread = !s.filters.unread,
        ))
        .child(chip(
            p,
            "filter-starred",
            L::FilterStarred.get(),
            &STAR,
            f.starred,
            |s| s.filters.starred = !s.filters.starred,
        ))
        .child(chip(
            p,
            "filter-attachments",
            L::FilterAttachment.get(),
            &CLIP,
            f.attachments,
            |s| s.filters.attachments = !s.filters.attachments,
        ));
    form = form.child(toggles);
    macro_rules! field {
        ($key:literal,$name:ident,$field:ident,$hint:expr) => {{
            row()
                .gap(6.)
                .center_y()
                .child(
                    label(L::$name.get(), META, p.muted)
                        .w(55.)
                        .truncate()
                        .help(L::$name.get()),
                )
                .child(
                    edit_line(&f.$field, NAV.lh(18.), 30., 1.)
                        .key($key)
                        .label(L::$name.get())
                        .placeholder($hint, p.faint)
                        .grow(1.)
                        .min_w(0.)
                        .px(8.)
                        .radius(5.)
                        .fill(p.bg)
                        .border(1., p.line)
                        .color(p.ink)
                        .caret(p.ink, p.selected)
                        .on_edit(|s: &mut State| &mut s.filters.$field)
                        .on_submit(|s: &mut State, _| s.apply_filters()),
                )
        }};
    }
    form = form
        .child(field!("filter-from", From, from, ""))
        .child(field!("filter-to", To, to, ""))
        .child(field!("filter-subject", Subject, subject, ""))
        .child(
            field!("filter-after", FilterAfter, after, "YYYY-MM-DD").child(glyph_button(
                p,
                "pick-filter-after",
                L::FilterAfter,
                &CALENDAR,
                28.,
                |s| s.pick_search_date(DateBound::Since),
            )),
        )
        .child(
            field!("filter-before", FilterBefore, before, "YYYY-MM-DD").child(glyph_button(
                p,
                "pick-filter-before",
                L::FilterBefore,
                &CALENDAR,
                28.,
                |s| s.pick_search_date(DateBound::Before),
            )),
        );
    if (s.unified || s.screen != crate::state::Screen::Mail) && s.accounts.len() > 1 {
        let mut choices = row().w_full().flex_wrap().gap(4.).role("radiogroup");
        let choice = |name: &str, email: String, key: &str, tint: Option<rune::Color>| {
            let selected = f.account.eq_ignore_ascii_case(&email);
            press(
                row()
                    .h(28.)
                    .min_w(0.)
                    .px(8.)
                    .gap(6.)
                    .center_y()
                    .radius(6.)
                    .fill(if selected { p.selected } else { p.card })
                    .border(1., if selected { p.accent } else { p.line })
                    .hover(p.hover)
                    .children(tint.map(|t| dot(t, 6.)))
                    .child(label(name, META, p.ink).truncate().shrink()),
                key,
                name,
                move |s| s.filters.account = email.clone(),
            )
            .role("radio")
            .checked(selected)
            .help(name)
        };
        choices = choices.child(choice(
            L::AllAccounts.get(),
            String::new(),
            "filter-account-all",
            None,
        ));
        for a in &s.accounts {
            choices = choices.child(choice(
                &a.email,
                a.email.clone(),
                &format!("filter-account-{}", a.id),
                Some(account_tint(a.id)),
            ));
        }
        form = form.child(choices);
    }
    if !f.error.is_empty() {
        form = form.child(label(&f.error, META, p.ink).wrap());
    }
    col()
        .key("mail-filter-panel")
        .shrink()
        .min_h(0.)
        .gap(8.)
        .padding(10.)
        .w_full()
        .child(scroll(form).max_h(340.))
        .child(
            row()
                .gap(6.)
                .justify_end()
                .child(button(p, "filters-cancel", L::Cancel, false, |s| {
                    s.toggle_filters()
                }))
                .child(button(
                    p,
                    "filters-apply",
                    L::ApplyFilters,
                    true,
                    State::apply_filters,
                )),
        )
}
pub(super) fn chips(s: &State, p: Palette) -> Option<El> {
    let q = &s.filters.applied;
    let mut values = Vec::new();
    for (enabled, key, name, kind) in [
        (q.unread, "unread", L::FilterUnread, Criterion::Unread),
        (q.starred, "starred", L::FilterStarred, Criterion::Starred),
        (
            q.attachments,
            "attachment",
            L::FilterAttachment,
            Criterion::Attachments,
        ),
    ] {
        if enabled {
            values.push((key, name.get().to_owned(), kind));
        }
    }
    for (key, name, value, kind) in [
        ("from", L::From, q.from.clone(), Criterion::From),
        ("to", L::To, q.to.clone(), Criterion::To),
        ("subject", L::Subject, q.subject.clone(), Criterion::Subject),
        (
            "after",
            L::FilterAfter,
            q.after.map(|d| d.to_string()).unwrap_or_default(),
            Criterion::After,
        ),
        (
            "before",
            L::FilterBefore,
            q.before.map(|d| d.to_string()).unwrap_or_default(),
            Criterion::Before,
        ),
        (
            "account",
            L::FilterAccount,
            q.account.clone(),
            Criterion::Account,
        ),
    ] {
        if !value.is_empty() {
            values.push((key, format!("{} · {value}", name.get()), kind));
        }
    }
    if values.is_empty() {
        return None;
    }
    let mut line = row().w_full().flex_wrap().gap(4.);
    for (key, title, kind) in values {
        let help = format!("{} · {title}", L::ClearSearch.get());
        line = line.child(
            press(
                row()
                    .h(23.)
                    .px(6.)
                    .gap(4.)
                    .radius(5.)
                    .fill(p.selected)
                    .center_y()
                    .max_w(245.)
                    .child(label(&title, META, p.ink).truncate().shrink())
                    .child(icon(&CLOSE, 11.).color(p.muted)),
                format!("remove-filter-{key}"),
                &help,
                move |s| s.remove_criterion(kind),
            )
            .help(&help),
        );
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use crate::{scenes, state::State, ui};
    use rune::{Env, Runtime};
    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).expect(key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..30 {
            rt.frame(1. / 60.);
        }
    }
    #[test]
    fn search_editor_sits_centered_and_combined_filters_work_at_small_and_full_width() {
        for (width, scale) in [(375., 1.25), (1180., 1.)] {
            let mut s = State::default();
            scenes::mailbox(&mut s);
            s.clear_reader();
            let ids = [s.accounts[0].id, s.accounts[1].id];
            let mut rt = Runtime::new(s, ui::view, (width, 760.), Env::new(true, scale));
            rt.frame(0.);
            for _ in 0..30 {
                rt.frame(1. / 60.);
            }
            let [x, y, w, h] = rt.presented("mail-search-bar").unwrap().0;
            let [ix, iy, iw, ih] = rt.presented("search").unwrap().0;
            assert!(ix - x >= 15. && iw > 90. && ix + iw < x + w);
            assert!(
                (iy - y - (h - ih) / 2.).abs() < 1.1 && iy - y >= 7.,
                "search padding {y} {h} {iy} {ih}"
            );
            let [rx, _, _, _] = rt.presented("context-rail").unwrap().0;
            assert!(x + w <= width && rx < width);
            click(&mut rt, "toggle-mail-filters");
            assert!(rt.state.filters.open, "filter closed at {width}");
            click(&mut rt, "filter-unread");
            assert!(rt.state.filters.unread, "Unread toggle at width {width}");
            click(&mut rt, "filter-starred");
            assert!(rt.state.filters.starred, "Star toggle at width {width}");
            click(&mut rt, "filters-apply");
            assert!(rt.find("remove-filter-unread").is_some());
            assert!(rt.find(&format!("message-{}-1", ids[0])).is_some());
            assert!(rt.find(&format!("message-{}-0", ids[0])).is_none());
            click(&mut rt, "remove-filter-starred");
            assert!(rt.find(&format!("message-{}-2", ids[0])).is_some());
            click(&mut rt, "clear-mail-search");
            assert!(rt.find(&format!("message-{}-3", ids[1])).is_some());
        }
    }
    #[test]
    fn search_date_pickers_preserve_the_exclusive_end_and_commit_only_on_apply() {
        let mut s = State::default();
        scenes::mailbox(&mut s);
        s.clear_reader();
        let mut rt = Runtime::new(s, ui::view, (375., 760.), Env::new(true, 1.));
        rt.frame(0.);
        click(&mut rt, "toggle-mail-filters");
        click(&mut rt, "pick-filter-after");
        assert!(rt.find("date-picker").is_some());
        let today = chrono::Local::now().date_naive();
        click(&mut rt, &format!("date-picker-{today}"));
        assert_eq!(rt.state.filters.after.text, today.to_string());
        assert!(rt.state.filters.applied.after.is_none());
        click(&mut rt, "pick-filter-before");
        let tomorrow = today.succ_opt().unwrap();
        click(&mut rt, &format!("date-picker-{tomorrow}"));
        click(&mut rt, "filters-apply");
        assert_eq!(rt.state.filters.applied.after, Some(today));
        assert_eq!(rt.state.filters.applied.before, Some(tomorrow));
        assert!(rt.find("remove-filter-before").is_some());
    }
}
