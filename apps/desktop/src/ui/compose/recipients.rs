use crate::{
    forms::{Composer, RecipientPicker},
    state::State,
    ui::components::*,
};
use mail_engine::contacts::Contact;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row};
use std::ops::Range;

fn input<'a>(c: &'a Composer, field: &str) -> Option<&'a TextEdit> {
    match field {
        "to" => Some(&c.to),
        "cc" => Some(&c.cc),
        "bcc" => Some(&c.bcc),
        _ => None,
    }
}

// A display name can contain quoted commas. Replace the active mailbox only.
fn segment(edit: &TextEdit) -> Option<(Range<usize>, &str)> {
    let (cursor, end) = edit.range();
    if cursor != end {
        return None;
    }
    let text = &edit.text;
    let (mut begin, mut end) = (0, text.len());
    let (mut quoted, mut angle, mut escaped) = (false, false, false);
    for (i, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' if !quoted && !angle && i < cursor => begin = i + 1,
            ',' if !quoted && !angle => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    let prefix = text.get(begin..cursor)?;
    let query = prefix.trim();
    if query.is_empty() {
        return None;
    }
    let start = begin + prefix.len() - prefix.trim_start().len();
    Some((start..start + text.get(start..end)?.trim_end().len(), query))
}

fn matches<'a>(s: &'a State, field: &str) -> Vec<&'a Contact> {
    let Some((active, query)) = input(&s.composer, field).and_then(segment) else {
        return vec![];
    };
    let mut excluded = std::collections::HashSet::new();
    for key in ["to", "cc", "bcc"] {
        let Some(edit) = input(&s.composer, key) else {
            continue;
        };
        let text = &edit.text;
        let parts = if key == field {
            [&text[..active.start], &text[active.end..]]
        } else {
            [text.as_str(), ""]
        };
        for part in parts {
            excluded.extend(mail_engine::contacts::addresses(
                part.trim().trim_matches(',').trim(),
            ));
        }
    }
    s.contacts.people.suggest(
        query,
        s.draft_window.map(|w| w.account),
        &excluded,
        chrono::Utc::now().timestamp_millis(),
    )
}

fn select(s: &mut State, field: &'static str, address: &str, tx: &mut Tx) {
    let edit = match field {
        "to" => &mut s.composer.to,
        "cc" => &mut s.composer.cc,
        "bcc" => &mut s.composer.bcc,
        _ => return,
    };
    if let Some((range, _)) = segment(edit) {
        edit.set_selection(range.start, range.end);
        edit.insert(address);
        s.dirty = true;
    }
    s.composer.recipient_picker = None;
    tx.focus(field, false);
}

pub(super) fn key(
    s: &mut State,
    field: &'static str,
    next: &'static str,
    event: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    let Some(mut picker) = s.composer.recipient_picker.filter(|p| p.field == field) else {
        return false;
    };
    if event.mods.cmd || event.mods.alt || event.mods.shift || event.mods.ctrl {
        return false;
    }
    match event.key {
        Key::Escape => {
            let open = !matches(s, field).is_empty();
            s.composer.recipient_picker = None;
            open
        }
        Key::Down | Key::Up => {
            let count = matches(s, field).len();
            if count == 0 {
                return false;
            }
            picker.selected = Some(if event.key == Key::Down {
                picker.selected.map_or(0, |i| (i + 1) % count)
            } else {
                picker
                    .selected
                    .map_or(count - 1, |i| (i + count - 1) % count)
            });
            s.composer.recipient_picker = Some(picker);
            true
        }
        Key::Enter | Key::Tab => {
            let Some(address) = picker
                .selected
                .and_then(|i| matches(s, field).get(i).map(|contact| contact.recipient()))
            else {
                s.composer.recipient_picker = None;
                return false;
            };
            select(s, field, &address, tx);
            if event.key == Key::Tab {
                tx.focus(next, false);
            }
            true
        }
        _ => false,
    }
}

pub(super) fn list(s: &State, p: Palette, picker: RecipientPicker) -> Option<El> {
    let contacts = matches(s, picker.field);
    if contacts.is_empty() {
        return None;
    }
    let mut list = col()
        .key("recipient-choices")
        .padding(4.)
        .gap(2.)
        .radius(8.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(4., 15., rune::Color::BLACK.alpha(0.25))
        .hit()
        .role("listbox");
    for (i, c) in contacts.into_iter().enumerate() {
        let address = c.recipient();
        let active = picker.selected == Some(i);
        let mut line = row()
            .w_full()
            .px(8.)
            .py(5.)
            .gap(6.)
            .center_y()
            .radius(4.)
            .key(format!("recipient-choice-{i}"))
            .role("option")
            .label(&address)
            .checked(active)
            .fill(if active {
                p.selected
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(p.hover)
            .child(label(c.display_name(), BODY, p.ink).truncate().shrink());
        if c.display_name() != c.email {
            line = line.child(label(&c.email, META, p.muted).truncate().shrink());
        }
        list = list.child(
            line.preserve_focus_on_press(true)
                .tab_index(-1)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    if s.busy.is_none() {
                        select(s, picker.field, &address, tx);
                    }
                }),
        );
    }
    Some(list)
}
