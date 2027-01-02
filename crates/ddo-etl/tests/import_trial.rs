mod fixture;
#[allow(dead_code)]
#[path = "fixture/import_world.rs"]
mod import_world;
use ddo_etl::{
    delta::{TableMerge, TABLE_MERGES},
    import_ddobuilder::{import_ddobuilder, normalized_upstream_database, prepare_trial, ImportReportEntry},
    tree,
    wiki::WikiOverrides,
};
use rusqlite::Connection;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use import_world::*;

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
    assert!(!clean.contains("Export check failed"), "{clean}");
    assert!(!clean.contains("Missing images"), "{clean}");
    let both = run(&world, &["items/bold-trinket", "items/acid-rune-arm", "items/bold-trinket"], 2);
    assert_eq!(both.matches("CONFLICT items/bold-trinket minimum_level previous=4 new=5 ours=6").count(), 1, "{both}");
    assert!(both.contains("items/acid-rune-arm") && both.contains("unchanged"));
}

#[test]
fn upstream_entries_absent_before_and_after_are_reported_as_absent() {
    let world = socket_link_import();
    for slug in ["sightless", "righteous-bracers"] {
        let path = format!("packs/unsourced/gear/{slug}.toml");
        std::fs::remove_file(fixture::input_file(&world.options.data_dir, &path)).unwrap();
    }
    change(&world.options.source_dir, "Items/Sightless.item", "bringer of justice", "bringer of change");
    std::fs::remove_file(world.options.source_dir.join("Items/Righteous Bracers.item")).unwrap();
    let names = ["items/sightless", "items/righteous-bracers"];
    let text = run(&world, &names, 0);
    assert!(text.contains("CHANGED UPSTREAM, ABSENT IN OURS"), "{text}");
    for name in names {
        assert!(text.contains(&format!("{name}: absent from our data before and after the import")), "{text}");
    }
}

fn assert_missing_images(text: &str, count: usize) {
    let notice = format!("Missing images named by unchosen entries: {count}. The whole import would stop.");
    assert!(text.contains(&notice), "{text}");
}

#[test]
fn missing_images_count_once_per_file_across_both_sides_without_hiding_a_conflict() {
    let world = conflict();
    for dir in [&world.options.previous_dir, &world.options.source_dir] {
        change(dir, "Feats.xml", "<Icon>Attack</Icon>", "<Icon>AbsentAttack</Icon>");
    }
    change(&world.options.source_dir, "Feats.xml", "<Icon>AgentsOfArgonnessen</Icon>", "<Icon>AbsentFavor</Icon>");
    let text = run(&world, &["items/bold-trinket"], 2);
    assert_missing_images(&text, 2);
}

#[test]
fn missing_images_in_a_shared_file_stop_only_the_feat_that_names_them() {
    let world = socket_link_import();
    change(&world.options.source_dir, "Feats.xml", "<Icon>AgentsOfArgonnessen</Icon>", "<Icon>AbsentFavor</Icon>");
    let expected = format!("{:#}", import_ddobuilder(&world.options).unwrap_err());
    assert!(expected.contains("AbsentFavor"), "{expected}");
    let text = run(&world, &["feats/agents-of-argonnessen-favor-rewards"], 1);
    assert!(text.contains(&expected), "{text}\n{expected}");
    assert_missing_images(&run(&world, &["feats/attack"], 0), 1);
}

#[test]
fn missing_images_in_an_enhancement_stop_its_tree_but_not_a_sibling() {
    let world = socket_link_import();
    change(
        &world.options.source_dir,
        "EnhancementTrees/Fighter_Kensei.tree.xml",
        "<Icon>KenseiActionBoost</Icon>",
        "<Icon>AbsentBoost</Icon>",
    );
    let expected = format!("{:#}", import_ddobuilder(&world.options).unwrap_err());
    assert!(expected.contains("AbsentBoost"), "{expected}");
    for name in ["enhancement_trees/kensei", "enhancements/kenseiactionboosti"] {
        let text = run(&world, &[name], 1);
        assert!(text.contains(&expected), "{text}\n{expected}");
    }
    assert_missing_images(&run(&world, &["enhancements/kenseicore4"], 0), 1);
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
    assert_missing_images(&run(&world, &["items/acid-rune-arm"], 0), 1);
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

fn entities() -> impl Iterator<Item = &'static str> {
    TABLE_MERGES.iter().filter_map(|(table, rule)| matches!(rule, TableMerge::Entity { .. }).then_some(*table))
}

fn record_fields(table: &str) -> (&'static str, &'static str) {
    match table {
        "adventure_packs"
        | "augments"
        | "classes"
        | "crafting_ingredients"
        | "crafting_systems"
        | "effects"
        | "effect_tier_groups"
        | "enhancement_trees"
        | "events"
        | "item_lists"
        | "item_rules"
        | "items"
        | "patrons"
        | "quest_chains"
        | "quests"
        | "races"
        | "sagas"
        | "sentient_gems"
        | "set_bonuses"
        | "socket_option_sets"
        | "vendors" => ("", "name"),
        "augment_slot_types" => ("row", "label"),
        "bonus_types"
        | "clickies"
        | "crafting_stations"
        | "damage_types"
        | "equipment_slots"
        | "feats"
        | "filigrees"
        | "guild_buffs"
        | "item_materials"
        | "optional_buffs"
        | "spells"
        | "triggers"
        | "vendor_currencies"
        | "weapon_proficiencies"
        | "weapon_types" => ("row", "name"),
        "enhancements" => ("enhancement", "internal_name"),
        "enhancement_selections" => ("selection", "name"),
        "stances" => ("stance", "name"),
        _ => panic!("no record case for {table}"),
    }
}

struct Expected {
    identity: String,
    holders: Vec<String>,
    path: PathBuf,
    text: String,
}

fn records(root: &Path, db: &Connection) -> BTreeMap<String, Expected> {
    let paths = tree::DataFilePaths::from_database(db).unwrap();
    let mut records = BTreeMap::<String, Expected>::new();
    let mut files = BTreeMap::new();
    let mut by_id = BTreeMap::new();
    let mut tables = entities().collect::<Vec<_>>();
    tables.sort_by_key(|table| match *table {
        "enhancements" => 1,
        "enhancement_selections" => 2,
        "stances" => 3,
        _ => 0,
    });
    for table in tables {
        let (array, field) = record_fields(table);
        let slug = match table {
            "effect_tier_groups" | "item_materials" | "triggers" | "weapon_proficiencies" => "NULL",
            _ => "slug",
        };
        let owner = match table {
            "enhancements" => "'enhancement_trees',tree_id",
            "enhancement_selections" => "'enhancements',enhancement_id",
            "stances" => "owner_kind||'s',owner_id",
            _ => "NULL,NULL",
        };
        let mut statement = db.prepare(&format!("SELECT id,{slug},{field},{owner},* FROM {table}")).unwrap();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let id: i64 = row.get(0).unwrap();
            let name: String = row.get(2).unwrap();
            let (choice, identity) = match row.get::<_, Option<String>>(1).unwrap() {
                Some(slug) => (format!("{table}/{slug}"), format!("{table}/{slug}")),
                None => (format!("{table}/{}", tree::slug(&name)), format!("{table}/text:{name:?}")),
            };
            let path = paths.path(table, id).unwrap();
            let mut holders = vec![identity.clone()];
            let parent = row.get::<_, Option<String>>(3).unwrap().filter(|kind| kind != "standalones");
            let contents = if let Some(parent) = parent {
                let owner: i64 = row.get(4).unwrap();
                let key: &String = &by_id[&(parent, owner)];
                let enclosing = &records[key];
                assert_eq!(path, enclosing.path);
                holders.extend_from_slice(&enclosing.holders);
                &enclosing.text
            } else {
                files.entry(path.clone()).or_insert_with(|| std::fs::read_to_string(root.join(&path)).unwrap())
            };
            let value: toml::Value = toml::from_str(contents).unwrap();
            let text = if array.is_empty() {
                assert_eq!(value[field].as_str(), Some(name.as_str()), "{choice}");
                contents.clone()
            } else {
                let array = if table == "stances" && holders.len() == 1 { "row" } else { array };
                let variant =
                    row.as_ref().column_index("variant").ok().and_then(|i| row.get::<_, Option<String>>(i).unwrap());
                let mut matches = value
                    .get(array)
                    .and_then(|v| v.as_array())
                    .unwrap_or_else(|| panic!("{choice}: {path:?} lacks {array}"))
                    .iter()
                    .filter(|entry| {
                        entry.get(field).and_then(|v| v.as_str()) == Some(&name)
                            && entry.get("variant").and_then(|v| v.as_str()) == variant.as_deref()
                    });
                let selected = matches.next().unwrap_or_else(|| panic!("{choice}: {name:?} missing in {path:?}"));
                assert!(matches.next().is_none(), "ambiguous {choice}");
                toml::to_string_pretty(selected).unwrap()
            };
            by_id.insert((table.to_string(), id), choice.clone());
            assert!(records.insert(choice.clone(), Expected { identity, holders, path, text }).is_none(), "{choice}");
        }
    }
    records
}

fn named(entry: &ImportReportEntry, identity: &str) -> bool {
    if entry.category == "BLANKED UPSTREAM, OURS KEPT" {
        entry.detail.starts_with(&format!("{}.", identity.replacen('/', " ", 1)))
    } else {
        entry.detail.strip_prefix(identity).is_some_and(|tail| tail.is_empty() || tail.starts_with([' ', ':']))
    }
}

fn line(entry: &ImportReportEntry) -> String {
    format!("{}: {} {}", entry.path.display(), entry.category, entry.detail)
}

type Special<'a> = (&'a str, &'a str, &'a [&'a str]);

fn compare(world: &ImportWorld, special: &[Special<'_>], all: bool) {
    let original = world.database();
    let before = records(&world.options.data_dir, &original);
    let copy = world.scratch.path().join("whole");
    copy_tree(&world.options.data_dir, &copy);
    let options = ddo_etl::import_ddobuilder::DdobuilderImportOptions {
        known_amounts: world.options.known_amounts.clone(),
        source_dir: world.options.source_dir.clone(),
        previous_dir: world.options.previous_dir.clone(),
        data_dir: copy,
        sha: world.options.sha.clone(),
        previous_sha: world.options.previous_sha.clone(),
    };
    let report = import_ddobuilder(&options).unwrap();
    let mut written = Connection::open_in_memory().unwrap();
    tree::build_from_data(&options.data_dir, &mut written).unwrap();
    if all {
        for query in
            ["SELECT id FROM stances WHERE slug='attack-reaper'", "SELECT id FROM corrections WHERE name='Barkskin'"]
        {
            let ids = [&original, &written].map(|side| side.query_row(query, [], |row| row.get::<_, i64>(0)).unwrap());
            assert_ne!(ids[0], ids[1], "{query}");
        }
        check_cases(world, &original, &report.entries);
    }
    let after = records(&options.data_dir, &written);
    if all {
        for table in entities() {
            assert!(before.keys().any(|name| name.starts_with(&format!("{table}/"))), "no fixture entry for {table}");
        }
        let added = "sentient_gems/sentient-jewel-of-tomorrow";
        let removed = "sentient_gems/sentient-jewel-of-the-hopeful";
        assert!(!before.contains_key(added) && after.contains_key(added));
        assert!(before.contains_key(removed) && !after.contains_key(removed));
        assert_ne!(before["items/sightless"].text, after["items/sightless"].text);
        assert_eq!(before["items/ship-kickers"].text, after["items/ship-kickers"].text);
        assert_eq!(before["items/fabricators-gauntlets"].text, after["items/fabricators-gauntlets"].text);
    }
    let mut entries = before.iter().collect::<BTreeMap<_, _>>();
    entries.extend(&after);
    let mut expected = BTreeMap::<String, Vec<String>>::new();
    let mut found = BTreeSet::new();
    for entry in &report.entries {
        let mut holders = BTreeSet::new();
        for record in entries.values().filter(|record| {
            named(entry, &record.identity)
                || (matches!(entry.category, "STAT HOME MAJORITY" | "NEW EFFECT HOME" | "NEW STAT HOME")
                    && record.identity.starts_with("effects/")
                    && record.path == entry.path)
        }) {
            holders.extend(record.holders.iter().cloned());
        }
        for &(category, prefix, owners) in special {
            if entry.category == category && entry.detail.starts_with(prefix) {
                found.insert((category, prefix));
                holders.extend(owners.iter().map(|s| s.to_string()));
            }
        }
        if holders.is_empty() {
            assert!(
                matches!(
                    entry.category,
                    "ICON CONFLICT"
                        | "ICON DECLINED"
                        | "UNCLASSIFIED BUFF TYPE"
                        | "PARTIALLY MAPPED EFFECT"
                        | "MAPPING AUDIT ERROR"
                        | "BUFF TYPE DEFINED TWICE"
                        | "UNMAPPED DAMAGE TARGET"
                        | "UNMATCHED SET TIER PROSE BONUS"
                        | "KNOWN AMOUNT"
                        | "ENGINE ONLY"
                        | "KNOWN HAND-IN"
                        | "KNOWN HAND-IN SETTLED"
                ),
                "unaccounted line: {}",
                line(entry)
            );
        }
        for identity in holders {
            expected.entry(identity).or_default().push(line(entry));
        }
    }
    for &(category, prefix, _) in special {
        assert!(found.contains(&(category, prefix)), "missing {category} {prefix}");
    }
    let prepared = prepare_trial(&world.options).unwrap();
    for (choice, record) in entries {
        let trial = prepared.choose(std::slice::from_ref(choice)).unwrap();
        let wanted = expected.remove(&record.identity).unwrap_or_default();
        let shown = trial.entries.iter().map(line).collect::<Vec<_>>();
        assert_eq!(shown, wanted, "lines for {choice}");
        if all && choice == "items/sightless" {
            let text = trial.to_string();
            assert!(text.contains("-Be thou the bringer") && text.contains("+Changed Be thou the bringer"), "{text}");
        }
        let actual = &trial.records[choice];
        for (value, side) in [(&actual.before, &before), (&actual.after, &after)] {
            assert_eq!(
                value.as_ref().map(|(path, text)| (path, text)),
                side.get(choice).map(|r| (&r.path, &r.text)),
                "record for {choice}"
            );
        }
    }
    assert!(expected.is_empty(), "{expected:?}");
}

fn change(root: &Path, path: &str, old: &str, new: &str) {
    let path = fixture::input_file(root, path);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(old), "{path:?} lacks {old:?}");
    std::fs::write(path, text.replace(old, new)).unwrap();
}

fn check_cases(world: &ImportWorld, ours: &Connection, entries: &[ImportReportEntry]) {
    let sides = [(&world.options.previous_dir, true), (&world.options.source_dir, false)].map(|(source, previous)| {
        let version =
            ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-11-11T00:00:00Z".into() };
        let dest = world.scratch.path().join(if previous { "earlier" } else { "incoming" });
        normalized_upstream_database(source, ours, &version, previous, &dest).unwrap().db
    });
    let delta = ddo_etl::delta::database_delta(&sides[0], &sides[1]).unwrap();
    for table in entities() {
        let prefix = format!("{table}/");
        let conflicts = entries
            .iter()
            .filter(|e| e.category == "CONFLICT" && e.detail.starts_with(&prefix))
            .map(|e| e.detail.split_whitespace().next().unwrap())
            .collect::<BTreeSet<_>>();
        match table {
            "items"
            | "classes"
            | "races"
            | "feats"
            | "optional_buffs"
            | "guild_buffs"
            | "clickies"
            | "sentient_gems"
            | "spells"
            | "enhancement_trees"
            | "enhancements"
            | "enhancement_selections"
            | "stances"
            | "filigrees"
            | "set_bonuses"
            | "quests"
            | "augments" => assert!(conflicts.len() >= 2, "missing sibling conflicts for {table}: {conflicts:?}"),
            "adventure_packs"
            | "augment_slot_types"
            | "bonus_types"
            | "crafting_ingredients"
            | "crafting_stations"
            | "crafting_systems"
            | "damage_types"
            | "effects"
            | "effect_tier_groups"
            | "equipment_slots"
            | "events"
            | "item_lists"
            | "item_materials"
            | "item_rules"
            | "patrons"
            | "quest_chains"
            | "sagas"
            | "socket_option_sets"
            | "triggers"
            | "vendor_currencies"
            | "vendors"
            | "weapon_proficiencies"
            | "weapon_types" => {
                assert!(!delta.entities.contains_key(table), "{table}: {:?}", delta.entities.get(table));
                assert!(!delta.arrays.keys().any(|key| key.owner.starts_with(&prefix)), "changed arrays for {table}");
            }
            _ => panic!("no import case for {table}"),
        }
    }
    for identity in [
        "stances/attack-reaper",
        "stances/attack-action-boost",
        "stances/assvenomedblades-venomed-blades",
        "stances/evolution-strevolution",
        "stances/divinepurpose-divine-purpose-protector-aasimar-divine-purpose",
    ] {
        assert!(entries.iter().any(|e| e.category == "CONFLICT" && named(e, identity)), "no conflict for {identity}");
    }
}

#[test]
fn one_entry_at_a_time_agrees_for_every_merged_kind() {
    for table in entities() {
        record_fields(table);
    }
    let world = conflict();
    let source = &world.options.source_dir;
    let mut sql = String::new();
    for table in [
        "classes",
        "races",
        "feats",
        "guild_buffs",
        "optional_buffs",
        "sentient_gems",
        "clickies",
        "spells",
        "enhancements",
        "enhancement_selections",
        "stances",
        "filigrees",
    ] {
        sql.push_str(&format!("UPDATE {table} SET description='Our '||description WHERE description IS NOT NULL;"));
    }
    sql.push_str(
        "UPDATE sentient_gems SET description=substr(description,5) WHERE slug='sentient-jewel-of-the-hopeful';
         UPDATE items SET minimum_level=17 WHERE slug='acid-rune-arm';
         UPDATE augments SET min_level=28 WHERE slug IN ('perfect-silence','storms-bulwark');
         UPDATE enhancement_trees SET version=9;
         UPDATE quests SET favor=17 WHERE slug IN ('redemption','combatting-corruption');
         UPDATE set_bonuses SET icon='Kundarak'
         WHERE slug IN ('inevitable-balance','eminence-of-winter','the-inevitable-grave');",
    );
    world.edit(&sql);
    for file in [
        "Classes/DarkApostate.class.xml",
        "Races/Dwarf.race.xml",
        "Races/Bladeforged.race.xml",
        "SelfAndPartyBuffs.xml",
        "GuildBuffs.xml",
        "ItemClickies.xml",
        "Sentient.gems.xml",
        "Spells.xml",
        "EnhancementTrees/Aasimar.tree.xml",
        "EnhancementTrees/Fighter_Kensei.tree.xml",
        "EnhancementTrees/Rogue_Assassin.tree.xml",
        "FiligreeSets/TheInevitableGrave.Filigree.xml",
    ] {
        change(source, file, "<Description>", "<Description>New ");
    }
    for file in ["EnhancementTrees/Aasimar.tree.xml", "EnhancementTrees/Fighter_Kensei.tree.xml"] {
        change(source, file, "<Version>1", "<Version>7");
    }
    let trial_feat = "<Feats><Feat><Name>A Trial Feat</Name><Description>Trial</Description>\
                      <Acquire>Automatic</Acquire><MaxTimesAcquire>1</MaxTimesAcquire><Icon>Attack</Icon>\
                      <Stance><Name>Trial</Name><Icon>ReaperTree</Icon>\
                      <Description>Trial</Description></Stance></Feat>";
    for (file, old, new) in [
        ("Items/Acid Rune Arm.item", "<MinLevel>5", "<MinLevel>8"),
        ("Items/Sightless.item", "<Description>", "<Description>Changed "),
        ("Augments/Named.Augments.xml", "<MinLevel>30", "<MinLevel>27"),
        ("Augments/Named.Augments.xml", "<MinLevel>1<", "<MinLevel>27<"),
        ("Quests.xml", "<Favor>3<", "<Favor>8<"),
        ("Quests.xml", "<Favor>2<", "<Favor>8<"),
        (
            "FiligreeSets/TheInevitableGrave.Filigree.xml",
            "<Type>The Inevitable Grave</Type>\n      <Icon>TheInevitableGrave<",
            "<Type>The Inevitable Grave</Type>\n      <Icon>ColorlessRaidItemEssence<",
        ),
        ("SetBonuses.xml", "<Icon>InevitableBalance", "<Icon>ColorlessRaidItemEssence"),
        ("SetBonuses.xml", "<Icon>EminenceOfWinter", "<Icon>ColorlessRaidItemEssence"),
        ("Feats.xml", "This is the standard attack", "New standard attack"),
        ("Feats.xml", "Rank 1 (75): Choice of item.", "New item choice."),
        ("Feats.xml", "Activate to view", "New activation to view"),
        ("Feats.xml", "An action boost is active", "New boost is active"),
        ("Feats.xml", "<Feats>", trial_feat),
    ] {
        change(source, file, old, new);
    }
    let class = source.join("Classes/Paladin.class.xml");
    let xml = std::fs::read_to_string(&class).unwrap();
    std::fs::write(class, xml.replacen("<Description>", "<Description>New ", 1)).unwrap();
    let gem = "Sentient.gems.xml";
    change(source, gem, "Sentient Jewel of the Hopeful", "Sentient Jewel of Tomorrow");
    for dir in [source, &world.options.previous_dir] {
        std::fs::remove_file(dir.join("Items/ShipKickers.item")).unwrap();
    }
    let path = world.options.data_dir.join("characters/optional-buffs.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let starts = text.match_indices("[[row]]").map(|(i, _)| i).collect::<Vec<_>>();
    std::fs::write(path, format!("{}{}{}", &text[starts[1]..starts[2]], &text[..starts[1]], &text[starts[2]..]))
        .unwrap();
    let amount = "{ amount = \"2\", bonus_type = \"Insightful\", buff = \"Riposte\", \
                  effect = \"Value2\", owner = \"item ship-kickers\" }";
    compare(&world, &[("KNOWN AMOUNT SETTLED", amount, &["items/ship-kickers"])], true);
}

#[test]
fn parity_for_a_stale_correction() {
    let corrections = fixture::corrections_from(&[("keylock-merge.toml", &fixture::search_and_spot_merge())]).unwrap();
    let world = ImportWorld::with_sources(fixture::grouping_cases(), corrections, WikiOverrides::default(), |source| {
        fixture::write_search_and_spot_item(source, 20, true)
    });
    fixture::write_search_and_spot_item(&world.options.source_dir, 20, false);
    compare(&world, &[("CONFLICT", "item_bonus \"Legendary Keylock Ring\"", &["items/legendary-keylock-ring"])], false);
}

#[test]
fn parity_for_two_same_named_correction_owners() {
    let world = will_save_value_import_world();
    let path = world.options.source_dir.join("Augments/WillTwins.Augments.xml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, text.replacen("<Amount size=\"1\">1</Amount>", "<Amount size=\"1\">2</Amount>", 1)).unwrap();
    compare(
        &world,
        &[
            (
                "CONFLICT",
                "augment_bonus \"+1 Exceptional Will Save\"",
                &[
                    "augments/1-exceptional-will-save-positive-opposition-ethereal",
                    "augments/1-exceptional-will-save-water-opposition-ethereal",
                ],
            ),
            ("UNMAPPED AMOUNT", "{ amount = \"1\"", &["augments/1-exceptional-will-save-positive-opposition-ethereal"]),
            ("UNMAPPED AMOUNT", "{ amount = \"2\"", &["augments/1-exceptional-will-save-water-opposition-ethereal"]),
        ],
        false,
    );
}

#[test]
fn parity_for_a_retired_socket() {
    let world = per_item_socket_import();
    add_uncorrected_socket_carrier(&world, "First Uncorrected Carrier");
    compare(
        &world,
        &[
            ("NEEDS SLOT TYPE", "First Uncorrected Carrier socket", &["items/first-uncorrected-carrier"]),
            ("UNREAD HAND-IN", "Alabaster of the Twelve:", &["items/alabaster-of-the-twelve"]),
            ("UNREAD HAND-IN", "Alarphon's Staff:", &["items/alarphons-staff"]),
            ("UNREAD HAND-IN", "Bold Trinket:", &["items/bold-trinket"]),
            ("UNREAD HAND-IN", "Epic Ring of the Stalker:", &["items/epic-ring-of-the-stalker"]),
            ("UNREAD HAND-IN", "Ethereal Great Crossbow:", &["items/ethereal-great-crossbow"]),
            ("UNREAD HAND-IN", "Macabre Great Crossbow:", &["items/macabre-great-crossbow"]),
            ("UNREAD HAND-IN", "Minos Legens:", &["items/minos-legens"]),
            ("UNREAD HAND-IN", "Nightmother's Great Crossbow:", &["items/nightmothers-great-crossbow"]),
            ("UNREAD HAND-IN", "Righteous Bracers:", &["items/righteous-bracers"]),
            ("UNREAD HAND-IN", "Visor of Fraz-Urb'luu:", &["items/visor-of-fraz-urbluu"]),
        ],
        false,
    );
}

#[test]
fn parity_for_a_declined_removal() {
    let world = socket_link_import();
    std::fs::remove_file(world.options.source_dir.join("Items/Fabricator's Gauntlets.item")).unwrap();
    compare(&world, &[("DECLINED REMOVAL", "items/fabricators-gauntlets:", &["items/fabricators-gauntlets"])], false);
}

#[test]
fn parity_for_a_changed_trader() {
    let world = socket_link_import();
    change(
        &world.options.source_dir,
        "Items/Ethereal Great Crossbow.item",
        "Turn in 1 Ethereal Ingot",
        "Turn in 1 Ethereal Ingot to Unknown",
    );
    compare(&world, &[("UNCONFIRMED PRICE", "Morten Edgewright", &["items/ethereal-great-crossbow"])], false);
}
