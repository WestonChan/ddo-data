use crate::choices::{
    authored_choices, choice, choices, rows, socket_colors, words_of, words_without_sockets,
    writable_authored_database, Choice, GrantedBonus, ServedLine,
};
use crate::fixture::authored_database::read_only_authored_database;
use ddo_model::bonus_type_wording::{bonus_type_line_word, BonusTypeWording};
use ddo_model::enums::BonusType;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

struct NameNotServed {
    reason: &'static str,
    awaited_issue: &'static str,
    choice: &'static str,
    name: &'static str,
}

const NAMES_NOT_SERVED: &[NameNotServed] = &[NameNotServed {
    reason: "it adds uses to an ability, and a choice cannot hold a clickie",
    awaited_issue: "WestonChan/ddo-data#166",
    choice: "socket option crafting-upgradeable-item-black-abbot-vile-blasphemy / Power Drain is now 3 charges and adds Greater Dispelling Guard",
    name: "power drain",
}];

type Words = Vec<String>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum NamedEntity {
    Enchantment(i64),
    Stat(i64),
    StatGroup(i64),
    Set(String),
}

struct Vocabulary {
    entities_by_name: BTreeMap<Words, BTreeSet<NamedEntity>>,
    stats_by_group: BTreeMap<i64, BTreeSet<i64>>,
    bonus_type_by_word: BTreeMap<String, &'static str>,
}

fn printed_words(line_template: &str) -> Words {
    words_of(&line_template.replace("%b1", " ").replace("{1}", " ").replace("{2}", " "))
}

fn vocabulary(db: &Connection) -> Vocabulary {
    let mut entities_by_name = BTreeMap::<Words, BTreeSet<NamedEntity>>::new();
    for (entity, name, printed_line) in rows(
        db,
        "SELECT id, is_stat, is_group, name, verbose_name_template FROM effects
         UNION ALL
         SELECT effect.id, effect.is_stat, effect.is_group, alias.name, alias.verbose_name_template
           FROM effect_aliases alias JOIN effects effect ON effect.id = alias.effect_id",
        [],
        |row| {
            let id = row.get(0)?;
            let entity = match (row.get(1)?, row.get(2)?) {
                (true, _) => NamedEntity::Stat(id),
                (_, true) => NamedEntity::StatGroup(id),
                _ => NamedEntity::Enchantment(id),
            };
            Ok((entity, row.get::<_, String>(3)?, row.get::<_, Option<String>>(4)?))
        },
    ) {
        for words in [words_of(&name), printed_words(&printed_line.unwrap_or_default())] {
            if !words.is_empty() {
                entities_by_name.entry(words).or_default().insert(entity.clone());
            }
        }
    }
    for set in rows(db, "SELECT name FROM set_bonuses", [], |row| row.get::<_, String>(0)) {
        for words in [words_of(&set), words_of(&format!("{set} Set bonus"))] {
            entities_by_name.entry(words).or_default().insert(NamedEntity::Set(set.clone()));
        }
    }
    let mut stats_by_group = BTreeMap::<i64, BTreeSet<i64>>::new();
    for (group, stat) in rows(
        db,
        "SELECT member.effect_id, member.target_effect_id FROM effect_bonuses member
           JOIN effects stat_group ON stat_group.id = member.effect_id WHERE stat_group.is_group",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ) {
        stats_by_group.entry(group).or_default().insert(stat);
    }
    let bonus_type_by_word = BonusType::ALL
        .iter()
        .filter_map(|bonus_type| {
            let word = bonus_type_line_word(bonus_type.name(), None, BonusTypeWording::Enchantment)?;
            Some((word.to_lowercase(), bonus_type.name()))
        })
        .collect();
    Vocabulary { entities_by_name, stats_by_group, bonus_type_by_word }
}

struct PrintedName {
    bonus_type_word: Option<String>,
    name: Words,
    number: Option<i64>,
}

impl PrintedName {
    fn text(&self) -> String {
        let number = self.number.map(|number| number.to_string());
        self.bonus_type_word.iter().chain(&self.name).chain(&number).map(String::as_str).collect::<Vec<_>>().join(" ")
    }
}

fn number_in(word: Option<&String>) -> Option<i64> {
    word?.parse().ok()
}

fn readings_of_printed_names(words: &[String], vocabulary: &Vocabulary) -> Vec<Vec<PrintedName>> {
    let mut readings_by_name = Vec::new();
    let mut position = 0;
    let mut unclaimed_start = 0;
    while position < words.len() {
        let known_ends = (position + 1..=words.len())
            .rev()
            .filter(|end| vocabulary.entities_by_name.contains_key(&words[position..*end]))
            .collect::<Vec<_>>();
        let Some((longest_end, shorter_ends)) = known_ends.split_first() else {
            position += 1;
            continue;
        };
        let after = longest_end + usize::from(words.get(*longest_end).is_some_and(|word| word == "to"));
        let number_after = number_in(words.get(after));
        let mut words_before = words[unclaimed_start..position].iter().rev().peekable();
        let bonus_type_word = words_before.next_if(|word| vocabulary.bonus_type_by_word.contains_key(*word)).cloned();
        let reading = |end: usize, number: Option<i64>| PrintedName {
            bonus_type_word: bonus_type_word.clone(),
            name: words[position..end].to_vec(),
            number,
        };
        let mut readings = vec![reading(*longest_end, number_after.or_else(|| number_in(words_before.next())))];
        readings.extend(shorter_ends.iter().filter(|end| *end + 1 == *longest_end).filter_map(|end| {
            let number = number_in(words.get(*end))?;
            Some(reading(*end, Some(number)))
        }));
        readings_by_name.push(readings);
        position = if number_after.is_some() { after + 1 } else { *longest_end };
        unclaimed_start = position;
    }
    readings_by_name
}

#[derive(Default)]
struct ServedName {
    names: BTreeSet<Words>,
    entities: BTreeSet<NamedEntity>,
    bonus_types: BTreeSet<String>,
    numbers: BTreeSet<i64>,
}

fn served_line_name(line: &ServedLine) -> ServedName {
    let mut served = ServedName {
        entities: BTreeSet::from([
            NamedEntity::Enchantment(line.effect_id),
            NamedEntity::Stat(line.effect_id),
            NamedEntity::StatGroup(line.effect_id),
        ]),
        bonus_types: line.bonuses.iter().map(|bonus| &bonus.bonus_type).chain(&line.bonus_type).cloned().collect(),
        numbers: words_of(&line.printed_line).iter().filter_map(|word| number_in(Some(word))).collect(),
        ..ServedName::default()
    };
    for printed in [&line.effect_name, &line.name, &line.printed_line] {
        let words = words_of(printed);
        let name_length = words.len() - words.iter().rev().take_while(|word| number_in(Some(word)).is_some()).count();
        served.names.extend([words[..name_length].to_vec(), words]);
    }
    served
}

fn served_stat_name(entity: NamedEntity, members: &BTreeSet<i64>, bonuses: &[&GrantedBonus]) -> ServedName {
    let is_given_to_every_member = |amount: &i64| {
        members.iter().all(|stat| bonuses.iter().any(|bonus| bonus.stat_id == *stat && bonus.amount == *amount))
    };
    let member_bonuses = bonuses.iter().filter(|bonus| members.contains(&bonus.stat_id));
    ServedName {
        entities: BTreeSet::from([entity]),
        bonus_types: member_bonuses.clone().map(|bonus| bonus.bonus_type.clone()).collect(),
        numbers: member_bonuses.map(|bonus| bonus.amount).filter(is_given_to_every_member).collect(),
        ..ServedName::default()
    }
}

fn served_names(choice: &Choice, vocabulary: &Vocabulary) -> Vec<ServedName> {
    let bonuses = choice.bonuses().collect::<Vec<_>>();
    let stats = bonuses.iter().map(|bonus| bonus.stat_id).collect::<BTreeSet<_>>();
    let stat_names = bonuses
        .iter()
        .map(|bonus| served_stat_name(NamedEntity::Stat(bonus.stat_id), &BTreeSet::from([bonus.stat_id]), &[bonus]));
    let group_names = vocabulary
        .stats_by_group
        .iter()
        .filter(|(_, members)| members.is_subset(&stats))
        .map(|(group, members)| served_stat_name(NamedEntity::StatGroup(*group), members, &bonuses));
    let set_names = choice
        .sets
        .iter()
        .map(|set| ServedName { entities: BTreeSet::from([NamedEntity::Set(set.clone())]), ..ServedName::default() });
    choice.lines.iter().map(served_line_name).chain(stat_names).chain(group_names).chain(set_names).collect()
}

fn names_printed_and_not_served(
    choice: &Choice,
    vocabulary: &Vocabulary,
    socket_colors: &BTreeSet<String>,
) -> Vec<String> {
    let served_names = served_names(choice, vocabulary);
    let gives_the_name = |served: &ServedName, printed: &PrintedName| {
        served.names.contains(&printed.name)
            || !vocabulary.entities_by_name[&printed.name].is_disjoint(&served.entities)
    };
    let gives_its_number = |served: &ServedName, printed: &PrintedName| {
        printed.number.is_none_or(|number| served.numbers.contains(&number))
    };
    let gives_its_type = |served: &ServedName, printed: &PrintedName| {
        let has_type = |word: &String| served.bonus_types.contains(vocabulary.bonus_type_by_word[word]);
        printed.bonus_type_word.as_ref().is_none_or(has_type)
    };
    let is_served = |printed: &PrintedName| {
        if choice.is_made_by_crafting() {
            served_names.iter().any(|served| {
                gives_the_name(served, printed) && gives_its_number(served, printed) && gives_its_type(served, printed)
            })
        } else {
            let mut named = served_names.iter().filter(|served| gives_the_name(served, printed)).peekable();
            named.peek().is_none() || named.any(|served| gives_its_number(served, printed))
        }
    };
    readings_of_printed_names(&words_without_sockets(&choice.name, socket_colors), vocabulary)
        .into_iter()
        .filter(|readings| !readings.iter().any(is_served))
        .map(|readings| readings[0].text())
        .collect()
}

fn options_printing_a_name_they_do_not_serve(db: &Connection, exceptions: &[NameNotServed]) -> Vec<String> {
    let (vocabulary, socket_colors) = (vocabulary(db), socket_colors(db));
    let mut unserved_names = choices(db)
        .iter()
        .filter(|choice| choice.owner_kind == "socket_option")
        .filter(|choice| !choice.lines.is_empty() || !choice.sets.is_empty())
        .flat_map(|choice| {
            names_printed_and_not_served(choice, &vocabulary, &socket_colors)
                .into_iter()
                .map(|name| (choice.label.clone(), name))
        })
        .collect::<BTreeSet<_>>();
    let mut violations = Vec::new();
    for NameNotServed { reason, awaited_issue, choice, name } in exceptions {
        if !unserved_names.remove(&(choice.to_string(), name.to_string())) {
            violations.push(format!(
                "{choice}: is listed for {name:?} until {awaited_issue} because {reason}, and needs no listing"
            ));
        }
    }
    violations.extend(
        unserved_names.into_iter().map(|(choice, name)| format!("{choice}: prints {name:?}, and serves no such line")),
    );
    violations
}

#[test]
fn a_printed_name_takes_the_bonus_type_and_the_number_beside_it() {
    let vocabulary = vocabulary(&read_only_authored_database());
    for (choice_name, expected) in [
        ("+6 Enhancement Bonus and Incite 30", &["enhancement bonus 6", "incite 30"][..]),
        (
            "Upgrades Sonic Lore to 17% and Resonance to 116 and a Colorless augment slot",
            &["sonic lore 17", "resonance 116"][..],
        ),
        ("Adds Corrosive Salt and Doublestrike 6%", &["corrosive salt", "doublestrike 6"][..]),
        ("Combustion 122, Fire Lore 18%", &["combustion 122", "fire lore 18"][..]),
        ("Adds +2 Exceptional Charisma Skills", &["exceptional charisma skills 2"][..]),
    ] {
        let printed = readings_of_printed_names(&words_of(choice_name), &vocabulary)
            .iter()
            .map(|readings| readings[0].text())
            .collect::<Vec<_>>();
        assert_eq!(printed, expected, "{choice_name}");
    }
}

#[test]
fn an_option_serves_every_name_as_its_own_name_prints_it() {
    let violations = options_printing_a_name_they_do_not_serve(&read_only_authored_database(), NAMES_NOT_SERVED);
    assert!(violations.is_empty(), "{} names:\n{}", violations.len(), violations.join("\n"));
}

#[test]
fn a_name_an_option_prints_and_does_not_serve_is_reported() {
    const EPIC_CLOAK: &str = "upgrade-tier-3-vaults-of-the-artificers-epic-cloak-of-flames";
    const SPARE_HAND: &str = "upgrade-tier-2-vaults-of-the-artificers-spare-hand-level-11";
    const BREASTPLATE: &str = "upgrade-tier-2-vaults-of-the-artificers-mournlode-breastplate-level-8";
    const CHIME: &str = "upgrade-tier-3-vaults-of-the-artificers-blasting-chime-level-11";
    const TREASON: &str = "crafting-upgradeable-item-stormreaver-treason";
    const CROSSBOW: &str = "upgrade-tier-1-epic-energized-light-crossbow";
    const RENAME: &str = "UPDATE socket_options SET name = ?2 WHERE id = ?1";
    const RELINK: &str =
        "UPDATE socket_option_effects SET effect_id = (SELECT id FROM effects WHERE name = 'Armor Class')
         WHERE option_id = ?1 AND effect_id = (SELECT id FROM effects WHERE name = ?2)";
    const UNLINK: &str = "DELETE FROM socket_option_effects WHERE option_id = ?1
         AND effect_id = (SELECT id FROM effects WHERE name = ?2)";
    let choices = authored_choices();
    let (_folder, mut db) = writable_authored_database();
    for (slug, change, changed_name, unserved_name) in [
        (EPIC_CLOAK, UNLINK, "Fire Lore", "fire lore 18"),
        (SPARE_HAND, RELINK, "Riposte", "riposte 3"),
        (BREASTPLATE, RENAME, "Undead Guard 5", "undead guard 5"),
        (CHIME, RENAME, "Resonance +94, Sonic Lore +14% and Sonic Guard +6", "sonic guard 6"),
        (EPIC_CLOAK, RENAME, "Insightful Combustion 122", "insightful combustion 122"),
        (CHIME, RENAME, "Resonance +93, Sonic Lore +14% and Sonic Guard +4", "resonance 93"),
        (TREASON, RENAME, "Sneak Attack Bonus +6 and Armor-Piercing 15%", "sneak attack bonus 6"),
        (CROSSBOW, RENAME, "Exceptional Seeker +6 and Crippling", "exceptional seeker 6"),
    ] {
        let transaction = db.transaction().unwrap();
        transaction.execute(change, (choice(&choices, slug).id, changed_name)).unwrap();
        let label = choice(&self::choices(&transaction), slug).label.clone();
        assert_eq!(
            options_printing_a_name_they_do_not_serve(&transaction, NAMES_NOT_SERVED),
            [format!("{label}: prints {unserved_name:?}, and serves no such line")]
        );
    }
}

#[test]
fn a_listed_name_that_needs_no_listing_is_reported() {
    let listed = [
        NameNotServed { ..NAMES_NOT_SERVED[0] },
        NameNotServed {
            reason: "no source prints it",
            awaited_issue: "WestonChan/ddo-data#166",
            choice: "socket option crafting-attuned-by-heroism-tier-2-stormreaver-idol-of-fortune / Good Luck +3",
            name: "good luck 3",
        },
    ];
    assert_eq!(
        options_printing_a_name_they_do_not_serve(&read_only_authored_database(), &listed),
        ["socket option crafting-attuned-by-heroism-tier-2-stormreaver-idol-of-fortune / Good Luck +3: is listed for \"good luck 3\" until WestonChan/ddo-data#166 because no source prints it, and needs no listing"]
    );
}
