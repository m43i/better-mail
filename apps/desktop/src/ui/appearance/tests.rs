use super::*;
use crate::themes::{EditMode, Preset};
use rune::{Env, Key, KeyEvent, Runtime};

fn render(s: State, width: f32) -> Runtime<State> {
    let mut rt = Runtime::new(
        s,
        |s, cx| {
            let width = cx.layout_size("fixture").unwrap_or([575., 1250.])[0];
            col()
                .key("fixture")
                .w_full()
                .h_full()
                .child(view(
                    s,
                    Palette::from_colors(&s.appearance.colors(true, None, false)),
                    width,
                ))
                .children(crate::ui::select::floating())
        },
        (width, 1250.),
        Env::new(true, 1.),
    );
    settle(&mut rt);
    rt
}
fn settle(rt: &mut Runtime<State>) {
    for _ in 0..18 {
        rt.frame(1. / 60.);
    }
}
fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}
fn type_in(rt: &mut Runtime<State>, key: &str, value: &str) {
    click(rt, key);
    rt.key(KeyEvent {
        key: Key::Text(value.into()),
        mods: Default::default(),
    });
    settle(rt);
}

#[test]
fn narrow_gallery_chooses_independent_palettes_and_shows_all_three_modes() {
    let width = 266.;
    let mut rt = render(State::default(), width);
    click(&mut rt, "appearance-dark");
    assert_eq!(rt.state.appearance.mode, Mode::Dark);
    click(&mut rt, "theme-claude-light");
    assert_eq!(
        rt.state.appearance.light_theme,
        ThemeId::Preset(Preset::Claude)
    );
    assert_eq!(rt.state.appearance.dark_theme, ThemeId::default());
    let accent = rt.state.appearance.system_accent;
    click(&mut rt, "theme-system-accent");
    assert_ne!(rt.state.appearance.system_accent, accent);
}

#[test]
fn editing_and_duplicating_a_preset_keep_the_original_then_delete_the_copy() {
    let mut rt = render(State::default(), 575.);
    click(&mut rt, "theme-claude-duplicate");
    click(&mut rt, "theme-mode-dark");
    assert_eq!(rt.state.theme_editor.as_ref().unwrap().mode, EditMode::Dark);
    click(&mut rt, "theme-base");
    click(&mut rt, "theme-base-vercel");
    click(&mut rt, "theme-advanced");
    assert!(
        rt.find(&format!("theme-color-{}", Role::Danger.token()))
            .is_some()
    );
    click(&mut rt, "theme-advanced");
    click(&mut rt, "theme-save");
    let id = rt.state.appearance.themes[0].id;
    let key = ThemeId::Custom(id).id();
    click(&mut rt, &format!("theme-{key}-edit"));
    click(&mut rt, "theme-delete");
    click(&mut rt, "theme-keep");
    assert_eq!(rt.state.theme_editor.as_ref().unwrap().editing, Some(id));
    click(&mut rt, "theme-delete");
    click(&mut rt, "theme-confirm-delete");
    assert!(rt.state.appearance.themes.is_empty());
    assert_eq!(rt.state.appearance.dark_theme, ThemeId::default());
}

#[test]
fn css_from_a_file_or_text_updates_preview_and_saves_only_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Aubergine.css");
    std::fs::write(
        &path,
        ":root { --primary: #885599; } .dark { --primary: #6688cc; }",
    )
    .unwrap();
    let (name, css) = actions::read_css_file(&path).unwrap();
    let mut s = State::default();
    s.import_theme_css(&name, &css);
    let draft = s.theme_editor.as_ref().unwrap();
    assert_eq!(draft.name.text, "Aubergine");
    assert_eq!(draft.css_applied, Some(2));
    assert!(s.appearance.themes.is_empty());
    let mut rt = render(s, 266.);
    click(&mut rt, "theme-save");
    click(&mut rt, "theme-create");
    type_in(&mut rt, "theme-name", "Pine");
    click(&mut rt, "theme-css-toggle");
    type_in(&mut rt, "theme-css", ":root { --primary: #227755; }");
    click(&mut rt, "theme-css-apply");
    assert_eq!(rt.state.theme_editor.as_ref().unwrap().css_applied, Some(1));
    click(&mut rt, "theme-save");
    assert_eq!(rt.state.appearance.themes[1].name, "Pine");
}

#[test]
fn preview_cards_and_both_system_halves_keep_their_proportions_at_every_width() {
    for width in [266., 575., 784., 1520.] {
        let rt = render(State::default(), width);
        let mut reference: Option<(f32, f32)> = None;
        for key in ["system", "light", "dark"] {
            let outer = rt.presented(&format!("appearance-{key}")).unwrap().0;
            let art = rt
                .presented(&format!("appearance-preview-{key}"))
                .unwrap()
                .0;
            assert!(outer[0] >= -0.1 && outer[0] + outer[2] <= width + 1. && outer[2] <= 255.);
            assert!(
                (outer[2] / outer[3] - 1.49).abs() < 0.03,
                "{width} {key} {outer:?}"
            );
            assert!(
                (art[2] / art[3] - 234. / 118.).abs() < 0.03,
                "{width} {key} {art:?}"
            );
            if let Some((w, h)) = reference {
                assert!((art[2] - w).abs() < 1. && (art[3] - h).abs() < 1.);
            }
            reference = Some((art[2], art[3]));
            if key == "system" {
                let half = rt.presented("appearance-system-dark-half").unwrap().0;
                assert!(
                    (half[0] - art[0] - art[2] / 2.).abs() < 1.
                        && (half[2] * 2. - art[2]).abs() < 1.
                );
                assert!((half[3] - art[3]).abs() < 1.);
            }
        }
        let light = rt.presented("appearance-light").unwrap().0;
        let dark = rt.presented("appearance-dark").unwrap().0;
        if width < 300. {
            assert!(dark[1] > light[1]);
        } else {
            assert!((dark[1] - light[1]).abs() < 1.);
        }
    }
}
