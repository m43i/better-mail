//! Asks when a conversation filed in Reply later or Set aside returns to the inbox.
use super::components::*;
use crate::ui::select::LightDismiss;
use crate::{
    calendar::picker::{DatePicker, PickerAction},
    comeback::{self, Anchor, CustomTime, ReturnMenu, Target},
    i18n::Label as L,
    state::{Screen, State},
};
use mail_engine::threads::Pile;
use rune::{Align, Color, Cursor, El, Icon, Side, TextEdit, col, el, icon, row};

const POINT: &str = "return-menu-point";

/// A line of the menu: a time with the moment it stands for, or another way to file.
struct Line {
    key: String,
    name: String,
    detail: String,
    glyph: &'static Icon,
    /// The key that chooses it.
    hint: String,
}

fn line(p: Palette, l: Line, action: impl Fn(&mut State) + 'static) -> El {
    let spoken = if l.detail.is_empty() {
        l.name.clone()
    } else {
        format!("{}, {}", l.name, l.detail)
    };
    row()
        .key(l.key)
        .w_full()
        .min_h(32.)
        .px(8.)
        .gap(9.)
        .center_y()
        .radius(5.)
        .focus_highlight(p.hover)
        .cursor(Cursor::Pointer)
        .label(spoken)
        .role("menuitem")
        .focusable(true)
        .child(icon(l.glyph, 15.).color(p.muted))
        .child(label(l.name, NAV, p.ink).grow(1.).min_w(0.).truncate())
        .child(label(l.detail, META, p.muted))
        .child(key_cap(p, &l.hint))
        .on_press(move |s: &mut State| {
            if s.busy.is_none() {
                action(s);
            }
        })
}

/// A key as a small cap beside what it does.
pub(super) fn key_cap(p: Palette, key: &str) -> El {
    if key.is_empty() {
        return el().w(18.);
    }
    row()
        .min_w(18.)
        .h(18.)
        .px(4.)
        .center()
        .radius(4.)
        .border(1., p.line)
        .child(label(key, FIGURE, p.faint))
        .a11y_hidden()
}

fn times(s: &State, p: Palette, menu: &ReturnMenu) -> El {
    let pile = menu.pile;
    let mut list = col().items_stretch();
    let choices = comeback::choices();
    let count = choices.len();
    for (n, (name, at)) in choices.into_iter().enumerate() {
        list = list.child(line(
            p,
            Line {
                key: format!("return-{n}"),
                name: name.get().into(),
                detail: comeback::time_of(name, at),
                glyph: &CLOCK,
                hint: (n + 1).to_string(),
            },
            move |s| s.file_until(pile, Some(at)),
        ));
    }
    list = list
        .child(line(
            p,
            Line {
                key: "return-custom".into(),
                name: L::PickReturn.get().into(),
                detail: String::new(),
                glyph: &CALENDAR,
                hint: (count + 1).to_string(),
            },
            State::choose_return_time,
        ))
        .child(el().w_full().h(1.).my(3.).fill(p.line).a11y_hidden())
        .child(line(
            p,
            Line {
                key: "return-none".into(),
                name: L::NoDate.get().into(),
                detail: String::new(),
                glyph: super::threads::pile_glyph(pile),
                hint: if s.triage.is_some() {
                    comeback::pile_key(pile).into()
                } else {
                    String::new()
                },
            },
            move |s| s.file_until(pile, None),
        ));
    let filed = matches!(&menu.target, Target::Message(key)
        if s.thread_for(key).is_some_and(|t| s.shown_pile(t) == pile));
    list.children(filed.then(|| {
        line(
            p,
            Line {
                key: "return-now".into(),
                name: L::ToInbox.get().into(),
                detail: String::new(),
                glyph: &INBOX,
                hint: String::new(),
            },
            |s| s.file_until(Pile::Inbox, None),
        )
    }))
}

/// A date and time of the user's own.
fn custom_time(p: Palette, custom: &CustomTime) -> El {
    let ready = custom.moment().is_some();
    let date = row()
        .w_full()
        .center_y()
        .gap(3.)
        .child(
            form_input(&custom.date, p, "return-date", "YYYY-MM-DD")
                .w(0.)
                .grow(1.)
                .label(L::Returns.get())
                .on_edit(|s: &mut State| &mut s.return_time.date)
                .on_submit(|s: &mut State, _| s.file_until_custom_time()),
        )
        .child(icon_button(
            p,
            "return-pick-date",
            L::Returns,
            &CALENDAR,
            |s| {
                let today = chrono::Local::now().date_naive();
                s.return_time.picker = Some(DatePicker::new(
                    s.return_time.date.text.trim().parse().ok(),
                    today,
                    Some(today),
                    None,
                ));
            },
        ));
    col()
        .w_full()
        .padding(8.)
        .gap(12.)
        .child(
            row()
                .gap(8.)
                .child(form_row(p, L::Returns.get(), date).w(0.).grow(1.))
                .child(
                    form_row(
                        p,
                        L::DueTime.get(),
                        form_input(&custom.time, p, "return-time", "HH:MM")
                            .on_edit(|s: &mut State| &mut s.return_time.time)
                            .on_submit(|s: &mut State, _| s.file_until_custom_time()),
                    )
                    .w(76.),
                ),
        )
        .children((!ready).then(|| label(L::InvalidReturn.get(), META, p.muted).wrap()))
        .child(
            row().w_full().justify_end().child(
                button(
                    p,
                    "return-set",
                    L::Done,
                    true,
                    State::file_until_custom_time,
                )
                .disabled(!ready)
                .opacity(if ready { 1. } else { 0.45 })
                .default_button(),
            ),
        )
}

pub(super) fn overlay(s: &State, p: Palette, bounds: [f32; 2], root: El) -> El {
    let Some(menu) = s.return_menu.as_ref().filter(|_| s.screen == Screen::Mail) else {
        return root;
    };
    let heading = if menu.pile == Pile::ReplyLater {
        L::ReplyLaterUntil
    } else {
        L::SetAsideUntil
    };
    let (anchor, return_to, gap) = match &menu.anchor {
        Anchor::Control(key) => (*key, (*key).to_owned(), 4.),
        Anchor::Point(_, return_to) => (POINT, return_to.clone(), 0.),
    };
    let content = if menu.custom {
        custom_time(p, &s.return_time)
    } else {
        times(s, p, menu)
    };
    let card = col()
        .key("return-menu")
        .role(if menu.custom { "dialog" } else { "menu" })
        .label(heading.get())
        .focus_group()
        .items_stretch()
        .w(288_f32.min(bounds[0]))
        .radius(8.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(4., 15., Color::BLACK.alpha(0.25))
        .padding(4.)
        .hit()
        .child(label(heading.get(), CAPTION, p.muted).px(8.).pt(6.).pb(4.))
        .child(content)
        .light_dismiss(|s: &mut State| s.return_menu = None)
        .focus_return(return_to)
        .anchored_fit(anchor, Side::Bottom, Align::Start, gap);
    let root = if let Anchor::Point(point, _) = &menu.anchor {
        root.child(el().key(POINT).absolute(point.x, point.y).size(0., 0.))
    } else {
        root
    };
    let root = root.child(card);
    let picker = s.return_time.picker.as_ref().filter(|_| menu.custom);
    root.children(picker.map(|picker| {
        picker.view(
            &s.calendar,
            p,
            L::Returns,
            "return-pick-date",
            |s, action| {
                let form = &mut s.return_time;
                match action {
                    PickerAction::Page(month) => {
                        if let Some(picker) = &mut form.picker {
                            picker.show_month(month);
                        }
                    }
                    PickerAction::Pick(date) => {
                        form.date = TextEdit::new(date.to_string());
                        form.picker = None;
                    }
                    PickerAction::Dismiss => form.picker = None,
                }
            },
        )
    }))
}
