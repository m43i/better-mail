use super::{components::*, mailbox};
use crate::ui::select::LightDismiss;
use crate::{
    i18n::Label as L,
    state::{Action, Screen, State},
};
use rune::{Color, El, Icon, col, el, icon, row};

fn dismiss(s: &mut State) {
    if s.busy.is_none() {
        s.screen = Screen::Mail;
        s.notice.clear();
    }
}

pub(super) fn view(s: &State, p: Palette, [width, height]: [f32; 2]) -> El {
    let (heading, glyph) = match s.screen {
        Screen::Remove => (L::Remove, &TRASH),
        _ => (L::Move, &FOLDER),
    };
    let owner = if s.screen == Screen::Move {
        s.selected_key.as_ref().map(|k| k.account)
    } else {
        s.managed_account
    };
    let mut title = col()
        .min_w(0.)
        .grow(1.)
        .gap(3.)
        .child(label(heading.get(), HEADING, p.ink));
    if let Some(account) = s.accounts.iter().find(|a| Some(a.id) == owner) {
        title = title.child(label(&account.email, META, p.muted).truncate());
    }
    let head = row()
        .w_full()
        .gap(10.)
        .center_y()
        .child(icon(glyph, 19.).color(p.muted))
        .child(title)
        .child(icon_button(p, "cancel", L::Cancel, &CLOSE, dismiss));
    let mut body = col().w_full().gap(3.);
    match s.screen {
        Screen::Remove => {
            body = body
                .gap(18.)
                .child(label(L::ConfirmRemove.get(), BODY, p.ink).wrap())
                .child(row().justify_end().child(button(
                    p,
                    "confirm-remove",
                    L::Remove,
                    false,
                    State::remove,
                )));
        }
        _ => {
            for f in s
                .reader_folders()
                .filter(|f| s.selected_key.as_ref().is_some_and(|k| k.folder != f.id))
            {
                let (name, glyph) = super::folders::presentation(f);
                let id = f.id.clone();
                body = body.child(choice(p, format!("move-{id}"), name, glyph, move |s| {
                    s.change(Action::Move(id.clone()))
                }));
            }
        }
    }
    let mut card = col()
        .key("mail-dialog")
        .w((width - 32.).clamp(1., 420.))
        .max_h((height - 32.).max(1.))
        .padding(18.)
        .gap(14.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(8., 28., Color::BLACK.alpha(0.25))
        .role("dialog")
        .label(heading.get())
        .hit()
        .light_dismiss(dismiss)
        .child(head)
        .child(scroll(body));
    if s.busy.is_some() || !s.notice.is_empty() {
        card = card.child(notice(s, p));
    }
    col()
        .w_full()
        .h_full()
        .child(mailbox::workspace(s, p, width))
        .child(
            el().absolute(0., 0.)
                .size(width, height)
                .center()
                .fill(Color::BLACK.alpha(0.32))
                .hit()
                .child(card),
        )
}

fn choice(
    p: Palette,
    key: String,
    name: &str,
    glyph: &'static Icon,
    action: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .w_full()
            .min_h(38.)
            .px(8.)
            .py(4.)
            .gap(9.)
            .center_y()
            .radius(6.)
            .hover(p.hover)
            .child(icon(glyph, 16.).color(p.muted))
            .child(label(name, NAV, p.ink).grow(1.).min_w(0.).truncate()),
        key,
        name,
        action,
    )
}

pub(super) fn confirm_delete(s: &State, p: Palette, [width, height]: [f32; 2], root: El) -> El {
    if s.selection.confirm_permanent.is_some() {
        return confirm_bulk_delete(s, p, [width, height], root);
    }
    let Some(key) = &s.delete_prompt else {
        return root;
    };
    let cancel = |s: &mut State| s.delete_prompt = None;
    let mut card = col()
        .key("delete-prompt")
        .role("dialog")
        .label(L::ConfirmPermanent.get())
        .w((width - 24.).clamp(1., 420.))
        .padding(18.)
        .gap(12.)
        .radius(10.)
        .fill(p.card)
        .border(1., p.line)
        .hit()
        .light_dismiss(cancel)
        .child(label(L::ConfirmPermanent.get(), HEADING, p.ink).wrap());
    if let Some(account) = s.accounts.iter().find(|a| a.id == key.account) {
        card = card.child(label(&account.email, META, p.muted).wrap());
    }
    card = card.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.)
            .child(
                button_surface(p, "cancel-delete", L::Cancel, false)
                    .autofocus()
                    .default_button()
                    .on_press(cancel),
            )
            .child(button(p, "permanent-delete", L::Permanent, false, |s| {
                if let Some(key) = s.delete_prompt.take() {
                    s.change_at(key, Action::Permanent)
                }
            })),
    );
    root.child(
        el().absolute(0., 0.)
            .size(width, height)
            .center()
            .fill(Color::BLACK.alpha(0.35))
            .hit()
            .child(card),
    )
}

/// Asks before chosen rows are deleted permanently from accounts that delete that way.
fn confirm_bulk_delete(s: &State, p: Palette, [width, height]: [f32; 2], root: El) -> El {
    let Some(rows) = &s.selection.confirm_permanent else {
        return root;
    };
    let cancel = |s: &mut State| s.selection.confirm_permanent = None;
    let mut card = col()
        .key("bulk-delete-prompt")
        .role("dialog")
        .label(L::ConfirmPermanentMany.get())
        .w((width - 24.).clamp(1., 420.))
        .padding(18.)
        .gap(12.)
        .radius(10.)
        .fill(p.card)
        .border(1., p.line)
        .hit()
        .light_dismiss(cancel)
        .child(label(L::ConfirmPermanentMany.get(), HEADING, p.ink).wrap())
        .child(label(
            format!("{} {}", rows.len(), L::Selected.get()),
            META,
            p.muted,
        ));
    for account in s
        .accounts
        .iter()
        .filter(|a| rows.iter().any(|r| r.account == a.id))
    {
        card = card.child(label(&account.email, META, p.muted).wrap());
    }
    card = card.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.)
            .child(
                button_surface(p, "cancel-bulk-delete", L::Cancel, false)
                    .autofocus()
                    .default_button()
                    .on_press(cancel),
            )
            .child(button(
                p,
                "bulk-permanent-delete",
                L::Permanent,
                false,
                |s| s.confirm_permanent_delete(),
            )),
    );
    root.child(
        el().absolute(0., 0.)
            .size(width, height)
            .center()
            .fill(Color::BLACK.alpha(0.35))
            .hit()
            .child(card),
    )
}
