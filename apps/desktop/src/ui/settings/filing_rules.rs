use super::pages::{HINT, PAD, group};
use crate::ui::components::*;
use crate::{
    filing_rules::{Picker, RuleForm},
    i18n::Label as L,
    state::State,
};
use mail_engine::rules::{Destination, FilingRule};
mod builder;
use rune::{El, col, el, icon, row};
glyph!(
    RULE_ICON,
    "M3 6h7 M14 6h7 M3 12h11 M18 12h3 M3 18h3 M10 18h11 M12 4v4 M16 10v4 M8 16v4"
);
fn destination(d: Destination) -> L {
    match d {
        Destination::ReplyLater => L::ReplyLater,
        Destination::SetAside => L::SetAside,
        Destination::Feed => L::Feed,
        Destination::PaperTrail => L::PaperTrail,
    }
}
pub fn view(s: &State, p: Palette) -> El {
    if let Some(form) = &s.rules.editor {
        return editor(s, p, form);
    }
    let head = row()
        .w_full()
        .gap(16.)
        .px(PAD)
        .py(12.)
        .center_y()
        .child(
            label(L::RulesHint.get(), NAV, p.ink)
                .key("rules-intro")
                .min_w(0.)
                .grow(1.)
                .wrap(),
        )
        .child(primary_icon_button(
            p,
            "rule-add",
            L::NewFilingRule,
            &PLUS,
            |s| s.edit_rule(FilingRule::default()),
        ));
    let mut list = group(p).key("rule-list").clip_rounded(9.).child(head);
    if s.rules.items.is_empty() && s.busy.is_none() {
        list = list.child(
            label(L::NoRules.get(), NAV, p.muted)
                .padding(PAD)
                .border_sides([1., 0., 0., 0.], p.rule),
        );
    }
    for rule in &s.rules.items {
        list = list.child(rule_row(s, p, rule));
    }
    list
}

fn scope(s: &State, account: Option<mail_core::Uuid>) -> &str {
    s.accounts
        .iter()
        .find(|a| Some(a.id) == account)
        .map_or(L::RuleAllAccounts.get(), |a| &a.email)
}
fn rule_row(s: &State, p: Palette, rule: &FilingRule) -> El {
    let key = rule.id;
    let title = builder::summary(rule);
    let mut notes = vec![scope(s, rule.account).to_owned()];
    if !rule.tag_only {
        notes.push(destination(rule.destination).get().into());
    }
    notes.extend(
        rule.tags
            .iter()
            .filter_map(|id| s.tags.book.get(*id))
            .map(|t| t.name.clone()),
    );
    let needs_tag = rule.tag_only && rule.tags.is_empty();
    if needs_tag {
        notes.push(L::RuleNeedAction.get().into());
    }
    let note = notes.join(" · ");
    let edit = rule.clone();
    let mut toggled = rule.clone();
    toggled.enabled = !toggled.enabled;
    let active = rule.enabled && !needs_tag;
    let caption = if active { L::PauseRule } else { L::EnableRule };
    let details = col()
        .min_w(0.)
        .grow(1.)
        .min_h(44.)
        .gap(3.)
        .py(5.)
        .child(
            label(&title, NAV_ON, if rule.enabled { p.ink } else { p.muted })
                .key(format!("rule-name-{key}"))
                .truncate(),
        )
        .child(label(note, HINT, p.muted).wrap());
    let toggle = press(
        row().min_h(36.).center().child(switch_track(p, active)),
        format!("rule-toggle-{key}"),
        caption.get(),
        move |s| {
            if needs_tag {
                s.edit_rule(FilingRule {
                    enabled: true,
                    ..toggled.clone()
                });
                if let Some(form) = &mut s.rules.editor {
                    form.actions_tab = true;
                }
            } else {
                s.store_rule(toggled.clone());
            }
        },
    )
    .role("switch")
    .checked(active)
    .help(caption.get());
    row()
        .w_full()
        .min_w(0.)
        .gap(14.)
        .px(PAD)
        .py(6.)
        .center_y()
        .border_sides([1., 0., 0., 0.], p.rule)
        .child(
            press(details, format!("rule-edit-{key}"), &title, move |s| {
                s.edit_rule(edit.clone())
            })
            .hover(p.hover)
            .help(L::Edit.get()),
        )
        .child(toggle)
}

fn editor(s: &State, p: Palette, f: &RuleForm) -> El {
    let tabs = builder::tabs(f, p);
    let body = if f.actions_tab {
        builder::actions(s, p, f)
    } else {
        builder::conditions(s, p, f)
    };
    let key = f.rule.id;
    let saved = s.rules.items.iter().any(|r| r.id == key);
    let deleting = s.rules.deleting == Some(key);
    let footer = if deleting {
        col()
            .w_full()
            .gap(10.)
            .child(label(L::DeleteRuleHint.get(), NAV, p.ink).wrap())
            .child(
                row()
                    .w_full()
                    .gap(6.)
                    .justify_end()
                    .child(button(p, "rule-keep", L::Cancel, false, |s| {
                        s.rules.deleting = None
                    }))
                    .child(button(
                        p,
                        "confirm-rule-delete",
                        L::Delete,
                        true,
                        move |s| s.delete_rule(key),
                    )),
            )
    } else {
        row()
            .w_full()
            .gap(8.)
            .center_y()
            .children(saved.then(|| {
                icon_button(
                    p,
                    &format!("rule-delete-{key}"),
                    L::Delete,
                    &TRASH,
                    move |s| s.rules.deleting = Some(key),
                )
            }))
            .child(el().grow(1.))
            .child(button(p, "rules-back", L::Cancel, false, State::rules_back))
            .child(button(p, "rule-save", L::Save, true, State::save_rule_form))
    };
    group(p).child(tabs).child(body.padding(PAD)).child(
        footer
            .px(PAD)
            .py(10.)
            .border_sides([1., 0., 0., 0.], p.rule),
    )
}

fn picker<'a, T: Copy + PartialEq + 'static>(
    s: &State,
    p: Palette,
    kind: Picker,
    key: &str,
    current: T,
    items: impl Iterator<Item = (T, String, &'a str)>,
    apply: impl Fn(&mut RuleForm, T) + Copy + 'static,
) -> El {
    let open = s.rules.picker == Some(kind);
    let mut name = "";
    let mut choices = col().w_full().gap(2.);
    for (value, key, title) in items {
        let on = current == value;
        if on {
            name = title;
        }
        if open {
            let item = row()
                .w_full()
                .min_h(32.)
                .px(10.)
                .gap(6.)
                .radius(5.)
                .center_y()
                .hover(p.hover)
                .child(label(title, NAV, p.ink).grow(1.).min_w(0.).wrap())
                .children(on.then(|| icon(&super::CHECK, 15.).color(p.accent)));
            choices = choices.child(
                press(item, key, title, move |s| {
                    if let Some(form) = &mut s.rules.editor {
                        apply(form, value);
                    }
                    s.rules.picker = None;
                })
                .role("radio")
                .checked(on),
            );
        }
    }
    let trigger = row()
        .w_full()
        .min_h(38.)
        .px(12.)
        .gap(8.)
        .radius(7.)
        .center_y()
        .hover(p.hover)
        .child(label(name, BODY, p.ink).grow(1.).min_w(0.).truncate())
        .child(icon(&DOWN, 14.).color(p.muted));
    col()
        .w_full()
        .radius(7.)
        .fill(p.bg)
        .border(1., p.line)
        .child(
            press(trigger, key, name, move |s| {
                s.rules.picker = (!open).then_some(kind)
            })
            .expanded(open),
        )
        .children(open.then(|| choices.padding(4.).border_sides([1., 0., 0., 0.], p.rule)))
}
