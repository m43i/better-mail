use super::*;
use crate::{settings::Tab, ui};
use rune::{Env, Runtime};

#[test]
fn bundled_inventory_is_ordered_and_notice_references_resolve() {
    let data = INVENTORY.as_ref().unwrap();
    assert!(
        data.components
            .windows(2)
            .all(|pair| pair[0].name.to_ascii_lowercase() <= pair[1].name.to_ascii_lowercase())
    );
    for c in &data.components {
        assert!(!c.name.is_empty() && !c.version.is_empty() && !c.license.is_empty());
        assert!(!matches!(
            c.name.as_str(),
            "mail-engine" | "better-mail-desktop"
        ));
        assert!(c.source.starts_with("https://"));
        for notice in &c.notices {
            assert!(
                !data.texts[notice.text].trim().is_empty(),
                "{}: {}",
                c.name,
                notice.name
            );
        }
    }
    for name in [
        "rune",
        "Inter",
        "Better Matrix themes",
        "Google G",
        "Microsoft Exchange",
    ] {
        assert!(
            data.components
                .iter()
                .any(|c| c.name == name && !c.notices.is_empty())
        );
    }
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
}

#[test]
fn info_opens_searchable_inventory_and_local_notices() {
    for size in [(1000., 800.), (440., 600.)] {
        check_info_at_size(size);
    }
}

fn check_info_at_size(size: (f32, f32)) {
    let mut state = State::default();
    state.open_settings();
    state.settings_tab(Tab::Info);
    let mut rt = Runtime::new(state, ui::view, size, Env::new(false, 1.));
    rt.frame(0.);
    rt.frame(1. / 60.);
    assert!(rt.find("app-version").is_some());
    click(&mut rt, "info-licenses");
    assert!(rt.find("license-search").is_some());
    assert!(rt.find("license-0").is_some());
    assert!(rt.find("license-60").is_none());
    rt.update(|_, tx| tx.scroll_center_in_instant("settings-scroll", "license-45"));
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
    click(&mut rt, "license-45");
    assert_eq!(rt.state.settings.selected_license, Some(45));
    click(&mut rt, "license-back");
    assert!(rt.state.settings.selected_license.is_none());
    click(&mut rt, "license-search");
    rt.paste("Better Matrix");
    rt.frame(1. / 60.);
    let id = INVENTORY
        .as_ref()
        .unwrap()
        .components
        .iter()
        .position(|c| c.name == "Better Matrix themes")
        .unwrap();
    click(&mut rt, &format!("license-{id}"));
    assert_eq!(rt.state.settings.selected_license, Some(id));
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|s| s.contains("Malte Eiting and the Better Matrix contributors"))
    }));
    assert!(rt.take_url_requests().is_empty());
    click(&mut rt, "license-back");
    assert_eq!(rt.state.settings.license_search.text, "Better Matrix");
    click(&mut rt, "license-back");
    assert!(!rt.state.settings.show_licenses);
}
