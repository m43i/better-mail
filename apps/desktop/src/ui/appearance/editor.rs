use super::*;
use crate::{
    i18n::Label,
    themes::{EditMode, ThemeEditor, ThemeField},
};

pub(super) fn view(s: &State, editor: &ThemeEditor, p: Palette, width: f32) -> El {
    let title = if editor.editing.is_some() {
        tr(["Edit theme", "Design bearbeiten", "Modifier le thème"])
    } else {
        tr(["New theme", "Neues Design", "Nouveau thème"])
    };
    let titlebar = label(title, HEADING, p.ink);
    if editor.confirm_delete {
        return col()
            .w_full()
            .gap(14.)
            .child(titlebar)
            .child(label(
                tr([
                    "Delete this theme?",
                    "Dieses Design löschen?",
                    "Supprimer ce thème ?",
                ]),
                NAV_ON,
                p.ink,
            ))
            .child(label(&editor.name.text, NAV, p.muted).wrap())
            .child(
                row()
                    .gap(6.)
                    .child(button(p, "theme-keep", Label::Cancel, false, |s| {
                        if let Some(e) = &mut s.theme_editor {
                            e.confirm_delete = false;
                        }
                    }))
                    .child(button(
                        p,
                        "theme-confirm-delete",
                        Label::Delete,
                        true,
                        State::delete_custom_theme,
                    )),
            );
    }

    let name = tr(["Theme name", "Designname", "Nom du thème"]);
    let name_field = form_input(&editor.name, p, "theme-name", name)
        .on_edit(|s: &mut State| s.theme_input(ThemeField::Name))
        .on_submit(|s: &mut State, _| s.save_theme_draft());
    let based = tr(["Based on", "Vorlage", "Thème de base"]);
    let mut base = col().w_full().gap(4.).child(
        press(
            row()
                .w_full()
                .h(38.)
                .px(10.)
                .center_y()
                .radius(7.)
                .fill(p.card)
                .border(1., p.line)
                .child(
                    label(s.appearance.theme_name(editor.base), NAV, p.ink)
                        .min_w(0.)
                        .grow(1.)
                        .truncate(),
                )
                .child(icon(&DOWN, 14.).color(p.muted)),
            "theme-base",
            based,
            |s| {
                if let Some(e) = &mut s.theme_editor {
                    e.base_open = !e.base_open;
                }
            },
        )
        .expanded(editor.base_open),
    );
    if editor.base_open {
        let mut options = col()
            .w_full()
            .padding(3.)
            .radius(7.)
            .fill(p.card)
            .border(1., p.line);
        for id in s.appearance.themes() {
            let name = s.appearance.theme_name(id);
            let selected = id == editor.base;
            options = options.child(
                press(
                    row()
                        .w_full()
                        .h(30.)
                        .center_y()
                        .px(7.)
                        .radius(5.)
                        .fill(if selected { p.selected } else { p.card })
                        .hover(p.hover)
                        .child(label(&name, NAV, p.ink)),
                    format!("theme-base-{}", id.id()),
                    &name,
                    move |s| {
                        if let Some(e) = &mut s.theme_editor {
                            e.fill(
                                id,
                                &s.appearance.colors_of(id, false),
                                &s.appearance.colors_of(id, true),
                            );
                            e.base_open = false;
                        }
                    },
                )
                .role("radio")
                .checked(selected),
            );
        }
        base = base.child(options);
    }
    let identity = if width >= 480. {
        row()
            .w_full()
            .gap(12.)
            .child(form_row(p, name, name_field).w(0.).min_w(0.).grow(1.))
            .child(form_row(p, based, base).w(0.).min_w(0.).grow(1.))
    } else {
        col()
            .w_full()
            .gap(10.)
            .child(form_row(p, name, name_field))
            .child(form_row(p, based, base))
    };
    let mut content = col()
        .key("theme-editor")
        .w_full()
        .min_w(0.)
        .gap(14.)
        .child(titlebar)
        .child(identity);
    let roles: &[Role] = if editor.advanced {
        &Role::ALL
    } else {
        &Role::BASIC
    };
    let mut colors = col().w_full().gap(5.);
    for role in roles {
        colors = colors.child(color_row(editor, *role, p));
    }
    let fields = col()
        .w_full()
        .min_w(0.)
        .gap(12.)
        .child(palette_mode(editor.mode, p))
        .child(colors)
        .child(toggle(
            p,
            "theme-advanced",
            tr(["Advanced colors", "Erweiterte Farben", "Couleurs avancées"]),
            editor.advanced,
            |s| {
                if let Some(e) = &mut s.theme_editor {
                    e.advanced = !e.advanced;
                }
            },
        ));
    let palette = if width >= 620. {
        let colors = editor
            .colors(editor.mode)
            .unwrap_or_else(|| s.appearance.colors_of(editor.base, editor.mode.dark()));
        row()
            .w_full()
            .gap(20.)
            .child(fields.w(0.).grow(1.))
            .child(preview::mail_sample(&colors, p).w(0.).grow(0.85))
    } else {
        fields
    };
    content = content.child(palette).child(css_section(editor, p));
    if let Some(mode) = editor.unreadable() {
        let message = tr([
            "Enter a valid color in every field",
            "In jedem Feld eine gültige Farbe eingeben",
            "Saisissez une couleur valide dans chaque champ",
        ]);
        let mode = if mode.dark() { Mode::Dark } else { Mode::Light };
        content =
            content.child(label(format!("{} · {message}", mode.label()), META, p.muted).wrap());
    }
    let mut footer = row().w_full().gap(6.).center_y();
    if editor.editing.is_some() {
        footer = footer.child(action(
            p,
            "theme-delete",
            Label::Delete.get(),
            &TRASH,
            |s| {
                if let Some(e) = &mut s.theme_editor {
                    e.confirm_delete = true;
                }
            },
        ));
    }
    content.child(
        footer
            .child(el().grow(1.))
            .child(button(p, "theme-cancel", Label::Cancel, false, |s| {
                s.theme_editor = None
            }))
            .child(
                button(p, "theme-save", Label::Save, true, State::save_theme_draft)
                    .disabled(!editor.valid())
                    .opacity(if editor.valid() { 1. } else { 0.5 }),
            ),
    )
}

fn palette_mode(mode: EditMode, p: Palette) -> El {
    let mut bar = segments(p, "Palette");
    for (edit, mode_name, glyph, key) in [
        (EditMode::Light, Mode::Light, &SUN, "light"),
        (EditMode::Dark, Mode::Dark, &MOON, "dark"),
    ] {
        bar = bar.child(segment(
            p,
            &format!("theme-mode-{key}"),
            mode_name.label(),
            glyph,
            mode == edit,
            move |s| {
                if let Some(editor) = &mut s.theme_editor {
                    editor.mode = edit;
                }
            },
        ));
    }
    bar
}

fn color_row(editor: &ThemeEditor, role: Role, p: Palette) -> El {
    let Some(edit) = editor.field(editor.mode, role) else {
        return el();
    };
    let color = editor.color(editor.mode, role);
    let status = if color.is_some() {
        p.line
    } else {
        rune::oklch(0.65, 0.17, 25.)
    };
    let field = styled_form_input(
        edit,
        p,
        &format!("theme-color-{}", role.token()),
        "#rrggbb",
        META.mono().lh(18.),
        32.,
    )
    .label(role.label())
    .w(105.)
    .px(7.)
    .border(1., status)
    .on_edit(move |s: &mut State| s.theme_input(ThemeField::Color(role)))
    .on_input_change(move |s: &mut State, _| {
        if let Some(e) = &mut s.theme_editor {
            e.typed(role);
        }
    });
    row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(
            el().size(22., 22.)
                .radius(6.)
                .fill(color.unwrap_or(Color::TRANSPARENT))
                .border(1., status),
        )
        .child(label(role.label(), NAV, p.ink).grow(1.).min_w(0.).wrap())
        .child(field)
}

fn css_section(editor: &ThemeEditor, p: Palette) -> El {
    let title = tr([
        "Paste theme CSS",
        "Design-CSS einfügen",
        "Coller le CSS d’un thème",
    ]);
    let toggle = press(
        row()
            .w_full()
            .h(33.)
            .gap(6.)
            .center_y()
            .child(icon(if editor.css_open { &DOWN } else { &ARROW }, 14.).color(p.muted))
            .child(label(title, NAV_ON, p.ink)),
        "theme-css-toggle",
        title,
        |s| {
            if let Some(e) = &mut s.theme_editor {
                e.css_open = !e.css_open;
            }
        },
    )
    .expanded(editor.css_open);
    if !editor.css_open {
        return toggle;
    }
    let input = rune::text_input(&editor.css, META.mono())
        .key("theme-css")
        .label(title)
        .w_full()
        .min_w(0.)
        .min_h(86.)
        .wrap_anywhere()
        .padding(8.)
        .placeholder(":root {\n  --primary: #8866aa;\n}", p.muted)
        .color(p.ink)
        .caret(p.ink, p.selected)
        .on_edit(|s: &mut State| s.theme_input(ThemeField::Css))
        .on_input_change(|s: &mut State, _| {
            if let Some(e) = &mut s.theme_editor {
                e.css_applied = None;
            }
        });
    let field = scroll(
        col()
            .key("theme-css-scroll")
            .w_full()
            .h(92.)
            .fill(p.bg)
            .radius(7.)
            .border(1., p.line)
            .child(input),
    );
    let apply = tr(["Apply CSS", "CSS anwenden", "Appliquer le CSS"]);
    let mut footer = row().w_full().gap(6.).center_y();
    if let Some(count) = editor.css_applied {
        let msg = if count == 0 {
            tr([
                "No matching color tokens",
                "Keine passenden Farbvariablen",
                "Aucune variable de couleur reconnue",
            ])
            .to_owned()
        } else {
            format!(
                "{} · {count}",
                tr(["Applied colors", "Angewandte Farben", "Couleurs appliquées"])
            )
        };
        footer = footer.child(
            label(msg, META, p.muted)
                .key("theme-css-result")
                .min_w(0.)
                .grow(1.)
                .wrap(),
        );
    } else {
        footer = footer.child(el().grow(1.));
    }
    footer = footer.child(
        press(
            row()
                .h(30.)
                .center()
                .px(9.)
                .radius(6.)
                .fill(p.card)
                .border(1., p.line)
                .child(label(apply, META, p.ink)),
            "theme-css-apply",
            apply,
            State::apply_theme_css,
        )
        .disabled(editor.css.text.trim().is_empty()),
    );
    col()
        .w_full()
        .gap(5.)
        .child(toggle)
        .child(field)
        .child(footer)
}
