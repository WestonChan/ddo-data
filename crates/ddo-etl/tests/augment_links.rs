use ddo_etl::delta::{merge_delta_into, ConflictSubject};
use ddo_etl::tree::{data_file_bytes, export_database};
use fixture::{append_to_file, input_file};
use rusqlite::Connection;
use std::collections::BTreeSet;

mod fixture;

const BLINDING_FEAR: &str = "packs/shared/crafting/thunder-forged/augments/blinding-fear.toml";
const LINK_WITHOUT_VALUE: &str = "\n[[effect]]\nname = \"Ghostly\"\n";

fn database_with_blinding_fear(edit: impl FnOnce(String) -> String) -> Connection {
    fixture::database(|root| {
        let path = input_file(root, BLINDING_FEAR);
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, edit(original)).unwrap();
    })
}

fn blinding_fear_links(db: &Connection) -> Vec<(String, Option<i64>)> {
    db.prepare(
        "SELECT e.name, l.value FROM augment_effects l
         JOIN augments a ON a.id = l.augment_id JOIN effects e ON e.id = l.effect_id
         WHERE a.slug = 'blinding-fear' ORDER BY l.sort_order",
    )
    .unwrap()
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn a_link_to_an_effect_with_no_amount_omits_its_value_through_export_and_rebuild() {
    let db = database_with_blinding_fear(|original| original + LINK_WITHOUT_VALUE);
    assert_eq!(blinding_fear_links(&db), [("Ghostly".to_string(), None)]);

    let exported = tempfile::tempdir().unwrap();
    export_database(&db, exported.path()).unwrap();
    let choice_text = std::fs::read_to_string(input_file(exported.path(), BLINDING_FEAR)).unwrap();
    assert!(choice_text.contains(&format!("{LINK_WITHOUT_VALUE}\n[[slot]]")), "{choice_text}");

    let rebuilt = fixture::database(|root| {
        export_database(&db, root).unwrap();
    });
    assert_eq!(blinding_fear_links(&rebuilt), blinding_fear_links(&db));
    let exported_again = tempfile::tempdir().unwrap();
    export_database(&rebuilt, exported_again.path()).unwrap();
    assert!(data_file_bytes(exported.path()).unwrap() == data_file_bytes(exported_again.path()).unwrap());
}

#[test]
fn links_whose_amount_nothing_supplies_are_all_rejected_at_once() {
    const SILVERSCALE: &str = "packs/shared/crafting/dinosaur-bone-crafting/augments/silverscale.toml";
    let error = fixture::data_build_error(|root| {
        append_to_file(
            input_file(root, BLINDING_FEAR),
            "\n[[effect]]\nname = \"Constitution\"\nbonus_type = \"Insight\"\n
             [[effect]]\nname = \"Melee Power\"\nbonus_type = \"Insight\"\n",
        );
        append_to_file(input_file(root, SILVERSCALE), "\n[[effect]]\nname = \"Good Luck\"\nbonus_type = \"Luck\"\n");
    });
    for (path, effect) in [(BLINDING_FEAR, "Constitution"), (BLINDING_FEAR, "Melee Power"), (SILVERSCALE, "Good Luck")]
    {
        let expected = format!("{path}: effect {effect:?} needs a value");
        assert!(error.contains(&expected), "{expected}\n{error}");
    }
}

#[test]
fn a_link_may_leave_its_value_to_the_default_of_a_named_effect() {
    let db = database_with_blinding_fear(|original| original + "\n[[effect]]\nname = \"False Life\"\n");
    assert_eq!(blinding_fear_links(&db), [("False Life".to_string(), None)]);
}

#[test]
fn an_import_keeps_our_link_unless_it_brings_a_different_line() {
    let another_line = "\n[[effect]]\nname = \"Constitution\"\nbonus_type = \"Insight\"\nvalue = 5\n";
    for (incoming_link, expected_conflicts) in [("", 0), (LINK_WITHOUT_VALUE, 0), (another_line, 1)] {
        let previous = database_with_blinding_fear(|original| original);
        let new = database_with_blinding_fear(|original| original.replace("for 6 sec", "for 7 sec") + incoming_link);
        let mut ours = database_with_blinding_fear(|original| original + LINK_WITHOUT_VALUE);
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();

        let conflicts =
            outcome.conflicts.iter().map(|conflict| (conflict.table.as_str(), &conflict.subject)).collect::<Vec<_>>();
        assert_eq!(conflicts, vec![("augments", &ConflictSubject::Array("effect")); expected_conflicts], "{outcome:?}");
        assert_eq!(blinding_fear_links(&ours), [("Ghostly".to_string(), None)], "{incoming_link}");
        let description: String = ours
            .query_row("SELECT description FROM augments WHERE slug = 'blinding-fear'", [], |row| row.get(0))
            .unwrap();
        assert!(description.contains("for 7 sec"), "{description}");
    }
}
