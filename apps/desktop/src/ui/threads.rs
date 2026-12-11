use crate::ui::select::LightDismiss;
mod members;
use super::components::*;
use crate::{
    i18n::Label as L,
    organize::Destination,
    state::{Screen, State},
};
use mail_core::Uuid;
use mail_engine::threads::{Conversation, Member, Pile, ThreadEdit};
pub use members::thread_header;
use rune::{Color, El, Icon, TextStyle, col, el, icon, row};
use std::cmp::Reverse;

glyph!(THREAD_CHECK, "m5 12 4 4L19 6");
glyph!(THREAD_MOVE, "M12 5H4v14h16v-6M11 12l9-9m-6 0h6v6");
glyph!(
    THREAD_MERGE,
    "M6 4v3c0 3 6 3 6 7m6-10v3c0 3-6 3-6 7v6m-4-4 4 4 4-4"
);
glyph!(
    THREAD_SPLIT,
    "M12 20v-4c0-4-6-4-6-8V4m-3 3 3-3 3 3m3 9c0-4 6-4 6-8V4m-3 3 3-3 3 3"
);
glyph!(THREAD_BACK, "m14 6-6 6 6 6");

pub fn pile_name(pile: Pile) -> L {
    match pile {
        Pile::Inbox => L::AllInbox,
        Pile::ReplyLater => L::ReplyLater,
        Pile::SetAside => L::SetAside,
        Pile::Screener => L::Screener,
        Pile::Feed => L::Feed,
        Pile::PaperTrail => L::PaperTrail,
        Pile::ScreenedOut => L::ScreenedOut,
    }
}

glyph!(
    SCREENER,
    "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z M9 12l2 2 4-4"
);
glyph!(
    FEED,
    "M4 5h13v14H6a2 2 0 0 1-2-2z M17 9h3v8a2 2 0 0 1-2 2 M7 9h7 M7 13h7 M7 16h4"
);
glyph!(
    PAPER_TRAIL,
    "M6 3h12v18l-3-2-3 2-3-2-3 2z M9 8h6 M9 12h6 M9 16h3"
);
glyph!(
    SCREENED_OUT,
    "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18 M5.6 5.6l12.8 12.8"
);

pub fn pile_glyph(pile: Pile) -> &'static Icon {
    match pile {
        Pile::Inbox => &INBOX,
        Pile::ReplyLater => &CLOCK,
        Pile::SetAside => &BOOKMARK,
        Pile::Screener => &SCREENER,
        Pile::Feed => &FEED,
        Pile::PaperTrail => &PAPER_TRAIL,
        Pile::ScreenedOut => &SCREENED_OUT,
    }
}

fn subject(name: &str) -> &str {
    if name.trim().is_empty() {
        L::NoSubject.get()
    } else {
        name
    }
}

fn sender(from: &str) -> &str {
    let name = from.split_once(" <").map_or(from, |(name, _)| name);
    name.trim().trim_matches('"')
}

fn account_name(s: &State, account: Uuid) -> Option<&str> {
    s.accounts
        .iter()
        .find(|a| a.id == account)
        .map(|a| a.email.as_str())
}

fn action(
    p: Palette,
    key: &str,
    short: L,
    hint: L,
    glyph: &'static Icon,
    open: bool,
    f: impl Fn(&mut State) + 'static,
) -> El {
    let mut line = row()
        .w_full()
        .h(42.)
        .center_y()
        .gap(12.)
        .px(10.)
        .radius(6.)
        .hover(p.hover)
        .child(icon(glyph, 18.).color(p.muted))
        .child(
            label(short.get(), BODY, p.ink)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    if open {
        line = line.child(icon(&ARROW, 13.).color(p.muted));
    }
    press(line, key, hint.get(), f).help(hint.get())
}

pub fn organizer(s: &State, p: Palette, bounds: [f32; 2]) -> El {
    let kind = s.organize.target;
    let heading = kind.map_or(L::Organize, Destination::label);
    let mut header = row().w_full().center_y().gap(8.);
    if kind.is_some() {
        header = header.child(icon_button(
            p,
            "back-thread",
            L::Back,
            &THREAD_BACK,
            State::dismiss_organizer,
        ));
    }
    header = header
        .child(
            label(heading.get(), TextStyle::new(19., 650.), p.ink)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        )
        .child(icon_button(
            p,
            if kind.is_some() {
                "close-organizer"
            } else {
                "back-thread"
            },
            L::Cancel,
            &CLOSE,
            |s| s.screen = Screen::Mail,
        ));
    let mut card = col()
        .key("thread-organizer")
        .w((bounds[0] - 32.).clamp(1., 450.))
        .max_h((bounds[1] - 32.).max(1.))
        .role("dialog")
        .label(heading.get())
        .hit()
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(8., 28., Color::BLACK.alpha(0.25))
        .light_dismiss(State::dismiss_organizer)
        .padding(18.)
        .gap(12.)
        .child(header);
    if let Some(thread) = s.organizer_thread() {
        let contents = match kind {
            Some(kind) => destinations(s, p, thread, kind),
            None => actions(s, p, thread),
        };
        card = card.child(scroll(contents));
    }
    if s.busy.is_some() || !s.notice.is_empty() {
        card = card.child(notice(s, p));
    }
    col()
        .w_full()
        .h_full()
        .child(super::mailbox::workspace(s, p, bounds[0]))
        .child(
            el().key("organizer-backdrop")
                .absolute(0., 0.)
                .size(bounds[0], bounds[1])
                .center()
                .fill(Color::BLACK.alpha(0.32))
                .hit()
                .child(card),
        )
}

fn actions(s: &State, p: Palette, thread: &Conversation) -> El {
    let changed = s.organize.title.text.trim() != s.shown_title(thread);
    let rename = |s: &mut State| s.edit_thread(ThreadEdit::Rename(s.organize.title.text.clone()));
    let edit = field!(s, p, "local-title", L::PrivateTitle.get(), organize.title)
        .w(0.)
        .grow(1.)
        .min_w(0.)
        .on_submit(move |s: &mut State, _| {
            if s.busy.is_none()
                && s.organizer_thread()
                    .is_some_and(|t| s.shown_title(t) != s.organize.title.text.trim())
            {
                rename(s);
            }
        });
    let mut content = col()
        .gap(6.)
        .child(label(L::PrivateTitle.get(), META, p.muted))
        .child(row().w_full().center_y().gap(6.).child(edit).child(
            icon_button(p, "rename-thread", L::Rename, &THREAD_CHECK, rename).disabled(!changed),
        ))
        .child(el().w_full().h(1.).my(5.).fill(p.line));
    content = content
        .child(action(
            p,
            "add-to-thread",
            L::MoveMessage,
            L::AddToThread,
            &THREAD_MOVE,
            true,
            |s| s.choose_destination(Destination::Message),
        ))
        .child(action(
            p,
            "merge-threads",
            L::MergeConversations,
            L::MergeThreads,
            &THREAD_MERGE,
            true,
            |s| s.choose_destination(Destination::Conversation),
        ));
    if thread.members.len() > 1 {
        content = content.child(action(
            p,
            "split-thread",
            L::SplitMessage,
            L::SplitThread,
            &THREAD_SPLIT,
            false,
            |s| {
                if let Some(key) = s.organize.message.clone() {
                    s.edit_thread(ThreadEdit::Split(key));
                }
            },
        ));
    }
    content
}

fn destinations(s: &State, p: Palette, thread: &Conversation, kind: Destination) -> El {
    let search = field!(s, p, "target-search", L::FindThread.get(), organize.search)
        .autofocus()
        .on_input_change(|s: &mut State, _| {
            s.organize.selected_target = None;
            s.organize.target_limit = mail_core::PAGE_SIZE;
        });
    let query = s.organize.search.text.trim().to_lowercase();
    let mut matches: Vec<_> = s
        .book
        .conversations()
        .filter(|t| {
            t.id != thread.id
                && (query.is_empty()
                    || s.shown_title(t).to_lowercase().contains(&query)
                    || t.members.iter().any(|m| {
                        m.mail.from.to_lowercase().contains(&query)
                            || m.mail.subject.to_lowercase().contains(&query)
                            || account_name(s, m.key.account)
                                .is_some_and(|email| email.to_lowercase().contains(&query))
                    }))
        })
        .collect();
    matches.sort_by_cached_key(|t| {
        (
            Reverse(t.members.first().and_then(|m| m.mail.timestamp_ms())),
            t.id,
        )
    });
    let mut choices = col()
        .w_full()
        .gap(2.)
        .role("listbox")
        .label(L::FindThread.get())
        .focus_group()
        .focus_follows();
    if matches.is_empty() {
        choices = choices.child(label(L::NoThreads.get(), BODY, p.muted).padding(10.));
    }
    for t in matches.iter().take(s.organize.target_limit) {
        let Some(member) = t.members.first() else {
            continue;
        };
        let id = t.id;
        let active = s.organize.selected_target == Some(id);
        let name = subject(s.shown_title(t));
        let mut detail = sender(&member.mail.from).to_owned();
        if let Some(account) = account_name(s, member.key.account) {
            if !detail.is_empty() {
                detail.push_str(" · ");
            }
            detail.push_str(account);
        }
        let hint = format!("{name} · {detail}");
        let mut line = row()
            .w_full()
            .center_y()
            .gap(8.)
            .px(10.)
            .py(7.)
            .radius(6.)
            .fill(if active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(p.hover)
            .child(dot(account_tint(member.key.account), 6.))
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(2.)
                    .child(label(name, BODY, p.ink).truncate())
                    .child(label(detail, META, p.muted).truncate()),
            );
        if active {
            line = line.child(icon(&THREAD_CHECK, 16.).color(p.accent));
        }
        choices = choices.child(
            press(line, format!("target-{id}"), &hint, move |s| {
                s.organize.selected_target = Some(id)
            })
            .role("option")
            .focus_selected(active)
            .help(hint),
        );
    }
    if matches.len() > s.organize.target_limit {
        choices = choices.child(button(p, "more-targets", L::More, false, |s| {
            s.organize.target_limit = s.organize.target_limit.saturating_add(mail_core::PAGE_SIZE);
        }));
    }
    let source = match kind {
        Destination::Conversation => subject(s.shown_title(thread)),
        Destination::Message => subject(s.selected.as_ref().map_or("", |(mail, _)| &mail.subject)),
    };
    col()
        .w_full()
        .min_h(0.)
        .gap(8.)
        .child(label(source, META, p.muted).truncate())
        .child(search)
        .child(scroll(choices).max_h(288.))
        .child(
            row().w_full().child(el().grow(1.)).child(
                button(
                    p,
                    "confirm-target",
                    kind.label(),
                    true,
                    State::confirm_destination,
                )
                .disabled(s.organize.selected_target.is_none())
                .default_button(),
            ),
        )
}
