use super::{
    BELL, CHECK, language,
    pages::{HINT, PAD, TEXT_INSET, account_picker, card, group, heading, page, select_width},
};
use crate::ui::components::*;
use crate::{i18n::Label as L, state::State};
use mail_engine::{MailPreferences, SyncInterval};
use rune::{El, Icon, col, icon, row};

glyph!(
    LIST,
    "M9 6h11 M9 12h11 M9 18h11 M4.5 6h.01 M4.5 12h.01 M4.5 18h.01"
);
glyph!(TRAY, "M3 5h18v13H3z M9 21h6 M12 18v3");
glyph!(OPENED, "M3 10l9-6 9 6v10H3z M3 10l9 6 9-6");
glyph!(SEND, "M21 3 10.5 13.5 M21 3l-6.5 18-4-7.5L3 9.5z");
glyph!(UNDO, "M9 14 4 9l5-5 M4 9h10.5a5.5 5.5 0 0 1 0 11H11");
glyph!(BLIND_COPY, "M8 8h11v11H8z M5 16V5h11");
glyph!(REPLY, "M9 17l-5-5 5-5 M4 12h10a6 6 0 0 1 6 6v1");
glyph!(
    LINK,
    "M10 13.5a4.5 4.5 0 0 0 6.8.5l2.7-2.7a4.5 4.5 0 0 0-6.4-6.4l-1.5 1.5 M14 10.5a4.5 4.5 0 0 0-6.8-.5l-2.7 2.7a4.5 4.5 0 0 0 6.4 6.4l1.5-1.5"
);
glyph!(
    IMAGE,
    "M4 5h16v14H4z M4 16l4.5-4.5 3.5 3.5 2.5-2.5L20 17 M15.5 9.5h.01"
);

/// A switch row. With a glyph it is a card's heading; without one it is nested in a card and
/// aligned with the card title's text column.
#[allow(clippy::too_many_arguments)]
fn switch(
    s: &State,
    p: Palette,
    key: &'static str,
    title: L,
    hint: Option<L>,
    glyph: Option<&'static Icon>,
    preference: fn(&mut MailPreferences) -> &mut bool,
    on: bool,
) -> El {
    let content = match glyph {
        Some(glyph) => heading(
            p,
            glyph,
            title.get(),
            hint.map(L::get),
            Some(switch_track(p, on)),
        ),
        None => row()
            .w_full()
            .min_w(0.)
            .gap(12.)
            .center_y()
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(3.)
                    .child(label(title.get(), NAV, p.ink).wrap())
                    .children(hint.map(|h| label(h.get(), HINT, p.muted).wrap())),
            )
            .child(switch_track(p, on)),
    };
    let mut line = row()
        .w_full()
        .min_w(0.)
        .min_h(if glyph.is_some() { 58. } else { 46. })
        .py(if glyph.is_some() { PAD } else { 10. })
        .pr(PAD)
        .pl(if glyph.is_some() { PAD } else { TEXT_INSET })
        .center_y()
        .hover(p.hover)
        .child(content);
    if glyph.is_none() {
        line = line.border_sides([1., 0., 0., 0.], p.rule);
    }
    press(line, key, title.get(), move |s| {
        s.change_mail_preferences(|prefs| *preference(prefs) = !on)
    })
    .role("switch")
    .checked(on)
    .disabled(s.busy.is_some())
}

macro_rules! setting {
    ($s:expr,$p:expr,$key:literal,$label:ident,$hint:expr,$glyph:expr,$field:ident) => {
        switch(
            $s,
            $p,
            $key,
            L::$label,
            $hint,
            $glyph,
            |prefs| &mut prefs.$field,
            $s.preferences.$field,
        )
    };
}

/// A card made only of switches; the first carries the icon and description.
fn switch_card(p: Palette, rows: impl IntoIterator<Item = El>) -> El {
    group(p).clip_rounded(9.).children(rows)
}

fn choices<T: Copy + PartialEq + 'static>(
    s: &State,
    p: Palette,
    key: &'static str,
    options: &[(T, &str)],
    selected: T,
    change: fn(&mut MailPreferences, T),
) -> El {
    let active = s.settings.picking_option == Some(key);
    let name = options
        .iter()
        .find(|(v, _)| *v == selected)
        .map(|(_, n)| *n)
        .unwrap_or_default();
    let mut control = group(p).padding(3.).child(
        press(
            row()
                .w_full()
                .min_h(34.)
                .px(9.)
                .center_y()
                .gap(8.)
                .radius(6.)
                .hover(p.hover)
                .child(label(name, NAV, p.ink).grow(1.).min_w(0.).wrap())
                .child(icon(&DOWN, 15.).color(p.muted)),
            key,
            name,
            move |s| {
                s.settings.picking_option = (!active).then_some(key);
                s.settings.picking_account = false;
            },
        )
        .expanded(active),
    );
    if active {
        for (index, &(value, title)) in options.iter().enumerate() {
            let item = row()
                .w_full()
                .min_h(32.)
                .px(9.)
                .gap(8.)
                .center_y()
                .radius(5.)
                .hover(p.hover)
                .child(label(title, NAV, p.ink).min_w(0.).grow(1.).wrap())
                .children((value == selected).then(|| icon(&CHECK, 15.).color(p.accent)));
            control = control.child(
                press(item, format!("{key}-{index}"), title, move |s| {
                    s.change_mail_preferences(|prefs| change(prefs, value))
                })
                .role("radio")
                .checked(value == selected),
            );
        }
    }
    control
}

pub(super) fn general(s: &State, p: Palette) -> El {
    let refresh = choices(
        s,
        p,
        "settings-sync-interval",
        &[
            (SyncInterval::Manual, L::OnlyManually.get()),
            (SyncInterval::OneMinute, "1 min"),
            (SyncInterval::FiveMinutes, "5 min"),
            (SyncInterval::FifteenMinutes, "15 min"),
            (SyncInterval::ThirtyMinutes, "30 min"),
        ],
        s.preferences.sync_interval,
        |prefs, v| prefs.sync_interval = v,
    );
    let count = s.accounts.len().to_string();
    let manage = press(
        row()
            .w_full()
            .min_w(0.)
            .min_h(44.)
            .pl(TEXT_INSET)
            .pr(PAD)
            .gap(10.)
            .center_y()
            .hover(p.hover)
            .border_sides([1., 0., 0., 0.], p.rule)
            .child(
                label(L::ManageAccounts.get(), NAV, p.ink)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            )
            .child(label(&count, FIGURE, p.muted))
            .child(icon(&ARROW, 14.).color(p.muted)),
        "settings-manage-accounts",
        L::Accounts.get(),
        |s| s.settings_tab(crate::settings::Tab::Accounts),
    );
    let add = icon_button(
        p,
        "settings-add-account",
        L::Add,
        &PLUS,
        State::settings_add_account,
    );
    page([
        language::view(s, p),
        card(
            p,
            &MAIL,
            L::DefaultMail.get(),
            Some(L::DefaultMailHint.get()),
            Some(icon_button(
                p,
                "set-default-mail",
                L::SetDefaultMail,
                &ARROW,
                State::select_default_mail_app,
            )),
        ),
        switch_card(
            p,
            [press(
                row()
                    .w_full()
                    .min_w(0.)
                    .padding(PAD)
                    .hover(p.hover)
                    .child(heading(
                        p,
                        &TRAY,
                        L::CloseToTray.get(),
                        Some(L::CloseToTrayHint.get()),
                        Some(switch_track(p, s.appearance.close_to_tray)),
                    )),
                "settings-close-to-tray",
                L::CloseToTray.get(),
                |s| s.update_look(|prefs| prefs.close_to_tray = !prefs.close_to_tray),
            )
            .role("switch")
            .checked(s.appearance.close_to_tray)],
        ),
        card(
            p,
            &REFRESH,
            L::SyncFrequency.get(),
            Some(L::SyncFrequencyHint.get()),
            None,
        )
        .child(select_width(refresh)),
        group(p)
            .clip_rounded(9.)
            .child(
                heading(
                    p,
                    &PEOPLE,
                    L::Accounts.get(),
                    Some(L::AccountsHint.get()),
                    Some(add),
                )
                .padding(PAD),
            )
            .child(manage),
    ])
}

pub(super) fn reading(s: &State, p: Palette) -> El {
    page([
        group(p)
            .clip_rounded(9.)
            .child(
                heading(
                    p,
                    &LIST,
                    L::InboxLayout.get(),
                    Some(L::InboxLayoutHint.get()),
                    None,
                )
                .padding(PAD),
            )
            .child(setting!(
                s,
                p,
                "settings-group",
                GroupThreads,
                None,
                None,
                group_by_conversation
            ))
            .child(setting!(
                s,
                p,
                "settings-snippets",
                ShowSnippets,
                None,
                None,
                show_snippets
            ))
            .child(setting!(
                s,
                p,
                "settings-density",
                CompactList,
                None,
                None,
                compact_list
            )),
        switch_card(
            p,
            [setting!(
                s,
                p,
                "settings-mark-read",
                MarkOnOpen,
                Some(L::MarkOnOpenHint),
                Some(&OPENED),
                mark_read_on_open
            )],
        ),
        screener(s, p),
    ])
}

/// One switch per account: screening is opted into mailbox by mailbox.
fn screener(s: &State, p: Palette) -> El {
    let mut card = group(p).clip_rounded(9.).child(
        heading(
            p,
            &crate::ui::threads::SCREENER,
            L::ScreenNewSenders.get(),
            Some(L::ScreenNewSendersHint.get()),
            None,
        )
        .padding(PAD),
    );
    for account in &s.accounts {
        let id = account.id;
        let on = s.screening.accounts.contains(&id);
        let line = row()
            .w_full()
            .min_w(0.)
            .min_h(46.)
            .py(10.)
            .pr(PAD)
            .pl(TEXT_INSET - 20.)
            .gap(12.)
            .center_y()
            .hover(p.hover)
            .border_sides([1., 0., 0., 0.], p.rule)
            .child(dot(account_tint(id), 8.))
            .child(
                label(&account.email, NAV, p.ink)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(switch_track(p, on));
        card = card.child(
            press(
                line,
                format!("settings-screen-{id}"),
                &account.email,
                move |s| s.set_screening(id, !on),
            )
            .role("switch")
            .checked(on)
            .disabled(s.busy.is_some()),
        );
    }
    card
}

pub(super) fn composing(s: &State, p: Palette) -> El {
    let delay = choices(
        s,
        p,
        "settings-undo-delay",
        &[
            (0, L::SendImmediately.get()),
            (5, "5 s"),
            (10, "10 s"),
            (30, "30 s"),
        ],
        s.preferences.undo_send_seconds,
        |prefs, v| prefs.undo_send_seconds = v,
    );
    page([
        card(
            p,
            &SEND,
            L::DefaultSender.get(),
            Some(L::DefaultSenderHint.get()),
            None,
        )
        .child(select_width(account_picker(s, p, false))),
        card(
            p,
            &UNDO,
            L::UndoDelay.get(),
            Some(L::UndoDelayHint.get()),
            None,
        )
        .child(select_width(delay)),
        switch_card(
            p,
            [setting!(
                s,
                p,
                "settings-bcc",
                BccMyself,
                Some(L::BccHint),
                Some(&BLIND_COPY),
                bcc_self
            )],
        ),
        group(p)
            .clip_rounded(9.)
            .child(
                heading(
                    p,
                    &REPLY,
                    L::ReplyOptions.get(),
                    Some(L::ReplyOptionsHint.get()),
                    None,
                )
                .padding(PAD),
            )
            .child(setting!(
                s,
                p,
                "settings-reply-all",
                ReplyAllDefault,
                None,
                None,
                reply_all_by_default
            ))
            .child(setting!(
                s,
                p,
                "settings-quote",
                QuoteReplies,
                None,
                None,
                quote_replies
            )),
    ])
}

pub(super) fn notifications(s: &State, p: Palette) -> El {
    let mut rows = vec![setting!(
        s,
        p,
        "settings-notify",
        DesktopAlerts,
        Some(L::DesktopAlertsHint),
        Some(&BELL),
        notify_new_mail
    )];
    if s.preferences.notify_new_mail {
        rows.push(setting!(
            s,
            p,
            "settings-notify-preview",
            NotificationPreview,
            Some(L::NotificationPreviewHint),
            None,
            notify_preview
        ));
        rows.push(setting!(
            s,
            p,
            "settings-notify-attention",
            ArrivalAttention,
            Some(L::ArrivalAttentionHint),
            None,
            notify_attention
        ));
    }
    rows.push(setting!(
        s,
        p,
        "settings-notify-badge",
        UnreadBadge,
        Some(L::UnreadBadgeHint),
        None,
        notify_badge
    ));
    page([switch_card(p, rows)])
}

pub(super) fn privacy(s: &State, p: Palette) -> El {
    let mut external = card(
        p,
        &IMAGE,
        L::ExternalContent.get(),
        Some(L::ImagePrivacy.get()),
        None,
    );
    let mut listed = false;
    for account in &s.accounts {
        let id = account.id;
        let Some(options) = s.preferences.mailboxes.get(&id.to_string()) else {
            continue;
        };
        if options.allowed_image_senders.is_empty() {
            continue;
        }
        if !listed {
            external = external.child(label(L::AllowedImageSenders.get(), NAV_ON, p.ink));
            listed = true;
        }
        let mut group = col()
            .w_full()
            .min_w(0.)
            .gap(3.)
            .child(label(&account.email, CAPTION, p.muted).wrap_anywhere());
        for address in &options.allowed_image_senders {
            let sender = address.clone();
            let remove = icon_button(
                p,
                &format!("revoke-image-{id}-{address}"),
                L::RevokeImagePermission,
                &CLOSE,
                move |s| s.set_sender_images(id, sender.clone(), false),
            )
            .label(format!("{} · {address}", L::RevokeImagePermission.get()));
            group = group.child(
                row()
                    .w_full()
                    .min_w(0.)
                    .gap(8.)
                    .center_y()
                    .child(
                        label(address, NAV, p.ink)
                            .grow(1.)
                            .min_w(0.)
                            .wrap_anywhere(),
                    )
                    .child(remove),
            );
        }
        external = external.child(group);
    }
    page([
        switch_card(
            p,
            [setting!(
                s,
                p,
                "settings-confirm-links",
                ConfirmLinks,
                Some(L::ConfirmLinksHint),
                Some(&LINK),
                confirm_external_links
            )],
        ),
        external,
    ])
}
