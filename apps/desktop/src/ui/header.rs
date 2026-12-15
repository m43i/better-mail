//! The window header: the context tabs on the leading edge, universal search on the trailing
//! edge. The header is part of the window's content, below the platform's own title bar.
use super::components::*;
use crate::{
    i18n::Label as L,
    state::{Screen, State},
};
use rune::{Color, El, Icon, el, icon, row};

const HEIGHT: f32 = 48.;
const TAB: rune::TextStyle = rune::TextStyle::new(14., 550.);
/// The universal search field never grows past this, so it stays a field and not a banner.
const SEARCH_MAX: f32 = 520.;
/// Below this window width the context tabs show icons only. German's labelled tabs end near
/// 510pt; this leaves a search field of [`SEARCH_ROOM`] beside them, so a label never truncates
/// or meets the field: the field shrinks first, then the tabs collapse.
pub(crate) const LABELLED_TABS: f32 = 900.;
/// The narrowest search field beside labelled tabs; the test that guards the breakpoint reads it.
#[cfg(test)]
pub(crate) const SEARCH_ROOM: f32 = 360.;
/// The narrowest search field that still shows its shortcut hint.
const HINT_ROOM: f32 = 300.;

/// Views the context tabs switch between, in order. The `n`th answers Ctrl/Cmd+`n`.
pub(crate) const CONTEXTS: [Screen; 4] = [
    Screen::Mail,
    Screen::Calendar,
    Screen::Reminders,
    Screen::Contacts,
];

fn presentation(screen: Screen) -> (&'static str, L, &'static Icon) {
    match screen {
        Screen::Calendar => ("context-calendar", L::Calendar, &CALENDAR),
        Screen::Reminders => ("context-reminders", L::Reminders, &REMINDERS),
        Screen::Contacts => ("context-contacts", L::Contacts, &PEOPLE),
        _ => ("context-mail", L::Mail, &MAIL),
    }
}

impl State {
    /// The context tab that is current, if the screen shows the context tabs at all.
    pub(crate) fn context(&self) -> Option<Screen> {
        match self.screen {
            Screen::Mail | Screen::Calendar | Screen::Reminders | Screen::Contacts => {
                Some(self.screen)
            }
            _ => None,
        }
    }

    /// Opens one of the [`CONTEXTS`], as its tab or shortcut does. Open settings close first,
    /// saving as their close button does.
    pub(crate) fn switch_context(&mut self, screen: Screen) {
        if self.settings.origin.is_some() {
            self.after_settings(move |s| s.switch_context(screen));
            return;
        }
        match screen {
            Screen::Calendar => self.visit_calendar(self.calendar.date, self.calendar.period),
            Screen::Reminders => self.visit_reminders(),
            Screen::Contacts => self.visit_contacts(),
            _ => self.screen = Screen::Mail,
        }
    }

    /// Ctrl/Cmd+1 to 4 switch between the context tabs while they show and no dialog covers
    /// them.
    pub(crate) fn context_key(&mut self, event: &rune::KeyEvent) -> bool {
        let rune::Key::Command(digit) = event.key else {
            return false;
        };
        if event.mods.shift
            || event.mods.alt
            || self.context().is_none()
            || super::select::dialog_open()
        {
            return false;
        }
        let Some(&screen) = digit
            .to_digit(10)
            .and_then(|n| CONTEXTS.get((n as usize).checked_sub(1)?))
        else {
            return false;
        };
        self.switch_context(screen);
        true
    }
}

fn shortcut(n: usize) -> String {
    let modifier = if cfg!(target_os = "macos") {
        L::ShortcutModifierMac
    } else {
        L::ShortcutModifier
    };
    format!("{}{n}", modifier.get())
}

/// How a context tab shows at the current window width.
#[derive(Clone, Copy, PartialEq)]
enum TabLook {
    Labelled,
    Icon,
    /// Icons on a phone-sized window, a little tighter so search keeps room to type.
    Tight,
}

impl TabLook {
    fn of(width: f32) -> Self {
        if width >= LABELLED_TABS {
            Self::Labelled
        } else if width >= TIGHT {
            Self::Icon
        } else {
            Self::Tight
        }
    }

    fn icon_width(self) -> f32 {
        if self == Self::Tight { 32. } else { 36. }
    }
}

/// Below this window width the header tightens its margins and icon tabs.
const TIGHT: f32 = 600.;

fn tab(s: &State, p: Palette, screen: Screen, n: usize, look: TabLook) -> El {
    let (key, name, glyph) = presentation(screen);
    let active = s.context() == Some(screen);
    let mut glyph = row()
        .size(18., 18.)
        .center()
        .child(icon(glyph, 18.).color(if active { p.accent } else { p.muted }));
    if screen == Screen::Reminders && s.reminders.due_today() {
        glyph = glyph.child(
            dot(p.accent, 6.)
                .key("reminders-due")
                .border(1.5, if active { p.selected } else { p.header })
                .pin(None, Some(-3.), Some(-3.), None),
        );
    }
    let mut body = row()
        .h(32.)
        .gap(7.)
        .radius(8.)
        .center()
        .fill(if active {
            p.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if active { p.selected } else { p.hover })
        .press(p.line)
        .child(glyph);
    body = if look == TabLook::Labelled {
        // One weight for every tab, so switching never shifts its neighbours.
        body.px(11.).child(label(
            name.get(),
            TAB,
            if active {
                p.sidebar_selected_text
            } else {
                p.muted
            },
        ))
    } else {
        body.w(look.icon_width())
    };
    let help = format!("{} ({})", name.get(), shortcut(n));
    press(body, key, name.get(), move |s| s.switch_context(screen))
        .role("tab")
        .checked(active)
        .help(help)
}

fn tabs(s: &State, p: Palette, look: TabLook) -> El {
    let p = p.sidebar();
    let mut strip = row()
        .key("context-tabs")
        .role("tablist")
        .label(L::ContextTabs.get())
        .gap(2.)
        .center_y();
    for (i, screen) in CONTEXTS.into_iter().enumerate() {
        strip = strip.child(tab(s, p, screen, i + 1, look));
    }
    row()
        .gap(6.)
        .center_y()
        .child(strip)
        .child(el().size(1., 20.).fill(p.rule))
        .child(
            super::settings::gear(p)
                .size(look.icon_width(), 32.)
                .radius(8.),
        )
}

pub(super) fn bar(s: &State, p: Palette, width: f32) -> El {
    let look = TabLook::of(width);
    let tight = look == TabLook::Tight;
    let tabs = s.context().map(|_| tabs(s, p, look));
    // What the search field has left beside icon tabs, margins and gaps.
    let room = width - if tabs.is_some() { 230. } else { 40. };
    let search = super::mail_search::bar(s, p, look == TabLook::Labelled || room >= HINT_ROOM)
        .w_full()
        .max_w(SEARCH_MAX);
    row()
        .key("app-header")
        .w_full()
        .h(HEIGHT)
        .px(if tight { 8. } else { 12. })
        .gap(if tight { 8. } else { 16. })
        .center_y()
        .fill(p.header)
        .border_sides([0., 0., 1., 0.], p.rule)
        .children(tabs)
        .child(
            row()
                .key("universal-search")
                .grow(1.)
                .min_w(0.)
                .justify_end()
                .center_y()
                .child(search),
        )
}
