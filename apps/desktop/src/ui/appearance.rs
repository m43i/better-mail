mod actions;
mod editor;
mod preview;
#[cfg(test)]
mod tests;

use super::components::*;
use crate::{
    i18n::localized as tr,
    state::State,
    themes::{Colors, Mode, Role, ThemeId},
};
use rune::{Color, El, Icon, col, el, icon, row};

glyph!(COPY, "M8 8h12v13H8z M5 16H3V3h12v2");
glyph!(
    SUN,
    "M15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0 M12 1v3 M12 20v3 M1 12h3 M20 12h3 M4 4l2 2 M18 18l2 2 M4 20l2-2 M18 6l2-2"
);
glyph!(MOON, "M20 14A8 8 0 0 1 10 4a8.5 8.5 0 1 0 10 10");

pub(super) fn view(s: &State, p: Palette, width: f32) -> El {
    if let Some(editor) = &s.theme_editor {
        return editor::view(s, editor, p, width);
    }
    let mode_label = tr(["Color mode", "Farbmodus", "Mode de couleur"]);
    let available = width.min(784.);
    let modes = preview::modes(s, p, available, mode_label);
    let import = tr(["Import theme", "Design importieren", "Importer un thème"]);
    let create = tr(["Create theme", "Design erstellen", "Créer un thème"]);
    let library_header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(label(tr(["Themes", "Designs", "Thèmes"]), HEADING, p.ink).grow(1.))
        .child(press(
            row()
                .h(32.)
                .center()
                .px(10.)
                .radius(7.)
                .border(1., p.line)
                .hover(p.hover)
                .child(label(import, NAV_ON, p.ink)),
            "theme-import",
            import,
            State::choose_theme_file,
        ));
    let cols = (((available + 12.) / 182.).floor() as usize).clamp(1, 3);
    let ids = s.appearance.themes();
    let mut tiles: Vec<El> = ids.iter().map(|id| theme_card(s, p, *id, &ids)).collect();
    tiles.push(press(
        col()
            .min_h(125.)
            .center()
            .gap(7.)
            .padding(10.)
            .radius(11.)
            .border(1.5, p.rule)
            .border_dash(5., 4.)
            .hover(p.hover)
            .child(icon(&PEN, 19.).color(p.muted))
            .child(label(create, NAV_ON, p.ink)),
        "theme-create",
        create,
        |s| s.open_theme_editor(s.appearance.editor("", ThemeId::default())),
    ));
    let mut library = col().w_full().gap(12.);
    let mut cards = tiles.into_iter().peekable();
    while cards.peek().is_some() {
        let mut line = row().w_full().gap(12.).items_stretch();
        for _ in 0..cols {
            line = line.child(cards.next().unwrap_or_else(el).w(0.).min_w(0.).grow(1.));
        }
        library = library.child(line);
    }
    let accent = tr([
        "Use system accent color",
        "Akzentfarbe des Systems verwenden",
        "Utiliser la couleur d’accent du système",
    ]);
    let system_accent = toggle(
        p,
        "theme-system-accent",
        accent,
        s.appearance.system_accent,
        |s| {
            s.update_look(|a| a.system_accent = !a.system_accent);
        },
    );
    col()
        .key("appearance-settings")
        .on_mount(|s: &mut State, tx| {
            tx.scroll_to_instant("settings-scroll", 0., s.settings.library_offset);
        }).max_w(784.)
        .w_full()
        .min_w(0.)
        .gap(20.)
        .child(
            col()
                .w_full()
                .gap(9.)
                .child(label(mode_label, HEADING, p.ink))
                .child(modes),
        )
        .child(col().w_full().gap(9.).child(library_header).child(library))
        .child(col().w_full().gap(2.).child(system_accent)
            .child(label(tr(["The default theme uses your system’s accent color when available.",
                "Das Standarddesign übernimmt die in den Systemeinstellungen gewählte Akzentfarbe, sofern es eine gibt.",
                "Le thème par défaut utilise la couleur d’accent du système lorsqu’elle est disponible."]),META,p.muted).wrap()))
}

fn theme_card(s: &State, p: Palette, id: ThemeId, available: &[ThemeId]) -> El {
    let key = id.id();
    let name = s.appearance.theme_name(id);
    let mut foot = row()
        .w_full()
        .gap(2.)
        .center_y()
        .child(label(&name, NAV_ON, p.ink).grow(1.).min_w(0.).truncate());
    if let ThemeId::Custom(custom) = id {
        let edit = tr(["Edit theme", "Design bearbeiten", "Modifier le thème"]);
        foot = foot.child(action(
            p,
            &format!("theme-{key}-edit"),
            &format!("{edit} · {name}"),
            &PEN,
            move |s| {
                if let Some(editor) = s.appearance.edit(custom) {
                    s.open_theme_editor(editor);
                }
            },
        ));
    }
    let duplicate = tr([
        "Duplicate theme",
        "Design duplizieren",
        "Dupliquer le thème",
    ]);
    foot = foot.child(action(
        p,
        &format!("theme-{key}-duplicate"),
        &format!("{duplicate} · {name}"),
        &COPY,
        move |s| s.open_theme_editor(s.appearance.duplicate(id)),
    ));
    let mut swatches = row().w_full().center().gap(12.);
    for dark in [false, true] {
        let colors = s.appearance.colors_of(id, dark);
        let mode = if dark { Mode::Dark } else { Mode::Light };
        let selected = if dark {
            s.appearance.dark_theme
        } else {
            s.appearance.light_theme
        };
        let on = selected == id || (id == ThemeId::default() && !available.contains(&selected));
        let bg = colors[Role::Background];
        let accent = colors[Role::Accent];
        let swatch = el()
            .size(52., 52.)
            .radius(26.)
            .fill(bg)
            .radial_gradient(
                [0.72, 0.24],
                39.,
                [(0., accent), (0.6, accent.alpha(0.48)), (1., bg.alpha(0.))],
            )
            .border(1., p.rule);
        let title = format!("{} · {}", name, mode.label());
        swatches = swatches.child(
            press(
                el().size(64., 64.)
                    .center()
                    .radius(32.)
                    .hover(p.hover)
                    .border(2., if on { p.accent } else { Color::TRANSPARENT })
                    .child(swatch)
                    .children(on.then(|| {
                        row()
                            .absolute(42., 42.)
                            .size(20., 20.)
                            .center()
                            .radius(10.)
                            .fill(p.card)
                            .border(1., p.line)
                            .child(icon(if dark { &MOON } else { &SUN }, 12.).color(p.ink))
                    })),
                format!("theme-{key}-{}", if dark { "dark" } else { "light" }),
                &title,
                move |s| {
                    s.update_look(|a| {
                        if dark {
                            a.dark_theme = id
                        } else {
                            a.light_theme = id
                        }
                    })
                },
            )
            .role("radio")
            .checked(on)
            .help(title),
        );
    }
    col()
        .key(format!("theme-{key}"))
        .min_h(125.)
        .padding(12.)
        .gap(8.)
        .fill(p.card)
        .border(1., p.rule)
        .radius(11.)
        .child(swatches)
        .child(foot)
}

fn segments(p: Palette, name: &str) -> El {
    row()
        .w_full()
        .h(35.)
        .padding(3.)
        .gap(2.)
        .center_y()
        .radius(8.)
        .fill(p.side)
        .border(1., p.line)
        .role("radiogroup")
        .label(name)
}

fn segment(
    p: Palette,
    key: &str,
    name: &str,
    glyph: &'static Icon,
    on: bool,
    f: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .w(0.)
            .min_w(0.)
            .grow(1.)
            .h_full()
            .center()
            .gap(5.)
            .radius(5.)
            .fill(if on { p.card } else { Color::TRANSPARENT })
            .border(1., if on { p.line } else { Color::TRANSPARENT })
            .hover(p.hover)
            .child(icon(glyph, 14.).color(if on { p.accent } else { p.muted }))
            .child(
                label(
                    name,
                    if on { NAV_ON } else { NAV },
                    if on { p.ink } else { p.muted },
                )
                .min_w(0.)
                .truncate(),
            ),
        key,
        name,
        f,
    )
    .role("radio")
    .checked(on)
    .focus_ring(2., 0., p.accent)
}

fn action(
    p: Palette,
    key: &str,
    name: &str,
    glyph: &'static Icon,
    f: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .size(29., 29.)
            .radius(6.)
            .center()
            .hover(p.hover)
            .child(icon(glyph, 15.).color(p.muted)),
        key,
        name,
        f,
    )
    .help(name)
    .focus_ring(2., 1., p.accent)
}

fn toggle(p: Palette, key: &str, title: &str, on: bool, f: impl Fn(&mut State) + 'static) -> El {
    press(
        row()
            .w_full()
            .gap(10.)
            .center_y()
            .py(5.)
            .child(label(title, NAV, p.ink).grow(1.).min_w(0.).wrap())
            .child(
                el().size(32., 19.)
                    .radius(10.)
                    .fill(if on { p.accent } else { p.line })
                    .child(dot(Color::WHITE, 13.).absolute(if on { 16. } else { 3. }, 3.)),
            ),
        key,
        title,
        f,
    )
    .role("switch")
    .checked(on)
}
