// Adapted from Better Matrix. Copyright (c) 2026 Malte Eiting and the Better Matrix contributors.
// SPDX-License-Identifier: MIT. See LICENSE in this directory.
use crate::i18n::localized;
use rune::{Color, oklch, oklcha};
/// A colour the app paints with: a field in the theme editor, a token in CSS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Background,
    Text,
    Accent,
    Sidebar,
    OwnBubble,
    Surface,
    TextMuted,
    Divider,
    Hover,
    Bubble,
    BubbleMeta,
    OnAccent,
    Mention,
    Danger,
    Success,
    Warning,
    Header,
    SidebarText,
    SidebarTextMuted,
    SidebarHover,
    SidebarSelected,
    SidebarSelectedText,
    SidebarUnread,
    SidebarDivider,
}

impl Role {
    pub const COUNT: usize = 24;

    pub const ALL: [Role; Role::COUNT] = [
        Role::Background,
        Role::Text,
        Role::Accent,
        Role::Sidebar,
        Role::OwnBubble,
        Role::Surface,
        Role::TextMuted,
        Role::Divider,
        Role::Hover,
        Role::Bubble,
        Role::BubbleMeta,
        Role::OnAccent,
        Role::Mention,
        Role::Danger,
        Role::Success,
        Role::Warning,
        Role::Header,
        Role::SidebarText,
        Role::SidebarTextMuted,
        Role::SidebarHover,
        Role::SidebarSelected,
        Role::SidebarSelectedText,
        Role::SidebarUnread,
        Role::SidebarDivider,
    ];

    /// The roles the editor shows until Advanced shows them all.
    pub const BASIC: [Role; 5] = [
        Role::Background,
        Role::Text,
        Role::Accent,
        Role::Sidebar,
        Role::OwnBubble,
    ];

    pub(super) fn index(self) -> usize {
        self as usize
    }

    /// Its CSS custom property, without the dashes: shadcn's name where shadcn has the role,
    /// the app's own otherwise. Stable: custom themes are saved by it.
    pub fn token(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Text => "foreground",
            Self::Accent => "primary",
            Self::Sidebar => "sidebar",
            Self::OwnBubble => "bubble-own",
            Self::Surface => "card",
            Self::TextMuted => "muted-foreground",
            Self::Divider => "border",
            Self::Hover => "hover",
            Self::Bubble => "muted",
            Self::BubbleMeta => "bubble-meta",
            Self::OnAccent => "primary-foreground",
            Self::Mention => "mention",
            Self::Danger => "destructive",
            Self::Success => "success",
            Self::Warning => "warning",
            // Saved themes still name the header colour by the context rail it replaced.
            Self::Header => "rail",
            Self::SidebarText => "sidebar-foreground",
            Self::SidebarTextMuted => "sidebar-muted-foreground",
            Self::SidebarHover => "sidebar-hover",
            Self::SidebarSelected => "sidebar-accent",
            Self::SidebarSelectedText => "sidebar-accent-foreground",
            Self::SidebarUnread => "sidebar-unread",
            Self::SidebarDivider => "sidebar-divider",
        }
    }

    /// The role a token names: its own, or shadcn's older `--sidebar-background`.
    pub fn from_token(token: &str) -> Option<Role> {
        let token = if token == "sidebar-background" {
            "sidebar"
        } else {
            token
        };
        Self::ALL.into_iter().find(|role| role.token() == token)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Background => localized(["Background", "Hintergrund", "Arrière-plan"]),
            Self::Text => localized(["Text", "Text", "Texte"]),
            Self::Accent => localized(["Accent", "Akzent", "Accent"]),
            Self::Sidebar => localized(["Sidebar", "Seitenleiste", "Barre latérale"]),
            Self::OwnBubble => localized(["Your messages", "Deine Nachrichten", "Vos messages"]),
            Self::Surface => localized([
                "Cards and panels",
                "Karten und Bereiche",
                "Cartes et panneaux",
            ]),
            Self::TextMuted => localized(["Muted text", "Gedämpfter Text", "Texte atténué"]),
            Self::Divider => localized(["Dividers", "Trennlinien", "Séparateurs"]),
            Self::Hover => localized(["Hover", "Hover", "Survol"]),
            Self::Bubble => localized([
                "Others' messages",
                "Nachrichten anderer",
                "Messages des autres",
            ]),
            Self::BubbleMeta => localized(["Message time", "Nachrichtenzeit", "Heure du message"]),
            Self::OnAccent => {
                localized(["Text on accent", "Text auf Akzent", "Texte sur l'accent"])
            }
            Self::Mention => localized(["Mentions", "Erwähnungen", "Mentions"]),
            Self::Danger => localized(["Danger", "Gefahr", "Danger"]),
            Self::Success => localized(["Success", "Erfolg", "Succès"]),
            Self::Warning => localized(["Warning", "Warnung", "Avertissement"]),
            Self::Header => localized(["Header", "Kopfleiste", "En-tête"]),
            Self::SidebarText => localized([
                "Sidebar text",
                "Text der Seitenleiste",
                "Texte de la barre latérale",
            ]),
            Self::SidebarTextMuted => localized([
                "Sidebar muted text",
                "Gedämpfter Text der Seitenleiste",
                "Texte atténué de la barre latérale",
            ]),
            Self::SidebarHover => localized([
                "Sidebar hover",
                "Hover der Seitenleiste",
                "Survol de la barre latérale",
            ]),
            Self::SidebarSelected => localized([
                "Selected conversation",
                "Ausgewählte Unterhaltung",
                "Conversation sélectionnée",
            ]),
            Self::SidebarSelectedText => localized([
                "Selected conversation text",
                "Text der ausgewählten Unterhaltung",
                "Texte de la conversation sélectionnée",
            ]),
            Self::SidebarUnread => localized([
                "Unread conversation",
                "Ungelesene Unterhaltung",
                "Conversation non lue",
            ]),
            Self::SidebarDivider => localized([
                "Sidebar dividers",
                "Trennlinien der Seitenleiste",
                "Séparateurs de la barre latérale",
            ]),
        }
    }

    /// What this role follows when a theme sets the roles it comes from but not it: the
    /// sources, and how it is made from them. shadcn has no token for these (or one that
    /// themes set carelessly, as tweakcn's `--sidebar-border`).
    fn derived(self) -> Option<(&'static [Role], Derive)> {
        Some(match self {
            Self::Hover => (&[Role::Text], |c, dark| {
                c[Role::Text].alpha(if dark { 0.05 } else { 0.04 })
            }),
            Self::OwnBubble => (&[Role::Background, Role::Accent], |c, dark| {
                mix(
                    c[Role::Background],
                    c[Role::Accent],
                    if dark { 0.2 } else { 0.12 },
                )
            }),
            Self::BubbleMeta => (&[Role::TextMuted], |c, _| c[Role::TextMuted]),
            Self::Mention => (&[Role::Danger], |c, _| c[Role::Danger]),
            Self::Header => (&[Role::Sidebar], |c, dark| {
                shade(c[Role::Sidebar], if dark { -0.035 } else { -0.018 })
            }),
            Self::SidebarTextMuted => (&[Role::TextMuted], |c, _| c[Role::TextMuted]),
            Self::SidebarHover => (&[Role::SidebarText], |c, dark| {
                c[Role::SidebarText].alpha(if dark { 0.06 } else { 0.05 })
            }),
            Self::SidebarUnread => (&[Role::Accent], |c, dark| {
                c[Role::Accent].alpha(if dark { 0.18 } else { 0.12 })
            }),
            Self::SidebarDivider => (&[Role::Divider], |c, _| c[Role::Divider]),
            _ => return None,
        })
    }
}

/// How a role is made from the colours it follows, in a light or dark (`true`) theme.
type Derive = fn(&Colors, bool) -> Color;

/// `t` of the way from `a` to `b` in Oklab, where equal steps look equal.
pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_oklab(), b.to_oklab());
    Color::from_oklab(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t))
}

/// `color` lighter (or darker, for a negative `by`) in Oklab lightness.
fn shade(color: Color, by: f32) -> Color {
    let [l, a, b, alpha] = color.to_oklab();
    Color::from_oklab([(l + by).clamp(0.0, 1.0), a, b, alpha])
}

/// A colour for every role: a theme's colours in one mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors([Color; Role::COUNT]);

impl std::ops::Index<Role> for Colors {
    type Output = Color;
    fn index(&self, role: Role) -> &Color {
        &self.0[role.index()]
    }
}

impl std::ops::IndexMut<Role> for Colors {
    fn index_mut(&mut self, role: Role) -> &mut Color {
        &mut self.0[role.index()]
    }
}

impl Colors {
    /// Whether these are dark colours, by the background: what the app's own drawing (code,
    /// the sign-in backdrop, scroll bars) goes by, whichever mode shows them.
    pub fn dark(&self) -> bool {
        self[Role::Background].to_oklab()[0] < 0.6
    }

    /// These colours with `tokens` (CSS custom property names without the dashes) set, and the
    /// roles that follow a set one ([`Role::derived`]) following it unless set themselves.
    /// Tokens the app doesn't paint with are left out; how many were used comes back.
    pub fn with_tokens(mut self, tokens: &[(String, Color)], dark: bool) -> (Colors, usize) {
        let mut set = [false; Role::COUNT];
        let mut used = 0;
        for (token, color) in tokens {
            if let Some(role) = Role::from_token(token) {
                self[role] = *color;
                set[role.index()] = true;
                used += 1;
            }
        }
        for role in Role::ALL {
            if set[role.index()] {
                continue;
            }
            if let Some((sources, derive)) = role.derived()
                && sources.iter().any(|source| set[source.index()])
            {
                self[role] = derive(&self, dark);
            }
        }
        (self, used)
    }

    /// The colours' identity: equal for equal colours, and all but surely different otherwise.
    /// A memo that paints with the palette keys on it.
    #[cfg(test)]
    pub fn identity(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        for color in self.0 {
            [color.r, color.g, color.b, color.a]
                .map(f32::to_bits)
                .hash(&mut hasher);
        }
        hasher.finish()
    }

    /// A whole theme from its main colours, the rest made from them as Omarchy's own apps make
    /// them (the text over the background at a few strengths); status colours stay `base`'s.
    pub fn from_main(
        base: &Colors,
        background: Color,
        text: Color,
        accent: Color,
        sidebar: Color,
    ) -> Colors {
        let mut c = *base;
        c[Role::Background] = background;
        c[Role::Text] = text;
        c[Role::Accent] = accent;
        c[Role::Sidebar] = sidebar;
        let dark = c.dark();
        let over = |strength: f32| mix(background, text, strength);
        c[Role::Surface] = over(0.04);
        c[Role::Bubble] = over(0.08);
        c[Role::Divider] = over(0.12);
        c[Role::TextMuted] = over(0.6);
        c[Role::OnAccent] = if accent.to_oklab()[0] > 0.65 {
            oklch(0.15, 0.0, 0.0)
        } else {
            oklch(1.0, 0.0, 0.0)
        };
        c[Role::SidebarText] = readable(sidebar, text);
        c[Role::SidebarSelected] = mix(sidebar, accent, if dark { 0.3 } else { 0.15 });
        c[Role::SidebarSelectedText] = readable(c[Role::SidebarSelected], text);
        for role in Role::ALL {
            if let Some((_, derive)) = role.derived() {
                c[role] = derive(&c, dark);
            }
        }
        // Room names are muted sidebar text: made on the sidebar, which can be far from the
        // page's background.
        c[Role::SidebarTextMuted] = mix(sidebar, c[Role::SidebarText], 0.6);
        c
    }

    /// These colours in another accent: the accent and the text on it, and the colours made
    /// from the accent (the selected room and its name, the unread tint, the user's own bubble)
    /// turned to its hue, each keeping its lightness and taking the accent's chroma in
    /// proportion, so a grey accent makes them grey and the theme's lightness steps stay.
    #[must_use]
    pub fn with_accent(&self, accent: Color) -> Colors {
        let mut c = *self;
        let chroma_of = |color: Color| {
            let [_, a, b, _] = color.to_oklab();
            (a.hypot(b), b.atan2(a))
        };
        let ((chroma, hue), (was, _)) = (chroma_of(accent), chroma_of(self[Role::Accent]));
        let scale = if was > 0.02 {
            (chroma / was).min(1.5)
        } else {
            1.0
        };
        for role in [
            Role::SidebarSelected,
            Role::SidebarSelectedText,
            Role::SidebarUnread,
            Role::OwnBubble,
        ] {
            let [l, a, b, alpha] = c[role].to_oklab();
            // Another hue at the same chroma can leave the screen's colours: less chroma, then.
            c[role] = oklcha_mapped(l, a.hypot(b) * scale, hue.to_degrees(), alpha);
        }
        c[Role::Accent] = accent;
        c[Role::OnAccent] = if accent.to_oklab()[0] > 0.65 {
            oklch(0.15, 0.0, 0.0)
        } else {
            oklch(1.0, 0.0, 0.0)
        };
        c
    }

    /// These colours with more contrast, as the system asks: muted text, the time in a bubble
    /// and the dividers drawn closer to the text they sit by.
    #[must_use]
    pub fn with_more_contrast(&self) -> Colors {
        let mut c = *self;
        c[Role::TextMuted] = mix(c[Role::TextMuted], c[Role::Text], 0.5);
        c[Role::BubbleMeta] = mix(c[Role::BubbleMeta], c[Role::Text], 0.5);
        c[Role::SidebarTextMuted] = mix(c[Role::SidebarTextMuted], c[Role::SidebarText], 0.5);
        c[Role::Divider] = mix(c[Role::Divider], c[Role::Text], 0.25);
        c[Role::SidebarDivider] = mix(c[Role::SidebarDivider], c[Role::SidebarText], 0.25);
        c
    }
}

/// `text` when it reads on `fill`; else near black or near white, whichever stands further off: a sidebar the
/// user made dark under a light theme's dark text.
pub(super) fn readable(fill: Color, text: Color) -> Color {
    let lightness = |color: Color| color.to_oklab()[0];
    if (lightness(fill) - lightness(text)).abs() >= 0.45 {
        text
    } else if lightness(fill) > 0.58 {
        oklch(0.2, 0.0, 0.0)
    } else {
        oklch(0.96, 0.0, 0.0)
    }
}

/// The app's own colours, the Default theme's: light or dark.
pub fn default_colors(dark: bool) -> Colors {
    let primary = oklch(0.6231, 0.1880, 259.8145);
    let destructive = oklch(0.6368, 0.2078, 25.3313);
    let mut c = Colors([Color::TRANSPARENT; Role::COUNT]);
    c[Role::Accent] = primary;
    c[Role::OnAccent] = oklch(1.0, 0.0, 0.0);
    c[Role::Mention] = destructive;
    c[Role::Danger] = destructive;
    c[Role::Success] = oklch(0.68, 0.15, 150.0);
    c[Role::Warning] = oklch(0.78, 0.15, 75.0);
    if dark {
        c[Role::Header] = oklch(0.17, 0.0, 0.0);
        c[Role::Sidebar] = oklch(0.2046, 0.0, 0.0);
        c[Role::SidebarText] = oklch(0.9219, 0.0, 0.0);
        c[Role::SidebarTextMuted] = oklch(0.7155, 0.0, 0.0);
        c[Role::SidebarHover] = oklcha(1.0, 0.0, 0.0, 0.06);
        c[Role::SidebarSelected] = oklch(0.3791, 0.1378, 265.5222);
        c[Role::SidebarUnread] = oklcha(0.6231, 0.1880, 259.8145, 0.18);
        c[Role::SidebarSelectedText] = oklch(0.8823, 0.0571, 254.1284);
        c[Role::SidebarDivider] = oklch(0.3715, 0.0, 0.0);
        c[Role::Background] = oklch(0.2046, 0.0, 0.0);
        c[Role::Surface] = oklch(0.2686, 0.0, 0.0);
        c[Role::Text] = oklch(0.9219, 0.0, 0.0);
        c[Role::TextMuted] = oklch(0.7155, 0.0, 0.0);
        c[Role::Divider] = oklch(0.3715, 0.0, 0.0);
        c[Role::Hover] = oklcha(1.0, 0.0, 0.0, 0.05);
        c[Role::Bubble] = oklch(0.2840, 0.0, 0.0);
        c[Role::OwnBubble] = oklch(0.2700, 0.0400, 262.0);
        c[Role::BubbleMeta] = oklch(0.7155, 0.0, 0.0);
    } else {
        c[Role::Header] = oklch(0.9670, 0.0029, 264.5419);
        c[Role::Sidebar] = oklch(0.9846, 0.0017, 247.8389);
        c[Role::SidebarText] = oklch(0.3211, 0.0, 0.0);
        c[Role::SidebarTextMuted] = oklch(0.5510, 0.0234, 264.3637);
        c[Role::SidebarHover] = oklcha(0.0, 0.0, 0.0, 0.05);
        c[Role::SidebarSelected] = oklch(0.9514, 0.0250, 236.8242);
        c[Role::SidebarUnread] = oklcha(0.6231, 0.1880, 259.8145, 0.12);
        c[Role::SidebarSelectedText] = oklch(0.3791, 0.1378, 265.5222);
        c[Role::SidebarDivider] = oklch(0.9276, 0.0058, 264.5313);
        c[Role::Background] = oklch(1.0, 0.0, 0.0);
        c[Role::Surface] = oklch(0.9846, 0.0017, 247.8389);
        c[Role::Text] = oklch(0.3211, 0.0, 0.0);
        c[Role::TextMuted] = oklch(0.5510, 0.0234, 264.3637);
        c[Role::Divider] = oklch(0.9276, 0.0058, 264.5313);
        c[Role::Hover] = oklcha(0.0, 0.0, 0.0, 0.04);
        c[Role::Bubble] = oklch(0.9550, 0.0040, 264.0);
        c[Role::OwnBubble] = oklch(0.9300, 0.0350, 255.0);
        c[Role::BubbleMeta] = oklch(0.4500, 0.0250, 264.0);
    }
    c
}

/// Map an accent into Rune's linear sRGB range while preserving its hue and lightness.
fn oklcha_mapped(l: f32, chroma: f32, hue: f32, alpha: f32) -> Color {
    let (sin, cos) = hue.to_radians().sin_cos();
    let in_gamut = |c: f32| {
        let color = oklcha(l, c, hue, alpha);
        let [light, a, b, _] = color.to_oklab();
        ((light - l)
            .abs()
            .max((a - c * cos).abs())
            .max((b - c * sin).abs())
            < 2e-5)
            .then_some(color)
    };
    if let Some(color) = in_gamut(chroma) {
        return color;
    }
    let (mut low, mut high) = (0., chroma);
    for _ in 0..12 {
        let mid = (low + high) / 2.;
        if in_gamut(mid).is_some() {
            low = mid;
        } else {
            high = mid;
        }
    }
    oklcha(l, low, hue, alpha)
}
