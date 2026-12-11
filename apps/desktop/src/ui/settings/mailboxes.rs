use super::pages::{PAD, group};
use crate::{
    i18n::Label as L,
    state::State,
    ui::{
        components::*,
        select::{Choice, Select},
    },
};
use mail_core::{Account, Provider};
use mail_engine::{DeleteBehavior, DraftDestination};
use rune::{El, col};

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
            L::DraftLocation,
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
            L::OnDelete,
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
    name: L,
    options: Vec<(T, String)>,
    selected: &T,
    change: impl Fn(&mut State, T) + Copy + 'static,
) -> El {
    group(p).padding(3.).child(
        Select::new(key, name.get())
            .choices(options.into_iter().enumerate().map(|(i, (v, title))| {
                let on = &v == selected;
                Choice::new(format!("{key}-{i}"), title, on, move |s| {
                    change(s, v.clone())
                })
            }))
            .view(s, p),
    )
}
