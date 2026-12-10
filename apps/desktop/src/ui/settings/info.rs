use super::pages::{card, group};
use crate::i18n::{Label as L, localized};
use crate::state::State;
use crate::ui::components::*;
use rune::{Align, Cursor, El, Span, TextStyle, col, icon, row};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Inventory {
    components: Vec<Component>,
    texts: Vec<String>,
}

#[derive(Deserialize)]
struct Component {
    name: String,
    version: String,
    license: String,
    source: String,
    notices: Vec<Notice>,
}

#[derive(Deserialize)]
struct Notice {
    name: String,
    text: usize,
}

static INVENTORY: LazyLock<Result<Inventory, serde_json::Error>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../../assets/third-party.json")));

glyph!(
    PACKAGE,
    "M3 7l9-5 9 5v10l-9 5-9-5z M3 7l9 5 9-5 M12 12v10 M7 5l9 5"
);
glyph!(PREV, "M15 5l-7 7 7 7");

fn software_title() -> &'static str {
    localized([
        "Third-party software",
        "Software von Drittanbietern",
        "Logiciels tiers",
    ])
}

pub(super) fn view(s: &State, p: Palette) -> El {
    let Ok(data) = INVENTORY.as_ref() else {
        return label(
            localized([
                "The bundled license list could not be read.",
                "Die mitgelieferte Lizenzliste konnte nicht gelesen werden.",
                "Impossible de lire la liste des licences intégrée.",
            ]),
            NAV,
            p.danger,
        )
        .wrap();
    };
    if s.settings.show_licenses {
        if let Some(component) = s
            .settings
            .selected_license
            .and_then(|id| data.components.get(id))
        {
            return details(p, data, component);
        }
        return listing(s, p, data);
    }
    let title = software_title();
    let show_all = localized([
        "Show all {count}",
        "Alle {count} anzeigen",
        "Afficher les {count}",
    ])
    .replace("{count}", &data.components.len().to_string());
    let identity = row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(
            row()
                .size(44., 44.)
                .radius(10.)
                .center()
                .fill(p.selected)
                .child(icon(&MAIL, 26.).color(p.accent)),
        )
        .child(
            col()
                .min_w(0.)
                .gap(3.)
                .child(label("Better Mail", TextStyle::new(22., 650.), p.ink))
                .child(
                    label(
                        format!("Version {}", env!("CARGO_PKG_VERSION")),
                        NAV,
                        p.muted,
                    )
                    .key("app-version"),
                ),
        );
    let action = press(
        row()
            .w_full()
            .center()
            .min_h(40.)
            .px(12.)
            .radius(8.)
            .fill(p.card)
            .border(1., p.line)
            .hover(p.hover)
            .child(label(&show_all, NAV_ON, p.ink)),
        "info-licenses",
        &show_all,
        |s| s.settings.show_licenses = true,
    );
    let tile = card(
        p,
        &PACKAGE,
        title,
        Some(localized([
            "Libraries, fonts and artwork included in Better Mail, with their versions and licenses.",
            "Bibliotheken, Schriften und Grafiken in Better Mail mit ihren Versionen und Lizenzen.",
            "Bibliothèques, polices et illustrations de Better Mail, avec leurs versions et licences.",
        ])),
        None,
    )
    .child(action);
    col()
        .w_full()
        .min_w(0.)
        .gap(20.)
        .child(identity)
        .child(tile)
}

fn header(p: Palette, title: &str, action: impl Fn(&mut State) + 'static) -> El {
    row()
        .w_full()
        .min_w(0.)
        .center_y()
        .gap(5.)
        .child(icon_button(p, "license-back", L::Back, &PREV, action).ml(-7.))
        .child(
            label(title, HEADING, p.ink)
                .min_w(0.)
                .grow(1.)
                .wrap_anywhere(),
        )
}

fn listing(s: &State, p: Palette, data: &Inventory) -> El {
    let query = s.settings.license_search.text.trim().to_ascii_lowercase();
    let matches = data.components.iter().enumerate().filter(|(_, c)| {
        query.is_empty()
            || [&c.name, &c.version, &c.license]
                .iter()
                .any(|value| value.to_ascii_lowercase().contains(&query))
    });
    let mut list = group(p);
    let mut count = 0;
    for (id, component) in matches {
        count += 1;
        if count > s.settings.license_limit {
            continue;
        }
        let mut line = row()
            .w_full()
            .min_w(0.)
            .min_h(44.)
            .px(14.)
            .py(10.)
            .gap(12.)
            .center_y()
            .hover(p.hover);
        if count > 1 {
            line = line.border_sides([1., 0., 0., 0.], p.rule);
        }
        let full_name = format!("{} {}", component.name, component.version);
        let version = Span::new(component.name.len() + 1, full_name.len())
            .size(12.5)
            .weight(400.)
            .color(p.muted);
        line = line
            .child(
                label(&full_name, BODY, p.ink)
                    .grow(1.3)
                    .min_w(0.)
                    .spans(vec![version])
                    .wrap_anywhere(),
            )
            .child(
                label(&component.license, TextStyle::new(13., 400.), p.muted)
                    .grow(1.)
                    .min_w(0.)
                    .align(Align::End)
                    .wrap_anywhere(),
            );
        list = list.child(
            line.key(format!("license-{id}"))
                .role("button")
                .label(&full_name)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.settings.selected_license = Some(id);
                    tx.scroll_to_instant("settings-scroll", 0., 0.);
                    tx.focus("license-back", false);
                }),
        );
    }
    if count == 0 {
        list = list.child(
            label(
                localized([
                    "No matching components",
                    "Keine passenden Komponenten",
                    "Aucun composant correspondant",
                ]),
                NAV,
                p.muted,
            )
            .padding(14.)
            .wrap(),
        );
    }
    let search = form_input(
        &s.settings.license_search,
        p,
        "license-search",
        localized([
            "Search by name, version or license",
            "Nach Name, Version oder Lizenz suchen",
            "Rechercher par nom, version ou licence",
        ]),
    )
    .on_edit(|s: &mut State| &mut s.settings.license_search)
    .on_input_change(|s: &mut State, _| s.settings.license_limit = 60);
    let mut pane = col()
        .w_full()
        .min_w(0.)
        .gap(10.)
        .child(header(p, software_title(), |s| {
            s.settings.show_licenses = false
        }))
        .child(search)
        .child(list);
    if count > s.settings.license_limit {
        pane = pane.child(button(p, "license-more", L::More, false, |s| {
            s.settings.license_limit = s.settings.license_limit.saturating_add(60);
        }));
    }
    pane
}

fn details(p: Palette, data: &'static Inventory, component: &'static Component) -> El {
    let source = localized(["View source", "Quelle öffnen", "Voir la source"]);
    let link = label(source, NAV_ON, p.accent)
        .key("license-source")
        .role("link")
        .label(source)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if let Err(e) = tx.open_url(&component.source) {
                s.notice = e.to_string();
            }
        });
    let facts = group(p)
        .padding(14.)
        .gap(5.)
        .child(label(format!("Version {}", component.version), NAV, p.ink))
        .child(
            label(&component.license, NAV, p.muted)
                .wrap_anywhere()
                .selectable(true),
        )
        .child(link);
    let mut pane = col()
        .w_full()
        .min_w(0.)
        .gap(12.)
        .child(header(p, &component.name, |s| {
            s.settings.selected_license = None
        }))
        .child(facts);
    if component.notices.is_empty() {
        return pane.child(label(localized([
            "The package declares the license above. Its source contains further details.",
            "Das Paket gibt die oben genannte Lizenz an. Weitere Angaben stehen im Quellcode.",
            "Le paquet déclare la licence ci-dessus. Sa source fournit plus de détails.",
        ]), NAV, p.muted).wrap());
    }
    for notice in &component.notices {
        if let Some(text) = data.texts.get(notice.text) {
            pane = pane.child(
                group(p)
                    .padding(14.)
                    .gap(9.)
                    .child(label(&notice.name, NAV_ON, p.ink).wrap_anywhere())
                    .child(
                        label(text, NAV, p.muted)
                            .w_full()
                            .min_w(0.)
                            .wrap_anywhere()
                            .selectable(true),
                    ),
            );
        }
    }
    pane
}

#[cfg(test)]
mod tests;
