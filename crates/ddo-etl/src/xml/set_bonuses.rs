use super::effect::Effect;
use super::EmptyElement;
use anyhow::Result;
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Default)]
pub struct SetBonusFile {
    pub set_bonuses: Vec<SetBonus>,
    pub filigrees: Vec<Filigree>,
}

pub fn parse_set_bonus_file(path: &Path) -> Result<SetBonusFile> {
    let raw_file: RawSetBonusFile = super::parse_xml_file(path)?;
    let mut set_bonus_file = SetBonusFile::default();
    for child in raw_file.children {
        match child {
            SetBonusFileChild::SetBonus(mut set_bonus) => {
                for (tier_index, tier) in set_bonus.tiers.iter_mut().enumerate() {
                    tier.set_index = set_bonus_file.set_bonuses.len();
                    tier.tier_index = tier_index;
                    tier.description = tier.description.as_deref().map(normalized_set_description);
                }
                set_bonus_file.set_bonuses.push(set_bonus);
            }
            SetBonusFileChild::Filigree(filigree) => set_bonus_file.filigrees.push(filigree),
        }
    }
    Ok(set_bonus_file)
}

fn normalized_set_description(description: &str) -> String {
    description.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Deserialize)]
struct RawSetBonusFile {
    #[serde(rename = "$value", default)]
    children: Vec<SetBonusFileChild>,
}

#[derive(Deserialize)]
enum SetBonusFileChild {
    SetBonus(SetBonus),
    Filigree(Filigree),
}

#[derive(Debug, Default)]
pub struct SetBonus {
    pub name: String,
    pub icon: Option<String>,
    pub ignore_for_parse: Option<EmptyElement>,
    pub additional_description: Option<String>,
    pub tiers: Vec<SetBonusTier>,
}

super::read_children!(
    SetBonus, "Type" => name,
    optional { "Icon" => icon, "IgnoreForParse" => ignore_for_parse, "AdditionalDescription" => additional_description },
    repeated { "Buff" => tiers }
);

#[derive(Debug, Default)]
pub struct SetBonusTier {
    pub set_index: usize,
    pub tier_index: usize,
    pub equipped_count: i64,
    pub description: Option<String>,
    pub effects: Vec<Effect>,
}

super::read_children!(
    SetBonusTier, "EquippedCount" => equipped_count,
    optional { "Description" => description },
    repeated { "Effect" => effects }
);

#[derive(Debug, Default)]
pub struct Filigree {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub menu: Option<String>,
    pub set_bonus_names: Vec<String>,
    pub effects: Vec<Effect>,
}

super::read_children!(
    Filigree, "Name" => name,
    optional { "Description" => description, "Icon" => icon, "Menu" => menu },
    repeated { "SetBonus" => set_bonus_names, "Effect" => effects }
);

#[cfg(test)]
mod tests {
    use super::normalized_set_description;

    #[test]
    fn source_indentation_does_not_split_set_prose() {
        assert_eq!(normalized_set_description("reducing the\n       enemy's attack"), "reducing the enemy's attack");
    }
}
