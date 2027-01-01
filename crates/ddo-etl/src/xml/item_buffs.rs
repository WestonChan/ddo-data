use super::effect::Effect;
use anyhow::Result;
use serde::de::IgnoredAny;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ItemBuffDefinition {
    pub display_text: String,
    pub bonus_type_name: Option<String>,
    pub fixed_amount: Option<i64>,
    pub effects: Vec<Effect>,
    pub has_activation_condition: bool,
    pub conditions: Vec<String>,
}
impl PartialEq for ItemBuffDefinition {
    fn eq(&self, other: &Self) -> bool {
        let Self { display_text, bonus_type_name, fixed_amount, effects, has_activation_condition, conditions: _ } =
            self;
        display_text == &other.display_text
            && bonus_type_name == &other.bonus_type_name
            && fixed_amount == &other.fixed_amount
            && effects == &other.effects
            && has_activation_condition == &other.has_activation_condition
    }
}

impl ItemBuffDefinition {
    pub(crate) fn default_amounts(&self) -> impl Iterator<Item = i64> + '_ {
        self.effects.iter().filter_map(|effect| effect.simple_integer_amount().ok()).filter(|&amount| amount != 0)
    }
}

#[derive(Deserialize)]
#[serde(rename = "Buffs")]
struct RawItemBuffs {
    #[serde(rename = "Buff", default)]
    buffs: Vec<RawItemBuff>,
}

#[derive(Deserialize)]
struct RawItemBuff {
    #[serde(rename = "$value", default)]
    children: Vec<ItemBuffChild>,
}

#[derive(Deserialize)]
enum ItemBuffChild {
    Type(String),
    DisplayText(String),
    Effect(Box<Effect>),
    Ignore(IgnoredAny),
    ApplyToWeaponOnly(IgnoredAny),
    Requirements(super::ConditionText),
    NegativeValues(IgnoredAny),
    Stance(super::ConditionText),
}

pub fn parse(path: &Path) -> Result<HashMap<String, ItemBuffDefinition>> {
    Ok(definitions_in_file_order(path)?.into_iter().collect())
}

pub(crate) fn conflicting_definitions(path: &Path) -> Result<BTreeMap<String, Vec<ItemBuffDefinition>>> {
    let mut definitions_by_type: BTreeMap<String, Vec<ItemBuffDefinition>> = BTreeMap::new();
    for (buff_type, definition) in definitions_in_file_order(path)? {
        definitions_by_type.entry(buff_type).or_default().push(definition);
    }
    definitions_by_type.retain(|_, definitions| definitions.iter().any(|definition| *definition != definitions[0]));
    Ok(definitions_by_type)
}

fn trim_types_told_apart_without_padding(definitions: &mut [(String, ItemBuffDefinition)]) {
    let mut spellings_by_trimmed_type: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (buff_type, _) in definitions.iter() {
        spellings_by_trimmed_type.entry(buff_type.trim().to_string()).or_default().insert(buff_type.clone());
    }
    for (buff_type, _) in definitions {
        if spellings_by_trimmed_type[buff_type.trim()].len() == 1 {
            *buff_type = buff_type.trim().to_string();
        }
    }
}

pub(crate) fn definitions_in_file_order(path: &Path) -> Result<Vec<(String, ItemBuffDefinition)>> {
    let raw_item_buffs: RawItemBuffs = super::parse_xml_file(path)?;
    let mut definitions = Vec::new();
    for raw_buff in raw_item_buffs.buffs {
        let mut buff_kind = None;
        let mut paragraphs = Vec::new();
        let mut effects = Vec::new();
        let mut conditions = Vec::new();
        for child in raw_buff.children {
            match child {
                ItemBuffChild::Type(kind) => buff_kind = Some(kind),
                ItemBuffChild::DisplayText(paragraph) if !paragraph.trim().is_empty() => {
                    paragraphs.push(paragraph.trim().to_string());
                }
                ItemBuffChild::Effect(effect) => effects.push(*effect),
                ItemBuffChild::Requirements(body) => {
                    conditions.push(format!("<Requirements>{}</Requirements>", body.0))
                }
                ItemBuffChild::Stance(body) => conditions.push(format!("<Stance>{}</Stance>", body.0)),
                ItemBuffChild::DisplayText(_)
                | ItemBuffChild::Ignore(_)
                | ItemBuffChild::ApplyToWeaponOnly(_)
                | ItemBuffChild::NegativeValues(_) => {}
            }
        }
        if let Some(buff_kind) = buff_kind {
            let fixed_amount = match effects.as_slice() {
                [effect] if effect.types.len() == 1 => {
                    effect.simple_integer_amount().ok().filter(|amount| *amount != 0)
                }
                _ => None,
            };
            let bonus_type_name = effects.first().and_then(|effect| effect.bonus.clone());
            definitions.push((
                buff_kind,
                ItemBuffDefinition {
                    display_text: paragraphs.join("\n"),
                    bonus_type_name,
                    fixed_amount,
                    effects,
                    has_activation_condition: !conditions.is_empty(),
                    conditions,
                },
            ));
        }
    }
    trim_types_told_apart_without_padding(&mut definitions);
    Ok(definitions)
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_amounts_keep_only_nonzero_simple_integers_in_source_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ItemBuffs.xml");
        std::fs::write(
            &path,
            "<Buffs><Buff><Type>Guard</Type>
            <Effect><Type>PRR</Type><AType>Simple</AType><Amount>5</Amount></Effect>
            <Effect><Type>PRR</Type><AType>Simple</AType><Amount>0</Amount></Effect>
            <Effect><Type>PRR</Type><AType>Stacks</AType><Amount>3</Amount></Effect>
            <Effect><Type>MRR</Type><AType>Simple</AType><Amount>-4</Amount></Effect>
        </Buff></Buffs>",
        )
        .unwrap();
        let definitions = super::parse(&path).unwrap();
        let amounts = definitions["Guard"].default_amounts().collect::<Vec<i64>>();
        assert_eq!(amounts, [5, -4]);
    }
}
