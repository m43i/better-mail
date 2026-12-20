//! Choosing rows with real pointer gestures and filing them by dragging onto the sidebar.
use super::*;
use crate::selection::DropTarget;
use mail_engine::threads::{MessageKey, Pile};
use rune::{Mods, PhysicalInput};

fn frames(rt: &mut Runtime<State>, n: usize) {
    for _ in 0..n {
        rt.frame(1. / 60.);
    }
}

fn row_key(account: mail_core::Uuid, id: &str) -> MessageKey {
    MessageKey {
        account,
        folder: "Inbox".into(),
        id: id.into(),
    }
}

fn click_with(rt: &mut Runtime<State>, key: &str, mods: Mods) {
    rt.physical_input(PhysicalInput::Modifiers(mods));
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    // Handlers run between frames, with the modifiers held then.
    rt.frame(1. / 60.);
    rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
    frames(rt, 20);
}

/// Presses a row and drags it to `to` in small steps, as a hand would, then releases.
fn drag_to(rt: &mut Runtime<State>, from: &str, to: (f32, f32), release: bool) {
    let (x, y) = rt.find(from).expect(from);
    rt.pointer_down(x, y);
    rt.frame(1. / 60.);
    let steps = 16;
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        rt.pointer_move(x + (to.0 - x) * t, y + (to.1 - y) * t);
        rt.frame(1. / 60.);
    }
    if release {
        rt.pointer_up(to.0, to.1);
        frames(rt, 30);
    }
}

fn inbox() -> (State, mail_core::Uuid, mail_core::Uuid) {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    crate::scenes::tags(&mut s);
    s.clear_reader();
    let (a, b) = (s.accounts[0].id, s.accounts[1].id);
    (s, a, b)
}

const PRIMARY: Mods = Mods {
    cmd: true,
    ctrl: true,
    shift: false,
    alt: false,
    logo: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    cmd: false,
    ctrl: false,
    alt: false,
    logo: false,
};

/// Whether the row card labelled `subject` reports itself selected to assistive technology.
fn reads_selected(rt: &Runtime<State>, subject: &str) -> bool {
    rt.accessibility_tree()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == rune::accesskit::Role::Button && n.label() == Some(subject))
        .is_some_and(|(_, n)| n.is_selected() == Some(true))
}

#[test]
fn modifier_clicks_choose_rows_and_show_the_bulk_toolbar() {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("bulk-actions").is_none());
    click_with(&mut rt, &format!("message-{a}-0"), PRIMARY);
    click_with(&mut rt, &format!("message-{a}-1"), SHIFT);
    assert_eq!(
        rt.state.selected_rows(),
        vec![row_key(a, "0"), row_key(b, "3"), row_key(a, "1")]
    );
    assert!(rt.state.selected.is_none(), "choosing rows opens nothing");
    assert!(rt.find("bulk-actions").is_some());
    assert!(rt.find("selection-summary").is_some());
    click_with(&mut rt, &format!("message-{b}-3"), PRIMARY);
    assert_eq!(rt.state.selected_rows().len(), 2);
    press(&mut rt, "clear-selection");
    assert!(!rt.state.selecting());
    assert!(rt.find("bulk-actions").is_none());
}

#[test]
fn rows_are_full_cards_without_check_boxes_and_show_their_selection_on_the_card() {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("select-messages").is_none());
    click_with(&mut rt, &format!("message-{b}-3"), Mods::default());
    click_with(&mut rt, &format!("message-{a}-2"), SHIFT);
    assert_eq!(rt.state.selected_rows().len(), 4, "Shift selects the range");
    for (account, id) in [(a, "0"), (b, "3"), (a, "1"), (b, "4"), (a, "2")] {
        assert!(rt.find(&format!("select-message-{account}-{id}")).is_none());
    }
    assert!(reads_selected(&rt, "Revised proofs for the winter issue"));
    assert!(!reads_selected(&rt, "Field notes from the coast"));
    // Each card spans the list; no gutter is kept for a marker.
    let list = rt.presented("messages").expect("list").0;
    let card = rt.presented(&format!("message-{a}-0")).expect("row").0;
    assert!(
        (card[2] - (list[2] - 16.)).abs() < 0.5,
        "{card:?} in {list:?}"
    );
}

#[test]
fn ctrl_or_cmd_a_selects_every_listed_row_and_escape_clears_it() {
    let (s, _, _) = inbox();
    let mut rt = runtime(s, 1180.);
    // Through the app's own shortcut handler, as the window delivers them.
    let key = |rt: &mut Runtime<State>, key, mods| {
        let event = rune::KeyEvent { key, mods };
        rt.update(|s, tx| assert!(crate::shortcut(s, &event, tx)));
        frames(rt, 10);
    };
    key(&mut rt, rune::Key::Command('a'), PRIMARY);
    assert_eq!(rt.state.selected_rows().len(), 5);
    assert!(rt.find("bulk-actions").is_some());
    key(&mut rt, rune::Key::Escape, Mods::default());
    assert!(!rt.state.selecting());
    assert!(rt.find("bulk-actions").is_none());
}

#[test]
fn bulk_actions_file_the_chosen_rows() {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    click_with(&mut rt, &format!("message-{a}-0"), PRIMARY);
    click_with(&mut rt, &format!("message-{b}-4"), PRIMARY);
    press(&mut rt, "bulk-later");
    press(&mut rt, "return-none");
    assert!(rt.find(&format!("message-{a}-0")).is_none());
    assert!(rt.find(&format!("message-{b}-4")).is_none());
    assert!(!rt.state.selecting());
    let filed = |rt: &Runtime<State>, k| rt.state.thread_for(&k).unwrap().pile;
    assert_eq!(filed(&rt, row_key(a, "0")), Pile::ReplyLater);
    assert_eq!(filed(&rt, row_key(b, "4")), Pile::ReplyLater);
    // The move menu offers each chosen account's folders.
    click_with(&mut rt, &format!("message-{a}-1"), PRIMARY);
    click_with(&mut rt, &format!("message-{b}-3"), PRIMARY);
    press(&mut rt, "bulk-move");
    assert!(rt.find(&format!("bulk-folder-{a}-Archive")).is_some());
    assert!(rt.find(&format!("bulk-folder-{b}-Archive")).is_some());
    press(&mut rt, &format!("bulk-folder-{b}-Archive"));
    assert!(rt.find(&format!("message-{b}-3")).is_none());
    assert_eq!(
        rt.state.selected_rows(),
        vec![row_key(a, "1")],
        "the other account's row stays chosen"
    );
}

#[test]
fn dragging_the_selection_onto_a_pile_files_every_chosen_conversation() {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    click_with(&mut rt, &format!("message-{a}-0"), PRIMARY);
    click_with(&mut rt, &format!("message-{b}-3"), PRIMARY);
    let target = rt.find("set-aside").expect("set-aside");
    drag_to(&mut rt, &format!("message-{b}-3"), target, false);
    let drag = rt.state.drag.as_ref().expect("a drag is drawn");
    assert_eq!(drag.rows.len(), 2);
    assert!(drag.in_sidebar, "the pile shrinks over the sidebar");
    assert_eq!(drag.target, Some(DropTarget::Pile(Pile::SetAside)));
    assert!(rt.find("drag-card-0").is_some());
    assert!(rt.find("drag-card-1").is_some());
    assert!(rt.find("drag-count").is_some());
    assert!(
        rt.find("drop-count").is_some(),
        "the target shows what it takes"
    );
    rt.pointer_up(target.0, target.1);
    frames(&mut rt, 30);
    assert!(rt.state.drag.is_none());
    assert!(rt.find("drag-card-0").is_none());
    for k in [row_key(a, "0"), row_key(b, "3")] {
        assert_eq!(rt.state.thread_for(&k).unwrap().pile, Pile::SetAside);
    }
    assert!(rt.find(&format!("message-{a}-1")).is_some());
}

#[test]
fn dragging_an_unchosen_row_carries_only_that_row() {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    click_with(&mut rt, &format!("message-{a}-0"), PRIMARY);
    let [editorial, ..] = [mail_core::Uuid::from_u128(41)];
    let target = rt.find(&format!("mail-tag-{editorial}")).expect("tag row");
    drag_to(&mut rt, &format!("message-{b}-4"), target, true);
    let tagged = |rt: &Runtime<State>, k| {
        let t = rt.state.conversation_target(&k).unwrap();
        rt.state.tags.book.has(&t, editorial)
    };
    assert!(tagged(&rt, row_key(b, "4")));
    assert!(!tagged(&rt, row_key(a, "0")));
    assert_eq!(rt.state.selected_rows(), vec![row_key(a, "0")]);
}

#[test]
fn dropping_on_a_folder_moves_only_its_accounts_rows() {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    press(&mut rt, &format!("folders-{a}"));
    click_with(&mut rt, &format!("message-{a}-1"), PRIMARY);
    click_with(&mut rt, &format!("message-{b}-3"), PRIMARY);
    let target = rt.find(&format!("folder-{a}-Archive")).expect("folder");
    drag_to(&mut rt, &format!("message-{a}-1"), target, false);
    let other = rt
        .state
        .drag_plan(&DropTarget::Folder {
            account: a,
            folder: "Archive".into(),
        })
        .unwrap();
    assert_eq!((other.eligible(), other.skipped.other_account), (1, 1));
    rt.pointer_up(target.0, target.1);
    frames(&mut rt, 30);
    assert!(rt.find(&format!("message-{a}-1")).is_none());
    assert!(rt.find(&format!("message-{b}-3")).is_some());
    assert_eq!(rt.state.selected_rows(), vec![row_key(b, "3")]);
    assert!(
        rt.state
            .notice
            .contains(crate::i18n::Label::OtherAccountStays.get()),
        "{}",
        rt.state.notice
    );
}

#[test]
fn a_target_that_takes_nothing_ignores_the_drop() {
    let (s, a, _) = inbox();
    let mut rt = runtime(s, 1180.);
    let target = rt.find("all-inboxes").expect("all inboxes");
    drag_to(&mut rt, &format!("message-{a}-2"), target, false);
    assert_eq!(rt.state.drag.as_ref().unwrap().target, None);
    rt.pointer_up(target.0, target.1);
    frames(&mut rt, 30);
    assert!(rt.find(&format!("message-{a}-2")).is_some());
    assert!(rt.state.drag.is_none());
}

#[test]
fn a_short_press_still_opens_the_message() {
    let (s, _, b) = inbox();
    let mut rt = runtime(s, 1180.);
    press(&mut rt, &format!("message-{b}-4"));
    // Opening focuses the message's account; headless runs have no engine to read it with.
    assert_eq!(rt.state.active, Some(b));
    assert!(rt.state.drag.is_none());
    assert!(!rt.state.selecting());
}

/// Where a drag card is drawn after the pointer jumps 200 pt right and one frame passes.
fn card_after_jump(reduced: bool) -> (f32, f32, f32) {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    rt.set_system_reduced_motion(reduced);
    click_with(&mut rt, &format!("message-{a}-0"), PRIMARY);
    click_with(&mut rt, &format!("message-{b}-3"), PRIMARY);
    drag_to(&mut rt, &format!("message-{b}-3"), (720., 500.), false);
    frames(&mut rt, 90);
    let start = rt.find("drag-card-1").expect("back card").0;
    rt.pointer_move(920., 500.);
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
    let early = rt.find("drag-card-1").unwrap().0;
    frames(&mut rt, 120);
    let settled = rt.find("drag-card-1").unwrap().0;
    rt.pointer_up(920., 500.);
    (start, early, settled)
}

#[test]
fn the_dragged_pile_trails_the_pointer_on_springs() {
    let (start, early, settled) = card_after_jump(false);
    assert!((settled - start - 200.).abs() < 1., "{start} → {settled}");
    assert!(
        early - start < 150.,
        "the back card lags: {start} → {early}"
    );
}

#[test]
fn reduce_motion_keeps_the_pile_under_the_pointer() {
    let (start, early, _) = card_after_jump(true);
    assert!((early - start - 200.).abs() < 1., "{start} → {early}");
}

#[test]
fn the_context_menu_files_the_whole_selection_when_opened_on_a_chosen_row() {
    let (s, a, b) = inbox();
    let mut rt = runtime(s, 1180.);
    let first = format!("message-{a}-0");
    click_with(&mut rt, &first, PRIMARY);
    click_with(&mut rt, &format!("message-{b}-3"), PRIMARY);
    let (x, y) = rt.find(&first).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frames(&mut rt, 20);
    assert!(rt.find("context-reply").is_none());
    press(&mut rt, "context-aside");
    press(&mut rt, "return-none");
    for key in [row_key(a, "0"), row_key(b, "3")] {
        assert_eq!(rt.state.thread_for(&key).unwrap().pile, Pile::SetAside);
    }
}

#[test]
fn trashing_should_hide_the_open_message_before_acknowledgement_and_restore_it_on_error() {
    use crate::state::Action;

    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.preferences.group_by_conversation = false;
    let key = s.selected_key.clone().unwrap();
    let row = format!("message-{}-{}", key.account, key.id);
    let mut rt = runtime(s, 1180.);
    assert!(rt.find(&row).is_some());
    assert!(rt.find("message-content").is_some());
    let mut ticket = 0;
    rt.update(|s, _| ticket = s.stage_message(&key, &Action::Trash));
    frames(&mut rt, 1);
    assert!(rt.find(&row).is_none());
    assert!(rt.find("message-content").is_none());
    rt.update(|s, _| s.finish_message(ticket, &key, &Action::Trash, false));
    frames(&mut rt, 1);
    assert!(rt.find(&row).is_some());
    assert!(rt.find("message-content").is_some());
}
