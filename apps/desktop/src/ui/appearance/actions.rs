use super::*;
use crate::themes::{Appearance, ThemeField};
use rune::TextEdit;
use std::path::Path;

impl State {
    /// Opens the theme editor in place of the theme library, remembering where the library was
    /// scrolled so closing the editor returns there.
    pub(in crate::ui) fn open_theme_editor(&mut self, editor: crate::themes::ThemeEditor) {
        self.settings.library_offset = self.settings.scrolled.get();
        self.theme_editor = Some(editor);
    }

    pub(in crate::ui) fn update_look(&mut self, update: impl FnOnce(&mut Appearance)) {
        let mut next = self.appearance.clone();
        update(&mut next);
        self.commit_look(next);
    }

    fn commit_look(&mut self, next: Appearance) -> bool {
        if self.handle.is_some()
            && let Err(error) = next.save()
        {
            self.notice = format!(
                "{} · {error}",
                tr([
                    "Could not save preferences",
                    "Einstellungen konnten nicht gespeichert werden",
                    "Impossible d’enregistrer les réglages"
                ])
            );
            return false;
        }
        self.appearance = next;
        true
    }

    pub(super) fn theme_input(&mut self, field: ThemeField) -> &mut TextEdit {
        self.theme_editor
            .as_mut()
            .and_then(|e| e.field_mut(field))
            .expect("mounted theme editor owns an input for every role")
    }

    pub(super) fn save_theme_draft(&mut self) {
        let Some(editor) = self.theme_editor.take() else {
            return;
        };
        let mut next = self.appearance.clone();
        if !next.save_editor(&editor) || !self.commit_look(next) {
            self.theme_editor = Some(editor);
        }
    }

    pub(super) fn delete_custom_theme(&mut self) {
        let Some(id) = self
            .theme_editor
            .as_ref()
            .filter(|e| e.confirm_delete)
            .and_then(|e| e.editing)
        else {
            return;
        };
        let mut next = self.appearance.clone();
        next.delete(id);
        if self.commit_look(next) {
            self.theme_editor = None;
        }
    }

    pub(super) fn apply_theme_css(&mut self) {
        if let Some(editor) = &mut self.theme_editor {
            editor.apply_css(
                &self.appearance.colors_of(editor.base, false),
                &self.appearance.colors_of(editor.base, true),
            );
        }
    }

    pub(super) fn choose_theme_file(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("CSS", &["css"])
                .pick_file()
            else {
                return;
            };
            let result = read_css_file(&path);
            handle.update(move |s, _| match result {
                Ok((name, css))
                    if s.settings.origin.is_some()
                        && s.settings.tab == crate::settings::Tab::Appearance
                        && s.theme_editor.is_none() =>
                {
                    s.import_theme_css(&name, &css)
                }
                Ok(_) => {}
                Err(error) => {
                    s.notice = format!(
                        "{} · {error}",
                        tr([
                            "Could not read CSS file",
                            "CSS-Datei konnte nicht gelesen werden",
                            "Impossible de lire le fichier CSS"
                        ])
                    )
                }
            });
        });
    }

    pub(super) fn import_theme_css(&mut self, name: &str, css: &str) {
        let mut editor = self.appearance.editor(name, ThemeId::default());
        editor.css_open = true;
        editor.css = TextEdit::new(css);
        self.open_theme_editor(editor);
        self.apply_theme_css();
    }
}

pub(super) fn read_css_file(path: &Path) -> std::io::Result<(String, String)> {
    let name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("CSS")
        .to_owned();
    Ok((name, std::fs::read_to_string(path)?))
}
