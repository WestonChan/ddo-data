use anyhow::{Context, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone)]
pub struct GroupingBonus {
    pub target_id: i64,
    pub bonus_type: Option<String>,
    pub amount_from: i64,
    pub constant: Option<i64>,
    pub scale: f64,
    pub rounding: String,
    pub trigger_id: Option<i64>,
    pub trigger_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GroupingAlias {
    pub name: String,
    pub slug: Option<String>,
    pub verbose_name_template: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Grouping {
    pub id: i64,
    pub name: String,
    pub slug: String,
    pub is_group: bool,
    pub verbose_name_template: String,
    pub description_template: Option<String>,
    pub set_bonus_line_template: Option<String>,
    pub home_bonus_type: Option<String>,
    pub default_value: Option<i64>,
    pub default_value2: Option<i64>,
    pub stat_set_verdict: Option<String>,
    pub stat_set_reason: Option<String>,
    pub aliases: Vec<GroupingAlias>,
    pub bonuses: Vec<GroupingBonus>,
    pub stat_ids: BTreeSet<i64>,
    pub is_wrapper: bool,
}

impl Grouping {
    fn is_grouping_candidate(&self) -> bool {
        self.stat_ids.len() >= 2 && self.is_link_valued() && self.stat_set_verdict.is_none()
    }

    pub fn is_settled_against(&self, other: &Self) -> bool {
        self.stat_ids == other.stat_ids
            && ((self.stat_set_verdict.is_some() && other.is_grouping_candidate())
                || (other.stat_set_verdict.is_some() && self.is_grouping_candidate()))
    }

    fn is_link_valued(&self) -> bool {
        !self.bonuses.is_empty()
            && self.bonuses.iter().all(|bonus| {
                matches!(bonus.amount_from, 1 | 2)
                    && bonus.constant.is_none()
                    && bonus.scale == 1.0
                    && bonus.rounding == "down"
                    && bonus.trigger_id.is_none()
            })
    }

    pub fn accepts_value_at_type(&self, bonus_type: &str) -> bool {
        self.accepts_link_values_at_type(bonus_type)
            && !self.verbose_name_template.contains("{2}")
            && !self.description_template.as_deref().is_some_and(|template| template.contains("{2}"))
            && self.bonuses.iter().all(|bonus| bonus.amount_from == 1)
    }

    pub(crate) fn accepts_link_values_at_type(&self, bonus_type: &str) -> bool {
        self.is_link_valued()
            && self.bonuses.iter().all(|bonus| bonus.bonus_type.as_deref().is_none_or(|fixed| fixed == bonus_type))
            && self.bonuses.iter().map(|bonus| bonus.bonus_type.as_deref()).collect::<BTreeSet<_>>().len() == 1
    }

    pub(crate) fn has_constants_at_type(&self, bonus_type: &str) -> bool {
        !self.bonuses.is_empty()
            && crate::build::amount_count(&self.verbose_name_template, self.description_template.as_deref()) == 0
            && self.bonuses.iter().all(|bonus| {
                bonus.amount_from == 0
                    && bonus.constant.is_some()
                    && bonus.scale == 1.0
                    && bonus.rounding == "down"
                    && bonus.trigger_id.is_none()
                    && bonus.bonus_type.as_deref().is_none_or(|fixed| fixed == bonus_type)
            })
    }
}

pub fn name_from_stats(stats: &BTreeSet<String>) -> Result<String> {
    let names = ddo_model::stats::STATS
        .iter()
        .filter(|stat| stats.contains(stat.name))
        .map(|stat| stat.name)
        .collect::<Vec<_>>();
    anyhow::ensure!(
        names.len() == stats.len() && names.len() >= 2,
        "group requires at least two known stats: {stats:?}"
    );
    let words = names.iter().map(|name| name.split_whitespace().collect::<Vec<_>>()).collect::<Vec<_>>();
    let common_suffix = (1..words.iter().map(Vec::len).min().unwrap())
        .take_while(|length| {
            words.iter().all(|name| name[name.len() - length..] == words[0][words[0].len() - length..])
        })
        .last()
        .unwrap_or(0);
    let mut prefixes = words.iter().map(|name| name[..name.len() - common_suffix].join(" ")).collect::<Vec<_>>();
    let last = prefixes.pop().unwrap();
    let mut name = format!("{} and {last}", prefixes.join(", "));
    if common_suffix > 0 {
        name.push(' ');
        name.push_str(&words[0][words[0].len() - common_suffix..].join(" "));
    }
    Ok(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupingPairKind {
    Wrapper,
    LinkValued,
    Ladder,
    ConstantValued,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupingPairDomain {
    LinkValued,
    AllBonuses,
}

#[derive(Debug)]
pub struct GroupingPair<'a> {
    pub first: &'a Grouping,
    pub second: &'a Grouping,
    pub kind: GroupingPairKind,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ValuedProseDuplicate {
    pub prose_name: String,
    pub target_name: String,
}

fn valued_prose_target(name: &str) -> Option<String> {
    let lowered = name.to_lowercase();
    let text = lowered.trim();
    if !text.starts_with(['+', '-']) {
        return None;
    }
    let number_end = text
        .char_indices()
        .find(|(index, letter)| *index > 0 && !letter.is_ascii_digit() && *letter != '.')
        .map_or(text.len(), |(index, _)| index);
    text[..number_end].parse::<f64>().ok()?;
    let amount_suffix = &text[number_end..];
    let mut target = amount_suffix.strip_prefix('%').unwrap_or(amount_suffix).trim();
    for bonus_type in ddo_model::enums::BonusType::ALL {
        let prefix = format!("{} ", bonus_type.name().to_lowercase());
        if let Some(rest) = target.strip_prefix(&prefix) {
            target = rest;
            break;
        }
    }
    target = target.strip_prefix("bonus to ").unwrap_or(target);
    Some(target.strip_suffix(" bonus").unwrap_or(target).to_string())
}

#[derive(Debug, Default)]
pub struct Groupings {
    by_name: HashMap<String, i64>,
    pub by_stat_set: HashMap<BTreeSet<String>, Vec<Grouping>>,
    pub by_id: BTreeMap<i64, Grouping>,
}

impl Groupings {
    pub(crate) fn effect_named(&self, name: &str) -> Option<&Grouping> {
        self.by_name.get(name).and_then(|id| self.by_id.get(id))
    }

    pub(crate) fn grouping_named(&self, name: &str) -> Option<&Grouping> {
        self.effect_named(name).filter(|effect| effect.stat_ids.len() >= 2 && effect.is_link_valued())
    }

    pub(crate) fn bonus_targets_stat(&self, bonus: &GroupingBonus, stat: &ddo_model::stats::Stat) -> bool {
        self.effect_named(stat.name).is_some_and(|target| {
            bonus.target_id == target.id || self.by_id[&bonus.target_id].stat_ids.contains(&target.id)
        })
    }

    pub(crate) fn grants_constant(
        &self,
        name: &str,
        stat: &ddo_model::stats::Stat,
        amount: i64,
        replacement: Option<i64>,
    ) -> bool {
        self.effect_named(name).is_some_and(|effect| {
            effect.bonuses.iter().any(|bonus| {
                self.bonus_targets_stat(bonus, stat)
                    && bonus.constant.is_some_and(|value| value == amount || Some(value) == replacement)
            })
        })
    }

    pub fn expanded_stat_names(&self, name: &str) -> Result<BTreeSet<String>> {
        let effect = self.effect_named(name).with_context(|| format!("unknown effect {name:?}"))?;
        if ddo_model::stats::Stat::by_name(name).is_some() {
            return Ok(BTreeSet::from([name.to_string()]));
        }
        let mut stats = BTreeSet::new();
        for bonus in &effect.bonuses {
            let target = &self.by_id[&bonus.target_id];
            if target.is_group {
                stats.extend(target.bonuses.iter().map(|member| self.by_id[&member.target_id].name.clone()));
            } else {
                stats.insert(target.name.clone());
            }
        }
        Ok(stats)
    }

    pub(crate) fn link_amounts(
        &self,
        target: &Grouping,
        bonuses: &[(&str, Option<i64>)],
    ) -> Result<(Option<i64>, Option<i64>)> {
        anyhow::ensure!(
            bonuses.iter().map(|(stat, _)| (*stat).to_string()).collect::<BTreeSet<_>>()
                == self.expanded_stat_names(&target.name)?,
            "grouped lines have different stats from {:?}",
            target.name
        );
        let mut amounts = [None, None];
        for bonus in &target.bonuses {
            let slot = usize::try_from(bonus.amount_from - 1).context("grouping has no amount slot")?;
            let slot_amount = amounts.get_mut(slot).context("grouping has an unknown amount slot")?;
            let member = &self.by_id[&bonus.target_id];
            for stat in self.expanded_stat_names(&member.name)? {
                let mut stat_amounts = bonuses.iter().filter(|(name, _)| *name == stat).peekable();
                anyhow::ensure!(stat_amounts.peek().is_some(), "grouped lines lack {stat:?} for slot {}", slot + 1);
                for (_, amount) in stat_amounts {
                    let amount =
                        amount.with_context(|| format!("grouped lines lack {stat:?} for slot {}", slot + 1))?;
                    anyhow::ensure!(
                        slot_amount.is_none_or(|previous| previous == amount),
                        "grouped lines have different values for slot {}",
                        slot + 1
                    );
                    *slot_amount = Some(amount);
                }
            }
        }
        let required_slots = usize::try_from(crate::build::amount_count(
            &target.verbose_name_template,
            target.description_template.as_deref(),
        ))?;
        anyhow::ensure!(
            amounts.iter().take(required_slots).all(Option::is_some) && (amounts[1].is_none() || amounts[0].is_some()),
            "grouped lines lack a value for every target slot"
        );
        Ok((amounts[0], amounts[1]))
    }

    pub fn valued_prose_duplicates(&self) -> Vec<ValuedProseDuplicate> {
        let names = self
            .by_id
            .values()
            .filter(|effect| ddo_model::stats::Stat::by_name(&effect.name).is_some())
            .map(|effect| effect.name.as_str())
            .chain(self.by_stat_set.values().flatten().map(|grouping| grouping.name.as_str()))
            .collect::<BTreeSet<_>>();
        let mut duplicates = Vec::new();
        for effect in self.by_id.values().filter(|effect| !effect.is_group && effect.bonuses.is_empty()) {
            let Some(target) = valued_prose_target(&effect.name) else { continue };
            for name in &names {
                let normalized = name.to_lowercase();
                if target == normalized.strip_suffix(" bonus").unwrap_or(&normalized) {
                    duplicates.push(ValuedProseDuplicate {
                        prose_name: effect.name.clone(),
                        target_name: (*name).to_string(),
                    });
                }
            }
        }
        duplicates
            .sort_by(|left, right| (&left.prose_name, &left.target_name).cmp(&(&right.prose_name, &right.target_name)));
        duplicates
    }

    pub fn from_database(db: &Connection) -> Result<Self> {
        let mut statement = db.prepare(
            "SELECT e.id, e.name, e.slug, e.is_stat, e.is_group, e.verbose_name_template, e.description_template,
                    e.set_bonus_line_template, bt.name, e.default_value, e.stat_set_verdict, e.stat_set_reason,
                    a.name, a.slug, a.verbose_name_template, e.default_value2 FROM effects e
               LEFT JOIN bonus_types bt ON bt.id = e.home_bonus_type_id
               LEFT JOIN effect_aliases a ON a.effect_id = e.id ORDER BY e.name, a.sort_order",
        )?;
        let effects = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, bool>(3)?,
                    Grouping {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        slug: row.get(2)?,
                        is_group: row.get(4)?,
                        verbose_name_template: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        description_template: row.get(6)?,
                        set_bonus_line_template: row.get(7)?,
                        home_bonus_type: row.get(8)?,
                        default_value: row.get(9)?,
                        default_value2: row.get(15)?,
                        stat_set_verdict: row.get(10)?,
                        stat_set_reason: row.get(11)?,
                        aliases: if let Some(name) = row.get::<_, Option<String>>(12)? {
                            vec![GroupingAlias { name, slug: row.get(13)?, verbose_name_template: row.get(14)? }]
                        } else {
                            Vec::new()
                        },
                        bonuses: Vec::new(),
                        stat_ids: BTreeSet::new(),
                        is_wrapper: false,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let stat_ids =
            effects.iter().filter(|(is_stat, _)| *is_stat).map(|(_, effect)| effect.id).collect::<BTreeSet<_>>();
        let mut effects_by_id = BTreeMap::<i64, Grouping>::new();
        for (_, mut effect) in effects {
            if let Some(existing) = effects_by_id.get_mut(&effect.id) {
                existing.aliases.append(&mut effect.aliases);
            } else {
                effects_by_id.insert(effect.id, effect);
            }
        }
        let mut statement = db.prepare(
            "SELECT b.effect_id, b.target_effect_id, bt.name, b.amount_from, b.constant, b.scale, b.rounding, b.trigger_id, t.name
               FROM effect_bonuses b LEFT JOIN bonus_types bt ON bt.id = b.bonus_type_id
               LEFT JOIN triggers t ON t.id = b.trigger_id
               ORDER BY b.effect_id, b.sort_order",
        )?;
        for row in statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                GroupingBonus {
                    target_id: row.get(1)?,
                    bonus_type: row.get(2)?,
                    amount_from: row.get(3)?,
                    constant: row.get(4)?,
                    scale: row.get(5)?,
                    rounding: row.get(6)?,
                    trigger_id: row.get(7)?,
                    trigger_name: row.get(8)?,
                },
            ))
        })? {
            let (effect_id, bonus) = row?;
            effects_by_id.get_mut(&effect_id).context("bonus references an absent effect")?.bonuses.push(bonus);
        }
        let members_by_group = effects_by_id
            .values()
            .filter(|effect| effect.is_group)
            .map(|effect| (effect.id, effect.bonuses.iter().map(|bonus| bonus.target_id).collect::<BTreeSet<_>>()))
            .collect::<BTreeMap<_, _>>();
        let by_name = effects_by_id.values().map(|effect| (effect.name.clone(), effect.id)).collect();
        let mut groupings = Self { by_name, by_stat_set: HashMap::new(), by_id: effects_by_id.clone() };
        for mut effect in effects_by_id.into_values() {
            effect.is_wrapper = !effect.is_group
                && effect.bonuses.len() == 1
                && members_by_group.contains_key(&effect.bonuses[0].target_id);
            for bonus in &effect.bonuses {
                if let Some(members) = members_by_group.get(&bonus.target_id) {
                    effect.stat_ids.extend(members);
                } else if stat_ids.contains(&bonus.target_id) {
                    effect.stat_ids.insert(bonus.target_id);
                }
            }
            groupings.by_id.insert(effect.id, effect.clone());
            if effect.is_grouping_candidate() {
                let names = effect.stat_ids.iter().map(|id| groupings.by_id[id].name.clone()).collect();
                groupings.by_stat_set.entry(names).or_default().push(effect);
            }
        }
        for members in groupings.by_stat_set.values_mut() {
            members.sort_by(|first, second| first.name.cmp(&second.name));
        }
        Ok(groupings)
    }

    pub fn pairs(&self, domain: GroupingPairDomain) -> Vec<GroupingPair<'_>> {
        let mut members_by_stats = BTreeMap::<_, Vec<_>>::new();
        for effect in self.by_id.values() {
            if match domain {
                GroupingPairDomain::AllBonuses => effect.stat_ids.len() >= 2,
                GroupingPairDomain::LinkValued => effect.is_grouping_candidate(),
            } {
                members_by_stats.entry(&effect.stat_ids).or_default().push(effect);
            }
        }
        let mut pairs = Vec::new();
        for members in members_by_stats.values_mut() {
            members.sort_by_key(|effect| &effect.name);
            for (index, first) in members.iter().enumerate() {
                for second in &members[index + 1..] {
                    let kind = if ladder_name(&first.name) == ladder_name(&second.name) {
                        GroupingPairKind::Ladder
                    } else if first.is_wrapper || second.is_wrapper {
                        GroupingPairKind::Wrapper
                    } else if first.bonuses.iter().chain(&second.bonuses).any(|bonus| bonus.constant.is_some()) {
                        GroupingPairKind::ConstantValued
                    } else {
                        GroupingPairKind::LinkValued
                    };
                    pairs.push(GroupingPair { first, second, kind });
                }
            }
        }
        pairs.sort_by(|first, second| {
            (first.kind, &first.first.name, &first.second.name).cmp(&(
                second.kind,
                &second.first.name,
                &second.second.name,
            ))
        });
        pairs
    }
}

fn ladder_name(name: &str) -> &str {
    name.rsplit_once(' ')
        .filter(|(_, suffix)| {
            !suffix.is_empty() && suffix.chars().all(|letter| matches!(letter, 'I' | 'V' | 'X' | 'L' | 'C' | 'D' | 'M'))
        })
        .map_or(name, |(base, _)| base)
}

#[cfg(test)]
pub(crate) fn fixture_groupings() -> &'static Groupings {
    static GROUPINGS: std::sync::OnceLock<Groupings> = std::sync::OnceLock::new();
    GROUPINGS.get_or_init(|| {
        let mut db = Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data"),
            &mut db,
        )
        .unwrap();
        Groupings::from_database(&db).unwrap()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn swiftness_bonuses(movement: i64, melee: i64, ranged: Option<i64>) -> Vec<(&'static str, Option<i64>)> {
        let source = include_str!("../tests/fixtures/effect-groups/TopazOfSwiftness.Augments.xml");
        let attack = source
            .split("<Effect>")
            .find(|effect| effect.contains("Weapon_Alacrity"))
            .unwrap()
            .split_once("</Effect>")
            .unwrap()
            .0;
        let attack_effect = |target: &str, amount: i64| {
            format!(
                "<Effect>{}</Effect>",
                attack
                    .replace("<Item>All</Item>", &format!("<Item>{target}</Item>"))
                    .replace("<Amount size=\"1\">15</Amount>", &format!("<Amount size=\"1\">{amount}</Amount>"))
            )
        };
        let replacements = ranged.map_or_else(String::new, |amount| {
            format!("{}{}", attack_effect("Melee", melee), attack_effect("Ranged", amount))
        });
        let contents = source
            .replace(&format!("<Effect>{attack}</Effect>"), &replacements)
            .replace("<Amount size=\"1\">30</Amount>", &format!("<Amount size=\"1\">{movement}</Amount>"));
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("Topaz.Augments.xml");
        std::fs::write(&path, contents).unwrap();
        let (_, augments) = crate::xml::augments::parse_augments_file(&path).unwrap();
        let resolver = crate::map::effect::EffectResolver::new();
        augments[0]
            .effects
            .iter()
            .flat_map(|effect| resolver.derive_bonuses(effect).unwrap().unwrap())
            .map(|bonus| (bonus.stat.name, Some(bonus.value)))
            .collect()
    }

    #[test]
    fn slot_amounts_preserve_each_complete_member_value() {
        let index = fixture_groupings();
        let target = index.effect_named("Speed").unwrap();
        for movement in [30, 0, -5] {
            assert_eq!(
                index.link_amounts(target, &swiftness_bonuses(movement, 15, Some(15))).unwrap(),
                (Some(movement), Some(15))
            );
        }
    }

    #[test]
    fn unequal_slot_members_cannot_be_grouped() {
        let index = fixture_groupings();
        let error = index
            .link_amounts(index.effect_named("Speed").unwrap(), &swiftness_bonuses(30, 15, Some(10)))
            .unwrap_err()
            .to_string();
        assert!(error.contains("different values for slot 2"), "{error}");
    }

    #[test]
    fn missing_slot_members_cannot_be_grouped() {
        let index = fixture_groupings();
        let error = index
            .link_amounts(index.effect_named("Speed").unwrap(), &swiftness_bonuses(30, 15, None))
            .unwrap_err()
            .to_string();
        assert!(error.contains("different stats"), "{error}");
    }

    #[test]
    fn valued_prose_names_duplicate_stats_and_groups_but_not_conditional_lines() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
        let scratch = tempfile::tempdir().unwrap();
        for relative in [
            "upstream/commit.toml",
            "upstream/source-aliases.toml",
            "effects/bonus-types.toml",
            "effects/stats/ranged-power.toml",
            "effects/stats/doublestrike.toml",
            "effects/stats/doubleshot.toml",
            "effects/stat-groups/doublestrike-and-doubleshot.toml",
        ] {
            let destination = scratch.path().join(relative);
            std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
            std::fs::copy(crate::input_paths::input_file(&source, relative), destination).unwrap();
        }
        for name in [
            "+5 Ranged Power",
            "+2 Doublestrike and Doubleshot",
            "-6% Artifact bonus to RANGED POWER Bonus",
            "+5 Artifact bonus to hit and damage versus Evil creatures",
        ] {
            let path = scratch.path().join("effects").join(format!("{}.toml", ddo_model::identity::slug(name)));
            std::fs::write(
                path,
                format!("name = {name:?}\nverbose_name_template = {name:?}\ndescription_template = {name:?}\n"),
            )
            .unwrap();
        }
        let mut db = Connection::open_in_memory().unwrap();
        let error = crate::tree::build_from_data(scratch.path(), &mut db).unwrap_err().to_string();
        for name in ["+5 Ranged Power", "+2 Doublestrike and Doubleshot", "-6% Artifact bonus to RANGED POWER Bonus"] {
            assert!(error.contains(name), "{error}");
            std::fs::remove_file(
                scratch.path().join("effects").join(format!("{}.toml", ddo_model::identity::slug(name))),
            )
            .unwrap();
        }
        let mut db = Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(scratch.path(), &mut db).unwrap();
        assert!(Groupings::from_database(&db).unwrap().valued_prose_duplicates().is_empty());
        for malformed in ["", "+", "+. Ranged Power", "Ranged Power"] {
            assert_eq!(valued_prose_target(malformed), None, "{malformed}");
        }
    }

    #[test]
    fn stat_order_and_repeated_targets_do_not_change_the_group_name() {
        let first = ["Fire Spell Power", "Cold Spell Power", "Electric Spell Power", "Positive Spell Power"];
        let second = [
            "Cold Spell Power",
            "Fire Spell Power",
            "Positive Spell Power",
            "Electric Spell Power",
            "Fire Spell Power",
        ];
        for names in [first.as_slice(), second.as_slice()] {
            let stats = names.iter().map(|name| (*name).to_string()).collect();
            assert_eq!(name_from_stats(&stats).unwrap(), "Fire, Cold, Electric and Positive Spell Power");
        }
        assert!(name_from_stats(&BTreeSet::new()).is_err());
        assert!(name_from_stats(&BTreeSet::from(["Fire Spell Power".to_string()])).is_err());
        assert!(name_from_stats(&BTreeSet::from(["Fire Spell Power".to_string(), "Unknown".to_string()])).is_err());
    }

    #[test]
    fn link_slots_require_compatible_type_definitions() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let scratch = tempfile::tempdir().unwrap();
        for directory in ["data", "effect-groups/data"] {
            let root = source.join(directory);
            for entry in
                walkdir::WalkDir::new(&root).into_iter().map(Result::unwrap).filter(|entry| entry.file_type().is_file())
            {
                let destination = scratch.path().join(entry.path().strip_prefix(&root).unwrap());
                std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
                std::fs::copy(entry.path(), destination).unwrap();
            }
        }
        let mut db = Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(scratch.path(), &mut db).unwrap();
        let index = Groupings::from_database(&db).unwrap();
        assert!(!index.by_stat_set.values().flatten().any(|grouping| grouping.name == "Riposte"));
        let named = |name: &str| index.effect_named(name).unwrap();
        assert!(named("Power of the Frozen Thunderstorm").accepts_link_values_at_type("Artifact"));
        assert!(named("Deception").accepts_link_values_at_type("Equipment"));
        assert!(!named("Lifeblood of the Undead Prince").accepts_link_values_at_type("Competence"));
        assert!(!named("Lifeblood of the Undead Prince").accepts_link_values_at_type("Profane"));
    }

    #[test]
    fn exact_constant_matches_are_reported_without_containment_matches() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let scratch = tempfile::tempdir().unwrap();
        for relative in [
            "upstream/commit.toml",
            "upstream/source-aliases.toml",
            "effects/bonus-types.toml",
            "effects/stats/trip-dc.toml",
            "effects/stats/sunder-dc.toml",
            "effects/stats/stun-dc.toml",
            "effects/baphomets-tactics.toml",
            "effects/stat-groups/combat-mastery.toml",
        ] {
            let destination = scratch.path().join(relative);
            std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
            std::fs::copy(crate::input_paths::input_file(&source, relative), destination).unwrap();
        }
        let mastery =
            std::fs::read_to_string(crate::input_paths::input_file(&source, "effects/stat-groups/combat-mastery.toml"))
                .unwrap();
        let partial = mastery.rsplit_once("[[bonus]]").unwrap().0.replace("Combat Mastery", "Trip and Sunder DC");
        std::fs::write(scratch.path().join("effects/trip-and-sunder-dc.toml"), partial).unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(scratch.path(), &mut db).unwrap();
        let index = Groupings::from_database(&db).unwrap();
        let pairs = index.pairs(GroupingPairDomain::AllBonuses);
        let matches = pairs
            .iter()
            .filter(|pair| pair.first.name == "Baphomet's Tactics")
            .map(|pair| pair.second.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(matches, ["Combat Mastery"]);
        assert!(index.grouping_named("Baphomet's Tactics").is_none());
        assert!(index.pairs(GroupingPairDomain::LinkValued).is_empty());
    }

    #[test]
    fn index_uses_two_queries_for_one_and_fifty_effects() {
        static SELECTS: AtomicUsize = AtomicUsize::new(0);
        fn trace(event: TraceEvent<'_>) {
            if let TraceEvent::Stmt(statement, _) = event {
                if statement.sql().trim_start().to_uppercase().starts_with("SELECT") {
                    SELECTS.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let original = std::fs::read_to_string(crate::input_paths::input_file(
            &source,
            "effects/power-of-the-frozen-thunderstorm.toml",
        ))
        .unwrap()
        .replace("home_bonus_type = \"Equipment\"\n", "");
        for effect_count in [1, 50] {
            let scratch = tempfile::tempdir().unwrap();
            let root = scratch.path();
            std::fs::create_dir_all(root.join("upstream")).unwrap();
            std::fs::create_dir_all(root.join("effects/stats")).unwrap();
            std::fs::write(root.join("upstream/source-aliases.toml"), "").unwrap();
            std::fs::copy(
                crate::input_paths::input_file(&source, "upstream/commit.toml"),
                root.join("upstream/commit.toml"),
            )
            .unwrap();
            std::fs::copy(
                crate::input_paths::input_file(&source, "effects/bonus-types.toml"),
                root.join("effects/bonus-types.toml"),
            )
            .unwrap();
            for stat in ["cold-spell-power", "electric-spell-power", "sonic-spell-power"] {
                std::fs::copy(
                    crate::input_paths::input_file(&source, format!("effects/stats/{stat}.toml")),
                    root.join(format!("effects/stats/{stat}.toml")),
                )
                .unwrap();
            }
            for index in 0..effect_count {
                let contents = format!("stat_set_verdict = 'distinct'\nstat_set_reason = 'Each rank has a different default amount'\ndefault_value = {}\n{}\n[[alias]]\nname = 'Example Alias {index}'\nverbose_name_template = '%b1 Example Alias {index} +{{1}}'\n", index + 1, original.replace("Power of the Frozen Thunderstorm", &format!("Example Group {index}")));
                std::fs::write(root.join(format!("effects/example-group-{index}.toml")), contents).unwrap();
            }
            let mut db = Connection::open_in_memory().unwrap();
            crate::tree::build_from_data(root, &mut db).unwrap();
            db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
            SELECTS.store(0, Ordering::SeqCst);
            let groupings = Groupings::from_database(&db).unwrap();
            db.trace_v2(TraceEventCodes::empty(), None);
            assert_eq!(
                groupings.by_id.values().filter(|effect| effect.name.starts_with("Example Group ")).count(),
                effect_count
            );
            assert_eq!(SELECTS.load(Ordering::SeqCst), 2, "{effect_count} effects");
        }
    }
}
