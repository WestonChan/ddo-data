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
    let mut lines = db
        .prepare(
            "SELECT e.name, b.name, l.value
             FROM augment_effects l JOIN augments a ON a.id = l.augment_id
             JOIN effects e ON e.id = l.effect_id LEFT JOIN bonus_types b ON b.id = l.bonus_type_id
             WHERE a.slug = ?1 ORDER BY l.sort_order",
        )
        .unwrap();
    for (slug, amount, bonus_type, expected_lines) in [
        ("sapphire-of-heroism", 2, "Morale", &["Accuracy", "Saving Throws", "All Skills"][..]),
        ("sapphire-of-good-luck-1", 1, "Luck", &["Saving Throws", "All Skills"]),
    ] {
        let granted = lines
            .query_map([slug], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let expected =
            expected_lines.iter().map(|name| (name.to_string(), bonus_type.to_string(), amount)).collect::<Vec<_>>();
        assert_eq!(granted, expected, "{slug}");
    }
}
