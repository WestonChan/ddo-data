use super::declarations::{fields, quest_loot_label, Fields, Rule};
use crate::{bonus_type_line_word, BonusTypeWording};
use anyhow::{Context, Result};
use ddo_model::enums::SearchedKind;
use ddo_model::search_words::{SearchLineCache, SearchableText, Section, TypedSearch};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeMap;

pub struct LineSource {
    pub section: Section,
    pub path: String,
    pub text: String,
    pub names: Vec<String>,
}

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
        self.walk(kind, id, record, None)
    }

    pub fn text_with_sources(
        &mut self,
        kind: SearchedKind,
        id: i64,
        record: &Value,
    ) -> Result<(SearchableText<'static>, Vec<LineSource>)> {
        let mut sources = Vec::new();
        let text = self.walk(kind, id, record, Some(&mut sources))?;
        Ok((text, sources))
    }

    fn walk(
        &mut self,
        kind: SearchedKind,
        id: i64,
        record: &Value,
        sources: Option<&mut Vec<LineSource>>,
    ) -> Result<SearchableText<'static>> {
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
            root: record,
            path: kind.table_name().to_owned(),
            pointer: String::new(),
            sources,
        };
        card.walk(record, declaration, false)?;
        if kind == SearchedKind::Item {
            for (index, pack) in self.packs.get(&id).into_iter().flatten().enumerate() {
                card.pointer = format!("/packs/{index}");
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
    enchantment: Option<Vec<String>>,
    root: &'a Value,
    path: String,
    pointer: String,
    sources: Option<&'a mut Vec<LineSource>>,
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
            let parent_pointer = self.pointer.len();
            if self.sources.is_some() {
                self.pointer.push('/');
                self.pointer.push_str(key);
            }
            if let Some(entries) = field.as_array() {
                let collection = self.pointer.len();
                for (index, entry) in entries.iter().enumerate() {
                    if self.sources.is_some() {
                        self.pointer.truncate(collection);
                        self.pointer.push('/');
                        self.pointer.push_str(&index.to_string());
                    }
                    self.visit(record, entry, rule, omitted)?;
                }
            } else {
                self.visit(record, field, rule, omitted)?;
            }
            self.path.truncate(parent);
            self.pointer.truncate(parent_pointer);
        }
        Ok(())
    }

    fn visit(&mut self, record: &Value, field: &Value, rule: Rule, omitted: bool) -> Result<()> {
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
                self.enchantment = Some(Vec::new());
                self.walk(field, children, false)?;
                let names = self.enchantment.take().unwrap();
                let line = names.join(" ");
                self.emit(section, &line, field["verbose_name"].as_str().unwrap_or(&line), names);
            } else {
                self.walk(field, children, omitted || rule.omission().is_some())?;
            }
        } else if !omitted {
            let text = || field.as_str().with_context(|| format!("expected text at {}", self.path));
            match rule {
                Rule::Text(section) => self.add(section, text()?),
                Rule::QuestLoot => {
                    if let Some(label) = quest_loot_label(record, text()?) {
                        self.add(Section::Sought, label);
                    }
                }
                Rule::Flag(section, label) => {
                    if field.as_bool().with_context(|| format!("expected boolean at {}", self.path))? {
                        self.add(section, label);
                    }
                }
                Rule::Figure(label) => {
                    anyhow::ensure!(field.is_number() || field.is_string(), "expected figure at {}", self.path);
                    let figure = field.as_str().map_or_else(|| field.to_string(), str::to_owned);
                    self.add(Section::Figures, &format!("{label} {figure}"));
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
                Rule::TextWhen(section, condition) => {
                    let value = text()?;
                    if condition.on_card(self.root, record) {
                        self.add(section, value);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn add(&mut self, section: Section, line: &str) {
        if let (Section::Gives, Some(enchantment)) = (section, &mut self.enchantment) {
            enchantment.push(line.to_owned());
        } else {
            self.emit(section, line, line, Vec::new());
        }
    }

    fn emit(&mut self, section: Section, line: &str, display: &str, names: Vec<String>) {
        if self.lines.add_to(&mut self.text, section, line) {
            if let Some(sources) = &mut self.sources {
                let mut hidden = Vec::new();
                if !names.is_empty() {
                    let shown = SearchableText::of_name(display);
                    for name in names {
                        if !hidden.contains(&name)
                            && TypedSearch::from_text(&name).is_some_and(|typed| {
                                typed.distinct_words().iter().any(|word| shown.ranked_word(word).is_none())
                            })
                        {
                            hidden.push(name);
                        }
                    }
                }
                sources.push(LineSource { section, path: self.pointer.clone(), text: display.into(), names: hidden });
            }
        }
    }
}
