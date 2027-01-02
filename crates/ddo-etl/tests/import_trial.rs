mod fixture;
#[allow(dead_code)]
#[path = "fixture/import_world.rs"]
mod import_world;
use ddo_etl::import_ddobuilder::import_ddobuilder;
use import_world::*;
use std::collections::BTreeMap;

fn run(world: &ImportWorld, only: &[&str], code: i32) -> String {
    let before = world.bytes();
    let result = cli(world).args(only.iter().flat_map(|name| ["--only", name])).output().unwrap();
    assert!(before == world.bytes(), "trial changed data");
    let text = format!("{}{}", String::from_utf8(result.stdout).unwrap(), String::from_utf8(result.stderr).unwrap());
    assert_eq!(result.status.code(), Some(code), "{text}");
    assert!(text.contains("run the whole import before landing"), "{text}");
    text
}

#[test]
fn unknown_kinds_and_malformed_choices_are_listed_together() {
    let text = run(&socket_link_import(), &["item/x", "spell/y", "bad", "items/"], 1);
    for word in ["item/x", "spell/y", "bad", "items/", "enhancement_selections", "weapon_proficiencies"] {
        assert!(text.contains(word), "{text}");
    }
}

#[test]
fn unknown_slugs_have_nearby_names_from_their_tables() {
    let text = run(&socket_link_import(), &["items/bold-trinke", "feats/attac"], 1);
    for word in ["items/bold-trinke ", "feats/attac ", "items/bold-trinket", "feats/attack"] {
        assert!(text.contains(word), "{text}");
    }
}

fn conflict() -> ImportWorld {
    let world = socket_link_import();
    world.edit("UPDATE items SET minimum_level=6 WHERE slug='bold-trinket'");
    let path = world.options.source_dir.join("Items/Bold Trinket.item");
    let contents = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, contents.replace("<MinLevel>4", "<MinLevel>5")).unwrap();
    world
}

#[test]
fn only_shown_conflicts_need_settling() {
    let world = conflict();
    let clean = run(&world, &["items/acid-rune-arm"], 0);
    assert!(clean.contains("1 CONFLICT (1 would need settling)") && clean.contains("unchanged"), "{clean}");
    assert!(!clean.contains("items/bold-trinket"));
    let both = run(&world, &["items/bold-trinket", "items/acid-rune-arm", "items/bold-trinket"], 2);
    assert_eq!(both.matches("CONFLICT items/bold-trinket minimum_level previous=4 new=5 ours=6").count(), 1, "{both}");
    assert!(both.contains("items/acid-rune-arm") && both.contains("unchanged"));
}

#[test]
fn missing_images_stop_only_their_entries_with_the_whole_import_error() {
    let world = socket_link_import();
    for dir in [&world.options.previous_dir, &world.options.source_dir] {
        let path = dir.join("Items/Bold Trinket.item");
        let contents = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, contents.replace("Trinket_62", "MissingTrinket")).unwrap();
    }
    let expected = format!("{:#}", import_ddobuilder(&world.options).unwrap_err());
    assert!(expected.contains("MissingTrinket"), "{expected}");
    let text = run(&world, &["items/bold-trinket"], 1);
    assert!(text.contains(&expected), "{text}\n{expected}");
    run(&world, &["items/acid-rune-arm"], 0);
}

#[test]
fn every_whole_import_category_is_shown_counted_or_explicitly_skipped() {
    let world = conflict();
    let text = run(&world, &["items/bold-trinket"], 2);
    let whole = import_ddobuilder(&world.options).unwrap();
    let mut counts = BTreeMap::new();
    for entry in &whole.entries {
        *counts.entry(entry.category).or_insert(0usize) += 1;
    }
    let skipped = text.lines().find_map(|line| line.strip_prefix("not looked for: ")).unwrap();
    let hidden =
        text.lines().find_map(|line| line.strip_prefix("not shown, about other entries or no single entry: ")).unwrap();
    for (category, count) in counts {
        if skipped.split(", ").any(|name| name == category) {
            continue;
        }
        let shown = text.lines().filter(|line| line.contains(&format!(": {category} "))).count();
        let omitted = hidden
            .split(", ")
            .find_map(|part| {
                let (number, name) = part.split_once(' ')?;
                (name == category).then(|| number.parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        assert_eq!(shown + omitted, count, "{category}\n{text}");
    }
}
