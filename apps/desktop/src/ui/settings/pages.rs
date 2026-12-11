use super::CHECK;
use crate::ui::components::*;
use crate::{i18n::Label as L, state::State};
use mail_core::{Provider, Uuid};
use rune::{El, Icon, TextStyle, col, icon, row, text_input};

/// Description text under a setting title; regular weight keeps long German lines calm.
pub(super) const HINT: TextStyle = TextStyle::new(13., 400.).lh(18.);
/// Card padding; nested rows align their text with the card title.
pub(super) const PAD: f32 = 14.;
const TILE: f32 = 30.;
const TILE_GAP: f32 = 12.;
pub(super) const TEXT_INSET: f32 = PAD + TILE + TILE_GAP;

pub(super) fn tile(p: Palette, glyph: &'static Icon) -> El {
    row()
        .size(TILE, TILE)
        .center()
        .radius(8.)
        .fill(p.selected)
        .child(icon(glyph, 16.).color(p.accent))
}

/// Icon tile, title and optional description, followed by an optional trailing control.
pub(super) fn heading(
    p: Palette,
    glyph: &'static Icon,
    title: &str,
    hint: Option<&str>,
    trailing: Option<El>,
) -> El {
    row()
        .w_full()
        .min_w(0.)
        .gap(TILE_GAP)
        .center_y()
        .child(tile(p, glyph).self_start())
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(3.)
                .child(label(title, STRONG, p.ink).wrap())
                .children(hint.map(|h| label(h, HINT, p.muted).wrap())),
        )
        .children(trailing)
}

/// A settings card: heading on top, controls below at the card's full inner width.
pub(super) fn card(
    p: Palette,
    glyph: &'static Icon,
    title: &str,
    hint: Option<&str>,
    trailing: Option<El>,
) -> El {
    group(p)
        .padding(PAD)
        .gap(12.)
        .child(heading(p, glyph, title, hint, trailing))
}

/// Selects stay readable without stretching across a wide pane.
pub(super) fn select_width(control: El) -> El {
    control.max_w(340.)
}

pub(super) fn page(children: impl IntoIterator<Item = El>) -> El {
    col().w_full().min_w(0.).gap(14.).children(children)
}

pub(super) fn group(p: Palette) -> El {
    col()
        .w_full()
        .min_w(0.)
        .radius(9.)
        .border(1., p.line)
        .fill(p.card)
}

pub(super) fn account_list(s: &State, p: Palette) -> El {
    let mut list = Vec::new();
    for (n, account) in s.accounts.iter().enumerate() {
        let id = account.id;
        let provider = match account.provider {
            Provider::Imap { .. } => "IMAP / SMTP",
            Provider::ExchangeServer { .. } => L::Ews.get(),
            Provider::Exchange => L::Microsoft.get(),
            Provider::Gmail => L::Google.get(),
        };
        let details = col()
            .grow(1.)
            .min_w(0.)
            .gap(3.)
            .child(label(&account.email, NAV_ON, p.ink).truncate())
            .child(label(provider, META, p.muted));
        let mut account_row = row()
            .w_full()
            .min_h(52.)
            .px(PAD)
            .py(8.)
            .center_y()
            .gap(10.)
            .child(dot(account_tint(id), 8.))
            .child(details);
        account_row = account_row.child(icon_button(
            p,
            &format!("mailbox-options-{id}"),
            L::MailboxBehavior,
            &FOLDER,
            move |s| {
                s.settings.mailbox_account = (s.settings.mailbox_account != Some(id)).then_some(id);
                s.settings.picking_option = None;
            },
        ));
        if matches!(account.provider, Provider::Gmail | Provider::Exchange) {
            account_row = account_row.child(icon_button(
                p,
                &format!("settings-reconnect-{id}"),
                L::Reconnect,
                &REFRESH,
                move |s| {
                    s.run(
                        L::Browser,
                        move |e| e.reconnect(id),
                        move |s, ()| {
                            s.sync_address_books();
                            s.load_inbox(id, false);
                        },
                    );
                },
            ));
        }
        let mut item = col().w_full().child(account_row.child(icon_button(
            p,
            &format!("settings-remove-{id}"),
            L::Remove,
            &TRASH,
            move |s| {
                s.settings.remove_confirmation = Some(id);
            },
        )));
        if s.settings.mailbox_account == Some(id) {
            item = item.child(super::mailboxes::controls(s, p, account));
        }
        if s.settings.remove_confirmation == Some(id) {
            item = item.child(
                col()
                    .w_full()
                    .px(PAD)
                    .pb(PAD)
                    .gap(10.)
                    .child(label(L::ConfirmRemove.get(), NAV, p.danger).wrap())
                    .child(
                        row()
                            .w_full()
                            .gap(8.)
                            .justify_end()
                            .child(button(p, "settings-keep-account", L::Cancel, false, |s| {
                                s.settings.remove_confirmation = None
                            }))
                            .child(button(
                                p,
                                "settings-confirm-remove",
                                L::Remove,
                                false,
                                move |s| {
                                    s.managed_account = Some(id);
                                    s.remove();
                                },
                            )),
                    ),
            );
        }
        if n > 0 {
            item = item.border_sides([1., 0., 0., 0.], p.rule);
        }
        list.push(item);
    }
    if s.accounts.is_empty() {
        list.push(label(L::NoAccounts.get(), NAV, p.muted).padding(PAD));
    }
    let head = heading(
        p,
        &PEOPLE,
        L::ManageAccounts.get(),
        Some(L::AccountsHint.get()),
        Some(primary_icon_button(
            p,
            "settings-add-account",
            L::Add,
            &PLUS,
            State::settings_add_account,
        )),
    )
    .padding(PAD)
    .border_sides([0., 0., 1., 0.], p.rule);
    group(p).clip_rounded(9.).child(head).children(list)
}

pub(super) fn account_picker(s: &State, p: Palette, signature: bool) -> El {
    let selected = if signature {
        s.settings.signature_account
    } else {
        s.preferences
            .default_sender
            .as_deref()
            .and_then(|v| Uuid::parse_str(v).ok())
    };
    let title = s
        .accounts
        .iter()
        .find(|a| Some(a.id) == selected)
        .map(|a| a.email.as_str())
        .unwrap_or(if signature {
            L::NoAccounts.get()
        } else {
            L::UseCurrentAccount.get()
        });
    let row = |name: &str, selected: Option<Uuid>| {
        let node = rune::row()
            .w_full()
            .gap(8.)
            .px(10.)
            .h(36.)
            .center_y()
            .radius(5.)
            .hover(p.hover);
        let node = if let Some(id) = selected {
            node.child(dot(account_tint(id), 7.))
        } else {
            node
        };
        node.child(label(name, NAV, p.ink).min_w(0.).grow(1.).truncate())
    };
    let mut box_ = group(p).padding(3.).child(
        press(
            row(title, selected).child(icon(&DOWN, 15.).color(p.muted)),
            "settings-account-picker",
            title,
            |s| {
                s.settings.picking_account = !s.settings.picking_account;
                s.settings.picking_option = None;
            },
        )
        .expanded(s.settings.picking_account),
    );
    if s.settings.picking_account {
        let mut choices = col().w_full().border_sides([1., 0., 0., 0.], p.rule);
        if !signature {
            choices = choices.child(press(
                row(L::UseCurrentAccount.get(), None),
                "sender-current",
                L::UseCurrentAccount.get(),
                |s| s.set_default_sender(None),
            ));
        }
        for a in &s.accounts {
            let id = a.id;
            let mut item = row(&a.email, Some(id));
            if selected == Some(id) {
                item = item.child(icon(&CHECK, 15.).color(p.accent));
            }
            choices = choices.child(press(
                item,
                format!("settings-select-{id}"),
                &a.email,
                move |s| {
                    if signature {
                        s.settings.signature_account = Some(id);
                        s.settings.picking_account = false;
                    } else {
                        s.set_default_sender(Some(id));
                    }
                },
            ));
        }
        box_ = box_.child(choices);
    }
    box_
}

pub(super) fn signatures(s: &State, p: Palette) -> El {
    let body = card(
        p,
        &super::SIGN,
        L::Signatures.get(),
        Some(L::SignatureHint.get()),
        None,
    );
    let Some((id, edit)) = s
        .settings
        .signature_account
        .and_then(|id| s.settings.signature_edits.get(&id).map(|e| (id, e)))
    else {
        return body.child(rune::row().child(button(
            p,
            "signature-add-account",
            L::Add,
            true,
            State::settings_add_account,
        )));
    };
    let input = text_input(edit, BODY.lh(22.))
        .key("settings-signature")
        .label(L::Signature.get())
        .w_full()
        .min_h(118.)
        .padding(12.)
        .color(p.ink)
        .caret(p.ink, p.selected)
        .wrap_anywhere()
        .on_edit(move |s: &mut State| s.settings.signature_edits.entry(id).or_default());
    let saved = s
        .preferences
        .signatures
        .get(&id.to_string())
        .map_or("", String::as_str);
    body.child(form_row(
        p,
        L::FilterAccount.get(),
        select_width(account_picker(s, p, true)),
    ))
    .child(form_row(
        p,
        L::Signature.get(),
        scroll(col().w_full().h(144.).child(input))
            .radius(8.)
            .fill(p.bg)
            .border(1., p.line)
            .focus_within_ring(1., 0., p.accent),
    ))
    .child(
        rune::row().w_full().justify_end().child(
            button(
                p,
                "settings-save-signature",
                L::Save,
                true,
                State::save_signature,
            )
            .opacity(if edit.text == saved { 0.45 } else { 1. })
            .disabled(edit.text == saved || s.busy.is_some()),
        ),
    )
}
