//! A slim footer under the message list that tells the reader whether mail is being fetched.
use super::components::*;
use crate::{i18n::Label as L, state::State};
use rune::{El, LoopSpec, col, el, icon, row};

/// What the footer reports: a message and, while work runs, the fraction done (`None` while
/// the amount is unknown).
pub(super) struct Status {
    pub text: String,
    pub progress: Option<Option<f32>>,
    /// Every account answered the last check; only then does the footer show a check mark.
    pub up_to_date: bool,
}

fn count(n: i64) -> String {
    let digits = n.to_string();
    let separator = crate::i18n::localized([",", ".", " "]);
    let mut formatted = String::new();
    for (i, digit) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            formatted.push_str(separator);
        }
        formatted.push(char::from(digit));
    }
    formatted
}

/// One short sentence per state, most specific first: the offline history import, then accounts
/// being checked, then accounts that could not be checked, then when mail was last up to date. Counts appear only when they say
/// something, so no state reads "0 of" anything.
pub(super) fn status(s: &State) -> Option<Status> {
    use crate::mail_reader::HistoryStatus;
    match s.history_status {
        HistoryStatus::Discovering(p) => {
            let text = if p.pending > 0 {
                L::DiscoveringHistory
                    .get()
                    .replace("{count}", &count(p.pending))
            } else {
                L::FindingHistory.get().to_owned()
            };
            return Some(Status {
                text,
                progress: Some(
                    (p.folders > 0).then(|| p.folders_checked as f32 / p.folders as f32),
                ),
                up_to_date: false,
            });
        }
        HistoryStatus::Importing(p) => {
            let total = p.total();
            let text = if total == 0 {
                L::FindingHistory.get().to_owned()
            } else if p.saved == 0 {
                L::StartingHistory.get().replace("{total}", &count(total))
            } else {
                L::ImportingHistory
                    .get()
                    .replace("{done}", &count(p.saved))
                    .replace("{total}", &count(total))
            };
            return Some(Status {
                text,
                progress: Some((total > 0).then(|| p.saved as f32 / total as f32)),
                up_to_date: false,
            });
        }
        HistoryStatus::Waiting(p) => {
            return Some(Status {
                text: p.filter(|p| p.pending > 0).map_or_else(
                    || L::WaitingHistory.get().to_owned(),
                    |p| {
                        L::HistoryRetryCount
                            .get()
                            .replace("{count}", &count(p.pending))
                    },
                ),
                progress: None,
                up_to_date: false,
            });
        }
        HistoryStatus::Idle => {}
    }
    let syncing = s.syncing_accounts();
    if syncing > 0 {
        // The bar shows how much of the batch is done; the words say what is still running.
        let total = s.sync_batch.max(syncing);
        let done = total - syncing;
        return Some(Status {
            text: if syncing > 1 {
                L::SyncingAccounts
                    .get()
                    .replace("{count}", &syncing.to_string())
            } else {
                L::CheckingMail.get().into()
            },
            progress: Some((total > 1).then(|| done as f32 / total as f32)),
            up_to_date: false,
        });
    }
    if s.refreshing || s.page_loading.is_some() || s.notifications.checking() {
        return Some(Status {
            text: L::CheckingMail.get().into(),
            progress: Some(None),
            up_to_date: false,
        });
    }
    // Up to date only when every account answered; the list says what went wrong.
    let failed = s
        .accounts
        .iter()
        .filter(|a| s.sections.get(&a.id).is_some_and(|g| !g.warning.is_empty()))
        .count();
    if failed > 0 {
        return Some(Status {
            text: if failed == 1 {
                L::AccountNotChecked.get().into()
            } else {
                L::AccountsNotChecked
                    .get()
                    .replace("{count}", &failed.to_string())
            },
            progress: None,
            up_to_date: false,
        });
    }
    let time = s.last_synced?;
    Some(Status {
        text: L::UpToDate
            .get()
            .replace("{time}", &time.format("%H:%M").to_string()),
        progress: None,
        up_to_date: true,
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
    } else if status.up_to_date {
        icon(&CHECK_DONE, 13.).color(p.muted)
    } else {
        icon(&REFRESH, 13.).color(p.muted)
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
                        .wrap(),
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
mod tests;
