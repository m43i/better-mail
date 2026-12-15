use super::*;
use rune::row;
use std::cell::Cell;

thread_local! {
    static CARET: Cell<Option<[f32;4]>> = const { Cell::new(None) };
}

fn measured_view(state: &State, cx: &mut rune::Cx<State>) -> rune::El {
    CARET.set(cx.caret("setup-email"));
    view(state, cx)
}

#[test]
fn setup_field_centers_the_edit_line_and_keeps_its_inset_at_multiple_scales() {
    for scale in [1., 1.25, 2.] {
        let mut rt = Runtime::new(
            State::default(),
            measured_view,
            (375., 670.),
            Env::new(true, scale),
        );
        rt.frame(0.);
        press(&mut rt, "setup-email");
        let ([x, y, _, height], _) = rt.presented("setup-email").unwrap();
        let [caret_x, caret_y, _, caret_height] = CARET.get().expect("focused email caret");
        assert!(
            (11. ..=15.).contains(&(caret_x - x)),
            "left inset {} at {scale}x",
            caret_x - x
        );
        let top = caret_y - y;
        let bottom = y + height - caret_y - caret_height;
        assert!(
            top >= 6. && bottom >= 6. && (top - bottom).abs() <= 4.,
            "top {top}, bottom {bottom}, height {height} at {scale}x"
        );
    }
}

#[test]
fn the_search_padding_focuses_the_edit_and_centers_the_typed_line() {
    fn search_view(s: &State, cx: &mut rune::Cx<State>) -> rune::El {
        CARET.set(cx.caret("search"));
        view(s, cx)
    }
    for (width, scale) in [(375., 1.25), (1180., 1.)] {
        let mut state = State::default();
        crate::scenes::mailbox(&mut state);
        state.selected = None;
        let mut rt = Runtime::new(state, search_view, (width, 700.), Env::new(true, scale));
        rt.frame(0.);
        for _ in 0..5 {
            rt.frame(1. / 60.);
        }
        let ([x, y, _, h], _) = rt.presented("mail-search-bar").unwrap();
        rt.pointer_down(x + 35., y + 3.);
        rt.pointer_up(x + 35., y + 3.);
        for _ in 0..3 {
            rt.frame(1. / 60.);
        }
        assert!(
            CARET.get().is_some(),
            "top padding did not focus the editor at {width}px and {scale}x"
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Text("Winter".into()),
            mods: Default::default(),
        });
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
        assert_eq!(rt.state.search.text, "Winter");
        let [_, caret_y, _, caret_h] = CARET.get().unwrap();
        let top = caret_y - y;
        let bottom = y + h - caret_y - caret_h;
        assert!(
            top >= 6. && bottom >= 6. && (bottom - top).abs() <= 4.,
            "top {top}, bottom {bottom} at {scale}x"
        );
    }
}

/// Sample painted glyphs inside the native field. Its focus ring, border and the blinking
/// one-pixel caret are excluded, so this also checks a placeholder or value after blur.
fn ink_insets(rt: &mut Runtime<State>, key: &str, scale: f32) -> (f32, f32) {
    use rune::render::cpu_boot::{Scene, Target, fill_masks, paint};
    fill_masks(&mut rt.text.atlas, 1);
    let [x, y, w, h] = rt.presented(key).unwrap().0;
    let width = (rt.viewport.0 * scale).round() as u32;
    let height = (rt.viewport.1 * scale).round() as u32;
    let scene = Scene::new(
        &rt.instances,
        &rt.text.atlas,
        &rt.images,
        (width, height),
        rt.clear_color(),
    );
    let mut pixels = vec![0; (width * height * 4) as usize];
    paint(&scene, &mut Target::new(&mut pixels, width, height), 1).unwrap();
    let px = |value: f32| (value * scale).round() as usize;
    let interior = px(x + 4.)..px(x + w - 4.);
    let background = pixels[(px(y + 4.) * width as usize + px(x + w / 2.)) * 4 + 1];
    let mut ink = (px(y + 2.)..px(y + h - 2.)).filter(|row| {
        interior
            .clone()
            .filter(|col| {
                let at = (row * width as usize + col) * 4;
                pixels[at + 1].abs_diff(background) > 25
            })
            .count()
            > px(3.)
    });
    let first = ink.next().expect("visible glyphs");
    let last = ink.next_back().unwrap_or(first);
    (
        (first - px(y)) as f32 / scale,
        (px(y + h) - last - 1) as f32 / scale,
    )
}

#[test]
fn glyphs_center_in_a_tall_form_row_before_during_and_after_editing() {
    fn probe(s: &State, _: &mut rune::Cx<State>) -> rune::El {
        let p = Palette::from_colors(&s.appearance.colors(true, None, false));
        col().fill(p.bg).padding(10.).child(
            row().h(60.).items_stretch().child(
                form_input(&s.search, p, "probe", "you@example.org")
                    .on_edit(|s: &mut State| &mut s.search),
            ),
        )
    }
    for scale in [1., 1.25, 2.] {
        let mut rt = Runtime::new(State::default(), probe, (250., 100.), Env::new(true, scale));
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.frame(0.);
        for phase in ["placeholder", "focused value", "unfocused value"] {
            match phase {
                "focused value" => {
                    press(&mut rt, "probe");
                    rt.key(rune::KeyEvent {
                        key: rune::Key::Text("Design sync".into()),
                        mods: Default::default(),
                    });
                }
                "unfocused value" => rt.update(|_, tx| tx.blur()),
                _ => {}
            }
            rt.frame(1. / 60.);
            assert_eq!(rt.state.search.text.is_empty(), phase == "placeholder");
            let focused = rt
                .elements()
                .into_iter()
                .any(|e| e.focused && e.key.as_deref() == Some("probe"));
            assert_eq!(focused, phase == "focused value");
            let (top, bottom) = ink_insets(&mut rt, "probe", scale);
            assert!(
                (top - bottom).abs() <= 4.,
                "{phase} at {scale}×: top {top}, bottom {bottom}"
            );
        }
    }
}

#[test]
fn the_composer_paints_centered_recipient_and_subject_glyphs_after_focus_moves() {
    for scale in [1., 1.25, 2.] {
        let mut state = State::default();
        crate::scenes::compose(&mut state);
        let mut rt = Runtime::new(state, view, (1180., 760.), Env::new(true, scale));
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.frame(0.);
        for focus in ["to", "subject"] {
            press(&mut rt, focus);
            assert!(
                rt.elements()
                    .into_iter()
                    .any(|e| e.focused && e.key.as_deref() == Some(focus))
            );
            for key in ["to", "subject"] {
                let (top, bottom) = ink_insets(&mut rt, key, scale);
                assert!(
                    top >= 7. && bottom >= 7. && (top - bottom).abs() <= 4.,
                    "{key} with focus on {focus} at {scale}×: top {top}, bottom {bottom}"
                );
            }
        }
    }
}
