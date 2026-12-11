//! Contact cards: every detail an address book keeps shows on the contact and can be edited.
use super::*;
use crate::contacts::{CardForm, CardList};
use rune::{Key, KeyEvent};

fn contacts(width: f32) -> Runtime<State> {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    runtime(s, width)
}

fn type_text(rt: &mut Runtime<State>, text: &str) {
    rt.key(KeyEvent {
        key: Key::Text(text.into()),
        mods: Default::default(),
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
}

#[test]
fn a_contact_should_show_every_detail_of_its_card() {
    let rt = contacts(1180.);
    let shown: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    for detail in [
        "Ave",
        "Field editor · Coastal Review",
        "avery.chen@example.net",
        "+49 151 5550 1234",
        "Hafenstraße 12\n20457 Hamburg\nGermany",
        "coastal-review.example",
        "Prefers calls before noon.",
    ] {
        assert!(shown.iter().any(|t| t == detail), "{detail} is missing");
    }
    assert!(rt.find("contact-website-0").is_some());
}

#[test]
fn editing_a_contact_should_start_from_its_whole_card() {
    let mut rt = contacts(1180.);
    let card = rt
        .state
        .contacts
        .selected_person()
        .expect("Avery")
        .card
        .clone();
    press(&mut rt, "contact-edit");
    assert_eq!(rt.state.contacts.form.card(), card);
    for key in [
        "contact-nickname",
        "contact-organization",
        "contact-title",
        "contact-birthday",
        "contact-email-1",
        "contact-phone-0",
        "contact-address-0",
        "contact-website-0",
        "contact-note",
    ] {
        assert!(rt.find(key).is_some(), "{key} is missing");
    }
}

#[test]
fn a_new_entry_should_take_the_typing_and_its_chosen_label() {
    let mut rt = contacts(1180.);
    press(&mut rt, "contact-edit");
    press(&mut rt, "contact-add-phone");
    type_text(&mut rt, "+33 1 23 45");
    press(&mut rt, "contact-phone-1-label");
    press(&mut rt, "contact-phone-1-label-work");
    let phone = &rt.state.contacts.form.card().phones[1];
    assert_eq!(
        (phone.label.as_str(), phone.value.as_str()),
        ("work", "+33 1 23 45")
    );
}

#[test]
fn removing_an_entry_should_drop_it_from_the_card() {
    let mut rt = contacts(1180.);
    press(&mut rt, "contact-edit");
    press(&mut rt, "contact-email-1-remove");
    let emails: Vec<_> = rt
        .state
        .contacts
        .form
        .card()
        .emails
        .into_iter()
        .map(|e| e.value)
        .collect();
    assert_eq!(emails, ["avery@example.org"]);
    assert!(rt.find("contact-email-1").is_none());
}

#[test]
fn a_new_contact_should_start_with_one_empty_email_line() {
    let form = CardForm::new("", "", &mail_core::ContactCard::default());
    assert_eq!(form.entries(CardList::Email).len(), 1);
    assert!(form.card().emails.iter().all(|e| e.value.is_empty()));
}

#[test]
fn saving_a_contact_without_an_email_should_ask_for_one_in_the_app_language() {
    let mut rt = contacts(1180.);
    press(&mut rt, "contact-edit");
    press(&mut rt, "contact-email-1-remove");
    press(&mut rt, "contact-email-0-remove");
    press(&mut rt, "contact-save");
    assert_eq!(
        rt.state.notice,
        crate::i18n::Label::ContactEmailNeeded.get()
    );
    assert!(rt.state.busy.is_none(), "nothing is sent to the engine");
}

#[test]
fn a_blank_first_email_line_should_not_stop_a_contact_from_saving() {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    s.new_contact();
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "contact-add-email");
    let email = &mut rt.state.contacts.form.entries_mut(CardList::Email)[1].value;
    *email = rune::TextEdit::new("alex@example.org");
    press(&mut rt, "contact-save");
    assert!(rt.state.notice.is_empty(), "{}", rt.state.notice);
}

#[test]
fn a_sender_saved_as_a_contact_should_keep_their_address_first() {
    let card = mail_core::ContactCard {
        emails: vec![mail_core::CardField::new("work", "lea@work.example")],
        ..Default::default()
    };
    let form = CardForm::new("Lea", "lea@example.org", &card);
    let emails: Vec<_> = form.card().emails.into_iter().map(|e| e.value).collect();
    assert_eq!(emails, ["lea@example.org", "lea@work.example"]);
}

#[test]
fn a_synced_contact_saved_from_its_second_address_should_lead_with_that_address() {
    let card = mail_core::ContactCard {
        emails: vec![
            mail_core::CardField::new("work", "lea@work.example"),
            mail_core::CardField::new("home", "lea@home.example"),
        ],
        ..Default::default()
    };
    let form = CardForm::new("Lea", "lea@home.example", &card);
    let emails: Vec<_> = form
        .card()
        .emails
        .into_iter()
        .map(|e| (e.label, e.value))
        .collect();
    assert_eq!(
        emails,
        [
            ("home".to_owned(), "lea@home.example".to_owned()),
            ("work".to_owned(), "lea@work.example".to_owned())
        ]
    );
}

/// The contacts screen with its chosen contact changed by `change`.
fn chosen(change: impl FnOnce(&mut mail_engine::contacts::Contact)) -> Runtime<State> {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    let mut people = std::mem::take(&mut s.contacts.people).to_vec();
    people[0].provider_key = Some("chosen".into());
    change(&mut people[0]);
    s.contacts.selected = Some("chosen".into());
    s.contacts.people = people.into_iter().collect();
    runtime(s, 1180.)
}

fn shown(rt: &Runtime<State>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.text).collect()
}

#[test]
fn a_website_with_another_scheme_should_not_open_as_a_web_page() {
    let rt = chosen(|person| {
        person.card.urls = vec![
            mail_core::CardField::new("", "ftp://files.example.org"),
            mail_core::CardField::new("", "mailto:alex@example.org"),
            mail_core::CardField::new("", "sms:12345"),
        ];
    });
    assert!(rt.find("contact-website-0").is_none());
    assert!(rt.find("contact-website-1").is_none());
    assert!(rt.find("contact-website-2").is_none());
}

#[test]
fn a_bare_website_with_a_port_should_open_as_a_web_page() {
    let rt = chosen(|person| {
        person.card.urls = vec![mail_core::CardField::new("", "example.org:8443/team")];
    });
    assert!(rt.find("contact-website-0").is_some());
}

#[test]
fn a_contact_with_only_a_phone_should_show_its_label_under_it() {
    let rt = chosen(|person| {
        person.name.clear();
        person.email.clear();
        person.card = mail_core::ContactCard {
            phones: vec![mail_core::CardField::new("mobile", "+49 151 5550 1234")],
            ..Default::default()
        };
    });
    let shown = shown(&rt);
    assert!(shown.iter().any(|t| t == "Mobile"), "{shown:?}");
}

#[test]
fn a_contact_with_only_an_organization_should_be_listed_and_shown_by_it() {
    let rt = chosen(|person| {
        person.name.clear();
        person.email.clear();
        person.card = mail_core::ContactCard {
            organization: "Coastal Review".into(),
            title: "Desk".into(),
            ..Default::default()
        };
    });
    let shown = shown(&rt);
    let named = shown.iter().filter(|t| *t == "Coastal Review").count();
    assert_eq!(named, 2, "the list row and the heading: {shown:?}");
    assert!(shown.iter().any(|t| t == "Desk"), "{shown:?}");
}

#[test]
fn the_primary_address_should_show_its_label() {
    let rt = contacts(1180.);
    let shown: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(
        shown.iter().any(|t| t == "avery@example.org · Work"),
        "{shown:?}"
    );
}
