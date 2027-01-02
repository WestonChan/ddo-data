use fixture::input_file;

mod fixture;

const CHAIN: &str = "packs/free-to-play/chains/the-lost-seekers.toml";
const SAGA_ITEM: &str = "packs/shared/gear/alabaster-of-the-twelve.toml";
const CHAIN_ITEM: &str = "packs/free-to-play/gear/acrobats-ring.toml";
const CRAFTING: &str = "packs/shared/crafting/heroic-green-steel/crafting.toml";
const VENDOR_ITEM: &str = "packs/free-to-play/vendors/morten-edgewright/gear/ethereal-great-crossbow.toml";

#[test]
fn file_problems_follow_directory_order() {
    let error = fixture::data_build_error(|root| {
        for path in [SAGA_ITEM, CHAIN_ITEM, CHAIN] {
            fixture::append_to_file(input_file(root, path), "\nunknown_field = true\n");
        }
    });
    let positions = [CHAIN, CHAIN_ITEM, SAGA_ITEM].map(|path| error.find(path).unwrap_or_else(|| panic!("{error}")));
    assert!(positions.is_sorted(), "{error}");
}

fn crafting_row_error(rows: &str) -> String {
    fixture::data_build_error(|root| {
        let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{original}\n{rows}")).unwrap();
    })
}

#[test]
fn recipe_upgrades_reject_missing_ambiguous_and_duplicate_socket_choices() {
    for (item, option, repeated_socket, duplicate, expected) in [
        ("Missing item", Some("+8 Constitution"), false, false, "unknown item \"Missing item\", expected"),
        ("Acrobat's Ring", Some("+8 Constitution"), false, false, "has no such socket"),
        (
            "Celestial Emerald Ring",
            Some("Unknown"),
            false,
            false,
            "has no option \"Unknown\"; offers: \"+8 Constitution\"",
        ),
        ("Celestial Emerald Ring", None, false, false, "requires an option"),
        ("Celestial Emerald Ring", Some("+8 Constitution"), true, false, "has option \"+8 Constitution\" 2 times"),
        ("Celestial Emerald Ring", Some("+8 Constitution"), false, true, ": repeats [[upgrade]] 1"),
    ] {
        let error = fixture::data_build_error(|root| {
            let path = input_file(root, "packs/shared/crafting/nearly-finished/crafting.toml");
            let option = option.map(|name| format!("option={name:?}\n")).unwrap_or_default();
            let link = format!("\n[[recipe.upgrade]]\nitem={item:?}\n{option}");
            fixture::append_to_file(
                path,
                format!(
                    "\n[[recipe]]\noption='Placement test'\ntier='any'\nrecipe_group='Nearly Finished'\n{}",
                    link.repeat(if duplicate { 2 } else { 1 })
                ),
            );
            if repeated_socket {
                fixture::append_to_file(
                    input_file(root, "packs/unsourced/gear/celestial-emerald-ring.toml"),
                    "\n[[socket]]\nslot='crafting: nearly finished'\nset='Celestial Emerald Ring'\n",
                );
            }
        });
        assert!(error.contains("crafting.toml") && error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn every_wrong_upgrade_and_reason_row_is_reported_at_once() {
    const SYSTEM: &str = "packs/shared/crafting/nearly-finished/crafting.toml";
    const RING: &str = "packs/unsourced/gear/celestial-emerald-ring.toml";
    const GREATAXE: &str = "packs/masterminds-of-sharn/quests/project-nemesis/gear/bazmorath-the-curator-of-decay.toml";
    let error = fixture::data_build_error(|root| {
        fixture::append_to_file(
            input_file(root, SYSTEM),
            "\n[[recipe]]\noption='Misspelled items'\ntier='any'\nrecipe_group='Nearly Finished'\n
             [[recipe.upgrade]]\nitem=\"Fabricator's Gauntlet\"\noption=\"Fabricator's Ingenuity\"\n
             [[recipe.upgrade]]\nitem='Celestial Emerald Rin'\noption='+8 Constitution'\n
             [[recipe.item]]\nname='Celestial Emerald Rin'\n
             [[recipe]]\noption='Misplaced choices'\ntier='any'\nrecipe_group='Nearly Finished'\n
             [[recipe.upgrade]]\nitem='Celestial Emerald Ring'\noption='Unknown'\n
             [[recipe.upgrade]]\nitem='Celestial Emerald Ring'\n
             [[recipe.upgrade]]\nitem=\"Acrobat's Ring\"\noption='+8 Constitution'\n",
        );
        for (path, set) in [(RING, "Celestial Emerald Ring"), (GREATAXE, "Baz'Morath, the Curator of Decay")] {
            let item = input_file(root, path);
            let original = std::fs::read_to_string(&item).unwrap();
            let socket = format!("slot = \"crafting: nearly finished\"\nset = \"{set}\"\n");
            assert_eq!(original.matches(&socket).count(), 1);
            let reason = "[[socket.option_without_recipe]]\noption='Lost choice'\nno_recipe_reason='Not known'\n";
            std::fs::write(item, original.replace(&socket, &format!("{socket}{reason}"))).unwrap();
        }
    });
    let ring = "\"Celestial Emerald Ring\" socket \"crafting: nearly finished\"";
    let ring_offers = "offers: \"+8 Constitution\", \"+8 Strength\", \"+8 Wisdom\"";
    for (path, location, problem) in [
        (SYSTEM, "[[recipe]] 3: [[upgrade]] 1", "unknown item \"Fabricator's Gauntlet\", expected".to_string()),
        (SYSTEM, "[[recipe]] 3: [[upgrade]] 1", "nearest: Fabricator's Gauntlets (".into()),
        (SYSTEM, "[[recipe]] 3: [[upgrade]] 2", "unknown item \"Celestial Emerald Rin\", expected".into()),
        (SYSTEM, "[[recipe]] 3: [[upgrade]] 2", "nearest: Celestial Emerald Ring (".into()),
        (SYSTEM, "[[recipe]] 4: [[upgrade]] 1", format!("item {ring} has no option \"Unknown\"; {ring_offers}")),
        (SYSTEM, "[[recipe]] 4: [[upgrade]] 2", format!("item {ring} requires an option; {ring_offers}")),
        (
            SYSTEM,
            "[[recipe]] 4: [[upgrade]] 3",
            "item \"Acrobat's Ring\" has no such socket \"crafting: nearly finished\"".into(),
        ),
        (
            RING,
            "[[socket]] 1: [[option_without_recipe]] 1",
            format!("item {ring} has no option \"Lost choice\"; {ring_offers}"),
        ),
        (
            GREATAXE,
            "[[socket]] 1: [[option_without_recipe]] 1",
            "has no option \"Lost choice\"; offers: \"Purple Augment Slot\"".into(),
        ),
    ] {
        let row = format!("{path}: {location}: ");
        let line = error.lines().find(|line| line.starts_with(&row)).unwrap_or_else(|| panic!("no {row}\n{error}"));
        assert!(line.contains(&problem), "{line}\nlacks {problem}");
        assert_eq!(line.matches(path).count(), 1, "{line}");
    }
    let unknown_item = |row: &str| {
        let row = format!("{SYSTEM}: [[recipe]] 3: {row}: ");
        error.lines().find_map(|line| line.strip_prefix(&row)).unwrap_or_else(|| panic!("no {row}\n{error}"))
    };
    assert_eq!(unknown_item("[[upgrade]] 2"), unknown_item("[[item]] 1"), "one report for one kind of mistake");
    assert_eq!(error.lines().filter(|line| line.contains(".toml: [[")).count(), 8, "{error}");
}

const NEARLY_FINISHED: &str = "packs/shared/crafting/nearly-finished/crafting.toml";
const RING: &str = "packs/unsourced/gear/celestial-emerald-ring.toml";
const RING_SET: &str = "packs/shared/sockets/crafting-nearly-finished/celestial-emerald-ring.toml";
const RING_SOCKET: &str = "slot = \"crafting: nearly finished\"\nset = \"Celestial Emerald Ring\"\n";
const MISSPELLED_LINK: &str = "\n[[recipe]]\noption='Unrelated mistake'\ntier='any'\nrecipe_group='Nearly Finished'\n[[recipe.upgrade]]\nitem=\"Fabricator's Gauntlets\"\noption='Unknown'\n";
const MISSPELLED_LINK_ERROR: &str = "packs/shared/crafting/nearly-finished/crafting.toml: [[recipe]] 3: [[upgrade]] 1: recipe \"Unrelated mistake\": item \"Fabricator's Gauntlets\" socket \"crafting: nearly finished\" has no option \"Unknown\"; offers: \"Fabricator's Ingenuity\"";

fn replace_in_file(root: &std::path::Path, path: &str, original: &str, replacement: &str) {
    let path = input_file(root, path);
    let contents = std::fs::read_to_string(&path).unwrap();
    assert_eq!(contents.matches(original).count(), 1, "{original}");
    std::fs::write(path, contents.replace(original, replacement)).unwrap();
}

fn write_ring_set_variant(root: &std::path::Path, variant: &str) {
    let contents = std::fs::read_to_string(input_file(root, RING_SET)).unwrap();
    std::fs::write(
        root.join(RING_SET.replace(".toml", &format!("-{variant}.toml"))),
        format!("variant = {variant:?}\n{contents}"),
    )
    .unwrap();
}

fn listed_errors(error: &str) -> Vec<&str> {
    error.lines().filter(|line| *line != "data validation failed:").collect()
}

#[test]
fn a_reason_must_sit_under_its_own_socket_when_the_set_variant_is_left_out() {
    let elsewhere = "option \"Fabricator's Ingenuity\" belongs to a different socket, [[socket]] 3";
    let offers = "offers: \"+8 Constitution\", \"+8 Strength\", \"+8 Wisdom\", \"Fabricator's Ingenuity\"";
    let unknown = |option: &str| {
        format!(
            "item \"Celestial Emerald Ring\" socket \"crafting: nearly finished\" has no option {option:?}; {offers}"
        )
    };
    for (options, problems) in [
        (vec!["Fabricator's Ingenuity"], vec![elsewhere.to_string()]),
        (vec!["Lost choice", "Other lost choice"], vec![unknown("Lost choice"), unknown("Other lost choice")]),
    ] {
        let error = fixture::data_build_error(|root| {
            write_ring_set_variant(root, "2");
            std::fs::remove_file(input_file(root, RING_SET)).unwrap();
            let reasons = options.iter().map(|option| {
                format!("\n[[socket.option_without_recipe]]\noption = {option:?}\nno_recipe_reason = 'Not known'\n")
            });
            replace_in_file(root, RING, RING_SOCKET, &format!("{RING_SOCKET}{}", reasons.collect::<String>()));
            fixture::append_to_file(
                input_file(root, RING),
                "\n[[socket]]\nslot = 'crafting: nearly finished'\nset = \"Fabricator's Gauntlets\"\n",
            );
        });
        let expected = problems.iter().enumerate().map(|(position, problem)| {
            format!("{RING}: [[socket]] 1: [[option_without_recipe]] {}: {problem}", position + 1)
        });
        assert_eq!(listed_errors(&error), expected.collect::<Vec<_>>());
    }
}

#[test]
fn a_socket_without_a_set_variant_names_the_plain_set_or_the_only_one() {
    let plain_set_beside_a_variant = fixture::data_build_error(|root| write_ring_set_variant(root, "2"));
    assert_eq!(plain_set_beside_a_variant, "");
    let only_variant = fixture::data_build_error(|root| {
        write_ring_set_variant(root, "2");
        std::fs::remove_file(input_file(root, RING_SET)).unwrap();
    });
    assert_eq!(only_variant, "");
    let two_variants = fixture::data_build_error(|root| {
        write_ring_set_variant(root, "2");
        write_ring_set_variant(root, "3");
        std::fs::remove_file(input_file(root, RING_SET)).unwrap();
        fixture::append_to_file(input_file(root, NEARLY_FINISHED), MISSPELLED_LINK);
    });
    assert_eq!(
        listed_errors(&two_variants),
        [
            &format!("{RING}: [[socket]] 1: socket option set \"Celestial Emerald Ring\" on \"crafting: nearly finished\" matched 2 rows: [Some(\"2\"), Some(\"3\")]; specify set_variant when ambiguous"),
            MISSPELLED_LINK_ERROR
        ]
    );
}

#[test]
fn a_socket_whose_set_does_not_fit_is_reported_without_judging_its_rows() {
    for (socket, problem) in [
        (
            "slot = \"crafting: nearly finished\"\nset = \"Celestial Emerald Ring\"\nset_variant = \"9\"\n",
            "socket option set \"Celestial Emerald Ring\" on \"crafting: nearly finished\" with set_variant \"9\" matched 0 rows",
        ),
        (
            "slot = \"crafting: nearly finished\"\nset = \"Test Cannith Crafted Ring\"\n",
            "socket option set \"Test Cannith Crafted Ring\" on \"crafting: nearly finished\" matched 0 rows",
        ),
        (
            "slot = \"crafting: nearly finished\"\nset_variant = \"9\"\n",
            "socket set_variant requires set",
        ),
    ] {
        let error = fixture::data_build_error(|root| {
            replace_in_file(root, RING, RING_SOCKET, socket);
            fixture::append_to_file(input_file(root, NEARLY_FINISHED), MISSPELLED_LINK);
        });
        assert_eq!(listed_errors(&error), [&format!("{RING}: [[socket]] 1: {problem}"), MISSPELLED_LINK_ERROR]);
    }
}

#[test]
fn an_unknown_set_reads_like_any_other_unknown_reference() {
    let error = fixture::data_build_error(|root| {
        replace_in_file(root, RING, "set = \"Celestial Emerald Ring\"", "set = \"celestial emerald ring\"");
        fixture::append_to_file(input_file(root, NEARLY_FINISHED), MISSPELLED_LINK);
    });
    let errors = listed_errors(&error);
    assert_eq!(errors.len(), 2, "{error}");
    let unknown_set = format!("{RING}: [[socket]] 1: unknown socket option set \"celestial emerald ring\", expected {RING_SET}; nearest: Celestial Emerald Ring ({RING_SET}), ");
    assert!(errors[0].starts_with(&unknown_set), "{error}");
    assert_eq!(errors[1], MISSPELLED_LINK_ERROR);
}

#[test]
fn an_unknown_set_on_a_socket_without_a_slot_still_lists_every_error() {
    let error = fixture::data_build_error(|root| {
        replace_in_file(root, RING, RING_SOCKET, "set = \"celestial emerald ring\"\n");
        fixture::append_to_file(input_file(root, NEARLY_FINISHED), MISSPELLED_LINK);
    });
    for expected in [
        "Item has invalid fields: socket[0].slot",
        "unknown socket option set \"celestial emerald ring\", expected packs/shared/sockets/<label>/celestial-emerald-ring.toml; nearest: Celestial Emerald Ring",
        MISSPELLED_LINK_ERROR,
    ] {
        assert!(error.contains(expected), "{expected}\n{error}");
    }
}

#[test]
fn a_repeated_file_is_reported_without_judging_the_rows_it_spoils() {
    for (original, copy, slug) in [
        (RING, "packs/general/gear/celestial-emerald-ring.toml", "items slug \"celestial-emerald-ring\""),
        (
            RING_SET,
            "packs/general/sockets/crafting-nearly-finished/celestial-emerald-ring.toml",
            "socket_option_sets slug \"crafting-nearly-finished-celestial-emerald-ring\"",
        ),
    ] {
        let error = fixture::data_build_error(|root| {
            let contents = std::fs::read_to_string(input_file(root, original)).unwrap();
            let copy = root.join(copy);
            std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
            std::fs::write(copy, contents.replace("name = \"+8 ", "name = \"+9 ")).unwrap();
            fixture::append_to_file(input_file(root, NEARLY_FINISHED), MISSPELLED_LINK);
        });
        assert_eq!(
            listed_errors(&error),
            [&format!("{original}: duplicate {slug} (also in {copy})"), MISSPELLED_LINK_ERROR]
        );
    }
}

#[test]
fn rows_waiting_on_another_mistake_are_silent_only_beside_its_report() {
    type Edit = fn(&std::path::Path);
    let cases: [(Edit, &str); 4] = [
        (
            |root| replace_in_file(root, NEARLY_FINISHED, "option = \"Choose Constitution\"\ntier = \"legendary\"\nrecipe_group = \"Nearly Finished\"", "option = \"Choose Constitution\"\ntier = \"legendary\"\nrecipe_group = \"Nearly Finishd\""),
            "packs/shared/crafting/nearly-finished/crafting.toml: [[recipe]] 2: recipe group \"Nearly Finishd\" matched 0 rows; nearest: Nearly Finished, ",
        ),
        (
            |root| replace_in_file(root, RING_SET, "min_level = 15\n\n[[option.effect]]\nbonus_type = \"Enhancement\"\neffect = \"Constitution\"", "minimum = 15\n\n[[option.effect]]\nbonus_type = \"Enhancement\"\neffect = \"Constitution\""),
            "<data>/packs/shared/sockets/crafting-nearly-finished/celestial-emerald-ring.toml: ",
        ),
        (
            |root| replace_in_file(root, RING, "minimum_level = 15", "minimum_levl = 15"),
            "<data>/packs/unsourced/gear/celestial-emerald-ring.toml: ",
        ),
        (
            |root| replace_in_file(root, RING_SET, "label = \"crafting: nearly finished\"", "label = \"crafting: nearly finishd\""),
            "packs/shared/sockets/crafting-nearly-finished/celestial-emerald-ring.toml: ",
        ),
    ];
    for (break_one_thing, reported) in cases {
        let error = fixture::data_build_error(|root| {
            break_one_thing(root);
            fixture::append_to_file(input_file(root, NEARLY_FINISHED), MISSPELLED_LINK);
        });
        assert!(error.contains(reported), "{reported}\n{error}");
        assert!(error.contains(MISSPELLED_LINK_ERROR), "{error}");
        assert!(!error.contains("socket \"crafting: nearly finished\" has no option \"+8"), "{error}");
        assert!(!error.contains("\"Celestial Emerald Ring\" has no such socket"), "{error}");
        assert!(!error.contains("matched 0 rows\n"), "{error}");
    }
}

#[test]
fn a_repeated_recipe_group_is_reported_once_without_judging_its_recipes() {
    let error = fixture::data_build_error(|root| {
        replace_in_file(
            root,
            NEARLY_FINISHED,
            "[[recipe_group]]\nname = \"Almost There\"\n",
            "[[recipe_group]]\nname = \"Nearly Finished\"\n",
        );
    });
    assert_eq!(
        listed_errors(&error),
        [format!("{NEARLY_FINISHED}: [[recipe_group]] 2: recipe group \"Nearly Finished\" repeats [[recipe_group]] 1")]
    );
}

#[test]
fn recipe_upgrades_accept_a_socket_without_a_set_and_disambiguate_by_option() {
    for option in [None, Some("+8 Constitution")] {
        let error = fixture::data_build_error(|root| {
            fixture::append_to_file(
                input_file(root, "packs/unsourced/gear/celestial-emerald-ring.toml"),
                "\n[[socket]]\nslot='crafting: nearly finished'\n",
            );
            let option = option.map(|name| format!("option={name:?}\n")).unwrap_or_default();
            fixture::append_to_file(
                input_file(root, "packs/shared/crafting/nearly-finished/crafting.toml"),
                format!("\n[[recipe]]\noption='Placement test'\ntier='any'\nrecipe_group='Nearly Finished'\n[[recipe.upgrade]]\nitem='Celestial Emerald Ring'\n{option}"),
            );
        });
        assert!(error.is_empty(), "{error}");
    }
}

#[test]
fn an_upgrade_without_an_option_is_rejected_when_two_sockets_have_none() {
    let error = fixture::data_build_error(|root| {
        fixture::append_to_file(
            input_file(root, "packs/free-to-play/gear/acrobats-ring.toml"),
            "\n[[socket]]\nslot='crafting: nearly finished'\n\n[[socket]]\nslot='crafting: nearly finished'\n",
        );
        fixture::append_to_file(
            input_file(root, "packs/shared/crafting/nearly-finished/crafting.toml"),
            "\n[[recipe]]\noption='Placement test'\ntier='any'\nrecipe_group='Nearly Finished'\n[[recipe.upgrade]]\nitem=\"Acrobat's Ring\"\n",
        );
    });
    let expected =
        "item \"Acrobat's Ring\" has 2 sockets \"crafting: nearly finished\" and no options to tell them apart";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn option_no_recipe_reasons_require_a_known_option_and_nonblank_text() {
    for (option, reason, expected) in
        [("Unknown", "Not known", "offers"), ("+8 Constitution", "  ", "CHECK constraint")]
    {
        let error = fixture::data_build_error(|root| {
            let path = input_file(root, "packs/unsourced/gear/celestial-emerald-ring.toml");
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path,original.replace("set = \"Celestial Emerald Ring\"", &format!("set = \"Celestial Emerald Ring\"\n[[socket.option_without_recipe]]\noption={option:?}\nno_recipe_reason={reason:?}"))).unwrap();
        });
        assert!(error.contains("celestial-emerald-ring.toml") && error.contains(expected), "{error}");
    }
}

#[test]
fn a_reason_cannot_move_from_its_authored_socket_to_another_matching_label() {
    let error = fixture::data_build_error(|root| {
        fixture::append_to_file(input_file(root,"packs/unsourced/gear/celestial-emerald-ring.toml"),"\n[[socket]]\nslot='crafting: nearly finished'\n[[socket.option_without_recipe]]\noption='+8 Constitution'\nno_recipe_reason='Not known'\n");
    });
    assert!(error.contains("belongs to a different socket"), "{error}");
}

#[test]
fn item_rule_files_reject_invalid_conditions() {
    let path = "packs/shared/item-rules/fixture-attuned-weapons.toml";
    for (condition, expected) in [
        ("category=[]", "needs at least one value"),
        ("category=['Weapons']", "CHECK constraint"),
        ("item_type=['']", "CHECK constraint"),
        ("equipment_slot=['Head','Head']", "UNIQUE constraint"),
        ("unknown=['Weapon']", "unknown item fact"),
    ] {
        let error = fixture::data_build_error(|root| {
            let file = input_file(root, path);
            let original = std::fs::read_to_string(&file).unwrap();
            std::fs::write(file, original.replace("category = [\"Weapon\"]", condition)).unwrap();
        });
        assert!(error.contains(path) && error.contains(expected), "{condition}: {error}");
    }
}

#[test]
fn crafting_system_files_reject_unknown_slot_order() {
    let path = "packs/shared/crafting/catalyst-crafting/crafting.toml";
    let error = fixture::data_build_error(|root| {
        let file = input_file(root, path);
        let original = std::fs::read_to_string(&file).unwrap();
        std::fs::write(file, format!("slot_order = 'ordered'\n{original}")).unwrap();
    });
    assert!(
        error.contains(path)
            && error.contains("unknown variant `ordered`")
            && error.contains("sequential")
            && error.contains("any"),
        "{error}"
    );
}

#[test]
fn crafting_system_files_reject_the_removed_npc_field() {
    let path = "packs/shared/crafting/catalyst-crafting/crafting.toml";
    let error = fixture::data_build_error(|root| {
        let file = input_file(root, path);
        let mut system: toml::Value = toml::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        system.as_table_mut().unwrap().remove("station");
        system.as_table_mut().unwrap().insert("npc".into(), "Fixture trader".into());
        std::fs::write(file, toml::to_string(&system).unwrap()).unwrap();
    });
    assert!(
        error.contains(path) && error.contains("unknown field") && error.contains("npc"),
        "expected npc rejection naming {path}, got {error:?}"
    );
}

#[test]
fn crafting_system_files_reject_the_removed_step_keys() {
    for rows in [
        "[[step]]\nname='Former group'\n",
        "[[recipe]]\noption='Former reference'\ntier='any'\nstep='Catalyst upgrade'\n",
        "[[citation]]\nfield='step'\nurl='https://ddowiki.com/page/Test'\nread='2026-11-11'\n",
    ] {
        let error = crafting_row_error(rows);
        assert!(
            error.contains("packs/shared/crafting/catalyst-crafting/crafting.toml") && error.contains("step"),
            "expected removed step rejection naming the file for {rows:?}, got {error:?}"
        );
    }
}

#[test]
fn crafting_recipe_files_reject_the_removed_slot_field() {
    let path = "packs/shared/crafting/former-recipe-socket/crafting.toml";
    let error = fixture::data_build_error(|root| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "name='Former recipe socket'\npage='https://ddowiki.com/page/Test'\ncitation=[]\n[[recipe]]\noption='Former recipe socket'\ntier='any'\nslot='blue'\n").unwrap();
    });
    assert!(
        error.contains(path) && error.contains("unknown field") && error.contains("slot"),
        "expected recipe slot rejection, got {error:?}"
    );
}

#[test]
fn crafting_system_files_reject_owned_ingredient_arrays() {
    let error = crafting_row_error("[[ingredient]]\nname='Former owned ingredient'\ntier='any'\n");
    assert!(
        error.contains("packs/shared/crafting/catalyst-crafting/crafting.toml")
            && error.contains("unknown field")
            && error.contains("ingredient"),
        "expected ingredient array rejection, got {error:?}"
    );
}

#[test]
fn recipe_costs_reject_the_legacy_ingredient_tier() {
    let error = crafting_row_error("[[recipe]]\noption='Former ingredient qualifier'\ntier='heroic'\n[[recipe.ingredient]]\ningredient='Small Shard of Power'\ntier='heroic'\nquantity=1\n");
    assert!(
        error.contains("packs/shared/crafting/catalyst-crafting/crafting.toml")
            && error.contains("unknown field")
            && error.contains("tier"),
        "expected ingredient tier rejection, got {error:?}"
    );
}

#[test]
fn recipe_costs_cannot_repeat_a_recipe_group_cost_reference() {
    for reference in [
        "ingredient='Thread of Fate'",
        "item=\"Acrobat's Ring\"",
        "item_list='Fixture Trade Items'",
        "item_rule='Fixture Attuned Weapons'",
    ] {
        for group_tier in ["epic", "any"] {
            for quantity in [1, 2] {
                let error = crafting_row_error(&format!(
                    "[[recipe_group]]\nname='Shared cost'\n[[recipe_group.cost]]\ntier='{group_tier}'\n{reference}\nquantity=1\n[[recipe]]\noption='Repeated cost'\ntier='epic'\nrecipe_group='Shared cost'\n[[recipe.ingredient]]\n{reference}\nquantity={quantity}\n"
                ));
                assert!(
                    error.contains("packs/shared/crafting/catalyst-crafting/crafting.toml"),
                    "expected a rejection naming the crafting file, got {error:?}"
                );
                assert!(
                    error.contains("Repeated cost") && error.contains("already charged by recipe group"),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn item_socket_label_notes_require_one_present_socket_with_a_changed_label() {
    let path = "packs/unsourced/gear/celestial-emerald-ring.toml";
    for (option, ambiguous, expected) in [
        ("Absent option", false, "correction target is absent"),
        ("+8 Constitution", false, "must change the socket label"),
        ("+8 Constitution", true, "2 sockets"),
    ] {
        let error = fixture::data_build_error(|root| {
            if ambiguous {
                let file = input_file(root, path);
                let mut ring: toml::Value = toml::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
                let sockets = ring["socket"].as_array_mut().unwrap();
                sockets[0].as_table_mut().unwrap().remove("option_without_recipe");
                sockets.push(sockets[0].clone());
                std::fs::write(file, toml::to_string(&ring).unwrap()).unwrap();
                let system = input_file(root, "packs/shared/crafting/nearly-finished/crafting.toml");
                let mut record: toml::Value = toml::from_str(&std::fs::read_to_string(&system).unwrap()).unwrap();
                record["recipe"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|recipe| recipe["option"].as_str() != Some("Choose Constitution"));
                std::fs::write(system, toml::to_string(&record).unwrap()).unwrap();
            }
            let qualifier = format!("option {option:?}");
            fixture::append_to_file(input_file(root, path), format!(
                "\n[[ddobuilder_correction]]\nkind='item_socket'\nfield='label'\nqualifier={qualifier:?}\nupstream='crafting: nearly finished'\nreason='Fixture socket label.'\nin_game=true\nread='2026-11-11'\n"
            ));
        });
        assert!(error.contains(path) && error.contains(expected), "{error}");
        assert!(error.contains(option), "{error}");
    }
}

#[test]
fn a_level_correction_cannot_answer_an_amount() {
    let error = fixture::data_build_error(|root| {
        fixture::append_to_file(
            input_file(root, "packs/unsourced/gear/ship-kickers.toml"),
            r#"
[[ddobuilder_correction]]
kind = "item"
field = "minimum_level"
upstream = 13
reason = "Check the level."
in_game = true
read = "2026-11-11"

[[ddobuilder_correction.answered_amount]]
effect = "Value1"
amount = "13"
"#,
        );
    });
    assert!(error.contains(r#"item "Ship Kickers".minimum_level cannot answer amounts"#), "{error}");
}

#[test]
fn answered_amounts_reject_unknown_fields_missing_effect_owners_and_zero_counts() {
    for (extra, expected) in [
        ("mystery = 1", "unknown field `mystery`"),
        ("", "requires an owner"),
        ("count = 0\nowner = 'item ship-kickers'", "zero count"),
    ] {
        let error = fixture::data_build_error(|root| {
            fixture::append_to_file(
                input_file(root, "effects/riposte.toml"),
                format!(
                    r#"
[[ddobuilder_correction]]
kind = "effect"
field = "default_value"
upstream = 3
reason = "Check the default."
in_game = true
read = "2026-11-11"

[[ddobuilder_correction.answered_amount]]
effect = "Value1"
amount = "3"
{extra}
"#
                ),
            );
        });
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn answered_amounts_round_trip_on_every_effect_owner() {
    let notes = [
        ("packs/unsourced/gear/ship-kickers.toml", "item_effect", r#"effect "Riposte""#, "Value1", 4),
        ("packs/shared/sets/eminence-of-winter.toml", "set_tier_bonus", "equipped_count 2, Physical Resistance Rating / Artifact", "PRR", 29),
        ("packs/shared/sockets/crafting-nearly-finished/celestial-emerald-ring.toml", "socket_option_bonus", "option \"+8 Constitution\", Constitution / Enhancement", "AbilityBonus", 7),
        ("characters/feats/standard.toml", "feat_bonus", "Armor Class / Armor", "ArmorClassBonus", 9),
        ("effects/riposte.toml", "effect", "", "Value1", 3),
        ("packs/chill-of-ravenloft/crafting/viktranium-experiment-crafting/augments/melancholic-converter-legendary.toml", "augment_bonus", "Healing Amplification / Competence", "HealingAmplification", 60),
    ];
    let db = fixture::database(|root| {
        for (file, kind, qualifier, effect, amount) in notes {
            let path = input_file(root, file);
            let row = if kind == "feat_bonus" { "row." } else { "" };
            let (field, owner) =
                if kind == "effect" { ("default_value", "owner = 'item ship-kickers'\n") } else { ("value", "") };
            let note = format!(
                r#"
[[{row}ddobuilder_correction]]
kind = "{kind}"
field = "{field}"
qualifier = '{qualifier}'
upstream = {amount}
reason = "Check an amount."
in_game = true
read = "2026-11-11"

[[{row}ddobuilder_correction.answered_amount]]
{owner}effect = "{effect}"
amount = "{amount}"
count = 2
stats = ["Armor Class"]
"#
            );
            if row.is_empty() {
                fixture::append_to_file(path, note);
            } else {
                let text = std::fs::read_to_string(&path).unwrap();
                std::fs::write(path, text.replacen("\n[[row]]", &format!("{note}\n[[row]]"), 1)).unwrap();
            }
        }
    });
    let scratch = tempfile::tempdir().unwrap();
    ddo_etl::tree::export_database(&db, scratch.path()).unwrap();
    let answers = |db: &rusqlite::Connection| {
        db.prepare("SELECT kind,answered_amounts FROM corrections WHERE reason='Check an amount.' ORDER BY kind")
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>()
    };
    let original = answers(&db);
    assert_eq!(original.len(), notes.len());
    for (kind, json) in &original {
        let (_, _, _, effect, amount) = notes.iter().find(|note| note.1 == kind).unwrap();
        let stored: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(stored[0]["amount"], amount.to_string());
        assert_eq!(stored[0]["effect"], *effect);
        assert_eq!(stored[0]["count"], 2);
        assert_eq!(stored[0]["stats"][0], "Armor Class");
    }
    let rebuilt = fixture::database(|root| fixture::copy_directory(scratch.path(), root));
    assert_eq!(original, answers(&rebuilt));
}

#[test]
fn a_correction_whose_qualifier_matches_no_line_is_rejected() {
    let qualifier = "Strength / Enhancement / 999";
    let error = fixture::data_build_error(|root| {
        fixture::append_to_file(input_file(root, CHAIN_ITEM), format!("\n[[ddobuilder_correction]]\nkind='item_bonus'\nfield='bonus_type'\nqualifier={qualifier:?}\nupstream='Equipment'\nreason='Fixture target probe.'\nurl='https://ddowiki.com/page/Item:Acrobat%27s_Ring'\nread='2026-11-11'\n"));
    });
    assert!(error.contains("correction target is absent"), "{error}");
    assert!(error.contains(CHAIN_ITEM), "{error}");
    assert!(error.contains(qualifier), "{error}");
}

#[test]
fn missing_correction_targets_agree_between_xml_and_tree_builds() {
    let qualifier = "Strength / Enhancement / 999";
    for (upstream, recorded_stale) in [("Strength", false), ("no such bonus", true)] {
        let correction = fixture::new_qualified_correction(
            "item_bonus",
            "Acrobat's Ring",
            "stat='Strength'\nbonus_type='Enhancement'\nbonus_value=999",
            "alias",
            &format!("{upstream:?}"),
            "\"Fixture Strength\"",
        );
        let corrections = fixture::corrections_from(&[(CHAIN_ITEM, &correction)]).unwrap();
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        let report = ddo_etl::build::build_database(
            fixture::groupings(),
            fixture::xml_source().path(),
            &ddo_etl::wiki::WikiOverrides::default(),
            &corrections,
            &mut db,
            &ddo_model::DatasetVersion { upstream_sha: "test".into(), built_at: "2026-11-11T00:00:00Z".into() },
        )
        .unwrap();
        assert_eq!(report.correction_applied_count, usize::from(recorded_stale));
        assert_eq!(report.stale_corrections.len(), usize::from(!recorded_stale));
        if !recorded_stale {
            assert_eq!(report.stale_corrections[0].file_name, CHAIN_ITEM);
        }
        let error = fixture::data_build_error(|root| {
            fixture::append_to_file(input_file(root, CHAIN_ITEM), format!("\n[[ddobuilder_correction]]\nkind='item_bonus'\nfield='alias'\nqualifier={qualifier:?}\nupstream={upstream:?}\nreason='Fixture target probe.'\nurl='https://ddowiki.com/page/Test'\nread='2026-11-11'\n"));
            if recorded_stale {
                let mut rebuilt = rusqlite::Connection::open_in_memory().unwrap();
                ddo_etl::tree::build_from_data(root, &mut rebuilt).unwrap();
                ddo_etl::corrections::Corrections::from_database(&rebuilt).unwrap();
            }
        });
        if recorded_stale {
            assert!(error.is_empty(), "{error}");
        } else {
            assert!(error.contains("correction target is absent"), "{error}");
            assert!(error.contains(CHAIN_ITEM) && error.contains(qualifier), "{error}");
        }
    }
}

#[test]
fn a_recipe_rejects_the_unqualified_variant_field() {
    let error = crafting_row_error("[[recipe]]\noption='Invalid variant'\ntier='any'\nvariant='legendary'\n");
    assert!(error.contains("unknown field") && error.contains("variant"), "{error}");
}

#[test]
fn vendor_price_files_require_exactly_one_accepted_kind() {
    let references = [
        "ingredient='Planar Shard'",
        "item=\"Acrobat's Ring\"",
        "item_list='Fixture Trade Items'",
        "item_rule='Fixture Attuned Weapons'",
    ];
    let invalid_references =
        std::iter::once(String::new()).chain(references.iter().enumerate().flat_map(|(position, first)| {
            references[position + 1..].iter().map(move |second| format!("{first}\n{second}"))
        }));
    for invalid in invalid_references {
        let error = fixture::data_build_error(|root| {
            fixture::append_to_file(
                input_file(root, VENDOR_ITEM),
                format!("\n[[source.price]]\n{invalid}\nquantity=1\n"),
            );
        });
        for expected in [VENDOR_ITEM, "Morten Edgewright", "Ethereal Great Crossbow", "must name exactly one"] {
            assert!(error.contains(expected), "{invalid}: {error}");
        }
    }
}

#[test]
fn vendor_price_variants_select_an_ingredient_and_reject_unqualified_names() {
    let add_ingredients = |root: &std::path::Path| {
        for (variant, tier) in [("Heroic", "heroic"), ("Legendary", "legendary")] {
            let folder = root.join("packs/shared/crafting/test-upgrade-altar/ingredients");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(
                folder.join(format!("abyssal-catalyst-{}.toml", variant.to_ascii_lowercase())),
                format!("name='Abyssal Catalyst'\nvariant='{variant}'\ntier='{tier}'\ncitation=[]\n"),
            )
            .unwrap();
        }
        let system = input_file(root, "packs/shared/crafting/test-upgrade-altar/crafting.toml");
        fixture::append_to_file(&system, "\n[[recipe]]\noption='Both catalysts'\ntier='any'\n");
        for variant in ["Heroic", "Legendary"] {
            fixture::append_to_file(
                &system,
                format!("\n[[recipe.ingredient]]\ningredient='Abyssal Catalyst'\nvariant='{variant}'\nquantity=1\n"),
            );
        }
    };
    for variant in ["Heroic", "Legendary"] {
        let db = fixture::database(|root| {
            add_ingredients(root);
            fixture::append_to_file(
                input_file(root, VENDOR_ITEM),
                format!("\n[[source.price]]\ningredient='Abyssal Catalyst'\nvariant='{variant}'\nquantity=2\n"),
            );
        });
        let price = |connection: &rusqlite::Connection| {
            connection.query_row("SELECT ingredient.variant,cost.quantity FROM vendor_offer_costs cost JOIN crafting_ingredients ingredient ON ingredient.id=cost.ingredient_id JOIN vendor_offers offer ON offer.id=cost.offer_id JOIN items item ON offer.owner_kind='item' AND item.id=offer.owner_id WHERE item.name='Ethereal Great Crossbow'",[],|row|Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?))).unwrap()
        };
        let expected = (variant.to_string(), 2);
        assert_eq!(price(&db), expected);
        let exported = tempfile::tempdir().unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
        for icon in walkdir::WalkDir::new(&fixtures).into_iter().map(Result::unwrap).filter(|entry| {
            entry.file_type().is_file() && entry.path().extension().is_some_and(|extension| extension == "png")
        }) {
            let destination = exported.path().join(icon.path().strip_prefix(&fixtures).unwrap());
            std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
            std::fs::copy(icon.path(), destination).unwrap();
        }
        ddo_etl::tree::export_database(&db, exported.path()).unwrap();
        let mut rebuilt = rusqlite::Connection::open_in_memory().unwrap();
        ddo_etl::tree::build_from_data(exported.path(), &mut rebuilt).unwrap();
        assert_eq!(price(&rebuilt), expected);
    }
    let error = fixture::data_build_error(|root| {
        add_ingredients(root);
        fixture::append_to_file(
            input_file(root, VENDOR_ITEM),
            "\n[[source.price]]\ningredient='Abyssal Catalyst'\nquantity=2\n",
        );
    });
    for expected in [VENDOR_ITEM, "matched 2 rows", "Heroic", "Legendary", "specify its variant"] {
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn vendor_item_prices_resolve_names_and_report_unmatched_variants() {
    let item_price = "\n[[source.price]]\nitem=\"Acrobat's Ring\"\nquantity=2\n";
    let db = fixture::database(|root| fixture::append_to_file(input_file(root, VENDOR_ITEM), item_price));
    let accepted = db
        .query_row(
            "SELECT item.name,cost.quantity FROM vendor_offer_costs cost JOIN items item ON item.id=cost.item_id WHERE item.name='Acrobat''s Ring'",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap();
    assert_eq!(accepted, ("Acrobat's Ring".to_string(), 2));
    for variant in ["Legendary", ""] {
        let error = fixture::data_build_error(|root| {
            fixture::append_to_file(input_file(root, VENDOR_ITEM), format!("{item_price}variant=\"{variant}\"\n"));
        });
        for expected in [VENDOR_ITEM, "Acrobat's Ring", "matched 0 rows"] {
            assert!(error.contains(expected), "{error}");
        }
    }
}

#[test]
fn vendor_currencies_lists_and_rules_reject_variants() {
    for reference in
        ["ingredient='Planar Shard'", "item_list='Fixture Trade Items'", "item_rule='Fixture Attuned Weapons'"]
    {
        let error = fixture::data_build_error(|root| {
            fixture::append_to_file(
                input_file(root, VENDOR_ITEM),
                format!("\n[[source.price]]\n{reference}\nvariant='Legendary'\nquantity=1\n"),
            );
        });
        assert!(error.contains(VENDOR_ITEM) && error.contains("variant"), "{reference}: {error}");
    }
}

#[test]
fn crafting_cost_files_require_exactly_one_accepted_kind() {
    let references = [
        "ingredient='Small Shard of Power'",
        "item=\"Acrobat's Ring\"",
        "item_list='Fixture Trade Items'",
        "item_rule='Fixture Attuned Weapons'",
    ];
    let invalid_references =
        std::iter::once(String::new()).chain(references.iter().enumerate().flat_map(|(position, first)| {
            references[position + 1..].iter().map(move |second| format!("{first}\n{second}"))
        }));
    for invalid in invalid_references {
        for header in [
            "[[recipe]]\noption='Invalid cost'\ntier='any'\n[[recipe.ingredient]]",
            "[[recipe_group]]\nname='Invalid cost'\n[[recipe_group.cost]]\ntier='any'",
        ] {
            let error = crafting_row_error(&format!("{header}\n{invalid}\nquantity=1\n"));
            assert!(
                error.contains("packs/shared/crafting/catalyst-crafting/crafting.toml")
                    && error.contains("must name exactly one"),
                "{header}\n{invalid}\n{error}"
            );
        }
    }
}

#[test]
fn a_cost_row_naming_an_unknown_item_is_rejected_with_nearest_names() {
    let error = crafting_row_error(
        "[[recipe]]\noption='Invalid cost'\ntier='any'\n[[recipe.ingredient]]\nitem=\"Acrobat's Rin\"\nquantity=1\n",
    );
    assert!(error.contains("Acrobat's Ring") && error.contains("nearest"), "{error}");
}

#[test]
fn an_unlock_whose_kind_and_reference_disagree_is_rejected() {
    let error =
        crafting_row_error("[[unlock]]\nkind='level'\nvalue=10\nitem=\"Acrobat's Ring\"\ntext='Invalid level gate'\n");
    assert!(error.contains("Invalid level gate") && error.contains("CHECK constraint"), "{error}");
}

#[test]
fn an_other_unlock_with_a_reference_or_value_is_rejected() {
    for extra in ["value=10", "item=\"Acrobat's Ring\""] {
        let error = crafting_row_error(&format!("[[unlock]]\nkind='other'\ntext='Invalid other gate'\n{extra}\n"));
        assert!(error.contains("Invalid other gate") && error.contains("CHECK constraint"), "{error}");
    }
}

#[test]
fn an_unlock_naming_an_unknown_quest_is_rejected_with_nearest_names() {
    let error = crafting_row_error("[[unlock]]\nkind='quest'\nquest='Book Burnin'\ntext='Complete the quest'\n");
    assert!(error.contains("Book Burning") && error.contains("nearest"), "{error}");
}

#[test]
fn retired_recipe_set_options_are_rejected() {
    let error = fixture::data_build_error(|root| {
        fixture::append_to_file(
            input_file(root, "packs/shared/crafting/nearly-finished/crafting.toml"),
            "\n[[recipe]]\noption='Retired price'\ntier='legendary'\nrecipe_group='Nearly Finished'\n[[recipe.set_option]]\nset='Celestial Emerald Ring'\nname='+8 Constitution'\n",
        );
    });
    assert!(error.contains("crafting.toml") && error.contains("unknown field `set_option`"), "{error}");
}

#[test]
fn a_recipe_upgrade_on_a_recipe_without_a_socketed_recipe_group_is_rejected() {
    let error = crafting_row_error("[[recipe]]\noption='Invalid price'\ntier='any'\n[[recipe.upgrade]]\nitem='Celestial Emerald Ring'\noption='+8 Constitution'\n");
    assert!(error.contains("socketed recipe group"), "{error}");
    let error = crafting_row_error("[[recipe_group]]\nname='Pure group'\n[[recipe]]\noption='Invalid price'\ntier='any'\nrecipe_group='Pure group'\n[[recipe.upgrade]]\nitem='Celestial Emerald Ring'\noption='+8 Constitution'\n");
    assert!(error.contains("socketed recipe group"), "{error}");
}

#[test]
fn a_recipe_group_cost_naming_an_unknown_ingredient_is_rejected_with_nearest_names() {
    let error = crafting_row_error(
        "[[recipe_group]]\nname='Create item'\n[[recipe_group.cost]]\ntier='any'\ningredient='Small Shard of Powe'\nquantity=1\n",
    );
    assert!(error.contains("Small Shard of Power") && error.contains("nearest"), "{error}");
}

fn station_reference_error(stations: &str, reference: &str) -> String {
    fixture::data_build_error(|root| {
        fixture::append_to_file(input_file(root, "packs/shared/crafting/stations.toml"), stations);
        let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
        let file: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::write(path, format!("{}\n[[station]]\n{reference}\n", toml::to_string(&file).unwrap())).unwrap();
    })
}

#[test]
fn a_device_station_without_a_place_is_rejected() {
    let error =
        station_reference_error("[[row]]\nname='Test Forge'\nkind='device'\ncitation=[]\n", "name='Test Forge'");
    assert!(error.contains("Test Forge") && error.contains("CHECK constraint"), "{error}");
}

#[test]
fn a_station_reference_without_a_variant_is_ambiguous() {
    let error = station_reference_error("[[row]]\nname='Test Forge'\nvariant='hall'\nkind='device'\nplace='Hall'\ncitation=[]\n[[row]]\nname='Test Forge'\nvariant='airship'\nkind='device'\nplace='Airship'\ncitation=[]\n","name='Test Forge'");
    assert!(error.contains("matched 2 rows") && error.contains("hall") && error.contains("airship"), "{error}");
}

#[test]
fn a_set_reference_without_an_unqualified_identity_lists_its_variants() {
    let error = fixture::data_build_error(|root| {
        let directory = root.join("packs/shared/sockets/crafting-nearly-finished");
        std::fs::create_dir_all(&directory).unwrap();
        for variant in ["2", "3"] {
            std::fs::write(directory.join(format!("test-choices-{variant}.toml")), format!("label='crafting: nearly finished'\nname='Test Choices'\nvariant='{variant}'\n[[option]]\nname='Choice'\n")).unwrap();
        }
        let path = input_file(root, "packs/unsourced/gear/celestial-emerald-ring.toml");
        let mut record: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        record["socket"] =
            toml::from_str::<toml::Value>("[[socket]]\nslot='crafting: nearly finished'\nset='Test Choices'\n")
                .unwrap()["socket"]
                .clone();
        std::fs::write(path, toml::to_string(&record).unwrap()).unwrap();
    });
    assert!(
        error.contains("matched 2 rows") && error.contains("Some(\"2\")") && error.contains("Some(\"3\")"),
        "{error}"
    );
}

#[test]
fn a_system_naming_a_station_the_vocabulary_lacks_is_rejected_with_nearest_names() {
    let error =
        station_reference_error("[[row]]\nname='Test Forge'\nkind='interface'\ncitation=[]\n", "name='Test Forg'");
    assert!(error.contains("Test Forge") && error.contains("nearest"), "{error}");
}

#[test]
fn an_ingredient_reference_without_a_variant_is_ambiguous() {
    let error = fixture::data_build_error(|root| {
        let directory = root.join("packs/shared/crafting/ingredients");
        std::fs::create_dir_all(&directory).unwrap();
        for variant in ["heroic", "legendary"] {
            std::fs::write(
                directory.join(format!("test-key-{variant}.toml")),
                format!("name='Test Key'\nvariant='{variant}'\ntier='any'\ncitation=[]\n"),
            )
            .unwrap();
        }
        let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path,format!("{original}\n[[recipe]]\noption='Ambiguous cost'\ntier='any'\n[[recipe.ingredient]]\ningredient='Test Key'\nquantity=1\n")).unwrap();
    });
    assert!(error.contains("matched 2 rows") && error.contains("heroic") && error.contains("legendary"), "{error}");
}

#[test]
fn an_unused_shared_ingredient_is_rejected_with_its_file() {
    let error = fixture::data_build_error(|root| {
        let directory = root.join("packs/shared/crafting/ingredients");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("unused-key.toml"), "name='Unused Key'\ntier='any'\ncitation=[]\n").unwrap();
    });
    assert!(error.contains("unused-key.toml") && error.contains("no using system"), "{error}");
}

#[test]
fn a_recipe_naming_no_recipe_group_of_its_file_is_rejected_with_nearest_names() {
    let error =
        fixture::data_build_error(edited(CRAFTING, "recipe_group = \"Invasion\"", "recipe_group = \"Invasio\""));
    assert!(error.contains(CRAFTING) && error.contains("Invasio") && error.contains("nearest: Invasion"), "{error}");
}

#[test]
fn two_recipe_groups_sharing_a_socket_are_rejected() {
    let error = fixture::data_build_error(|root| {
        let path = input_file(root, CRAFTING);
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            path,
            format!("{original}\n[[recipe_group]]\nname='Other invasion'\nslot='crafting: accessory invasion'\n"),
        )
        .unwrap();
    });
    assert!(
        error.contains(CRAFTING) && error.contains("Other invasion") && error.contains("UNIQUE constraint"),
        "{error}"
    );
}

#[test]
fn an_adds_augment_line_naming_no_socket_label_fails_the_build() {
    let error = fixture::data_build_error(edited(
        "packs/shared/crafting/heroic-green-steel/augments/minor-fire-guard.toml",
        "adds_augment = \"\"\"\nAccessory Subjugation\nColorless\"\"\"",
        "adds_augment = \"Unknown Socket\"",
    ));
    assert!(error.contains("Minor Fire Guard") && error.contains("Unknown Socket"), "{error}");
}

fn edited(file: &'static str, from: &'static str, to: &'static str) -> impl Fn(&std::path::Path) {
    move |root| {
        let path = input_file(root, file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file} lacks {from:?}");
        std::fs::write(path, text.replacen(from, to, 1)).unwrap();
    }
}

#[test]
fn socket_removal_requires_the_socket_to_be_absent_from_our_file() {
    let file = "packs/menace-of-the-underdark/quests/caught-in-the-web/gear/sireth-spear-of-the-sky.toml";
    let error = fixture::data_build_error(|root| {
        let path = input_file(root, file);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n[[ddobuilder_correction]]\nkind = 'item_socket'\nfield = 'remove'\nqualifier = 'socket \"crafting: attuned to heroism 2\"'\nupstream = 0\nreason = 'The screenshot has no upgrade socket.'\nurl = 'https://ddowiki.com/page/Item:Sireth,_Spear_of_the_Sky'\nread = '2026-10-31'\n");
        std::fs::write(path, text).unwrap();
    });
    assert!(error.contains(file) && error.contains("removed socket is still present"), "{error}");
}

#[test]
fn unequal_member_amounts_are_valid_links_but_not_a_lines_split() {
    let file = "packs/shared/crafting/dinosaur-bone-crafting/augments/voidscale.toml";
    let members = "\n[[effect]]\nname = 'Doublestrike'\nbonus_type = 'Profane'\nvalue = 3\n\n[[effect]]\nname = 'Doubleshot'\nbonus_type = 'Profane'\nvalue = 4\n";
    let db = fixture::database(|root| {
        let path = input_file(root, file);
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{original}{members}")).unwrap();
    });
    let amounts = db.prepare("SELECT e.name,l.value FROM augment_effects l JOIN augments a ON a.id=l.augment_id JOIN effects e ON e.id=l.effect_id WHERE a.name='Voidscale' AND e.name IN ('Doublestrike','Doubleshot') ORDER BY e.name").unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(amounts, [("Doubleshot".into(), 4), ("Doublestrike".into(), 3)]);
    let error = fixture::data_build_error(|root| {
        let path = input_file(root, file);
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{original}{members}\n[[ddobuilder_correction]]\nkind = 'augment_bonus'\nfield = 'lines'\nqualifier = 'Doublestrike, Doubleshot / Profane'\nupstream = [['Doublestrike', 'Doubleshot']]\nreason = 'Separate member lines'\nurl = 'https://ddowiki.com/page/Test'\nread = '2026-11-01'\n")).unwrap();
    });
    assert!(error.contains(file) && error.contains("split lines have different stats, types or values"), "{error}");
}

#[test]
fn files_cannot_redeclare_always_unnamed_home_types() {
    for file in ["effects/riposte.toml", "effects/stat-groups/charisma-skills.toml"] {
        for home in ["Enhancement", "Equipment", "Feat"] {
            let error = fixture::data_build_error(|root| {
                let path = input_file(root, file);
                let original = std::fs::read_to_string(&path).unwrap();
                let original = original
                    .lines()
                    .filter(|line| !line.starts_with("home_bonus_type = "))
                    .collect::<Vec<_>>()
                    .join("\n");
                std::fs::write(path, format!("home_bonus_type = {home:?}\n{original}\n")).unwrap();
            });
            assert!(error.contains(file) && error.contains("always unnamed"), "{error}");
        }
    }
}

fn duplicate_grouping_file(root: &std::path::Path, shape: &str, verdict: Option<&str>) -> String {
    let (path, name, bonuses) = match shape {
        "group" => {
            ("effects/stat-groups/repeated-strikes.toml", "Repeated Strikes", vec!["Doublestrike", "Doubleshot"])
        }
        "wrapper" => ("effects/repeated-strikes.toml", "Repeated Strikes", vec!["Doublestrike and Doubleshot"]),
        "ladder" => (
            "effects/doublestrike-and-doubleshot-ii.toml",
            "Doublestrike and Doubleshot II",
            vec!["Doublestrike", "Doubleshot"],
        ),
        _ => unreachable!(),
    };
    let declaration = verdict
        .map(|verdict| {
            format!("stat_set_verdict = {verdict:?}\nstat_set_reason = 'Verified separate rank in the fixture'\n")
        })
        .unwrap_or_default();
    let mut contents = format!("name = {name:?}\nverbose_name_template = '%b1 {name} +{{1}}'\ndescription_template = '+{{1}} %b1 bonus to Doublestrike and Doubleshot.'\n{declaration}");
    for target in bonuses {
        contents
            .push_str(&format!("\n[[bonus]]\ntarget = {target:?}\namount_from = 1\nscale = 1.0\nrounding = 'down'\n"));
    }
    contents.push_str("\n[[citation]]\nurl = 'https://ddowiki.com/page/Doublestrike'\nread = '2026-10-23'\n");
    std::fs::write(root.join(path), contents).unwrap();
    path.to_string()
}

#[test]
fn undeclared_duplicate_groupings_fail_for_every_shape() {
    let mut failures = Vec::new();
    for shape in ["group", "wrapper", "ladder"] {
        let error = fixture::data_build_error(|root| {
            duplicate_grouping_file(root, shape, None);
        });
        let expected = if shape == "ladder" { "doublestrike-and-doubleshot-ii.toml" } else { "repeated-strikes.toml" };
        if !error.contains("effects sharing a stat set")
            || !error.contains("doublestrike-and-doubleshot.toml")
            || !error.contains(expected)
        {
            failures.push(format!("{shape}: {error:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_undeclared_duplicate_grouping_is_listed_in_one_build() {
    let error = fixture::data_build_error(|root| {
        for shape in ["group", "ladder"] {
            duplicate_grouping_file(root, shape, None);
        }
    });
    for file in ["repeated-strikes.toml", "doublestrike-and-doubleshot-ii.toml"] {
        assert!(error.lines().skip(1).any(|line| line.contains(file)), "{file}: {error}");
    }
}

#[test]
fn declared_duplicate_effects_remain_addressable() {
    for verdict in ["distinct", "composes"] {
        let db = fixture::database(|root| {
            duplicate_grouping_file(root, "ladder", Some(verdict));
        });
        let groupings = ddo_etl::groupings::Groupings::from_database(&db).unwrap();
        assert!(groupings.pairs(ddo_etl::groupings::GroupingPairDomain::LinkValued).is_empty());
        assert_eq!(
            groupings
                .by_id
                .values()
                .find(|effect| effect.name == "Doublestrike and Doubleshot II")
                .unwrap()
                .stat_set_verdict
                .as_deref(),
            Some(verdict)
        );
    }
}

#[test]
fn structural_rejections_fail_the_data_build_naming_their_file_once() {
    type Injection = (&'static str, &'static str, Box<dyn Fn(&std::path::Path)>);
    let injections: Vec<Injection> = vec![
        ("a chain quest listed twice", CHAIN, Box::new(edited(CHAIN, "\"Redemption\",\n", "\"Redemption\",\n    \"The Grotto\",\n"))),
        (
            "a saga reward tier of mythic",
            SAGA_ITEM,
            Box::new(edited(SAGA_ITEM, "name = \"Masterminds of Sharn\"\ntier = \"any\"", "name = \"Masterminds of Sharn\"\ntier = \"mythic\"")),
        ),
        (
            "a saga reward listed twice at one tier",
            SAGA_ITEM,
            Box::new(edited(
                SAGA_ITEM,
                "kind = \"saga\"\nname = \"Masterminds of Sharn\"\ntier = \"any\"\n",
                "kind = \"saga\"\nname = \"Masterminds of Sharn\"\ntier = \"any\"\n\n[[source]]\nkind = \"saga\"\nname = \"Masterminds of Sharn\"\ntier = \"any\"\n",
            )),
        ),
        ("a crafting cost quantity of 0", CRAFTING, Box::new(edited(CRAFTING, "quantity = 1", "quantity = 0"))),
        ("a crafting cost quantity of -1", CRAFTING, Box::new(edited(CRAFTING, "quantity = 1", "quantity = -1"))),
        ("an ingredient tier of mythic", "packs/shared/crafting/heroic-green-steel/ingredients/small-focus-of-earth.toml", Box::new(edited("packs/shared/crafting/heroic-green-steel/ingredients/small-focus-of-earth.toml", "tier = \"heroic\"", "tier = \"mythic\""))),
        ("a recipe tier of mythic", CRAFTING, Box::new(edited(CRAFTING, "option = \"Minor Fire Guard\"\ntier = \"heroic\"", "option = \"Minor Fire Guard\"\ntier = \"mythic\""))),
        ("a cost naming an undeclared ingredient", CRAFTING, Box::new(edited(CRAFTING, "ingredient = \"Small Shard of Power\"", "ingredient = \"Undeclared Shard\""))),
        (
            "an ingredient declared twice",
            "packs/shared/crafting/ingredients/small-focus-of-earth.toml",
            Box::new(|root| {
                let destination = root.join("packs/shared/crafting/ingredients/small-focus-of-earth.toml");
                std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
                std::fs::copy(input_file(root, "packs/shared/crafting/heroic-green-steel/ingredients/small-focus-of-earth.toml"), destination).unwrap();
            }),
        ),
        (
            "a vendor listing an item twice",
            VENDOR_ITEM,
            Box::new(edited(VENDOR_ITEM, "[[source]]\nkind = \"vendor\"\nname = \"Morten Edgewright\"\n", "[[source]]\nkind = \"vendor\"\nname = \"Morten Edgewright\"\n\n[[source]]\nkind = \"vendor\"\nname = \"Morten Edgewright\"\n")),
        ),
        ("a chain reward with a tier", CHAIN_ITEM, Box::new(edited(CHAIN_ITEM, "kind = \"quest_chain\"\nname = \"The Lost Seekers\"\n", "kind = \"quest_chain\"\nname = \"The Lost Seekers\"\ntier = \"epic\"\n"))),
    ];
    let mut failures = Vec::new();
    for (what, file, edit) in injections {
        let message = fixture::data_build_error(edit);
        let file_name = file.rsplit('/').next().unwrap();
        if !message.contains(file_name) {
            failures.push(format!("{what}: expected a failure naming {file_name}, got {message:?}"));
        } else if message.replace("<data>/", "").contains(&format!("{file}: {file}"))
            || message.contains(&format!("{file} and "))
        {
            failures.push(format!("{what}: repeats {file}: {message}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn effect_replacement_requires_the_owner_to_link_the_qualified_destination() {
    let file = "packs/chill-of-ravenloft/quests/ghosts-of-perdition/gear/epic-ethereal-bracers.toml";
    for destination in ["Riposte IX", "Strength"] {
        let error = fixture::data_build_error(|root| {
            let path = input_file(root, file);
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{original}\n[[ddobuilder_correction]]\nkind = 'item_effect'\nfield = 'effect'\nqualifier = '{destination}'\nupstream = 'Riposte V'\nreason = 'Fixture effect replacement.'\nurl = 'https://ddowiki.com/page/Riposte'\nread = '2026-10-23'\n")).unwrap();
        });
        if destination == "Riposte IX" {
            assert!(error.is_empty(), "{error}");
        } else {
            assert!(
                error.contains(file.rsplit('/').next().unwrap())
                    && error.contains("destination effect")
                    && error.contains(destination),
                "{error}"
            );
        }
    }
}

#[test]
fn an_effect_member_removal_requires_the_member_absent_from_the_file() {
    let file = "effects/power-of-the-frozen-thunderstorm.toml";
    let removed = "\n[[bonus]]\namount_from = 1\nrounding = \"down\"\nscale = 1.0\ntarget = \"Cold Spell Power\"\n";
    let note = "\n[[ddobuilder_correction]]\nkind = 'effect'\nfield = 'remove'\nqualifier = 'stat \"Cold Spell Power\"'\nupstream = { target = 'Cold Spell Power', amount_from = 1, scale = 1.0, rounding = 'down' }\nreason = 'Fixture member removal.'\nurl = 'https://ddowiki.com/page/Test'\nread = '2026-10-23'\n";
    for keep_member in [true, false] {
        let error = fixture::data_build_error(|root| {
            let path = input_file(root, file);
            let original = std::fs::read_to_string(&path).unwrap();
            assert!(original.contains(removed));
            let effect = if keep_member { original } else { original.replace(removed, "") };
            std::fs::write(path, effect + note).unwrap();
        });
        if keep_member {
            assert!(error.contains(file) && error.contains("removed effect member is still present"), "{error}");
        } else {
            assert!(error.is_empty(), "{error}");
        }
    }
}

#[test]
fn omitted_bonus_type_is_restricted_to_complete_named_effect_titles() {
    for (file, name, is_alias, template, valid) in [
        ("effects/command.toml", "Command", false, "Command +{1}", true),
        ("effects/command.toml", "Command", true, "Quiet Command +{1}", true),
        ("effects/command.toml", "Command", false, "%b1 Command +{1}", false),
        ("effects/command.toml", "Command", true, "%b1 Quiet Command +{1}", false),
        ("effects/stats/strength.toml", "Strength", false, "Strength +{1}", false),
        ("effects/stats/strength.toml", "Strength", true, "Quiet Strength +{1}", false),
        ("effects/stat-groups/charisma-skills.toml", "Charisma Skills", false, "Charisma Skills +{1}", false),
        ("effects/stat-groups/charisma-skills.toml", "Charisma Skills", true, "Quiet Skills +{1}", false),
    ] {
        let error = fixture::data_build_error(|root| {
            let path = input_file(root, file);
            let original = std::fs::read_to_string(&path).unwrap().replace("omits_bonus_type = true\n", "");
            let modified = if is_alias {
                format!("{original}\n[[alias]]\nname = 'Quiet Title'\nverbose_name_template = {template:?}\nomits_bonus_type = true\n")
            } else {
                let original = original
                    .lines()
                    .filter(|line| !line.starts_with("verbose_name_template ="))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("omits_bonus_type = true\nverbose_name_template = {template:?}\n{original}\n")
            };
            std::fs::write(path, modified).unwrap();
        });
        if valid {
            assert!(error.is_empty(), "{file}: {error}");
        } else {
            assert!(error.contains(file) && error.contains(name) && error.contains("omits_bonus_type"), "{error}");
        }
    }
}

#[test]
fn search_only_aliases_build_but_cannot_be_chosen_by_links() {
    for chosen in [false, true] {
        let error = fixture::data_build_error(|root| {
            let path = input_file(root, "effects/stats/spot.toml");
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{original}\n[[alias]]\nname = 'Awareness'\n")).unwrap();
            if chosen {
                let path = input_file(root, SAGA_ITEM);
                let original = std::fs::read_to_string(&path).unwrap();
                std::fs::write(path, format!("{original}\n[[effect]]\nname = 'Spot'\nalias = 'Awareness'\nbonus_type = 'Competence'\nvalue = 3\n")).unwrap();
            }
        });
        if chosen {
            assert!(
                error.contains(SAGA_ITEM) && error.contains("Awareness") && error.contains("has no line template"),
                "{error}"
            );
        } else {
            assert_eq!(error, "");
        }
    }
}

#[test]
fn repeated_alias_names_identify_both_effects() {
    let error = fixture::data_build_error(|root| {
        for stat in ["search", "spot"] {
            let path = input_file(root, format!("effects/stats/{stat}.toml"));
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                path,
                format!("{original}\n[[alias]]\nname = 'Awareness'\nverbose_name_template = '%b1 Awareness +{{1}}'\n"),
            )
            .unwrap();
        }
    });
    assert!(error.contains("Search") && error.contains("Spot") && error.contains("Awareness"), "{error}");
}

#[test]
fn missing_aliases_name_the_file_for_every_link_owner() {
    for (file, array) in [
        (CHAIN_ITEM, "effect"),
        ("packs/shared/crafting/dinosaur-bone-crafting/augments/silverscale.toml", "effect"),
        ("characters/feats/other.toml", "row.effect"),
        ("packs/shared/sets/perfect-silence.toml", "tier.effect"),
        ("packs/shared/sockets/upgrade-tier-2-test-upgrade-altar/epic-ring-of-master-artifice.toml", "option.effect"),
    ] {
        let error = fixture::data_build_error(|root| {
            let path = input_file(root, file);
            let original = std::fs::read_to_string(&path).unwrap();
            let header = format!("[[{array}]]");
            assert!(original.contains(&header), "{file}");
            std::fs::write(path, original.replacen(&header, &format!("{header}\nalias = 'Missing Alias'"), 1)).unwrap();
        });
        assert!(error.contains(file) && error.contains("has no alias \"Missing Alias\""), "{file}: {error}");
    }
}

#[test]
fn removing_or_renaming_an_alias_requires_updating_its_links() {
    for replacement in ["", "[[alias]]\nname = 'New Awareness'\nverbose_name_template = '%b1 New Awareness +{1}'\n"] {
        let error = fixture::data_build_error(|root| {
            let stat_path = input_file(root, "effects/stats/spot.toml");
            let original = std::fs::read_to_string(&stat_path).unwrap();
            std::fs::write(
                &stat_path,
                format!("{original}\n[[alias]]\nname = 'Awareness'\nverbose_name_template = '%b1 Awareness +{{1}}'\n"),
            )
            .unwrap();
            let item_path = input_file(root, SAGA_ITEM);
            let item = std::fs::read_to_string(&item_path).unwrap();
            std::fs::write(
                item_path,
                format!(
                    "{item}\n[[effect]]\nname = 'Spot'\nalias = 'Awareness'\nbonus_type = 'Competence'\nvalue = 3\n"
                ),
            )
            .unwrap();
            let mut db = rusqlite::Connection::open_in_memory().unwrap();
            ddo_etl::tree::build_from_data(root, &mut db).unwrap();
            std::fs::write(stat_path, format!("{original}\n{replacement}")).unwrap();
        });
        assert!(error.contains(SAGA_ITEM) && error.contains("has no alias \"Awareness\""), "{error}");
    }
}

#[test]
fn effect_aliases_validate_names_slugs_templates_and_link_ownership() {
    let group = "effects/stat-groups/doublestrike-and-doubleshot.toml";
    let check = |name: &str, template: &str, linked: &str, chosen: &str, extra: &str| {
        fixture::data_build_error(|root| {
            let path = input_file(root, group);
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                path,
                format!("{original}\n[[alias]]\nname = {name:?}\nverbose_name_template = {template:?}\n"),
            )
            .unwrap();
            let path = input_file(root, SAGA_ITEM);
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{original}\n[[effect]]\nname = {linked:?}\nalias = {chosen:?}\nbonus_type = 'Enhancement'\nvalue = 3\n")).unwrap();
            if !extra.is_empty() {
                let path = input_file(root, "redirects.toml");
                let original = std::fs::read_to_string(&path).unwrap_or_default();
                std::fs::write(path, format!("{original}\n{extra}")).unwrap();
            }
        })
    };
    let target = "Doublestrike and Doubleshot";
    assert_eq!(check("Combat Grace", "%b1 Combat Grace +{1}", target, "Combat Grace", ""), "");
    assert_eq!(check("Doublestrike", "%b1 Doublestrike +{1}%", target, "Doublestrike", ""), "");
    let mut failures = Vec::new();
    for (name, template, linked, chosen, extra, expected) in [
        ("Strength", "%b1 Strength +{1}", target, "Strength", "", "collides with effect"),
        ("Doublestrike!", "%b1 Doublestrike! +{1}", target, "Doublestrike!", "", "slug"),
        ("Combat Grace", "%b1 Combat Grace +{1}", target, "Absent Alias", "", "Absent Alias"),
        ("Combat Grace", "%b1 Combat Grace +{1}", "Sheltering", "Combat Grace", "", "has no alias"),
        ("Combat Grace", "%b1 Combat Grace {1} %v1", target, "Combat Grace", "", "unconverted amount placeholder"),
        ("Combat Grace", "%b1 Combat Grace +{1}", target, "Combat Grace", "[[redirect]]\nkind = 'effects'\nfrom = 'combat-grace'\nto = 'doublestrike-and-doubleshot'\nsince = '2026-10-23'\n", "redirect"),
    ] {
        let error = check(name, template, linked, chosen, extra);
        if !error.contains(expected) {
            failures.push(format!("{name} / {linked} / {expected}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn stat_aliases_read_one_amount_without_a_canonical_template() {
    for (template, expected_error) in [("%b1 Rune Arm Focus +{1}", false), ("%b1 Rune Arm Focus +{1}/{2}", true)] {
        let error = fixture::data_build_error(|root| {
            std::fs::write(
                root.join("effects/stats/rune-arm-spell-focus.toml"),
                format!("name = 'Rune Arm Spell Focus'\ncategory = 'magical'\n[[alias]]\nname = 'Rune Arm Focus'\nverbose_name_template = {template:?}\n"),
            )
            .unwrap();
        });
        if expected_error {
            assert!(error.contains("Rune Arm Focus") && error.contains("amount_count 1"), "{error}");
        } else {
            assert!(error.is_empty(), "{error}");
        }
    }
}

#[test]
fn game_bug_targets_and_intended_values_are_checked() {
    let annotation = |field: &str, qualifier: &str, intended: &str| {
        format!(
        "\n[[game_bug_correction]]\nkind = 'item_bonus'\nfield = {field:?}\nqualifier = {qualifier:?}\nintended = {intended}\nreason = 'Observed in game.'\nin_game = true\nread = '2026-10-23'\n"
    )
    };
    let present = annotation("value", "Charisma / Penalty", "-2");
    let absent = annotation("remove", "Intelligence / Penalty", "-2");
    let check = |notes: &str| {
        fixture::data_build_error(|root| {
            let path = input_file(root, SAGA_ITEM);
            let contents = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                path,
                format!("{contents}\n[[effect]]\nname = 'Charisma'\nbonus_type = 'Penalty'\nvalue = -4\n{notes}"),
            )
            .unwrap();
        })
    };
    assert_eq!(check(&format!("{present}{absent}")), "");
    assert_eq!(check(&format!("{present}skip_description_check = true\n")), "");
    let typed = annotation("bonus_type", "Charisma / Penalty", "'Enhancement'");
    assert_eq!(check(&format!("{typed}skip_description_check = true\n")), "");
    for (notes, expected) in [
        (annotation("value", "Charisma / Penalty", "'two'"), "does not fit"),
        (annotation("value", "Intelligence / Penalty", "-2"), "target is absent"),
        (annotation("remove", "Charisma / Penalty", "-2"), "target is present"),
        (format!("{absent}skip_description_check = true\n"), "skip_description_check requires a served line"),
        (format!("{present}{present}"), "UNIQUE"),
    ] {
        let error = check(&notes);
        assert!(error.contains("alabaster-of-the-twelve.toml") && error.contains(expected), "{error}");
    }
}

#[test]
fn verification_requests_require_valid_targets_assumptions_and_sources() {
    let source = "\n[[verification_request.source]]\nin_game = true\nread = '2026-10-23'\nsays = 'The tooltip lists this amount.'\n";
    let request = |target: &str, assumed: &str| {
        format!("\n[[verification_request]]\n{target}\nquestion = 'Which value applies?'\nassumed = {assumed}\nraised = '2026-10-23'\n")
    };
    let valid = request("kind = 'item_bonus'\nfield = 'value'\nqualifier = 'Charisma / Penalty'", "-4");
    let whole = request("", "'As recorded'");
    let check = |notes: &str| {
        fixture::data_build_error(|root| {
            let path = input_file(root, SAGA_ITEM);
            let contents = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                path,
                format!("{contents}\n[[effect]]\nname = 'Charisma'\nbonus_type = 'Penalty'\nvalue = -4\n{notes}"),
            )
            .unwrap();
        })
    };
    assert_eq!(check(&format!("{valid}{source}{whole}{source}")), "");
    for (notes, expected) in [
        (format!("{}{source}", valid.replace("assumed = -4", "assumed = -2")), "assumed"),
        (format!("{}{source}", valid.replace("Charisma / Penalty", "Intelligence / Penalty")), "absent"),
        (valid.clone(), "source"),
        (format!("{valid}{source}{valid}{source}"), "UNIQUE"),
        (format!("{whole}{source}{whole}{source}"), "UNIQUE"),
        (format!("{}{source}", valid.replace("assumed = -4", "assumed = 'four'")), "does not fit"),
        (format!("{}{source}", valid.replace("kind = 'item_bonus'", "kind = 'feat_bonus'")), "does not address"),
        (format!("{}{source}", valid.replace("kind = 'item_bonus'\n", "")), "kind"),
    ] {
        let error = check(&notes);
        assert!(error.contains("alabaster-of-the-twelve.toml") && error.contains(expected), "{expected}: {error}");
    }
}

#[test]
fn a_citation_field_must_be_empty_or_a_field_of_its_record() {
    const ITEM: &str = "packs/shared/gear/alabaster-of-the-twelve.toml";
    let cite = |field: &'static str| {
        move |root: &std::path::Path| {
            let path = input_file(root, ITEM);
            let mut text = std::fs::read_to_string(&path).unwrap();
            text.push_str(&format!(
                "\n[[citation]]\nfield = {field:?}\nurl = \"https://ddowiki.com/page/Item:Test\"\nread = \"2026-10-18\"\n"
            ));
            std::fs::write(path, text).unwrap();
        }
    };
    for field in ["description", "minimum_level", "source", "socket"] {
        assert_eq!(fixture::data_build_error(cite(field)), "", "{field}");
    }
    for field in ["quest facts", "sources", "modifier.display_name", "nonsense"] {
        let message = fixture::data_build_error(cite(field));
        assert!(message.contains("alabaster-of-the-twelve.toml") && message.contains(field), "{field}: {message}");
    }
}

#[test]
fn a_file_named_off_its_slug_fails_the_build_naming_the_expected_slug() {
    let message = fixture::data_build_error(|root| {
        std::fs::rename(
            input_file(root, "packs/shared/gear/alabaster-of-the-twelve.toml"),
            root.join("packs/shared/gear/alabaster-twelve.toml"),
        )
        .unwrap();
    });
    assert!(message.contains("alabaster-twelve.toml") && message.contains("alabaster-of-the-twelve"), "{message}");
}

#[test]
fn missing_cost_definitions_follow_the_export_placement() {
    for kind in ["item_list", "item_rule"] {
        for owner in ["recipe", "recipe_group", "vendor", "shared"] {
            fixture::database(|root| {
                let system_path = "packs/shared/crafting/test-upgrade-altar/crafting.toml";
                let definition_name = format!("Fixture Missing {}", if kind == "item_list" { "List" } else { "Rule" });
                let definition_slug = definition_name.to_ascii_lowercase().replace(' ', "-");
                let mut referring_path = system_path.to_string();
                if owner == "recipe" || owner == "shared" {
                    fixture::append_to_file(input_file(root, system_path), format!(
                        "\n[[recipe]]\noption='Missing definition recipe'\ntier='any'\n[[recipe.ingredient]]\n{kind}={definition_name:?}\nquantity=1\n"
                    ));
                } else if owner == "recipe_group" {
                    fixture::append_to_file(input_file(root, system_path), format!(
                        "\n[[recipe_group]]\nname='Missing definition group'\n[[recipe_group.cost]]\ntier='any'\n{kind}={definition_name:?}\nquantity=1\n"
                    ));
                }
                if owner == "vendor" || owner == "shared" {
                    let path = input_file(root, VENDOR_ITEM);
                    let mut document: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                    let prices =
                        toml::from_str::<toml::Value>(&format!("rows=[{{{kind}={definition_name:?},quantity=1}}]"))
                            .unwrap()["rows"]
                            .clone();
                    document["source"][0].as_table_mut().unwrap().insert("price".into(), prices);
                    document["source"]
                        .as_array_mut()
                        .unwrap()
                        .push(toml::from_str("kind='quest'\nname='The Grotto'\nloot_type='reward'").unwrap());
                    referring_path = "packs/free-to-play/quests/the-grotto/gear/ethereal-great-crossbow.toml".into();
                    let destination = root.join(&referring_path);
                    std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
                    std::fs::write(destination, toml::to_string(&document).unwrap()).unwrap();
                    std::fs::remove_file(path).unwrap();
                }
                let expected_folder = match owner {
                    "vendor" => "packs/free-to-play/vendors/morten-edgewright",
                    "shared" => "packs/shared",
                    _ => "packs/shared/crafting/test-upgrade-altar",
                };
                let expected_path = format!("{expected_folder}/{}s/{definition_slug}.toml", kind.replace('_', "-"));
                let error = format!(
                    "{:#}",
                    ddo_etl::tree::build_from_data(root, &mut rusqlite::Connection::open_in_memory().unwrap())
                        .unwrap_err()
                );
                assert!(error.contains(&referring_path) && error.contains(&definition_name), "{error}");
                assert!(error.contains(&format!("expected {expected_path};")), "{owner} {kind}: {error}");
                let definition_path = root.join(&expected_path);
                std::fs::create_dir_all(definition_path.parent().unwrap()).unwrap();
                let members = if kind == "item_list" {
                    "[[item]]\nname=\"Acrobat's Ring\"\n"
                } else {
                    "[[alternative]]\ncategory=['Weapon']\n"
                };
                std::fs::write(&definition_path, format!("name={definition_name:?}\n{members}")).unwrap();
                let mut built = rusqlite::Connection::open_in_memory().unwrap();
                let report = ddo_etl::tree::build_from_data(root, &mut built).unwrap();
                assert!(report.layout_warnings.is_empty(), "{owner} {kind}: {report}");
                let exported = tempfile::tempdir().unwrap();
                ddo_etl::tree::export_database(&built, exported.path()).unwrap();
                assert!(exported.path().join(expected_path).is_file(), "{owner} {kind}");
            });
        }
    }
}

#[test]
fn an_unresolved_reference_fails_the_build_naming_its_file() {
    let message = fixture::data_build_error(edited(CHAIN, "\"Redemption\"", "\"A Quest Nobody Wrote\""));
    assert!(message.contains("the-lost-seekers.toml"), "{message}");
    assert!(message.contains("unknown quest \"A Quest Nobody Wrote\", expected "), "{message}");
    assert!(message.contains("; nearest: "), "{message}");
}

#[test]
fn redirect_files_reject_retirement_records() {
    let error = fixture::data_build_error(|root| {
        std::fs::write(
            root.join("redirects.toml"),
            "[[retired]]\nkind='items'\nslug='removed-item'\nsince='2026-11-14'\nreason='Removed fixture'\n",
        )
        .unwrap();
    });
    assert!(error.contains("redirects.toml") && error.contains("unknown field `retired`"), "{error:?}");
}
