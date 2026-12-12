use super::{components::*, contacts::avatar};
use crate::{
    i18n::Label as L,
    state::{Screen, State},
    universal::{Hit, Section, Session, Target},
};
use mail_engine::universal::Match;
use rune::{Align, Color, El, Side, Span, Tx, col, icon, row};

fn highlighted(value: &str, query: &str, style: rune::TextStyle, ink: Color, p: Palette) -> El {
    let line = label(value, style, ink).truncate();
    if query.is_empty() {
        return line;
    }
    let lower = value.to_lowercase();
    // Case conversion can change the byte offsets Rune uses for spans.
    if lower.len() != value.len() {
        return line;
    }
    let spans: Vec<_> = lower
        .match_indices(query)
        .filter_map(|(i, m)| {
            let end = i + m.len();
            value
                .get(i..end)
                .map(|_| Span::new(i, end).bold().color(p.accent))
        })
        .collect();
    line.spans(spans)
}

fn result(s: &State, hit: &Hit, query: &str, selected: bool, p: Palette) -> El {
    let mark = match &hit.target {
        Target::Contact(_) => avatar(&hit.title, p, 32.),
        target => {
            let glyph = match target {
                Target::Message(_) => &MAIL,
                Target::Reminder(_) => &REMINDERS,
                Target::Event(..) => &CALENDAR,
                Target::Folder(..) => &FOLDER,
                _ => &super::tags::TAG,
            };
            row()
                .size(32., 32.)
                .center()
                .child(icon(glyph, 18.).color(p.muted))
        }
    };
    let title = if hit.title.is_empty() {
        L::NoSubject.get()
    } else {
        &hit.title
    };
    let mut heading = row().w_full().center_y().gap(6.).child(
        highlighted(title, query, NAV_ON, p.ink, p)
            .grow(1.)
            .min_w(0.),
    );
    if let Target::Message(m) = &hit.target
        && let Some(date) = m
            .mail
            .timestamp_ms()
            .and_then(chrono::DateTime::from_timestamp_millis)
    {
        heading = heading.child(label(s.calendar.message_date(date), META, p.faint));
    }
    let mut lines = col().min_w(0.).grow(1.).gap(2.).child(heading);
    if !hit.detail.is_empty() {
        lines = lines.child(highlighted(&hit.detail, query, META, p.muted, p));
    }
    let key = hit.key();
    let destination = hit.target.clone();
    press(
        row()
            .w_full()
            .min_h(48.)
            .px(10.)
            .py(6.)
            .gap(10.)
            .radius(7.)
            .center_y()
            .fill(if selected {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .focus_fill(p.hover)
            .hover(p.hover)
            .child(mark)
            .child(lines),
        key,
        &format!("{title} {}", hit.detail),
        move |s| s.open_result(destination.clone()),
    )
    .press_on_return()
}

pub(super) fn panel(s: &State, session: &Session, p: Palette) -> El {
    let mut scopes = row()
        .w_full()
        .flex_wrap()
        .gap(5.)
        .padding(10.)
        .border_sides([0., 0., 1., 0.], p.rule);
    for scope in std::iter::once(None).chain(Section::ALL.map(Some)) {
        let selected = session.scope() == scope;
        let name = scope.map_or(L::SearchAll, Section::label).get();
        let key = scope.map_or("all", Section::key);
        scopes = scopes.child(
            row()
                .key(format!("scope-{key}"))
                .label(name)
                .role("button")
                .checked(selected)
                .focusable(true)
                .press_on_return()
                .cursor(rune::Cursor::Pointer)
                .h(28.)
                .px(6.)
                .center_y()
                .radius(6.)
                .border(1., if selected { p.accent } else { p.line })
                .fill(if selected {
                    p.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(p.hover)
                .child(label(name, META, if selected { p.ink } else { p.muted }))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.update_search(scope);
                    tx.focus("search", false);
                    tx.scroll_to_y("universal-results", 0.);
                }),
        );
    }
    let mut list = col().key("universal-results").w_full().px(6.).pb(6.);
    let query = s.search.text.trim().to_lowercase();
    let mut previous = None;
    for (i, hit) in session.rows().iter().enumerate() {
        let group = (hit.rank == Match::Fuzzy, hit.section());
        if previous != Some(group) {
            let mut title = group.1.label().get().to_owned();
            if group.0 {
                title = format!("{} · {title}", L::SearchSimilar.get());
            }
            list = list.child(label(title, CAPTION, p.muted).px(10.).pt(11.).pb(4.));
            previous = Some(group);
        }
        list = list.child(result(s, hit, &query, session.selected == Some(i), p));
    }
    let hint = if session.loading() {
        Some(L::Working)
    } else if session.failed {
        Some(L::SearchFailed)
    } else if session.rows().is_empty() {
        Some(if query.is_empty() {
            L::SearchHint
        } else {
            L::SearchNone
        })
    } else {
        None
    };
    if let Some(hint) = hint {
        list = list.child(label(hint.get(), NAV, p.muted).padding(14.).wrap());
    }
    if !query.is_empty() {
        let action = match session.scope() {
            Some(Section::Contacts) => Some(L::SearchContacts),
            Some(Section::Reminders) => Some(L::Reminders),
            Some(Section::Calendar) => Some(L::FilterEvents),
            None | Some(Section::Mail) => Some(if s.screen != Screen::Mail {
                L::SearchMail
            } else if !s.unified {
                L::SearchFolder
            } else if s.pile == mail_engine::threads::Pile::Inbox {
                L::SearchInbox
            } else {
                L::SearchMail
            }),
            _ => None,
        };
        if let Some(action) = action {
            let scope = session.scope();
            list = list.child(
                press(
                    row()
                        .w_full()
                        .h(36.)
                        .px(10.)
                        .gap(8.)
                        .center_y()
                        .radius(6.)
                        .hover(p.hover)
                        .child(icon(&SEARCH, 15.).color(p.accent))
                        .child(label(action.get(), NAV_ON, p.accent)),
                    "search-in-view",
                    action.get(),
                    move |s| s.search_in_view(scope),
                )
                .press_on_return(),
            );
        }
    }
    col()
        .key("universal-panel")
        .w(626.)
        .min_h(0.)
        .radius(11.)
        .fill(p.card)
        .border(1., p.line)
        .shadow(6., 22., Color::BLACK.alpha(0.26))
        .hit()
        .child(scopes)
        .child(scroll(list).max_h(454.))
        .anchored_fit("mail-search-bar", Side::Bottom, Align::Center, 6.)
}
