// Preview layout adapted from Better Matrix (MIT). See ../../themes/LICENSE.
use super::*;
use crate::i18n::Label;

/// A readable sample for checking the draft's text, selected row, background and accent together.
pub(super) fn mail_sample(c: &Colors, p: Palette) -> El {
    let sample = tr(["Preview", "Vorschau", "Aperçu"]);
    let mut messages = col().w_full().fill(c[Role::Background]).child(
        row()
            .w_full()
            .center_y()
            .gap(7.)
            .padding(10.)
            .fill(c[Role::Sidebar])
            .child(icon(&INBOX, 16.).color(c[Role::SidebarTextMuted]))
            .child(
                label(Label::Inbox.get(), NAV_ON, c[Role::SidebarText])
                    .min_w(0.)
                    .truncate(),
            ),
    );
    let sample_rows = [
        (
            "Avery Lane",
            tr([
                "Lunch on Friday?",
                "Mittagessen am Freitag?",
                "Déjeuner vendredi ?",
            ]),
        ),
        (
            "Studio North",
            tr(["New proofs", "Neue Entwürfe", "Nouvelles épreuves"]),
        ),
    ];
    for (index, (sender, subject)) in sample_rows.into_iter().enumerate() {
        let (bg, title, detail) = if index == 0 {
            (
                c[Role::SidebarSelected],
                c[Role::SidebarSelectedText],
                c[Role::SidebarSelectedText].alpha(0.82),
            )
        } else {
            (c[Role::Background], c[Role::Text], c[Role::TextMuted])
        };
        messages = messages.child(
            row()
                .w_full()
                .gap(8.)
                .padding(10.)
                .center_y()
                .fill(bg)
                .child(dot(
                    if index == 0 {
                        c[Role::Accent]
                    } else {
                        Color::TRANSPARENT
                    },
                    6.,
                ))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(3.)
                        .child(label(sender, NAV_ON, title).truncate())
                        .child(label(subject, META, detail).truncate()),
                ),
        );
    }
    col()
        .min_w(0.)
        .gap(6.)
        .child(label(sample, META, p.muted))
        .child(
            messages
                .radius(7.)
                .clip_rounded(7.)
                .border(1., c[Role::Divider]),
        )
}

pub(super) fn modes(s: &State, p: Palette, available: f32, title: &str) -> El {
    const GAP: f32 = 12.;
    let columns = ((available + GAP) / 128.).floor().clamp(1., 3.) as usize;
    let card_width = ((available - (columns - 1) as f32 * GAP) / columns as f32).min(254.);
    let art_width = card_width * 234. / 252.;
    let art_height = art_width * 118. / 234.;
    let light = s.appearance.colors_of(s.appearance.light_theme, false);
    let dark = s.appearance.colors_of(s.appearance.dark_theme, true);
    let mut modes = col()
        .key("appearance-mode")
        .w_full()
        .gap(GAP)
        .role("radiogroup")
        .label(title);
    for chunk in Mode::ALL.chunks(columns) {
        let mut line = row().w_full().gap(GAP);
        for &mode in chunk {
            let key = match mode {
                Mode::System => "system",
                Mode::Light => "light",
                Mode::Dark => "dark",
            };
            let name = match mode {
                Mode::System => tr(["System", "Wie das System", "Système"]),
                _ => mode.label(),
            };
            let art = match mode {
                Mode::Light => thumbnail(&light, art_width),
                Mode::Dark => thumbnail(&dark, art_width),
                Mode::System => el()
                    .size(art_width, art_height)
                    .child(thumbnail(&light, art_width))
                    .child(
                        el().key("appearance-system-dark-half")
                            .absolute(art_width / 2., 0.)
                            .size(art_width / 2., art_height)
                            .clip_rounded(0.)
                            .child(thumbnail(&dark, art_width).absolute(-art_width / 2., 0.)),
                    ),
            }
            .key(format!("appearance-preview-{key}"))
            .radius(7.)
            .clip_rounded(7.);
            let active = s.appearance.mode == mode;
            let name_style = if card_width < 160. {
                META
            } else if active {
                NAV_ON
            } else {
                NAV
            };
            line = line.child(
                press(
                    col()
                        .size(card_width, card_width / 1.49)
                        .items_center()
                        .pt(card_width * 0.036)
                        .radius(11.)
                        .fill(p.card)
                        .border(
                            if active { 2. } else { 1. },
                            if active { p.accent } else { p.line },
                        )
                        .hover(p.hover)
                        .child(art)
                        .child(row().w_full().grow(1.).center().child(label(
                            name,
                            name_style,
                            if active { p.ink } else { p.muted },
                        ))),
                    format!("appearance-{key}"),
                    name,
                    move |s| s.update_look(|a| a.mode = mode),
                )
                .role("radio")
                .checked(active)
                .focus_ring(2., 1., p.accent),
            );
        }
        modes = modes.child(line);
    }
    modes
}

/// All coordinates share a 234 × 118 design space. A narrow or wide card scales
/// the sidebar, message, floating card and composer by exactly the same factor.
fn thumbnail(c: &Colors, width: f32) -> El {
    let factor = width / 234.;
    let rect = |x: f32, y: f32, w: f32, h: f32, r: f32, color: Color| {
        el().absolute(x * factor, y * factor)
            .size(w * factor, h * factor)
            .radius(r * factor)
            .fill(color)
    };
    let mut window = el()
        .size(width, 118. * factor)
        .fill(c[Role::Background])
        .child(rect(0., 0., 51., 118., 0., c[Role::Sidebar]))
        .child(rect(50., 0., 1., 118., 0., c[Role::SidebarDivider]));
    for (y, width, role) in [
        (7., 37., Role::SidebarSelected),
        (22., 30., Role::SidebarTextMuted),
        (34., 22., Role::SidebarTextMuted),
    ] {
        window = window.child(rect(
            7.,
            y,
            width,
            if y == 7. { 9. } else { 6. },
            4.,
            c[role].alpha(0.65),
        ));
    }
    for (y, width, role) in [
        (10., 30., Role::TextMuted),
        (24., 56., Role::Text),
        (38., 42., Role::TextMuted),
    ] {
        window = window.child(rect(61., y, width, 7., 3.5, c[role].alpha(0.58)));
    }
    window = window
        .child(rect(176., 10., 48., 48., 7., c[Role::Surface]).border(factor, c[Role::Divider]));
    for (y, role) in [
        (18., Role::Success),
        (31., Role::Accent),
        (44., Role::Warning),
    ] {
        window = window
            .child(rect(183., y, 5., 5., 2.5, c[role]))
            .child(rect(
                193.,
                y - 1.,
                24.,
                7.,
                3.5,
                c[Role::TextMuted].alpha(0.5),
            ));
    }
    window
        .child(rect(61., 89., 163., 20., 10., c[Role::Background]).border(factor, c[Role::Divider]))
        .child(rect(
            67.,
            95.5,
            40.,
            7.,
            3.5,
            c[Role::TextMuted].alpha(0.42),
        ))
        .child(rect(206., 93., 12., 12., 6., c[Role::Accent]))
}
