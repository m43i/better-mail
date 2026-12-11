//! Choosing several rows: check boxes, the bulk toolbar and its menus, sidebar drop targets
//! and the pile of cards that follows the pointer while rows are dragged.
use super::components::*;
use crate::ui::select::LightDismiss;
use crate::{
    i18n::Label as L,
    selection::{BulkMenu, DropTarget, Filing, MailDrag, Place, SPRING_LOAD},
    state::State,
};
use mail_engine::{
    tags::TagTarget,
    threads::{MessageKey, Pile},
};
use rune::{Align, Color, Cursor, DragPayload, El, Side, Spring, col, el, icon, row};

glyph!(CHECK, "m6 12.5 4 4 8-9");
glyph!(
    CHECKLIST,
    "M4 6.5l1.6 1.6L8.5 5 M4 13.5l1.6 1.6 2.9-3.1 M11 7h9 M11 14h9 M4 19h4 M11 19h9"
);
glyph!(STACK, "M5 9h14v11H5z M7 6h10 M9 3h6");

/// Width of the dragged cards and where the pointer holds them.
const CARD: [f32; 2] = [252., 62.];
const GRAB: [f32; 2] = [30., 24.];
/// Cards shrink to this while over the sidebar, so the rows under them stay readable.
const SIDEBAR_SCALE: f32 = 0.58;

/// The round check box at the start of a row. Hidden until the row is hovered unless the list
/// is in selection mode.
pub(super) fn row_check(s: &State, p: Palette, key: &MessageKey, element: String) -> El {
    let on = s.selection.contains(key);
    let target = key.clone();
    let mut check = row()
        .key(element)
        .size(18., 18.)
        .radius(9.)
        .center()
        .border(1.5, if on { p.accent } else { p.muted })
        .fill(if on { p.accent } else { p.card })
        .hover_border(p.accent)
        .cursor(Cursor::Pointer)
        .role("checkbox")
        .checked(on)
        .label(L::SelectMessage.get())
        .focusable(true)
        .children(on.then(|| icon(&CHECK, 13.).color(p.on_accent)))
        .on_press(move |s: &mut State| {
            if s.busy.is_none() {
                s.toggle_row(&target);
            }
        });
    if !s.selecting() {
        check = check.group_opacity(0., 1.);
    }
    check
}

/// Makes a list row choose, open and drag: Ctrl/Cmd and Shift clicks change the selection,
/// a plain click opens the message, and dragging carries the row or the whole selection.
pub(super) fn row_behaviour(
    entry: El,
    s: &State,
    key: MessageKey,
    open: impl Fn(&mut State) + 'static,
) -> El {
    let dragged = s.drag.as_ref().is_some_and(|d| d.rows.contains(&key));
    let source = key.clone();
    entry
        .hover_group()
        .opacity(if dragged { 0.38 } else { 1. })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if s.busy.is_none() && !s.click_row(&key, tx.mods()) {
                open(s);
            }
        })
        .on_drag_payload(move |s: &State| {
            (s.busy.is_none() && s.rows_selectable())
                .then(|| DragPayload::new(MailDrag(s.rows_for(&source))))
        })
        .drag_preview_opacity(0.)
        .on_payload_drag_start(|s: &mut State, payload: &DragPayload, _: &mut rune::Tx| {
            s.begin_drag(payload)
        })
        .on_payload_drag_end(|s: &mut State, _, _: &mut rune::Tx| s.end_drag())
}

/// Tracks the pointer over an area that is not itself a target.
pub(super) fn drag_area(element: El, place: Place) -> El {
    element
        .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<MailDrag>())
        .on_payload_hover(move |s: &mut State, hover: &rune::PayloadHover, tx| {
            tx.animated();
            s.drag_over(
                place.clone(),
                hover.point().map(|p| [p.window_x, p.window_y]),
            );
        })
}

/// Makes a sidebar row take dragged rows. Targets that would change none of them stay inert.
pub(super) fn drop_target(element: El, target: DropTarget) -> El {
    let (accepts, hovered) = (target.clone(), target.clone());
    let element = element
        .accepts_payload(move |s: &State, payload: &DragPayload| {
            payload
                .downcast_ref::<MailDrag>()
                .is_some_and(|MailDrag(rows)| s.accepts_drop(rows, &accepts))
        })
        .on_payload_hover(move |s: &mut State, hover: &rune::PayloadHover, tx| {
            tx.animated();
            if s.drag_over(
                Place::Target(hovered.clone()),
                hover.point().map(|p| [p.window_x, p.window_y]),
            ) {
                tx.wake_after(std::time::Duration::from_secs_f64(SPRING_LOAD));
            }
        });
    if target.filing().is_none() {
        return element;
    }
    element.on_payload_drop(move |s: &mut State, payload: &DragPayload, _, _| {
        if let Some(MailDrag(rows)) = payload.downcast_ref::<MailDrag>() {
            s.drop_rows(rows, &target);
        }
    })
}

/// How a sidebar row looks while rows are dragged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Look {
    Idle,
    /// Takes none of the dragged rows.
    Muted,
    /// Takes `eligible` of `total` rows.
    Open {
        eligible: usize,
        total: usize,
    },
    Over {
        eligible: usize,
        total: usize,
    },
}

pub(super) fn look(s: &State, target: &DropTarget) -> Look {
    let Some(drag) = &s.drag else {
        return Look::Idle;
    };
    let over = drag.target.as_ref() == Some(target);
    let total = drag.rows.len();
    let eligible = match s.drag_plan(target) {
        Some(plan) => plan.eligible(),
        None => total,
    };
    if eligible == 0 {
        Look::Muted
    } else if over {
        Look::Over { eligible, total }
    } else {
        Look::Open { eligible, total }
    }
}

/// Draws a row's drop state: muted when it takes none of the rows, and an accent fill with the
/// count it takes while the pointer is over it. Rows that take them otherwise look as usual.
pub(super) fn decorate(element: El, p: Palette, look: Look) -> El {
    match look {
        Look::Idle | Look::Open { .. } => element,
        Look::Muted => element.opacity(0.4),
        Look::Over { eligible, total } => element
            .fill(p.accent.alpha(0.16))
            .border(1.5, p.accent)
            .child(count_pill(p, eligible, total)),
    }
}

fn count_pill(p: Palette, eligible: usize, total: usize) -> El {
    let text = if eligible == total {
        eligible.to_string()
    } else {
        format!("{eligible} {} {total}", L::OutOf.get())
    };
    row()
        .key("drop-count")
        .h(18.)
        .px(6.)
        .center()
        .radius(9.)
        .fill(p.accent)
        .child(label(text, FIGURE, p.on_accent))
}

/// The header button that turns check boxes on for every row.
pub(super) fn select_button(p: Palette) -> El {
    icon_button(p, "select-messages", L::SelectMessages, &CHECKLIST, |s| {
        s.selection.picking = true
    })
}

/// The list header in selection mode: the count, Select all and a way out.
pub(super) fn header(s: &State, p: Palette) -> El {
    let count = s.selected_rows().len();
    row()
        .key("selection-header")
        .h(HEADER_H)
        .pl(8.)
        .pr(10.)
        .gap(6.)
        .center_y()
        .child(icon_button(
            p,
            "clear-selection",
            L::ClearSelection,
            &CLOSE,
            State::clear_selection,
        ))
        .child(
            label(format!("{count} {}", L::Selected.get()), HEADING, p.ink)
                .key("selection-count")
                .grow(1.)
                .truncate(),
        )
        .child(
            button_surface(p, "select-all", L::SelectAll, false)
                .h(28.)
                .on_press(|s: &mut State| {
                    if s.busy.is_none() {
                        s.select_all()
                    }
                }),
        )
}

/// Positive flag actions apply whenever at least one selected row lacks the flag.
pub(super) fn flag_actions(s: &State) -> (bool, bool) {
    s.list_rows()
        .into_iter()
        .filter(|row| s.selection.contains(&row.key))
        .fold((false, false), |(read, star), row| {
            (read || !row.mail.read, star || !row.mail.starred)
        })
}

/// Bulk actions for the chosen rows.
pub(super) fn actions(s: &State, p: Palette) -> El {
    let none = s.selected_rows().is_empty() || s.busy.is_some();
    let (unread, unstarred) = flag_actions(s);
    let file = |key: &str, name: L, glyph: &'static rune::Icon, filing: Filing| {
        icon_button(p, key, name, glyph, move |s| {
            s.file_selection(filing.clone())
        })
        .disabled(none)
    };
    let menu = |key: &'static str, name: L, glyph: &'static rune::Icon, kind: BulkMenu| {
        let open = s.selection.menu == Some(kind);
        icon_button(p, key, name, glyph, move |s| {
            s.selection.menu = if open { None } else { Some(kind) };
        })
        .expanded(open)
        .fill(if open { p.selected } else { Color::TRANSPARENT })
        .disabled(none)
    };
    row()
        .key("bulk-actions")
        .w_full()
        .px(10.)
        .pb(8.)
        .gap(2.)
        .center_y()
        .child(file(
            "bulk-read",
            if unread { L::MarkRead } else { L::MarkUnread },
            &MAIL,
            Filing::Read(unread),
        ))
        .child(file(
            "bulk-star",
            if unstarred { L::Star } else { L::Unstar },
            &STAR,
            Filing::Star(unstarred),
        ))
        .child(file("bulk-archive", L::Archive, &INBOX, Filing::Archive))
        .child(file("bulk-trash", L::Trash, &TRASH, Filing::Trash))
        .child(el().w(1.).h(18.).mx(3.).fill(p.line))
        .child(file(
            "bulk-later",
            L::ReplyLater,
            &CLOCK,
            Filing::Pile(Pile::ReplyLater),
        ))
        .child(file(
            "bulk-aside",
            L::SetAside,
            &BOOKMARK,
            Filing::Pile(Pile::SetAside),
        ))
        .child(menu(
            "bulk-tag",
            L::AddTag,
            &super::tags::TAG,
            BulkMenu::Tag,
        ))
        .child(menu("bulk-move", L::Move, &FOLDER, BulkMenu::Move))
}

fn menu_item(
    p: Palette,
    key: String,
    name: &str,
    leading: El,
    trailing: Option<El>,
    enabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    row()
        .key(key)
        .w_full()
        .h(31.)
        .px(8.)
        .gap(9.)
        .center_y()
        .radius(5.)
        .focus_highlight(p.hover)
        .hover(p.hover)
        .cursor(Cursor::Pointer)
        .label(name)
        .role("menuitem")
        .focusable(true)
        .disabled(!enabled)
        .opacity(if enabled { 1. } else { 0.45 })
        .child(row().w(15.).center().child(leading))
        .child(label(name, NAV, p.ink).grow(1.).min_w(0.).truncate())
        .children(trailing)
        .on_press(move |s: &mut State| {
            if enabled && s.busy.is_none() {
                action(s);
            }
        })
}

/// Folders of the accounts the chosen rows belong to, each with how many rows it takes.
fn move_menu(s: &State, p: Palette) -> El {
    let rows = s.selected_rows();
    let mut list = col().items_stretch();
    for account in &s.accounts {
        if !rows.iter().any(|r| r.account == account.id) {
            continue;
        }
        list = list.child(
            row()
                .h(26.)
                .px(8.)
                .gap(7.)
                .center_y()
                .child(dot(account_tint(account.id), 6.))
                .child(label(&account.email, CAPTION, p.faint).truncate()),
        );
        for folder in s.account_folders(account.id) {
            let filing = Filing::Folder {
                account: account.id,
                folder: folder.id.clone(),
            };
            let plan = s.plan(&rows, &filing);
            let (name, glyph) = super::folders::presentation(folder);
            let count = (plan.eligible() > 0 && plan.eligible() < rows.len())
                .then(|| label(plan.eligible().to_string(), FIGURE, p.faint));
            list = list.child(menu_item(
                p,
                format!("bulk-folder-{}-{}", account.id, folder.id),
                name,
                icon(glyph, 15.).color(p.muted),
                count,
                plan.eligible() > 0,
                move |s| s.file_selection(filing.clone()),
            ));
        }
    }
    list
}

/// Tags for the chosen rows' conversations, checked when every one carries it.
fn tag_menu(s: &State, p: Palette) -> El {
    let rows = s.selected_rows();
    let mut list = col().items_stretch();
    for tag in s.tags.book.tags() {
        let id = tag.id;
        let plan = s.plan(&rows, &Filing::Tag(id));
        let all = plan.eligible() == 0
            && rows.iter().any(|r| {
                s.conversation_target(r)
                    .is_some_and(|t: TagTarget| s.has_tag(&t, id))
            });
        list = list.child(
            menu_item(
                p,
                format!("bulk-tag-{id}"),
                &tag.name,
                dot(super::tags::tag_color(tag.color, p), 9.),
                all.then(|| icon(&CHECK, 14.).color(p.accent)),
                plan.eligible() > 0,
                move |s| s.file_selection(Filing::Tag(id)),
            )
            .role("menuitemcheckbox")
            .checked(all),
        );
    }
    if s.tags.book.tags().is_empty() {
        list = list.child(label(L::NoTags.get(), META, p.faint).padding(8.));
    }
    list
}

/// The open bulk menu, anchored to its toolbar button.
pub(super) fn menu_overlay(s: &State, p: Palette, root: El) -> El {
    let Some(kind) = s.selection.menu.filter(|_| s.selecting()) else {
        return root;
    };
    let (anchor, name, list) = match kind {
        BulkMenu::Move => ("bulk-move", L::Move, move_menu(s, p)),
        BulkMenu::Tag => ("bulk-tag", L::AddTag, tag_menu(s, p)),
    };
    root.child(
        col()
            .key("bulk-menu")
            .role("menu")
            .label(name.get())
            .focus_group()
            .items_stretch()
            .w(236.)
            .radius(8.)
            .border(1., p.line)
            .fill(p.card)
            .shadow(4., 15., Color::BLACK.alpha(0.25))
            .padding(4.)
            .hit()
            .child(scroll(list))
            .light_dismiss(|s: &mut State| s.selection.menu = None)
            .focus_return(anchor)
            .anchored_fit(anchor, Side::Bottom, Align::Start, 4.),
    )
}

/// The reading pane while several rows are chosen.
pub(super) fn summary(s: &State, p: Palette) -> El {
    let count = s.selected_rows().len();
    let card = |dx: f32, dy: f32, turn: f32, fill: Color| {
        el().absolute(18. + dx, 14. + dy)
            .size(92., 62.)
            .radius(10.)
            .fill(fill)
            .border(1., p.line)
            .rotate(turn)
            .shadow(3., 10., Color::BLACK.alpha(0.12))
    };
    let pile = el()
        .size(128., 96.)
        .child(card(-8., 6., -0.12, p.card))
        .child(card(8., 4., 0.1, p.card))
        .child(
            card(0., 0., 0., p.selected).child(
                col()
                    .w_full()
                    .h_full()
                    .center()
                    .child(icon(&STACK, 24.).color(p.accent)),
            ),
        );
    col()
        .key("selection-summary")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(p.bg)
        .center()
        .gap(12.)
        .px(32.)
        .child(pile)
        .child(label(
            format!("{count} {}", L::Selected.get()),
            TITLE,
            p.ink,
        ))
        .child(
            label(L::SelectionHint.get(), NAV, p.muted)
                .wrap()
                .max_w(320.)
                .align(Align::Center),
        )
        .child(button(
            p,
            "summary-clear",
            L::ClearSelection,
            false,
            State::clear_selection,
        ))
}

/// The dragged rows as a small pile of cards. Each card follows the pointer on its own spring,
/// so the pile trails and settles; over the sidebar it shrinks toward the pointer. Reduce
/// Motion lands the springs at once.
pub(super) fn drag_overlay(s: &State, p: Palette, root: El) -> El {
    let Some(drag) = &s.drag else {
        return root;
    };
    let Some([x, y]) = drag.pointer else {
        return root;
    };
    let first = s
        .list_rows()
        .into_iter()
        .find(|r| drag.rows.first() == Some(&r.key));
    let count = drag.rows.len();
    let scale = if drag.in_sidebar { SIDEBAR_SCALE } else { 1. };
    let [left, top] = [x - GRAB[0], y - GRAB[1]];
    let mut root = root;
    // Back cards first; each trails a little more and leans a little further.
    for layer in (0..count.min(3)).rev() {
        let depth = layer as f32;
        let spring = Spring::new(0.2 + 0.1 * depth, 0.32);
        let mut card = col()
            .key(format!("drag-card-{layer}"))
            .absolute(left + 5. * depth, top + 5. * depth)
            .size(CARD[0], CARD[1])
            .px(14.)
            .py(10.)
            .gap(3.)
            .radius(10.)
            .fill(if layer == 0 {
                p.card
            } else {
                p.card.mix(p.bg, 0.4)
            })
            .border(
                1.,
                if layer == 0 {
                    p.accent.alpha(0.55)
                } else {
                    p.line
                },
            )
            .shadow(6. + 3. * depth, 18., Color::BLACK.alpha(0.22))
            .rotate([0., 0.035, -0.05][layer])
            .origin(GRAB[0] / CARD[0], GRAB[1] / CARD[1])
            .scale(scale)
            .motion(spring)
            .inert()
            .a11y_hidden();
        if layer == 0
            && let Some(row) = &first
        {
            let from = row.mail.from.split(" <").next().unwrap_or(&row.mail.from);
            card = card
                .child(label(from.trim_matches('"'), NAV_ON, p.ink).truncate())
                .child(label(&row.mail.subject, META, p.muted).truncate());
        }
        root = root.child(card);
    }
    if count > 1 {
        root = root.child(
            row()
                .key("drag-count")
                .absolute(
                    left + GRAB[0] + (CARD[0] - GRAB[0]) * scale - 12.,
                    top + GRAB[1] - GRAB[1] * scale - 8.,
                )
                .min_w(22.)
                .h(22.)
                .px(6.)
                .center()
                .radius(11.)
                .fill(p.accent)
                .shadow(2., 6., Color::BLACK.alpha(0.25))
                .motion(Spring::new(0.2, 0.32))
                .inert()
                .a11y_hidden()
                .child(label(count.to_string(), FIGURE, p.on_accent)),
        );
    }
    root
}
