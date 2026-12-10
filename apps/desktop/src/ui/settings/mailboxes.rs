use super::{
    CHECK,
    pages::{PAD, group},
};
use crate::{i18n::Label as L, state::State, ui::components::*};
use mail_core::{Account, Provider};
use mail_engine::{DeleteBehavior, DraftDestination};
use rune::{El, col, icon, row};

pub(super) fn controls(s: &State, p: Palette, account: &Account) -> El {
    let id = account.id;
    let settings = s
        .preferences
        .mailboxes
        .get(&id.to_string())
        .cloned()
        .unwrap_or_default();
    let mut destinations = vec![
        (DraftDestination::Device, L::ThisDevice.get().into()),
        (DraftDestination::Account, L::AccountDrafts.get().into()),
    ];
    let google = matches!(account.provider, Provider::Gmail);
    if !google && let Some(section) = s.sections.get(&id) {
        destinations.extend(section.folders.iter().map(|f| {
            (
                DraftDestination::Folder(f.id.clone()),
                crate::ui::folders::presentation(f).0.to_owned(),
            )
        }));
    }
    let deletes = [
        (DeleteBehavior::Trash, L::Trash),
        (DeleteBehavior::Archive, L::Archive),
        (DeleteBehavior::Permanent, L::Permanent),
    ]
    .map(|(v, t)| (v, t.get().to_owned()))
    .to_vec();
    col()
        .w_full()
        .padding(PAD)
        .gap(8.)
        .child(label(L::DraftLocation.get(), NAV_ON, p.ink))
        .child(picker(
            s,
            p,
            "draft-location",
            destinations,
            &settings.drafts,
            move |s, v| {
                s.change_mail_preferences(|prefs| {
                    prefs.mailboxes.entry(id.to_string()).or_default().drafts = v
                })
            },
        ))
        .child(label(L::OnDelete.get(), NAV_ON, p.ink))
        .child(picker(
            s,
            p,
            "delete-behavior",
            deletes,
            &settings.delete,
            move |s, v| {
                let apply = move |s: &mut State| {
                    s.change_mail_preferences(|prefs| {
                        prefs.mailboxes.entry(id.to_string()).or_default().delete = v
                    })
                };
                if google && v == DeleteBehavior::Permanent && s.handle.is_some() {
                    s.run(
                        L::Browser,
                        move |e| e.reconnect_with_delete(id, true),
                        move |s, ()| apply(s),
                    );
                } else {
                    apply(s);
                }
            },
        ))
}
fn picker<T: PartialEq + Clone + 'static>(
    s: &State,
    p: Palette,
    key: &'static str,
    options: Vec<(T, String)>,
    selected: &T,
    change: impl Fn(&mut State, T) + Copy + 'static,
) -> El {
    let active = s.settings.picking_option == Some(key);
    let name = options
        .iter()
        .find(|(v, _)| v == selected)
        .map(|(_, n)| n.as_str())
        .unwrap_or("—");
    let mut control = group(p).padding(3.).child(
        press(
            row()
                .w_full()
                .min_h(34.)
                .center_y()
                .px(8.)
                .gap(6.)
                .radius(6.)
                .hover(p.hover)
                .child(label(name, NAV, p.ink).grow(1.).min_w(0.).wrap())
                .child(icon(&DOWN, 14.).color(p.muted)),
            key,
            name,
            move |s| s.settings.picking_option = (!active).then_some(key),
        )
        .expanded(active),
    );
    if active {
        for (i, (v, name)) in options.into_iter().enumerate() {
            let on = &v == selected;
            control = control.child(
                press(
                    row()
                        .w_full()
                        .min_h(32.)
                        .center_y()
                        .px(8.)
                        .radius(5.)
                        .hover(p.hover)
                        .child(label(&name, NAV, p.ink).grow(1.).min_w(0.).wrap())
                        .children(on.then(|| icon(&CHECK, 15.).color(p.accent))),
                    format!("{key}-{i}"),
                    &name,
                    move |s| change(s, v.clone()),
                )
                .role("radio")
                .checked(on),
            );
        }
    }
    control
}
