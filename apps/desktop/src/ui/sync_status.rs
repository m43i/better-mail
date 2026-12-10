//! A slim footer under the message list that tells the reader whether mail is being fetched.
use super::components::*;
use crate::{i18n::Label as L, state::State};
use rune::{El, LoopSpec, col, el, icon, row};

/// What the footer reports: a message and, while work runs, the fraction done (`None` while
/// the amount is unknown).
pub(super) struct Status {
    pub text: String,
    pub progress: Option<Option<f32>>,
}

pub(super) fn status(s: &State) -> Option<Status> {
    let syncing = s.syncing_accounts();
    if syncing > 0 {
        let total = s.sync_batch.max(syncing);
        let done = total - syncing;
        return Some(if total > 1 {
            Status {
                text: L::SyncingAccounts
                    .get()
                    .replace("{done}", &done.to_string())
                    .replace("{total}", &total.to_string()),
                progress: Some(Some(done as f32 / total as f32)),
            }
        } else {
            Status {
                text: L::CheckingMail.get().into(),
                progress: Some(None),
            }
        });
    }
    if s.refreshing || s.notifications.checking() {
        return Some(Status {
            text: L::CheckingMail.get().into(),
            progress: Some(None),
        });
    }
    if let Some(label) = s.busy {
        return Some(Status {
            text: label.get().into(),
            progress: Some(None),
        });
    }
    let time = s.last_synced?;
    Some(Status {
        text: L::UpdatedAt
            .get()
            .replace("{time}", &time.format("%H:%M").to_string()),
        progress: None,
    })
}

pub(super) fn bar(s: &State, p: Palette) -> El {
    let Some(status) = status(s) else {
        return col();
    };
    let active = status.progress.is_some();
    let lead = if active {
        icon(&REFRESH, 13.)
            .color(p.accent)
            .looping(LoopSpec::rotation(1.2))
    } else {
        icon(&CHECK_DONE, 13.).color(p.muted)
    };
    let mut footer = col()
        .key("sync-status")
        .w_full()
        .px(16.)
        .py(9.)
        .gap(7.)
        .border_sides([1., 0., 0., 0.], p.rule)
        .role("status")
        .label(L::SyncStatus.get())
        .a11y_value(status.text.clone())
        .child(
            row()
                .w_full()
                .min_w(0.)
                .gap(8.)
                .center_y()
                .child(lead)
                .child(
                    label(&status.text, META, if active { p.ink } else { p.muted })
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                ),
        );
    if let Some(value) = status.progress {
        let fill = el().key("sync-fill").h_full().radius(2.).fill(p.accent);
        let mut track = row()
            .key("sync-track")
            .w_full()
            .h(3.)
            .radius(2.)
            .fill(p.line)
            .clip_soft(0.)
            .role("progressbar")
            .label(&status.text);
        track = match value {
            Some(v) => {
                let v = v.clamp(0., 1.);
                track
                    .range_value(f64::from(v), 0., 1.)
                    .child(fill.w_frac(v))
            }
            None => track.child(fill.w_frac(0.3).looping(LoopSpec::slide(
                1.4,
                [-1., 0.],
                [3.4, 0.],
            ))),
        };
        footer = footer.child(track);
    }
    footer
}

glyph!(CHECK_DONE, "M5 12.5l4.5 4.5L19 7.5");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{i18n::Language, state::State};

    #[test]
    fn reports_finished_accounts_while_syncing_and_the_last_update_afterwards() {
        Language::English.activate();
        let mut s = State::default();
        crate::scenes::syncing(&mut s);
        let busy = status(&s).unwrap();
        assert_eq!(busy.text, "Syncing 1 of 2 accounts");
        assert_eq!(busy.progress, Some(Some(0.5)));
        let id = s.accounts[1].id;
        s.sections.get_mut(&id).unwrap().loading = None;
        let idle = status(&s).unwrap();
        assert_eq!(idle.text, "Updated at 09:41");
        assert!(idle.progress.is_none());
        Language::System.activate();
    }
}
