use crate::{i18n::Label, state::State};
use mail_core::Uuid;
use mail_engine::rules::{Condition, Destination, FilingRule};
use rune::TextEdit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Account,
    Destination,
    Field(Uuid),
    Comparison(Uuid),
}

#[derive(Default)]
pub struct Rules {
    pub items: Vec<FilingRule>,
    pub editor: Option<RuleForm>,
    pub picker: Option<Picker>,
    pub deleting: Option<Uuid>,
    detached_input: TextEdit,
}
pub struct EditableCondition {
    pub id: Uuid,
    pub term: Condition,
    pub input: TextEdit,
}
impl From<Condition> for EditableCondition {
    fn from(term: Condition) -> Self {
        Self {
            id: Uuid::new_v4(),
            input: TextEdit::new(&term.value),
            term,
        }
    }
}
pub struct RuleForm {
    pub rule: FilingRule,
    pub groups: Vec<Vec<EditableCondition>>,
    pub actions_tab: bool,
}
impl From<FilingRule> for RuleForm {
    fn from(rule: FilingRule) -> Self {
        let mut groups = rule
            .condition_groups()
            .into_iter()
            .map(|g| g.into_iter().map(Into::into).collect())
            .collect::<Vec<Vec<_>>>();
        if groups[0].is_empty() {
            groups[0].push(Condition::default().into())
        }
        Self {
            rule,
            groups,
            actions_tab: false,
        }
    }
}
impl RuleForm {
    pub fn term(&mut self, id: Uuid) -> Option<&mut EditableCondition> {
        self.groups.iter_mut().flatten().find(|t| t.id == id)
    }
    pub fn values(&self) -> FilingRule {
        FilingRule {
            sender: String::new(),
            subject: String::new(),
            groups: self
                .groups
                .iter()
                .map(|g| {
                    g.iter()
                        .map(|t| Condition {
                            value: t.input.text.trim().into(),
                            ..t.term.clone()
                        })
                        .collect()
                })
                .collect(),
            ..self.rule.clone()
        }
    }
}
impl Rules {
    pub fn text(&mut self, id: Uuid) -> &mut TextEdit {
        self.editor
            .as_mut()
            .and_then(|f| f.term(id))
            .map(|t| &mut t.input)
            .unwrap_or(&mut self.detached_input)
    }
}
impl State {
    pub fn open_rules(&mut self) {
        self.open_settings();
        self.settings_tab(crate::settings::Tab::Rules);
    }
    pub fn load_rules(&mut self) {
        self.rules = Rules::default();
        self.notice.clear();
        self.run(
            Label::Working,
            |e| e.filing_rules(),
            |s, items| s.rules.items = items,
        );
    }
    pub fn rule_from_message(&mut self, account: Uuid, sender: &str) {
        self.open_rules();
        self.edit_rule(FilingRule::from_message(account, sender));
    }
    pub fn edit_rule(&mut self, rule: FilingRule) {
        self.rules.editor = Some(rule.into());
        self.rules.picker = None;
        self.rules.deleting = None;
        self.notice.clear();
    }
    pub fn save_rule_form(&mut self) {
        let Some(form) = &mut self.rules.editor else {
            return;
        };
        let rule = form.values();
        if rule.groups.iter().flatten().any(|t| t.value.is_empty()) {
            form.actions_tab = false;
            self.rules.picker = None;
            self.notice = Label::RuleNeedText.get().into();
            return;
        }
        if rule.tag_only && rule.tags.is_empty() {
            form.actions_tab = true;
            self.rules.picker = None;
            self.notice = Label::RuleNeedAction.get().into();
            return;
        }
        self.store_rule(rule);
    }
    pub fn store_rule(&mut self, rule: FilingRule) {
        self.run(
            Label::Working,
            move |e| {
                e.save_filing_rule(&rule)?;
                e.filing_rules()
            },
            |s, items| {
                s.rules = Rules {
                    items,
                    ..Default::default()
                };
            },
        );
    }
    pub fn delete_rule(&mut self, id: Uuid) {
        self.run(
            Label::Working,
            move |e| {
                e.remove_filing_rule(id)?;
                e.filing_rules()
            },
            |s, items| {
                s.rules = Rules {
                    items,
                    ..Default::default()
                }
            },
        );
    }
    pub fn rules_back(&mut self) {
        self.rules.editor = None;
        self.rules.picker = None;
        self.rules.deleting = None;
        self.notice.clear();
    }
}
pub fn scene(s: &mut State) {
    crate::scenes::mailbox(s);
    s.open_rules();
    let [editorial, ..] = crate::scenes::tags(s);
    s.rules.items = vec![FilingRule {
        groups: vec![vec![
            Condition::new(
                mail_engine::rules::Field::SenderDomain,
                mail_engine::rules::Comparison::Equals,
                "studio.example",
            ),
            Condition::new(
                mail_engine::rules::Field::Subject,
                mail_engine::rules::Comparison::Contains,
                "proof",
            ),
        ]],
        tags: vec![editorial],
        destination: Destination::ReplyLater,
        ..Default::default()
    }];
}
