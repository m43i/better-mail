//! A select: a trigger that shows the current choice, and a list of choices that opens over the
//! window below it, so nothing around the trigger moves. One select is open at a time
//! ([`State::open_select`]); Escape or a press outside closes it.
use super::components::*;
use crate::state::State;
use rune::{Align, Color, El, HasPopup, Key, KeyEvent, Side, Tx, col, icon, row};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

glyph!(CHECK, "m5 12 5 5 9-10");

thread_local! {
    static FLOATING: RefCell<Vec<El>> = const { RefCell::new(Vec::new()) };
    static MODAL: Cell<bool> = const { Cell::new(false) };
    static DIALOG: Cell<bool> = const { Cell::new(false) };
}

/// Starts building a view: nothing floats and no modal surface or dialog shows yet.
pub(super) fn begin() {
    FLOATING.with_borrow_mut(Vec::clear);
    MODAL.set(false);
    DIALOG.set(false);
}

/// Floats `overlay` over the window. The view attaches it at its root once it's built, outside
/// every container that would clip it. It shows whole and leaves at once, with the screen
/// that floated it.
pub fn float(overlay: El) {
    FLOATING.with_borrow_mut(|f| f.push(super::appears_at_once(overlay)));
}

/// The overlays floated while building this view, to attach at its root.
pub(super) fn floating() -> Vec<El> {
    FLOATING.with_borrow_mut(std::mem::take)
}

/// Whether the last view showed a menu, popover or dialog that closes on a press outside. It
/// owns the keyboard until it closes, so app shortcuts wait.
pub fn modal_open() -> bool {
    MODAL.get()
}

/// Whether the last view showed a dialog over a dimmed layer. Switching context waits until it
/// closes, as a press on a context tab does.
pub fn dialog_open() -> bool {
    DIALOG.get()
}

/// Notes that this view shows a dialog over a dimmed layer that isn't a [`backdrop`].
pub fn mark_dialog() {
    DIALOG.set(true);
}

/// The dimmed layer over the window that centres a dialog. It shows and leaves with its dialog
/// at once, so closing the dialog leaves nothing fading over the page.
pub fn backdrop(dim: f32) -> El {
    mark_dialog();
    super::appears_at_once(
        col()
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .center()
            .fill(Color::BLACK.alpha(dim)),
    )
}

/// A menu, popover or dialog that closes on Escape or a press outside.
pub trait LightDismiss {
    /// Makes this element modal, running `dismiss` on Escape or a press outside, and holds app
    /// shortcuts while it shows. It appears whole and is gone the frame it closes, and what
    /// changes inside it lands at once.
    fn light_dismiss<S: 'static>(self, dismiss: impl Fn(&mut S) + 'static) -> El;
}

impl LightDismiss for El {
    fn light_dismiss<S: 'static>(self, dismiss: impl Fn(&mut S) + 'static) -> El {
        MODAL.set(true);
        super::switches_at_once(self).modal(true, dismiss)
    }
}

/// A card floating below the element keyed `anchor`, aligned to its `align` edge, keyed `{anchor}-list`, holding `content`
/// and scrolling it past 320 points. Escape or a press outside runs `close`, and focus returns to
/// the anchor. It opens scrolled so the row keyed `reveal`, such as the chosen one, shows. Give
/// it the role and name of what it lists, and float it with [`float`].
pub fn popover(
    anchor: &str,
    align: Align,
    width: f32,
    content: El,
    p: Palette,
    reveal: Option<String>,
    close: impl Fn(&mut State) + 'static,
) -> El {
    popover_card(anchor, align, width, p, close).child(popover_scroll(anchor, content, reveal))
}

fn popover_scroll(anchor: &str, content: El, reveal: Option<String>) -> El {
    let scroller = format!("{anchor}-scroll");
    let list = scroller.clone();
    scroll(col().key(scroller).w_full().child(content.w_full()))
        .max_h(320.)
        .on_mount(move |_: &mut State, tx: &mut Tx| {
            if let Some(row) = &reveal {
                tx.scroll_center_unless_visible_in_instant(list.clone(), row.clone());
            }
        })
}

/// A form can keep its actions pinned while only the fields scroll.
pub fn popover_card(
    anchor: &str,
    align: Align,
    width: f32,
    p: Palette,
    close: impl Fn(&mut State) + 'static,
) -> El {
    col()
        .key(format!("{anchor}-list"))
        .items_stretch()
        .w(width)
        .min_h(0.)
        .radius(8.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(4., 15., Color::BLACK.alpha(0.25))
        .padding(4.)
        .hit()
        .light_dismiss(close)
        .focus_return(anchor.to_string())
        .anchored_fit(anchor.to_string(), Side::Bottom, align, 4.)
}

/// One choice of a [`Select`].
pub struct Choice {
    key: String,
    label: String,
    swatch: Option<Color>,
    heading: Option<String>,
    selected: bool,
    choose: Rc<dyn Fn(&mut State)>,
}

impl Choice {
    /// `key` is the choice's element key; `choose` runs when it's picked, after the select closes.
    pub fn new(
        key: impl std::fmt::Display,
        label: impl Into<String>,
        selected: bool,
        choose: impl Fn(&mut State) + 'static,
    ) -> Self {
        Self {
            key: key.to_string(),
            label: label.into(),
            swatch: None,
            heading: None,
            selected,
            choose: Rc::new(choose),
        }
    }
    /// A dot of `color` before the label, such as a calendar's color.
    pub fn swatch(mut self, color: Color) -> Self {
        self.swatch = Some(color);
        self
    }
    /// Lists the choice under `heading`; consecutive choices with the same heading share it.
    pub fn under(mut self, heading: impl Into<String>) -> Self {
        self.heading = Some(heading.into());
        self
    }
}

pub struct Select {
    key: String,
    name: String,
    choices: Vec<Choice>,
    trigger: Option<El>,
}

impl Select {
    /// `key` names the trigger. `name` is what it chooses, for assistive technology.
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            choices: vec![],
            trigger: None,
        }
    }
    pub fn choices(mut self, choices: impl IntoIterator<Item = Choice>) -> Self {
        self.choices.extend(choices);
        self
    }
    /// Draws the trigger as `trigger` in place of a full-width row showing the current choice.
    pub fn trigger(mut self, trigger: El) -> Self {
        self.trigger = Some(trigger);
        self
    }

    /// The trigger, in place, to sit in a field's frame. While open, the list floats over the
    /// window below it.
    pub fn view(mut self, s: &State, p: Palette) -> El {
        let open = s.open_select.as_deref() == Some(&self.key);
        let current = self.choices.iter().find(|c| c.selected);
        // A value no choice offers any more, such as a folder that was renamed, shows as a dash.
        let value = current.map_or("—", |c| c.label.as_str());
        let spoken = match current.and_then(|c| c.heading.as_deref()) {
            Some(heading) => format!("{}: {value}, {heading}", self.name),
            None => format!("{}: {value}", self.name),
        };
        let swatch = current.and_then(|c| c.swatch);
        let key = self.key.clone();
        let toggle = key.clone();
        let trigger = self.trigger.take().unwrap_or_else(|| {
            row()
                .w_full()
                .min_h(34.)
                .px(9.)
                .gap(8.)
                .center_y()
                .radius(6.)
                .hover(p.hover)
                .children(swatch.map(|c| dot(c, 8.)))
                .child(label(value, NAV, p.ink).grow(1.).min_w(0.).truncate())
                .child(icon(&DOWN, 15.).color(p.muted))
        });
        let trigger = press(trigger, key.clone(), &spoken, move |s| {
            s.open_select = (!open).then(|| toggle.clone())
        })
        .role("combobox")
        .has_popup(HasPopup::Listbox)
        .controls(format!("{}-list", self.key))
        .expanded(open)
        .help(&self.name)
        // A select opens on Return and the arrows; Return doesn't reach a dialog's default button.
        .press_on_return()
        .on_key(move |s: &mut State, event: &KeyEvent, _: &mut Tx| {
            let arrow = matches!(event.key, Key::Up | Key::Down);
            if arrow && s.busy.is_none() {
                s.open_select = Some(key.clone());
            }
            arrow
        });
        if open {
            float(self.list(p));
        }
        trigger
    }

    fn list(self, p: Palette) -> El {
        let chosen = self
            .choices
            .iter()
            .find(|c| c.selected)
            .map(|c| c.key.clone());
        let mut rows = col().w_full().gap(2.);
        let mut heading = None;
        for choice in self.choices {
            if choice.heading.is_some() && choice.heading != heading {
                heading.clone_from(&choice.heading);
                rows = rows.child(
                    label(
                        choice.heading.as_deref().unwrap_or_default(),
                        CAPTION,
                        p.faint,
                    )
                    .truncate()
                    .px(10.)
                    .pt(8.)
                    .pb(2.),
                );
            }
            let choose = choice.choose;
            // Options under different headings may share a label, so the heading is spoken too.
            let spoken = match &choice.heading {
                Some(heading) => format!("{}, {heading}", choice.label),
                None => choice.label.clone(),
            };
            // The selection fill pairs with its own text colour, as in the sidebar.
            let ink = if choice.selected {
                p.sidebar_selected_text
            } else {
                p.ink
            };
            rows = rows.child(
                press(
                    row()
                        .w_full()
                        .min_h(30.)
                        .px(10.)
                        .gap(8.)
                        .center_y()
                        .radius(5.)
                        .fill(if choice.selected {
                            p.selection()
                        } else {
                            Color::TRANSPARENT
                        })
                        .focus_fill(p.hover)
                        .hover(p.hover)
                        .children(choice.swatch.map(|c| dot(c, 7.)))
                        .child(label(&choice.label, NAV, ink).grow(1.).min_w(0.).wrap())
                        .children(choice.selected.then(|| icon(&CHECK, 14.).color(ink))),
                    choice.key,
                    &spoken,
                    move |s| {
                        s.open_select = None;
                        choose(s);
                    },
                )
                .role("option")
                .checked(choice.selected)
                .focus_selected(choice.selected),
            );
        }
        popover(&self.key, Align::Start, 280., rows, p, chosen, |s| {
            s.open_select = None
        })
        .role("listbox")
        .label(&self.name)
        .focus_group()
    }
}
