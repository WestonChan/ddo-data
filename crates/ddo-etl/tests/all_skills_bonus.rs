use ddo_etl::map::effect_map::EFFECT_MAP;
use std::collections::BTreeSet;

#[test]
fn all_skills_groups_exactly_the_skills_assigned_to_abilities() {
    let skills = EFFECT_MAP.skill_ability_groups.skills.values().flatten().collect::<BTreeSet<_>>();
    assert_eq!(skills.len(), 21);
    assert!(!skills.iter().any(|skill| *skill == "Linguistics"));

    let members = EFFECT_MAP.group_members("All Skills").expect("All Skills must be a declared group");
    assert_eq!(members.len(), skills.len());
    assert_eq!(members.iter().collect::<BTreeSet<_>>(), skills);
}
