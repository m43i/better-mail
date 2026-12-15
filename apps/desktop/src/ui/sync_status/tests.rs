use super::*;
use crate::{i18n::Language, mail_reader::HistoryStatus, state::State};
use mail_engine::history::HistoryProgress;

/// The footer text in English, German and French.
fn texts(s: &State) -> [String; 3] {
    let text = |language: Language| {
        language.activate();
        status(s).map(|status| status.text).unwrap_or_default()
    };
    let texts = [
        text(Language::English),
        text(Language::German),
        text(Language::French),
    ];
    Language::System.activate();
    texts
}

fn progress(saved: i64, pending: i64, folders_checked: i64) -> HistoryProgress {
    HistoryProgress {
        saved,
        pending,
        folders: 8,
        folders_checked,
    }
}

#[test]
fn checking_several_accounts_should_count_the_accounts_still_running() {
    let mut s = State::default();
    crate::scenes::syncing(&mut s);
    let first = s.accounts[0].id;
    s.sections.get_mut(&first).unwrap().loading = Some(mail_core::Uuid::from_u128(8));
    assert_eq!(
        texts(&s),
        [
            "Checking 2 accounts…",
            "2 Konten werden abgerufen …",
            "Vérification de 2 comptes…"
        ]
    );
    assert_eq!(status(&s).unwrap().progress, Some(Some(0.)));
}

#[test]
fn the_last_account_still_checking_should_read_as_checking_for_new_mail() {
    let mut s = State::default();
    crate::scenes::syncing(&mut s);
    assert_eq!(
        texts(&s),
        [
            "Checking for new mail…",
            "Neue Nachrichten werden abgerufen …",
            "Recherche de nouveaux messages…"
        ]
    );
    assert_eq!(status(&s).unwrap().progress, Some(Some(0.5)));
}

#[test]
fn a_single_account_check_should_show_no_count_and_an_open_ended_bar() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let first = s.accounts[0].id;
    s.sync_batch = 1;
    s.sections.get_mut(&first).unwrap().loading = Some(mail_core::Uuid::from_u128(8));
    assert_eq!(texts(&s)[0], "Checking for new mail…");
    assert_eq!(status(&s).unwrap().progress, Some(None));
}

#[test]
fn a_finished_check_should_say_up_to_date_with_the_time() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    assert_eq!(
        texts(&s),
        ["Up to date · 09:41", "Aktuell · 09:41", "À jour · 09:41"]
    );
    let status = status(&s).unwrap();
    assert!(status.progress.is_none());
    assert!(status.up_to_date);
}

#[test]
fn background_work_should_not_take_over_the_sync_footer() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.busy = Some(crate::i18n::Label::Working);
    assert_eq!(texts(&s)[0], "Up to date · 09:41");
}

#[test]
fn finding_older_mail_should_count_what_it_found_once_there_is_something() {
    let mut s = State {
        history_status: HistoryStatus::Discovering(progress(0, 0, 1)),
        ..Default::default()
    };
    assert_eq!(
        texts(&s),
        [
            "Finding older mail…",
            "Ältere E-Mails werden gesucht …",
            "Recherche d’anciens messages…"
        ]
    );
    s.history_status = HistoryStatus::Discovering(progress(0, 5000, 2));
    assert_eq!(
        texts(&s),
        [
            "Finding older mail · 5,000 found",
            "E-Mail-Suche · 5.000 gefunden",
            "Recherche · 5\u{202f}000 messages trouvés"
        ]
    );
    assert_eq!(status(&s).unwrap().progress, Some(Some(0.25)));
}

#[test]
fn an_import_that_has_not_saved_anything_yet_should_say_how_much_is_to_go() {
    let s = State {
        history_status: HistoryStatus::Importing(progress(0, 5000, 8)),
        ..Default::default()
    };
    assert_eq!(
        texts(&s),
        [
            "Importing older mail · 5,000 to go",
            "E-Mail-Import · 5.000 ausstehend",
            "Import des messages · 5\u{202f}000 en attente"
        ]
    );
    assert_eq!(status(&s).unwrap().progress, Some(Some(0.)));
}

#[test]
fn an_import_under_way_should_show_saved_of_total_and_a_progress_bar() {
    let mut s = State {
        history_status: HistoryStatus::Importing(progress(1250, 3750, 8)),
        ..Default::default()
    };
    assert_eq!(
        texts(&s),
        [
            "Importing older mail · 1,250 of 5,000",
            "E-Mail-Import · 1.250 von 5.000",
            "Import des messages · 1\u{202f}250 sur 5\u{202f}000"
        ]
    );
    assert_eq!(status(&s).unwrap().progress, Some(Some(0.25)));
    // Folders still being searched read the same; the total grows as they are found.
    s.history_status = HistoryStatus::Importing(progress(1250, 3750, 3));
    assert_eq!(texts(&s)[0], "Importing older mail · 1,250 of 5,000");
}

#[test]
fn a_paused_import_should_say_it_retries_and_what_is_left() {
    let mut s = State {
        history_status: HistoryStatus::Waiting(None),
        ..Default::default()
    };
    assert_eq!(
        texts(&s),
        [
            "Import paused · retrying soon",
            "Import pausiert · neuer Versuch in Kürze",
            "Import en pause · nouvel essai bientôt"
        ]
    );
    s.history_status = HistoryStatus::Waiting(Some(progress(1250, 3750, 8)));
    assert_eq!(
        texts(&s),
        [
            "Import paused · 3,750 to go",
            "Import pausiert · 3.750 ausstehend",
            "Import en pause · 3\u{202f}750 en attente"
        ]
    );
    assert!(status(&s).unwrap().progress.is_none());
}

#[test]
fn no_status_should_show_before_the_first_check() {
    assert!(status(&State::default()).is_none());
}

#[test]
fn a_check_where_one_account_failed_should_not_claim_up_to_date() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let second = s.accounts[1].id;
    s.sections.get_mut(&second).unwrap().warning = "The server did not answer.".into();
    assert_eq!(
        texts(&s),
        [
            "One account couldn’t be checked",
            "Ein Konto konnte nicht abgerufen werden",
            "Un compte n’a pas pu être vérifié",
        ]
    );
    let status = status(&s).unwrap();
    assert!(status.progress.is_none());
    assert!(!status.up_to_date, "no check mark");
}

#[test]
fn a_check_where_several_accounts_failed_should_count_them() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    for account in s.accounts.iter().map(|a| a.id).collect::<Vec<_>>() {
        s.sections.get_mut(&account).unwrap().warning = "Signed out.".into();
    }
    assert_eq!(
        texts(&s),
        [
            "2 accounts couldn’t be checked",
            "2 Konten konnten nicht abgerufen werden",
            "2 comptes n’ont pas pu être vérifiés",
        ]
    );
}
