#[path = "../../src/searched_text/declarations.rs"]
mod declarations;

use ddo_model::effect_names::{addressable_effect_names, EffectNames};
use ddo_model::enums::SearchedKind;
use ddo_model::search_words::{Section, TypedSearch};
use declarations::{Fields, LeftOut, Rule};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub(super) struct RequiredWords {
    effects: BTreeMap<i64, EffectNames>,
    grants: BTreeMap<i64, Vec<i64>>,
}

impl RequiredWords {
    pub(super) fn new(db: &Connection) -> Self {
        let mut grants = BTreeMap::<_, Vec<_>>::new();
        let mut statement = db.prepare("SELECT effect_id,target_effect_id FROM effect_bonuses").unwrap();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            grants.entry(row.get(0).unwrap()).or_default().push(row.get(1).unwrap());
        }
        Self { effects: addressable_effect_names(db).unwrap(), grants }
    }

    pub(super) fn check(&self, kind: SearchedKind, id: i64, record: &Value, stored: &str) {
        let words = stored.split_whitespace().collect();
        let check = RecordWords { words, names: self, root: record };
        check.require_fields(record, declarations::fields(kind), &format!("{} {id}", kind.table_name()));
    }
}

struct RecordWords<'a> {
    words: HashSet<&'a str>,
    names: &'a RequiredWords,
    root: &'a Value,
}

impl RecordWords<'_> {
    fn require(&self, path: &str, section: Option<Section>, text: &str) {
        if let Some(typed) = TypedSearch::from_text(text) {
            for word in typed.distinct_words() {
                assert!(self.words.contains(word.as_str()), "{path} {section:?} missing {word:?} from {text:?}");
            }
        }
    }

    fn effect(&self, path: &str, id: i64, depth: usize) {
        for name in self.names.effects[&id].all() {
            self.require(path, Some(Section::Gives), name);
        }
        if depth > 0 {
            for &grant in self.names.grants.get(&id).into_iter().flatten() {
                self.effect(path, grant, depth - 1);
            }
        }
    }

    fn require_fields(&self, record: &Value, fields: Fields, parent: &str) {
        for &(keys, rule) in fields {
            for &key in keys {
                let field = &record[key];
                if field.is_null() {
                    continue;
                }
                let path = format!("{parent}.{key}");
                let values = field.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(field));
                for value in values.iter().filter(|v| !v.is_null()) {
                    self.require_field(record, rule, key, value, &path);
                }
            }
        }
    }

    fn require_field(&self, record: &Value, rule: Rule, key: &str, value: &Value, path: &str) {
        use Rule::*;
        if let Member(_, _) = rule {
            if let Some(name) = value["name"].as_str() {
                self.require(path, Some(Section::Members), name);
            }
            return;
        }
        if !matches!(rule.omission(), None | Some(LeftOut::Repeats)) {
            return;
        }
        if let Enchantment(section, children) = rule {
            self.require_fields(value, children, &format!("{path} ({section:?})"));
            return;
        }
        if let Some(children) = rule.children() {
            self.require_fields(value, children, path);
            return;
        }
        let text = || value.as_str().unwrap_or_else(|| panic!("{path} expected text, got {value}"));
        match rule {
            Omit(LeftOut::Repeats) => match value {
                Value::Bool(false) => {}
                Value::Bool(true) => self.require(path, None, key.strip_prefix("is_").unwrap_or(key)),
                Value::Number(number) => self.require(path, None, &number.to_string()),
                _ => self.require(path, None, text()),
            },
            Name => self.require(path, None, text()),
            Text(section) => self.require(path, Some(section), text()),
            QuestLoot => {
                if let Some(label) = declarations::quest_loot_label(record, text()) {
                    self.require(path, Some(Section::Sought), label);
                }
            }
            Flag(section, label) if value == true => self.require(path, Some(section), label),
            Figure(label) => self.require(path, Some(Section::Figures), &format!("{label} {value}")),
            EffectNames => self.effect(path, value.as_i64().unwrap(), 2),
            Template => self.require(
                path,
                Some(Section::Details),
                &ddo_model::effect_line::EffectLineAmounts::default().fill_template(text(), ""),
            ),
            BonusType(section) => {
                self.require(path, Some(section), text());
                if let Some(word) = ddo_api::bonus_type_line_word(text(), None, ddo_api::BonusTypeWording::Enchantment)
                {
                    self.require(path, Some(section), word);
                }
            }
            TextWhen(section, condition) if condition.on_card(self.root, record) => {
                self.require(path, Some(section), text())
            }
            _ => {}
        }
    }
}
