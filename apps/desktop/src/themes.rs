//! Device appearance preferences shared by the Rune palette and the theme editor.
//! The editor, token vocabulary and presets are adapted from Better Matrix under its MIT license.
mod css;
mod editor;
mod palette;
mod presets;

use crate::i18n::{Language, localized};
pub use css::{format_color, parse_color};
use css::{omarchy_colors, read_css, read_tokens};
use directories::{BaseDirs, ProjectDirs};
pub use editor::{EditMode, ThemeEditor, ThemeField};
pub use palette::{Colors, Role, default_colors};
pub use presets::{CustomTheme, Preset, ThemeId};
use presets::{SavedTheme, colors_of};
use rune::Color;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How a translucent `fill` looks over an opaque `under`, blended as Rune paints it: in
/// gamma-encoded sRGB.
pub fn seen_over(fill: Color, under: Color) -> Color {
    use rune::color::{srgb_decode, srgb_encode};
    let blend = |top: f32, bottom: f32| {
        srgb_decode(srgb_encode(bottom) + (srgb_encode(top) - srgb_encode(bottom)) * fill.a)
    };
    Color {
        r: blend(fill.r, under.r),
        g: blend(fill.g, under.g),
        b: blend(fill.b, under.b),
        a: 1.0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => localized(["System", "System", "Système"]),
            Self::Light => localized(["Light", "Hell", "Clair"]),
            Self::Dark => localized(["Dark", "Dunkel", "Sombre"]),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Appearance {
    pub(crate) language: Language,
    pub mode: Mode,
    pub light_theme: ThemeId,
    pub dark_theme: ThemeId,
    pub close_to_tray: bool,
    pub system_accent: bool,
    pub themes: Vec<CustomTheme>,
    desktop: Option<Colors>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            language: Language::System,
            mode: Mode::System,
            light_theme: ThemeId::default(),
            dark_theme: ThemeId::default(),
            close_to_tray: true,
            system_accent: true,
            themes: Vec::new(),
            desktop: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Preferences {
    #[serde(default)]
    language: Language,
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    light_theme: String,
    #[serde(default)]
    dark_theme: String,
    #[serde(default = "enabled")]
    close_to_tray: bool,
    #[serde(default = "enabled")]
    system_accent: bool,
    #[serde(default)]
    themes: Vec<SavedTheme>,
}

fn enabled() -> bool {
    true
}

impl Appearance {
    fn path() -> io::Result<PathBuf> {
        ProjectDirs::from("", "Better Mail", "better-mail")
            .map(|dirs| dirs.config_dir().join("appearance.json"))
            .ok_or_else(|| io::Error::other("Cannot locate the preferences directory"))
    }

    pub fn load() -> io::Result<Self> {
        let mut appearance = Self::load_at(&Self::path()?)?;
        appearance.refresh_desktop_theme();
        Ok(appearance)
    }

    fn load_at(path: &Path) -> io::Result<Self> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let saved: Preferences = serde_json::from_reader(file).map_err(io::Error::other)?;
        Ok(Self {
            language: saved.language,
            mode: saved.mode,
            light_theme: ThemeId::from_id(&saved.light_theme),
            dark_theme: ThemeId::from_id(&saved.dark_theme),
            close_to_tray: saved.close_to_tray,
            system_accent: saved.system_accent,
            themes: saved.themes.iter().map(CustomTheme::from_saved).collect(),
            desktop: None,
        })
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_at(&Self::path()?)
    }

    fn save_at(&self, path: &Path) -> io::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing preferences directory"))?;
        std::fs::create_dir_all(parent)?;
        let saved = Preferences {
            language: self.language,
            mode: self.mode,
            light_theme: self.light_theme.id(),
            dark_theme: self.dark_theme.id(),
            close_to_tray: self.close_to_tray,
            system_accent: self.system_accent,
            themes: self.themes.iter().map(CustomTheme::saved).collect(),
        };
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut temp, &saved).map_err(io::Error::other)?;
        temp.write_all(b"\n")?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }

    pub fn refresh_desktop_theme(&mut self) {
        self.apply_desktop_theme(Self::desktop_theme());
    }

    pub fn desktop_theme() -> Option<Colors> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let base = BaseDirs::new()?;
        Self::read_desktop_theme(&base.state_dir()?.join("omarchy/current/theme/colors.toml"))
    }

    pub(crate) fn read_desktop_theme(path: &Path) -> Option<Colors> {
        omarchy_colors(&std::fs::read_to_string(path).ok()?)
    }

    /// Omarchy can briefly replace or truncate colors.toml while switching.
    pub fn apply_desktop_theme(&mut self, next: Option<Colors>) -> bool {
        if next.is_some() && next != self.desktop {
            self.desktop = next;
            return true;
        }
        false
    }

    pub fn is_dark(&self, system_dark: bool) -> bool {
        match self.mode {
            Mode::System => system_dark,
            Mode::Light => false,
            Mode::Dark => true,
        }
    }

    pub fn colors(&self, system_dark: bool, accent: Option<Color>, more_contrast: bool) -> Colors {
        let dark = self.is_dark(system_dark);
        let id = if dark {
            self.dark_theme
        } else {
            self.light_theme
        };
        let mut colors = self.colors_of(id, dark);
        if id == ThemeId::Preset(Preset::Default)
            && self.system_accent
            && let Some(accent) = accent
        {
            colors = colors.with_accent(accent);
        }
        if more_contrast {
            colors.with_more_contrast()
        } else {
            colors
        }
    }

    pub fn colors_of(&self, id: ThemeId, dark: bool) -> Colors {
        colors_of(id, dark, self.desktop.as_ref(), &self.themes)
    }

    pub fn themes(&self) -> Vec<ThemeId> {
        let mut choices = Preset::ALL.map(ThemeId::Preset).to_vec();
        if self.desktop.is_some() {
            choices.push(ThemeId::Omarchy);
        }
        choices.extend(self.themes.iter().map(|t| ThemeId::Custom(t.id)));
        choices
    }

    pub fn theme_name(&self, id: ThemeId) -> String {
        match id {
            ThemeId::Preset(preset) => preset.name().to_owned(),
            ThemeId::Omarchy => "Omarchy".into(),
            ThemeId::Custom(id) => self
                .themes
                .iter()
                .find(|t| t.id == id)
                .map_or_else(|| Preset::Default.name().into(), |t| t.name.clone()),
        }
    }

    pub fn editor(&self, name: &str, base: ThemeId) -> ThemeEditor {
        ThemeEditor::new(
            name,
            base,
            &self.colors_of(base, false),
            &self.colors_of(base, true),
        )
    }

    pub fn edit(&self, id: u64) -> Option<ThemeEditor> {
        let theme = self.themes.iter().find(|t| t.id == id)?;
        let mut editor = self.editor(&theme.name, ThemeId::Custom(id));
        editor.hand_set.clone_from(&theme.hand_set);
        editor.editing = Some(id);
        Some(editor)
    }

    pub fn duplicate(&self, id: ThemeId) -> ThemeEditor {
        let name = localized(["{name} copy", "{name} (Kopie)", "{name} (copie)"])
            .replace("{name}", &self.theme_name(id));
        let mut editor = self.editor(&name, id);
        if let ThemeId::Custom(id) = id
            && let Some(theme) = self.themes.iter().find(|t| t.id == id)
        {
            editor.hand_set.clone_from(&theme.hand_set);
        }
        editor
    }

    pub fn save_editor(&mut self, editor: &ThemeEditor) -> bool {
        let name = editor.name.text.trim();
        let (Some(light), Some(dark)) = (
            editor.colors(EditMode::Light),
            editor.colors(EditMode::Dark),
        ) else {
            return false;
        };
        if name.is_empty() {
            return false;
        }
        let id = match editor.editing {
            Some(id) => id,
            None => {
                let Some(next) = self
                    .themes
                    .iter()
                    .map(|t| t.id)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                else {
                    return false;
                };
                next
            }
        };
        let updated = CustomTheme {
            id,
            name: name.into(),
            light,
            dark,
            hand_set: editor.hand_set.clone(),
        };
        if editor.editing.is_some() {
            let Some(theme) = self.themes.iter_mut().find(|t| t.id == id) else {
                return false;
            };
            *theme = updated;
        } else {
            self.themes.push(updated);
            self.light_theme = ThemeId::Custom(id);
            self.dark_theme = ThemeId::Custom(id);
        }
        true
    }

    pub fn delete(&mut self, id: u64) {
        self.themes.retain(|t| t.id != id);
        for choice in [&mut self.light_theme, &mut self.dark_theme] {
            if *choice == ThemeId::Custom(id) {
                *choice = ThemeId::default();
            }
        }
    }
}

#[cfg(test)]
mod tests;
