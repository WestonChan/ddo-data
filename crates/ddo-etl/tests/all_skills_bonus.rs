mod fixture;

use ddo_etl::map::effect_map::EFFECT_MAP;
use fixture::authored_database::read_only_authored_database;
use std::collections::BTreeSet;

#[test]
fn all_skills_groups_exactly_the_skills_assigned_to_abilities() {
    let skills = EFFECT_MAP.skill_ability_groups.skills.values().flatten().collect::<BTreeSet<_>>();
    assert_eq!(skills.len(), 21);
    assert!(!skills.iter().any(|skill| *skill == "Linguistics"));

    let members = EFFECT_MAP.group_members("All Skills").expect("All Skills must be a declared group");
    assert_eq!(members.len(), skills.len());
    assert_eq!(members.iter().collect::<BTreeSet<_>>(), skills);

    let db = read_only_authored_database();
    let stored = db
        .prepare(
            "SELECT stat.name FROM effect_bonuses b
             JOIN effects g ON g.id = b.effect_id JOIN effects stat ON stat.id = b.target_effect_id
             WHERE g.is_group AND g.name = 'All Skills' ORDER BY b.sort_order",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(stored, members);
}

#[test]
fn the_heroism_and_good_luck_sapphires_grant_skills_beside_their_other_lines() {
    let db = read_only_authored_database();
    assert_augment_lines(&db, "sapphire-of-heroism", 2, "Morale", &["Accuracy", "Saving Throws", "All Skills"]);
    assert_augment_lines(&db, "sapphire-of-good-luck-1", 1, "Luck", &["Saving Throws", "All Skills"]);
}

fn assert_augment_lines(db: &rusqlite::Connection, slug: &str, amount: i64, bonus_type: &str, expected_lines: &[&str]) {
    let mut lines = db
        .prepare(
            "SELECT e.name, b.name, l.value
             FROM augment_effects l JOIN augments a ON a.id = l.augment_id
             JOIN effects e ON e.id = l.effect_id LEFT JOIN bonus_types b ON b.id = l.bonus_type_id
             WHERE a.slug = ?1 ORDER BY l.sort_order",
        )
        .unwrap();
    let granted = lines
        .query_map([slug], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let expected =
        expected_lines.iter().map(|name| (name.to_string(), bonus_type.to_string(), amount)).collect::<Vec<_>>();
    assert_eq!(granted, expected, "{slug}");
}

#[test]
fn authored_item_buffs_grant_their_full_bonus_at_each_rank() {
    let db = read_only_authored_database();
    let mut grants = db
        .prepare(
            "SELECT target.name, bt.name, b.amount_from, b.constant, home.name
             FROM effect_bonuses b JOIN effects e ON e.id=b.effect_id
             JOIN effects target ON target.id=b.target_effect_id
             LEFT JOIN bonus_types bt ON bt.id=b.bonus_type_id
             LEFT JOIN bonus_types home ON home.id=e.home_bonus_type_id
             WHERE e.name=?1 ORDER BY target.name",
        )
        .unwrap();
    for (name, amount) in [
        ("Lesser Heroism", Some(1)),
        ("Heroism", Some(2)),
        ("Improved Heroism", Some(3)),
        ("Greater Heroism", Some(4)),
        ("Superior Heroism", Some(5)),
        ("Good Luck", None),
    ] {
        let home = if amount.is_some() { "Morale" } else { "Luck" };
        let targets = grants
            .query_map([name], |row| {
                assert_eq!(row.get::<_, Option<String>>(1)?.as_deref(), amount.map(|_| "Morale"), "{name}");
                assert_eq!(row.get::<_, i64>(2)?, i64::from(amount.is_none()), "{name}");
                assert_eq!(row.get::<_, Option<i64>>(3)?, amount, "{name}");
                assert_eq!(row.get::<_, Option<String>>(4)?.as_deref(), Some(home), "{name}");
                row.get::<_, String>(0)
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let mut expected = vec!["All Skills", "Saving Throws"];
        if amount.is_some() {
            expected.insert(0, "Accuracy");
        }
        assert_eq!(targets, expected, "{name}");
    }
}

fn imported_skills() -> rusqlite::Connection {
    let source = fixture::xml_source();
    let buffs = fixture::input_file(source.path(), "ItemBuffs.xml");
    let definitions = r#"
    <Buff>
      <Type>GoodLuck</Type>
      <DisplayText>Good Luck %v1: This item gives a %v1 Luck bonus to all saves and skill checks.</DisplayText>
      <Ignore>Enhancement</Ignore>
      <Effect><Type>SaveBonus</Type><Type>SkillBonus</Type><Bonus>Luck</Bonus>
        <AType>Simple</AType><Amount size="1">0</Amount><Item>All</Item></Effect>
    </Buff>
    <Buff>
      <Type>Heroism</Type>
      <DisplayText>Heroism: Passive: +2 Morale bonus to all your attack rolls, saving throws, and skill checks.</DisplayText>
      <Effect><Type>Weapon_Attack</Type><Type>SaveBonus</Type><Type>SkillBonus</Type><Bonus>Morale</Bonus>
        <AType>Simple</AType><Amount size="1">2</Amount><Item>All</Item></Effect>
    </Buff>"#;
    let original = std::fs::read_to_string(&buffs).unwrap();
    std::fs::write(buffs, original.replace("</Buffs>", &format!("{definitions}</Buffs>"))).unwrap();
    let item = fixture::input_file(source.path(), "Items/Gravekeeper's Docent.item");
    let original = std::fs::read_to_string(&item).unwrap();
    std::fs::write(item, original.replace("</Item>", "<Buff><Type>Heroism</Type></Buff></Item>")).unwrap();
    let augments = fixture::input_file(source.path(), "Augments/Named.Augments.xml");
    let original = std::fs::read_to_string(&augments).unwrap();
    let mut additions = String::new();
    for (name, types) in [
        ("Skills alone", "<Type>SkillBonus</Type>"),
        ("Saves and skills", "<Type>SaveBonus</Type><Type>SkillBonus</Type>"),
        ("Skills and saves", "<Type>SkillBonus</Type><Type>SaveBonus</Type>"),
        ("Attack skills and saves", "<Type>Weapon_Attack</Type><Type>SkillBonus</Type><Type>SaveBonus</Type>"),
    ] {
        additions.push_str(&format!(
            r#"<Augment><Name>{name}</Name><Description>{name}</Description><Type>Blue</Type><Icon>Topaz</Icon>
        <Effect>{types}<Bonus>Luck</Bonus><AType>Simple</AType><Amount size="1">3</Amount><Item>All</Item></Effect>
        </Augment>"#
        ));
    }
    std::fs::write(augments, original.replace("</Augments>", &format!("{additions}</Augments>"))).unwrap();
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    ddo_etl::build::build_database(
        fixture::groupings(),
        source.path(),
        &ddo_etl::wiki::WikiOverrides::from_database(&fixture::database(|_| {})).unwrap(),
        &ddo_etl::corrections::Corrections::default(),
        &mut db,
        &ddo_model::DatasetVersion {
            upstream_sha: "61ae590068a4df2a311235ca1ec811751f99b3e6".into(),
            built_at: "2026-12-29T00:00:00Z".into(),
        },
    )
    .unwrap();
    db
}

#[test]
fn an_import_keeps_all_skills_separate_from_other_types_on_the_same_modifier() {
    let db = imported_skills();
    for (slug, expected) in [
        ("skills-alone", &["All Skills"][..]),
        ("saves-and-skills", &["Saving Throws", "All Skills"]),
        ("skills-and-saves", &["All Skills", "Saving Throws"]),
        ("attack-skills-and-saves", &["Accuracy", "All Skills", "Saving Throws"]),
    ] {
        assert_augment_lines(&db, slug, 3, "Luck", expected);
    }
}

#[test]
fn named_item_buffs_grant_skills_through_their_own_line() {
    let db = imported_skills();
    let mut bonuses = db
        .prepare(
            "SELECT stat.name, bt.name, b.amount, b.amount_source, g.name
        FROM owner_bonuses b JOIN items i ON b.owner_kind='item' AND b.owner_id=i.id
        JOIN effects e ON e.id=b.via_effect_id JOIN effects stat ON stat.id=b.stat_id
        JOIN bonus_types bt ON bt.id=b.bonus_type_id LEFT JOIN effects g ON g.id=b.group_effect_id
        WHERE i.name='Gravekeeper''s Docent' AND e.name=?1 ORDER BY stat.name",
        )
        .unwrap();
    for (name, bonus_type, source) in [("Good Luck", "Luck", "owner"), ("Heroism", "Morale", "constant")] {
        let mut expected = EFFECT_MAP
            .group_members("All Skills")
            .unwrap()
            .iter()
            .map(|skill| (skill.clone(), Some("All Skills".to_owned())))
            .collect::<Vec<_>>();
        expected.push(("Saving Throws".to_owned(), None));
        if name == "Heroism" {
            expected.push(("Accuracy".to_owned(), None));
        }
        expected.sort();
        let granted = bonuses
            .query_map([name], |row| {
                assert_eq!(row.get::<_, String>(1)?, bonus_type);
                assert_eq!(row.get::<_, i64>(2)?, 2);
                assert_eq!(row.get::<_, String>(3)?, source);
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(4)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(granted, expected, "{name}");
    }
}
