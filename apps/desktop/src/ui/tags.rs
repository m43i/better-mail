//! Tag chips, the tag picker shared by mail and calendar, and the tag editor dialog.
use super::components::*;
use crate::ui::select::LightDismiss;
use crate::{i18n::Label as L, state::State, tags::TagEditor};
use mail_engine::tags::{Tag, TagColor, TagTarget};
use rune::{Color, Cursor, El, col, el, icon, oklch, row};

glyph!(TAG, "M3 12V4h8l10 10-8 8z M7.5 8.5a1 1 0 1 0 0-.01");
glyph!(CHECK, "M5 12l4 4L19 7");

/// The palette's surface decides the shade so a tag reads the same in light and dark themes.
pub fn dark(p: Palette) -> bool {
    0.2126 * p.bg.r + 0.7152 * p.bg.g + 0.0722 * p.bg.b < 0.45
}

pub fn tag_color(color: TagColor, p: Palette) -> Color {
    let (hue, chroma) = match color {
        TagColor::Red => (25., 0.17),
        TagColor::Orange => (55., 0.15),
        TagColor::Yellow => (88., 0.14),
        TagColor::Green => (148., 0.13),
        TagColor::Teal => (190., 0.10),
        TagColor::Blue => (255., 0.15),
        TagColor::Purple => (302., 0.15),
        TagColor::Pink => (350., 0.14),
        TagColor::Gray => (255., 0.015),
    };
    oklch(if dark(p) { 0.74 } else { 0.63 }, chroma, hue)
}

/// Readable text for a label drawn on a soft tint of `color`.
pub fn tinted_ink(color: Color, p: Palette) -> Color {
    color.mix(p.ink, if dark(p) { 0.45 } else { 0.55 })
}

pub fn color_name(color: TagColor) -> L {
    match color {
        TagColor::Red => L::ColorRed,
        TagColor::Orange => L::ColorOrange,
        TagColor::Yellow => L::ColorYellow,
        TagColor::Green => L::ColorGreen,
        TagColor::Teal => L::ColorTeal,
        TagColor::Blue => L::ColorBlue,
        TagColor::Purple => L::ColorPurple,
        TagColor::Pink => L::ColorPink,
        TagColor::Gray => L::ColorGray,
    }
}

/// A colored square, the tag's mark in lists.
pub fn swatch(color: Color, size: f32) -> El {
    el().size(size, size).radius(size * 0.28).fill(color)
}

fn chip_surface(p: Palette, tag: &Tag, filled: bool) -> El {
    let color = tag_color(tag.color, p);
    row()
        .h(22.)
        .min_w(0.)
        .px(8.)
        .gap(5.)
        .center_y()
        .radius(11.)
        .fill(if filled {
            p.bg.mix(color, 0.16)
        } else {
            Color::TRANSPARENT
        })
        .border(1., if filled { p.bg.mix(color, 0.3) } else { p.line })
        .child(dot(color, 7.))
        .child(
            label(
                &tag.name,
                META,
                if filled {
                    tinted_ink(color, p)
                } else {
                    p.muted
                },
            )
            .truncate()
            .shrink(),
        )
}

/// A passive chip.
pub fn chip(p: Palette, tag: &Tag) -> El {
    chip_surface(p, tag, true).max_w(160.).help(&tag.name)
}

/// Up to `limit` chips followed by a count of the rest.
pub fn chips(p: Palette, tags: &[&Tag], limit: usize) -> El {
    let mut line = row().gap(4.).center_y().min_w(0.);
    for tag in tags.iter().take(limit) {
        line = line.child(chip(p, tag).shrink());
    }
    if tags.len() > limit {
        line = line.child(label(format!("+{}", tags.len() - limit), FIGURE, p.muted));
    }
    line
}

/// Applied tags with a button to choose more. `key` names this placement for focus and tests.
pub fn tag_field(s: &State, p: Palette, target: &TagTarget, key: &str) -> El {
    let applied = s.shown_tags(target);
    let open = s.tags.picker.as_ref() == Some(target);
    let mut line = row().w_full().gap(5.).center_y().flex_wrap().items_center();
    for tag in &applied {
        let (target, id) = (target.clone(), tag.id);
        let name = format!("{} · {}", L::RemoveTag.get(), tag.name);
        line = line.child(
            press(
                chip_surface(p, tag, true)
                    .max_w(180.)
                    .hover(p.bg.mix(tag_color(tag.color, p), 0.24))
                    .child(icon(&CLOSE, 10.).color(p.muted)),
                format!("{key}-remove-tag-{id}"),
                &name,
                move |s| s.set_tag(target.clone(), id, false),
            )
            .help(name),
        );
    }
    let toggle_target = target.clone();
    line = line.child(
        press(
            row()
                .h(24.)
                .px(8.)
                .gap(5.)
                .center_y()
                .radius(12.)
                .fill(if open { p.selected } else { Color::TRANSPARENT })
                .hover(if open { p.selected } else { p.hover })
                .child(icon(&TAG, 13.).color(p.muted))
                .children(
                    applied
                        .is_empty()
                        .then(|| label(L::Tags.get(), META, p.muted)),
                ),
            format!("{key}-tags"),
            L::Tags.get(),
            move |s| {
                s.tags.picker = if s.tags.picker.as_ref() == Some(&toggle_target) {
                    None
                } else {
                    Some(toggle_target.clone())
                };
            },
        )
        .has_popup(rune::HasPopup::Dialog)
        .controls(format!("{key}-tags-list"))
        .expanded(open)
        .help(L::Tags.get()),
    );
    if open {
        let anchor = format!("{key}-tags");
        super::select::float(
            super::select::popover(
                &anchor,
                rune::Align::Start,
                320.,
                picker(s, p, target, key).padding(6.),
                p,
                |s| s.tags.picker = None,
            )
            .role("dialog")
            .label(L::Tags.get()),
        );
    }
    line
}

/// Every tag as a checkable chip, followed by "New tag".
pub fn picker(s: &State, p: Palette, target: &TagTarget, key: &str) -> El {
    let mut list = row()
        .key(format!("{key}-tag-picker"))
        .role("group")
        .label(L::Tags.get())
        .w_full()
        .gap(5.)
        .flex_wrap()
        .items_center()
        .focus_group();
    for tag in s.tags.book.tags() {
        let on = s.has_tag(target, tag.id);
        let (target, id) = (target.clone(), tag.id);
        let mut surface = chip_surface(p, tag, on).max_w(180.).hover(p.hover);
        if on {
            surface =
                surface.child(icon(&CHECK, 11.).color(tinted_ink(tag_color(tag.color, p), p)));
        }
        list = list.child(
            press(surface, format!("{key}-tag-{id}"), &tag.name, move |s| {
                s.toggle_tag(target.clone(), id)
            })
            .role("checkbox")
            .checked(on),
        );
    }
    let assign = target.clone();
    let return_to = format!("{key}-tags");
    list.child(press(
        row()
            .h(22.)
            .px(8.)
            .gap(4.)
            .center_y()
            .radius(11.)
            .border(1., p.line)
            .hover(p.hover)
            .child(icon(&PLUS, 11.).color(p.muted))
            .child(label(L::NewTag.get(), META, p.muted)),
        format!("{key}-new-tag"),
        L::NewTag.get(),
        move |s| {
            s.tags.picker = None;
            s.new_tag(Some(assign.clone()), &return_to)
        },
    ))
}

/// The dialog to create, rename, recolor or delete a tag.
pub fn dialog(s: &State, p: Palette, root: El) -> El {
    let Some(editor) = &s.tags.editor else {
        return root;
    };
    let heading = if editor.id.is_some() {
        L::EditTag
    } else {
        L::NewTag
    };
    let mut card = col()
        .key("tag-dialog")
        .role("dialog")
        .label(heading.get())
        .w_full()
        .max_w(372.)
        .padding(18.)
        .gap(14.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(8., 24., Color::BLACK.alpha(0.22))
        .child(
            row()
                .center_y()
                .gap(6.)
                .child(label(heading.get(), HEADING, p.ink).grow(1.).min_w(0.))
                .child(icon_button(
                    p,
                    "dismiss-tag-dialog",
                    L::Cancel,
                    &CLOSE,
                    |s| s.tags.editor = None,
                )),
        );
    if editor.confirm_delete {
        card = card
            .child(label(L::ConfirmTagDelete.get(), BODY, p.ink).wrap())
            .child(
                row()
                    .gap(6.)
                    .child(el().grow(1.))
                    .child(button(p, "cancel-tag-delete", L::Cancel, false, |s| {
                        if let Some(e) = &mut s.tags.editor {
                            e.confirm_delete = false;
                        }
                    }))
                    .child(button(
                        p,
                        "confirm-tag-delete",
                        L::DeleteTag,
                        true,
                        State::delete_tag_editor,
                    )),
            );
    } else {
        let name = form_input(&editor.name, p, "tag-name", L::TagName.get())
            .disabled(s.busy.is_some())
            .on_edit(|s: &mut State| &mut s.tags.editor.get_or_insert_with(TagEditor::default).name)
            .autofocus();
        let mut swatches = row()
            .role("radiogroup")
            .label(L::TagColor.get())
            .gap(6.)
            .flex_wrap()
            .focus_group();
        for color in TagColor::ALL {
            let active = editor.color == color;
            let fill = tag_color(color, p);
            swatches = swatches.child(
                press(
                    row()
                        .size(28., 28.)
                        .center()
                        .radius(14.)
                        .border(2., if active { p.ink } else { Color::TRANSPARENT })
                        .child(
                            row()
                                .size(20., 20.)
                                .center()
                                .radius(10.)
                                .fill(fill)
                                .children(active.then(|| icon(&CHECK, 12.).color(Color::WHITE))),
                        ),
                    format!("tag-color-{}", color.key()),
                    color_name(color).get(),
                    move |s| {
                        if let Some(e) = &mut s.tags.editor {
                            e.color = color;
                        }
                    },
                )
                .role("radio")
                .checked(active)
                .help(color_name(color).get()),
            );
        }
        card = card.child(form_row(p, L::TagName.get(), name)).child(
            col()
                .gap(6.)
                .child(label(L::TagColor.get(), META, p.muted))
                .child(swatches),
        );
        if !editor.error.is_empty() {
            card = card.child(label(&editor.error, META, p.danger).wrap());
        }
        card = card.child(label(L::TagsDevice.get(), META, p.faint).wrap());
        let mut actions = row().gap(6.).center_y();
        if editor.id.is_some() {
            actions = actions.child(icon_button(p, "delete-tag", L::DeleteTag, &TRASH, |s| {
                if let Some(e) = &mut s.tags.editor {
                    e.confirm_delete = true;
                }
            }));
        }
        card = card.child(
            actions
                .child(el().grow(1.))
                .child(button(p, "cancel-tag", L::Cancel, false, |s| {
                    s.tags.editor = None
                }))
                .child(
                    button(p, "save-tag", L::Save, true, State::save_tag_editor).default_button(),
                ),
        );
    }
    if s.busy.is_some() {
        card = card.child(notice(s, p));
    }
    root.child(
        col()
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .padding(12.)
            .center()
            .fill(Color::BLACK.alpha(0.24))
            .child(
                card.light_dismiss(|s: &mut State| {
                    if s.busy.is_none() {
                        s.tags.editor = None;
                    }
                })
                .focus_return(editor.return_to.clone())
                .cursor(Cursor::Default),
            ),
    )
}

/// A sidebar tag's context menu: edit or delete the tag.
pub(super) fn menu_overlay(s: &State, p: Palette, root: El) -> El {
    let Some(menu) = &s.tags.menu else {
        return root;
    };
    let item = |key: &str, name: L, glyph: &'static rune::Icon, delete: bool| {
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
            .label(name.get())
            .role("menuitem")
            .focusable(true)
            .child(icon(glyph, 15.).color(if delete { p.danger } else { p.muted }))
            .child(
                label(name.get(), NAV, if delete { p.danger } else { p.ink })
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            )
            .on_press(move |s: &mut State| {
                if s.busy.is_none() {
                    s.edit_tag_from_menu(delete);
                }
            })
    };
    let name = s.tags.book.get(menu.id).map_or("", |t| t.name.as_str());
    root.child(
        el().key("tag-menu-point")
            .absolute(menu.point.x, menu.point.y)
            .size(0., 0.),
    )
    .child(
        col()
            .key("tag-menu")
            .role("menu")
            .label(name)
            .focus_group()
            .items_stretch()
            .w(190.)
            .radius(8.)
            .border(1., p.line)
            .fill(p.card)
            .shadow(4., 15., Color::BLACK.alpha(0.25))
            .padding(4.)
            .hit()
            .child(item("tag-menu-edit", L::EditTag, &PEN, false))
            .child(item("tag-menu-delete", L::DeleteTag, &TRASH, true))
            .light_dismiss(|s: &mut State| s.tags.menu = None)
            .focus_return(menu.return_to.clone())
            .anchored_fit("tag-menu-point", rune::Side::Bottom, rune::Align::Start, 0.),
    )
}
