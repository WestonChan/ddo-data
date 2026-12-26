use fixture::authored_database::read_only_authored_database;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

mod fixture;

enum MissingLine {
    IsFinal,
    AwaitsVerificationRequest,
    AwaitsIssue(&'static str),
}

struct ChoicesWithoutLine {
    reason: &'static str,
    missing_line: MissingLine,
    choices: &'static [&'static str],
}

const CHOICES_WITHOUT_LINE: &[ChoicesWithoutLine] = &[
    ChoicesWithoutLine {
        reason: "its page types a sentence and no enchantment name, and no cursed item is pictured",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &[
            "augment curse-of-major-masterworks",
            "augment curse-of-minor-masterworks",
            "augment curse-of-the-sentients-meal",
            "augment curse-of-the-unbreakable",
        ],
    },
    ChoicesWithoutLine {
        reason: "it stands for a group of guards, and its page names none of them",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &["augment damage-guards-2d8", "augment damage-guards-8d8"],
    },
    ChoicesWithoutLine {
        reason: "it leaves the weapon as it drops, and the weapon has its own line",
        missing_line: MissingLine::IsFinal,
        choices: &["augment no-upgrade"],
    },
    ChoicesWithoutLine {
        reason: "it clears the pick",
        missing_line: MissingLine::IsFinal,
        choices: &["augment no-augment"],
    },
    ChoicesWithoutLine {
        reason: "no source prints a line for the legendary metal, and the metal's own effect names no damage reduction",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &["augment byeshk", "augment cold-iron"],
    },
    ChoicesWithoutLine {
        reason:
            "no source prints a line for the legendary metal, and the effect Flametouched Iron grants saves instead",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &["augment flametouched-iron"],
    },
    ChoicesWithoutLine {
        reason: "no source prints a line for the legendary metal, and the effect Mithral describes armor only",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &["augment mithral"],
    },
    ChoicesWithoutLine {
        reason: "its tooltip prints a sentence and no enchantment name",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &[
            "augment citrene-of-greater-dragonmarks",
            "augment clearwater-diamond",
            "augment crystallized-unicorn-tear",
            "augment dolorous-shadows-legendary",
            "augment golems-heart",
            "augment shadowfang",
            "augment shadowhorn",
            "augment storms-bulwark",
            "augment woeful-shadows-legendary",
        ],
    },
    ChoicesWithoutLine {
        reason: "no page or picture prints a guard of 7d8, and a guessed rank is no name",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &[
            "augment 7d8-acid-guard",
            "augment 7d8-evil-guard",
            "augment 7d8-fire-guard",
            "augment 7d8-good-guard",
            "augment 7d8-ice-guard",
            "augment 7d8-lightning-guard",
            "augment 7d8-piercing-guard",
            "augment 7d8-solar-guard",
            "augment 7d8-sonic-guard",
            "augment 7d8-undead-guard",
        ],
    },
    ChoicesWithoutLine {
        reason: "no picture shows whether the upgraded weapon prints a line for its extra weapon dice",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &[
            "socket option crafting-attuned-by-heroism-tier-3-antipode-fist-of-the-horizon / Adds 0.5[W] Base Damage",
            "socket option crafting-attuned-by-heroism-tier-3-mornh-hammer-of-the-mountains / Adds +0.5[W]",
            "socket option crafting-attuned-by-heroism-tier-3-nightmare-the-fallen-moon / Adds +0.5[W] Dice Multiplier",
            "socket option crafting-attuned-by-heroism-tier-3-sireth-spear-of-the-sky / Adds 0.5[W] Weapon dice multiplier",
            "socket option crafting-attuned-by-heroism-tier-3-tinah-sword-of-the-sea / +0.5[W] Weapon Dice",
        ],
    },
    ChoicesWithoutLine {
        reason: "it is an ability with uses, and a choice cannot hold a clickie",
        missing_line: MissingLine::AwaitsIssue("WestonChan/ddo-data#166"),
        choices: &[
            "augment acid-storm",
            "augment fire-storm",
            "augment ice-storm",
            "augment lightning-storm",
            "augment aspect-of-air",
            "augment aspect-of-ash",
            "augment aspect-of-dust",
            "augment aspect-of-earth",
            "augment aspect-of-fire",
            "augment aspect-of-ice",
            "augment aspect-of-lightning",
            "augment aspect-of-magma",
            "augment aspect-of-mineral",
            "augment aspect-of-negative-energy",
            "augment aspect-of-ooze",
            "augment aspect-of-positive-energy",
            "augment aspect-of-radiance",
            "augment aspect-of-salt",
            "augment aspect-of-smoke",
            "augment aspect-of-steam",
            "augment aspect-of-vacuum",
            "augment aspect-of-water",
            "socket option crafting-almost-there-the-hallowed-splinters / Conjure Radiant Bolt",
            "socket option crafting-zhentarim-attuned-magestar / Magestar Absorption increases to 10 charges and adds a Green augment slot",
        ],
    },
    ChoicesWithoutLine {
        reason: "it marks the slot, which the item prints before any pick",
        missing_line: MissingLine::AwaitsIssue("WestonChan/ddo-data#181"),
        choices: &[
            "augment sealed-in-fire",
            "augment sealed-in-gloom",
            "augment sealed-in-mist",
            "augment sealed-in-undeath",
        ],
    },
    ChoicesWithoutLine {
        reason: "it takes a line off the item, and a choice cannot hold that",
        missing_line: MissingLine::AwaitsIssue("WestonChan/ddo-data#178"),
        choices: &[
            "socket option crafting-upgradeable-item-black-abbot-litany-of-the-dead / Removes Taint of Evil",
        ],
    },
    ChoicesWithoutLine {
        reason: "it is a base property of the shield, and no enchantment",
        missing_line: MissingLine::AwaitsIssue("WestonChan/ddo-data#72"),
        choices: &["augment shield-base-weapon-damage"],
    },
    ChoicesWithoutLine {
        reason: "it is a placeholder: the hat's choices are not in the data yet",
        missing_line: MissingLine::AwaitsIssue("WestonChan/ddo-data#119"),
        choices: &[
            "socket option crafting-enchantable-adventuring-bonus-admirals-tricorne / No Info in the Wiki",
            "socket option crafting-enchantable-crystal-rush-admirals-tricorne / No Info in the Wiki",
            "socket option crafting-enchantable-skilled-seaman-admirals-tricorne / No Info in the Wiki",
        ],
    },
    ChoicesWithoutLine {
        reason: "it changes nothing on the item",
        missing_line: MissingLine::IsFinal,
        choices: &[
            "socket option upgrade-tier-2-vaults-of-the-artificers-ring-of-the-stalker-level-15 / No change to item",
        ],
    },
    ChoicesWithoutLine {
        reason: "it is a placeholder: this slot's weapon choices are not in the data yet",
        missing_line: MissingLine::AwaitsIssue("WestonChan/ddo-data#68"),
        choices: &[
            "augment weapon-aspect-nyi",
            "augment weapon-devastation-nyi",
            "augment weapon-invasion-nyi",
            "augment weapon-subjugation-nyi",
        ],
    },
];

fn socket_colors(db: &Connection) -> BTreeSet<String> {
    db.prepare(
        "SELECT slot.label FROM slot_type_kinds slot_kind JOIN augment_slot_types slot ON slot.id = slot_kind.slot_id
          WHERE slot_kind.kind = 'augment_socket'",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn crafting_choices(db: &Connection) -> BTreeMap<String, bool> {
    let socket_colors = socket_colors(db);
    db.prepare(
        "WITH crafting_slots AS (
             SELECT DISTINCT slot_id FROM slot_type_kinds WHERE crafting_system_id IS NOT NULL
         ), augment_choices AS (
             SELECT fits.augment_id FROM crafting_slots crafting JOIN augment_slots fits ON fits.slot_id = crafting.slot_id
             UNION
             SELECT augment.id FROM crafting_system_families belongs JOIN augments augment ON augment.family = belongs.family
         )
         SELECT 'augment ' || augment.slug, augment.name,
                EXISTS (SELECT 1 FROM augment_effects WHERE augment_id = augment.id)
                  OR EXISTS (SELECT 1 FROM set_bonus_augments WHERE augment_id = augment.id),
                EXISTS (SELECT 1 FROM augment_socket_grants WHERE augment_id = augment.id)
           FROM augment_choices choice JOIN augments augment ON augment.id = choice.augment_id
         UNION ALL
         SELECT 'socket option ' || options.slug || ' / ' || option.name, option.name,
                EXISTS (SELECT 1 FROM socket_option_effects WHERE option_id = option.id)
                  OR EXISTS (SELECT 1 FROM socket_option_set_bonuses WHERE option_id = option.id),
                EXISTS (SELECT 1 FROM socket_option_grants WHERE option_id = option.id)
           FROM crafting_slots crafting JOIN socket_option_sets options ON options.slot_id = crafting.slot_id
           JOIN socket_options option ON option.set_id = options.id",
    )
    .unwrap()
    .query_map([], |row| {
        let (name, gives_line_or_set, grants_socket): (String, bool, bool) = (row.get(1)?, row.get(2)?, row.get(3)?);
        Ok((row.get(0)?, gives_line_or_set || (grants_socket && names_only_sockets(&name, &socket_colors))))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn names_only_sockets(choice_name: &str, socket_colors: &BTreeSet<String>) -> bool {
    choice_name.to_lowercase().split_whitespace().all(|word| {
        ["adds", "a", "an", "and", "augment", "slot", "slots"].contains(&word) || socket_colors.contains(word)
    })
}

fn choices_with_a_verification_request(db: &Connection) -> BTreeSet<String> {
    db.prepare(
        "SELECT 'augment ' || augment.slug FROM verification_requests request
           JOIN augments augment ON augment.id = request.owner_id WHERE request.owner_kind = 'augments'
         UNION ALL
         SELECT 'socket option ' || options.slug || ' / ' || MIN(option.name) FROM verification_requests request
           JOIN socket_option_sets options ON options.id = request.owner_id
           JOIN socket_options option ON option.set_id = options.id
          WHERE request.owner_kind = 'socket_option_sets' AND request.kind IS NULL
          GROUP BY options.id HAVING COUNT(*) = 1",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn choice_line_violations(db: &Connection, choices_without_line: &[ChoicesWithoutLine]) -> Vec<String> {
    let settled_by_choice = crafting_choices(db);
    let mut violations = Vec::new();
    let requested_choices = choices_with_a_verification_request(db);
    let mut listed_choices = BTreeSet::new();
    for ChoicesWithoutLine { reason, missing_line, choices } in choices_without_line {
        let awaited = match missing_line {
            MissingLine::IsFinal => "for good".to_string(),
            MissingLine::AwaitsVerificationRequest => "until its verification request is answered".to_string(),
            MissingLine::AwaitsIssue(issue) => format!("until {issue}"),
        };
        for choice in *choices {
            if !listed_choices.insert(*choice) {
                violations.push(format!("{choice}: is listed twice, once because {reason}"));
            }
            match settled_by_choice.get(*choice) {
                Some(false) => {}
                Some(true) => {
                    violations.push(format!(
                        "{choice}: gives a line, a set or a socket, but is listed without one {awaited}: {reason}"
                    ));
                }
                None => {
                    violations.push(format!(
                        "{choice}: is no choice of a crafting system, but is listed {awaited}: {reason}"
                    ));
                }
            }
            if matches!(missing_line, MissingLine::AwaitsVerificationRequest) && !requested_choices.contains(*choice) {
                violations.push(format!("{choice}: is listed {awaited}, and has none"));
            }
        }
    }
    for (choice, is_settled) in &settled_by_choice {
        if !is_settled && !listed_choices.contains(choice.as_str()) {
            violations.push(format!("{choice}: gives no line, set or socket, and no reason is listed"));
        }
    }
    violations
}

fn writable_authored_database() -> (tempfile::TempDir, Connection) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("authored-copy.db");
    read_only_authored_database().execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
    let db = Connection::open(path).unwrap();
    (folder, db)
}

#[test]
fn every_crafting_choice_gives_a_line_a_set_or_a_socket_or_has_a_listed_reason() {
    let violations = choice_line_violations(&read_only_authored_database(), CHOICES_WITHOUT_LINE);
    assert!(violations.is_empty(), "{} violations:\n{}", violations.len(), violations.join("\n"));
}

#[test]
fn a_choice_stripped_of_its_lines_is_reported() {
    const STRIP_SEEKER: &str = "DELETE FROM augment_effects WHERE augment_id =
        (SELECT id FROM augments WHERE slug = 'dolorous-seeker-legendary');";
    const STRIP_COMBUSTION: &str =
        "DELETE FROM augment_effects WHERE augment_id = (SELECT id FROM augments WHERE slug = 'fire-i--combustion');";
    const STRIP_GOOD_LUCK: &str =
        "DELETE FROM augment_effects WHERE augment_id = (SELECT id FROM augments WHERE slug = 'sapphire-of-good-luck-3');";
    const STRIP_TOVENS_HAMMER: &str = "DELETE FROM socket_option_effects WHERE option_id =
        (SELECT id FROM socket_options WHERE name = 'Adds Insightful Intelligence +2');";
    let (_folder, mut db) = writable_authored_database();
    let grants_a_socket: bool = db
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM augment_socket_grants granted JOIN augments a ON a.id = granted.augment_id
              WHERE a.slug = 'fire-i--combustion')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(grants_a_socket);

    for (strip_lines, choice) in [
        (STRIP_SEEKER, "augment dolorous-seeker-legendary"),
        (STRIP_COMBUSTION, "augment fire-i--combustion"),
        (STRIP_GOOD_LUCK, "augment sapphire-of-good-luck-3"),
        (
            STRIP_TOVENS_HAMMER,
            "socket option crafting-alchemical-crafting-tier-1-tovens-hammer / Adds Insightful Intelligence +2",
        ),
    ] {
        let expected = format!("{choice}: gives no line, set or socket, and no reason is listed");
        assert!(!choice_line_violations(&db, &[]).contains(&expected), "{choice}");
        let transaction = db.transaction().unwrap();
        transaction.execute_batch(strip_lines).unwrap();
        assert!(choice_line_violations(&transaction, &[]).contains(&expected), "{choice}");
    }
}

#[test]
fn a_set_or_a_listed_reason_settles_a_choice_without_lines() {
    let (_folder, db) = writable_authored_database();
    let mentions_seeker = |violations: Vec<String>| {
        violations.iter().any(|violation| violation.contains("augment dolorous-seeker-legendary"))
    };
    db.execute_batch(
        "DELETE FROM augment_effects WHERE augment_id =
             (SELECT id FROM augments WHERE slug = 'dolorous-seeker-legendary');",
    )
    .unwrap();
    assert!(mentions_seeker(choice_line_violations(&db, &[])));
    let listed = [ChoicesWithoutLine {
        reason: "it adds a socket and no enchantment",
        missing_line: MissingLine::IsFinal,
        choices: &["augment dolorous-seeker-legendary"],
    }];
    assert!(!mentions_seeker(choice_line_violations(&db, &listed)));

    db.execute_batch(
        "INSERT INTO set_bonus_augments (set_id, augment_id)
         SELECT (SELECT MIN(id) FROM set_bonuses), id FROM augments WHERE slug = 'dolorous-seeker-legendary';",
    )
    .unwrap();
    assert!(!mentions_seeker(choice_line_violations(&db, &[])));
}

#[test]
fn a_socket_settles_a_choice_only_when_its_name_says_nothing_else() {
    const SOCKET_ONLY: &str =
        "socket option upgrade-tier-3-crystal-cove-epic-cavalry-plate-legacy-level-24 / Adds a Blue augment slot";
    const SOCKET_AND_MORE: &str = "socket option upgrade-tier-3-crystal-cove-epic-cavalry-plate-legacy-level-24 / Adds DR 5/Chaotic and a Blue augment slot";
    let (_folder, db) = writable_authored_database();
    let is_reported = |db: &Connection, choice: &str| {
        choice_line_violations(db, &[])
            .contains(&format!("{choice}: gives no line, set or socket, and no reason is listed"))
    };
    assert!(crafting_choices(&db).contains_key(SOCKET_ONLY));
    assert!(!is_reported(&db, SOCKET_ONLY));
    assert!(!is_reported(&db, "augment purple-augment-slot"));

    db.execute_batch(
        "UPDATE socket_options SET name = 'Adds DR 5/Chaotic and a Blue augment slot' WHERE set_id =
             (SELECT id FROM socket_option_sets WHERE slug = 'upgrade-tier-3-crystal-cove-epic-cavalry-plate-legacy-level-24');",
    )
    .unwrap();
    assert!(is_reported(&db, SOCKET_AND_MORE));

    db.execute_batch(
        "UPDATE socket_options SET name = 'Adds a Blue augment slot' WHERE set_id =
             (SELECT id FROM socket_option_sets WHERE slug = 'upgrade-tier-3-crystal-cove-epic-cavalry-plate-legacy-level-24');
         DELETE FROM socket_option_grants WHERE option_id IN (SELECT option.id FROM socket_options option
             JOIN socket_option_sets options ON options.id = option.set_id
            WHERE options.slug = 'upgrade-tier-3-crystal-cove-epic-cavalry-plate-legacy-level-24');",
    )
    .unwrap();
    assert!(is_reported(&db, SOCKET_ONLY));
}

#[test]
fn a_request_on_a_set_of_one_option_is_that_options_request() {
    const OPTION: &str = "socket option upgrade-tier-2-crystal-cove-ornamented-dagger-legacy-level-12 / Potency +36";
    let listed = [ChoicesWithoutLine {
        reason: "no source prints its line",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &[OPTION],
    }];
    let unanswered = format!("{OPTION}: is listed until its verification request is answered, and has none");
    let (_folder, db) = writable_authored_database();
    db.execute_batch(
        "DELETE FROM socket_option_effects WHERE option_id IN (SELECT option.id FROM socket_options option
             JOIN socket_option_sets options ON options.id = option.set_id
            WHERE options.slug = 'upgrade-tier-2-crystal-cove-ornamented-dagger-legacy-level-12');",
    )
    .unwrap();
    let mentions_option =
        |violations: Vec<String>| violations.into_iter().filter(|text| text.contains(OPTION)).collect::<Vec<_>>();
    assert_eq!(mentions_option(choice_line_violations(&db, &listed)), [unanswered]);
    db.execute_batch(
        "INSERT INTO verification_requests (owner_kind, owner_id, question, assumed_value, raised)
         SELECT 'socket_option_sets', id, 'Which line does it print?', '\"No line is served.\"', '2026-12-25'
           FROM socket_option_sets WHERE slug = 'upgrade-tier-2-crystal-cove-ornamented-dagger-legacy-level-12';",
    )
    .unwrap();
    assert_eq!(mentions_option(choice_line_violations(&db, &listed)), Vec::<String>::new());
}

#[test]
fn a_faulty_listing_is_reported() {
    let listings = [
        ChoicesWithoutLine {
            reason: "it adds a socket and no enchantment",
            missing_line: MissingLine::IsFinal,
            choices: &["augment dolorous-seeker-legendary", "augment dolorous-shadows-legendary"],
        },
        ChoicesWithoutLine {
            reason: "it is an ability with uses",
            missing_line: MissingLine::AwaitsIssue("WestonChan/ddo-data#166"),
            choices: &["augment dolorous-seeker-mythic", "augment dolorous-shadows-legendary"],
        },
        ChoicesWithoutLine {
            reason: "no source prints its line",
            missing_line: MissingLine::AwaitsVerificationRequest,
            choices: &["augment woeful-shadows-legendary", "augment miserable-undead-bane-legendary"],
        },
    ];
    let (_folder, db) = writable_authored_database();
    db.execute_batch(
        "DELETE FROM augment_effects WHERE augment_id =
             (SELECT id FROM augments WHERE slug = 'miserable-undead-bane-legendary');",
    )
    .unwrap();
    assert_eq!(
        choice_line_violations(&db, &listings)
            .into_iter()
            .filter(|violation| !violation.ends_with("and no reason is listed"))
            .collect::<Vec<_>>(),
        [
            "augment dolorous-seeker-legendary: gives a line, a set or a socket, but is listed without one for good: it adds a socket and no enchantment",
            "augment dolorous-seeker-mythic: is no choice of a crafting system, but is listed until WestonChan/ddo-data#166: it is an ability with uses",
            "augment dolorous-shadows-legendary: is listed twice, once because it is an ability with uses",
            "augment miserable-undead-bane-legendary: is listed until its verification request is answered, and has none",
        ]
    );
}

const FIERY_DETONATION: &str = "martial--6-enhancement-bonus-fiery-detonation-red-augment-slot";
const COMBUSTION: &str = "mystical--combustion-90-metal-type-effect-magma-surge-guard";

fn choice_lines(db: &Connection, slug: &str) -> Vec<(String, Option<String>, Option<i64>)> {
    db.prepare(
        "WITH links AS (
             SELECT link.sort_order, link.alias, link.effect_id, link.bonus_type_id, link.value
               FROM augment_effects link JOIN augments augment ON augment.id = link.augment_id WHERE augment.slug = ?1
             UNION ALL
             SELECT link.sort_order, link.alias, link.effect_id, link.bonus_type_id, link.value
               FROM socket_option_effects link JOIN socket_options option ON option.id = link.option_id
               JOIN socket_option_sets options ON options.id = option.set_id WHERE options.slug = ?1
         )
         SELECT COALESCE(link.alias, effect.name), bonus_type.name, link.value
           FROM links link JOIN effects effect ON effect.id = link.effect_id
           LEFT JOIN bonus_types bonus_type ON bonus_type.id = link.bonus_type_id ORDER BY link.sort_order",
    )
    .unwrap()
    .query_map([slug], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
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
fn an_enchantment_no_source_gives_a_sentence_for_serves_none() {
    let description: Option<String> = read_only_authored_database()
        .query_row("SELECT description_template FROM effects WHERE name = 'Insightful Tendon Slice'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(description, None);
}

#[test]
fn a_set_line_grants_its_sets_and_no_line_of_its_own() {
    let db = read_only_authored_database();
    for (slug, expected) in [
        (
            "crafting-attuned-by-heroism-tier-1-mikrom-sum-agony-the-knife-in-the-dark",
            &["Planar Focus: Erudition", "Planar Focus: Prowess", "Planar Focus: Subterfuge"][..],
        ),
        ("crafting-nearly-finished-magewrights-cloak", &["Magewright's Expertise"][..]),
    ] {
        let sets = db
            .prepare(
                "SELECT set_bonus.name FROM socket_option_set_bonuses granted
                   JOIN set_bonuses set_bonus ON set_bonus.id = granted.set_bonus_id
                   JOIN socket_options option ON option.id = granted.option_id
                   JOIN socket_option_sets options ON options.id = option.set_id
                  WHERE options.slug = ?1 ORDER BY set_bonus.name",
            )
            .unwrap()
            .query_map([slug], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<String>>>()
            .unwrap();
        assert_eq!(sets, expected, "{slug}");
        assert_eq!(choice_lines(&db, slug), [], "{slug}");
    }
}

fn amounts_named_beside(line: &str, choice_name: &str) -> Vec<i64> {
    let (line, choice_name) = (line.to_lowercase(), choice_name.to_lowercase());
    let leading_amount =
        |text: &str| text.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i64>().ok();
    choice_name
        .match_indices(&line)
        .filter_map(|(start, _)| {
            let after = choice_name[start + line.len()..].trim_start();
            let amount_after = leading_amount(after.strip_prefix("to ").unwrap_or(after).trim_start_matches('+'));
            let word_before = choice_name[..start].split_whitespace().last().unwrap_or_default();
            amount_after.or_else(|| word_before.strip_prefix('+')?.parse().ok())
        })
        .collect()
}

#[test]
fn the_amount_beside_a_line_is_read_from_either_side() {
    for (line, choice_name, amounts) in [
        ("Enhancement Bonus", "+6 Enhancement Bonus and Incite 30", vec![6]),
        ("Incite", "+6 Enhancement Bonus and Incite 30", vec![30]),
        ("Sonic Lore", "Upgrades Sonic Lore to 17% and Resonance to 116 and a Colorless augment slot", vec![17]),
        ("Doublestrike", "Adds Corrosive Salt and Doublestrike 6%", vec![6]),
        ("Corrosive Salt", "Adds Corrosive Salt and Doublestrike 6%", vec![]),
    ] {
        assert_eq!(amounts_named_beside(line, choice_name), amounts, "{line} in {choice_name}");
    }
}

#[test]
fn an_amount_in_an_options_name_is_the_amount_its_line_gives() {
    let db = read_only_authored_database();
    let mut compared_amount_count = 0;
    let mut differences = Vec::new();
    for row in db
        .prepare(
            "SELECT options.slug || ' / ' || option.name, option.name, COALESCE(link.alias, effect.name), link.value
               FROM socket_option_effects link JOIN socket_options option ON option.id = link.option_id
               JOIN socket_option_sets options ON options.id = option.set_id JOIN effects effect ON effect.id = link.effect_id
              WHERE link.value IS NOT NULL ORDER BY 1, link.sort_order",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .unwrap()
    {
        let (choice, option_name, line, value): (String, String, String, i64) = row.unwrap();
        for named_amount in amounts_named_beside(&line, &option_name) {
            compared_amount_count += 1;
            if named_amount != value {
                differences.push(format!("{choice}: names {line} {named_amount}, and gives {value}"));
            }
        }
    }
    assert!(compared_amount_count > 0);
    assert!(differences.is_empty(), "{} differences:\n{}", differences.len(), differences.join("\n"));
}

#[test]
fn the_level_15_cloak_of_flames_has_the_fire_shield_its_tier_1_picture_prints() {
    let owners_of_the_line: i64 = read_only_authored_database()
        .query_row(
            "SELECT COUNT(*) FROM item_effects link JOIN items item ON item.id = link.item_id
               JOIN effects effect ON effect.id = link.effect_id
              WHERE item.slug = 'cloak-of-flames-level-15' AND effect.name = 'Fire Shield (Hot)'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(owners_of_the_line, 1);
}

type ExpectedBonus = (&'static str, &'static str, i64);

fn granted_bonuses(db: &Connection, choice_slug: &str) -> Vec<(String, String, i64)> {
    db.prepare(
        "WITH choices AS (
             SELECT 'socket_option' AS owner_kind, option.id AS owner_id, options.slug
               FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id
             UNION ALL SELECT 'augment', id, slug FROM augments)
         SELECT stat.name, bonus_type.name, granted.amount
           FROM owner_bonuses granted JOIN choices USING (owner_kind, owner_id)
           JOIN effects stat ON stat.id = granted.stat_id JOIN bonus_types bonus_type ON bonus_type.id = granted.bonus_type_id
          WHERE choices.slug = ?1 ORDER BY stat.name",
    )
    .unwrap()
    .query_map([choice_slug], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn a_corrected_upgrade_grants_the_amounts_and_types_of_its_page() {
    let db = read_only_authored_database();
    let expected_bonuses: &[(&str, &[ExpectedBonus])] = &[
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
        (
            "upgrade-tier-2-crystal-cove-epic-ring-of-the-buccaneer-legacy-level-24",
            &[("Armor Class", "Deflection", 7), ("Dexterity", "Enhancement", 8), ("Saving Throws", "Luck", 2)],
        ),
        ("upgrade-tier-2-crystal-cove-epic-ratkiller-legacy-level-20", &[("Stun DC", "Enhancement", 10)]),
        (
            "upgrade-tier-2-crystal-cove-brawling-gloves-legacy-level-12",
            &[("Sneak Attack Damage", "Enhancement", 5), ("Sneak Attack Hit", "Enhancement", 3)],
        ),
        (
            "upgrade-tier-3-crystal-cove-epic-brawling-gloves-legacy-level-24",
            &[("Sneak Attack Damage", "Enhancement", 8), ("Sneak Attack Hit", "Enhancement", 5)],
        ),
    ];
    for (set_slug, expected) in expected_bonuses {
        let expected = expected
            .iter()
            .map(|(stat, bonus_type, amount)| (stat.to_string(), bonus_type.to_string(), *amount))
            .collect::<Vec<_>>();
        assert_eq!(granted_bonuses(&db, set_slug), expected, "{set_slug}");
    }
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

struct NameNotServed {
    reason: &'static str,
    awaited_issue: &'static str,
    choice: &'static str,
    name: &'static str,
}

const NAMES_NOT_SERVED: &[NameNotServed] = &[NameNotServed {
    reason: "it adds uses to an ability, and a choice cannot hold a clickie",
    awaited_issue: "WestonChan/ddo-data#166",
    choice: "crafting-upgradeable-item-black-abbot-vile-blasphemy / Power Drain is now 3 charges and adds Greater Dispelling Guard",
    name: "power drain",
}];

type Words = Vec<String>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum NamedEntity {
    Enchantment(i64),
    Stat(i64),
    StatGroup(i64),
    Set(i64),
}

#[derive(Default)]
struct ServedByOption {
    entities: BTreeSet<NamedEntity>,
    line_names: BTreeSet<Words>,
    amounts_by_line_name: BTreeSet<(Words, i64)>,
}

fn words_of(text: &str) -> Words {
    text.to_lowercase()
        .replace('\'', "")
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn printed_words(line_template: &str) -> Words {
    words_of(&line_template.replace("%b1", " ").replace("{1}", " ").replace("{2}", " "))
}

fn without_trailing_amount(name: &Words) -> Words {
    let amount_length = name.iter().rev().take_while(|word| word.parse::<i64>().is_ok()).count();
    name[..name.len() - amount_length].to_vec()
}

fn without_sockets(name: Words, socket_colors: &BTreeSet<String>) -> Words {
    let mut kept = Words::new();
    let mut position = 0;
    while position < name.len() {
        let is_socket = socket_colors.contains(&name[position])
            && name.get(position + 1).is_some_and(|word| word == "augment")
            && name.get(position + 2).is_some_and(|word| word == "slot" || word == "slots");
        if is_socket {
            position += 3;
        } else {
            kept.push(name[position].clone());
            position += 1;
        }
    }
    kept
}

fn rows<T>(db: &Connection, sql: &str, read: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>) -> Vec<T> {
    db.prepare(sql).unwrap().query_map([], read).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

fn entities_by_name(db: &Connection) -> BTreeMap<Words, BTreeSet<NamedEntity>> {
    let mut entities = BTreeMap::<Words, BTreeSet<NamedEntity>>::new();
    for (id, is_stat, is_group, name, printed_line) in rows(
        db,
        "SELECT id, is_stat, is_group, name, verbose_name_template FROM effects
         UNION ALL
         SELECT effect.id, effect.is_stat, effect.is_group, alias.name, alias.verbose_name_template
           FROM effect_aliases alias JOIN effects effect ON effect.id = alias.effect_id",
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, bool>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        },
    ) {
        let entity = match (is_stat, is_group) {
            (true, _) => NamedEntity::Stat(id),
            (_, true) => NamedEntity::StatGroup(id),
            _ => NamedEntity::Enchantment(id),
        };
        for words in [words_of(&name), printed_words(&printed_line.unwrap_or_default())] {
            if !words.is_empty() {
                entities.entry(words).or_default().insert(entity);
            }
        }
    }
    for (id, name) in rows(db, "SELECT id, name FROM set_bonuses", |row| Ok((row.get(0)?, row.get::<_, String>(1)?))) {
        for name in [words_of(&name), words_of(&format!("{name} Set bonus"))] {
            entities.entry(name).or_default().insert(NamedEntity::Set(id));
        }
    }
    entities
}

fn served_by_option(db: &Connection) -> BTreeMap<i64, ServedByOption> {
    let mut served = BTreeMap::<i64, ServedByOption>::new();
    for (option, set) in
        rows(db, "SELECT option_id, set_bonus_id FROM socket_option_set_bonuses", |row| Ok((row.get(0)?, row.get(1)?)))
    {
        served.entry(option).or_default().entities.insert(NamedEntity::Set(set));
    }
    for (option, stat) in
        rows(db, "SELECT owner_id, stat_id FROM owner_bonuses WHERE owner_kind = 'socket_option'", |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
    {
        served.entry(option).or_default().entities.insert(NamedEntity::Stat(stat));
    }
    for (option, effect, value, names) in rows(
        db,
        "SELECT link.option_id, effect.id, link.value,
                json_array(effect.name, link.alias, effect.verbose_name_template,
                           (SELECT verbose_name_template FROM effect_aliases
                             WHERE effect_id = effect.id AND name = link.alias))
           FROM socket_option_effects link JOIN effects effect ON effect.id = link.effect_id",
        |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, Option<i64>>(2)?, row.get::<_, String>(3)?))
        },
    ) {
        let option = served.entry(option).or_default();
        option.entities.extend([
            NamedEntity::Enchantment(effect),
            NamedEntity::Stat(effect),
            NamedEntity::StatGroup(effect),
        ]);
        for name in serde_json::from_str::<Vec<Option<String>>>(&names).unwrap().into_iter().flatten() {
            let words = printed_words(&name);
            for line_name in [without_trailing_amount(&words), words] {
                if let Some(value) = value {
                    option.amounts_by_line_name.insert((line_name.clone(), value));
                }
                option.line_names.insert(line_name);
            }
        }
    }
    let mut stats_by_group = BTreeMap::<i64, BTreeSet<NamedEntity>>::new();
    for (group, stat) in rows(
        db,
        "SELECT member.effect_id, member.target_effect_id FROM effect_bonuses member
           JOIN effects stat_group ON stat_group.id = member.effect_id WHERE stat_group.is_group",
        |row| Ok((row.get(0)?, row.get(1)?)),
    ) {
        stats_by_group.entry(group).or_default().insert(NamedEntity::Stat(stat));
    }
    for option in served.values_mut() {
        let granted_groups = stats_by_group
            .iter()
            .filter(|(_, stats)| stats.is_subset(&option.entities))
            .map(|(group, _)| NamedEntity::StatGroup(*group))
            .collect::<Vec<_>>();
        option.entities.extend(granted_groups);
    }
    served
}

fn names_an_option_prints_and_does_not_serve(
    name: &Words,
    entities_by_name: &BTreeMap<Words, BTreeSet<NamedEntity>>,
    served: &ServedByOption,
) -> Vec<Words> {
    let is_served = |printed: &[String]| {
        served.line_names.contains(printed)
            || entities_by_name.get(printed).is_some_and(|entities| !entities.is_disjoint(&served.entities))
    };
    let mut unserved_names = Vec::new();
    let mut position = 0;
    while position < name.len() {
        let known_ends =
            (position + 1..=name.len()).rev().filter(|end| entities_by_name.contains_key(&name[position..*end]));
        let known_ends = known_ends.collect::<Vec<_>>();
        let Some(longest_end) = known_ends.first().copied() else {
            position += 1;
            continue;
        };
        let shorter_name_with_its_amount = known_ends[1..].iter().any(|end| {
            let amount = name[*end..longest_end].join(" ").parse::<i64>();
            is_served(&name[position..*end])
                && amount
                    .is_ok_and(|amount| served.amounts_by_line_name.contains(&(name[position..*end].to_vec(), amount)))
        });
        if !is_served(&name[position..longest_end]) && !shorter_name_with_its_amount {
            unserved_names.push(name[position..longest_end].to_vec());
        }
        position = longest_end;
    }
    unserved_names
}

fn options_printing_a_name_they_do_not_serve(db: &Connection, exceptions: &[NameNotServed]) -> Vec<String> {
    let socket_colors = socket_colors(db);
    let entities_by_name = entities_by_name(db);
    let served_by_option = served_by_option(db);
    let mut unserved_names = BTreeSet::new();
    for (option, choice, name) in rows(
        db,
        "SELECT DISTINCT option.id, options.slug || ' / ' || option.name, option.name
           FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id
           JOIN slot_type_kinds slot_kind ON slot_kind.slot_id = options.slot_id
          WHERE slot_kind.crafting_system_id IS NOT NULL",
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)),
    ) {
        let Some(served) = served_by_option.get(&option) else { continue };
        let name = without_sockets(words_of(&name), &socket_colors);
        unserved_names.extend(
            names_an_option_prints_and_does_not_serve(&name, &entities_by_name, served)
                .into_iter()
                .map(|unserved_name| (choice.clone(), unserved_name.join(" "))),
        );
    }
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
fn an_option_serves_every_enchantment_stat_and_set_its_name_prints() {
    let violations = options_printing_a_name_they_do_not_serve(&read_only_authored_database(), NAMES_NOT_SERVED);
    assert!(violations.is_empty(), "{} options:\n{}", violations.len(), violations.join("\n"));
}

#[test]
fn an_option_that_prints_a_name_it_does_not_serve_is_reported() {
    const EPIC_CLOAK: &str = "upgrade-tier-3-vaults-of-the-artificers-epic-cloak-of-flames";
    const SPARE_HAND: &str = "upgrade-tier-2-vaults-of-the-artificers-spare-hand-level-11";
    const BREASTPLATE: &str = "upgrade-tier-2-vaults-of-the-artificers-mournlode-breastplate-level-8";
    let option_of = |slug: &str| {
        format!(
            "(SELECT option.id FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id
                   WHERE options.slug = '{slug}')"
        )
    };
    let drop_fire_lore = format!(
        "DELETE FROM socket_option_effects WHERE option_id = {}
            AND effect_id = (SELECT id FROM effects WHERE name = 'Fire Lore');",
        option_of(EPIC_CLOAK)
    );
    let split_riposte = format!(
        "UPDATE socket_option_effects SET effect_id = (SELECT id FROM effects WHERE name = 'Armor Class')
          WHERE option_id = {option} AND effect_id = (SELECT id FROM effects WHERE name = 'Riposte');
         INSERT INTO socket_option_effects (option_id, effect_id, bonus_type_id, value, sort_order)
         VALUES ({option}, (SELECT id FROM effects WHERE name = 'Saving Throws'),
                 (SELECT id FROM bonus_types WHERE name = 'Insight'), 3, 99);",
        option = option_of(SPARE_HAND)
    );
    let rename_guard =
        format!("UPDATE socket_options SET name = 'Undead Guard 5' WHERE id = {};", option_of(BREASTPLATE));
    for (injected_sql, expected) in [
        (
            drop_fire_lore,
            format!("{EPIC_CLOAK} / Combustion 122, Fire Lore 18%, Fire Absorption 30% and a Green augment slot: prints \"fire lore\", and serves no such line"),
        ),
        (
            split_riposte,
            format!("{SPARE_HAND} / Riposte +3, Disable Device +15 and Open Lock +15: prints \"riposte\", and serves no such line"),
        ),
        (rename_guard, format!("{BREASTPLATE} / Undead Guard 5: prints \"undead guard 5\", and serves no such line")),
    ] {
        let (_folder, db) = writable_authored_database();
        db.execute_batch(&injected_sql).unwrap();
        assert_eq!(options_printing_a_name_they_do_not_serve(&db, NAMES_NOT_SERVED), [expected]);
    }
}

#[test]
fn a_listed_name_that_needs_no_listing_is_reported() {
    let listed = [
        NameNotServed { ..NAMES_NOT_SERVED[0] },
        NameNotServed {
            reason: "no source prints it",
            awaited_issue: "WestonChan/ddo-data#166",
            choice: "crafting-attuned-by-heroism-tier-2-stormreaver-idol-of-fortune / Good Luck +3",
            name: "good luck",
        },
    ];
    assert_eq!(
        options_printing_a_name_they_do_not_serve(&read_only_authored_database(), &listed),
        ["crafting-attuned-by-heroism-tier-2-stormreaver-idol-of-fortune / Good Luck +3: is listed for \"good luck\" until WestonChan/ddo-data#166 because no source prints it, and needs no listing"]
    );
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
fn an_item_from_before_update_39_gives_the_lines_of_its_legacy_twin() {
    let db = read_only_authored_database();
    let sets_before_update_39 = db
        .prepare("SELECT slug FROM socket_option_sets WHERE slug LIKE '%-pre-u39' ORDER BY slug")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap();
    assert!(!sets_before_update_39.is_empty());
    for slug in sets_before_update_39 {
        let legacy_twin = slug.trim_end_matches("-pre-u39").replace("-level-", "-legacy-level-");
        let lines = choice_lines(&db, &slug);
        assert!(!lines.is_empty(), "{slug}");
        assert_eq!(lines, choice_lines(&db, &legacy_twin), "{slug}");
    }
}

type ExpectedLine = (&'static str, Option<&'static str>, Option<i64>);

fn assert_choice_lines(expected_lines: &[(&str, &[ExpectedLine])]) {
    let db = read_only_authored_database();
    for (slug, expected) in expected_lines {
        let expected = expected
            .iter()
            .map(|(name, bonus_type, value)| (name.to_string(), bonus_type.map(str::to_string), *value))
            .collect::<Vec<_>>();
        assert_eq!(choice_lines(&db, slug), expected, "{slug}");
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
        ("sovereign-rune-of-crippling", &[("Crippling (Dragontouched Armor)", None, None)]),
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
fn an_enhancement_bonus_line_says_what_weapons_shields_and_armor_gain() {
    let description: String = read_only_authored_database()
        .query_row("SELECT description_template FROM effects WHERE name = 'Enhancement Bonus'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        description,
        "Weapons and shields: +{1} %b1 bonus to attack and damage rolls. Armor and shields: +{1} %b1 bonus to Armor Class."
    );
}

#[test]
fn an_enhancement_bonus_line_adds_to_no_stat_total() {
    let db = read_only_authored_database();
    let (link_count, bonus_count): (i64, i64) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM augment_effects WHERE effect_id = effect.id)
                      + (SELECT COUNT(*) FROM socket_option_effects WHERE effect_id = effect.id),
                    (SELECT COUNT(*) FROM owner_bonuses WHERE via_effect_id = effect.id OR stat_id = effect.id)
               FROM effects effect WHERE effect.name = 'Enhancement Bonus'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(link_count > 0);
    assert_eq!(bonus_count, 0);
}

fn choices_counting_an_enhancement_bonus_as_armor_class(db: &Connection) -> Vec<String> {
    db.prepare(
        "WITH choices AS (
             SELECT 'augment' AS owner_kind, id, slug AS choice, name || char(10) || COALESCE(description, '') AS text
               FROM augments
             UNION ALL
             SELECT 'socket_option', option.id, options.slug, option.name || char(10) || COALESCE(option.description, '')
               FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id
         )
         SELECT choices.choice FROM owner_bonuses granted JOIN choices
             ON choices.owner_kind = granted.owner_kind AND choices.id = granted.owner_id
           JOIN effects stat ON stat.id = granted.stat_id JOIN bonus_types bonus_type ON bonus_type.id = granted.bonus_type_id
          WHERE stat.name = 'Armor Class' AND bonus_type.name = 'Enhancement' AND choices.text LIKE '%enhancement bonus%'
          ORDER BY choices.choice",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn no_choice_counts_its_enhancement_bonus_as_armor_class() {
    assert_eq!(
        choices_counting_an_enhancement_bonus_as_armor_class(&read_only_authored_database()),
        Vec::<String>::new()
    );
}

#[test]
fn an_armor_or_shield_choice_gives_its_enhancement_bonus() {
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
    ]);
}

#[test]
fn an_orb_augment_prints_one_line_that_grants_its_six_bonuses() {
    assert_choice_lines(&[("cannith-orb-enhancement", &[("Orb Bonus", Some("Orb"), Some(13))])]);
    let expected_bonuses = [
        "Acid Resistance",
        "Cold Resistance",
        "Electric Resistance",
        "Fire Resistance",
        "Saving Throws",
        "Sonic Resistance",
    ]
    .map(|stat| (stat.to_string(), "Orb".to_string(), 13));
    assert_eq!(granted_bonuses(&read_only_authored_database(), "cannith-orb-enhancement"), expected_bonuses);
}

#[test]
fn a_frozen_tunic_upgrade_gives_an_armor_bonus_to_armor_class() {
    let db = read_only_authored_database();
    let armor_bonuses = db
        .prepare(
            "SELECT options.slug, line.name, bonus_type.name, granted.amount FROM owner_bonuses granted
               JOIN socket_options option ON option.id = granted.owner_id
               JOIN socket_option_sets options ON options.id = option.set_id
               JOIN effects stat ON stat.id = granted.stat_id JOIN effects line ON line.id = granted.via_effect_id
               JOIN bonus_types bonus_type ON bonus_type.id = granted.bonus_type_id
              WHERE granted.owner_kind = 'socket_option' AND options.slug LIKE '%frozen-tunic%' AND stat.name = 'Armor Class'
              ORDER BY granted.amount",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<(String, String, String, i64)>>>()
        .unwrap();
    let expected = [
        ("frozen-tunic-level-8", 5),
        ("frozen-tunic-level-12", 6),
        ("frozen-tunic-level-16", 7),
        ("epic-frozen-tunic", 8),
    ];
    assert_eq!(
        armor_bonuses,
        expected.map(|(set, amount)| (
            format!("upgrade-tier-2-vaults-of-the-artificers-{set}"),
            "Armor Bonus".to_string(),
            "Armor".to_string(),
            amount
        ))
    );
}

fn enhancement_bonus_headings(text: &str) -> impl Iterator<Item = i64> + '_ {
    text.lines().filter_map(|line| {
        let (heading, _) = line.split_once(':')?;
        heading.trim().strip_prefix('+')?.strip_suffix(" Enhancement Bonus")?.parse().ok()
    })
}

fn choices_whose_printed_enhancement_bonus_is_no_readable_amount(db: &Connection) -> (usize, Vec<String>) {
    let mut printed_amounts = BTreeSet::<(String, i64)>::new();
    for row in db
        .prepare(
            "SELECT 'augment ' || augment.slug, COALESCE(augment.description, '') || char(10)
                    || COALESCE(augment.effect_description, ''), NULL FROM augments augment
             UNION ALL
             SELECT 'socket option ' || options.slug || ' / ' || option.name, COALESCE(option.description, ''),
                    (SELECT modifier.amounts ->> '$[0]' FROM modifiers modifier
                      WHERE modifier.source_kind = 'socket_option' AND modifier.source_id = option.id
                        AND modifier.effect_type = 'Weapon_Enchantment')
               FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
    {
        let (choice, text, raw_amount): (String, String, Option<i64>) = row.unwrap();
        printed_amounts
            .extend(enhancement_bonus_headings(&text).chain(raw_amount).map(|amount| (choice.clone(), amount)));
    }
    let served_amounts = db
        .prepare(
            "WITH links AS (
                 SELECT 'augment ' || augment.slug AS choice, link.effect_id, link.bonus_type_id, link.value
                   FROM augment_effects link JOIN augments augment ON augment.id = link.augment_id
                 UNION ALL
                 SELECT 'socket option ' || options.slug || ' / ' || option.name, link.effect_id, link.bonus_type_id,
                        link.value
                   FROM socket_option_effects link JOIN socket_options option ON option.id = link.option_id
                   JOIN socket_option_sets options ON options.id = option.set_id
             )
             SELECT link.choice, link.value FROM links link JOIN effects effect ON effect.id = link.effect_id
               JOIN bonus_types bonus_type ON bonus_type.id = link.bonus_type_id
              WHERE effect.name = 'Enhancement Bonus' AND bonus_type.name = 'Enhancement'
                AND link.value IS NOT NULL",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<BTreeSet<(String, i64)>>>()
        .unwrap();
    let unreadable_amounts = printed_amounts
        .difference(&served_amounts)
        .map(|(choice, amount)| format!("{choice}: prints +{amount} Enhancement Bonus, but serves no such amount"))
        .collect();
    (printed_amounts.len(), unreadable_amounts)
}

#[test]
fn every_choice_that_prints_an_enhancement_bonus_serves_its_amount() {
    let (printed_amount_count, unreadable_amounts) =
        choices_whose_printed_enhancement_bonus_is_no_readable_amount(&read_only_authored_database());
    assert!(printed_amount_count > 0);
    assert!(unreadable_amounts.is_empty(), "{} amounts:\n{}", unreadable_amounts.len(), unreadable_amounts.join("\n"));

    let (_folder, db) = writable_authored_database();
    db.execute_batch(
        "UPDATE socket_option_effects SET value = NULL
          WHERE effect_id = (SELECT id FROM effects WHERE name = 'Enhancement Bonus') AND option_id IN (
                SELECT option.id FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id
                 WHERE options.slug = 'upgrade-tier-2-crystal-cove-duelists-leathers-legacy-level-16');",
    )
    .unwrap();
    assert_eq!(
        choices_whose_printed_enhancement_bonus_is_no_readable_amount(&db).1,
        ["socket option upgrade-tier-2-crystal-cove-duelists-leathers-legacy-level-16 / +5 Enhancement Bonus: prints +5 Enhancement Bonus, but serves no such amount"]
    );
}

#[test]
fn unleashed_resistance_grants_the_four_bonuses_its_table_types() {
    let bonuses = read_only_authored_database()
        .prepare(
            "SELECT stat.name, bonus_type.name, granted.amount FROM owner_bonuses granted
               JOIN augments augment ON augment.id = granted.owner_id JOIN effects stat ON stat.id = granted.stat_id
               JOIN bonus_types bonus_type ON bonus_type.id = granted.bonus_type_id
              WHERE granted.owner_kind = 'augment' AND augment.slug = 'unleash-the-resistance' ORDER BY stat.name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<(String, String, i64)>>>()
        .unwrap();
    let expected = [
        ("Electric Absorption", "Profane", 5),
        ("Electric Resistance", "Competence", 20),
        ("Fire Absorption", "Profane", 5),
        ("Fire Resistance", "Competence", 20),
    ];
    assert_eq!(bonuses, expected.map(|(stat, bonus_type, amount)| (stat.to_string(), bonus_type.to_string(), amount)));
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

fn lines_differing_from_their_raw_amount(db: &Connection) -> Vec<String> {
    LINES_TYPED_FROM_A_RAW_AMOUNT
        .iter()
        .filter_map(|(slug, line, effect_type)| {
            let (_, _, value) = choice_lines(db, slug).into_iter().find(|(name, _, _)| name == line).unwrap();
            let raw_amount: i64 = db
                .query_row(
                    "SELECT modifier.amounts ->> '$[0]'
                       FROM modifiers modifier JOIN augments augment ON augment.id = modifier.source_id
                      WHERE modifier.source_kind = 'augment' AND augment.slug = ?1 AND modifier.effect_type = ?2
                        AND json_array_length(modifier.amounts) = 1",
                    [slug, effect_type],
                    |row| row.get(0),
                )
                .unwrap();
            (value != Some(raw_amount)).then(|| format!("{slug}: {line} is {value:?}, its raw amount {raw_amount}"))
        })
        .collect()
}

#[test]
fn a_typed_line_follows_the_raw_amount_an_import_can_change() {
    assert_eq!(lines_differing_from_their_raw_amount(&read_only_authored_database()), Vec::<String>::new());
    let (_folder, db) = writable_authored_database();
    db.execute(
        "UPDATE modifiers SET amounts = '[100]' WHERE source_kind = 'augment' AND amounts = '[90]'
            AND source_id = (SELECT id FROM augments WHERE slug = ?1)",
        [COMBUSTION],
    )
    .unwrap();
    assert_eq!(
        lines_differing_from_their_raw_amount(&db),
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
    let db = read_only_authored_database();
    let choices = db
        .prepare(
            "SELECT recipe.option, augment.slug
               FROM crafting_recipes recipe JOIN crafting_systems system ON system.id = recipe.system_id
               JOIN crafting_recipe_augments made ON made.recipe_id = recipe.id
               JOIN augments augment ON augment.id = made.augment_id
              WHERE system.slug = 'alchemical-crafting' AND recipe.tier = 'legendary'",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<(String, String)>>>()
        .unwrap();
    let mut differences = Vec::new();
    let mut compared_amount_count = 0;
    for (recipe_option, slug) in &choices {
        let typed_amounts = amounts_typed_with_a_plus(recipe_option);
        let lines = choice_lines(&db, slug);
        let mut line_amounts =
            lines.iter().filter_map(|(_, _, value)| *value).filter(|amount| *amount > 0).collect::<Vec<_>>();
        line_amounts.sort_unstable();
        compared_amount_count += typed_amounts.len();
        if line_amounts != typed_amounts {
            differences.push(format!("{slug}: {line_amounts:?}, but its recipe types {recipe_option:?}"));
        }
    }
    assert!(compared_amount_count > 0);
    assert!(differences.is_empty(), "{} differences:\n{}", differences.len(), differences.join("\n"));
}

fn texts_disowning_a_line_beside_them(db: &Connection) -> Vec<String> {
    let crafting_choices = crafting_choices(db);
    db.prepare(
        "SELECT 'augment ' || augment.slug, COALESCE(augment.description, '') || char(10)
                || COALESCE(augment.effect_description, '')
           FROM augments augment WHERE EXISTS (SELECT 1 FROM augment_effects WHERE augment_id = augment.id)
         UNION ALL
         SELECT 'socket option ' || options.slug || ' / ' || option.name, COALESCE(option.description, '')
           FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id
          WHERE EXISTS (SELECT 1 FROM socket_option_effects WHERE option_id = option.id)
          ORDER BY 1",
    )
    .unwrap()
    .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
    .unwrap()
    .map(Result::unwrap)
    .filter(|(choice, _)| crafting_choices.contains_key(choice))
    .filter_map(|(choice, text)| {
        let lowercase_text = text.to_lowercase();
        ["no effects", "???", "by ?", "guess"]
            .iter()
            .find(|placeholder| lowercase_text.contains(*placeholder))
            .map(|placeholder| format!("{choice}: says {placeholder:?} beside its lines"))
    })
    .collect()
}

#[test]
fn no_crafting_choice_disowns_its_lines_in_its_text() {
    let disowned_lines = texts_disowning_a_line_beside_them(&read_only_authored_database());
    assert!(disowned_lines.is_empty(), "{} texts:\n{}", disowned_lines.len(), disowned_lines.join("\n"));

    let (_folder, db) = writable_authored_database();
    db.execute(
        "UPDATE augments SET effect_description = 'Electric Strom: No effects' WHERE slug = 'air-ii--electric-storm'",
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE socket_options SET description = 'Repair Lore V: ???'
          WHERE name = 'Adds Reconstruction +84, Repair Lore V and Repair Systems'",
        [],
    )
    .unwrap();
    assert_eq!(
        texts_disowning_a_line_beside_them(&db),
        [
            "augment air-ii--electric-storm: says \"no effects\" beside its lines",
            "socket option crafting-suppressed-power-gloves-of-titans-grip / Adds Reconstruction +84, Repair Lore V and Repair Systems: says \"???\" beside its lines",
        ]
    );
}

fn texts_naming_another_choices_enchantment(db: &Connection) -> Vec<String> {
    let crafting_choices = crafting_choices(db);
    let mut names_by_choice = BTreeMap::<String, BTreeSet<String>>::new();
    let mut texts_by_choice = BTreeMap::<String, String>::new();
    for row in db
        .prepare(
            "SELECT 'augment ' || augment.slug, COALESCE(augment.description, '') || char(10)
                    || COALESCE(augment.effect_description, ''), effect.name, COALESCE(link.alias, effect.name)
               FROM augment_effects link JOIN augments augment ON augment.id = link.augment_id
               JOIN effects effect ON effect.id = link.effect_id WHERE NOT effect.is_stat AND NOT effect.is_group
             UNION ALL
             SELECT 'socket option ' || options.slug || ' / ' || option.name, COALESCE(option.description, ''),
                    effect.name, COALESCE(link.alias, effect.name)
               FROM socket_option_effects link JOIN socket_options option ON option.id = link.option_id
               JOIN socket_option_sets options ON options.id = option.set_id
               JOIN effects effect ON effect.id = link.effect_id WHERE NOT effect.is_stat AND NOT effect.is_group",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, [row.get(2)?, row.get(3)?])))
        .unwrap()
    {
        let (choice, text, names): (String, String, [String; 2]) = row.unwrap();
        if crafting_choices.contains_key(&choice) {
            names_by_choice.entry(choice.clone()).or_default().extend(names);
            texts_by_choice.insert(choice, text);
        }
    }
    let names_of_every_choice = names_by_choice.values().flatten().collect::<BTreeSet<_>>();
    texts_by_choice
        .iter()
        .flat_map(|(choice, text)| {
            text.lines()
                .flat_map(|line| [Some(line), line.split_once(':').map(|(heading, _)| heading)])
                .flatten()
                .map(move |named| (choice, named.trim().to_string()))
        })
        .filter(|(choice, named)| names_of_every_choice.contains(named) && !names_by_choice[*choice].contains(named))
        .map(|(choice, named)| format!("{choice}: a line of its text names {named:?}, which it does not give"))
        .collect()
}

#[test]
fn no_line_of_a_crafting_choices_text_names_an_enchantment_only_another_choice_gives() {
    let misnamed_lines = texts_naming_another_choices_enchantment(&read_only_authored_database());
    assert!(misnamed_lines.is_empty(), "{} lines:\n{}", misnamed_lines.len(), misnamed_lines.join("\n"));

    let (_folder, db) = writable_authored_database();
    db.execute(
        "UPDATE socket_options SET description = 'Flaming Blast 6: 6d6 fire damage'
          WHERE name = 'Adds Reconstruction +84, Repair Lore V and Repair Systems'",
        [],
    )
    .unwrap();
    assert_eq!(
        texts_naming_another_choices_enchantment(&db),
        ["socket option crafting-suppressed-power-gloves-of-titans-grip / Adds Reconstruction +84, Repair Lore V and Repair Systems: a line of its text names \"Flaming Blast 6\", which it does not give"]
    );
}

#[test]
fn an_item_with_the_planar_searing_socket_has_the_line_itself_and_no_choice_of_the_socket_gives_it() {
    let db = read_only_authored_database();
    let line_counts_by_item = db
        .prepare(
            "SELECT item.name, (SELECT COUNT(*) FROM item_effects link JOIN effects effect ON effect.id = link.effect_id
                                 WHERE link.item_id = item.id AND effect.name = 'Planar Searing')
               FROM items item WHERE item.id IN (
                 SELECT socket.item_id FROM item_augment_slots socket
                   JOIN augment_slot_types slot ON slot.id = socket.slot_id WHERE slot.label = 'crafting: planar searing')
              ORDER BY item.name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<(String, i64)>>>()
        .unwrap();
    assert!(!line_counts_by_item.is_empty());
    let items_without_exactly_one_line =
        line_counts_by_item.into_iter().filter(|(_, line_count)| *line_count != 1).collect::<Vec<_>>();
    assert_eq!(items_without_exactly_one_line, []);

    let choices_giving_the_line = db
        .prepare(
            "SELECT augment.name FROM augment_slots fits JOIN augment_slot_types slot ON slot.id = fits.slot_id
               JOIN augments augment ON augment.id = fits.augment_id
               JOIN augment_effects link ON link.augment_id = augment.id JOIN effects effect ON effect.id = link.effect_id
              WHERE slot.label = 'crafting: planar searing' AND effect.name = 'Planar Searing'",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap();
    assert_eq!(choices_giving_the_line, Vec::<String>::new());
}

#[test]
fn an_augment_widens_the_unconsciousness_range_by_a_positive_amount() {
    let db = read_only_authored_database();
    let amounts = db
        .prepare(
            "SELECT augment.slug, link.value FROM augment_effects link
               JOIN augments augment ON augment.id = link.augment_id JOIN effects effect ON effect.id = link.effect_id
              WHERE effect.name = 'Unconsciousness Range' ORDER BY augment.slug",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<(String, i64)>>>()
        .unwrap();
    assert!(!amounts.is_empty());
    let negative_amounts = amounts.into_iter().filter(|(_, amount)| *amount <= 0).collect::<Vec<_>>();
    assert_eq!(negative_amounts, []);
}

#[test]
fn a_systems_own_strength_prints_the_name_the_game_gives_it() {
    let db = read_only_authored_database();
    for qualifier in
        ["Legendary Green Steel", "Dinosaur Bone", "Dragontouched Armor", "Sealed in Fire", "Zhentarim Attuned"]
    {
        let effects = db
            .prepare("SELECT name, verbose_name_template FROM effects WHERE name LIKE '% (' || ?1 || ')' ORDER BY name")
            .unwrap()
            .query_map([qualifier], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<(String, String)>>>()
            .unwrap();
        assert!(!effects.is_empty(), "{qualifier}");
        for (name, printed_line) in effects {
            assert_eq!(name, format!("{printed_line} ({qualifier})"));
        }
    }
}

#[test]
fn every_thunder_forged_option_gets_its_tiers_shared_lines_from_the_recipe_group() {
    let db = read_only_authored_database();
    let lines = db
        .prepare(
            "SELECT recipe_group.name || ' / ' || slot.name || ' / ' || effect.name || COALESCE(' ' || link.value, '')
               FROM crafting_recipe_group_effects link
               JOIN crafting_recipe_groups recipe_group ON recipe_group.id = link.recipe_group_id
               JOIN crafting_systems system ON system.id = recipe_group.system_id
               JOIN effects effect ON effect.id = link.effect_id
               JOIN equipment_slots slot ON slot.id = link.equipment_slot_id
              WHERE system.slug = 'thunder-forged' ORDER BY recipe_group.sort_order, link.sort_order",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap();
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
    let owners_of_an_orb_bonus = db
        .prepare(
            "SELECT 'augment ' || augment.slug || ' ' || link.value
               FROM augment_effects link JOIN augments augment ON augment.id = link.augment_id
               JOIN effects effect ON effect.id = link.effect_id
              WHERE effect.name = 'Orb Bonus' AND augment.family = 'Thunderforged'
             UNION ALL
             SELECT 'item ' || item.slug || ' ' || link.value
               FROM item_effects link JOIN items item ON item.id = link.item_id
               JOIN effects effect ON effect.id = link.effect_id
              WHERE effect.name = 'Orb Bonus' AND item.name LIKE 'Thunder-Forged %'",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<String>>>()
        .unwrap();
    assert_eq!(owners_of_an_orb_bonus, ["item thunder-forged-orb 9"]);
}
