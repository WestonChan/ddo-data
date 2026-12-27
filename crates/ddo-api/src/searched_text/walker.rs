use super::declarations::{fields, Fields, Rule};
use crate::{bonus_type_line_word, BonusTypeWording};
use anyhow::{Context, Result};
use ddo_model::enums::SearchedKind;
use ddo_model::search_words::{SearchLineCache, SearchableText, Section};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeMap;

pub struct SearchNames {
    lines: SearchLineCache,
    effects: BTreeMap<i64, Vec<String>>,
    packs: BTreeMap<i64, Vec<String>>,
}

impl SearchNames {
    pub fn new(db: &Connection) -> Result<Self> {
        let effects = crate::effect_names::expanded_effect_names(db)?;
        let mut packs = BTreeMap::<i64, Vec<String>>::new();
        let mut statement=db.prepare("SELECT DISTINCT loot.item_id, pack.name FROM loot_adventure_packs loot
            JOIN adventure_packs pack ON pack.id=loot.pack_id WHERE loot.item_id IS NOT NULL ORDER BY loot.item_id,pack.name")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            packs.entry(row.get(0)?).or_default().push(row.get(1)?);
        }
        Ok(Self { effects, packs, lines: SearchLineCache::default() })
    }

    pub fn text(&mut self, kind: SearchedKind, id: i64, record: &Value) -> Result<SearchableText<'static>> {
        let declaration = fields(kind);
        let name = declaration
            .iter()
            .find_map(|(keys, rule)| matches!(rule, Rule::Name).then_some(keys[0]))
            .context("missing name declaration")?;
        let name = match &record[name] {
            Value::Null => "",
            value => value.as_str().with_context(|| format!("expected text at {}.{name}", kind.table_name()))?,
        };
        let mut card = Card {
            lines: &mut self.lines,
            effects: &self.effects,
            text: SearchableText::of_name(name),
            enchantment: None,
            has_sources: record["sources"].as_array().is_some_and(|rows| !rows.is_empty()),
            path: kind.table_name().to_owned(),
        };
        card.walk(record, declaration, false)?;
        if kind == SearchedKind::Item {
            for pack in self.packs.get(&id).into_iter().flatten() {
                card.add(Section::Sought, pack);
            }
        }
        Ok(card.text)
    }
}

struct Card<'a> {
    lines: &'a mut SearchLineCache,
    effects: &'a BTreeMap<i64, Vec<String>>,
    text: SearchableText<'static>,
    enchantment: Option<String>,
    has_sources: bool,
    path: String,
}

impl Card<'_> {
    fn walk(&mut self, record: &Value, declaration: Fields, omitted: bool) -> Result<()> {
        for (key, field) in record.as_object().with_context(|| format!("expected object at {}", self.path))? {
            let parent = self.path.len();
            self.path.push('.');
            self.path.push_str(key);
            let rule = declaration
                .iter()
                .find_map(|(keys, rule)| keys.contains(&key.as_str()).then_some(*rule))
                .with_context(|| format!("undeclared field {}", self.path))?;
            if let Some(entries) = field.as_array() {
                for entry in entries {
                    self.visit(entry, rule, omitted)?;
                }
            } else {
                self.visit(field, rule, omitted)?;
            }
            self.path.truncate(parent);
        }
        Ok(())
    }

    fn visit(&mut self, field: &Value, rule: Rule, omitted: bool) -> Result<()> {
        if field.is_null() {
            return Ok(());
        }
        if let Some(children) = rule.children() {
            if !omitted && matches!(rule, Rule::Member(_, _)) && !field["name"].is_null() {
                self.add(
                    Section::Members,
                    field["name"].as_str().with_context(|| format!("expected text at {}.name", self.path))?,
                );
            }
            if let (false, Rule::Enchantment(section, _)) = (omitted, rule) {
                self.enchantment = Some(String::new());
                self.walk(field, children, false)?;
                self.lines.add_to(&mut self.text, section, &self.enchantment.take().unwrap());
            } else {
                self.walk(field, children, omitted || rule.omission().is_some())?;
            }
        } else if !omitted {
            let text = || field.as_str().with_context(|| format!("expected text at {}", self.path));
            match rule {
                Rule::Text(section) => self.add(section, text()?),
                Rule::Flag(section, label) => {
                    if field.as_bool().with_context(|| format!("expected boolean at {}", self.path))? {
                        self.add(section, label);
                    }
                }
                Rule::Figure(label) => {
                    anyhow::ensure!(field.is_number() || field.is_string(), "expected figure at {}", self.path);
                    self.add(Section::Figures, &format!("{label} {field}"));
                }
                Rule::EffectNames => {
                    let id = field.as_i64().with_context(|| format!("expected effect id at {}", self.path))?;
                    let names =
                        self.effects.get(&id).with_context(|| format!("unknown effect {id} at {}", self.path))?;
                    for name in names {
                        self.add(Section::Gives, name);
                    }
                }
                Rule::Template => {
                    let template = text()?;
                    self.add(
                        Section::Details,
                        &ddo_model::effect_line::EffectLineAmounts::default().fill_template(template, ""),
                    );
                }
                Rule::BonusType(section) => {
                    let name = text()?;
                    self.add(section, name);
                    if let Some(word) = bonus_type_line_word(name, None, BonusTypeWording::Enchantment) {
                        self.add(section, word);
                    }
                }
                Rule::DropWithoutSources => {
                    let location = text()?;
                    if !self.has_sources {
                        self.add(Section::Details, location);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn add(&mut self, section: Section, line: &str) {
        if let (Section::Gives, Some(enchantment)) = (section, &mut self.enchantment) {
            enchantment.push(' ');
            enchantment.push_str(line);
        } else {
            self.lines.add_to(&mut self.text, section, line);
        }
    }
}
