// Adapted from Better Matrix. Copyright (c) 2026 Malte Eiting and the Better Matrix contributors.
// SPDX-License-Identifier: MIT. See LICENSE in this directory.
use super::{Colors, EditMode, Role, default_colors, format_color, parse_color, read_css};
use crate::i18n::localized;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
/// A theme the app comes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Default,
    Claude,
    T3Chat,
    Vercel,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::Default,
        Preset::Claude,
        Preset::T3Chat,
        Preset::Vercel,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Claude => "claude",
            Self::T3Chat => "t3-chat",
            Self::Vercel => "vercel",
        }
    }

    /// Its name: the brands' own as they spell them, and Default in the user's language.
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => localized(["Default", "Standard", "Par défaut"]),
            Self::Claude => "Claude",
            Self::T3Chat => "T3 Chat",
            Self::Vercel => "Vercel",
        }
    }

    /// Its colours in light or dark mode, read once from its CSS.
    pub fn colors(self, dark: bool) -> Colors {
        static READ: LazyLock<Vec<(Preset, Colors, Colors)>> = LazyLock::new(|| {
            Preset::ALL
                .into_iter()
                .map(|preset| {
                    let (light, dark) = match preset.css() {
                        Some(css) => read_css(css, default_colors(false), default_colors(true)),
                        None => (default_colors(false), default_colors(true)),
                    };
                    (preset, light, dark)
                })
                .collect()
        });
        READ.iter()
            .find(|(preset, ..)| *preset == self)
            .map_or_else(
                || default_colors(dark),
                |(_, light, night)| if dark { *night } else { *light },
            )
    }

    /// Its tokens as tweakcn publishes the theme (light under `:root`, dark under `.dark`),
    /// trimmed to the ones the app paints with. Default is the app's own and has none.
    pub(super) fn css(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Claude => Some(CLAUDE_CSS),
            Self::T3Chat => Some(T3_CHAT_CSS),
            Self::Vercel => Some(VERCEL_CSS),
        }
    }
}

/// tweakcn's "Claude +" (tweakcn.com/themes/cmdght103000n04lh3e2ae93r). Its dark
/// `--sidebar-border` is near white; the app's sidebar divider follows `--border` instead. Its
/// light `--destructive` is near black, a fill for white text; the app writes errors and mentions
/// in that colour, so light mode keeps the Default theme's red.
const CLAUDE_CSS: &str = "
:root {
  --background: oklch(0.9818 0.0054 95.0986);
  --foreground: oklch(0.3438 0.0269 95.7226);
  --card: oklch(0.9665 0.0067 97.3521);
  --primary: oklch(0.6171 0.1375 39.0427);
  --primary-foreground: oklch(1.0000 0 0);
  --muted: oklch(0.9341 0.0153 90.2390);
  --muted-foreground: oklch(0.5341 0.0078 97.4503);
  --border: oklch(0.8847 0.0069 97.3627);
  --sidebar: oklch(0.9663 0.0080 98.8792);
  --sidebar-foreground: oklch(0.3590 0.0051 106.6524);
  --sidebar-accent: oklch(0.9245 0.0138 92.9892);
  --sidebar-accent-foreground: oklch(0.3250 0 0);
}
.dark {
  --background: oklch(0.2679 0.0036 106.6427);
  --foreground: oklch(0.9576 0.0027 106.4494);
  --card: oklch(0.2928 0.0018 106.5092);
  --primary: oklch(0.6724 0.1308 38.7559);
  --primary-foreground: oklch(0.1908 0.0020 106.5859);
  --muted: oklch(0.2213 0.0038 106.7070);
  --muted-foreground: oklch(0.7713 0.0169 99.0657);
  --destructive: oklch(0.6368 0.2078 25.3313);
  --border: oklch(0.3618 0.0101 106.8928);
  --sidebar: oklch(0.2357 0.0024 67.7077);
  --sidebar-foreground: oklch(0.8074 0.0142 93.0137);
  --sidebar-accent: oklch(0.1680 0.0020 106.6177);
  --sidebar-accent-foreground: oklch(0.8074 0.0142 93.0137);
}";

/// tweakcn's T3 Chat (tweakcn.com/editor/theme?theme=t3-chat). Its dark `--destructive` is as
/// dark as the background, a fill for light text; dark mode keeps the Default theme's red, which
/// the app writes errors and mentions in.
const T3_CHAT_CSS: &str = "
:root {
  --background: oklch(0.9754 0.0084 325.6414);
  --foreground: oklch(0.3257 0.1161 325.0372);
  --card: oklch(0.9754 0.0084 325.6414);
  --primary: oklch(0.5316 0.1409 355.1999);
  --primary-foreground: oklch(1.0000 0 0);
  --muted: oklch(0.9395 0.0260 331.5454);
  --muted-foreground: oklch(0.4924 0.1244 324.4523);
  --destructive: oklch(0.5248 0.1368 20.8317);
  --border: oklch(0.8568 0.0829 328.9110);
  --sidebar: oklch(0.9360 0.0288 320.5788);
  --sidebar-foreground: oklch(0.4948 0.1909 354.5435);
  --sidebar-accent: oklch(0.9789 0.0013 106.4235);
  --sidebar-accent-foreground: oklch(0.3963 0.0251 285.1962);
}
.dark {
  --background: oklch(0.2409 0.0201 307.5346);
  --foreground: oklch(0.8398 0.0387 309.5391);
  --card: oklch(0.2803 0.0232 307.5413);
  --primary: oklch(0.4607 0.1853 4.0994);
  --primary-foreground: oklch(0.8560 0.0618 346.3684);
  --muted: oklch(0.2634 0.0219 309.4748);
  --muted-foreground: oklch(0.7940 0.0372 307.1032);
  --border: oklch(0.3286 0.0154 343.4461);
  --sidebar: oklch(0.1893 0.0163 331.0475);
  --sidebar-foreground: oklch(0.8607 0.0293 343.6612);
  --sidebar-accent: oklch(0.2337 0.0261 338.1961);
  --sidebar-accent-foreground: oklch(0.9674 0.0013 286.3752);
}";

/// tweakcn's Vercel (tweakcn.com/editor/theme?theme=vercel).
const VERCEL_CSS: &str = "
:root {
  --background: oklch(0.9900 0 0);
  --foreground: oklch(0 0 0);
  --card: oklch(1 0 0);
  --primary: oklch(0 0 0);
  --primary-foreground: oklch(1 0 0);
  --muted: oklch(0.9700 0 0);
  --muted-foreground: oklch(0.4400 0 0);
  --destructive: oklch(0.6300 0.1900 23.0300);
  --border: oklch(0.9200 0 0);
  --sidebar: oklch(0.9900 0 0);
  --sidebar-foreground: oklch(0 0 0);
  --sidebar-accent: oklch(0.9400 0 0);
  --sidebar-accent-foreground: oklch(0 0 0);
}
.dark {
  --background: oklch(0 0 0);
  --foreground: oklch(1 0 0);
  --card: oklch(0.1400 0 0);
  --primary: oklch(1 0 0);
  --primary-foreground: oklch(0 0 0);
  --muted: oklch(0.2300 0 0);
  --muted-foreground: oklch(0.7200 0 0);
  --destructive: oklch(0.6900 0.2000 23.9100);
  --border: oklch(0.2600 0 0);
  --sidebar: oklch(0.1800 0 0);
  --sidebar-foreground: oklch(1 0 0);
  --sidebar-accent: oklch(0.3200 0 0);
  --sidebar-accent-foreground: oklch(1 0 0);
}";

/// A theme to choose for a mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId {
    Preset(Preset),
    /// The Omarchy desktop's current theme, followed as it changes.
    Omarchy,
    /// One the user made, by [`CustomTheme::id`].
    Custom(u64),
}

impl Default for ThemeId {
    fn default() -> Self {
        Self::Preset(Preset::Default)
    }
}

impl ThemeId {
    /// How it is saved, and the stable part of its element keys.
    pub fn id(self) -> String {
        match self {
            Self::Preset(preset) => preset.id().to_owned(),
            Self::Omarchy => "omarchy".to_owned(),
            Self::Custom(id) => format!("custom-{id}"),
        }
    }

    /// A saved id; anything unknown is the Default theme.
    pub fn from_id(id: &str) -> Self {
        if id == "omarchy" {
            return Self::Omarchy;
        }
        if let Some(custom) = id.strip_prefix("custom-").and_then(|n| n.parse().ok()) {
            return Self::Custom(custom);
        }
        Preset::ALL
            .into_iter()
            .find(|preset| preset.id() == id)
            .map_or_else(Self::default, Self::Preset)
    }
}

/// A theme the user made: its name and colours in each mode.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomTheme {
    pub id: u64,
    pub name: String,
    pub light: Colors,
    pub dark: Colors,
    /// The colours the user set themselves ([`ThemeEditor::hand_set`]): they stay when the
    /// theme is reopened and a main colour changes.
    pub hand_set: Vec<(EditMode, Role)>,
}

/// A [`CustomTheme`] as it is saved: every colour by its token, as `#rrggbb[aa]`, and the
/// tokens set by hand in each mode.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedTheme {
    pub id: u64,
    pub name: String,
    pub light: Vec<(String, String)>,
    pub dark: Vec<(String, String)>,
    #[serde(default)]
    pub light_by_hand: Vec<String>,
    #[serde(default)]
    pub dark_by_hand: Vec<String>,
}

impl CustomTheme {
    pub fn saved(&self) -> SavedTheme {
        let colors = |c: &Colors| {
            Role::ALL
                .map(|role| (role.token().to_owned(), format_color(c[role])))
                .to_vec()
        };
        let by_hand = |mode: EditMode| {
            self.hand_set
                .iter()
                .filter(|(m, _)| *m == mode)
                .map(|(_, role)| role.token().to_owned())
                .collect()
        };
        SavedTheme {
            id: self.id,
            name: self.name.clone(),
            light: colors(&self.light),
            dark: colors(&self.dark),
            light_by_hand: by_hand(EditMode::Light),
            dark_by_hand: by_hand(EditMode::Dark),
        }
    }

    /// A saved theme; a colour missing or unreadable is the Default theme's.
    pub fn from_saved(saved: &SavedTheme) -> Self {
        let colors = |tokens: &[(String, String)], dark: bool| {
            let mut c = default_colors(dark);
            for (token, value) in tokens {
                if let (Some(role), Some(color)) = (Role::from_token(token), parse_color(value)) {
                    c[role] = color;
                }
            }
            c
        };
        let by_hand = |mode: EditMode, tokens: &[String]| {
            tokens
                .iter()
                .filter_map(|token| Role::from_token(token))
                .map(move |role| (mode, role))
                .collect::<Vec<_>>()
        };
        Self {
            id: saved.id,
            name: saved.name.clone(),
            light: colors(&saved.light, false),
            dark: colors(&saved.dark, true),
            hand_set: [
                by_hand(EditMode::Light, &saved.light_by_hand),
                by_hand(EditMode::Dark, &saved.dark_by_hand),
            ]
            .concat(),
        }
    }
}

/// The colours `id` paints with in light or dark mode, given the Omarchy theme (when on
/// Omarchy) and the user's themes. A theme that's gone (deleted, Omarchy not running) is the
/// Default theme. Omarchy's single set serves both modes.
pub fn colors_of(
    id: ThemeId,
    dark: bool,
    omarchy: Option<&Colors>,
    custom: &[CustomTheme],
) -> Colors {
    match id {
        ThemeId::Preset(preset) => preset.colors(dark),
        ThemeId::Omarchy => omarchy.copied().unwrap_or_else(|| default_colors(dark)),
        ThemeId::Custom(id) => custom.iter().find(|theme| theme.id == id).map_or_else(
            || default_colors(dark),
            |theme| if dark { theme.dark } else { theme.light },
        ),
    }
}
