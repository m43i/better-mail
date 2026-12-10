use super::super::components::*;
use super::{L, State, divider, recipients};
use rune::{Cursor, El, Icon, TextEdit, col, el, icon, row};

const LABEL_WIDTH: f32 = 49.;
const FIELD_GAP: f32 = 6.;

static CHECK: Icon = Icon {
    name: "selected-sender",
    view: 24.,
    body: r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m5 12 4 4L19 6"/>"#,
};

fn field_line(name: L, control: El, p: Palette) -> El {
    row()
        .w_full()
        .min_h(34.)
        .center_y()
        .gap(FIELD_GAP)
        .child(label(name.get(), META, p.muted).w(LABEL_WIDTH))
        .child(control)
}

fn address_field(
    s: &State,
    p: Palette,
    key: &'static str,
    name: L,
    edit: &TextEdit,
    value: fn(&mut State) -> &mut TextEdit,
    next: &'static str,
) -> El {
    let field = edit_line(edit, BODY.lh(20.), 34., 0.)
        .key(key)
        .label(name.get())
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .color(p.ink)
        .caret(p.ink, p.selected)
        .focus_ring(1., 1., p.accent)
        .radius(3.);
    let field = if let Some(selected) = s
        .composer
        .recipient_picker
        .filter(|picker| picker.field == key)
        .and_then(|picker| picker.selected)
    {
        field.active_descendant(format!("recipient-choice-{selected}"))
    } else {
        field
    };
    let field = if s.busy.is_some() {
        field.disabled(true)
    } else {
        field
            .on_edit(value)
            .on_input_change(move |s: &mut State, _| {
                s.dirty = true;
                s.composer.recipient_picker =
                    (key != "subject").then_some(crate::forms::RecipientPicker {
                        field: key,
                        selected: None,
                    });
            })
            .on_input_key(move |s: &mut State, event, tx| recipients::key(s, key, next, event, tx))
            .on_submit(move |s: &mut State, tx| {
                s.composer.recipient_picker = None;
                tx.focus(next, false);
            })
    };
    let field = if (key == "to" && s.composer.to.text.trim().is_empty())
        || (key == "subject"
            && !s.composer.to.text.trim().is_empty()
            && edit.text.trim().is_empty())
    {
        field.autofocus()
    } else {
        field
    };
    if key == "to" {
        field.placeholder(L::Email.get(), p.muted)
    } else {
        field
    }
}

fn reveal(key: &'static str, field: &'static str, name: L, p: Palette) -> El {
    row()
        .key(key)
        .role("button")
        .label(name.get())
        .help(name.get())
        .expanded(false)
        .h(28.)
        .min_w(29.)
        .px(3.)
        .radius(5.)
        .center()
        .cursor(Cursor::Pointer)
        .hover(p.hover)
        .child(label(name.get(), META, p.muted))
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if s.busy.is_none() {
                if field == "cc" {
                    s.composer.show_cc = true;
                } else {
                    s.composer.show_bcc = true;
                }
                tx.focus(field, false);
            }
        })
}

fn sender_fields(s: &State, account: mail_core::Uuid, p: Palette) -> El {
    let email = s
        .accounts
        .iter()
        .find(|a| a.id == account)
        .map(|a| a.email.as_str())
        .unwrap_or_default();
    let address = label(email, BODY, p.ink).truncate().shrink();
    let sender = if s.accounts.len() > 1 {
        press(
            row()
                .h(30.)
                .min_w(0.)
                .radius(4.)
                .gap(6.)
                .center_y()
                .hover(p.hover)
                .child(address)
                .child(icon(&DOWN, 13.).color(p.muted)),
            "choose-sender",
            &format!("{} · {email}", L::From.get()),
            |s| s.choose_sender = !s.choose_sender,
        )
        .expanded(s.choose_sender)
    } else {
        address
    };
    let mut from = col().w_full().child(field_line(L::From, sender, p));
    if s.choose_sender {
        let mut choices = col()
            .w_full()
            .role("radiogroup")
            .label(L::From.get())
            .padding(3.)
            .radius(6.)
            .fill(p.side);
        for a in &s.accounts {
            let id = a.id;
            let mut choice = row()
                .w_full()
                .h(30.)
                .px(8.)
                .radius(4.)
                .center_y()
                .hover(p.hover)
                .child(label(&a.email, BODY, p.ink).truncate().grow(1.).min_w(0.));
            if account == id {
                choice = choice.child(icon(&CHECK, 14.).color(p.accent));
            }
            choices = choices.child(
                press(choice, format!("from-{id}"), &a.email, move |s| {
                    s.select_sender(id)
                })
                .role("radio")
                .checked(account == id),
            );
        }
        from = from.child(
            row()
                .w_full()
                .child(el().w(LABEL_WIDTH + FIELD_GAP))
                .child(choices.grow(1.).min_w(0.)),
        );
    }
    from
}

pub(super) fn view(s: &State, p: Palette, account: mail_core::Uuid, cx: &rune::Cx<State>) -> El {
    let c = &s.composer;
    macro_rules! field {
        ($slot:ident, $name:ident, $next:expr) => {
            field_line(
                L::$name,
                address_field(
                    s,
                    p,
                    stringify!($slot),
                    L::$name,
                    &c.$slot,
                    |s| &mut s.composer.$slot,
                    $next,
                ),
                p,
            )
        };
    }
    let after_cc = if c.show_bcc { "bcc" } else { "subject" };
    let mut to = field!(to, To, if c.show_cc { "cc" } else { after_cc });
    if !c.show_cc {
        to = to.child(reveal("show-cc", "cc", L::Cc, p));
    }
    if !c.show_bcc {
        to = to.child(reveal("show-bcc", "bcc", L::Bcc, p));
    }
    let with_choices = |field: &'static str, line: El| {
        if let Some(picker) = c.recipient_picker.filter(|picker| picker.field == field)
            && cx.caret(field).is_some()
            && let Some(matches) = recipients::list(s, p, picker)
        {
            col().w_full().child(line).child(
                row()
                    .w_full()
                    .child(el().w(LABEL_WIDTH + FIELD_GAP))
                    .child(matches.grow(1.).min_w(0.)),
            )
        } else {
            line
        }
    };
    let mut fields = col()
        .w_full()
        .py(5.)
        .child(sender_fields(s, account, p))
        .child(with_choices("to", to));
    if c.show_cc {
        fields = fields.child(with_choices("cc", field!(cc, Cc, after_cc)));
    }
    if c.show_bcc {
        fields = fields.child(with_choices("bcc", field!(bcc, Bcc, "subject")));
    }
    fields
        .child(divider(p))
        .child(field!(subject, Subject, "body"))
}
