use super::pages::{card, group, select_width};
use crate::{
    i18n::{Language, localized},
    state::State,
    ui::{
        components::{Palette, glyph},
        select::{Choice, Select},
    },
};
use rune::El;

glyph!(
    LANGUAGE,
    "M3 5h12 M9 3v2 M12 5c-1 5-4 8-8 10 M5 8c1 2 3 4 6 6 M12 21l4.5-11L21 21 M14 17h5"
);

fn native_name(language: Language) -> &'static str {
    match language {
        Language::System => localized(["System default", "Wie das System", "Langue du système"]),
        Language::English => "English",
        Language::German => "Deutsch",
        Language::French => "Français",
    }
}

pub(super) fn view(s: &State, p: Palette) -> El {
    const KEY: &str = "settings-language";
    let title = localized(["Language", "Sprache", "Langue"]);
    let selected = s.appearance.language;
    let chooser = select_width(
        group(p).padding(3.).child(
            Select::new(KEY, title)
                .choices(
                    [
                        (Language::System, "system"),
                        (Language::English, "en"),
                        (Language::German, "de"),
                        (Language::French, "fr"),
                    ]
                    .map(|(language, key)| {
                        let key = format!("{KEY}-{key}");
                        Choice::new(key, native_name(language), selected == language, move |s| {
                            s.update_look(|prefs| prefs.language = language);
                            s.appearance.language.activate();
                            s.restore_unread_indicator();
                            if let Some(tray) = &s.tray {
                                tray.set_menu(crate::tray::menu());
                            }
                        })
                    }),
                )
                .view(s, p),
        ),
    );
    let description = localized([
        "The language of the app. Messages appear as they were sent.",
        "Die Sprache der App. Nachrichten erscheinen so, wie sie gesendet wurden.",
        "La langue de l’application. Les messages s’affichent tels qu’ils ont été envoyés.",
    ]);
    card(p, &LANGUAGE, title, Some(description), None).child(chooser)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{i18n::Label, settings::Tab};
    use rune::{Env, Runtime};
    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).expect(key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..18 {
            rt.frame(1. / 60.);
        }
    }

    #[test]
    fn changing_language_updates_the_open_window_theme_editor_and_calendar() {
        let mut state = State::default();
        crate::scenes::mailbox(&mut state);
        state.calendar.date = chrono::NaiveDate::from_ymd_opt(2026, 3, 13).unwrap();
        state.appearance.language = Language::English;
        state.open_settings();
        state.settings.tab = Tab::General;
        let mut rt = Runtime::new(state, crate::ui::view, (1180., 950.), Env::new(true, 1.));
        for _ in 0..18 {
            rt.frame(1. / 60.);
        }
        click(&mut rt, "settings-language");
        click(&mut rt, "settings-language-de");
        assert_eq!(rt.state.appearance.language, Language::German);
        assert!(
            rt.accessibility_json()
                .to_string()
                .contains("Einstellungen")
        );
        click(&mut rt, "settings-appearance");
        click(&mut rt, "theme-default-duplicate");
        assert!(rt.accessibility_json().to_string().contains("Neues Design"));
        click(&mut rt, "settings-general");
        click(&mut rt, "settings-language");
        click(&mut rt, "settings-language-fr");
        assert_eq!(Label::Preferences.get(), "Réglages");
        click(&mut rt, "settings-close");
        click(&mut rt, "context-calendar");
        assert!(rt.accessibility_json().to_string().contains("mars 2026"));
    }

    #[test]
    fn independent_render_threads_keep_their_own_language() {
        Language::German.activate();
        let other = std::thread::spawn(|| {
            Language::French.activate();
            Label::CloseSettings.get()
        });
        assert_eq!(other.join().unwrap(), "Fermer les réglages");
        assert_eq!(Label::CloseSettings.get(), "Einstellungen schließen");
        Language::System.activate();
    }
}
