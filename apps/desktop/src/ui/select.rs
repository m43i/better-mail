//! A select: a trigger that shows the current choice, and a list of choices that opens over the
//! window below it, so nothing around the trigger moves. One select is open at a time
//! ([`State::open_select`]); Escape or a press outside closes it.
use super::components::*;
use crate::state::State;
use rune::{Align, Color, El, Key, KeyEvent, Side, Tx, col, icon, row};
use std::{cell::RefCell, rc::Rc};

glyph!(CHECK, "m5 12 5 5 9-10");

thread_local! {
    static FLOATING: RefCell<Vec<El>> = const { RefCell::new(Vec::new()) };
}

/// Floats `overlay` over the window. The view attaches it at its root once it's built, outside
/// every container that would clip it.
pub fn float(overlay: El) {
    FLOATING.with_borrow_mut(|f| f.push(overlay));
}

/// The overlays floated while building this view, to attach at its root.
pub(super) fn floating() -> Vec<El> {
    FLOATING.with_borrow_mut(std::mem::take)
}

/// A card floating below the element keyed `anchor`, keyed `{anchor}-list`, holding `content`.
/// Escape or a press outside runs `close`, and focus returns to the anchor. Float it with
/// [`float`].
pub fn popover(
    anchor: &str,
    width: f32,
    content: El,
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
        .child(content.w_full().min_h(0.).shrink())
        .modal(true, close)
        .focus_return(anchor.to_string())
        .anchored_fit(anchor.to_string(), Side::Bottom, Align::Start, 4.)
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
        let value = current.map_or("", |c| c.label.as_str());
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
        let trigger = press(
            trigger,
            key.clone(),
            &format!("{}: {value}", self.name),
            move |s| s.open_select = (!open).then(|| toggle.clone()),
        )
        .role("combobox")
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
                            p.selected
                        } else {
                            Color::TRANSPARENT
                        })
                        .focus_highlight(p.hover)
                        .hover(p.hover)
                        .children(choice.swatch.map(|c| dot(c, 7.)))
                        .child(label(&choice.label, NAV, p.ink).grow(1.).min_w(0.).wrap())
                        .children(choice.selected.then(|| icon(&CHECK, 14.).color(p.accent))),
                    choice.key,
                    &choice.label,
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
        let list = col()
            .role("listbox")
            .label(&self.name)
            .focus_group()
            .items_stretch()
            .child(scroll(rows).max_h(320.).shrink().min_h(0.));
        popover(&self.key, 280., list, p, |s| s.open_select = None)
    }
}
