// Adapted from Better Matrix. Copyright (c) 2026 Malte Eiting and the Better Matrix contributors.
// SPDX-License-Identifier: MIT. See LICENSE in this directory.
use super::{Colors, Role, default_colors};
use rune::{Color, oklcha};
/// A CSS colour: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `hsl()`, `oklch()` (with or without
/// commas and an alpha), shadcn's bare `H S% L%`, `white`, `black` or `transparent`.
pub fn parse_color(value: &str) -> Option<Color> {
    let value = value.trim().trim_end_matches(';').trim();
    let lower = value.to_ascii_lowercase();
    match lower.as_str() {
        "white" => return Some(Color::WHITE),
        "black" => return Some(Color::BLACK),
        "transparent" => return Some(Color::TRANSPARENT),
        _ => {}
    }
    if let Some(digits) = lower.strip_prefix('#') {
        // Rune's reader slices by byte: only hand it hex digits, so a typed `#é` can't split one.
        let whole =
            matches!(digits.len(), 3 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit());
        return whole.then(|| rune::color::hex(&lower)).flatten();
    }
    let (function, args) = match lower.split_once('(') {
        Some((function, rest)) => (function.trim(), rest.strip_suffix(')')?),
        None => ("hsl", lower.as_str()),
    };
    let (channels, alpha) = arguments(args)?;
    let alpha = alpha.map_or(Some(1.0), |a| number(a, 1.0))?.clamp(0.0, 1.0);
    let [x, y, z] = channels;
    match function {
        "oklch" => Some(oklcha(number(x, 1.0)?, number(y, 0.4)?, hue(z)?, alpha)),
        "hsl" | "hsla" => {
            let [r, g, b] = hsl_to_srgb(hue(x)?, number(y, 1.0)?, number(z, 1.0)?);
            Some(srgb(r, g, b, alpha))
        }
        "rgb" | "rgba" => Some(srgb(
            number(x, 255.0)? / 255.0,
            number(y, 255.0)? / 255.0,
            number(z, 255.0)? / 255.0,
            alpha,
        )),
        _ => None,
    }
}

/// A colour function's three channels and its alpha, if any: `a b c / d` or `a, b, c, d`.
fn arguments(args: &str) -> Option<([&str; 3], Option<&str>)> {
    let (channels, alpha) = match args.split_once('/') {
        Some((channels, alpha)) => (channels, Some(alpha.trim())),
        None => (args, None),
    };
    let parts: Vec<&str> = channels
        .split([',', ' '])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    match parts.as_slice() {
        [x, y, z] => Some(([x, y, z], alpha)),
        [x, y, z, a] if alpha.is_none() => Some(([x, y, z], Some(a))),
        _ => None,
    }
}

/// A number, or a percentage of `full`.
fn number(text: &str, full: f32) -> Option<f32> {
    let value = match text.strip_suffix('%') {
        Some(percent) => percent.parse::<f32>().ok()? / 100.0 * full,
        None => text.parse::<f32>().ok()?,
    };
    value.is_finite().then_some(value)
}

/// An angle in degrees: a bare number or `deg`.
fn hue(text: &str) -> Option<f32> {
    let degrees = text
        .strip_suffix("deg")
        .unwrap_or(text)
        .parse::<f32>()
        .ok()?;
    degrees.is_finite().then_some(degrees.rem_euclid(360.0))
}

fn hsl_to_srgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// A colour from sRGB channels in `0..=1`.
fn srgb(r: f32, g: f32, b: f32, a: f32) -> Color {
    let decode = |c: f32| rune::color::srgb_decode(c.clamp(0.0, 1.0));
    Color {
        r: decode(r),
        g: decode(g),
        b: decode(b),
        a,
    }
}

/// `#rrggbb`, or `#rrggbbaa` when it isn't opaque: how the editor shows a colour.
pub fn format_color(color: Color) -> String {
    let hex = color.hex();
    if hex.ends_with("ff") {
        hex[..7].to_owned()
    } else {
        hex
    }
}

/// The colour tokens in a theme's CSS, by the block each sits in: `:root` is light, `.dark`
/// dark, and those outside any block belong to the mode being edited (`loose`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CssTokens {
    pub light: Vec<(String, Color)>,
    pub dark: Vec<(String, Color)>,
    pub loose: Vec<(String, Color)>,
}

/// Every `--token: colour;` in `css` that is a colour, by block. Anything else (fonts, radii,
/// shadows, `var()` references, `@theme` blocks) is passed over.
pub fn read_tokens(css: &str) -> CssTokens {
    let mut tokens = CssTokens::default();
    // What each open brace started, outermost first.
    let mut blocks: Vec<Block> = Vec::new();
    let mut piece = String::new();
    for c in without_comments(css).chars() {
        match c {
            '{' => {
                blocks.push(Block::open(piece.trim(), &blocks));
                piece.clear();
            }
            '}' | ';' => {
                declaration(&piece, blocks.last().copied(), &mut tokens);
                if c == '}' {
                    blocks.pop();
                }
                piece.clear();
            }
            _ => piece.push(c),
        }
    }
    declaration(&piece, blocks.last().copied(), &mut tokens);
    tokens
}

/// What an open brace in a theme's CSS started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    /// A theme's rule, setting light mode, dark mode or both (`:root, .dark`).
    Theme { light: bool, dark: bool },
    /// `@media (prefers-color-scheme: dark)`: the theme rules in it are dark mode's.
    DarkMedia,
    /// `@layer base`, as shadcn wraps its variables: the rules in it count as if it weren't there.
    Layer,
    /// Anything else (a component's rule, `@media print`, `@theme`): nothing in it counts.
    Other,
}

impl Block {
    /// The block `selector {` opens inside `outer`.
    fn open(selector: &str, outer: &[Block]) -> Block {
        if outer
            .iter()
            .any(|block| matches!(block, Block::Theme { .. } | Block::Other))
        {
            return Block::Other;
        }
        if let Some(rule) = selector.strip_prefix('@') {
            let end = rule
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .unwrap_or(rule.len());
            let (keyword, query) = rule.split_at(end);
            return match keyword {
                "layer" => Block::Layer,
                // Only the query for dark mode alone, spaced or minified: `print and (…: dark)`
                // isn't the desktop's.
                "media"
                    if query.split_whitespace().collect::<String>()
                        == "(prefers-color-scheme:dark)" =>
                {
                    Block::DarkMedia
                }
                _ => Block::Other,
            };
        }
        // Each part of the list a theme's: `:root`, `html`, `.light` light; `.dark`, `:root.dark`
        // dark. Naming anything else (`.dark .button`, `.dark-preview`) makes it a component's.
        let (mut light, mut dark) = (false, false);
        for part in selector.split(',').map(str::trim) {
            match part {
                ":root" | "html" | ".light" | ":root.light" | "html.light" => light = true,
                ".dark" | ":root.dark" | "html.dark" => dark = true,
                _ => return Block::Other,
            }
        }
        // A light rule inside `@media (prefers-color-scheme: dark)` is dark mode's.
        if outer.contains(&Block::DarkMedia) {
            (light, dark) = (false, light || dark);
        }
        Block::Theme { light, dark }
    }
}

/// `css` without its `/* … */` comments.
fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .split_once("*/")
            .map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// One `--token: value` into the block it sits in: loose outside any brace, light and or dark
/// in a theme's rule, nowhere in any other.
fn declaration(text: &str, block: Option<Block>, tokens: &mut CssTokens) {
    let Some((name, value)) = text.trim().split_once(':') else {
        return;
    };
    let Some(name) = name.trim().strip_prefix("--") else {
        return;
    };
    let Some(color) = parse_color(value) else {
        return;
    };
    let entry = (name.to_owned(), color);
    match block {
        None => tokens.loose.push(entry),
        Some(Block::Theme { light, dark }) => {
            if light {
                tokens.light.push(entry.clone());
            }
            if dark {
                tokens.dark.push(entry);
            }
        }
        Some(Block::DarkMedia | Block::Layer | Block::Other) => {}
    }
}

/// `light` and `dark` with a theme's CSS applied: `:root` to light, `.dark` to dark.
pub(super) fn read_css(css: &str, light: Colors, dark: Colors) -> (Colors, Colors) {
    let tokens = read_tokens(css);
    (
        light.with_tokens(&tokens.light, false).0,
        dark.with_tokens(&tokens.dark, true).0,
    )
}

// ----- Omarchy ---------------------------------------------------------------------------------

/// The colours of an Omarchy theme, from its `colors.toml`: `background`, `foreground`,
/// `accent`, `selection`, `red` and the darker backgrounds, with the rest made from them as
/// Omarchy's own apps make them (the foreground over the background at a few strengths). None
/// when it has no background or foreground.
pub fn omarchy_colors(toml: &str) -> Option<Colors> {
    let mut values = std::collections::HashMap::new();
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        // Quoted or bare, maybe with a trailing comment: `"#222222" # grey`, `#222222 # grey`.
        let value = value.trim();
        let value = match value.strip_prefix('"').or_else(|| value.strip_prefix('\'')) {
            Some(quoted) => quoted.split(['"', '\'']).next().unwrap_or_default(),
            None => value.split_whitespace().next().unwrap_or_default(),
        };
        values.insert(key.trim().to_owned(), value.to_owned());
    }
    let color = |key: &str| values.get(key).and_then(|value| parse_color(value));
    let (background, foreground) = (color("background")?, color("foreground")?);
    let dark = match values.get("mode").map(String::as_str) {
        Some("light") => false,
        Some("dark") => true,
        _ => background.to_oklab()[0] < 0.6,
    };
    let base = default_colors(dark);
    let accent = color("accent").unwrap_or(foreground);
    let sidebar = color("dark_background").unwrap_or(background);
    let mut c = Colors::from_main(&base, background, foreground, accent, sidebar);
    if let Some(selection) = color("selection") {
        c[Role::SidebarSelected] = selection;
    }
    for (role, key) in [
        (Role::Danger, "red"),
        (Role::Success, "green"),
        (Role::Warning, "yellow"),
    ] {
        if let Some(color) = color(key) {
            c[role] = color;
        }
    }
    c[Role::Mention] = c[Role::Danger];
    Some(c)
}
