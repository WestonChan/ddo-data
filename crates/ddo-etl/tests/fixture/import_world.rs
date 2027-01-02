use super::fixture::{self, input_file};
use ddo_etl::{
    build,
    corrections::{CorrectionValue, Corrections},
    import_ddobuilder::DdobuilderImportOptions,
    tree,
    wiki::WikiOverrides,
};
use ddo_model::DatasetVersion;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub(super) const PREVIOUS_SHA: &str = "ba7e18eecafb1bb5fd6b6cf52cc0b6395bbeb20c";
pub(super) const NEW_SHA: &str = "d1350a0c6ec396a65dc02680fa9801a14a79ebf3";

pub(super) fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_ddobuilder")
}

pub(super) fn copy_tree(source: &Path, destination: &Path) {
    for entry in walkdir::WalkDir::new(source) {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            let target = destination.join(entry.path().strip_prefix(source).unwrap());
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

pub(super) fn copy_data_icons_into_source(root: &Path, source: &Path, scratch: &Path) {
    let icons = scratch.join("icons");
    ddo_etl::icons::copy_data_icons(root, &icons).unwrap();
    for (kind, folder) in ddo_etl::icons::ICON_KIND_SOURCE_FOLDERS {
        if icons.join(kind).is_dir() {
            copy_tree(&icons.join(kind), &source.join(folder));
        }
    }
}

pub(super) fn priced_socket_set_import() -> (tempfile::TempDir, DdobuilderImportOptions) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("data");
    let previous = scratch.path().join("previous");
    let source = scratch.path().join("source");
    copy_tree(&fixtures.join("data"), &root);
    copy_tree(&fixtures.join("DataFiles"), &previous);
    copy_data_icons_into_source(&root, &previous, scratch.path());
    copy_tree(&previous, &source);
    let options = DdobuilderImportOptions {
        known_amounts: "tests/fixtures/known_amounts/data.toml".into(),
        previous_dir: previous,
        source_dir: source,
        data_dir: root,
        previous_sha: Some("fixture".into()),
        sha: Some("fixture-next".into()),
    };
    (scratch, options)
}

pub(super) fn socket_link_import() -> ImportWorld {
    let (scratch, options) = priced_socket_set_import();
    ImportWorld { scratch, options }
}

pub(super) const PLACEHOLDER_AUGMENT: &str = "Lunar Gem of Evocation (Heroic)";
pub(super) const PLACEHOLDER_AUGMENT_FILE: &str = "Augments/LunarGemEvocation.Augments.xml";
pub(super) const WIKI_DROPS_LINE: &str = "Drops in: A Blood Pact, end chest\nFlocked Together, optional chest";

pub(super) fn will_save_value_import_world() -> ImportWorld {
    let correction = fixture::new_qualified_correction(
        "augment_bonus",
        "+1 Exceptional Will Save",
        "stat = 'Will Save'\nbonus_type = 'Exceptional'",
        "value",
        "1",
        "3",
    );
    let corrections = fixture::corrections_from(&[("will-twins.toml", &correction)]).unwrap();
    ImportWorld::with_sources(fixture::groupings(), corrections, WikiOverrides::default(), |source| {
        std::fs::create_dir_all(source.join("Augments")).unwrap();
        let twins = include_str!("../fixtures/effect-groups/GreensteelWillTwins.Augments.xml")
            .replace("      <Icon>ShardOfGreatPower</Icon>\n", "");
        std::fs::write(source.join("Augments/WillTwins.Augments.xml"), twins).unwrap();
    })
}

pub(super) fn export_fixture_with_icons(db: &Connection, source: &Path, root: &Path) {
    tree::export_database(db, root).unwrap();
    ddo_etl::icons::export_icons(source, &root.join("icons")).unwrap();
    let icons = ddo_etl::icons::complete_referenced_icons(root).unwrap();
    for missing in icons.missing_icons {
        let path = root.join("icons").join(missing);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(input_file(source, "FeatImages/PowerAttack.png"), path).unwrap();
    }
    ddo_etl::icons::place_enhancement_icons_beside_trees(root).unwrap();
}

pub(super) fn relabelled_socket_import(
    keeps_upstream_label: bool,
) -> (tempfile::TempDir, DdobuilderImportOptions, Connection) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("DataFiles");
    copy_tree(&fixtures.join("DataFiles"), &source);
    if keeps_upstream_label {
        let xml = std::fs::read_to_string(input_file(&source, "Items/Sireth, Spear of the Sky.item")).unwrap();
        std::fs::write(
            source.join("Items/UncorrectedCarrier.item"),
            xml.replace("Sireth, Spear of the Sky", "Uncorrected Carrier"),
        )
        .unwrap();
    }
    let mut corrections = fixture::fixture_icon_corrections();
    corrections.entries.extend(
        fixture::new_qualified_correction(
            "item_socket",
            "Sireth, Spear of the Sky",
            "option='Planar Conflux'",
            "label",
            "\"crafting: attuned to heroism 1\"",
            "\"crafting: attuned to heroism 2\"",
        )
        .0,
    );
    let mut written = Connection::open_in_memory().unwrap();
    build::build_database(
        fixture::groupings(),
        &source,
        &WikiOverrides::default(),
        &corrections,
        &mut written,
        &DatasetVersion { upstream_sha: PREVIOUS_SHA.into(), built_at: "2026-11-11T00:00:00Z".into() },
    )
    .unwrap();
    let root = scratch.path().join("data");
    export_fixture_with_icons(&written, &source, &root);
    copy_data_icons_into_source(&root, &source, scratch.path());
    let options = DdobuilderImportOptions {
        known_amounts: "tests/fixtures/known_amounts/data.toml".into(),
        previous_dir: source.clone(),
        source_dir: source,
        data_dir: root,
        previous_sha: Some(PREVIOUS_SHA.into()),
        sha: Some(PREVIOUS_SHA.into()),
    };
    (scratch, options, written)
}

pub(super) fn per_item_socket_import() -> ImportWorld {
    let (scratch, mut options, written) = relabelled_socket_import(false);
    written
        .execute_batch(
            "BEGIN;
             PRAGMA defer_foreign_keys=ON;
             INSERT INTO augment_slot_types(label,family,variant,slug)
             VALUES ('crafting: attuned by heroism: tier 1 (mikrom sum)', 'crafting',
                     'attuned by heroism: tier 1 (mikrom sum)',
                     'crafting-attuned-by-heroism-tier-1-mikrom-sum');
             UPDATE socket_option_sets SET slot_id=(
                 SELECT id FROM augment_slot_types WHERE slug='crafting-attuned-by-heroism-tier-1-mikrom-sum')
             WHERE id=(SELECT s.option_set_id FROM item_augment_slots s JOIN items i ON i.id=s.item_id
                       WHERE i.name='Sireth, Spear of the Sky' AND s.sort_order=0);
             UPDATE item_augment_slots SET slot_id=(
                 SELECT id FROM augment_slot_types WHERE slug='crafting-attuned-by-heroism-tier-1-mikrom-sum')
             WHERE item_id=(SELECT id FROM items WHERE name='Sireth, Spear of the Sky') AND sort_order=0;
             DELETE FROM augment_slot_types WHERE label='crafting: attuned to heroism 1'
             AND NOT EXISTS (SELECT 1 FROM item_augment_slots WHERE slot_id=augment_slot_types.id);
             COMMIT;",
        )
        .unwrap();
    written
        .execute(
            "UPDATE corrections SET to_value=?1 WHERE kind='item_socket' AND field='label'",
            [serde_json::to_string("crafting: attuned by heroism: tier 1 (mikrom sum)").unwrap()],
        )
        .unwrap();
    tree::export_database(&written, &options.data_dir).unwrap();
    let new_source = scratch.path().join("new");
    copy_tree(&options.source_dir, &new_source);
    options.source_dir = new_source;
    ImportWorld { scratch, options }
}

pub(super) fn add_uncorrected_socket_carrier(world: &ImportWorld, name: &str) {
    let source = input_file(&world.options.source_dir, "Items/Sireth, Spear of the Sky.item");
    let xml = std::fs::read_to_string(source).unwrap();
    std::fs::write(
        world.options.source_dir.join(format!("Items/{name}.item")),
        xml.replace("Sireth, Spear of the Sky", name),
    )
    .unwrap();
}

pub(super) fn placeholder_augment_description(drops: &str) -> String {
    format!("+2 Profane Bonus to Evocation DCs\nDrops in: {drops}")
}

pub(super) fn write_placeholder_augment(xml_root: &Path, minimum_level: u32, drops: &str) {
    let path = xml_root.join(PLACEHOLDER_AUGMENT_FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        path,
        format!(
            "<?xml version='1.0' encoding='utf-8'?>
<Augments>
  <Augment>
    <Name>{PLACEHOLDER_AUGMENT}</Name>
    <Description>{}</Description>
    <MinLevel>{minimum_level}</MinLevel>
    <Type>Moon</Type>
    <Icon>HistoryBookWhite</Icon>
    <Effect>
      <Type>SpellDC</Type>
      <Bonus>Profane</Bonus>
      <AType>Simple</AType>
      <Amount size=\"1\">2</Amount>
      <Item>Evocation</Item>
    </Effect>
  </Augment>
</Augments>
",
            placeholder_augment_description(drops)
        ),
    )
    .unwrap();
}

pub(super) fn placeholder_augment_correction() -> Corrections {
    fixture::corrections_from(&[(
        "placeholder.toml",
        &fixture::correction_between(
            "augment",
            PLACEHOLDER_AUGMENT,
            "description",
            CorrectionValue::Text(placeholder_augment_description("?")),
            CorrectionValue::Text(placeholder_augment_description(WIKI_DROPS_LINE.strip_prefix("Drops in: ").unwrap())),
        )
        .cited(
            "Maetrim's description gives no drop locations; the wiki page lists them.",
            "https://ddowiki.com/page/Item:Lunar_Gem_of_Evocation_(Heroic)",
            "2026-10-18",
        ),
    )])
    .unwrap()
}

pub(super) struct ImportWorld {
    pub(super) scratch: tempfile::TempDir,
    pub(super) options: DdobuilderImportOptions,
}

impl ImportWorld {
    pub(super) fn new(corrections: Corrections) -> Self {
        Self::with_wiki(corrections, WikiOverrides::default())
    }

    pub(super) fn with_wiki(corrections: Corrections, wiki: WikiOverrides) -> Self {
        Self::with_sources(fixture::groupings(), corrections, wiki, |_| {})
    }

    pub(super) fn with_placeholder_augment() -> Self {
        Self::with_sources(
            fixture::groupings(),
            placeholder_augment_correction(),
            WikiOverrides::default(),
            |previous_dir| {
                write_placeholder_augment(previous_dir, 1, "?");
                let icons = previous_dir.join("AugmentImages");
                std::fs::create_dir_all(&icons).unwrap();
                std::fs::copy(
                    input_file(
                        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data"),
                        "icons/augments/HistoryBookWhite.png",
                    ),
                    icons.join("HistoryBookWhite.png"),
                )
                .unwrap();
            },
        )
    }

    pub(super) fn with_sources(
        groupings: &ddo_etl::groupings::Groupings,
        corrections: Corrections,
        wiki: WikiOverrides,
        add_to_previous: impl FnOnce(&Path),
    ) -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let previous_dir = scratch.path().join("previous");
        let source_dir = scratch.path().join("new");
        let data_dir = scratch.path().join("data");
        copy_tree(&fixture_root().join("ba7e18e/DataFiles"), &previous_dir);
        add_to_previous(&previous_dir);
        copy_tree(&previous_dir, &source_dir);
        copy_tree(&fixture_root().join("d1350a0c/DataFiles"), &source_dir);
        let mut db = Connection::open_in_memory().unwrap();
        build::build_database(
            groupings,
            &previous_dir,
            &wiki,
            &corrections,
            &mut db,
            &DatasetVersion { upstream_sha: PREVIOUS_SHA.into(), built_at: "2026-10-17T00:00:00Z".into() },
        )
        .unwrap();
        tree::export_ddobuilder_tree(&db, &previous_dir, &data_dir).unwrap();
        Self {
            scratch,
            options: DdobuilderImportOptions {
                known_amounts: "tests/fixtures/known_amounts/import.toml".into(),
                source_dir,
                previous_dir,
                data_dir,
                previous_sha: Some(PREVIOUS_SHA.into()),
                sha: Some(NEW_SHA.into()),
            },
        }
    }

    pub(super) fn database(&self) -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        tree::build_from_data(&self.options.data_dir, &mut db).unwrap();
        db
    }

    pub(super) fn edit(&self, sql: &str) {
        let db = self.database();
        db.execute_batch(sql).unwrap();
        tree::rederive_data_build_tables(&db).unwrap();
        tree::export_database(&db, &self.options.data_dir).unwrap();
        ddo_etl::icons::place_enhancement_icons_beside_trees(&self.options.data_dir).unwrap();
    }

    pub(super) fn cost(&self, internal_name: &str) -> String {
        self.database()
            .query_row("SELECT cost_per_rank FROM enhancements WHERE internal_name = ?1", [internal_name], |row| {
                row.get(0)
            })
            .unwrap()
    }

    pub(super) fn bytes(&self) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        walkdir::WalkDir::new(&self.options.data_dir)
            .into_iter()
            .map(Result::unwrap)
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| {
                (
                    entry.path().strip_prefix(&self.options.data_dir).unwrap().to_path_buf(),
                    std::fs::read(entry.path()).unwrap(),
                )
            })
            .collect()
    }
}

pub(super) fn cli(world: &ImportWorld) -> std::process::Command {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_ddo-etl"));
    command
        .arg("import-ddobuilder")
        .arg("--known-amounts")
        .arg(&world.options.known_amounts)
        .arg("--previous")
        .arg(&world.options.previous_dir)
        .arg("--source")
        .arg(&world.options.source_dir)
        .arg("--data")
        .arg(&world.options.data_dir)
        .arg("--previous-sha")
        .arg(world.options.previous_sha.as_ref().unwrap())
        .arg("--sha")
        .arg(world.options.sha.as_ref().unwrap());
    command
}
