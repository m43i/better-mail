use super::components::*;
use super::folders::SEND as SENT_FOLDER;
use super::selection::{Look, decorate, drop_target, look};
use super::threads::*;
use crate::focus::Section;
use crate::selection::{DropTarget, Place};
use crate::{
    i18n::Label as L,
    state::{Action, Screen, State},
};
use mail_core::{Draft, ReplyMode, SpecialFolder};
use mail_engine::threads::{MessageKey, Pile};
use rune::{Color, El, TextStyle, col, el, icon, row};
glyph!(BOLT, "M13 3 5 14h6l-1 7 8-11h-6z");
glyph!(
    FOCUS,
    "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18 M12 7.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9 M12 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2"
);

pub(super) const COMPACT_WIDTH: f32 = 870.;
/// The panes beside the reader in a wide window.
const SIDEBAR_WIDTH: f32 = 232.;
const LIST_WIDTH: f32 = 316.;

impl State {
    fn reading_mail(&self) -> bool {
        (self.reader.pending.is_some() || self.selected.is_some()) && !self.reader_leaving()
            || self.triage.is_some()
    }

    pub(crate) fn message_list_visible(&self, compact: bool) -> bool {
        !compact || (!self.show_folders && !self.reading_mail())
    }
}

pub fn workspace(s: &State, p: Palette, width: f32) -> El {
    let compact = width < COMPACT_WIDTH;
    let show_folders = !compact || s.show_folders;
    let reading = s.reading_mail();
    let mut panes = row().key("mail-panes").w_full().grow(1.).min_h(0.);
    if compact {
        panes = reader::measure_reader(panes, true);
    }
    if show_folders {
        panes = panes.child(sidebar(s, p.sidebar(), compact));
    }
    if s.message_list_visible(compact) {
        panes = panes.child(message_list(s, p, compact));
    }
    if !compact && s.selected_rows().len() > 1 {
        panes = panes.child(super::selection::summary(s, p));
    } else if !compact || (!show_folders && reading) {
        let side = if compact {
            0.
        } else {
            SIDEBAR_WIDTH + LIST_WIDTH
        };
        panes = panes.child(reader(s, p, compact, width - side));
    }
    let mut root = col()
        .key("mail-shell")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(p.bg)
        .child(panes)
        .children(compact.then(|| super::sync_status::bar(s, p)));
    if s.busy.is_some() || !s.notice.is_empty() {
        root = root.child(
            row()
                .key("notice-bar")
                .w_full()
                .px(12.)
                .py(8.)
                .border_sides([1., 0., 0., 0.], p.rule)
                .child(notice(s, p)),
        );
    }
    root
}
/// Sidebar rows share one grid: 8pt pane inset, 10pt row inset, a 16pt icon column and a
/// 10pt gutter, so every label in the sidebar starts at the same x.
const ROW_INSET: f32 = 10.;
const ICON_COL: f32 = 16.;
const GUTTER: f32 = 10.;
const TEXT_X: f32 = ROW_INSET + ICON_COL + GUTTER;
fn nav_row(p: Palette, glyph: &'static rune::Icon, name: &str, active: bool, count: usize) -> El {
    let mut line = row()
        .w_full()
        .h(32.)
        .px(ROW_INSET)
        .gap(GUTTER)
        .radius(7.)
        .center_y()
        .fill(if active {
            p.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if active { p.selected } else { p.hover })
        .child(
            row()
                .w(ICON_COL)
                .center()
                .child(icon(glyph, 16.).color(if active { p.accent } else { p.muted })),
        )
        .child(
            label(
                name,
                if active { NAV_ON } else { NAV },
                if active {
                    p.sidebar_selected_text
                } else {
                    p.ink
                },
            )
            .truncate()
            .grow(1.)
            .shrink(),
        );
    if count > 0 {
        line = line.child(
            row()
                .min_w(22.)
                .h(18.)
                .px(5.)
                .center()
                .radius(9.)
                .fill(p.unread)
                .child(label(count.to_string(), FIGURE, p.ink)),
        );
    }
    line
}
fn sidebar(s: &State, p: Palette, compact: bool) -> El {
    let mut accounts = col().key("accounts").gap(1.).px(8.);
    for a in &s.accounts {
        let id = a.id;
        let expanded = s.expanded_accounts.contains(&id);
        let header = press(
            row()
                .w_full()
                .h(32.)
                .px(ROW_INSET)
                .gap(GUTTER)
                .radius(7.)
                .center_y()
                .hover(p.hover)
                .child(row().w(ICON_COL).center().child(dot(account_tint(id), 8.)))
                .child(label(&a.email, NAV, p.ink).truncate().grow(1.).shrink())
                .child(icon(if expanded { &DOWN } else { &ARROW }, 13.).color(p.faint)),
            format!("folders-{id}"),
            &a.email,
            move |s| {
                if expanded {
                    s.expanded_accounts.remove(&id);
                } else {
                    s.expanded_accounts.insert(id);
                }
            },
        );
        // A drag resting on a collapsed account opens it to show its folders.
        accounts = accounts.child(if expanded {
            header
        } else {
            let target = DropTarget::Account(id);
            let over = s
                .drag
                .as_ref()
                .is_some_and(|d| d.target.as_ref() == Some(&target));
            drop_target(
                if over {
                    header.fill(p.accent.alpha(0.12))
                } else {
                    header
                },
                target,
            )
        });
        if !expanded {
            continue;
        }
        let mut folders = col().gap(1.);
        if let Some(section) = s.sections.get(&id) {
            for f in &section.folders {
                let folder = f.id.clone();
                let active = s.collection.role.is_none()
                    && !s.unified
                    && s.active == Some(id)
                    && s.folder == folder;
                let (name, glyph) = super::folders::presentation(f);
                let target = DropTarget::Folder {
                    account: id,
                    folder: folder.clone(),
                };
                let drop = look(s, &target);
                let line = press(
                    row()
                        .w_full()
                        .h(30.)
                        .pl(TEXT_X)
                        .pr(ROW_INSET)
                        .gap(8.)
                        .center_y()
                        .radius(7.)
                        .fill(if active {
                            p.selected
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(if active { p.selected } else { p.hover })
                        .child(icon(glyph, 14.).color(if active { p.accent } else { p.faint }))
                        .child(
                            label(name, if active { NAV_ON } else { NAV }, p.ink)
                                .truncate()
                                .shrink(),
                        ),
                    format!("folder-{id}-{folder}"),
                    name,
                    move |s| s.account_folder(id, folder.clone()),
                );
                folders = folders.child(drop_target(decorate(line, p, drop), target));
            }
        }
        folders = folders.child(press(
            row()
                .w_full()
                .h(30.)
                .pl(TEXT_X)
                .pr(ROW_INSET)
                .gap(8.)
                .center_y()
                .radius(7.)
                .hover(p.hover)
                .child(icon(&PLUS, 14.).color(p.muted))
                .child(label(L::AddFolder.get(), NAV, p.muted).truncate().shrink()),
            format!("add-folder-{id}"),
            L::AddFolder.get(),
            move |s| {
                s.folder_name = Default::default();
                s.notice.clear();
                s.screen = Screen::NewFolder(id);
            },
        ));
        accounts = accounts.child(folders);
    }
    // What Focus lists that is unread: inbox mail, Set aside and starred mail.
    let unread = s.focus_unread();
    let header = row().h(HEADER_H).px(10.).center_y().child(
        press(
            row()
                .w_full()
                .h(40.)
                .gap(9.)
                .radius(9.)
                .center()
                .fill(p.accent)
                .hover(p.accent.mix(Color::WHITE, 0.1))
                .press(Color::BLACK.alpha(0.1))
                .child(icon(&PEN, 18.).color(p.on_accent))
                .child(label(L::NewMail.get(), NAV_ON, p.on_accent)),
            "compose",
            L::NewMail.get(),
            |s| s.compose(Draft::default()),
        )
        .press_on_return(),
    );
    let focus_active = s.in_focus();
    let inboxes_active = s.inbox_view_open() && !focus_active;
    let sidebar = col()
        .key("sidebar")
        .w(SIDEBAR_WIDTH)
        .h_full()
        .fill(p.side)
        .border_sides([0., 1., 0., 0.], p.rule)
        .child(header)
        .child(
            scroll(
                col()
                    .w_full()
                    .child(
                        col()
                            .px(8.)
                            .pt(4.)
                            .gap(1.)
                            .child(press(
                                nav_row(p, &FOCUS, L::Focus.get(), focus_active, unread),
                                "focus",
                                L::Focus.get(),
                                State::show_focus,
                            ))
                            .child({
                                let target = DropTarget::Pile(Pile::Inbox);
                                drop_target(
                                    decorate(
                                        press(
                                            nav_row(p, &INBOX, L::Inboxes.get(), inboxes_active, 0),
                                            "all-inboxes",
                                            L::Inboxes.get(),
                                            State::all_inboxes,
                                        ),
                                        p,
                                        look(s, &target),
                                    ),
                                    target,
                                )
                            })
                            .children(
                                s.shows_screener()
                                    .then(|| pile_link(s, p, Pile::Screener, "screener")),
                            )
                            .children(
                                [
                                    (SpecialFolder::Sent, L::SentMail, &SENT_FOLDER, "sent-mail"),
                                    (SpecialFolder::Drafts, L::Drafts, &PEN, "all-drafts"),
                                ]
                                .into_iter()
                                .map(
                                    |(role, title, glyph, key)| {
                                        press(
                                            nav_row(
                                                p,
                                                glyph,
                                                title.get(),
                                                s.collection.role == Some(role),
                                                0,
                                            ),
                                            key,
                                            title.get(),
                                            move |s| s.open_collection(role),
                                        )
                                    },
                                ),
                            )
                            .child(pile_link(s, p, Pile::ReplyLater, "reply-later"))
                            .child(pile_link(s, p, Pile::SetAside, "set-aside")),
                    )
                    .child(
                        row()
                            .h(36.)
                            .mt(14.)
                            .pl(8. + ROW_INSET)
                            .pr(12.)
                            .center_y()
                            .child(label(L::Accounts.get(), CAPTION, p.faint).grow(1.))
                            .child(glyph_button(p, "add-account", L::Add, &PLUS, 26., |s| {
                                s.login = Default::default();
                                s.notice.clear();
                                s.screen = Screen::Accounts;
                            })),
                    )
                    .child(accounts)
                    .child(tag_links(s, p)),
            )
            .grow(1.),
        );
    let sidebar = super::selection::drag_area(sidebar, Place::Sidebar);
    if compact { sidebar.grow(1.) } else { sidebar }
}
/// Device-local tags; each opens the conversations carrying it.
fn tag_links(s: &State, p: Palette) -> El {
    let mut links = col().px(8.).pb(12.).gap(1.).child(
        row()
            .h(36.)
            .mt(14.)
            .pl(ROW_INSET)
            .pr(4.)
            .center_y()
            .child(label(L::Tags.get(), CAPTION, p.faint).grow(1.))
            .child(glyph_button(
                p,
                "mail-new-tag",
                L::NewTag,
                &PLUS,
                26.,
                |s| s.new_tag(None, "mail-new-tag"),
            )),
    );
    if s.tags.book.tags().is_empty() {
        return links.child(label(L::NoTags.get(), META, p.faint).pl(TEXT_X).py(4.));
    }
    for tag in s.tags.book.tags() {
        let id = tag.id;
        let active = s.tags.mail == Some(id);
        let count = s.tag_count(id);
        let line = row()
            .w_full()
            .h(32.)
            .px(ROW_INSET)
            .gap(GUTTER)
            .radius(7.)
            .center_y()
            .fill(if active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(if active { p.selected } else { p.hover })
            .child(row().w(ICON_COL).center().child(super::tags::swatch(
                super::tags::tag_color(tag.color, p),
                10.,
            )))
            .child(
                label(
                    &tag.name,
                    if active { NAV_ON } else { NAV },
                    if active {
                        p.sidebar_selected_text
                    } else {
                        p.ink
                    },
                )
                .truncate()
                .grow(1.)
                .shrink(),
            );
        let target = DropTarget::Tag(id);
        let drop = look(s, &target);
        let line = if matches!(drop, Look::Over { .. }) {
            line
        } else {
            line.children((count > 0).then(|| label(count.to_string(), FIGURE, p.faint)))
        };
        let row_key = format!("mail-tag-{id}");
        let return_to = row_key.clone();
        // Editing lives in the tag's context menu (right-click, or Shift+F10 when focused).
        links = links.child(drop_target(
            decorate(
                press(line, row_key, &tag.name, move |s| s.show_tag(id)).on_secondary_press(
                    move |s: &mut State, point, _| {
                        if s.busy.is_none() {
                            s.tags.menu = Some(crate::tags::TagMenu {
                                id,
                                point,
                                return_to: return_to.clone(),
                            });
                        }
                    },
                ),
                p,
                drop,
            ),
            target,
        ));
    }
    links
}
fn pile_link(s: &State, p: Palette, pile: Pile, key: &str) -> El {
    let name = pile_name(pile);
    let count = s
        .book
        .conversations()
        .filter(|t| s.shown_pile(t) == pile)
        .map(|t| {
            if s.preferences.group_by_conversation {
                1
            } else {
                t.members.len()
            }
        })
        .sum();
    // Screened-out mail is reviewed from the Screener and highlights it.
    let active =
        s.unified && (s.pile == pile || (pile == Pile::Screener && s.pile == Pile::ScreenedOut));
    // The Screener sorts senders; conversations are filed into the other piles by hand.
    let target = (pile != Pile::Screener).then_some(DropTarget::Pile(pile));
    let drop = target.as_ref().map_or(Look::Idle, |t| look(s, t));
    let count = if matches!(drop, Look::Over { .. }) {
        0
    } else {
        count
    };
    let link = decorate(
        press(
            nav_row(p, pile_glyph(pile), name.get(), active, count),
            key,
            name.get(),
            move |s| s.show_pile(pile),
        ),
        p,
        drop,
    );
    match target {
        Some(target) => drop_target(link, target),
        None => link,
    }
}
/// Names a section of Focus above its first row.
fn section_heading(p: Palette, section: Section, count: usize, first: bool) -> El {
    let (key, name) = match section {
        Section::Back => ("focus-back", L::BackNow),
        Section::New => ("focus-new", L::NewMailSection),
        Section::Aside => ("focus-aside", L::SetAside),
        Section::Starred => ("focus-starred", L::FilterStarred),
    };
    row()
        .key(key)
        .w_full()
        .px(12.)
        .pt(if first { 4. } else { 14. })
        .pb(4.)
        .gap(6.)
        .center_y()
        .role("heading")
        .child(label(name.get(), CAPTION, p.muted).truncate().shrink())
        .child(label(count.to_string(), FIGURE, p.faint))
}
/// When the next conversation returns by itself, opening the pile it waits in.
fn next_return(s: &State, p: Palette) -> Option<El> {
    let waiting = s.waiting()?;
    let text = format!(
        "{}: {}",
        L::NextReturn.get(),
        crate::comeback::returns(waiting.next)
    );
    Some(press(
        row()
            .w_full()
            .min_h(34.)
            .mt(10.)
            .px(12.)
            .gap(8.)
            .center_y()
            .radius(8.)
            .hover(p.hover)
            .child(icon(&CLOCK, 14.).color(p.faint))
            .child(label(&text, META, p.muted).truncate().grow(1.).min_w(0.))
            .child(label(waiting.count.to_string(), FIGURE, p.faint)),
        "next-return",
        &text,
        move |s| s.show_pile(waiting.pile),
    ))
}
/// Inbox zero: what an empty Focus says instead of "No messages".
fn focus_empty(p: Palette) -> El {
    col()
        .key("focus-empty")
        .w_full()
        .py(48.)
        .px(16.)
        .gap(8.)
        .center()
        .child(icon(&THREAD_CHECK, 26.).color(p.accent))
        .child(label(L::FocusEmpty.get(), STRONG, p.ink))
        .child(
            label(L::FocusEmptyHint.get(), META, p.muted)
                .wrap()
                .max_w(240.)
                .align(rune::Align::Center),
        )
}
/// Power through as a labelled bar under the list header, with the number of messages it steps
/// through. It shows only when there is something to power through.
fn power_through_bar(s: &State, p: Palette) -> Option<El> {
    if s.triage.is_some() || s.selecting() {
        return None;
    }
    let count = s.power_through_count();
    if count == 0 {
        return None;
    }
    let name = format!("{} ({count})", L::PowerThrough.get());
    Some(
        row().w_full().px(8.).pb(8.).child(
            row()
                .key("power-through")
                .w_full()
                .h(40.)
                .pl(12.)
                .pr(10.)
                .gap(10.)
                .center_y()
                .radius(9.)
                .fill(p.accent.alpha(0.12))
                .border(1., p.accent.alpha(0.3))
                .hover(p.accent.alpha(0.2))
                .press(p.accent.alpha(0.28))
                .label(name.clone())
                .help(name)
                .role("button")
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                // Not held back while other work runs: the first message opens once it ends.
                .on_press(State::start_triage)
                .child(icon(&BOLT, 16.).color(p.accent))
                .child(
                    label(L::PowerThrough.get(), NAV_ON, p.ink)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(
                    row()
                        .key("power-through-count")
                        .min_w(22.)
                        .h(20.)
                        .px(6.)
                        .center()
                        .radius(10.)
                        .fill(p.accent)
                        .child(label(count.to_string(), FIGURE, p.on_accent)),
                )
                .child(icon(&ARROW, 13.).color(p.accent)),
        ),
    )
}
/// Accounts whose inbox could not be refreshed, each with a way to retry.
fn account_warnings(s: &State, p: Palette, mut list: El) -> El {
    for account in &s.accounts {
        let id = account.id;
        if let Some(group) = s.sections.get(&id)
            && !group.warning.is_empty()
        {
            list = list.child(
                row()
                    .w_full()
                    .mt(6.)
                    .pl(12.)
                    .pr(4.)
                    .py(4.)
                    .gap(8.)
                    .center_y()
                    .radius(8.)
                    .border(1., p.rule)
                    .child(dot(account_tint(id), 6.))
                    .child(
                        label(
                            format!("{} · {}", account.email, group.warning),
                            META,
                            p.muted,
                        )
                        .wrap()
                        .grow(1.)
                        .shrink(),
                    )
                    .child(glyph_button(
                        p,
                        &format!("retry-{id}"),
                        L::Refresh,
                        &REFRESH,
                        28.,
                        move |s| s.load_inbox(id, false),
                    )),
            );
        }
    }
    list
}
/// A quiet centred placeholder for empty lists.
fn empty(p: Palette) -> El {
    col()
        .key("no-messages")
        .w_full()
        .py(48.)
        .gap(10.)
        .center()
        .child(icon(&INBOX, 22.).color(p.faint))
        .child(label(L::NoMessages.get(), NAV, p.muted))
}
fn message_list(s: &State, p: Palette, compact: bool) -> El {
    let tag_view = s.tags.mail.and_then(|id| s.tags.book.get(id));
    let name = if let Some(tag) = tag_view {
        tag.name.as_str()
    } else if let Some(role) = s.collection.role {
        match role {
            SpecialFolder::Sent => L::SentMail.get(),
            SpecialFolder::Drafts => L::Drafts.get(),
        }
    } else if s.in_focus() {
        L::Focus.get()
    } else if s.unified {
        pile_name(s.pile).get()
    } else {
        s.folders
            .iter()
            .find(|f| f.id == s.folder)
            .map(|f| super::folders::presentation(f).0)
            .unwrap_or(L::Inbox.get())
    };
    let mut title = row().h(HEADER_H).pl(16.).pr(10.).gap(4.).center_y();
    if compact {
        title = title
            .pl(8.)
            .child(icon_button(p, "show-folders", L::Folders, &FOLDER, |s| {
                s.show_folders = true
            }));
    }
    title = title.child(label(name, HEADING, p.ink).grow(1.).truncate());
    if s.unified && matches!(s.pile, Pile::Screener | Pile::ScreenedOut) {
        let out = s.pile == Pile::ScreenedOut;
        title = title.child(
            icon_button(p, "screened-out", L::ScreenedOut, &SCREENED_OUT, move |s| {
                s.show_pile(if out {
                    Pile::Screener
                } else {
                    Pile::ScreenedOut
                })
            })
            .checked(out)
            .fill(if out { p.selected } else { Color::TRANSPARENT }),
        );
    }
    title = title.child(icon_button(p, "refresh", L::Refresh, &REFRESH, |s| {
        s.load_page(false)
    }));
    let selecting = s.selecting() && s.rows_selectable();
    let title = if selecting {
        super::selection::header(s, p)
    } else {
        title
    };

    let mut list = col().key("messages").gap(2.).px(8.).pb(12.);
    if tag_view.is_some() {
        let results = s.list_rows();
        if results.is_empty() {
            list = list.child(
                col()
                    .w_full()
                    .py(48.)
                    .gap(10.)
                    .center()
                    .child(icon(&super::tags::TAG, 22.).color(p.faint))
                    .child(label(L::NoTagged.get(), NAV, p.muted)),
            );
        }
        for row in results {
            list = list.child(entry(s, p, row.key, row.mail, row.date, row.address));
        }
    } else if let Some(role) = s.collection.role {
        list = collection_rows(s, p, role, list);
    } else if s.unified && s.pile != Pile::Inbox {
        let results = s.list_rows();
        if results.is_empty() {
            list = list.child(empty(p));
        }
        for row in results {
            list = list.child(entry(s, p, row.key, row.mail, row.date, row.address));
        }
    } else if s.in_focus() {
        let rows = s.list_rows();
        // Inbox zero only for the whole of Focus once everything has loaded; a search that
        // finds nothing is an ordinary empty result, and loading says so in the footer.
        if rows.is_empty() {
            if s.filters.applied != Default::default() {
                list = list.child(empty(p));
            } else if s.focus_loaded() {
                list = list.child(focus_empty(p));
            }
        }
        let shown = rows.len();
        let focus = s.focus();
        // New mail alone needs no heading: the list is already called Focus.
        let headed = focus
            .rows
            .iter()
            .any(|(section, _)| *section != Section::New);
        let mut section = None;
        for row in rows {
            let starts = focus.section(&row.key).filter(|at| Some(*at) != section);
            if let Some(at) = starts.filter(|_| headed) {
                list = list.child(section_heading(p, at, focus.count(at), section.is_none()));
            }
            section = starts.or(section);
            list = list.child(entry(s, p, row.key, row.mail, row.date, row.address));
        }
        if s.filters.applied == Default::default() {
            list = list.children(next_return(s, p));
        }
        list = account_warnings(s, p, list);
        if shown >= s.timeline_limit && s.focus().rows.len() > s.timeline_limit {
            list = list.child(more(button(
                p,
                "load-more",
                L::More,
                false,
                |s: &mut State| {
                    s.timeline_limit = s.timeline_limit.saturating_add(mail_core::PAGE_SIZE);
                },
            )));
        }
    } else if s.unified {
        let has_more = s
            .inbox_messages(s.preferences.group_by_conversation)
            .nth(s.timeline_limit)
            .is_some()
            || s.sections.values().any(|g| g.page.next.is_some());
        let rows = s.list_rows();
        let loading = s.sections.values().any(|g| g.loading.is_some());
        if rows.is_empty() && !loading && s.sections.values().all(|g| g.warning.is_empty()) {
            list = list.child(empty(p));
        }
        for row in rows {
            list = list.child(entry(s, p, row.key, row.mail, row.date, row.address));
        }
        list = account_warnings(s, p, list);
        // The sync footer says the inboxes are being checked; the list only offers more.
        if !loading && has_more {
            list = list.child(more(button(
                p,
                "load-more",
                L::More,
                false,
                State::more_inboxes,
            )));
        }
    } else if s.active.is_some() {
        let rows = s.list_rows();
        let has_rows = !rows.is_empty();
        for row in rows {
            list = list.child(entry(s, p, row.key, row.mail, row.date, row.address));
        }
        if !has_rows && s.busy.is_none() && s.page_loading.is_none() {
            list = list.child(empty(p));
        }
        if s.page.next.is_some() {
            list = list.child(more(button(p, "load-more", L::More, false, |s| {
                s.load_page(true)
            })));
        }
    }
    let pane = col()
        .key("message-list")
        .h_full()
        .fill(p.card)
        .border_sides([0., 1., 0., 0.], p.rule)
        .child(title)
        .children(selecting.then(|| super::selection::actions(s, p)))
        .children(
            // The day overview says it already, when the reader has room for it.
            (compact || s.reading_mail())
                .then(|| crate::calendar::overview::announcement(s, p))
                .flatten()
                .map(|line| row().w_full().px(8.).pb(8.).child(line)),
        )
        .children(power_through_bar(s, p))
        .children(super::mail_search::chips(s, p).map(|chips| col().px(12.).pb(10.).child(chips)))
        .child(scroll(list).grow(1.))
        .children((!compact).then(|| super::sync_status::bar(s, p)));
    if compact {
        pane.grow(1.).shrink().min_w(0.)
    } else {
        pane.w(LIST_WIDTH)
    }
}
fn collection_rows(s: &State, p: Palette, role: SpecialFolder, mut list: El) -> El {
    let accounts = &s.collection.accounts;
    let mut count = 0;
    for a in &s.accounts {
        let Some(g) = accounts.get(&a.id) else {
            continue;
        };
        if !g.warning.is_empty() {
            list = list.child(
                label(format!("{} · {}", a.email, g.warning), META, p.muted)
                    .wrap()
                    .padding(8.),
            );
        }
        if role != SpecialFolder::Drafts {
            continue;
        }
        for (id, subject) in &g.drafts {
            let (account, id) = (a.id, *id);
            let subject = s
                .draft_window
                .filter(|w| w.account == account && w.id == id)
                .map(|_| &s.composer.subject.text)
                .or_else(|| {
                    s.parked_drafts
                        .iter()
                        .find(|(w, _)| w.account == account && w.id == id)
                        .map(|(_, c)| &c.subject.text)
                })
                .unwrap_or(subject);
            let name = if subject.is_empty() {
                L::NoSubject.get()
            } else {
                subject
            };
            count += 1;
            list = list.child(press(
                row()
                    .w_full()
                    .min_h(50.)
                    .px(10.)
                    .gap(8.)
                    .center_y()
                    .radius(7.)
                    .hover(p.hover)
                    .child(icon(&PEN, 15.).color(p.muted))
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .child(label(name, NAV_ON, p.ink).truncate())
                            .child(label(&a.email, META, p.muted).truncate()),
                    ),
                format!("draft-{id}"),
                name,
                move |s| s.resume_from(account, id),
            ));
        }
    }
    let rows = s.list_rows();
    count += rows.len();
    for row in rows {
        list = list.child(entry(s, p, row.key, row.mail, row.date, row.address));
    }
    if accounts.values().any(|g| g.loading.is_some()) {
        list = list.child(label(L::Working.get(), META, p.muted).padding(10.));
    } else if count == 0 && accounts.values().all(|g| g.warning.is_empty()) {
        list = list.child(empty(p));
    }
    if accounts.values().any(|g| g.page.next.is_some()) {
        list = list.child(more(button(p, "load-more", L::More, false, |s| {
            s.load_collection(true, false)
        })));
    }
    list
}
fn more(control: El) -> El {
    row().w_full().pt(8.).center().child(control)
}
/// A list row is a full-width card: sender, subject and account share its left edge, and the
/// star, the Set aside mark in Focus, the unread dot and the date sit on its right edge. Chosen
/// rows take an accent tint and outline; the open message takes the quieter selected fill.
fn entry(
    s: &State,
    p: Palette,
    key: MessageKey,
    item: &mail_core::Summary,
    date: Option<i64>,
    address: Option<&str>,
) -> El {
    let account = key.account;
    let thread = s
        .thread_for(&key)
        .filter(|_| s.preferences.group_by_conversation);
    let selecting = s.selecting() && s.rows_selectable();
    let chosen = selecting && s.selection.contains(&key);
    // In selection mode only the chosen rows are highlighted.
    let open = !chosen
        && (!selecting
            && (s.reader.pending.is_some() || s.selected.is_some())
            && (s.selected_key.as_ref() == Some(&key)
                || thread
                    .zip(s.current_thread())
                    .is_some_and(|(a, b)| a.id == b.id)));
    let subject = thread
        .filter(|t| !s.shown_name(t).is_empty())
        .map(|t| s.shown_name(t))
        .unwrap_or(&item.subject);
    let subject = if subject.is_empty() {
        L::NoSubject.get()
    } else {
        subject
    };
    let unread = !item.read;
    let correspondent = if s.collection.role.is_some() && !item.to.is_empty() {
        &item.to
    } else {
        &item.from
    };
    let shown = correspondent.split(" <").next().unwrap_or(correspondent);
    let shown = shown.trim_matches('"');
    let record = item.clone();
    let mut top = row().w_full().gap(6.).center_y().child(
        label(shown, if unread { NAV_ON } else { NAV }, p.ink)
            .truncate()
            .grow(1.)
            .shrink(),
    );
    if item.starred {
        top = top.child(icon(&STAR, 12.).color(p.accent));
    }
    // In Focus a Set aside row says why it is listed.
    if s.in_focus()
        && s.thread_for(&key)
            .is_some_and(|t| s.shown_pile(t) == Pile::SetAside)
    {
        top = top.child(icon(&BOOKMARK, 12.).color(p.muted).help(L::SetAside.get()));
    }
    if unread {
        top =
            top.child(dot(p.accent, 7.).key(format!("unread-{account}-{}-{}", key.folder, key.id)));
    }
    let filed = s.thread_for(&key);
    // Focus lists returned conversations under their own heading.
    if !s.in_focus() && filed.is_some_and(|t| s.is_back(t)) {
        top = top.child(icon(&CLOCK, 12.).color(p.accent).help(L::BackNow.get()));
    }
    if let Some(at) = filed.and_then(|t| s.returns_at(t)) {
        // What waits is read by when it returns, not by when it arrived.
        let when = crate::comeback::returns(at);
        let help = format!("{} {when}", L::Returns.get());
        top = top
            .child(icon(&CLOCK, 12.).color(p.muted))
            .child(label(when, FIGURE, p.muted).help(help));
    } else if let Some(timestamp) = date.and_then(chrono::DateTime::from_timestamp_millis) {
        top = top.child(label(
            s.calendar.message_date(timestamp),
            FIGURE,
            if unread { p.accent } else { p.faint },
        ));
    }
    let mut middle = row().w_full().gap(6.).center_y().child(
        label(
            subject,
            if unread { NAV_ON } else { NAV },
            if unread { p.ink } else { p.muted },
        )
        .truncate()
        .grow(1.)
        .shrink(),
    );
    if let Some(t) = thread
        && t.members.len() > 1
    {
        middle = middle.child(
            row()
                .h(18.)
                .px(6.)
                .gap(3.)
                .center_y()
                .radius(9.)
                .fill(if chosen || open { p.bg } else { p.hover })
                .child(icon(&THREAD, 11.).color(p.muted))
                .child(label(t.members.len().to_string(), FIGURE, p.muted)),
        );
    }
    let tags = s
        .thread_for(&key)
        .map(|t| s.shown_tags(&mail_engine::tags::TagTarget::Conversation(t.id)))
        .unwrap_or_default();
    let mut text = col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .gap(if s.preferences.compact_list { 1. } else { 3. })
        .child(top)
        .child(middle);
    if !tags.is_empty() {
        text = text.child(super::tags::chips(p, &tags, 2).pt(1.));
    }
    if s.preferences.show_snippets && !item.snippet.is_empty() {
        text = text.child(
            label(&item.snippet, META, p.muted)
                .key(format!("snippet-{account}-{}-{}", key.folder, key.id))
                .truncate(),
        );
    }
    if let Some(address) = address {
        text = text.child(
            row()
                .gap(6.)
                .center_y()
                .child(dot(account_tint(account), 6.))
                .child(label(address, META, p.faint).truncate().shrink()),
        );
    }
    let trigger_key = if s.unified
        && s.sections
            .get(&account)
            .is_none_or(|section| section.inbox != key.folder)
    {
        format!(
            "filed-message-{account}-{}-{}-{}",
            key.folder.len(),
            key.folder,
            key.id
        )
    } else {
        format!("message-{account}-{}", item.id)
    };
    let fill = if chosen {
        p.accent.alpha(0.14)
    } else if open {
        p.selected
    } else {
        Color::TRANSPARENT
    };
    let entry = row()
        .w_full()
        .px(12.)
        .py(if s.preferences.compact_list { 4. } else { 10. })
        .radius(8.)
        .fill(fill)
        .border(
            1.,
            if chosen {
                p.accent.alpha(0.55)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(if chosen || open { fill } else { p.hover })
        .a11y_selected(chosen)
        .child(text);
    if s.edits.is_arrival(&key) {
        return entry.key(trigger_key).label(subject);
    }
    if s.collection.role == Some(SpecialFolder::Drafts) {
        return press(entry, &trigger_key, subject, move |s| {
            s.resume_server_draft(key.clone())
        });
    }
    let menu_key = key.clone();
    let open = key.clone();
    let entry = super::selection::row_behaviour(
        entry
            .key(trigger_key.clone())
            .label(subject)
            .role("button")
            .focusable(true)
            .cursor(rune::Cursor::Pointer),
        s,
        key,
        move |s| s.open_mail_at(open.clone(), record.clone()),
    );
    super::context_menu::trigger(entry, menu_key, item, trigger_key)
}
mod reader;
use reader::reader;
pub(super) use reader::reply_action;

pub(super) mod body;
use body::message_body;
