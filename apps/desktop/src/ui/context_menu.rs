//! Native secondary actions keep their own message identity, independent of the open reader.
use super::components::*;
use crate::ui::select::LightDismiss;
use crate::{
    comeback::{Anchor, Target},
    i18n::Label as L,
    state::{Action, Screen, State},
};
use mail_core::{Folder, Summary};
use mail_engine::{
    screener::Screening,
    threads::{MessageKey, Pile, ThreadEdit},
};
use rune::{Align, Cursor, El, Icon, PointerPress, Side, Tx, col, el, icon, row};

glyph!(
    PERSON,
    "M8.5 8a3.5 3.5 0 1 0 7 0 3.5 3.5 0 1 0-7 0 M4 20v-1a8 7 0 0 1 16 0v1"
);
glyph!(FILTER_LINES, "M3 5h18l-7 8v5l-4 2v-7z");
glyph!(COPY, "M8 8h12v13H8z M15 5V3H4v13h1");
glyph!(EXTERNAL, "M14 3h7v7 M21 3l-9 9 M10 5H4v15h15v-7");
glyph!(CHECKED, "m5 12 4 4L19 6");

/// The piles that keep a conversation for later; each asks when it returns.
const PILES: [(&str, L, &Icon, Pile); 2] = [
    ("context-later", L::ReplyLater, &CLOCK, Pile::ReplyLater),
    ("context-aside", L::SetAside, &BOOKMARK, Pile::SetAside),
];

pub(crate) struct MessageMenu {
    key: MessageKey,
    point: PointerPress,
    return_to: String,
    read: bool,
    starred: bool,
    choosing_folder: bool,
    choosing_route: bool,
    choosing_tags: bool,
    link: Option<String>,
    selection: Option<String>,
    sender: String,
}

pub(crate) fn trigger(element: El, key: MessageKey, mail: &Summary, return_to: String) -> El {
    let (read, starred, from) = (mail.read, mail.starred, mail.from.clone());
    element
        .focusable(true)
        .on_secondary_press(move |s: &mut State, point, tx| {
            if s.busy.is_none() && s.screen == Screen::Mail {
                s.message_menu = Some(MessageMenu {
                    sender: s
                        .selected
                        .as_ref()
                        .filter(|_| s.selected_key.as_ref() == Some(&key))
                        .map_or_else(|| from.clone(), |(_, l)| l.from.clone()),
                    key: key.clone(),
                    point,
                    return_to: return_to.clone(),
                    read,
                    starred,
                    choosing_folder: false,
                    choosing_route: false,
                    choosing_tags: false,
                    link: None,
                    selection: tx
                        .text_selection()
                        .filter(|_| return_to == "reader")
                        .map(|selected| selected.text().to_owned()),
                });
            }
        })
}

pub(super) fn link_menu(s: &mut State, url: &str, point: PointerPress, tx: &mut Tx) {
    if s.busy.is_some() || s.screen != Screen::Mail {
        return;
    }
    let (Some(key), Some((item, letter)), Some(url)) = (
        s.selected_key.as_ref(),
        s.selected.as_ref(),
        mail_core::message_link(url),
    ) else {
        return;
    };
    s.message_menu = Some(MessageMenu {
        key: key.clone(),
        sender: letter.from.clone(),
        point,
        return_to: "reader".into(),
        read: item.read,
        starred: item.starred,
        choosing_folder: false,
        choosing_route: false,
        choosing_tags: false,
        link: Some(url),
        selection: tx.text_selection().map(|sel| sel.text().to_owned()),
    });
}

fn folders<'a>(s: &'a State, key: &MessageKey) -> &'a [Folder] {
    s.sections
        .get(&key.account)
        .map(|section| section.folders.as_slice())
        .filter(|folders| !folders.is_empty())
        .or_else(|| (s.active == Some(key.account)).then_some(s.folders.as_slice()))
        .unwrap_or_default()
}

fn item(
    p: Palette,
    key: impl Into<String>,
    name: &str,
    glyph: &'static Icon,
    action: impl Fn(&mut State) + 'static,
) -> El {
    item_tx(p, key, name, glyph, move |s, _| action(s))
}

fn item_tx(
    p: Palette,
    key: impl Into<String>,
    name: &str,
    glyph: &'static Icon,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .w_full()
        .h(31.)
        .px(8.)
        .gap(9.)
        .center_y()
        .radius(5.)
        .focus_highlight(p.hover)
        .cursor(Cursor::Pointer)
        .key(key.into())
        .label(name)
        .role("menuitem")
        .focusable(true)
        .child(icon(glyph, 15.).color(p.muted))
        .child(label(name, NAV, p.ink).grow(1.).min_w(0.).truncate())
        .on_press(action)
}

fn separator(p: Palette) -> El {
    el().w_full().h(1.).my(3.).fill(p.line).a11y_hidden()
}

fn apply(s: &mut State, action: Action) {
    if let Some(menu) = s.message_menu.take() {
        s.change_at(menu.key, action);
    }
}

fn selection_actions(s: &State, p: Palette, count: usize) -> El {
    use crate::selection::{BulkMenu, Filing};
    let (read, star) = super::selection::flag_actions(s);
    let mut list = col()
        .items_stretch()
        .child(label(format!("{count} {}", L::Selected.get()), CAPTION, p.muted).padding(8.));
    for (key, name, glyph, action) in [
        (
            "context-read",
            if read { L::MarkRead } else { L::MarkUnread },
            &MAIL,
            Filing::Read(read),
        ),
        (
            "context-star",
            if star { L::Star } else { L::Unstar },
            &STAR,
            Filing::Star(star),
        ),
        ("context-archive", L::Archive, &INBOX, Filing::Archive),
        ("context-trash", L::Trash, &TRASH, Filing::Trash),
    ] {
        list = list.child(item(p, key, name.get(), glyph, move |s| {
            s.message_menu = None;
            s.file_selection(action.clone());
        }));
    }
    list = list.child(separator(p));
    for (key, name, glyph, pile) in PILES {
        list = list.child(item(p, key, name.get(), glyph, move |s| {
            if let Some(menu) = s.message_menu.take() {
                let anchor = Anchor::Point(menu.point, menu.return_to);
                s.open_return_menu(pile, Target::Selection, anchor);
            }
        }));
    }
    for (key, name, glyph, kind) in [
        ("context-tags", L::AddTag, &super::tags::TAG, BulkMenu::Tag),
        ("context-move", L::Move, &FOLDER, BulkMenu::Move),
    ] {
        list = list.child(item(p, key, name.get(), glyph, move |s| {
            s.message_menu = None;
            s.selection.menu = Some(kind);
        }));
    }
    list
}

fn actions(s: &State, p: Palette, menu: &MessageMenu) -> El {
    if menu.return_to != "reader" && s.selection.contains(&menu.key) {
        let count = s.selected_rows().len();
        if count > 1 {
            return selection_actions(s, p, count);
        }
    }
    let (read, starred) = (menu.read, menu.starred);
    let mut list = col().items_stretch();
    if let Some(selected) = &menu.selection {
        let text = selected.clone();
        list = list.child(item_tx(
            p,
            "context-copy",
            L::CopySelection.get(),
            &COPY,
            move |s, tx| {
                tx.copy(text.clone());
                s.message_menu = None;
            },
        ));
    }
    if let Some(link) = &menu.link {
        let url = link.clone();
        list = list.child(item_tx(
            p,
            "context-open-link",
            L::OpenLink.get(),
            &EXTERNAL,
            move |s, tx| {
                s.message_menu = None;
                super::link_prompt::request(s, &url, tx);
            },
        ));
        let url = link.clone();
        list = list.child(item_tx(
            p,
            "context-copy-link",
            L::CopyLink.get(),
            &COPY,
            move |s, tx| {
                s.message_menu = None;
                tx.copy(url.clone());
            },
        ));
    }
    if menu.link.is_some() || menu.selection.is_some() {
        list = list.child(separator(p));
    }
    for mode in s.reply_modes() {
        let (key, label, glyph) = super::mailbox::reply_action(mode);
        list = list.child(item(
            p,
            format!("context-{key}"),
            label.get(),
            glyph,
            move |s| {
                if let Some(menu) = s.message_menu.take() {
                    s.respond_to(menu.key, mode);
                }
            },
        ));
    }
    list = list.child(separator(p));
    if menu.return_to != "reader" && s.rows_selectable() {
        let chosen = s.selection.contains(&menu.key);
        list = list.child(
            item(p, "context-select", L::SelectMessage.get(), &CHECKED, |s| {
                if let Some(menu) = s.message_menu.take() {
                    s.toggle_row(&menu.key);
                }
            })
            .role("menuitemcheckbox")
            .checked(chosen),
        );
    }
    list = list
        .child(item(
            p,
            "context-read",
            if read { L::MarkUnread } else { L::MarkRead }.get(),
            &MAIL,
            move |s| apply(s, Action::Read(!read)),
        ))
        .child(item(
            p,
            "context-star",
            if starred { L::Unstar } else { L::Star }.get(),
            &STAR,
            move |s| apply(s, Action::Star(!starred)),
        ));
    if let Some(thread) = s.thread_for(&menu.key) {
        list = list.child(separator(p));
        for (key, name, glyph, pile) in PILES {
            list = list.child(item(p, key, name.get(), glyph, move |s| {
                if let Some(menu) = s.message_menu.take() {
                    let anchor = Anchor::Point(menu.point, menu.return_to);
                    s.open_return_menu(pile, Target::Message(menu.key), anchor);
                }
            }));
        }
        let pile = s.shown_pile(thread);
        if matches!(pile, Pile::ReplyLater | Pile::SetAside) {
            list = list.child(item(p, "context-inbox", L::ToInbox.get(), &INBOX, |s| {
                if let Some(menu) = s.message_menu.take() {
                    s.edit_thread_for(&menu.key, ThreadEdit::File(Pile::Inbox, None));
                }
            }));
        }
        list = list.child(item(
            p,
            "context-organize",
            L::Organize.get(),
            &THREAD,
            |s| {
                if let Some(menu) = s.message_menu.take() {
                    s.open_organizer_for(menu.key);
                }
            },
        ));
        list = list.child(
            item(p, "context-tags", L::Tags.get(), &super::tags::TAG, |s| {
                if let Some(menu) = &mut s.message_menu {
                    menu.choosing_tags = true;
                }
            })
            .expanded(false),
        );
    }
    if mail_engine::contacts::Contact::from_sender(menu.key.account, &menu.sender).is_some() {
        list = list.child(item(
            p,
            "context-contact",
            L::ViewSender.get(),
            &PERSON,
            |s| {
                if let Some(menu) = s.message_menu.take() {
                    s.contact_from_sender(menu.key.account, &menu.sender);
                }
            },
        ));
        list = list.child(item(
            p,
            "context-route",
            L::SenderDestination.get(),
            super::threads::pile_glyph(
                s.sender_route(&menu.sender)
                    .map_or(Pile::Inbox, |r| r.pile()),
            ),
            |s| {
                if let Some(menu) = &mut s.message_menu {
                    menu.choosing_route = true;
                }
            },
        ));
        list = list.child(item(
            p,
            "context-rule",
            L::RuleForSender.get(),
            &FILTER_LINES,
            |s| {
                if let Some(menu) = s.message_menu.take() {
                    s.rule_from_message(menu.key.account, &menu.sender);
                }
            },
        ));
    }
    let available = folders(s, &menu.key);
    list = list.child(separator(p));
    let archive = s.delete_behavior(menu.key.account) == mail_engine::DeleteBehavior::Archive;
    if !archive && available.iter().any(|f| f.id == menu.key.folder && f.inbox) {
        list = list.child(item(p, "context-archive", L::Archive.get(), &INBOX, |s| {
            apply(s, Action::Archive)
        }));
    }
    list.child(
        item(p, "context-move", L::Move.get(), &FOLDER, |s| {
            if let Some(menu) = &mut s.message_menu {
                menu.choosing_folder = true;
            }
        })
        .disabled(!available.iter().any(|f| f.id != menu.key.folder)),
    )
    .child(item(
        p,
        "context-trash",
        s.delete_label(menu.key.account).get(),
        if archive { &INBOX } else { &TRASH },
        |s| apply(s, Action::Trash),
    ))
}

/// Where this sender's mail goes, with the remembered choice checked.
fn routes(s: &State, p: Palette, menu: &MessageMenu) -> El {
    let current = s.sender_route(&menu.sender);
    let mut list = col()
        .child(item(p, "context-back", L::Back.get(), &ARROW, |s| {
            if let Some(menu) = &mut s.message_menu {
                menu.choosing_route = false;
            }
        }))
        .child(separator(p));
    for (screening, key, name) in [
        (Screening::Inbox, "route-inbox", L::Inbox),
        (Screening::Out, "route-out", L::ScreenOut),
    ] {
        let from = menu.sender.clone();
        list = list.child(
            item(
                p,
                key,
                name.get(),
                if current == Some(screening) {
                    &CHECKED
                } else {
                    super::threads::pile_glyph(screening.pile())
                },
                move |s| s.route_sender(from.clone(), screening),
            )
            .role("menuitemradio")
            .checked(current == Some(screening)),
        );
    }
    list
}

/// Tags for the message's conversation, checked when applied.
fn tag_choices(s: &State, p: Palette, menu: &MessageMenu) -> El {
    let mut list = col()
        .child(item(p, "context-back", L::Back.get(), &ARROW, |s| {
            if let Some(menu) = &mut s.message_menu {
                menu.choosing_tags = false;
            }
        }))
        .child(separator(p));
    let Some(target) = s.conversation_target(&menu.key) else {
        return list;
    };
    for tag in s.tags.book.tags() {
        let on = s.has_tag(&target, tag.id);
        let (target, id) = (target.clone(), tag.id);
        list = list.child(
            row()
                .w_full()
                .h(31.)
                .px(8.)
                .gap(9.)
                .center_y()
                .radius(5.)
                .focus_highlight(p.hover)
                .cursor(Cursor::Pointer)
                .key(format!("context-tag-{id}"))
                .label(&tag.name)
                .role("menuitemcheckbox")
                .checked(on)
                .focusable(true)
                .child(
                    row()
                        .w(15.)
                        .center()
                        .child(dot(super::tags::tag_color(tag.color, p), 9.)),
                )
                .child(label(&tag.name, NAV, p.ink).grow(1.).min_w(0.).truncate())
                .children(on.then(|| icon(&CHECKED, 14.).color(p.accent)))
                .on_press(move |s: &mut State| {
                    if s.busy.is_none() {
                        s.toggle_tag(target.clone(), id);
                    }
                }),
        );
    }
    if !s.tags.book.tags().is_empty() {
        list = list.child(separator(p));
    }
    list.child(item(
        p,
        "context-new-tag",
        L::NewTag.get(),
        &PLUS,
        move |s| {
            if let Some(menu) = s.message_menu.take() {
                let target = s.conversation_target(&menu.key);
                s.new_tag(target, &menu.return_to);
            }
        },
    ))
}

fn destinations(s: &State, p: Palette, menu: &MessageMenu) -> El {
    let mut list = col()
        .child(item(p, "context-back", L::Back.get(), &ARROW, |s| {
            if let Some(menu) = &mut s.message_menu {
                menu.choosing_folder = false;
            }
        }))
        .child(separator(p));
    for folder in folders(s, &menu.key)
        .iter()
        .filter(|f| f.id != menu.key.folder)
    {
        let (name, glyph) = super::folders::presentation(folder);
        let id = folder.id.clone();
        list = list.child(item(
            p,
            format!("context-folder-{id}"),
            name,
            glyph,
            move |s| apply(s, Action::Move(id.clone())),
        ));
    }
    list
}

pub(super) fn overlay(s: &State, p: Palette, bounds: [f32; 2], root: El) -> El {
    let Some(menu) = s.message_menu.as_ref().filter(|_| s.screen == Screen::Mail) else {
        return root;
    };
    let list = if menu.choosing_folder {
        destinations(s, p, menu)
    } else if menu.choosing_route {
        routes(s, p, menu)
    } else if menu.choosing_tags {
        tag_choices(s, p, menu)
    } else {
        actions(s, p, menu)
    };
    let surface = col()
        .key("message-menu")
        .role("menu")
        .label(
            if menu.choosing_folder {
                L::Move
            } else if menu.choosing_route {
                L::SenderDestination
            } else if menu.choosing_tags {
                L::Tags
            } else {
                L::MoreActions
            }
            .get(),
        )
        .focus_group()
        .items_stretch()
        .w(214_f32.min(bounds[0]))
        .radius(8.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(4., 15., rune::Color::BLACK.alpha(0.25))
        .padding(4.)
        .hit()
        .child(scroll(list))
        .light_dismiss(|s: &mut State| s.message_menu = None)
        .focus_return(menu.return_to.clone())
        .anchored_fit("message-menu-point", Side::Bottom, Align::Start, 0.);
    root.child(
        el().key("message-menu-point")
            .absolute(menu.point.x, menu.point.y)
            .size(0., 0.),
    )
    .child(surface)
}

#[cfg(test)]
mod tests;
