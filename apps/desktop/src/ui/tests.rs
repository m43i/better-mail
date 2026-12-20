mod contact_cards;
mod focus;
mod form_layout;
mod header;
mod reading_preferences;
mod returns;
mod screening;
mod screens;
mod selection;
mod selects;
mod settings;
mod tags;
mod universal;
use super::*;
use rune::{Env, Runtime};
fn runtime(s: State, width: f32) -> Runtime<State> {
    let mut rt = Runtime::new(s, view, (width, 760.), Env::new(true, 1.));
    rt.frame(0.);
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    rt
}
fn press(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
}
#[test]
fn account_setup_should_expose_separate_smtp_credentials_on_request() {
    let mut rt = runtime(State::default(), 1180.);
    press(&mut rt, "manual-setup");
    press(&mut rt, "imap");
    assert!(rt.find("smtp-host").is_none());
    press(&mut rt, "server-tab-outgoing");
    assert!(rt.find("smtp-password").is_none());
    press(&mut rt, "same-password");
    assert!(!rt.state.login.same);
    assert!(rt.find("smtp-password").is_some());
}
#[test]
fn connect_is_disabled_while_account_setup_is_in_progress_and_available_after_a_failure() {
    use crate::i18n::Label;
    let mut state = State::default();
    crate::scenes::servers(&mut state);
    let mut rt = runtime(state, 1180.);
    let disabled = |rt: &Runtime<State>| {
        rt.accessibility_tree()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(Label::Connect.get()))
            .expect("connect action")
            .1
            .is_disabled()
    };
    assert!(!disabled(&rt));
    rt.update(|s, _| s.busy = Some(Label::Working));
    rt.frame(0.);
    assert!(disabled(&rt));
    rt.update(|s, _| {
        s.busy = None;
        s.notice = "Connection failed".into();
    });
    rt.frame(0.);
    assert!(!disabled(&rt));
}
#[test]
fn opening_a_message_answers_with_its_list_header_while_the_body_loads() {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    let (item, _) = state.selected.take().expect("scene opens a message");
    state.reader.pending = Some(std::sync::Arc::new(()));
    state.reader.opening = Some(item.clone());
    let rt = runtime(state, 1180.);
    let shows = |text: &str| {
        rt.accessibility_tree()
            .nodes
            .iter()
            .any(|(_, n)| n.value().or(n.label()).is_some_and(|t| t.contains(text)))
    };
    assert!(shows(&item.subject), "subject of the opening message");
    let sender = item
        .from
        .split('<')
        .next()
        .unwrap_or_default()
        .trim()
        .trim_matches('"');
    assert!(shows(sender), "sender of the opening message");
    assert!(rt.find("day-overview").is_none());
}
#[test]
fn replying_should_address_the_sender_and_preserve_the_account() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let receiving_account = s.selected_key.as_ref().unwrap().account;
    // A cross-account conversation can be read while browsing the other account's folder.
    s.unified = false;
    s.active = Some(s.accounts[1].id);
    let account = s.active;
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "reply");
    assert_eq!(rt.state.draft_window.unwrap().account, receiving_account);
    assert_eq!(rt.state.composer.to.text, "avery@example.org");
    assert_eq!(rt.state.active, account);
}
#[test]
fn a_narrow_window_should_return_from_the_reader_to_the_message_list() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 650.);
    assert!(rt.find("sync-status").is_some());
    press(&mut rt, "back-list");
    assert!(rt.find("sync-status").is_some());
    assert!(rt.find("search").is_some());
    press(&mut rt, "show-folders");
    let id = rt.state.accounts[0].id;
    press(&mut rt, &format!("folders-{id}"));
    assert!(rt.find(&format!("folder-{id}-Inbox")).is_some());
}

#[test]
fn the_sidebar_should_offer_folder_creation_above_tags_and_leave_account_removal_in_settings() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let account = s.accounts[1].id;
    let mut rt = runtime(s, 1180.);
    press(&mut rt, &format!("folders-{account}"));
    assert!(rt.find("compose").is_some());
    assert!(rt.find(&format!("compose-{account}")).is_none());
    assert!(rt.find(&format!("remove-{account}")).is_none());
    let add = rt.find(&format!("add-folder-{account}")).unwrap();
    assert!(add.1 < rt.find("mail-new-tag").unwrap().1);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-accounts");
    press(&mut rt, &format!("settings-remove-{account}"));
    assert!(rt.find("settings-confirm-remove").is_some());
}

#[test]
fn a_new_folder_should_appear_under_the_chosen_account_without_switching_inboxes() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let active = s.active;
    let account = s.accounts[1].id;
    let mut rt = runtime(s, 1180.);
    press(&mut rt, &format!("folders-{account}"));
    press(&mut rt, &format!("add-folder-{account}"));
    assert!(rt.state.screen == Screen::NewFolder(account));
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Receipts".into()),
        mods: Default::default(),
    });
    rt.frame(0.);
    assert_eq!(rt.state.folder_name.text, "Receipts");
    rt.update(move |s, _| {
        s.folder_created(
            account,
            mail_core::Folder::custom("opaque".into(), "Receipts".into()),
        );
    });
    rt.frame(0.);
    assert!(rt.find("mail-dialog").is_none());
    assert!(rt.find(&format!("folder-{account}-opaque")).is_some());
    assert_eq!(rt.state.active, active);
    assert!(!rt.state.folders.iter().any(|f| f.id == "opaque"));
}

#[test]
fn all_inboxes_should_interleave_accounts_by_date_and_keep_sidebar_folders_independent() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let first = s.accounts[0].id;
    let second = s.accounts[1].id;
    let mut rt = runtime(s, 1180.);
    let keys = [(first, 0), (second, 3), (first, 1), (second, 4), (first, 2)]
        .map(|(id, n)| format!("message-{id}-{n}"));
    let positions = keys.each_ref().map(|key| rt.find(key).expect(key).1);
    assert!(positions.windows(2).all(|p| p[0] < p[1]));
    press(&mut rt, &format!("folders-{first}"));
    press(&mut rt, &format!("folders-{second}"));
    assert!(rt.find(&format!("folder-{first}-Inbox")).is_some());
    assert!(rt.find(&format!("folder-{second}-Inbox")).is_some());
    press(&mut rt, &format!("folders-{first}"));
    assert!(rt.find(&format!("folder-{first}-Inbox")).is_none());
    assert!(rt.find(&keys[0]).is_some());
    press(&mut rt, "context-calendar");
    assert!(rt.find("calendar-view").is_some());
    let date = rt.state.calendar.date;
    press(&mut rt, "next-month");
    assert_ne!(rt.state.calendar.date, date);
    press(&mut rt, "context-mail");
    assert_eq!(
        positions,
        keys.each_ref().map(|key| rt.find(key).expect(key).1)
    );
}
#[test]
fn compose_resizes_without_losing_the_draft() {
    use crate::state::ComposeSize;
    let mut s = State::default();
    crate::scenes::compose(&mut s);
    let mut rt = runtime(s, 1180.);
    let geometry = |rt: &Runtime<State>| rt.presented("compose-window").unwrap().0;
    let normal = geometry(&rt);
    assert!((normal[0] + normal[2] + 16. - 1180.).abs() < 1.);
    assert!((normal[1] + normal[3] - 760.).abs() < 1.);
    press(&mut rt, "compose-minimize");
    assert_eq!(rt.state.draft_window.unwrap().size, ComposeSize::Minimized);
    assert!((geometry(&rt)[3] - 44.).abs() < 1.);
    press(&mut rt, "compose-resize");
    let full = geometry(&rt);
    assert!((full[2] - 1062.).abs() < 1. && (full[3] - (760. - 48.) * 0.9).abs() < 1.);
    assert!((full[0] - 59.).abs() < 1. && (full[1] - (48. + (760. - 48.) * 0.05)).abs() < 1.);
    press(&mut rt, "compose-resize");
    assert_eq!(rt.state.draft_window.unwrap().size, ComposeSize::Popover);
    assert_eq!(
        rt.state.composer.subject.text,
        "Re: Field notes from the coast"
    );
}
#[test]
fn email_first_setup_should_prefill_icloud_and_keep_the_address_when_going_back() {
    let mut s = State::default();
    s.login.email = rune::TextEdit::new("jane@icloud.com");
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("setup-email").is_some());
    assert!(rt.find("imap").is_none());
    press(&mut rt, "continue");
    assert!(rt.find("account-password").is_some());
    let (_, imap, smtp) = rt.state.login.values().unwrap();
    assert_eq!(imap.username, "jane");
    assert_eq!(smtp.username, "jane@icloud.com");
    assert!(smtp.endpoint.starttls);
    press(&mut rt, "settings");
    assert!(rt.find("imap-host").is_some());
    press(&mut rt, "back");
    assert_eq!(rt.state.login.email.text, "jane@icloud.com");
}
#[test]
fn calendar_should_show_the_same_appointment_across_periods() {
    use crate::calendar::Period;
    use mail_core::calendar::*;
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let d = s.calendar.date;
    let event = Appointment {
        calendar_id: None,
        id: "abc".into(),
        title: "Editorial meeting".into(),
        location: "Studio".into(),
        scheduling: Default::default(),
        meeting: None,
        when: When::AllDay {
            start: d,
            end: d.succ_opt().unwrap(),
        },
    };
    s.calendar.events.push((None, event));
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "context-calendar");
    press(&mut rt, "view-year");
    press(&mut rt, &format!("year-day-{d}"));
    assert!(rt.state.calendar.period == Period::Day);
    let key = format!("event-{}-abc-{d}", mail_core::Uuid::nil());
    press(&mut rt, &key);
    assert!(rt.find("edit-event").is_some());
    press(&mut rt, "back-calendar");
    press(&mut rt, "view-week");
    assert!(rt.find(&key).is_some());
    press(&mut rt, "new-event");
    assert!(rt.find("event-title").is_some());
    press(&mut rt, "cancel-event");
}

#[test]
fn organizer_offers_unrelated_threads_from_other_accounts() {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    let account = state.accounts[1].id;
    let other = state
        .book
        .conversations()
        .find(|t| t.members[0].key.account == account)
        .unwrap()
        .id;
    let mut rt = runtime(state, 1180.);
    press(&mut rt, "organize-thread");
    assert!(rt.find("split-thread").is_some());
    press(&mut rt, "add-to-thread");
    assert!(rt.find(&format!("target-{other}")).is_some());
    press(&mut rt, "back-thread");
    assert!(rt.find("rename-thread").is_some());
}

#[test]
fn conversation_disclosure_and_destination_picker_work_at_compact_width() {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    let account = state.accounts[0].id;
    let other_account = state.accounts[1].id;
    let unrelated = state
        .book
        .conversations()
        .find(|t| t.members.len() == 1 && t.members[0].key.account == account)
        .unwrap()
        .id;
    let targets: Vec<_> = state
        .book
        .conversations()
        .filter(|t| t.members[0].key.account == other_account)
        .map(|t| t.id)
        .collect();
    let mut rt = runtime(state, 420.);
    let member = format!("member-{account}-Inbox-5");
    assert!(rt.find(&member).is_none());
    press(&mut rt, "thread-members");
    assert!(rt.find(&member).is_some());
    press(&mut rt, "thread-members");
    assert!(rt.find(&member).is_none());
    press(&mut rt, "organize-thread");
    let [x, _, w, _] = rt.presented("thread-organizer").unwrap().0;
    assert!(x >= 0. && w <= 420. && x + w <= 420.);
    press(&mut rt, "merge-threads");
    rt.paste("studio@example.com");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.organize.search.text, "studio@example.com");
    assert!(rt.find(&format!("target-{unrelated}")).is_none());
    let target = format!("target-{}", targets[0]);
    assert!(rt.find(&target).is_some());
    press(&mut rt, &target);
    assert_eq!(rt.state.organize.selected_target, Some(targets[0]));
    assert!(rt.find("confirm-target").is_some());
    press(&mut rt, "back-thread");
    assert!(rt.find("local-title").is_some());
}

#[test]
fn contacts_can_search_edit_and_compose_from_a_chosen_account_on_a_narrow_window() {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    let account = s.accounts[1].id;
    let mut rt = runtime(s, 375.);
    press(&mut rt, "contact-back");
    assert!(rt.find("contact-search").is_none());
    press(&mut rt, "search");
    press(&mut rt, "scope-contacts");
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Studio".into()),
        mods: Default::default(),
    });
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "search-in-view");
    assert_eq!(rt.state.contacts.query.text, "Studio");
    assert!(rt.find("contact-avery@example.org").is_none());
    press(&mut rt, "contact-hello@example.com");
    press(&mut rt, "contact-save-suggestion");
    assert_eq!(rt.state.contacts.form.name.text, "Studio North");
    assert!(rt.find("contact-email-0").is_some());
    assert!(rt.find("contact-back").is_none());
    let email = rt.presented("contact-name").unwrap().0;
    let save = rt.presented("contact-save").unwrap().0;
    let cancel = rt.presented("contact-cancel").unwrap().0;
    assert!((save[0] + save[2] - email[0] - email[2]).abs() < 1.);
    assert!(cancel[0] + cancel[2] <= save[0]);
    press(&mut rt, "contact-cancel");
    press(&mut rt, "contact-select-sender");
    press(&mut rt, &format!("contact-sender-{account}"));
    press(&mut rt, "contact-compose");
    let draft = rt.state.draft_window.unwrap();
    assert_eq!(draft.account, account);
    assert_eq!(
        rt.state.composer.to.text,
        "Studio North <hello@example.com>"
    );
    assert!(rt.find("compose-window").is_some());
}

#[test]
fn the_contacts_view_should_show_synced_contacts_and_keep_mail_suggestions_out_of_the_list() {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    let account = s.accounts[1].id;
    let key = format!("address-book:{account}:studio");
    let mut people = std::mem::take(&mut s.contacts.people).to_vec();
    people.push(mail_engine::contacts::Contact {
        name: "Studio phone".into(),
        address_books: vec![account],
        card: mail_core::ContactCard {
            phones: vec![mail_core::CardField::new("", "+49 555 123")],
            ..Default::default()
        },
        provider_key: Some(key.clone()),
        ..Default::default()
    });
    s.contacts.people = people.into_iter().collect();
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("contact-morgan@example.org").is_none());
    assert!(rt.find("contact-hello@example.com").is_some());
    press(&mut rt, &format!("contact-{key}"));
    assert!(rt.find("contact-compose").is_none());
    assert!(
        rt.accessibility_tree()
            .nodes
            .iter()
            .any(|(_, node)| node.label().or(node.value()) == Some("+49 555 123"))
    );
}

#[test]
fn the_contacts_tab_opens_the_directory_and_an_existing_contact_can_be_edited() {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    s.screen = Screen::Mail;
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "context-contacts");
    assert!(rt.find("contacts-view").is_some());
    let recent_key = &rt.state.contacts.recent[0];
    let thread = rt.state.book.containing(recent_key).unwrap();
    assert!(
        rt.find(&format!("contact-conversation-{}", thread.id))
            .is_some()
    );
    press(&mut rt, "contact-edit");
    assert_eq!(
        rt.state
            .contacts
            .form
            .entries(crate::contacts::CardList::Email)[0]
            .value
            .text,
        "avery@example.org"
    );
    press(&mut rt, "contact-cancel");
    press(&mut rt, "contact-delete");
    assert!(rt.find("contact-confirm-delete").is_some());
    press(&mut rt, "contact-cancel");
    press(&mut rt, "new-contact");
    assert_eq!(
        rt.state
            .contacts
            .form
            .entries(crate::contacts::CardList::Email)[0]
            .value
            .text,
        ""
    );
    press(&mut rt, "contact-cancel");
    press(&mut rt, "context-calendar");
    assert!(rt.find("calendar-view").is_some());
}

#[test]
fn filing_rules_offer_account_scope_and_destination_in_a_narrow_window() {
    let mut s = State::default();
    crate::filing_rules::scene(&mut s);
    let id = s.accounts[1].id;
    let mut rt = runtime(s, 375.);
    press(&mut rt, "rule-add");
    let first = rt.state.rules.editor.as_ref().unwrap().groups[0][0].id;
    let value = rt.presented(&format!("rule-value-{first}")).unwrap().0;
    assert!(value[0] >= 0. && value[0] + value[2] <= 375.);
    press(&mut rt, "rule-account");
    press(&mut rt, &format!("rule-account-{id}"));
    press(&mut rt, "rule-actions");
    press(&mut rt, "rule-destination");
    press(&mut rt, "rule-later");
    let form = rt.state.rules.editor.as_ref().unwrap();
    assert_eq!(form.rule.account, Some(id));
    assert_eq!(
        form.rule.destination,
        mail_engine::rules::Destination::ReplyLater
    );
    press(&mut rt, "rules-back");
    assert!(rt.find("rule-add").is_some());
}

#[test]
fn appointment_destination_picker_targets_the_selected_cloud_account_and_omits_read_only_accounts()
{
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let account = s.accounts[1].id;
    let unsupported = mail_core::Account::new(
        "other@example.net",
        mail_core::Provider::ExchangeServer {
            endpoint: "https://mail.example.net/EWS/Exchange.asmx".into(),
            username: "other".into(),
        },
    )
    .unwrap();
    let readonly = unsupported.id;
    s.accounts.push(unsupported);
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "context-calendar");
    press(&mut rt, "new-event");
    press(&mut rt, "event-destination");
    assert!(
        rt.find(&format!("calendar-destination-{readonly}"))
            .is_none()
    );
    press(&mut rt, &format!("calendar-destination-{account}"));
    assert_eq!(
        rt.state.calendar.editor.as_ref().unwrap().source,
        Some(account)
    );
}

#[test]
fn new_appointments_should_choose_among_an_accounts_writable_calendars_rather_than_the_account() {
    use mail_core::calendar::CalendarCollection;
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let account = s.accounts[1].id;
    let calendar = |id: &str, writable| CalendarCollection {
        id: id.into(),
        name: id.into(),
        color: None,
        writable,
        creatable: Some(writable),
    };
    s.calendar.collections.insert(
        account,
        vec![
            calendar("private", true),
            calendar("family", true),
            calendar("holidays", false),
        ],
    );
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "context-calendar");
    press(&mut rt, "new-event");
    let start = rt.find("event-start-date");
    press(&mut rt, "event-destination");
    assert_eq!(
        rt.find("event-start-date"),
        start,
        "the open select moved the form"
    );
    assert!(
        rt.find(&format!("calendar-destination-{account}"))
            .is_none()
    );
    assert!(
        rt.find(&format!("calendar-destination-{account}-holidays"))
            .is_none()
    );
    press(&mut rt, &format!("calendar-destination-{account}-family"));
    let form = rt.state.calendar.editor.as_ref().unwrap();
    assert_eq!(
        (form.source, form.calendar.as_deref()),
        (Some(account), Some("family"))
    );
}

#[test]
fn return_and_the_arrows_on_the_calendar_select_should_open_it_rather_than_save() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "context-calendar");
    press(&mut rt, "new-event");
    let key = |rt: &mut Runtime<State>, key| {
        rt.key(rune::KeyEvent {
            key,
            mods: Default::default(),
        });
        for _ in 0..30 {
            rt.frame(1. / 60.);
        }
    };
    for opener in [rune::Key::Enter, rune::Key::Down, rune::Key::Up] {
        press(&mut rt, "event-destination");
        key(&mut rt, rune::Key::Escape);
        assert!(rt.find("event-destination-list").is_none());
        key(&mut rt, opener.clone());
        assert!(
            rt.find("event-destination-list").is_some(),
            "{opener:?} left the select closed"
        );
        assert!(
            rt.state.calendar.editor.is_some(),
            "{opener:?} saved the form"
        );
        assert!(rt.state.notice.is_empty(), "{opener:?} tried to save");
        key(&mut rt, rune::Key::Escape);
    }
}

#[test]
fn calendars_saved_without_creation_rights_should_offer_the_default_calendar() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let account = s.accounts[1].id;
    let saved: mail_core::calendar::CalendarCollection =
        serde_json::from_str(r#"{"id":"delegated","name":"Boss","color":null,"writable":true}"#)
            .unwrap();
    s.calendar.collections.insert(account, vec![saved]);
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "context-calendar");
    press(&mut rt, "new-event");
    press(&mut rt, "event-destination");
    assert!(
        rt.find(&format!("calendar-destination-{account}-delegated"))
            .is_none()
    );
    press(&mut rt, &format!("calendar-destination-{account}"));
    let form = rt.state.calendar.editor.as_ref().unwrap();
    assert_eq!(
        (form.source, form.calendar.as_deref()),
        (Some(account), None)
    );
}

mod reply_preferences;

#[test]
fn filing_rules_live_in_settings_and_sent_and_drafts_in_mail_navigation() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("filing-rules").is_none());
    press(&mut rt, "sent-mail");
    assert_eq!(
        rt.state.collection.role,
        Some(mail_core::SpecialFolder::Sent)
    );
    press(&mut rt, "all-drafts");
    assert_eq!(
        rt.state.collection.role,
        Some(mail_core::SpecialFolder::Drafts)
    );
    press(&mut rt, "all-inboxes");
    assert!(rt.state.collection.role.is_none());
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-rules");
    assert!(rt.find("rule-add").is_some());
    press(&mut rt, "settings-close");
    assert!(rt.find("rule-add").is_none());
}

#[test]
fn filing_rule_text_and_controls_share_the_same_edges_in_german() {
    for width in [375., 1180.] {
        let mut s = State::default();
        crate::filing_rules::scene(&mut s);
        s.appearance.language = crate::i18n::Language::German;
        let id = s.rules.items[0].id;
        let rt = runtime(s, width);
        let intro = rt.presented("rules-intro").unwrap().0;
        let name = rt.presented(&format!("rule-name-{id}")).unwrap().0;
        let add = rt.presented("rule-add").unwrap().0;
        let toggle = rt.presented(&format!("rule-toggle-{id}")).unwrap().0;
        assert!((intro[0] - name[0]).abs() < 1.);
        assert!(((add[0] + add[2]) - (toggle[0] + toggle[2])).abs() < 1.);
        assert!(intro[0] + intro[2] <= add[0] && name[0] + name[2] <= toggle[0]);
    }
}

#[test]
fn compound_filing_rule_editor_keeps_its_conditions_and_selected_tags() {
    use mail_engine::rules::{Comparison, Field};
    let mut s = State::default();
    crate::filing_rules::scene(&mut s);
    let [existing, ..] = crate::scenes::tags(&mut s);
    let mut rt = Runtime::new(s, view, (1180., 1500.), Env::new(true, 1.));
    rt.frame(0.);
    press(&mut rt, "rule-add");
    let id = rt.state.rules.editor.as_ref().unwrap().groups[0][0].id;
    press(&mut rt, &format!("rule-field-{id}"));
    press(&mut rt, &format!("field-{id}-1"));
    press(&mut rt, &format!("rule-op-{id}"));
    press(&mut rt, &format!("op-{id}-0-true"));
    press(&mut rt, "rule-and-0");
    press(&mut rt, "rule-or");
    rt.update(|s, _| {
        let f = s.rules.editor.as_mut().unwrap();
        for (t, value) in f
            .groups
            .iter_mut()
            .flatten()
            .zip(["draft", "receipt", "invoice"])
        {
            t.input = rune::TextEdit::new(value);
        }
    });
    press(&mut rt, "rule-actions");
    press(&mut rt, "rule-destination");
    press(&mut rt, "rule-stay");
    press(&mut rt, &format!("rule-tag-{existing}"));
    press(&mut rt, "rule-new-tag");
    rt.update(|s, _| s.tags.editor.as_mut().unwrap().name = rune::TextEdit::new("Billing"));
    press(&mut rt, "save-tag");
    assert!(rt.state.tags.editor.is_none());
    let saved = rt.state.rules.editor.as_ref().unwrap().values();
    assert!(saved.tag_only);
    assert_eq!(saved.tags.len(), 2);
    assert!(saved.tags.contains(&existing));
    assert_eq!(
        saved.groups.iter().map(Vec::len).collect::<Vec<_>>(),
        [2, 1]
    );
    let first = &saved.groups[0][0];
    assert_eq!(
        (
            first.field,
            first.comparison,
            first.negated,
            first.value.as_str()
        ),
        (Field::Body, Comparison::Contains, true, "draft")
    );
    let reopened = crate::filing_rules::RuleForm::from(saved.clone()).values();
    assert_eq!(reopened.groups, saved.groups);
    assert_eq!(reopened.tags, saved.tags);
}

#[test]
fn manual_setup_cards_toggle_and_open_each_provider_without_discovery() {
    let mut rt = runtime(State::default(), 375.);
    press(&mut rt, "manual-setup");
    for key in ["google", "exchange", "ews", "imap"] {
        let (x, _) = rt.find(key).expect(key);
        assert!((0.0..375.).contains(&x));
    }
    press(&mut rt, "manual-setup");
    assert!(rt.find("google").is_none());
    press(&mut rt, "manual-setup");
    press(&mut rt, "google");
    assert!(rt.state.screen == Screen::OAuth(mail_engine::Cloud::Google));
    press(&mut rt, "back");
    rt.update(|s, _| s.login.email = rune::TextEdit::new("jane@icloud.com"));
    for (key, screen) in [
        ("exchange", Screen::OAuth(mail_engine::Cloud::Microsoft)),
        ("ews", Screen::Ews),
        ("imap", Screen::Servers),
    ] {
        press(&mut rt, key);
        assert!(rt.state.screen == screen, "{key}");
        assert_eq!(rt.state.login.email.text, "jane@icloud.com");
        press(&mut rt, "other-provider");
        assert!(rt.find("setup-email").is_some());
        assert!(rt.find("imap").is_some());
    }
}

#[test]
fn hosted_provider_cards_accept_custom_addresses_and_bridge_requires_detection() {
    use mail_engine::discovery::Preset;
    let mut s = State::default();
    s.login.manual_open = true;
    let mut rt = runtime(s, 375.);
    assert!(rt.find("proton-bridge").is_none());
    press(&mut rt, "fastmail");
    assert!(rt.state.screen == Screen::Preset(Preset::Fastmail));
    rt.update(|s, _| s.login.email = rune::TextEdit::new("desk@example.org"));
    press(&mut rt, "continue");
    for (card, host) in [
        ("fastmail", "imap.fastmail.com"),
        ("icloud", "imap.mail.me.com"),
        ("yahoo", "imap.mail.yahoo.com"),
    ] {
        if card != "fastmail" {
            press(&mut rt, card);
        }
        assert!(rt.state.screen == Screen::Password);
        assert_eq!(rt.state.login.email.text, "desk@example.org");
        assert_eq!(rt.state.login.incoming.text, host);
        press(&mut rt, "other-provider");
    }
    rt.update(|s, _| s.login.bridge_seen = true);
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "proton-bridge");
    assert!(
        rt.state.login.bridge_setup,
        "opened {}",
        rt.state.login.provider_name
    );
    assert!(rt.find("bridge-cert").is_some());
    let (_, incoming, outgoing) = rt.state.login.values().unwrap();
    assert_eq!(
        (
            incoming.endpoint.host.as_str(),
            incoming.endpoint.port,
            outgoing.endpoint.port
        ),
        ("127.0.0.1", 1143, 1025)
    );
    assert!(incoming.endpoint.starttls && outgoing.endpoint.starttls);
    rt.state.login.outgoing = rune::TextEdit::new("smtp.example.org");
    assert!(rt.state.login.values().is_err());
}

#[test]
fn html_mail_should_render_its_embedded_image_and_offer_to_load_hosted_images() {
    let mut state = State::default();
    crate::scenes::html_mail(&mut state);
    let rt = runtime(state, 1180.);
    assert!(rt.find("html-message").is_some());
    assert!(rt.find("load-mail-images").is_some());
    assert!(
        rt.accessibility_tree()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Six ink swatches"))
    );
}

#[test]
fn image_choices_fit_the_reader_and_identify_the_sender_on_small_windows() {
    let address = "news-and-announcements+weekly@notifications.example.org";
    for width in [375., 1440.] {
        let mut state = State::default();
        crate::scenes::html_mail(&mut state);
        state.selected.as_mut().unwrap().1.from = format!("News <{address}>");
        let rt = runtime(state, width);
        let bounds = |key| {
            rt.presented(key)
                .unwrap_or_else(|| panic!("{key} at {width}"))
                .0
        };
        let [x, y, w, h] = bounds("mail-image-banner");
        let [ax, ay, aw, ah] = bounds("sender-image-permission");
        let [lx, ly, lw, lh] = bounds("load-mail-images");
        let [sx, sy, sw, sh] = bounds("image-sender-address");
        assert!(sx >= x && sx + sw <= x + w + 1.);
        assert!(ax >= x && ax + aw <= lx && lx + lw <= x + w + 1.);
        assert!((ly - ay).abs() <= 1. && ly + lh <= y + h + 1. && ah >= 28.);
        if width < 400. {
            assert!(sy + sh <= ay);
        } else {
            assert!(sx + sw <= ax + 1.);
        }
    }
}

#[test]
fn sender_image_permission_is_scoped_to_the_account_and_can_be_revoked_from_privacy() {
    let mut state = State::default();
    crate::scenes::html_mail(&mut state);
    let account = state.selected_key.as_ref().unwrap().account;
    let other = state.accounts.iter().find(|a| a.id != account).unwrap().id;
    let mut rt = runtime(state, 1180.);
    press(&mut rt, "load-mail-images");
    assert!(!rt.state.sender_images_allowed());
    press(&mut rt, "sender-image-permission");
    assert!(rt.state.sender_images_allowed());
    assert!(rt.find("sender-image-permission").is_none());
    rt.update(|s, _| {
        s.selected_key.as_mut().unwrap().account = other;
        assert!(!s.sender_images_allowed());
        s.selected_key.as_mut().unwrap().account = account;
        let letter = &mut s.selected.as_mut().unwrap().1;
        letter.from = "avery@example.org <other@example.org>".into();
        letter.reply_to = "avery@example.org".into();
        assert!(!s.sender_images_allowed());
        s.selected.as_mut().unwrap().1.from = "avery@example.org, other@example.org".into();
        assert!(s.image_sender().is_none());
        s.selected.as_mut().unwrap().1.from = "Changed name <Avery@EXAMPLE.ORG>".into();
        assert!(s.sender_images_allowed());
    });
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-privacy");
    press(
        &mut rt,
        &format!("revoke-image-{account}-avery@example.org"),
    );
    assert!(!rt.state.sender_images_allowed());
    press(&mut rt, "settings-close");
    assert!(rt.find("sender-image-permission").is_some());
}

#[test]
fn the_calendar_inbox_offers_three_responses_and_returns_to_the_calendar() {
    for width in [390., 1180.] {
        let mut state = State::default();
        crate::calendar::invites::scene(&mut state);
        let account = state.accounts[0].id;
        let mut rt = runtime(state, width);
        for answer in ["accept", "maybe", "decline"] {
            assert!(
                rt.find(&format!("invite-{account}-studio-review-{answer}"))
                    .is_some()
            );
        }
        press(&mut rt, "close-invitations");
        assert!(rt.find("calendar-inbox-dialog").is_none());
        press(&mut rt, "calendar-inbox");
        assert!(rt.find("calendar-inbox-dialog").is_some());
    }
}

#[test]
fn newsletter_logo_and_lists_fit_the_centered_content_column() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let png = rune::Pixels::new();
    png.set(300, 75, vec![255; 300 * 75 * 4]);
    s.reader_images.insert("logo".into(), png);
    let source = r#"<table style="width:100%;max-width:320px;margin:0 auto"><tr><td>
        <a href="https://example.org"><img src="cid:logo" alt="Newsletter logo" height="24"></a>
        <ul><li>This list item has enough text to wrap across several lines in the newsletter column without overflowing the pane.</li></ul></td></tr></table>"#;
    s.reader.document = super::html_mail::Document::parse(source, &mut s.reader_images);
    let rt = runtime(s, 1440.);
    let tree = rt.accessibility_tree();
    let bounds = |label: &str| {
        tree.nodes
            .iter()
            .find(|(_, n)| {
                n.label()
                    .or(n.value())
                    .is_some_and(|text| text.starts_with(label))
            })
            .and_then(|(_, n)| n.bounds())
            .expect(label)
    };
    let logo = bounds("Newsletter logo");
    let list = bounds("This list item");
    let ([x, _, w, _], _) = rt.presented("html-message").unwrap();
    // Behind the spacing and padding a table has unless it says otherwise.
    let left = f64::from(x + (w - 320.) / 2.) + 3.;
    assert!(
        (logo.width() - 96.).abs() <= 1. && (logo.height() - 24.).abs() <= 1.,
        "logo {logo:?}"
    );
    assert!(
        (logo.x0 - left).abs() <= 2.,
        "logo {logo:?} content starts at {left}"
    );
    assert!(
        list.x1 <= left + 315. && list.height() > 25.,
        "list {list:?}"
    );
}

#[test]
fn newsletter_columns_reflow_and_inline_product_names_stay_in_the_sentence() {
    let source = r#"<style>@media only screen and (min-width:480px) {
        .logo {width:140px !important} .nav {width:180px !important}
    }</style><div><div class="logo" style="display:inline-block;width:100%">Our journal</div>
    <div class="nav" style="display:inline-block;width:100%">Latest stories</div></div>
    <p>Discover <span style="font-size:14px">our winter issue</span> here.</p>"#;
    for (width, same_line) in [(1440., true), (390., false)] {
        let mut s = State::default();
        crate::scenes::mailbox(&mut s);
        s.reader.document = super::html_mail::Document::parse(source, &mut s.reader_images);
        let rt = runtime(s, width);
        let tree = rt.accessibility_tree();
        let bounds = |label: &str| {
            tree.nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label) || n.value() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .expect(label)
        };
        let logo = bounds("Our journal");
        let nav = bounds("Latest stories");
        assert_eq!((logo.y0 - nav.y0).abs() < 2., same_line);
        assert!(bounds("Discover our winter issue here.").width() > 0.);
    }
}
