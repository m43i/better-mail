use crate::{i18n::Label, state::State};
use rune::{Color, Cursor, El, Icon, TextStyle, col, icon, oklch, row, text};

pub const BODY: TextStyle = TextStyle::new(15., 400.);
pub const META: TextStyle = TextStyle::new(12., 500.);
pub const STRONG: TextStyle = TextStyle::new(15., 650.);
pub const TITLE: TextStyle = TextStyle::new(28., 700.);
/// Navigation rows and list text: one step below body so dense columns stay calm.
pub const NAV: TextStyle = TextStyle::new(14., 450.);
pub const NAV_ON: TextStyle = TextStyle::new(14., 600.);
/// Pane headings ("All inboxes", folder names).
pub const HEADING: TextStyle = TextStyle::new(17., 650.);
/// Small uppercase-free section labels ("Accounts").
pub const CAPTION: TextStyle = TextStyle::new(11.5, 600.).tracking(0.2);
/// Dates and counts: tabular figures keep right-aligned columns from jittering.
pub const FIGURE: TextStyle = TextStyle::new(12., 500.).features("'tnum' 1");
/// Shared rhythm: every pane header has this height so their bottom hairlines line up.
pub const HEADER_H: f32 = 56.;
#[derive(Clone, Copy)]
pub struct Palette {
    /// The window header behind the context tabs and universal search.
    pub header: Color,
    pub on_accent: Color,
    pub sidebar_text: Color,
    pub sidebar_muted: Color,
    pub sidebar_hover: Color,
    pub sidebar_rule: Color,
    pub sidebar_selected_text: Color,
    pub message_surface: Color,
    pub own_message: Color,
    pub unread: Color,
    pub warning: Color,
    pub danger: Color,
    pub side: Color,
    pub bg: Color,
    pub card: Color,
    pub line: Color,
    /// Hairline between panes and under headers; quieter than `line` (control borders).
    pub rule: Color,
    pub ink: Color,
    pub muted: Color,
    /// Tertiary text: account addresses, section captions.
    pub faint: Color,
    pub accent: Color,
    pub selected: Color,
    pub hover: Color,
}
impl Palette {
    pub fn from_colors(c: &crate::themes::Colors) -> Self {
        use crate::themes::Role::*;
        Self {
            bg: c[Background],
            ink: c[Text],
            muted: c[TextMuted],
            faint: c[BubbleMeta],
            accent: c[Accent],
            on_accent: c[OnAccent],
            card: c[Surface],
            message_surface: c[Bubble],
            own_message: c[OwnBubble],
            unread: c[SidebarUnread],
            warning: c[Warning],
            danger: c[Danger],
            side: c[Sidebar],
            header: c[Header],
            hover: c[Hover],
            selected: c[SidebarSelected],
            line: c[Divider],
            rule: c[Divider],
            sidebar_text: c[SidebarText],
            sidebar_muted: c[SidebarTextMuted],
            sidebar_hover: c[SidebarHover],
            sidebar_rule: c[SidebarDivider],
            sidebar_selected_text: c[SidebarSelectedText],
        }
    }

    /// The selection fill as it shows on the sidebar, made opaque, so it pairs with
    /// `sidebar_selected_text` on any surface, such as a popover's card.
    pub fn selection(self) -> Color {
        crate::themes::seen_over(self.selected, self.side)
    }

    pub fn sidebar(self) -> Self {
        Self {
            ink: self.sidebar_text,
            muted: self.sidebar_muted,
            faint: self.sidebar_muted,
            rule: self.sidebar_rule,
            hover: self.sidebar_hover,
            ..self
        }
    }
}
/// A stable, quiet hue per account so the unified timeline can say where mail landed without
/// repeating the full address on every row.
pub fn account_tint(id: mail_core::Uuid) -> Color {
    let hue = (id.as_u128().wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 64) as u64 % 360;
    oklch(0.68, 0.09, hue as f32)
}
/// Up to two initials: the first and last word of a name, or of an address's local part
/// split at dots, dashes and underscores when there is no name.
pub fn initials(name: &str) -> String {
    let local = name.split('@').next().unwrap_or(name);
    let mut words = local
        .split(|c: char| c.is_whitespace() || (name.contains('@') && ".-_+".contains(c)))
        .filter(|w| w.chars().next().is_some_and(char::is_alphanumeric));
    let head = words.next().and_then(|v| v.chars().next()).into_iter();
    let tail = words.next_back().and_then(|v| v.chars().next());
    head.chain(tail).flat_map(char::to_uppercase).collect()
}
/// A round initials mark in the accent, for contacts and search results.
pub fn avatar(name: &str, p: Palette, size: f32) -> El {
    row()
        .size(size, size)
        .center()
        .radius(size / 2.)
        .fill(p.selected)
        .child(label(
            initials(name),
            if size > 32. { HEADING } else { META },
            p.accent,
        ))
}
/// A stable hue for a person, from their address, so the same guest keeps one color.
pub fn person_hue(address: &str) -> Color {
    let hash = address
        .to_lowercase()
        .bytes()
        .fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
    // Spread the hash so addresses that share a domain still land far apart.
    let hue = (u64::from(hash).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) % 360;
    oklch(0.68, 0.11, hue as f32)
}
/// A round initials mark tinted in the person's hue. `ring` is the surface beneath, drawn as a
/// thin outline so overlapping marks stay apart.
pub fn person_avatar(p: Palette, name: &str, address: &str, size: f32, ring: Color) -> El {
    let hue = person_hue(address);
    let shown = if name.trim().is_empty() {
        address
    } else {
        name
    };
    let dark = crate::ui::tags::dark(p);
    row()
        .size(size, size)
        .center()
        .radius(size / 2.)
        .fill(p.bg.mix(hue, if dark { 0.14 } else { 0.28 }))
        .border(if size < 24. { 1.5 } else { 0. }, ring)
        .child(label(
            initials(shown),
            TextStyle::new((size * 0.4).max(8.), 650.),
            crate::ui::tags::tinted_ink(hue, p),
        ))
        .a11y_hidden()
}
/// Overlapping initials marks for up to `limit` people, then "+N" for the rest. Each entry
/// is a name (possibly empty) and an address.
pub fn avatar_stack(
    p: Palette,
    people: &[(&str, &str)],
    limit: usize,
    size: f32,
    ring: Color,
    ink: Color,
) -> El {
    let shown = people.len().min(limit);
    let step = size * 0.68;
    let width = if shown == 0 {
        0.
    } else {
        size + step * (shown - 1) as f32
    };
    let mut stack = rune::el().w(width).h(size);
    for (i, (name, address)) in people.iter().take(shown).enumerate() {
        stack =
            stack.child(person_avatar(p, name, address, size, ring).absolute(i as f32 * step, 0.));
    }
    let rest = people.len() - shown;
    row()
        .gap(4.)
        .center_y()
        .child(stack)
        .children((rest > 0).then(|| label(format!("+{rest}"), FIGURE, ink)))
}
/// A soft pill naming a state, such as a guest's reply, in `color`.
pub fn status_chip(p: Palette, text: &str, color: Color) -> El {
    let dark = crate::ui::tags::dark(p);
    row()
        .h(24.)
        .px(10.)
        .center()
        .radius(12.)
        .fill(p.bg.mix(color, if dark { 0.1 } else { 0.16 }))
        .child(label(text, META, crate::ui::tags::tinted_ink(color, p)))
}
/// A bordered group inside a dialog, such as a meeting link or a guest list, under its title
/// with an optional control at the title's end.
pub fn section_card(p: Palette, key: &str, title: &str, trailing: Option<El>) -> El {
    col()
        .key(key)
        .w_full()
        .padding(16.)
        .pt(12.)
        .gap(12.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .child(
            row()
                .w_full()
                .min_h(32.)
                .gap(8.)
                .center_y()
                .child(label(title, NAV_ON, p.ink).grow(1.).min_w(0.).truncate())
                .children(trailing),
        )
}
/// A bordered square control holding a glyph, for compact toolbars and copy buttons.
pub fn outlined_glyph_button(
    p: Palette,
    key: &str,
    name: Label,
    glyph: &'static Icon,
    size: f32,
    action: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .size(size, size)
            .radius(size * 0.25)
            .center()
            .fill(p.card)
            .border(1., p.line)
            .hover(p.hover)
            .press(p.line)
            .child(icon(glyph, (size * 0.5).round()).color(p.ink)),
        key,
        name.get(),
        action,
    )
    .help(name.get())
}
pub fn dot(c: Color, size: f32) -> El {
    rune::el().size(size, size).radius(size / 2.).fill(c)
}
macro_rules! glyph {
    ($name:ident,$path:literal)=>{pub static $name:rune::Icon=rune::Icon{name:stringify!($name),view:24.,body:concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" d=""#,$path,r#""/>"#)};};
}
pub(crate) use glyph;
glyph!(
    CALENDAR,
    "M3 5h18v16H3z M3 10h18 M7 3v4 M17 3v4 M7 14h2 M12 14h2"
);
glyph!(
    PEOPLE,
    "M15 7a3 3 0 1 1-6 0 3 3 0 0 1 6 0 M5 20v-2a7 7 0 0 1 14 0v2z"
);
glyph!(
    REMINDERS,
    "M10 5h11 M10 12h11 M10 19h11 M3 5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0 M3 12a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0 M3 19a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0"
);
glyph!(CLOCK, "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18 M12 7v5l3 2");
glyph!(BOOKMARK, "M6 4h12v17l-6-4-6 4z");
glyph!(THREAD, "M4 5h16v9H9l-5 4z M9 18h6l4 3v-4");
glyph!(DOWN, "M6 9l6 6 6-6");
glyph!(MAIL, "M3 5.5h18v13H3z M3 6l9 7 9-7");
glyph!(INBOX, "M3 14l3-9h12l3 9v5H3z M3 14h5l2 3h4l2-3h5");
glyph!(FOLDER, "M3 7h7l2 2h9v10H3z M3 7V5h7l2 2h8v2");
glyph!(PEN, "M5 19l4-1 11-11-3-3L6 15z M13 19h8");
glyph!(PLUS, "M12 5v14 M5 12h14");
glyph!(ARROW, "M9 6l6 6-6 6");
glyph!(REFRESH, "M20 5v5h-5 M20 10a8 8 0 1 0 0 5");
glyph!(
    TRASH,
    "M4 6h16 M9 6V3h6v3 M6 6l1 15h10l1-15 M10 10v7 M14 10v7"
);
glyph!(
    STAR,
    "M12 3l2.8 5.8 6.4 1-4.6 4.5 1.1 6.4-5.7-3-5.7 3 1.1-6.4L2.8 9.8l6.4-1z"
);
glyph!(MINIMIZE, "M5 18h14");
glyph!(MAXIMIZE, "M4 10V4h6 M14 20h6v-6 M4 4l6 6 M20 20l-6-6");
glyph!(RESTORE, "M4 10h6V4 M20 14h-6v6 M4 4l6 6 M20 20l-6-6");
glyph!(CLOSE, "M6 6l12 12 M18 6L6 18");
glyph!(SEARCH, "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14 M20 20l-4-4");
glyph!(CLIP, "M8 16l8-8a2 2 0 0 0-3-3l-9 9a5 5 0 0 0 7 7l9-9");
pub fn label(value: impl Into<String>, style: TextStyle, c: Color) -> El {
    text(value).font(style).color(c)
}
pub fn brand_icon(size: f32) -> El {
    static MARK: std::sync::LazyLock<rune::Pixels> = std::sync::LazyLock::new(|| {
        let rgba = image::load_from_memory(include_bytes!("../../assets/tray.png"))
            .expect("bundled application icon")
            .into_rgba8();
        let pixels = rune::Pixels::new();
        pixels.set(rgba.width(), rgba.height(), rgba.into_raw());
        pixels
    });
    rune::el()
        .size(size, size)
        .pixels_fit(&MARK, rune::SurfaceFit::Fit)
}

pub fn brand(p: Palette) -> El {
    row().gap(9.).center_y().child(brand_icon(26.)).child(label(
        "Better Mail",
        TextStyle::new(15., 650.),
        p.ink,
    ))
}
pub fn press(
    element: El,
    key: impl Into<String>,
    name: &str,
    f: impl Fn(&mut State) + 'static,
) -> El {
    element
        .key(key.into())
        .label(name)
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| {
            if s.busy.is_none() {
                f(s);
            }
        })
}
pub fn button(
    p: Palette,
    key: &str,
    name: Label,
    primary: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    button_surface(p, key, name, primary).on_press(move |s: &mut State| {
        if s.busy.is_none() {
            action(s);
        }
    })
}

pub(super) fn button_surface(p: Palette, key: &str, name: Label, primary: bool) -> El {
    let title = name.get();
    let bg = if primary { p.accent } else { p.card };
    row()
        .h(32.)
        .px(12.)
        .center()
        .radius(7.)
        .fill(bg)
        .border(1., if primary { bg } else { p.line })
        .hover(if primary {
            bg.mix(Color::WHITE, 0.1)
        } else {
            p.hover
        })
        .press(Color::BLACK.alpha(0.08))
        .child(label(
            title,
            TextStyle::new(14., 600.),
            if primary { p.on_accent } else { p.ink },
        ))
        .key(key)
        .label(title)
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
}
/// Square glyph control at a chosen size; the name becomes its accessible label and tooltip.
pub fn glyph_button(
    p: Palette,
    key: &str,
    name: Label,
    glyph: &'static Icon,
    size: f32,
    action: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .size(size, size)
            .radius(size * 0.22)
            .center()
            .hover(p.hover)
            .press(p.line)
            .child(icon(glyph, (size * 0.53).round()).color(p.muted)),
        key,
        name.get(),
        action,
    )
    .help(name.get())
}
pub fn icon_button(
    p: Palette,
    key: &str,
    name: Label,
    glyph: &'static Icon,
    action: impl Fn(&mut State) + 'static,
) -> El {
    glyph_button(p, key, name, glyph, 32., action)
}
/// The one filled control in a pane: accent square with a white glyph.
pub fn primary_icon_button(
    p: Palette,
    key: &str,
    name: Label,
    glyph: &'static Icon,
    action: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .size(32., 32.)
            .radius(8.)
            .center()
            .fill(p.accent)
            .hover(p.accent.mix(Color::WHITE, 0.1))
            .press(Color::BLACK.alpha(0.1))
            .child(icon(glyph, 17.).color(p.on_accent)),
        key,
        name.get(),
        action,
    )
    .help(name.get())
}
pub fn notice(s: &State, p: Palette) -> El {
    let value = s.busy.map(|l| l.get()).unwrap_or(&s.notice);
    if value.is_empty() {
        return col();
    }
    row()
        .key("notice")
        .px(12.)
        .py(8.)
        .gap(9.)
        .center_y()
        .radius(7.)
        .fill(p.selected)
        .child(dot(
            if s.busy.is_some() {
                p.accent
            } else {
                p.warning
            },
            6.,
        ))
        .child(label(value, NAV, p.ink).wrap().shrink())
}
/// The app's on/off switch: accent track with a light knob when on, quiet track otherwise.
pub fn switch_track(p: Palette, on: bool) -> El {
    let knob = rune::el()
        .size(14., 14.)
        .radius(7.)
        .fill(if on { p.on_accent } else { p.muted });
    let track = row()
        .w(34.)
        .h(20.)
        .px(3.)
        .radius(10.)
        .center_y()
        .fill(if on { p.accent } else { p.line })
        .child(knob);
    if on { track.justify_end() } else { track }
}
pub fn scroll(e: El) -> El {
    e.scroll(rune::ScrollSpec {
        stick_bottom: false,
    })
    .shrink()
    .min_h(0.)
}
/// Rune paints input text at the padded content origin. Size that line explicitly so a
/// taller sibling, a placeholder, or keyboard focus cannot change its vertical position.
pub(crate) fn edit_line(edit: &rune::TextEdit, font: TextStyle, height: f32, stroke: f32) -> El {
    let inset = (height - font.line_px()) / 2. - stroke;
    rune::text_input(edit, font)
        .single_line()
        .h(height)
        .min_h(height)
        .max_h(height)
        .self_center()
        .py(inset)
}

/// The entire framed surface accepts clicks, including the space above and below the text.
pub fn form_input(edit: &rune::TextEdit, p: Palette, key: &str, hint: &str) -> El {
    styled_form_input(edit, p, key, hint, BODY.lh(20.), 38.)
}

pub(crate) fn styled_form_input(
    edit: &rune::TextEdit,
    p: Palette,
    key: &str,
    hint: &str,
    font: TextStyle,
    height: f32,
) -> El {
    edit_line(edit, font, height, 1.)
        .key(key)
        .label(hint)
        .placeholder(hint, p.muted)
        .w_full()
        .min_w(0.)
        .px(12.)
        .radius(7.)
        .clip_rounded(7.)
        .fill(p.bg)
        .border(1., p.line)
        .color(p.ink)
        .caret(p.ink, p.selected)
        .focus_ring(2., 1., p.accent)
}

pub fn form_row(p: Palette, name: &str, control: El) -> El {
    col()
        .w_full()
        .min_w(0.)
        .gap(6.)
        .child(label(name, META, p.muted))
        .child(control.label(name))
}

macro_rules! field {
    ($s:expr,$p:expr,$key:literal,$hint:expr,composer.$field:ident) => {
        field!(@control $s,$p,$key,$hint,composer.$field).on_input_change(|s:&mut crate::state::State,_|s.dirty=true)
    };
    ($s:expr,$p:expr,$key:literal,$hint:expr,$($path:ident).+) => {field!(@control $s,$p,$key,$hint,$($path).+)};
    (@control $s:expr,$p:expr,$key:literal,$hint:expr,$($path:ident).+) => {{
        let p=$p;
        let edit=&$s.$($path).+;
        let control=$crate::ui::components::form_input(edit,p,$key,$hint);
        if $s.busy.is_some(){control.disabled(true)}else{control.on_edit(|s:&mut crate::state::State|&mut s.$($path).+)}
    }};
}
pub(super) use field;

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn initials_should_come_from_the_first_and_last_name() {
        assert_eq!(initials("Mira Novak"), "MN");
        assert_eq!(initials("Ana María de la Cruz"), "AC");
        assert_eq!(initials("lee"), "L");
    }

    #[test]
    fn initials_should_fall_back_to_the_parts_of_an_address() {
        assert_eq!(initials("sam@example.org"), "S");
        assert_eq!(initials("jack.brown@example.org"), "JB");
        assert_eq!(initials("design-team@example.org"), "DT");
    }
}
