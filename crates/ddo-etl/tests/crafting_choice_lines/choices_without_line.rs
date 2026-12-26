use crate::choices::{authored_choices, choice, choices, socket_colors, writable_authored_database, Choice};
use crate::fixture::authored_database::read_only_authored_database;
use rusqlite::Connection;
use std::collections::BTreeSet;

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

fn choice_line_violations(db: &Connection, choices_without_line: &[ChoicesWithoutLine]) -> Vec<String> {
    let socket_colors = socket_colors(db);
    let mut crafting_choices = choices(db);
    crafting_choices.retain(Choice::is_made_by_crafting);
    let mut violations = Vec::new();
    let mut listed_labels = BTreeSet::new();
    for ChoicesWithoutLine { reason, missing_line, choices } in choices_without_line {
        let awaited = match missing_line {
            MissingLine::IsFinal => "for good".to_string(),
            MissingLine::AwaitsVerificationRequest => "until its verification request is answered".to_string(),
            MissingLine::AwaitsIssue(issue) => format!("until {issue}"),
        };
        for label in *choices {
            if !listed_labels.insert(*label) {
                violations.push(format!("{label}: is listed twice, once because {reason}"));
            }
            let listed_choice = crafting_choices.iter().find(|choice| choice.label == *label);
            match listed_choice {
                Some(choice) if choice.is_settled(&socket_colors) => violations.push(format!(
                    "{label}: gives a line, a set or a socket, but is listed without one {awaited}: {reason}"
                )),
                Some(_) => {}
                None => violations
                    .push(format!("{label}: is no choice of a crafting system, but is listed {awaited}: {reason}")),
            }
            if matches!(missing_line, MissingLine::AwaitsVerificationRequest)
                && !listed_choice.is_some_and(|choice| choice.has_verification_request)
            {
                violations.push(format!("{label}: is listed {awaited}, and has none"));
            }
        }
    }
    violations.extend(
        crafting_choices
            .iter()
            .filter(|choice| !choice.is_settled(&socket_colors) && !listed_labels.contains(choice.label.as_str()))
            .map(|choice| unlisted(&choice.label)),
    );
    violations
}

fn unlisted(label: &str) -> String {
    format!("{label}: gives no line, set or socket, and no reason is listed")
}

fn delete_lines(db: &Connection, choice: &Choice) {
    let owner_kind = &choice.owner_kind;
    let owner_column = if owner_kind == "augment" { "augment_id" } else { "option_id" };
    db.execute(&format!("DELETE FROM {owner_kind}_effects WHERE {owner_column} = ?1"), [choice.id]).unwrap();
}

#[test]
fn every_crafting_choice_gives_a_line_a_set_or_a_socket_or_has_a_listed_reason() {
    let violations = choice_line_violations(&read_only_authored_database(), CHOICES_WITHOUT_LINE);
    assert!(violations.is_empty(), "{} violations:\n{}", violations.len(), violations.join("\n"));
}

#[test]
fn a_choice_stripped_of_its_lines_is_reported() {
    let choices = authored_choices();
    assert!(choice(&choices, "fire-i--combustion").grants_socket);
    let (_folder, mut db) = writable_authored_database();
    for slug in [
        "dolorous-seeker-legendary",
        "fire-i--combustion",
        "sapphire-of-good-luck-3",
        "crafting-alchemical-crafting-tier-1-tovens-hammer",
    ] {
        let choice = choice(&choices, slug);
        let expected = unlisted(&choice.label);
        assert!(!choice_line_violations(&db, &[]).contains(&expected), "{slug}");
        let transaction = db.transaction().unwrap();
        delete_lines(&transaction, choice);
        assert!(choice_line_violations(&transaction, &[]).contains(&expected), "{slug}");
    }
}

#[test]
fn a_set_or_a_listed_reason_settles_a_choice_without_lines() {
    let choices = authored_choices();
    let seeker = choice(&choices, "dolorous-seeker-legendary");
    let (_folder, db) = writable_authored_database();
    let mentions_seeker =
        |violations: Vec<String>| violations.iter().any(|violation| violation.contains(&seeker.label));
    delete_lines(&db, seeker);
    assert!(mentions_seeker(choice_line_violations(&db, &[])));
    let listed = [ChoicesWithoutLine {
        reason: "it adds a socket and no enchantment",
        missing_line: MissingLine::IsFinal,
        choices: &["augment dolorous-seeker-legendary"],
    }];
    assert!(!mentions_seeker(choice_line_violations(&db, &listed)));

    db.execute("INSERT INTO set_bonus_augments (set_id, augment_id) SELECT MIN(id), ?1 FROM set_bonuses", [seeker.id])
        .unwrap();
    assert!(!mentions_seeker(choice_line_violations(&db, &[])));
}

#[test]
fn a_socket_settles_a_choice_only_when_its_name_says_nothing_else() {
    const SLUG: &str = "upgrade-tier-3-crystal-cove-epic-cavalry-plate-legacy-level-24";
    let (_folder, db) = writable_authored_database();
    let is_reported = |db: &Connection, option_name: &str| {
        choice_line_violations(db, &[]).contains(&unlisted(&format!("socket option {SLUG} / {option_name}")))
    };
    let choices = authored_choices();
    let option = choice(&choices, SLUG);
    assert_eq!(option.name, "Adds a Blue augment slot");
    assert!(option.is_made_by_crafting());
    assert!(!is_reported(&db, &option.name));
    assert!(!choice_line_violations(&db, &[]).contains(&unlisted("augment purple-augment-slot")));

    let rename = "UPDATE socket_options SET name = ?2 WHERE id = ?1";
    db.execute(rename, (option.id, "Adds DR 5/Chaotic and a Blue augment slot")).unwrap();
    assert!(is_reported(&db, "Adds DR 5/Chaotic and a Blue augment slot"));

    db.execute(rename, (option.id, &option.name)).unwrap();
    db.execute("DELETE FROM socket_option_grants WHERE option_id = ?1", [option.id]).unwrap();
    assert!(is_reported(&db, &option.name));
}

#[test]
fn a_request_on_a_set_of_one_option_is_that_options_request() {
    const OPTION: &str = "socket option upgrade-tier-2-crystal-cove-ornamented-dagger-legacy-level-12 / Potency +36";
    let listed = [ChoicesWithoutLine {
        reason: "no source prints its line",
        missing_line: MissingLine::AwaitsVerificationRequest,
        choices: &[OPTION],
    }];
    let choices = authored_choices();
    let option = choices.iter().find(|choice| choice.label == OPTION).unwrap();
    let (_folder, db) = writable_authored_database();
    delete_lines(&db, option);
    let mentions_option =
        |violations: Vec<String>| violations.into_iter().filter(|text| text.contains(OPTION)).collect::<Vec<_>>();
    assert_eq!(
        mentions_option(choice_line_violations(&db, &listed)),
        [format!("{OPTION}: is listed until its verification request is answered, and has none")]
    );
    db.execute(
        "INSERT INTO verification_requests (owner_kind, owner_id, question, assumed_value, raised)
         SELECT 'socket_option_sets', id, 'Which line does it print?', '\"No line is served.\"', '2026-12-25'
           FROM socket_option_sets WHERE slug = ?1",
        [&option.slug],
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
    delete_lines(&db, choice(&authored_choices(), "miserable-undead-bane-legendary"));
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
