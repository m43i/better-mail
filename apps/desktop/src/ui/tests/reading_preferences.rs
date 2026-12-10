use super::*;
use mail_engine::threads::Pile;

fn scene() -> State {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.selected = None;
    // A manually merged conversation has a newer message in the first account
    // and a second message in the other account, plus a previous reply in the first.
    let mut threads: Vec<_> = s.book.conversations().cloned().collect();
    let second = threads.remove(
        threads
            .iter()
            .position(|t| t.members[0].key.id == "3")
            .unwrap(),
    );
    let first = threads.iter_mut().find(|t| t.members.len() == 2).unwrap();
    let earlier = first.members.last().unwrap().mail.clone();
    s.sections
        .get_mut(&first.members[0].key.account)
        .unwrap()
        .page
        .messages
        .push(earlier.clone());
    s.page.messages.push(earlier);
    first.members.splice(1..1, second.members);
    first.name = "Winter edition".into();
    s.book = threads.into_iter().collect();
    s
}
fn redraw(rt: &mut Runtime<State>) {
    rt.invalidate();
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
}

#[test]
fn reading_preferences_change_live_density_and_previews() {
    let s = scene();
    let id = s.accounts[0].id;
    let key = format!("message-{id}-0");
    let preview = format!("snippet-{id}-Inbox-0");
    let mut rt = runtime(s, 1180.);
    let height = rt.presented(&key).unwrap().0[3];
    assert!(rt.presented(&preview).is_some());
    rt.state.preferences.compact_list = true;
    redraw(&mut rt);
    let compact = rt.presented(&key).unwrap().0[3];
    assert!(height - compact >= 12.);
    assert!(rt.presented(&preview).is_some());
    rt.state.preferences.show_snippets = false;
    redraw(&mut rt);
    assert!(rt.find(&preview).is_none());
    assert!(rt.presented(&key).unwrap().0[3] < compact);
}

#[test]
fn grouping_toggles_preserve_private_threads_and_order_across_accounts_folders_search_and_piles() {
    let s = scene();
    let id = s.accounts[0].id;
    let other = s.accounts[1].id;
    let first = format!("message-{id}-0");
    let second = format!("message-{other}-3");
    let earlier = format!("message-{id}-5");
    let mut rt = runtime(s, 1180.);
    assert!(rt.find(&first).is_some() && rt.find(&second).is_none() && rt.find(&earlier).is_none());
    rt.state.preferences.group_by_conversation = false;
    redraw(&mut rt);
    assert!(rt.find(&first).unwrap().1 < rt.find(&second).unwrap().1);
    assert!(rt.find(&second).unwrap().1 < rt.find(&earlier).unwrap().1);
    rt.state.unified = false;
    rt.state.filters.applied = mail_core::MailSearch::parse("subject:\"Winter edition\"").unwrap();
    redraw(&mut rt);
    assert!(rt.find(&first).is_some() && rt.find(&earlier).is_some());
    rt.state.preferences.group_by_conversation = true;
    redraw(&mut rt);
    assert!(rt.find(&first).is_some() && rt.find(&earlier).is_none());
    for pile in [Pile::SetAside, Pile::ReplyLater] {
        let mut book: Vec<_> = rt.state.book.conversations().cloned().collect();
        let thread = book
            .iter_mut()
            .find(|t| t.name == "Winter edition")
            .unwrap();
        assert_eq!(thread.members.len(), 3);
        thread.pile = pile;
        rt.state.book = book.into_iter().collect();
        rt.state.unified = true;
        rt.state.pile = pile;
        rt.state.preferences.group_by_conversation = false;
        redraw(&mut rt);
        assert!(rt.find(&first).unwrap().1 < rt.find(&second).unwrap().1);
        assert!(rt.find(&second).unwrap().1 < rt.find(&earlier).unwrap().1);
        rt.state.preferences.group_by_conversation = true;
        redraw(&mut rt);
        assert!(
            rt.find(&first).is_some() && rt.find(&second).is_none() && rt.find(&earlier).is_none()
        );
    }
}
