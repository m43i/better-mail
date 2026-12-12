mod accounts;
mod appearance;
mod folders;
pub(crate) mod html_mail;
mod mail_dialogs;
mod settings;
pub use accounts::ProviderMarks;
pub(crate) mod components;
mod compose;
mod compose_format;
mod contacts;
pub(crate) mod context_menu;
pub(crate) mod inline_media;
pub(crate) mod link_prompt;
pub(crate) mod mail_search;
mod mailbox;
pub(crate) mod select;
mod selection;
mod sync_status;
pub(crate) mod tags;
mod threads;
mod universal;
use crate::state::{Screen, State};
use components::*;
use rune::{Cx, El, col, row};
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    select::begin();
    s.appearance.language.activate();
    let accent = cx.accent();
    let default = rune::SystemAccent::DEFAULT.accent(cx.system_dark());
    let system_accent = ([
        accent.r - default.r,
        accent.g - default.g,
        accent.b - default.b,
    ]
    .iter()
    .any(|d| d.abs() > 0.01))
    .then_some(accent);
    let colors = s.appearance.colors(
        cx.system_dark(),
        system_accent,
        cx.system_contrast().is_some(),
    );
    let p = Palette::from_colors(&colors);
    let bounds = cx.layout_size("window").unwrap_or([1180., 760.]);
    let body = match s.settings.origin.unwrap_or(s.screen) {
        Screen::Accounts
        | Screen::Preset(_)
        | Screen::Password
        | Screen::OAuth(_)
        | Screen::Servers
        | Screen::Ews => {
            if s.settings.origin.is_some() {
                col().w_full().h_full().fill(p.bg)
            } else {
                let setup = col().w_full().h_full().child(accounts::accounts(s, p));
                if s.accounts.is_empty() && s.screen == Screen::Accounts {
                    setup.child(
                        rune::el()
                            .pin(None, None, Some(12.), Some(12.))
                            .child(settings::gear(p)),
                    )
                } else {
                    setup
                }
            }
        }
        Screen::Organize => threads::organizer(s, p, bounds),
        Screen::Mail => mailbox::workspace(s, p, bounds[0]),
        Screen::Reminders => row()
            .w_full()
            .h_full()
            .child(crate::reminders::view(s, p, bounds[0]))
            .child(mailbox::rail(s, p)),
        Screen::Contacts => row()
            .w_full()
            .h_full()
            .child(contacts::view(s, p, bounds[0]))
            .child(mailbox::rail(s, p)),
        Screen::Calendar => row()
            .w_full()
            .h_full()
            .child(crate::calendar::view(s, p, bounds[0]))
            .child(mailbox::rail(s, p)),
        Screen::NewFolder(_) | Screen::Move => mail_dialogs::view(s, p, bounds),
    };
    let root = selection::drag_area(
        col()
            .key("window")
            .on_layout_tx(|s: &mut State, [_, _, width, _], tx| {
                s.notifications.compact = width < mailbox::COMPACT_WIDTH;
                tx.live_only();
            })
            .w_full()
            .grow(1.)
            .min_h(0.)
            .child(page(s, body)),
        crate::selection::Place::Window,
    );
    let root = if s.screen == Screen::Mail {
        root.children(compose::dock(s, p, bounds).map(appears_at_once))
    } else {
        root
    };
    let root = if s.screen == Screen::Mail
        && let Some(window) = s.draft_window
    {
        root.child(appears_at_once(compose::compose(s, p, bounds, window, cx)))
    } else {
        root
    };
    let root = if s.screen == Screen::Calendar {
        crate::calendar::invites::overlay(s, p, bounds, root)
    } else {
        root
    };
    let root = if matches!(
        s.screen,
        Screen::Reminders | Screen::Calendar | Screen::Mail
    ) {
        crate::reminders::overlay(s, p, root)
    } else {
        root
    };
    let root = mail_dialogs::confirm_delete(s, p, bounds, root);
    let root = link_prompt::overlay(s, p, bounds, root);
    let root = if s.settings.origin.is_some() {
        root.child(settings::overlay(s, p, bounds))
    } else {
        root
    };
    let search = mail_search::controls(s, p);
    let root = col().w_full().h_full().child(search).child(root);
    let root = context_menu::overlay(s, p, bounds, root);
    let root = if s.screen == Screen::Mail {
        tags::menu_overlay(s, p, selection::menu_overlay(s, p, root))
    } else {
        root
    };
    let root = tags::dialog(s, p, root.children(select::floating()));
    let root = crate::notifications::overlay(s, p, bounds[0], root);
    selection::drag_overlay(s, p, root).on_key_preview(mail_search::shortcut)
}

/// What's on screen as one page: a screen or a settings page. A page switches
/// at once: it shows whole the frame it opens, and nothing fades, slides or morphs from the page
/// it replaces, because it shares no element with it.
fn page_key(s: &State) -> String {
    let name = match s.settings.origin.unwrap_or(s.screen) {
        Screen::Mail => "mail",
        Screen::Calendar => "calendar",
        Screen::Reminders => "reminders",
        Screen::Contacts => "contacts",
        Screen::Organize => "organize",
        Screen::NewFolder(_) | Screen::Move => "mail-dialog",
        Screen::Accounts
        | Screen::Preset(_)
        | Screen::Password
        | Screen::OAuth(_)
        | Screen::Servers
        | Screen::Ews => "setup",
    };
    format!("page-{name}")
}

/// Wraps a page so it switches at once; see [`page_key`].
fn page(s: &State, content: El) -> El {
    switches_at_once(col().key(page_key(s)).w_full().h_full().child(content))
}

/// Shows `element` and everything it gains whole, and removes it at once. Its layout keeps its
/// motion, so a window inside it still resizes smoothly.
pub(crate) fn appears_at_once(element: El) -> El {
    element
        .transition(rune::Transition::none())
        .instant_entrances()
}

/// Like [`appears_at_once`], and lands every change inside `element` at once too: what it
/// gains or loses, its layout, opacity and transforms. Colours keep their springs.
pub(crate) fn switches_at_once(element: El) -> El {
    appears_at_once(element).instant_changes()
}

/// A pile's name, for notices outside the UI.
pub(crate) fn pile_label(pile: mail_engine::threads::Pile) -> crate::i18n::Label {
    threads::pile_name(pile)
}

/// A folder's name in the app language.
pub(crate) fn folder_name(folder: &mail_core::Folder) -> &str {
    folders::presentation(folder).0
}

#[cfg(test)]
mod tests;
