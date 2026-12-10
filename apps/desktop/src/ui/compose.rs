mod headers;
mod recipients;
use super::components::*;
use crate::{
    i18n::Label as L,
    state::{ComposeSize, DraftWindow, State},
};
use rune::{Color, El, Icon, TextStyle, col, el, icon, row, text_input};

static SEND_MAIL: Icon = Icon {
    name: "send-mail",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" d="m3 4 18 8-18 8 3-8-3-8Zm3 8h15"/>"#,
};
pub fn compose(
    s: &State,
    p: Palette,
    [width, height]: [f32; 2],
    window: DraftWindow,
    cx: &rune::Cx<State>,
) -> El {
    let maximized = window.size == ComposeSize::Maximized;
    let minimized = window.size == ComposeSize::Minimized;
    let margin = if width < 600. { 4. } else { 16. };
    let rail = if width >= 540. + 56. + 2. * margin || minimized {
        cx.layout_size("context-rail").map_or(56., |size| size[0])
    } else {
        0.
    };
    let available = width - rail - 2. * margin;
    let dock_height = if !s.parked_drafts.is_empty() && !minimized {
        44.
    } else {
        0.
    };
    let (w, h) = match window.size {
        ComposeSize::Maximized => (width * 0.9, height * 0.9),
        ComposeSize::Minimized => (
            if s.parked_drafts.is_empty() {
                available.clamp(0., 300.)
            } else {
                (available * 0.5).clamp(0., 250.)
            },
            44.,
        ),
        ComposeSize::Popover => (
            available.clamp(0., 540.),
            (height - dock_height - 16.).clamp(0., 510.),
        ),
    };
    let title = if minimized && !s.composer.subject.text.is_empty() {
        &s.composer.subject.text
    } else if s.composer.reply_id.is_some() {
        L::Reply.get()
    } else {
        L::NewMessage.get()
    };
    let title_action = if minimized { L::Restore } else { L::Minimize };
    let mut bar = row()
        .key("composer-titlebar")
        .w_full()
        .h(44.)
        .px(8.)
        .gap(2.)
        .center_y()
        .fill(p.card.mix(p.side, 0.44))
        .child(
            press(
                row()
                    .grow(1.)
                    .min_w(0.)
                    .h(32.)
                    .center_y()
                    .px(8.)
                    .gap(8.)
                    .radius(5.)
                    .hover(p.hover)
                    .child(icon(&PEN, 15.).color(p.muted))
                    .child(label(title, STRONG, p.ink).truncate().shrink()),
                "composer-title",
                &format!("{} · {}", title_action.get(), title),
                move |s| {
                    s.size_composer(if minimized {
                        ComposeSize::Popover
                    } else {
                        ComposeSize::Minimized
                    })
                },
            )
            .help(title_action.get()),
        );
    if !minimized {
        bar = bar.child(icon_button(
            p,
            "compose-minimize",
            L::Minimize,
            &MINIMIZE,
            |s| s.size_composer(ComposeSize::Minimized),
        ));
    }
    bar = bar
        .child(icon_button(
            p,
            "compose-resize",
            if maximized { L::Restore } else { L::Maximize },
            if maximized { &RESTORE } else { &MAXIMIZE },
            move |s| {
                s.size_composer(if maximized {
                    ComposeSize::Popover
                } else {
                    ComposeSize::Maximized
                })
            },
        ))
        .child(icon_button(
            p,
            "compose-close",
            L::CloseDraft,
            &CLOSE,
            |s| {
                s.notice.clear();
                s.composer.confirm_close = true;
            },
        ));
    let mut card = col()
        .key("compose-window")
        .role("dialog")
        .label(L::NewMessage.get())
        .size(w, h)
        .radius(10.)
        .clip_rounded(10.)
        .fill(p.card)
        .border(1., p.line)
        .shadow(8., 28., Color::BLACK.alpha(0.33))
        .hit()
        .child(bar);
    if !minimized {
        let padding = if w < 400. {
            14.
        } else {
            ((w - 800.) * 0.5).max(18.)
        };
        card = card
            .child(divider(p))
            .child(editor(s, p, window.account, padding, cx));
    }
    let layer = if maximized {
        el().key("compose-modal")
            .absolute(0., 0.)
            .size(width, height)
            .center()
            .fill(Color::BLACK.alpha(0.42))
            .hit()
            .modal(false, |s: &mut State| s.size_composer(ComposeSize::Popover))
            .child(card)
    } else {
        card.absolute(
            (width - rail - w - margin).max(0.),
            (height - h - dock_height).max(0.),
        )
    };
    let mut surface = el()
        .key("compose-surface")
        .absolute(0., 0.)
        .size(width, height)
        .child(layer);
    if let Some(pending) = s.pending_send {
        surface = surface.child(delivery_status(s, p, width, height, pending));
    } else if s.composer.confirm_close {
        surface = surface.child(close_confirmation(s, p, width, height));
    }
    surface
}

fn delivery_status(
    s: &State,
    p: Palette,
    width: f32,
    height: f32,
    pending: crate::drafts::PendingSend,
) -> El {
    let title = if pending.saved {
        L::SendingInSeconds
            .get()
            .replace("{seconds}", &pending.seconds_left.to_string())
    } else {
        L::Working.get().into()
    };
    let mut actions = row().w_full().gap(8.).justify_end();
    if pending.saved {
        actions = actions.child(button(p, "send-now", L::SendNow, false, State::send_now));
    }
    let undo_and_edit = |s: &mut State, tx: &mut rune::Tx| {
        s.undo_send();
        tx.focus("body", false);
    };
    let undo = button(p, "undo-send", L::UndoSendAction, true, State::undo_send)
        .on_press(undo_and_edit)
        .default_button()
        .autofocus();
    let mut card = col()
        .key("pending-send")
        .role("dialog")
        .label(&title)
        .w((width - 32.).clamp(1., 340.))
        .padding(16.)
        .gap(12.)
        .radius(10.)
        .fill(p.card)
        .border(1., p.line)
        .shadow(8., 28., Color::BLACK.alpha(0.25))
        .hit()
        .modal_tx(false, undo_and_edit)
        .focus_return("body")
        .child(label(&title, STRONG, p.ink));
    if !s.composer.subject.text.is_empty() {
        card = card.child(label(&s.composer.subject.text, BODY, p.muted).truncate());
    }
    el().absolute(0., 0.)
        .size(width, height)
        .center()
        .fill(Color::BLACK.alpha(0.28))
        .hit()
        .child(card.child(actions.child(undo)))
}

fn close_confirmation(s: &State, p: Palette, width: f32, height: f32) -> El {
    let cancel = |s: &mut State| {
        if s.busy.is_none() {
            s.composer.confirm_close = false;
        }
    };
    let busy = s.busy.is_some();
    let mut card = col()
        .key("close-draft-confirmation")
        .role("dialog")
        .label(L::CloseDraftPrompt.get())
        .w((width - 32.).clamp(1., 360.))
        .padding(16.)
        .gap(12.)
        .radius(10.)
        .fill(p.card)
        .border(1., p.line)
        .shadow(8., 28., Color::BLACK.alpha(0.25))
        .hit()
        .modal(false, cancel)
        .focus_return("compose-close")
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(L::CloseDraftPrompt.get(), STRONG, p.ink).grow(1.))
                .child(
                    icon_button(p, "cancel-close-draft", L::Cancel, &CLOSE, cancel).disabled(busy),
                ),
        );
    if !s.composer.subject.text.is_empty() {
        card = card.child(label(&s.composer.subject.text, BODY, p.muted).truncate());
    }
    if busy || !s.notice.is_empty() {
        card = card.child(notice(s, p).key("close-draft-notice"));
    }
    let actions = row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(el().grow(1.))
        .child(button(p, "discard", L::Delete, false, |s| s.finish_draft(false)).disabled(busy))
        .child(
            button(p, "save-draft", L::SaveAsDraft, true, |s| {
                s.finish_draft(true)
            })
            .autofocus()
            .disabled(busy),
        );
    el().absolute(0., 0.)
        .size(width, height)
        .center()
        .fill(Color::BLACK.alpha(0.35))
        .hit()
        .child(card.child(actions))
}
fn divider(p: Palette) -> El {
    el().w_full().h(1.).fill(p.line)
}

fn editor(
    s: &State,
    p: Palette,
    account: mail_core::Uuid,
    padding: f32,
    cx: &rune::Cx<State>,
) -> El {
    let c = &s.composer;
    let body = text_input(&c.body, TextStyle::new(15., 400.).lh(23.))
        .rich_style(rune::RichStyle {
            link: p.accent,
            ..Default::default()
        })
        .key("body")
        .w_full()
        .grow(1.)
        .min_h(84.)
        .py(12.)
        .label(L::Body.get())
        .placeholder(L::Body.get(), p.muted)
        .color(p.ink)
        .caret(p.ink, p.selected);
    let body = if !c.to.text.trim().is_empty() && !c.subject.text.trim().is_empty() {
        body.autofocus()
    } else {
        body
    };
    let body = if s.busy.is_some() {
        body.disabled(true)
    } else {
        body.on_edit(|s: &mut State| &mut s.composer.body)
            .on_input_key(super::compose_format::track_key)
            .on_input_paste(|s: &mut State, _, _| {
                s.dirty = true;
                false
            })
            .on_input_change(|s: &mut State, _| {
                s.composer.link_editor = None;
                s.dirty = true;
            })
            .on_submit(|s: &mut State, _| {
                s.composer.body.insert("\n");
                s.dirty = true;
            })
    };
    let mut content = col()
        .w_full()
        .grow(1.)
        .px(padding)
        .child(headers::view(s, p, account, cx))
        .child(divider(p));
    if s.composer.show_formatting {
        content = content.child(super::compose_format::toolbar(s, p));
    }
    content = content.child(body);
    for (i, file) in s.composer.attachments.iter().enumerate() {
        content = content.child(
            row()
                .w_full()
                .h(30.)
                .gap(6.)
                .px(7.)
                .center_y()
                .radius(5.)
                .fill(p.side)
                .child(icon(&CLIP, 14.).color(p.muted))
                .child(
                    label(&file.name, META, p.ink)
                        .truncate()
                        .grow(1.)
                        .min_w(0.)
                        .help(&file.name),
                )
                .child(
                    icon_button(p, &format!("detach-{i}"), L::RemoveFile, &CLOSE, move |s| {
                        s.composer.attachments.remove(i);
                        s.dirty = true;
                    })
                    .size(26., 26.),
                ),
        );
    }
    let send = press(
        row()
            .h(34.)
            .px(12.)
            .gap(7.)
            .center()
            .radius(7.)
            .fill(p.accent)
            .hover(p.accent.mix(Color::WHITE, 0.12))
            .child(icon(&SEND_MAIL, 16.).color(p.on_accent))
            .child(label(L::Send.get(), STRONG, p.on_accent)),
        "send",
        L::Send.get(),
        State::send,
    );
    let footer = row()
        .w_full()
        .px(padding)
        .h(54.)
        .gap(4.)
        .center_y()
        .child(super::compose_format::toggle(s, p))
        .child(icon_button(p, "attach", L::Attach, &CLIP, State::attach))
        .child(el().grow(1.))
        .child(send);
    let mut panel = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(scroll(content).grow(1.));
    if s.busy.is_some() || !s.notice.is_empty() {
        panel = panel.child(notice(s, p));
    }
    panel.child(divider(p)).child(footer)
}

#[cfg(test)]
mod tests;

pub(super) fn dock(s: &State, p: Palette, [width, height]: [f32; 2]) -> Option<El> {
    if s.parked_drafts.is_empty()
        || s.draft_window
            .is_some_and(|w| w.size == ComposeSize::Maximized)
    {
        return None;
    }
    let margin = if width < 600. { 4. } else { 16. };
    let available = (width - 56. - 2. * margin).max(0.);
    let reserved = if s
        .draft_window
        .is_some_and(|w| w.size == ComposeSize::Minimized)
    {
        (available * 0.5).min(250.) + 4.
    } else {
        0.
    };
    let usable = (available - reserved).max(1.);
    let card = (usable / s.parked_drafts.len() as f32 - 4.).clamp(110., 224.);
    let total = (card + 4.) * s.parked_drafts.len() as f32;
    let visible = total.min(usable);
    let mut tabs = row().w(total).gap(4.);
    for (window, composer) in &s.parked_drafts {
        let (account, id) = (window.account, window.id);
        let title = if composer.subject.text.is_empty() {
            L::NewMessage.get()
        } else {
            &composer.subject.text
        };
        tabs = tabs.child(
            press(
                row()
                    .size(card, 42.)
                    .px(10.)
                    .gap(8.)
                    .center_y()
                    .radius(7.)
                    .fill(p.card)
                    .border(1., p.line)
                    .hover(p.hover)
                    .child(icon(&PEN, 15.).color(p.muted))
                    .child(label(title, STRONG, p.ink).min_w(0.).truncate().shrink()),
                format!("restore-draft-{id}"),
                title,
                move |s| s.resume_from(account, id),
            )
            .help(title),
        );
    }
    Some(
        col()
            .key("draft-dock")
            .absolute(
                width - 56. - margin - reserved - visible,
                (height - 43.).max(0.),
            )
            .size(visible, 43.)
            .scroll_x()
            .child(tabs),
    )
}
