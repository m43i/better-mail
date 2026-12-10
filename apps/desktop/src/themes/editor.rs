// Adapted from Better Matrix. Copyright (c) 2026 Malte Eiting and the Better Matrix contributors.
// SPDX-License-Identifier: MIT. See LICENSE in this directory.
use super::palette::{mix, readable};
use super::{Colors, Role, ThemeId, default_colors, format_color, parse_color, read_tokens};
use rune::Color;
/// The colours the rest of a theme is made from ([`Colors::from_main`]).
const MAIN: [Role; 4] = [Role::Background, Role::Text, Role::Accent, Role::Sidebar];

/// The mode whose colours the editor shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditMode {
    #[default]
    Light,
    Dark,
}

impl EditMode {
    pub fn dark(self) -> bool {
        self == Self::Dark
    }
}

/// A text field in the theme editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeField {
    Name,
    Css,
    Color(Role),
}

/// Making a theme, or changing one the user made: its name, what it starts from, and a field
/// per colour in each mode, until Save keeps them.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeEditor {
    pub base_open: bool,
    pub confirm_delete: bool,
    /// The theme being changed; None for a new one.
    pub editing: Option<u64>,
    pub name: rune::TextEdit,
    /// The theme the colours were last filled from.
    pub base: ThemeId,
    pub mode: EditMode,
    pub light: Vec<rune::TextEdit>,
    pub dark: Vec<rune::TextEdit>,
    /// Every role shows, not only [`Role::BASIC`].
    pub advanced: bool,
    /// The CSS section is open.
    pub css_open: bool,
    pub css: rune::TextEdit,
    /// How the last CSS applied went: how many colours it set, or that it had none.
    pub css_applied: Option<usize>,
    /// The colours the user set themselves (typed, or from CSS), in each mode: a change to a
    /// main colour leaves them, and makes the rest again from the main colours.
    pub hand_set: Vec<(EditMode, Role)>,
}

impl ThemeEditor {
    /// A new theme starting from `base`'s colours, named `name`.
    pub fn new(name: &str, base: ThemeId, light: &Colors, dark: &Colors) -> Self {
        let mut editor = Self {
            editing: None,
            base_open: false,
            confirm_delete: false,
            name: rune::TextEdit::new(name),
            base,
            mode: EditMode::Light,
            light: Vec::new(),
            dark: Vec::new(),
            advanced: false,
            css_open: false,
            css: rune::TextEdit::default(),
            css_applied: None,
            hand_set: Vec::new(),
        };
        editor.fill(base, light, dark);
        editor
    }

    /// Every colour field from `light` and `dark`, now based on `base`.
    pub fn fill(&mut self, base: ThemeId, light: &Colors, dark: &Colors) {
        self.base = base;
        self.hand_set.clear();
        let fields = |c: &Colors| {
            Role::ALL
                .map(|role| rune::TextEdit::new(format_color(c[role])))
                .to_vec()
        };
        self.light = fields(light);
        self.dark = fields(dark);
    }

    pub fn fields(&self, mode: EditMode) -> &[rune::TextEdit] {
        if mode.dark() { &self.dark } else { &self.light }
    }

    pub fn field(&self, mode: EditMode, role: Role) -> Option<&rune::TextEdit> {
        self.fields(mode).get(role.index())
    }

    pub fn field_mut(&mut self, field: ThemeField) -> Option<&mut rune::TextEdit> {
        match field {
            ThemeField::Name => Some(&mut self.name),
            ThemeField::Css => Some(&mut self.css),
            ThemeField::Color(role) => {
                let fields = if self.mode.dark() {
                    &mut self.dark
                } else {
                    &mut self.light
                };
                fields.get_mut(role.index())
            }
        }
    }

    /// The colour a field holds, if it is one.
    pub fn color(&self, mode: EditMode, role: Role) -> Option<Color> {
        self.field(mode, role)
            .and_then(|field| parse_color(&field.text))
    }

    /// The colours of a mode, if every field holds one.
    pub fn colors(&self, mode: EditMode) -> Option<Colors> {
        let mut colors = default_colors(mode.dark());
        for role in Role::ALL {
            colors[role] = self.color(mode, role)?;
        }
        Some(colors)
    }

    /// The user typed into `role`'s field in the mode showing. A main colour (background, text,
    /// accent, sidebar) that reads makes every colour the user hasn't set again from the main
    /// ones, so a theme made from the five fields alone stays readable.
    pub fn typed(&mut self, role: Role) {
        let mode = self.mode;
        self.set_by_hand(mode, role);
        if MAIN.contains(&role) {
            self.remake(mode);
        } else if let Some(mut colors) = self.colors(mode) {
            // A sidebar colour under Advanced (its text, the selection) moves the text on it.
            self.settle(mode, &mut colors);
            let fields = if mode.dark() {
                &mut self.dark
            } else {
                &mut self.light
            };
            for role in [Role::SidebarTextMuted, Role::SidebarSelectedText] {
                if let Some(field) = fields.get_mut(role.index())
                    && parse_color(&field.text) != Some(colors[role])
                {
                    field.replace_text(format_color(colors[role]));
                }
            }
        }
    }

    /// Every colour of `mode` the user hasn't set, made again from its main colours when they
    /// all read.
    fn remake(&mut self, mode: EditMode) {
        let [Some(background), Some(text), Some(accent), Some(sidebar)] =
            MAIN.map(|main| self.color(mode, main))
        else {
            return;
        };
        let mut base = default_colors(mode.dark());
        for role in Role::ALL {
            if let Some(color) = self.color(mode, role) {
                base[role] = color;
            }
        }
        // The colours set by hand go back over what the main ones made, and what follows them
        // (dividers on the sidebar, a message's time) follows them, not what they replaced.
        let own: Vec<(String, Color)> = Role::ALL
            .into_iter()
            .filter(|role| self.hand_set.contains(&(mode, *role)))
            .filter_map(|role| Some((role.token().to_owned(), self.color(mode, role)?)))
            .collect();
        let made = Colors::from_main(&base, background, text, accent, sidebar);
        let (mut made, _) = made.with_tokens(&own, made.dark());
        self.settle(mode, &mut made);
        let fields = if mode.dark() {
            &mut self.dark
        } else {
            &mut self.light
        };
        for role in Role::ALL {
            if self.hand_set.contains(&(mode, role)) || MAIN.contains(&role) {
                continue;
            }
            if let Some(field) = fields.get_mut(role.index()) {
                field.replace_text(format_color(made[role]));
            }
        }
    }

    /// The sidebar's own text made again on its final colours, unless set by hand: room names
    /// on the sidebar, the selected room's name on its fill. A sidebar or selection set apart
    /// from the page (typed, or from CSS) then can't swallow them.
    fn settle(&self, mode: EditMode, c: &mut Colors) {
        if !self.hand_set.contains(&(mode, Role::SidebarTextMuted)) {
            c[Role::SidebarTextMuted] = mix(c[Role::Sidebar], c[Role::SidebarText], 0.6);
        }
        if !self.hand_set.contains(&(mode, Role::SidebarSelectedText)) {
            // A translucent selection is seen over the sidebar, blended as Rune paints it: in
            // gamma-encoded sRGB.
            let (fill, under) = (c[Role::SidebarSelected], c[Role::Sidebar]);
            let blend = |top: f32, bottom: f32| {
                use rune::color::{srgb_decode, srgb_encode};
                srgb_decode(srgb_encode(bottom) + (srgb_encode(top) - srgb_encode(bottom)) * fill.a)
            };
            let seen = Color {
                r: blend(fill.r, under.r),
                g: blend(fill.g, under.g),
                b: blend(fill.b, under.b),
                a: 1.0,
            };
            c[Role::SidebarSelectedText] = readable(seen, c[Role::SidebarText]);
        }
    }

    fn set_by_hand(&mut self, mode: EditMode, role: Role) {
        if !self.hand_set.contains(&(mode, role)) {
            self.hand_set.push((mode, role));
        }
    }

    /// The first mode with a field that holds no colour, which keeps Save from saving.
    pub fn unreadable(&self) -> Option<EditMode> {
        [EditMode::Light, EditMode::Dark]
            .into_iter()
            .find(|mode| self.colors(*mode).is_none())
    }

    /// Whether Save can keep what the fields hold: a name, and a colour in every field.
    pub fn valid(&self) -> bool {
        !self.name.text.trim().is_empty()
            && self.colors(EditMode::Light).is_some()
            && self.colors(EditMode::Dark).is_some()
    }

    /// The CSS field's colours into the colour fields: `:root` into light, `.dark` into dark,
    /// tokens outside a block into the mode showing. Fields that don't hold a colour start from
    /// the base's; colours set by hand that the CSS doesn't name stay; a main colour named
    /// makes the rest as typing it would. Returns how many tokens were used.
    pub fn apply_css(&mut self, light_base: &Colors, dark_base: &Colors) -> usize {
        let tokens = read_tokens(&self.css.text);
        let mut used = 0;
        for mode in [EditMode::Light, EditMode::Dark] {
            let mut own = if mode.dark() {
                tokens.dark.clone()
            } else {
                tokens.light.clone()
            };
            if mode == self.mode {
                own.extend(tokens.loose.iter().cloned());
            }
            if own.is_empty() {
                continue;
            }
            let base = if mode.dark() { dark_base } else { light_base };
            let mut start = *base;
            for role in Role::ALL {
                if let Some(color) = self.color(mode, role) {
                    start[role] = color;
                }
            }
            let (mut colors, count) = start.with_tokens(&own, mode.dark());
            used += count;
            // What the user set before keeps, unless the CSS names it.
            let kept: Vec<Role> = Role::ALL
                .into_iter()
                .filter(|role| self.hand_set.contains(&(mode, *role)))
                .collect();
            for role in own.iter().filter_map(|(token, _)| Role::from_token(token)) {
                self.set_by_hand(mode, role);
            }
            self.settle(mode, &mut colors);
            let named = |role: Role| {
                own.iter()
                    .any(|(token, _)| Role::from_token(token) == Some(role))
            };
            let fields = if mode.dark() {
                &mut self.dark
            } else {
                &mut self.light
            };
            let mut refilled = Vec::new();
            for role in Role::ALL {
                let Some(field) = fields.get_mut(role.index()) else {
                    continue;
                };
                let reads = parse_color(&field.text);
                if kept.contains(&role) && !named(role) {
                    if reads.is_some() {
                        continue;
                    }
                    // Set by hand but not a colour: refilled, it's the base's again, not the user's.
                    refilled.push(role);
                }
                if reads != Some(colors[role]) {
                    field.replace_text(format_color(colors[role]));
                }
            }
            self.hand_set
                .retain(|(m, role)| *m != mode || !refilled.contains(role));
            if MAIN.iter().any(|role| named(*role)) {
                self.remake(mode);
            }
        }
        self.css_applied = Some(used);
        used
    }
}
