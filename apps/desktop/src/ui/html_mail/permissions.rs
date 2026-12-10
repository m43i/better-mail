//! Keep one-message loading and the per-account sender preference distinct.
use super::Document;
use crate::{
    i18n::Label as L,
    state::State,
    ui::components::{META, NAV_ON, Palette, glyph, label, press, switch_track},
};
use rune::{El, col, icon, row};

glyph!(PICTURE, "M4 5h16v14H4z M4 16l5-5 4 4 3-3 4 4 M15 9h.01");

pub(super) fn banner(doc: &Document, s: &State, p: Palette) -> El {
    let loading = doc.loading.is_some();
    let status = if loading {
        L::LoadingMailImages
    } else if doc.failed {
        L::MissingMailImages
    } else {
        L::RemoteMailImages
    };
    let sender = s.image_sender();
    let mut caption = col()
        .min_w(0.)
        .grow(1.)
        .gap(2.)
        .child(label(status.get(), NAV_ON, p.ink).wrap());
    if let Some((_, address)) = &sender {
        caption = caption.child(
            label(address, META, p.muted)
                .key("image-sender-address")
                .truncate()
                .elide_middle()
                .help(address),
        );
    }
    let heading = row()
        .min_w(0.)
        .grow(1.)
        .gap(10.)
        .center_y()
        .child(
            row()
                .size(28., 28.)
                .center()
                .radius(7.)
                .fill(p.card.mix(p.accent, 0.12))
                .child(icon(&PICTURE, 16.).color(p.ink)),
        )
        .child(caption);
    let mut actions = row().gap(4.).center_y();
    if let Some((account, address)) = sender.filter(|_| !s.sender_images_allowed()) {
        let accessible = format!("{} {}", L::AlwaysAllowSenderImages.get(), address);
        actions = actions.child(press(
            action(p, L::AllowSenderImages, false).help(&accessible),
            "sender-image-permission",
            &accessible,
            move |s| s.set_sender_images(account, address.clone(), true),
        ));
    }
    if !loading {
        let title = if doc.failed {
            L::RetryMailImages
        } else if s.sender_images_allowed() {
            L::LoadMailImages
        } else {
            L::LoadImagesOnce
        };
        actions = actions.child(press(
            action(p, title, true),
            "load-mail-images",
            title.get(),
            State::load_mail_images,
        ));
    }
    let narrow = s.reader.viewport_width < 450.;
    let band = if narrow {
        col().gap(8.)
    } else {
        row().center_y().gap(12.)
    };
    let mut band = band
        .key("mail-image-banner")
        .w_full()
        .min_w(0.)
        .px(12.)
        .py(8.)
        .radius(8.)
        .fill(p.card)
        .border(1., p.rule)
        .child(heading);
    if !loading || doc.showing_permission(s) {
        band = band.child(if narrow { actions.self_end() } else { actions });
    }
    band
}

fn action(p: Palette, title: L, primary: bool) -> El {
    let control = row()
        .h(30.)
        .px(10.)
        .center()
        .radius(6.)
        .hover(p.hover)
        .press(p.line);
    let control = if primary {
        control
            .fill(p.card.mix(p.accent, 0.14))
            .border(1., p.line.mix(p.accent, 0.32))
    } else {
        control
    };
    control.child(label(
        title.get(),
        META,
        if primary {
            p.ink
        } else {
            p.muted.mix(p.ink, 0.45)
        },
    ))
}

/// Message details retain an explicit sender preference after the image banner disappears.
pub(in crate::ui) fn sender_permission(s: &State, p: Palette) -> Option<El> {
    if s.reader.document.as_ref()?.remote.is_empty() {
        return None;
    }
    let (account, address) = s.image_sender()?;
    let allowed = s.sender_images_allowed();
    let accessible = format!(
        "{} {}",
        if allowed {
            L::AskForSenderImages
        } else {
            L::AlwaysAllowSenderImages
        }
        .get(),
        address
    );
    let control = row()
        .w_full()
        .min_w(0.)
        .gap(10.)
        .px(8.)
        .py(6.)
        .center_y()
        .radius(6.)
        .hover(p.hover)
        .child(icon(&PICTURE, 16.).color(p.muted))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(label(L::AutomaticMailImages.get(), NAV_ON, p.ink).wrap())
                .child(label(&address, META, p.muted).wrap_anywhere()),
        )
        .child(switch_track(p, allowed));
    Some(
        press(control, "sender-image-permission", &accessible, move |s| {
            s.set_sender_images(account, address.clone(), !allowed)
        })
        .role("switch")
        .checked(allowed),
    )
}
