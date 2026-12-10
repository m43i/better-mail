use super::*;
use crate::{
    filing_rules::EditableCondition,
    ui::tags::{swatch, tag_color},
};
use mail_engine::rules::{Comparison, Condition, Field};
use rune::Color;

const FIELDS: [(Field, L); 5] = [
    (Field::Subject, L::Subject),
    (Field::Body, L::RuleBody),
    (Field::Sender, L::From),
    (Field::SenderDomain, L::RuleDomain),
    (Field::Recipient, L::To),
];
const OPERATORS: [(Comparison, L, L); 4] = [
    (Comparison::Contains, L::RuleContains, L::RuleNotContains),
    (Comparison::Equals, L::RuleEquals, L::RuleNotEquals),
    (Comparison::StartsWith, L::RuleStarts, L::RuleNotStarts),
    (Comparison::EndsWith, L::RuleEnds, L::RuleNotEnds),
];

pub(super) fn summary(rule: &FilingRule) -> String {
    let and = format!(" {} ", L::RuleAnd.get());
    let or = format!(" {} ", L::RuleOr.get());
    rule.condition_groups()
        .iter()
        .map(|g| {
            g.iter()
                .map(|term| {
                    let field = FIELDS.iter().find(|(f, _)| *f == term.field).unwrap().1;
                    let (_, yes, no) = OPERATORS
                        .iter()
                        .find(|(op, ..)| *op == term.comparison)
                        .unwrap();
                    let op = if term.negated { no } else { yes };
                    format!("{} {} “{}”", field.get(), op.get(), term.value)
                })
                .collect::<Vec<_>>()
                .join(&and)
        })
        .collect::<Vec<_>>()
        .join(&or)
}

pub(super) fn tabs(form: &RuleForm, p: Palette) -> El {
    let mut bar = row()
        .w_full()
        .gap(6.)
        .padding(8.)
        .role("tablist")
        .border_sides([0., 0., 1., 0.], p.rule);
    for (actions, title, key) in [
        (false, L::RuleConditions, "rule-conditions"),
        (true, L::RuleActions, "rule-actions"),
    ] {
        let active = actions == form.actions_tab;
        let target = row()
            .grow(1.)
            .h(34.)
            .center()
            .radius(6.)
            .fill(if active {
                p.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(p.hover)
            .child(label(
                title.get(),
                NAV_ON,
                if active { p.ink } else { p.muted },
            ));
        bar = bar.child(
            press(target, key, title.get(), move |s| {
                if let Some(f) = &mut s.rules.editor {
                    f.actions_tab = actions;
                }
                s.rules.picker = None;
            })
            .role("tab")
            .focus_selected(active),
        );
    }
    bar
}

pub(super) fn conditions(s: &State, p: Palette, f: &RuleForm) -> El {
    let accounts = std::iter::once((None, L::RuleAllAccounts.get()))
        .chain(s.accounts.iter().map(|a| (Some(a.id), a.email.as_str())))
        .map(|(id, name)| (id, format!("rule-account-{}", id.unwrap_or_default()), name));
    let mut body = col().w_full().min_w(0.).gap(12.).child(form_row(
        p,
        L::RuleScope.get(),
        picker(
            s,
            p,
            Picker::Account,
            "rule-account",
            f.rule.account,
            accounts,
            |f, id| f.rule.account = id,
        ),
    ));
    for (group_index, group) in f.groups.iter().enumerate() {
        if group_index > 0 {
            body = body.child(join_label(p, L::RuleOr));
        }
        let mut block = col()
            .w_full()
            .min_w(0.)
            .gap(8.)
            .padding(10.)
            .radius(8.)
            .border(1., p.rule);
        for (index, term) in group.iter().enumerate() {
            if index > 0 {
                block = block.child(join_label(p, L::RuleAnd));
            }
            block = block.child(condition(s, p, term, f.groups.len() > 1 || group.len() > 1));
        }
        let add = button(
            p,
            &format!("rule-and-{group_index}"),
            L::RuleAddAnd,
            false,
            move |s| {
                if let Some(g) = s
                    .rules
                    .editor
                    .as_mut()
                    .and_then(|f| f.groups.get_mut(group_index))
                {
                    g.push(Condition::default().into());
                }
                s.rules.picker = None;
            },
        );
        body = body.child(block.child(row().child(add)));
    }
    body.child(row().child(button(p, "rule-or", L::RuleAddOr, false, |s| {
        if let Some(f) = &mut s.rules.editor {
            f.groups.push(vec![Condition::default().into()]);
        }
        s.rules.picker = None;
    })))
}
fn join_label(p: Palette, join: L) -> El {
    row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(label(join.get(), META, p.muted))
        .child(el().grow(1.).h(1.).fill(p.rule))
}

fn condition(s: &State, p: Palette, t: &EditableCondition, removable: bool) -> El {
    let id = t.id;
    let field = picker(
        s,
        p,
        Picker::Field(id),
        &format!("rule-field-{id}"),
        t.term.field,
        FIELDS
            .into_iter()
            .enumerate()
            .map(|(i, (v, l))| (v, format!("field-{id}-{i}"), l.get())),
        move |f, v| {
            if let Some(t) = f.term(id) {
                t.term.field = v;
            }
        },
    );
    let operator = picker(
        s,
        p,
        Picker::Comparison(id),
        &format!("rule-op-{id}"),
        (t.term.comparison, t.term.negated),
        OPERATORS
            .into_iter()
            .enumerate()
            .flat_map(|(i, (op, yes, no))| {
                [(false, yes), (true, no)]
                    .map(|(neg, l)| ((op, neg), format!("op-{id}-{i}-{neg}"), l.get()))
            }),
        move |f, (op, neg)| {
            if let Some(t) = f.term(id) {
                t.term.comparison = op;
                t.term.negated = neg;
            }
        },
    );
    let fields = row()
        .w_full()
        .flex_wrap()
        .gap(6.)
        .child(field.w(0.).grow(1.).min_w(145.).self_start())
        .child(operator.w(0.).grow(1.).min_w(175.).self_start());
    let input = form_input(&t.input, p, &format!("rule-value-{id}"), L::RuleValue.get())
        .on_edit(move |s: &mut State| s.rules.text(id));
    let mut value = row()
        .w_full()
        .gap(4.)
        .center_y()
        .child(input.w(0.).min_w(0.).grow(1.));
    if removable {
        value = value.child(icon_button(
            p,
            &format!("rule-remove-{id}"),
            L::RuleRemoveTerm,
            &CLOSE,
            move |s| {
                if let Some(f) = &mut s.rules.editor {
                    for group in &mut f.groups {
                        group.retain(|t| t.id != id);
                    }
                    f.groups.retain(|g| !g.is_empty());
                }
                s.rules.picker = None;
            },
        ));
    }
    col().w_full().gap(6.).child(fields).child(value)
}

pub(super) fn actions(s: &State, p: Palette, f: &RuleForm) -> El {
    let choices = [
        (None, "rule-stay", L::RuleKeepFolder),
        (Some(Destination::ReplyLater), "rule-later", L::ReplyLater),
        (Some(Destination::SetAside), "rule-aside", L::SetAside),
        (Some(Destination::Feed), "rule-feed", L::Feed),
        (Some(Destination::PaperTrail), "rule-paper", L::PaperTrail),
    ]
    .into_iter()
    .map(|(v, k, l)| (v, k.to_owned(), l.get()));
    let location = picker(
        s,
        p,
        Picker::Destination,
        "rule-destination",
        (!f.rule.tag_only).then_some(f.rule.destination),
        choices,
        |f, d| {
            f.rule.tag_only = d.is_none();
            if let Some(d) = d {
                f.rule.destination = d;
            }
        },
    );
    let mut tags = row().w_full().min_w(0.).gap(6.).flex_wrap();
    for tag in s.tags.book.tags() {
        let id = tag.id;
        let on = f.rule.tags.contains(&id);
        let color = tag_color(tag.color, p);
        let item = row()
            .min_h(32.)
            .max_w(240.)
            .px(9.)
            .gap(6.)
            .center_y()
            .radius(7.)
            .border(1., if on { color } else { p.line })
            .fill(if on { p.card.mix(color, 0.12) } else { p.bg })
            .child(swatch(color, 9.))
            .child(label(&tag.name, NAV, p.ink).truncate().shrink())
            .children(on.then(|| icon(&super::super::CHECK, 13.).color(p.ink)));
        tags = tags.child(
            press(item, format!("rule-tag-{id}"), &tag.name, move |s| {
                if let Some(f) = &mut s.rules.editor {
                    if f.rule.tags.contains(&id) {
                        f.rule.tags.retain(|t| *t != id)
                    } else {
                        f.rule.tags.push(id)
                    }
                }
            })
            .role("checkbox")
            .checked(on),
        );
    }
    tags = tags.child(icon_button(p, "rule-new-tag", L::NewTag, &PLUS, |s| {
        s.new_tag(None, "rule-new-tag")
    }));
    col()
        .w_full()
        .gap(14.)
        .child(form_row(p, L::RuleDestination.get(), location))
        .child(form_row(p, L::Tags.get(), tags))
}
