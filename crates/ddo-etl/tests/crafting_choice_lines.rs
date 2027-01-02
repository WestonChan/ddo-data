use choices::{authored_choices, choice, choices, rows, writable_authored_database, Choice};
use ddo_etl::map::effect_map::EFFECT_MAP;
use fixture::authored_database::read_only_authored_database;
use rusqlite::Connection;
use std::collections::BTreeSet;

#[path = "crafting_choice_lines/choices.rs"]
mod choices;
#[path = "crafting_choice_lines/choices_without_line.rs"]
mod choices_without_line;
mod fixture;
#[path = "crafting_choice_lines/printed_names.rs"]
mod printed_names;

const FIERY_DETONATION: &str = "martial--6-enhancement-bonus-fiery-detonation-red-augment-slot";
const COMBUSTION: &str = "mystical--combustion-90-metal-type-effect-magma-surge-guard";

type ExpectedLine = (&'static str, Option<&'static str>, Option<i64>);
type ExpectedBonus = (&'static str, &'static str, i64);

fn assert_choice_lines(expected_lines: &[(&str, &[ExpectedLine])]) {
    let choices = authored_choices();
    for (slug, expected) in expected_lines {
        assert_eq!(choice(&choices, slug).printed_lines(), *expected, "{slug}");
    }
}

#[test]
fn a_choice_of_each_kind_gives_its_tooltip_lines_in_order() {
    assert_choice_lines(&[
        (FIERY_DETONATION, &[("Enhancement Bonus", Some("Enhancement"), Some(6)), ("Fiery Detonation", None, None)]),
        (COMBUSTION, &[("Combustion", Some("Equipment"), Some(90)), ("Magma Surge Guard", None, None)]),
        (
            "martial--alchemical-dexterity-2-lightning-strike-doublestrike-6",
            &[
                ("Dexterity", Some("Alchemical"), Some(2)),
                ("Lightning Strike", None, None),
                ("Doublestrike", Some("Enhancement"), Some(6)),
            ],
        ),
        ("adamantine--mystical-1--impulse-90-mystical-2--kinetic-lore-vi", &[("Adamantine", None, None)]),
        (
            "fire-i--flaming-blast-overwhelming-incineration",
            &[("Flaming Blast 6", None, None), ("Overwhelming Incineration", None, None)],
        ),
        ("woeful-quality-seeker-legendary", &[("Seeker", Some("Quality"), Some(3))]),
        ("woeful-greater-marksmanship-legendary", &[("Greater Marksmanship", None, None)]),
        ("miserable-undead-bane-legendary", &[("Undead Bane 7", None, None)]),
        ("melancholic-flames-legendary", &[("Adamantine", None, None), ("Fiery 16", None, None)]),
        ("fire-damage-on-hit-12d6", &[("Flaming (Legendary Green Steel)", None, None)]),
        ("electric-blast-damage-on-vorpal-hit", &[("Shocking Blast", None, None)]),
        ("legendary-ash-legendary-green-steel-items", &[("Legendary Ash", None, None)]),
        ("legendary-water", &[("Legendary Water", None, None)]),
        ("blinding-fear", &[("Blinding Fear", None, None)]),
        ("touch-of-flames", &[("Touch of Flames", None, None)]),
        ("dragons-edge", &[("Fortification Bypass", Some("Enhancement"), Some(35)), ("Dragon's Edge", None, None)]),
        ("3rd-degree-burns", &[("3rd Degree Burns", None, None)]),
        ("shadow-guardian-dr-30-epic-dr-60-epic-while-below-75-health", &[("Shadow Guardian", None, None)]),
        ("minor-fire-guard", &[("Minor Fire Guard", None, None)]),
        ("lesser-fire-guard", &[("Lesser Fire Guard", None, None)]),
        ("greater-fire-guard", &[("Greater Fire Guard", None, None)]),
        ("lesser-regeneration", &[("Lesser Regeneration", None, None)]),
        (
            "fear-immunity-and-proof-against-poison-6",
            &[("Fear Immunity", None, None), ("Poison Save", Some("Exceptional"), Some(6))],
        ),
        ("aspect-of-ash-ii", &[("Enervation Guard", None, None)]),
        ("aspect-of-fire-ii", &[("Incineration Guard", None, None)]),
        ("flamescale", &[("Flamescale", None, None)]),
        ("flamefang", &[("Good Aligned", None, None), ("Alchemical Fire Attunement", None, None)]),
        ("aspect-of-tar", &[("Legendary Ooze (Dinosaur Bone)", None, None)]),
        ("horn--relentless-fury", &[("Relentless Fury", None, None)]),
        ("sovereign-rune-of-earth", &[("Earthgrab Guard", None, None)]),
        ("sovereign-rune-of-crippling", &[("Crippling (Worn)", None, None)]),
        ("sovereign-rune-of-destruction", &[("Destruction", None, None)]),
        ("sovereign-rune-of-smiting", &[("Smiting Weapons", None, None)]),
        ("curse-of-major-prowess", &[("Attack and Damage", Some("Fortune"), Some(2))]),
        (
            "curse-of-divine-fortune",
            &[
                ("Favored Weapon", None, None),
                ("Physical Resistance Rating", Some("Fortune"), Some(4)),
                ("Cold, Electric and Acid Absorption", Some("Fortune"), Some(1)),
                ("Spell Save", Some("Fortune"), Some(1)),
            ],
        ),
        ("curse-of-minor-breath", &[("Breath Weapon Spell Focus", Some("Fortune"), Some(1))]),
        ("curse-of-the-depths", &[("Swim", Some("Fortune"), Some(2)), ("Water Breathing", None, None)]),
        ("hysteria", &[("Hysteria", None, None)]),
        ("unleash-the-resistance", &[("Unleashed Resistance", None, None)]),
        ("warp-the-unholy", &[("Warp Souls", None, None)]),
        ("dismagicka", &[("Improved Shattermantle", None, None)]),
        ("unholy-burst", &[("Unholy Burst", None, None)]),
        ("tendon-slice-4", &[("Tendon Slice", None, Some(4))]),
        ("seeker-5", &[("Seeker", Some("Competence"), Some(5))]),
        (
            "bronzescale",
            &[
                ("Deathblock", None, None),
                ("Hide and Move Silently", Some("Enhancement"), Some(5)),
                ("Incorporeality", Some("Enhancement"), Some(10)),
            ],
        ),
    ]);
}

#[test]
fn dinosaur_bone_augments_match_their_pictures() {
    let choices = authored_choices();
    assert_eq!(choice(&choices, "meltscale").name, "Meltscale");
    let fang = choice(&choices, "iridiscent-fang");
    assert_eq!(
        fang.printed_lines(),
        [("Spell DCs", Some("Equipment"), Some(7)), ("Universal Spell Lore", Some("Exceptional"), Some(5))]
    );
    assert_eq!(fang.text.trim(), "+7 Equipment bonus to all Spell DCs. If this is slotted in a Quarterstaff, also grants a +5% Exceptional bonus to Spell Critical Chance and makes the Quarterstaff an Implement.");
}

#[test]
fn heroic_green_steel_resistances_keep_their_names_and_give_the_bonus_for_their_tier() {
    let choices = authored_choices();
    for (element, stat) in [
        ("acid", "Acid Resistance"),
        ("cold", "Cold Resistance"),
        ("fire", "Fire Resistance"),
        ("lightning", "Electric Resistance"),
    ] {
        let ten = choice(&choices, &format!("10-inherent-{element}-resistance"));
        assert!(ten.name.starts_with("+10 Inherent "));
        assert_eq!(ten.printed_lines(), [(stat, Some("Insight"), Some(10))]);
        assert!(ten.text.contains("+10 Insight bonus to resist"));
        let five = choice(&choices, &format!("5-{element}-resistance"));
        assert_eq!(five.printed_lines(), [(stat, Some("Exceptional"), Some(5))]);
        assert!(five.has_verification_request, "{}", five.slug);
    }
}

#[test]
fn legendary_green_steel_prints_the_immunity_beside_the_bonus() {
    assert_choice_lines(&[
        (
            "25-negative-resistance-enhancement-and-deathblock",
            &[("Deathblock", None, None), ("Negative Resistance", Some("Enhancement"), Some(25))],
        ),
        (
            "4-insight-bonus-against-disease-and-blindness-immunity",
            &[("Blindness Immunity", None, None), ("Disease Save", Some("Insight"), Some(4))],
        ),
    ]);
}

#[test]
fn dragontouched_runes_describe_the_worn_versions() {
    let choices = authored_choices();
    assert_eq!(choice(&choices, "sovereign-rune-of-smiting").text.trim(), served_sentence("Smiting Weapons").unwrap());
    assert!(choice(&choices, "eldritch-rune-of-fear").text.trim().ends_with("from the Fear spell"));
}

#[test]
fn inspire_courage_grants_separate_song_attack_and_damage_bonuses() {
    let choices = authored_choices();
    assert_eq!(
        choice(&choices, "curse-of-the-winding-dirge").printed_lines(),
        [
            ("Song Attack", Some("Fortune"), Some(1)),
            ("Song Damage", Some("Fortune"), Some(1)),
            ("Song Universal Spell Power", Some("Fortune"), Some(3)),
            ("Fear Save", Some("Fortune"), Some(1)),
        ]
    );
    let db = read_only_authored_database();
    for (slug, amount) in [("bardic-ballad", 1), ("improved-inspire-courage", 2), ("soothing-song", 1)] {
        let effects: Vec<(String, String, i64)> = rows(
            &db,
            "SELECT e.name, t.name, l.value FROM feat_effects l
               JOIN feats f ON f.id = l.feat_id JOIN effects e ON e.id = l.effect_id
               JOIN bonus_types t ON t.id = l.bonus_type_id
              WHERE f.slug = ?1 ORDER BY l.sort_order",
            [slug],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        );
        assert_eq!(
            effects,
            [
                ("Song Attack".into(), "Music".into(), amount),
                ("Song Damage".into(), "Music".into(), amount),
                ("Fear Save".into(), "Music".into(), amount),
                ("Song Universal Spell Power".into(), "Music".into(), 3),
            ],
            "{slug}"
        );
    }
}

#[test]
fn mechanical_marvel_reduces_rune_arm_cooldown_by_three_percent() {
    let choices = authored_choices();
    let mechanical_marvel = choice(&choices, "curse-of-the-mechanical-marvel");
    assert_eq!(
        mechanical_marvel.printed_lines(),
        [
            ("Rune Arm Charge Rate", Some("Fortune"), Some(3)),
            ("Repair Amplification", Some("Fortune"), Some(3)),
            ("Rune Arm Cooldown Rate", Some("Fortune"), Some(-3)),
        ]
    );
    assert_eq!(mechanical_marvel.lines[2].printed_line, "Fortune Rune Arm Cooldown Rate -3%");
}

const CALOMEL_TIER_2: &str = "upgrade-tier-2-vaults-of-the-artificers-calomel-banded-heavy-repeater-level-12";
const KHOPESH_TIER_2: &str = "upgrade-tier-2-vaults-of-the-artificers-epic-elemental-khopesh-of-water";

#[test]
fn a_weapon_upgrade_gives_its_enhancement_bonus() {
    assert_choice_lines(&[
        (CALOMEL_TIER_2, &[("Enhancement Bonus", Some("Enhancement"), Some(4))]),
        (
            KHOPESH_TIER_2,
            &[("Enhancement Bonus", Some("Enhancement"), Some(6)), ("Fire Resistance", Some("Enhancement"), Some(38))],
        ),
        (
            "crafting-attuned-by-heroism-tier-1-stormreaver-braisingstar",
            &[("Enhancement Bonus", Some("Enhancement"), Some(8))],
        ),
    ]);
}

#[test]
fn an_armor_shield_or_orb_choice_gives_its_bonus() {
    assert_choice_lines(&[
        (
            "upgrade-tier-2-crystal-cove-duelists-leathers-legacy-level-16",
            &[("Enhancement Bonus", Some("Enhancement"), Some(5))],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-mournlode-breastplate-level-12",
            &[
                ("Enhancement Bonus", Some("Enhancement"), Some(4)),
                ("Protection", Some("Deflection"), Some(6)),
                ("Resistance", Some("Resistance"), Some(6)),
            ],
        ),
        (
            "crafting-attuned-by-heroism-tier-1-stormreaver-madstone-aegis",
            &[("Shield Bonus", Some("Shield"), Some(21)), ("Enhancement Bonus", Some("Enhancement"), Some(8))],
        ),
        ("cannith-armor-enhancement", &[("Enhancement Bonus", Some("Enhancement"), Some(15))]),
        ("cannith-shield-enhancement", &[("Enhancement Bonus", Some("Enhancement"), Some(15))]),
        ("cannith-orb-enhancement", &[("Orb Bonus", Some("Orb"), Some(13))]),
    ]);
}

#[test]
fn a_vaults_or_crystal_cove_upgrade_gives_the_enchantments_it_prints() {
    assert_choice_lines(&[
        ("upgrade-tier-3-crystal-cove-brigands-cutlass-legacy-level-12", &[("True Chaos", None, None)]),
        ("upgrade-tier-3-crystal-cove-epic-brigands-cutlass-level-24-pre-u39", &[("Absolute Chaos", None, None)]),
        (
            "upgrade-tier-2-crystal-cove-epic-brigands-cutlass-legacy-level-20",
            &[("Enhancement Bonus", Some("Enhancement"), Some(6)), ("Incite", Some("Enhancement"), Some(20))],
        ),
        (
            "upgrade-tier-2-crystal-cove-epic-cavalry-plate-legacy-level-24",
            &[
                ("Enhancement Bonus", Some("Enhancement"), Some(7)),
                ("DR 14/Chaotic", None, None),
                ("Superior False Life", Some("Enhancement"), None),
            ],
        ),
        ("upgrade-tier-3-crystal-cove-epic-cavalry-plate-legacy-level-20", &[("DR 5/Chaotic", None, None)]),
        (
            "upgrade-tier-3-crystal-cove-cutthroats-smallblade-legacy-level-16",
            &[("Corrosive Salt", None, None), ("Doublestrike", Some("Enhancement"), Some(6))],
        ),
        (
            "upgrade-tier-2-crystal-cove-epic-duelists-leathers-legacy-level-20",
            &[("Epic Nimbleness", Some("Stacking"), None)],
        ),
        (
            "upgrade-tier-3-vaults-of-the-artificers-blasting-chime-level-11",
            &[
                ("Resonance", Some("Equipment"), Some(94)),
                ("Sonic Lore", Some("Equipment"), Some(14)),
                ("Sonic Guard +4", None, None),
            ],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-calomel-banded-heavy-repeater",
            &[("Enhancement Bonus", Some("Enhancement"), Some(6)), ("Dragon Bane 5", None, None)],
        ),
        ("upgrade-tier-3-vaults-of-the-artificers-epic-calomel-banded-heavy-repeater", &[("Lifedrinker", None, None)]),
        (
            "upgrade-tier-2-vaults-of-the-artificers-mournlode-breastplate-level-8",
            &[("Enhancement Bonus", Some("Enhancement"), Some(3)), ("Undead Guard +3", None, None)],
        ),
        ("upgrade-tier-3-vaults-of-the-artificers-mournlode-breastplate-level-12", &[("Undead Guard +4", None, None)]),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-mournlode-breastplate",
            &[("Enhancement Bonus", Some("Enhancement"), Some(6)), ("Undead Guard +5", None, None)],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-mournlode-greataxe-level-8",
            &[("Enhancement Bonus", Some("Enhancement"), Some(3)), ("Undead Bane 3", None, None)],
        ),
        ("upgrade-tier-3-vaults-of-the-artificers-epic-mournlode-greataxe", &[("Blinding Flash", None, None)]),
    ]);
}

#[test]
fn a_raid_upgrade_gives_the_enchantments_it_prints() {
    assert_choice_lines(&[
        (
            "crafting-upgradeable-item-black-abbot-breeze",
            &[("Greater Sirocco", None, None), ("Greater Telekinetic", None, None)],
        ),
        (
            "crafting-upgradeable-item-black-abbot-shroud-of-the-abbot",
            &[("Greater Light Resistance", Some("Enhancement"), None), ("Lesser Arcane Augmentation IX", None, None)],
        ),
        ("crafting-attuned-by-heroism-tier-3-celestia-brightest-star-of-day", &[("Banishing", None, None)]),
        ("crafting-finishing-touch-bazmorath-the-curator-of-decay", &[("Completed Weapon", None, None)]),
        (
            "crafting-attuned-by-heroism-tier-1-stormreaver-skybreaker-hand-of-the-stormreaver",
            &[("Enhancement Bonus", Some("Enhancement"), Some(8)), ("The Reaver's Quest", None, None)],
        ),
        (
            "crafting-attuned-by-heroism-tier-2-stormreaver-skybreaker-hand-of-the-stormreaver",
            &[("The Reaver's Fate", None, None)],
        ),
        (
            "crafting-upgradeable-item-stormreaver-madstone-shield",
            &[("Improved Bashing", None, None), ("Shield Bashing", Some("Enhancement"), Some(10))],
        ),
        ("crafting-upgradeable-item-stormreaver-tenderizer", &[("Bone Breaking", None, None), ("Spikes", None, None)]),
        ("crafting-suppressed-power-light-and-darkness", &[("DR 5/Epic", None, None), ("Bashing", None, None)]),
        (
            "crafting-suppressed-power-deaths-touch",
            &[("Unholy Burst", None, None), ("Necromancy Focus", Some("Equipment"), Some(2))],
        ),
        (
            "crafting-zhentarim-attuned-necklace-of-mystic-eidolons",
            &[
                ("Dexterity", Some("Insight"), Some(4)),
                ("Constitution", Some("Insight"), Some(4)),
                ("Eidolon Summons (Zhentarim Attuned)", None, None),
                ("Augment Summoning", None, None),
            ],
        ),
    ]);
}

#[test]
fn an_upgrade_that_adds_charges_gives_its_other_lines() {
    assert_choice_lines(&[
        ("crafting-upgradeable-item-black-abbot-noxious-embers", &[("Spell Lore VI", Some("Equipment"), Some(6))]),
        ("crafting-upgradeable-item-black-abbot-vile-blasphemy", &[("Greater Dispelling Guard", None, None)]),
        ("everbright", &[("Everbright", None, None)]),
    ]);
}

#[test]
fn a_ritual_soulforge_or_crafted_choice_gives_the_enchantment_an_item_prints() {
    assert_choice_lines(&[
        ("legendary-ooze-sealedinfire", &[("Legendary Ooze (Sealed in Fire)", None, None)]),
        ("legendary-salt-sealedinfire", &[("Legendary Salt", None, None)]),
        ("essence-of-ultimatum", &[("Petrification Immunity", None, None)]),
        ("crystallized-drop-of-tea", &[("Efficient Metamagic - Empower IV", Some("Equipment"), None)]),
        ("deconstructor", &[("Adamantine", None, None), ("Destruction", None, None)]),
        ("scourge-of-the-outsiders", &[("Banishing", None, None)]),
        ("topaz-of-quick-movements", &[("Feat: Quick Draw", None, None)]),
        ("true-sight", &[("True Seeing", None, None)]),
        ("feather-fall", &[("Feather Falling", None, None)]),
        ("tendon-slice", &[("Tendon Slice", None, Some(12))]),
        ("insightful-tendon-slice", &[("Insightful Tendon Slice", None, Some(5))]),
        ("shield-bash", &[("Shield Bashing", Some("Enhancement"), Some(24))]),
    ]);
}

#[test]
fn an_upgrade_prints_the_enchantment_and_not_the_stat_behind_it() {
    assert_choice_lines(&[
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-cloak-of-flames",
            &[
                ("Combustion", Some("Equipment"), Some(116)),
                ("Fire Lore", Some("Equipment"), Some(17)),
                ("Fire Absorption", Some("Enhancement"), Some(28)),
            ],
        ),
        (
            "upgrade-tier-3-vaults-of-the-artificers-epic-ring-of-master-artifice",
            &[
                ("Wizardry", Some("Enhancement"), Some(220)),
                ("Reconstruction", Some("Equipment"), Some(122)),
                ("Repair Lore", Some("Equipment"), Some(18)),
                ("Repair Systems", None, None),
            ],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-ring-of-the-stalker",
            &[
                ("Ghostly", None, None),
                ("Deception", Some("Insight"), Some(4)),
                ("Seeker", Some("Enhancement"), Some(10)),
            ],
        ),
        (
            "upgrade-tier-3-vaults-of-the-artificers-spare-hand-level-15",
            &[
                ("Riposte", Some("Insight"), Some(4)),
                ("Disable Device", Some("Competence"), Some(17)),
                ("Open Lock", Some("Competence"), Some(17)),
            ],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-bracers-of-wind",
            &[
                ("Magnetism", Some("Equipment"), Some(116)),
                ("Lightning Lore", Some("Equipment"), Some(17)),
                ("Dodge", Some("Enhancement"), Some(10)),
            ],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-rock-boots",
            &[("Corrosion", Some("Equipment"), Some(116)), ("Acid Lore", Some("Equipment"), Some(17))],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-frozen-tunic",
            &[
                ("Armor Bonus", Some("Armor"), Some(8)),
                ("Glaciation", Some("Equipment"), Some(116)),
                ("Ice Lore", Some("Equipment"), Some(17)),
            ],
        ),
        ("upgrade-tier-3-crystal-cove-ratkiller-legacy-level-4", &[("Stunning", Some("Enhancement"), Some(4))]),
        (
            "upgrade-tier-3-crystal-cove-cavalry-plate-legacy-level-12",
            &[("Greater False Life", Some("Enhancement"), None)],
        ),
        (
            "crafting-attuned-by-heroism-tier-2-dragonscale-flawless-blue-dragonhide-armor",
            &[("Spell Lore IX", Some("Equipment"), Some(9))],
        ),
        (
            "upgrade-tier-2-crystal-cove-epic-ornamented-dagger-legacy-level-24",
            &[("Spell Lore VIII", Some("Equipment"), Some(8))],
        ),
        (
            "crafting-upgradeable-item-stormreaver-madstone-boots",
            &[
                ("Dexterity", Some("Enhancement"), Some(6)),
                ("Potency", Some("Equipment"), Some(52)),
                ("Striding", Some("Enhancement"), Some(30)),
            ],
        ),
        (
            "crafting-upgradeable-item-stormreaver-amulet-of-the-stormreaver",
            &[("Superior Lightning Resistance", Some("Enhancement"), None)],
        ),
        (
            "crafting-attuned-by-heroism-tier-2-stormreaver-stormreavers-tablecloth",
            &[("Spell Penetration III", Some("Equipment"), Some(3))],
        ),
        (
            "upgrade-tier-2-crystal-cove-brawling-gloves-legacy-level-12",
            &[("Sneak Attack Bonus", Some("Enhancement"), Some(3))],
        ),
        (
            "crafting-upgradeable-item-stormreaver-treason",
            &[("Sneak Attack Bonus", Some("Enhancement"), Some(4)), ("Armor-Piercing", Some("Enhancement"), Some(15))],
        ),
        (
            "crafting-attuned-by-heroism-tier-2-stormreaver-rebellion",
            &[("Armor-Piercing", Some("Enhancement"), Some(20))],
        ),
        ("crafting-attuned-by-heroism-tier-2-stormreaver-idol-of-fortune", &[("Good Luck", Some("Luck"), Some(3))]),
        (
            "crafting-suppressed-power-quorforged-docent-of-battle",
            &[("Superior False Life", Some("Enhancement"), None), ("Vitality", Some("Vitality"), Some(20))],
        ),
        ("crafting-suppressed-power-elocators-habiliment", &[("Greater Nimbleness", Some("Stacking"), None)]),
        (
            "crafting-suppressed-power-terror",
            &[("Intimidate", Some("Competence"), Some(15)), ("Deception +3", Some("Enhancement"), None)],
        ),
    ]);
}

#[test]
fn an_upgrade_gives_the_lines_its_name_shortens_or_leaves_out() {
    assert_choice_lines(&[
        (
            "crafting-zhentarim-attuned-manual-of-stealthy-pilfering",
            &[
                ("Good Luck", Some("Luck"), Some(3)),
                ("Dexterity Skills", Some("Exceptional"), Some(6)),
                ("Intelligence Skills", Some("Exceptional"), Some(6)),
                ("Use Magic Device", Some("Competence"), Some(5)),
            ],
        ),
        (
            "upgrade-tier-3-crystal-cove-epic-treasure-hunters-spyglass-legacy-level-24",
            &[
                ("Intelligence", Some("Insight"), Some(3)),
                ("Open Lock", Some("Competence"), Some(20)),
                ("Use Magic Device", Some("Enhancement"), Some(4)),
            ],
        ),
        (
            "upgrade-tier-3-vaults-of-the-artificers-epic-spare-hand",
            &[
                ("Riposte", Some("Insight"), Some(5)),
                ("Combat Mastery", Some("Insight"), Some(5)),
                ("Use Magic Device", Some("Competence"), Some(4)),
                ("Doublestrike", Some("Enhancement"), Some(12)),
            ],
        ),
        (
            "upgrade-tier-2-crystal-cove-epic-brigands-cutlass-legacy-level-24",
            &[("Enhancement Bonus", Some("Enhancement"), Some(7)), ("Incite", Some("Enhancement"), Some(30))],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-rock-boots-level-11",
            &[
                ("Corrosion", Some("Equipment"), Some(88)),
                ("Acid Lore", Some("Equipment"), Some(13)),
                ("Immunity to Slippery Surfaces", None, None),
            ],
        ),
        (
            "upgrade-tier-3-crystal-cove-epic-brawling-gloves-legacy-level-24",
            &[("Sneak Attack Bonus", Some("Enhancement"), Some(5))],
        ),
        ("crafting-alchemical-crafting-tier-2-tovens-hammer", &[("Transform Kinetic Energy", None, None)]),
    ]);
}

#[test]
fn a_set_line_grants_its_sets_and_no_line_of_its_own() {
    let choices = authored_choices();
    for (slug, sets) in [
        (
            "crafting-attuned-by-heroism-tier-1-mikrom-sum-agony-the-knife-in-the-dark",
            &["Planar Focus: Erudition", "Planar Focus: Prowess", "Planar Focus: Subterfuge"][..],
        ),
        ("crafting-nearly-finished-magewrights-cloak", &["Magewright's Expertise"][..]),
    ] {
        let choice = choice(&choices, slug);
        assert_eq!(choice.sets, sets, "{slug}");
        assert!(choice.lines.is_empty(), "{slug}");
    }
}

#[test]
fn an_item_from_before_update_39_gives_the_lines_of_its_legacy_twin() {
    let choices = authored_choices();
    let choices_before_update_39 =
        choices.iter().filter(|choice| choice.slug.ends_with("-pre-u39")).collect::<Vec<_>>();
    assert!(!choices_before_update_39.is_empty());
    for choice_before in choices_before_update_39 {
        let legacy_twin = choice_before.slug.trim_end_matches("-pre-u39").replace("-level-", "-legacy-level-");
        assert!(!choice_before.lines.is_empty(), "{}", choice_before.slug);
        assert_eq!(
            choice_before.printed_lines(),
            choice(&choices, &legacy_twin).printed_lines(),
            "{}",
            choice_before.slug
        );
    }
}

#[test]
fn a_choice_grants_the_bonuses_its_source_gives() {
    let choices = authored_choices();
    let mut buccaneer =
        vec![("Armor Class", "Deflection", 7), ("Dexterity", "Enhancement", 8), ("Saving Throws", "Luck", 2)];
    buccaneer.extend(EFFECT_MAP.group_members("All Skills").unwrap().iter().map(|skill| (skill.as_str(), "Luck", 2)));
    buccaneer.sort_unstable();
    let expected_bonuses: &[(&str, &[ExpectedBonus])] = &[
        (
            "unleash-the-resistance",
            &[
                ("Electric Absorption", "Profane", 5),
                ("Electric Resistance", "Competence", 20),
                ("Fire Absorption", "Profane", 5),
                ("Fire Resistance", "Competence", 20),
            ],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-frozen-tunic-level-8",
            &[("Armor Class", "Armor", 5), ("Cold Spell Lore", "Equipment", 11), ("Cold Spell Power", "Equipment", 74)],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-frozen-tunic-level-12",
            &[("Armor Class", "Armor", 6), ("Cold Spell Lore", "Equipment", 13), ("Cold Spell Power", "Equipment", 88)],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-frozen-tunic-level-16",
            &[
                ("Armor Class", "Armor", 7),
                ("Cold Spell Lore", "Equipment", 15),
                ("Cold Spell Power", "Equipment", 102),
            ],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-frozen-tunic",
            &[
                ("Armor Class", "Armor", 8),
                ("Cold Spell Lore", "Equipment", 17),
                ("Cold Spell Power", "Equipment", 116),
            ],
        ),
        (
            "upgrade-tier-3-vaults-of-the-artificers-epic-ring-of-the-stalker",
            &[
                ("Seeker", "Enhancement", 11),
                ("Sneak Attack Damage", "Enhancement", 13),
                ("Sneak Attack Hit", "Enhancement", 8),
            ],
        ),
        (
            "upgrade-tier-2-vaults-of-the-artificers-epic-cloak-of-flames",
            &[
                ("Fire Absorption", "Enhancement", 28),
                ("Fire Spell Lore", "Equipment", 17),
                ("Fire Spell Power", "Equipment", 116),
            ],
        ),
        (
            "upgrade-tier-3-vaults-of-the-artificers-elemental-greataxe-of-fire-level-12",
            &[("Cold Resistance", "Enhancement", 29)],
        ),
        ("upgrade-tier-2-crystal-cove-epic-ring-of-the-buccaneer-legacy-level-24", &buccaneer),
        ("upgrade-tier-2-crystal-cove-epic-ratkiller-legacy-level-20", &[("Stun DC", "Enhancement", 10)]),
        (
            "upgrade-tier-3-crystal-cove-epic-brawling-gloves-legacy-level-24",
            &[("Sneak Attack Damage", "Enhancement", 8), ("Sneak Attack Hit", "Enhancement", 5)],
        ),
        (
            "cannith-orb-enhancement",
            &[
                ("Acid Resistance", "Orb", 13),
                ("Cold Resistance", "Orb", 13),
                ("Electric Resistance", "Orb", 13),
                ("Fire Resistance", "Orb", 13),
                ("Saving Throws", "Orb", 13),
                ("Sonic Resistance", "Orb", 13),
            ],
        ),
        (
            "upgrade-tier-2-crystal-cove-brawling-gloves-legacy-level-12",
            &[("Sneak Attack Damage", "Enhancement", 5), ("Sneak Attack Hit", "Enhancement", 3)],
        ),
    ];
    for (slug, expected) in expected_bonuses {
        let mut granted = choice(&choices, slug)
            .bonuses()
            .map(|bonus| (bonus.stat.as_str(), bonus.bonus_type.as_str(), bonus.amount))
            .collect::<Vec<_>>();
        granted.sort_unstable();
        assert_eq!(granted, *expected, "{slug}");
    }
}

fn served_sentence(effect_name: &str) -> Option<String> {
    read_only_authored_database()
        .query_row("SELECT description_template FROM effects WHERE name = ?1", [effect_name], |row| row.get(0))
        .unwrap()
}

#[test]
fn an_enchantment_has_the_sentence_a_source_gives_it_or_none() {
    assert_eq!(
        served_sentence("Enhancement Bonus").as_deref(),
        Some("Weapons and shields: +{1} %b1 bonus to attack and damage rolls. Armor and shields: +{1} %b1 bonus to Armor Class.")
    );
    assert_eq!(served_sentence("Insightful Tendon Slice"), None);
    assert!(served_sentence("Relentless Fury").unwrap().contains("5% Enhancement damage bonus"));
}

#[test]
fn tendon_slice_prints_its_duration_without_a_plus_sign() {
    let choices = authored_choices();
    assert_eq!(choice(&choices, "tendon-slice-4").lines[0].printed_line, "Tendon Slice 4");
}

#[test]
fn an_enhancement_bonus_line_adds_to_no_stat_total() {
    let choices = authored_choices();
    let mut enhancement_bonuses =
        choices.iter().flat_map(|choice| &choice.lines).filter(|line| line.name == "Enhancement Bonus").peekable();
    assert!(enhancement_bonuses.peek().is_some());
    assert!(enhancement_bonuses.all(|line| line.bonuses.is_empty()));
}

#[test]
fn no_choice_counts_its_enhancement_bonus_as_armor_class() {
    let counting_choices = authored_choices()
        .into_iter()
        .filter(|choice| format!("{}\n{}", choice.name, choice.text).to_lowercase().contains("enhancement bonus"))
        .filter(|choice| choice.bonuses().any(|bonus| bonus.stat == "Armor Class" && bonus.bonus_type == "Enhancement"))
        .map(|choice| choice.slug)
        .collect::<Vec<_>>();
    assert_eq!(counting_choices, Vec::<String>::new());
}

fn enhancement_bonus_headings(text: &str) -> impl Iterator<Item = i64> + '_ {
    text.lines().filter_map(|line| {
        let (heading, _) = line.split_once(':')?;
        heading.trim().strip_prefix('+')?.strip_suffix(" Enhancement Bonus")?.parse().ok()
    })
}

fn printed_enhancement_bonuses(choice: &Choice) -> BTreeSet<i64> {
    let raw_amounts = choice
        .raw_amounts
        .iter()
        .filter(|raw| choice.owner_kind == "socket_option" && raw.effect_type == "Weapon_Enchantment")
        .map(|raw| raw.amount);
    enhancement_bonus_headings(&choice.text).chain(raw_amounts).collect()
}

fn unserved_enhancement_bonuses(choices: &[Choice]) -> Vec<String> {
    choices
        .iter()
        .flat_map(|choice| {
            let served_amounts = choice
                .lines
                .iter()
                .filter(|line| {
                    line.effect_name == "Enhancement Bonus" && line.bonus_type.as_deref() == Some("Enhancement")
                })
                .filter_map(|line| line.value)
                .collect::<BTreeSet<_>>();
            printed_enhancement_bonuses(choice)
                .difference(&served_amounts)
                .copied()
                .collect::<Vec<_>>()
                .into_iter()
                .map(|amount| {
                    format!("{}: prints +{amount} Enhancement Bonus, but serves no such amount", choice.label)
                })
        })
        .collect()
}

#[test]
fn every_choice_that_prints_an_enhancement_bonus_serves_its_amount() {
    let choices = authored_choices();
    assert!(choices.iter().any(|choice| !printed_enhancement_bonuses(choice).is_empty()));
    assert_eq!(unserved_enhancement_bonuses(&choices), Vec::<String>::new());

    let (_folder, db) = writable_authored_database();
    db.execute(
        "UPDATE socket_option_effects SET value = NULL WHERE option_id = ?1",
        [choice(&choices, "upgrade-tier-2-crystal-cove-duelists-leathers-legacy-level-16").id],
    )
    .unwrap();
    assert_eq!(
        unserved_enhancement_bonuses(&self::choices(&db)),
        ["socket option upgrade-tier-2-crystal-cove-duelists-leathers-legacy-level-16 / +5 Enhancement Bonus: prints +5 Enhancement Bonus, but serves no such amount"]
    );
}

const LINES_TYPED_FROM_A_RAW_AMOUNT: &[(&str, &str, &str)] = &[
    (COMBUSTION, "Combustion", "SpellPower"),
    ("mystical--corrosion-90-metal-type-effect-earthgrab-guard", "Corrosion", "SpellPower"),
    ("mystical--glaciation-90-metal-type-effect-freezing-ice-guard", "Glaciation", "SpellPower"),
    ("mystical--magnetism-90-metal-type-effect-air-guard", "Magnetism", "SpellPower"),
    ("woeful-quality-seeker-legendary", "Seeker", "Weapon_AttackCritical"),
    ("fire-i--seeker-legendary-magma-surge-guard", "Seeker", "Weapon_DamageCritical"),
    (FIERY_DETONATION, "Enhancement Bonus", "Weapon_Enchantment"),
    ("martial--6-enhancement-bonus-acid-torrent-red-augment-slot", "Enhancement Bonus", "Weapon_Enchantment"),
    ("martial--6-enhancement-bonus-electric-storm-red-augment-slot", "Enhancement Bonus", "Weapon_Enchantment"),
    ("martial--6-enhancement-bonus-freezing-gale-red-augment-slot", "Enhancement Bonus", "Weapon_Enchantment"),
    ("curse-of-minor-prowess", "Attack and Damage", "Weapon_AttackAndDamage"),
    ("curse-of-major-prowess", "Attack and Damage", "Weapon_AttackAndDamage"),
    ("curse-of-minor-breath", "Breath Weapon Spell Focus", "TacticalDC"),
    ("curse-of-major-breath", "Breath Weapon Spell Focus", "TacticalDC"),
    ("seeker-5", "Seeker", "Weapon_DamageCritical"),
];

fn lines_differing_from_their_raw_amount(choices: &[Choice]) -> Vec<String> {
    LINES_TYPED_FROM_A_RAW_AMOUNT
        .iter()
        .filter_map(|(slug, line_name, effect_type)| {
            let choice = choice(choices, slug);
            let value = choice.lines.iter().find(|line| line.name == *line_name).unwrap().value;
            let raw_amount = choice.raw_amounts.iter().find(|raw| raw.effect_type == *effect_type).unwrap().amount;
            (value != Some(raw_amount))
                .then(|| format!("{slug}: {line_name} is {value:?}, its raw amount {raw_amount}"))
        })
        .collect()
}

#[test]
fn a_typed_line_follows_the_raw_amount_an_import_can_change() {
    let choices = authored_choices();
    assert_eq!(lines_differing_from_their_raw_amount(&choices), Vec::<String>::new());
    let (_folder, db) = writable_authored_database();
    db.execute(
        "UPDATE modifiers SET amounts = '[100]' WHERE source_kind = 'augment' AND amounts = '[90]' AND source_id = ?1",
        [choice(&choices, COMBUSTION).id],
    )
    .unwrap();
    assert_eq!(
        lines_differing_from_their_raw_amount(&self::choices(&db)),
        [format!("{COMBUSTION}: Combustion is Some(90), its raw amount 100")]
    );
}

fn amounts_typed_with_a_plus(recipe_option: &str) -> Vec<i64> {
    let mut amounts = recipe_option
        .split('+')
        .skip(1)
        .map(|rest| rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap())
        .collect::<Vec<_>>();
    amounts.sort_unstable();
    amounts
}

#[test]
fn a_legendary_alchemical_choice_has_the_amounts_the_wiki_types_on_its_recipe() {
    let choices = authored_choices();
    let recipes: Vec<(String, String)> = rows(
        &read_only_authored_database(),
        "SELECT recipe.option, augment.slug
           FROM crafting_recipes recipe JOIN crafting_systems system ON system.id = recipe.system_id
           JOIN crafting_recipe_augments made ON made.recipe_id = recipe.id
           JOIN augments augment ON augment.id = made.augment_id
          WHERE system.slug = 'alchemical-crafting' AND recipe.tier = 'legendary'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    let mut differences = Vec::new();
    let mut compared_amount_count = 0;
    for (recipe_option, slug) in &recipes {
        let typed_amounts = amounts_typed_with_a_plus(recipe_option);
        let lines = &choice(&choices, slug).lines;
        let mut line_amounts =
            lines.iter().filter_map(|line| line.value).filter(|amount| *amount > 0).collect::<Vec<_>>();
        line_amounts.sort_unstable();
        compared_amount_count += typed_amounts.len();
        if line_amounts != typed_amounts {
            differences.push(format!("{slug}: {line_amounts:?}, but its recipe types {recipe_option:?}"));
        }
    }
    assert!(compared_amount_count > 0);
    assert!(differences.is_empty(), "{} differences:\n{}", differences.len(), differences.join("\n"));
}

fn texts_disowning_a_line_beside_them(choices: &[Choice]) -> Vec<String> {
    choices
        .iter()
        .filter(|choice| choice.is_made_by_crafting() && !choice.lines.is_empty())
        .filter_map(|choice| {
            let text = choice.text.to_lowercase();
            ["no effects", "???", "by ?", "guess"]
                .iter()
                .find(|placeholder| text.contains(*placeholder))
                .map(|placeholder| format!("{}: says {placeholder:?} beside its lines", choice.label))
        })
        .collect()
}

fn texts_naming_another_choices_enchantment(choices: &[Choice]) -> Vec<String> {
    let names_of = |choice: &Choice| {
        choice
            .lines
            .iter()
            .filter(|line| line.is_enchantment)
            .flat_map(|line| [line.effect_name.clone(), line.name.clone()])
            .collect::<BTreeSet<_>>()
    };
    let choices_with_enchantments = choices
        .iter()
        .filter(|choice| choice.is_made_by_crafting())
        .map(|choice| (choice, names_of(choice)))
        .filter(|(_, names)| !names.is_empty())
        .collect::<Vec<_>>();
    let names_of_every_choice = choices_with_enchantments.iter().flat_map(|(_, names)| names).collect::<BTreeSet<_>>();
    choices_with_enchantments
        .iter()
        .flat_map(|(choice, names)| {
            choice
                .text
                .lines()
                .flat_map(|line| [Some(line), line.split_once(':').map(|(heading, _)| heading)])
                .flatten()
                .map(|named| named.trim().to_string())
                .filter(|named| names_of_every_choice.contains(named) && !names.contains(named))
                .map(|named| format!("{}: a line of its text names {named:?}, which it does not give", choice.label))
        })
        .collect()
}

#[test]
fn a_crafting_choices_text_neither_disowns_its_lines_nor_names_an_enchantment_only_another_choice_gives() {
    const GLOVES: &str = "crafting-suppressed-power-gloves-of-titans-grip";
    const GLOVES_LABEL: &str = "socket option crafting-suppressed-power-gloves-of-titans-grip / Adds Reconstruction +84, Repair Lore V and Repair Systems";
    let choices = authored_choices();
    assert_eq!(texts_disowning_a_line_beside_them(&choices), Vec::<String>::new());
    assert_eq!(texts_naming_another_choices_enchantment(&choices), Vec::<String>::new());

    let (_folder, db) = writable_authored_database();
    let describe_gloves = |text: &str| {
        db.execute("UPDATE socket_options SET description = ?2 WHERE id = ?1", (choice(&choices, GLOVES).id, text))
            .unwrap();
    };
    db.execute(
        "UPDATE augments SET effect_description = 'Electric Strom: No effects' WHERE id = ?1",
        [choice(&choices, "air-ii--electric-storm").id],
    )
    .unwrap();
    describe_gloves("Repair Lore V: ???");
    assert_eq!(
        texts_disowning_a_line_beside_them(&self::choices(&db)).into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "augment air-ii--electric-storm: says \"no effects\" beside its lines".to_string(),
            format!("{GLOVES_LABEL}: says \"???\" beside its lines"),
        ])
    );
    describe_gloves("Flaming Blast 6: 6d6 fire damage");
    assert_eq!(
        texts_naming_another_choices_enchantment(&self::choices(&db)),
        [format!("{GLOVES_LABEL}: a line of its text names \"Flaming Blast 6\", which it does not give")]
    );
}

fn items_giving(db: &Connection, effect_name: &str) -> Vec<(String, Option<i64>)> {
    rows(
        db,
        "SELECT item.slug, link.value FROM item_effects link JOIN items item ON item.id = link.item_id
           JOIN effects effect ON effect.id = link.effect_id WHERE effect.name = ?1 ORDER BY item.slug",
        [effect_name],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

#[test]
fn an_item_with_the_planar_searing_socket_has_the_line_itself_and_no_choice_of_the_socket_gives_it() {
    let db = read_only_authored_database();
    let items_with_the_socket: Vec<String> = rows(
        &db,
        "SELECT DISTINCT item.slug FROM item_augment_slots socket JOIN items item ON item.id = socket.item_id
           JOIN augment_slot_types slot ON slot.id = socket.slot_id WHERE slot.label = 'crafting: planar searing'",
        [],
        |row| row.get(0),
    );
    assert!(!items_with_the_socket.is_empty());
    let items_with_the_line = items_giving(&db, "Planar Searing");
    for item in items_with_the_socket {
        let line_count = items_with_the_line.iter().filter(|(slug, _)| *slug == item).count();
        assert_eq!(line_count, 1, "{item}");
    }
    let choices = authored_choices();
    let mut crafting_lines =
        choices.iter().filter(|choice| choice.is_made_by_crafting()).flat_map(|choice| &choice.lines);
    assert!(!crafting_lines.any(|line| line.effect_name == "Planar Searing"));
}

#[test]
fn the_chain_shirt_grants_the_same_crippling_as_the_sovereign_rune() {
    let choices = authored_choices();
    let rune = choice(&choices, "sovereign-rune-of-crippling");
    let shirts = items_giving(&read_only_authored_database(), &rune.lines[0].effect_name);
    assert!(shirts.contains(&("chain-shirt-of-crippling".to_string(), None)));
}

#[test]
fn the_level_15_cloak_of_flames_has_the_fire_shield_its_tier_1_picture_prints() {
    let owners = items_giving(&read_only_authored_database(), "Fire Shield (Hot)");
    assert_eq!(owners.iter().filter(|(slug, _)| slug == "cloak-of-flames-level-15").count(), 1);
}

#[test]
fn an_augment_widens_the_unconsciousness_range_by_a_positive_amount() {
    let choices = authored_choices();
    let amounts = choices
        .iter()
        .flat_map(|choice| &choice.lines)
        .filter(|line| line.effect_name == "Unconsciousness Range")
        .filter_map(|line| line.value)
        .collect::<Vec<_>>();
    assert!(!amounts.is_empty());
    assert!(amounts.iter().all(|amount| *amount > 0), "{amounts:?}");
}

#[test]
fn a_qualified_effect_prints_the_name_the_game_gives_it() {
    let effects: Vec<(String, Option<String>)> =
        rows(&read_only_authored_database(), "SELECT name, verbose_name_template FROM effects", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        });
    for qualifier in ["Legendary Green Steel", "Dinosaur Bone", "Worn", "Sealed in Fire", "Zhentarim Attuned"] {
        let suffix = format!(" ({qualifier})");
        let mut qualified = effects.iter().filter(|(name, _)| name.ends_with(&suffix)).peekable();
        assert!(qualified.peek().is_some(), "{qualifier}");
        for (name, printed_line) in qualified {
            assert_eq!(name.strip_suffix(&suffix), printed_line.as_deref());
        }
    }
}

#[test]
fn every_thunder_forged_option_gets_its_tiers_shared_lines_from_the_recipe_group() {
    let db = read_only_authored_database();
    let lines: Vec<String> = rows(
        &db,
        "SELECT recipe_group.name || ' / ' || slot.name || ' / ' || effect.name || COALESCE(' ' || link.value, '')
           FROM crafting_recipe_group_effects link
           JOIN crafting_recipe_groups recipe_group ON recipe_group.id = link.recipe_group_id
           JOIN crafting_systems system ON system.id = recipe_group.system_id
           JOIN effects effect ON effect.id = link.effect_id
           JOIN equipment_slots slot ON slot.id = link.equipment_slot_id
          WHERE system.slug = 'thunder-forged' ORDER BY recipe_group.sort_order, link.sort_order",
        [],
        |row| row.get(0),
    );
    assert_eq!(
        lines,
        [
            "Tier 1 / Main Hand / Enhancement Bonus 10",
            "Tier 1 / Main Hand / Epic Bane of Dragons",
            "Tier 1 / Off Hand / Orb Bonus 10",
            "Tier 1 / Off Hand / Epic Bane of Dragons",
            "Tier 2 / Main Hand / Enhancement Bonus 11",
            "Tier 2 / Main Hand / Greater Epic Bane of Dragons",
            "Tier 2 / Off Hand / Orb Bonus 11",
            "Tier 2 / Off Hand / Greater Epic Bane of Dragons",
            "Tier 3 / Main Hand / Enhancement Bonus 12",
            "Tier 3 / Off Hand / Orb Bonus 12",
        ]
    );
    let choices = authored_choices();
    let mut thunder_forged_lines = choices
        .iter()
        .filter(|choice| choice.crafting_systems.contains("thunder-forged"))
        .flat_map(|choice| &choice.lines);
    assert!(!thunder_forged_lines.any(|line| line.effect_name == "Orb Bonus"));
    let mut thunder_forged_orbs = items_giving(&db, "Orb Bonus");
    thunder_forged_orbs.retain(|(slug, _)| slug.starts_with("thunder-forged-"));
    assert_eq!(thunder_forged_orbs, [("thunder-forged-orb".to_string(), Some(9))]);
}
