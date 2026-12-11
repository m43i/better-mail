use super::components::*;
use crate::ui::select::LightDismiss;
use crate::{i18n::Label as L, state::State};
use rune::{Color, El, Tx, col, row};
use url::{Position, Url};

/// Invoked only by activating a link in a received message.
pub(super) fn request(s: &mut State, value: &str, tx: &mut Tx) {
    let Some(url) = mail_core::parse_web_address(value) else {
        s.receive_mail_link(value);
        return;
    };
    if s.preferences.confirm_external_links {
        s.link_prompt = Some(url);
    } else {
        open(s, &url, tx);
    }
}

fn open(s: &mut State, url: &Url, tx: &mut Tx) {
    if let Err(e) = tx.open_url(url.as_str()) {
        s.notice = e.to_string();
    }
}

fn confirm(s: &mut State, tx: &mut Tx) {
    if let Some(url) = s.link_prompt.take() {
        open(s, &url, tx);
    }
}

fn cancel(s: &mut State) {
    s.link_prompt = None;
}

pub(super) fn overlay(s: &State, p: Palette, [width, height]: [f32; 2], root: El) -> El {
    let Some(url) = &s.link_prompt else {
        return root;
    };
    let title = L::ConfirmOpenLink.get();
    // Display the actual host and port separately from any sender-supplied userinfo.
    let destination = &url[Position::BeforeHost..Position::AfterPort];
    let details = col()
        .w_full()
        .min_w(0.)
        .gap(6.)
        .child(
            label(destination, NAV_ON, p.ink)
                .key("link-destination")
                .wrap_anywhere(),
        )
        .child(
            label(url.as_str(), NAV, p.muted)
                .key("link-address")
                .wrap_anywhere()
                .selectable(true),
        );
    let buttons = row()
        .w_full()
        .justify_end()
        .gap(8.)
        .child(
            button_surface(p, "link-cancel", L::Cancel, false)
                .autofocus()
                .default_button()
                .on_press(cancel),
        )
        .child(
            button_surface(p, "link-open", L::OpenLink, true)
                .on_press(confirm)
                .on_key(|s: &mut State, event, tx| {
                    if event.key == rune::Key::Enter && event.mods == rune::Mods::default() {
                        confirm(s, tx);
                        true
                    } else {
                        false
                    }
                }),
        );
    let card = col()
        .key("link-prompt")
        .role("dialog")
        .label(title)
        .w((width - 24.).clamp(1., 420.))
        .max_h((height - 24.).max(1.))
        .min_h(0.)
        .padding(16.)
        .gap(14.)
        .radius(10.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(8., 24., Color::BLACK.alpha(0.20))
        .hit()
        .light_dismiss(cancel)
        .focus_return("reader")
        .child(label(title, HEADING, p.ink).wrap())
        .child(scroll(details))
        .child(buttons);
    root.child(
        col()
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .center()
            .fill(Color::BLACK.alpha(0.26))
            .child(card),
    )
}

#[cfg(test)]
mod tests;
