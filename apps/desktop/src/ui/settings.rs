use crate::ui::select::{LightDismiss, backdrop};
mod filing_rules;
mod info;
mod language;
mod mailboxes;
mod pages;
mod preferences;
use super::{accounts, appearance, components::*};
use crate::{i18n::Label as L, settings::Tab, state::State};
use rune::{Color, El, Icon, col, icon, row};

glyph!(
    GEAR,
    "M9.8 3h4.4l.6 2.4 1.5.9 2.4-.7 2.2 3.8-1.8 1.8v1.7l1.8 1.8-2.2 3.8-2.4-.7-1.5.9-.6 2.4H9.8l-.6-2.4-1.5-.9-2.4.7-2.2-3.8 1.8-1.8v-1.7L3.1 9.4l2.2-3.8 2.4.7 1.5-.9z M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0"
);
glyph!(
    PALETTE,
    "M12 3a9 9 0 1 0 0 18h1a2 2 0 0 0 1.4-3.4 1.7 1.7 0 0 1 1.2-2.9H18a3 3 0 0 0 3-3A9 9 0 0 0 12 3z M7 11h.01 M9 7.5h.01 M14 7h.01 M17.5 10h.01"
);
glyph!(CHECK, "m5 12 5 5 9-10");

pub(super) fn gear(p: Palette) -> El {
    glyph_button(
        p,
        "open-settings",
        L::Preferences,
        &GEAR,
        36.,
        State::open_settings,
    )
}

glyph!(SHIELD, "M12 3 4 6v5c0 5 3 8 8 10 5-2 8-5 8-10V6z");
glyph!(
    BELL,
    "M5 16h14l-2-3V9a5 5 0 0 0-10 0v4z M10 19a2 2 0 0 0 4 0"
);
glyph!(
    INFO,
    "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0 M12 11v6 M12 7h.01"
);
glyph!(
    SIGN,
    "M3 16.5c2.5-5 4.6-8.4 6-7.4 1.5 1-1.8 6.6.2 6.9 1.6.2 2.6-3.3 4.2-3.2 1.3.1 1 2.7 2.6 2.7 1 0 1.8-.8 3.5-1.5 M3 20h18"
);
glyph!(
    BOOK,
    "M3 5h5.5A3.5 3.5 0 0 1 12 8.5V20a2.5 2.5 0 0 0-2.5-2.5H3z M21 5h-5.5A3.5 3.5 0 0 0 12 8.5V20a2.5 2.5 0 0 1 2.5-2.5H21z"
);

const SECTIONS: &[(Tab, L, &Icon, &str)] = &[
    (Tab::General, L::General, &GEAR, "settings-general"),
    (
        Tab::Appearance,
        L::Appearance,
        &PALETTE,
        "settings-appearance",
    ),
    (Tab::Sync, L::Notifications, &BELL, "settings-notifications"),
    (Tab::Privacy, L::Privacy, &SHIELD, "settings-privacy"),
    (Tab::Accounts, L::Accounts, &PEOPLE, "settings-accounts"),
    (Tab::Mail, L::Reading, &BOOK, "settings-mail"),
    (Tab::Composing, L::Composing, &PEN, "settings-compose"),
    (Tab::Signatures, L::Signatures, &SIGN, "settings-signatures"),
    (
        Tab::Rules,
        L::FilingRules,
        &filing_rules::RULE_ICON,
        "settings-rules",
    ),
    (Tab::Info, L::Info, &INFO, "settings-info"),
];

fn nav(s: &State, p: Palette, compact: bool) -> El {
    let mut list = col().w_full().gap(2.);
    if !compact {
        list = list.padding(10.).fill(p.side).child(
            label(L::Preferences.get(), HEADING, p.ink)
                .px(10.)
                .mt(6.)
                .mb(10.),
        );
    }
    let mut info = None;
    for &(tab, title, glyph, key) in SECTIONS {
        let active = s.settings.tab == tab;
        let group = match tab {
            Tab::General => Some(L::AppSettings),
            Tab::Accounts => Some(L::YourMail),
            Tab::Rules => Some(L::AdvancedSettings),
            _ => None,
        };
        if let Some(title) = group {
            list = list.child(label(title.get(), CAPTION, p.faint).px(9.).mt(9.).mb(4.));
        }
        let color = if active {
            p.sidebar_selected_text
        } else {
            p.ink
        };
        let tile = row()
            .w_full()
            .min_h(35.)
            .px(9.)
            .py(5.)
            .radius(6.)
            .center_y()
            .gap(9.)
            .fill(if active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(p.hover)
            .child(icon(glyph, 16.).color(if active { color } else { p.muted }))
            .child(
                label(title.get(), if active { NAV_ON } else { NAV }, color)
                    .min_w(0.)
                    .grow(1.)
                    .wrap(),
            );
        // A narrow window lists the pages as options of a popover, where the arrows move
        // between them and Return opens one; beside the page they're tabs.
        let control =
            press(tile, key, title.get(), move |s| s.settings_tab(tab)).focus_selected(active);
        let control = if compact {
            control.role("option").checked(active).focus_fill(p.hover)
        } else {
            control.role("tab")
        };
        if tab == Tab::Info && !compact {
            info = Some(control);
        } else {
            list = list.child(control);
        }
    }
    if compact {
        return compact_nav(s, p, list);
    }
    col()
        .key("settings-tabs")
        // The sidebar replaces the compact page list, which stays closed when it returns.
        .on_mount(|s: &mut State, _| s.settings.navigation_open = false)
        .h_full()
        .w(NAV_WIDTH)
        .fill(p.side)
        .role("tablist")
        .label(L::Preferences.get())
        .border_sides([0., 1., 0., 0.], p.rule)
        .child(scroll(list).grow(1.))
        .child(col().w_full().px(10.).pb(10.).children(info))
}

/// A narrow window shows the open page's name; pressing it lists the pages in a popover.
fn compact_nav(s: &State, p: Palette, list: El) -> El {
    let open = s.settings.navigation_open;
    let Some(&(_, title, glyph, current)) = SECTIONS.iter().find(|x| x.0 == s.settings.tab) else {
        return list;
    };
    let trigger = row()
        .w_full()
        .min_h(34.)
        .px(8.)
        .gap(9.)
        .center_y()
        .hover(p.hover)
        .radius(6.)
        .child(icon(glyph, 16.).color(p.muted))
        .child(
            label(title.get(), NAV_ON, p.ink)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        )
        .child(icon(&DOWN, 15.).color(p.muted));
    if open {
        super::select::float(
            super::select::popover(
                "settings-navigation",
                rune::Align::Start,
                260.,
                list,
                p,
                Some(current.to_owned()),
                |s| s.settings.navigation_open = false,
            )
            // The pages are listed in the sidebar's colours, as in a wide window.
            .fill(p.side)
            .border(1., p.rule)
            .role("listbox")
            .label(L::Preferences.get())
            .focus_group(),
        );
    }
    col()
        .w_full()
        .padding(10.)
        .fill(p.side)
        .border_sides([0., 0., 1., 0.], p.rule)
        .child(
            press(
                trigger,
                "settings-navigation",
                &format!("{}: {}", L::Preferences.get(), title.get()),
                move |s| s.settings.navigation_open = !open,
            )
            // Return opens the pages rather than submitting a form on the page below.
            .press_on_return()
            .has_popup(rune::HasPopup::Listbox)
            .controls("settings-navigation-list")
            .expanded(open),
        )
}

const NAV_WIDTH: f32 = 195.;

pub(super) fn overlay(s: &State, p: Palette, [width, height]: [f32; 2]) -> El {
    let w = width * 0.9;
    let h = height * 0.9;
    let compact = w < 650.;
    let inset = if compact { 14. } else { 26. };
    let available = w - if compact { 0. } else { NAV_WIDTH } - 2. * inset;
    let pane = if s.settings.connecting {
        accounts::accounts(s, p)
    } else {
        let content = match s.settings.tab {
            Tab::Accounts => pages::account_list(s, p),
            Tab::General => preferences::general(s, p),
            Tab::Info => info::view(s, p),
            Tab::Rules => filing_rules::view(s, p),
            Tab::Mail => preferences::reading(s, p),
            Tab::Composing => preferences::composing(s, p),
            Tab::Sync => preferences::notifications(s, p),
            Tab::Privacy => preferences::privacy(s, p),
            Tab::Signatures => pages::signatures(s, p),
            Tab::Appearance => appearance::view(s, p, available),
        };
        let max = if s.settings.tab == Tab::Appearance {
            784.
        } else {
            680.
        };
        let mut inner = col().w_full().max_w(max).gap(12.).child(content);
        if s.busy.is_some() || !s.notice.is_empty() {
            inner = inner.child(notice(s, p));
        }
        scroll(
            col()
                .key("settings-scroll")
                .w_full()
                .h_full()
                .padding(inset)
                .center_y()
                .on_scroll_offset({
                    let scrolled = s.settings.scrolled.clone();
                    move |at| scrolled.set(at.offset[1])
                })
                .child(inner),
        )
    };
    let section_title = SECTIONS
        .iter()
        .find(|(tab, ..)| *tab == s.settings.tab)
        .map(|(_, label, ..)| *label)
        .unwrap_or(L::Preferences);
    let section_title = if s.settings.tab == Tab::Rules
        && let Some(form) = &s.rules.editor
    {
        if s.rules.items.iter().any(|r| r.id == form.rule.id) {
            L::EditFilingRule
        } else {
            L::NewFilingRule
        }
    } else {
        section_title
    };
    let nav = nav(s, p.sidebar(), compact);
    let head = row()
        .w_full()
        .h(51.)
        .px(16.)
        .center_y()
        .border_sides([0., 0., 1., 0.], p.rule)
        .child(
            label(
                if compact && !(s.settings.tab == Tab::Rules && s.rules.editor.is_some()) {
                    L::Preferences.get()
                } else {
                    section_title.get()
                },
                HEADING,
                p.ink,
            )
            .grow(1.),
        )
        .child(icon_button(
            p,
            "settings-close",
            L::CloseSettings,
            &CLOSE,
            State::close_settings,
        ));
    let body_content = super::switches_at_once(
        col()
            .key(if s.settings.connecting {
                "settings-connect".into()
            } else {
                format!("settings-page-{}", s.settings.tab as u8)
            })
            .grow(1.)
            .min_h(0.)
            .min_w(0.)
            .child(pane),
    );
    let body = if compact {
        col()
            .w_full()
            .h_full()
            .child(head)
            .child(nav)
            .child(body_content)
    } else {
        row().w_full().h_full().child(nav).child(
            col()
                .grow(1.)
                .min_w(0.)
                .h_full()
                .child(head)
                .child(body_content),
        )
    };
    let dialog = col()
        .key("settings-dialog")
        .size(w, h)
        .clip_rounded(12.)
        .radius(12.)
        .fill(p.bg)
        .border(1., p.line)
        .shadow(8., 30., Color::BLACK.alpha(0.27))
        .role("dialog")
        .label(L::Preferences.get())
        .hit()
        .light_dismiss(State::close_settings)
        .modal_scope("window")
        .focus_return("open-settings")
        .child(body);
    super::switches_at_once(backdrop(0.38).hit().child(dialog))
}
