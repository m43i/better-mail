use super::components::*;
use crate::{forms::LinkEditor, i18n::Label as L, state::State};
use rune::{Color, Cursor, El, Icon, Mark, TextEdit, Tx, col, icon, row};

glyph!(
    FORMAT_TEXT,
    "m3 17 5-12h2l5 12m-10-4h8m3-1c3-2 6-1 6 2v3m0-3c-6-2-7 4-2 3"
);
glyph!(BOLD_TEXT, "M7 4h6a4 4 0 0 1 0 8H7zm0 8h7a4 4 0 0 1 0 8H7z");
glyph!(ITALIC_TEXT, "M11 5h8M5 19h8m2-14L9 19");
glyph!(
    LINK_TEXT,
    "m10 14 4-4m-5 1-3 3a3 3 0 0 0 4 4l3-3m-2-6 3-3a3 3 0 0 1 4 4l-3 3"
);
glyph!(APPLY_LINK, "m5 12 4 4 10-10");

fn control(
    key: &str,
    name: L,
    glyph: &'static Icon,
    active: bool,
    p: Palette,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .label(name.get())
        .help(name.get())
        .role("button")
        .cursor(Cursor::Pointer)
        .size(32., 32.)
        .center()
        .radius(6.)
        .fill(if active {
            p.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(p.hover)
        .press(p.line)
        .child(icon(glyph, 17.).color(if active { p.accent } else { p.muted }))
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if s.busy.is_none() {
                action(s, tx);
            }
        })
}

/// Rune calls on_input_change for changed bytes. Mark-only keyboard edits also need saving.
pub(super) fn track_key(s: &mut State, event: &rune::KeyEvent, _: &mut Tx) -> bool {
    if matches!(
        event.key,
        rune::Key::Command('b' | 'i' | 'z' | 'y' | 'B' | 'I' | 'Z' | 'Y')
    ) {
        s.dirty = true;
    }
    false
}

pub(super) fn toggle(s: &State, p: Palette) -> El {
    control(
        "formatting",
        L::Formatting,
        &FORMAT_TEXT,
        s.composer.show_formatting,
        p,
        |s, tx| {
            s.composer.show_formatting = !s.composer.show_formatting;
            s.composer.link_editor = None;
            tx.focus("body", false);
        },
    )
    .checked(s.composer.show_formatting)
}

pub(super) fn toolbar(s: &State, p: Palette) -> El {
    let c = &s.composer;
    if let Some(form) = &c.link_editor {
        let input = form_input(&form.address, p, "format-link-url", L::LinkAddress.get())
            .placeholder("https://", p.muted)
            .grow(1.)
            .disabled(s.busy.is_some())
            .on_edit(|s: &mut State| {
                &mut s
                    .composer
                    .link_editor
                    .get_or_insert_with(Default::default)
                    .address
            })
            .on_input_change(|s: &mut State, _| {
                if let Some(editor) = &mut s.composer.link_editor {
                    editor.invalid = false;
                }
            })
            .on_submit(apply_link);
        let mut line = row()
            .w_full()
            .gap(4.)
            .center_y()
            .child(input)
            .child(control(
                "format-apply",
                L::ApplyLink,
                &APPLY_LINK,
                false,
                p,
                apply_link,
            ));
        if form.has_link {
            line = line.child(control(
                "format-unlink",
                L::RemoveLink,
                &TRASH,
                false,
                p,
                |s, tx| {
                    if let Some(form) = s.composer.link_editor.take() {
                        let body = &mut s.composer.body;
                        body.set_selection(form.selection.0, form.selection.1);
                        body.set_link(None);
                        s.dirty = true;
                    }
                    tx.focus("body", false);
                },
            ));
        }
        let form_ui = col().gap(2.).child(line.child(control(
            "format-cancel",
            L::Cancel,
            &CLOSE,
            false,
            p,
            |s, tx| {
                s.composer.link_editor = None;
                tx.focus("body", false);
            },
        )));
        return if form.invalid {
            form_ui.child(label(L::InvalidLink.get(), META, p.ink))
        } else {
            form_ui
        };
    }
    let mut bar = row().gap(3.).center_y();
    for (key, name, glyph, mark) in [
        ("format-bold", L::FormatBold, &BOLD_TEXT, Mark::Bold),
        ("format-italic", L::FormatItalic, &ITALIC_TEXT, Mark::Italic),
    ] {
        let active = c.body.has_mark(&mark);
        bar = bar.child(
            control(key, name, glyph, active, p, move |s, tx| {
                s.composer.body.toggle_mark(mark.clone());
                s.dirty = true;
                tx.focus("body", false);
            })
            .checked(active),
        );
    }
    bar.child(control(
        "format-link",
        L::FormatLink,
        &LINK_TEXT,
        c.body.active_link().is_some(),
        p,
        |s, tx| {
            let body = &s.composer.body;
            let mut selection = body.range();
            let link = body.active_link();
            if let Some(link) = link
                && selection.0 == selection.1
                && let Some(range) = body.marks().iter().find(|r| {
                    r.start <= selection.0
                        && selection.0 <= r.end
                        && r.mark.link_url() == Some(link)
                })
            {
                selection = (range.start, range.end);
            }
            s.composer.link_editor = Some(LinkEditor {
                address: TextEdit::new(link.unwrap_or_default()),
                selection,
                has_link: link.is_some(),
                invalid: false,
            });
            tx.focus("format-link-url", false);
        },
    ))
}

fn apply_link(s: &mut State, tx: &mut Tx) {
    if s.busy.is_some() {
        return;
    }
    let Some(form) = s.composer.link_editor.as_mut() else {
        return;
    };
    let Some(url) = mail_core::web_address(&form.address.text) else {
        form.invalid = true;
        tx.focus("format-link-url", false);
        return;
    };
    let (a, b) = form.selection;
    let body = &mut s.composer.body;
    body.set_selection(a, b);
    body.undo_group(|body| {
        if a == b {
            body.insert(&url);
            body.set_selection(a, body.focus);
        }
        body.set_link(Some(&url));
    });
    let (_, end) = body.range();
    body.set_selection(end, end);
    s.composer.link_editor = None;
    s.dirty = true;
    tx.focus("body", false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{forms::Composer, scenes, ui};
    use rune::{Env, Runtime};

    fn press(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).expect(key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..30 {
            rt.frame(1. / 60.);
        }
    }

    #[test]
    fn formatted_link_on_selected_text_survives_closing_toolbar_and_reopening_draft() {
        let mut state = State::default();
        scenes::compose(&mut state);
        state.composer.body.insert("  Grüße & hello\n");
        state.composer.body.set_selection(2, "  Grüße".len());
        let mut rt = Runtime::new(state, ui::view, (1000., 760.), Env::new(true, 1.));
        for _ in 0..6 {
            rt.frame(1. / 60.);
        }
        press(&mut rt, "formatting");
        press(&mut rt, "format-bold");
        rt.state.dirty = false;
        rt.key(rune::KeyEvent {
            key: rune::Key::Command('i'),
            mods: rune::Mods {
                cmd: true,
                ..Default::default()
            },
        });
        for _ in 0..5 {
            rt.frame(1. / 60.);
        }
        assert!(rt.state.dirty);
        press(&mut rt, "format-link");
        assert!(rt.find("format-link-url").is_some());
        let url = rt.presented("format-link-url").unwrap().0;
        let apply = rt.presented("format-apply").unwrap().0;
        assert!(url[3] >= 38. && ((url[1] + url[3] / 2.) - (apply[1] + apply[3] / 2.)).abs() < 1.);
        rt.state.composer.link_editor.as_mut().unwrap().address =
            TextEdit::new("https://example.org");
        press(&mut rt, "format-apply");
        press(&mut rt, "formatting");
        assert!(!rt.state.composer.show_formatting && rt.state.dirty);
        let draft = rt.state.composer.draft();
        assert_eq!(draft.body, "  Grüße & hello\n");
        assert_eq!(draft.formatting.len(), 3);
        let restored = Composer::from(draft);
        assert!(restored.show_formatting);
        for span in restored.body.marks() {
            assert_eq!(&restored.body.text[span.range()], "Grüße");
        }
    }
}
