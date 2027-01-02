use super::*;

pub fn data_file_bytes(root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|entry| match entry {
            Ok(entry)
                if entry.file_type().is_file()
                    && entry.path().extension().is_some_and(|extension| extension == "toml") =>
            {
                Some(Ok(entry))
            }
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .map(|entry| {
            let entry = entry?;
            Ok((entry.path().strip_prefix(root)?.to_path_buf(), std::fs::read(entry.path())?))
        })
        .collect()
}

pub(super) const NOTE_KINDS_BY_TABLE: &[(&str, &[&str])] = &[
    ("items", &["item", "item_bonus", "item_effect", "item_socket"]),
    ("socket_option_sets", &["socket_option_bonus", "socket_option"]),
    ("augments", &["augment", "augment_bonus"]),
    ("quests", &["quest"]),
    ("set_bonuses", &["set_bonus", "set_tier", "set_tier_bonus"]),
    ("effects", &["effect", "effect_damage"]),
    ("feats", &["feat", "feat_bonus"]),
    ("races", &["race"]),
    ("classes", &["class"]),
    ("adventure_packs", &["adventure_pack"]),
    ("patrons", &["patron"]),
    ("augment_slot_types", &["socket_label"]),
    ("enhancements", &["enhancement"]),
    ("enhancement_trees", &["enhancement_tree"]),
    ("clickies", &["clickie"]),
    ("optional_buffs", &["optional_buff"]),
    ("filigrees", &["filigree"]),
    ("spells", &["spell"]),
];

pub(super) struct CorrectionNote {
    pub(super) ddobuilder_correction: DdobuilderCorrection,
    pub(super) name: String,
    applied: serde_json::Value,
}

pub(crate) struct CorrectionNoteIndex {
    rows: BTreeMap<(String, String), Vec<CorrectionNote>>,
    renames: BTreeMap<(String, String), Vec<String>>,
}

impl CorrectionNoteIndex {
    pub(crate) fn from_database(db: &Connection) -> Result<Self> {
        let mut rows: BTreeMap<(String, String), Vec<CorrectionNote>> = BTreeMap::new();
        let set_slugs = db
            .prepare("SELECT slug FROM socket_option_sets")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<std::collections::BTreeSet<_>>>()?;

        let mut renames: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        let mut select = db.prepare(&format!(
            "SELECT {} FROM corrections ORDER BY id",
            super::annotations::AppliedCorrection::select_columns()
        ))?;
        for correction in select.query_map([], super::annotations::AppliedCorrection::from_row)? {
            let super::annotations::AppliedCorrection {
                kind,
                name,
                field,
                from_value: upstream_json,
                reason,
                source,
                read,
                qualifier,
                to_value: applied_json,
                answered_amounts,
            } = correction?;
            if matches!(kind.as_str(), "socket_option" | "socket_option_bonus") {
                ensure!(set_slugs.contains(&name), "orphan socket-option correction names absent set slug {name:?}");
            }
            let upstream_value: serde_json::Value = serde_json::from_str(&upstream_json)?;
            let upstream = if upstream_value.is_null() {
                None
            } else if field == "is_legacy" {
                Some(serde_json::Value::Bool(upstream_value.as_i64() == Some(1)))
            } else {
                Some(upstream_value)
            };
            let applied: serde_json::Value = serde_json::from_str(&applied_json)?;
            if field == "name"
                && kind != "socket_option"
                && !super::correction_notes::is_selection_rename(&field, &qualifier)
            {
                if let Some(new_name) = applied.as_str() {
                    if new_name != name {
                        renames.entry((kind.clone(), new_name.to_string())).or_default().push(name.clone());
                    }
                }
            }
            let ddobuilder_correction = DdobuilderCorrection {
                kind: ddo_model::enums::CorrectionKind::parse(&kind).context("unknown stored correction kind")?,
                original_name: None,
                added_as_name: (kind == "item_effect" && field == "add" && applied.is_string()).then_some(true),
                field,
                upstream,
                reason,
                source,
                read,
                qualifier,
                answered_amounts: serde_json::from_str(&answered_amounts)?,
            };
            rows.entry((kind, name.clone())).or_default().push(CorrectionNote { ddobuilder_correction, name, applied });
        }
        Ok(Self { rows, renames })
    }

    pub(super) fn for_entity(&self, table: &str, name: &str) -> Vec<DdobuilderCorrection> {
        self.notes_for_owner(table, name)
            .into_iter()
            .filter(|note| {
                !note.qualifier.starts_with("selection ")
                    && !note.qualifier.starts_with("stance ")
                    && !note.qualifier.starts_with("dc ")
            })
            .collect()
    }

    pub(super) fn selection_renames(&self, table: &str, owner_name: &str) -> BTreeMap<String, String> {
        self.corrections_for_owner(table, owner_name)
            .into_iter()
            .filter_map(|row| {
                let note = &row.ddobuilder_correction;
                if !super::correction_notes::is_selection_rename(&note.field, &note.qualifier) {
                    return None;
                }
                row.applied.as_str().map(|name| {
                    (note.qualifier.clone(), super::correction_notes::named_row_qualifier(&[("selection", name)]))
                })
            })
            .collect::<BTreeMap<_, _>>()
    }

    pub(super) fn for_named_child(
        &self,
        table: &str,
        owner_name: &str,
        keys: &[(&str, &str)],
    ) -> Vec<DdobuilderCorrection> {
        let qualifier = super::correction_notes::named_row_qualifier(keys);
        let renamed_qualifiers = self.selection_renames(table, owner_name);
        self.notes_for_owner(table, owner_name)
            .into_iter()
            .filter(|note| {
                super::correction_notes::renamed_qualifier(
                    &note.qualifier,
                    renamed_qualifiers.iter().map(|(before, after)| (before.as_str(), after.as_str())),
                ) == qualifier
            })
            .map(|mut note| {
                note.qualifier.clear();
                note
            })
            .collect()
    }

    pub(crate) fn owner_addresses(&self, table: &str, name: &str) -> Vec<(String, String)> {
        let kinds = NOTE_KINDS_BY_TABLE
            .iter()
            .find(|(owner_table, _)| *owner_table == table)
            .map_or(&[][..], |(_, kinds)| *kinds);
        let mut source_names = vec![name.to_string()];
        if let Some(rename_kind) = kinds.first() {
            source_names
                .extend(self.renames.get(&(rename_kind.to_string(), name.to_string())).into_iter().flatten().cloned());
        }
        kinds
            .iter()
            .flat_map(|kind| source_names.iter().map(move |source| ((*kind).to_string(), source.clone())))
            .collect()
    }

    pub(super) fn corrections_for_owner(&self, table: &str, name: &str) -> Vec<&CorrectionNote> {
        self.owner_addresses(table, name).into_iter().filter_map(|address| self.rows.get(&address)).flatten().collect()
    }

    fn notes_for_owner(&self, table: &str, name: &str) -> Vec<DdobuilderCorrection> {
        self.corrections_for_owner(table, name)
            .into_iter()
            .map(|row| {
                let mut note = row.ddobuilder_correction.clone();
                note.original_name = (row.name != name
                    && (note.field != "name"
                        || super::correction_notes::is_selection_rename(&note.field, &note.qualifier)))
                .then(|| row.name.clone());
                note.added_as_name = (note.kind == ddo_model::enums::CorrectionKind::ItemEffect
                    && note.field == "add"
                    && row.applied.is_string())
                .then_some(true);
                note
            })
            .collect()
    }
}

pub fn annotated_entities(db: &Connection) -> Result<BTreeSet<(String, i64)>> {
    let mut owners = BTreeSet::new();
    for &table in super::OWNER_ANNOTATION_TABLES {
        let mut select = db.prepare(&format!("SELECT DISTINCT owner_kind, owner_id FROM {table}"))?;
        for owner in select.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))? {
            owners.insert(owner?);
        }
    }
    let notes = CorrectionNoteIndex::from_database(db)?;
    for (table, _) in NOTE_KINDS_BY_TABLE {
        let name_column = match *table {
            "augment_slot_types" => "label",
            "socket_option_sets" => "slug",
            _ => "name",
        };
        let mut select = db.prepare(&format!("SELECT id, {name_column} FROM {table}"))?;
        for entity in select.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))? {
            let (id, name) = entity?;
            if !notes.notes_for_owner(table, &name).is_empty() {
                owners.insert(((*table).to_string(), id));
            }
        }
    }
    let mut select = db.prepare(
        "SELECT s.id, s.name, e.name FROM enhancement_selections s JOIN enhancements e ON e.id = s.enhancement_id",
    )?;
    for selection in
        select.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?
    {
        let (id, name, enhancement) = selection?;
        if !notes.for_named_child("enhancements", &enhancement, &[("selection", &name)]).is_empty() {
            owners.insert(("enhancement_selections".to_string(), id));
        }
    }
    Ok(owners)
}

#[cfg(test)]
pub(super) fn correction_notes(db: &Connection, table: &str, name: &str) -> Result<Vec<DdobuilderCorrection>> {
    Ok(CorrectionNoteIndex::from_database(db)?.for_entity(table, name))
}

pub(super) fn write_data_file(path: &Path, text: &str) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("data file has no parent")?)?;
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

pub(crate) fn typed_file_text<T: serde::Serialize>(file: &T) -> Result<String> {
    escape_trailing_space_multiline_literals(&toml::to_string_pretty(file)?)
}

#[derive(Deserialize)]
struct LiteralText {
    value: String,
}

pub(super) fn escape_trailing_space_multiline_literals(contents: &str) -> Result<String> {
    if !contents.lines().any(|line| line.ends_with([' ', '\t'])) {
        return Ok(contents.to_string());
    }
    let lines = contents.lines().collect::<Vec<_>>();
    let mut output = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let Some((field, first_literal_line)) = line.split_once(" = ") else {
            output.push(line.to_string());
            index += 1;
            continue;
        };
        if !first_literal_line.starts_with("\"\"\"") {
            output.push(line.to_string());
            index += 1;
            continue;
        }
        let mut literal = first_literal_line.to_string();
        let mut ending_index = index;
        let source_text = loop {
            if let Ok(parsed) = toml::from_str::<LiteralText>(&format!("value = {literal}")) {
                break parsed.value;
            }
            ending_index += 1;
            ensure!(ending_index < lines.len(), "multiline TOML literal has no closing quote");
            literal.push('\n');
            literal.push_str(lines[ending_index]);
        };
        if lines[index..=ending_index].iter().any(|line| line.ends_with([' ', '\t'])) {
            output.push(format!("{field} = {}", serde_json::to_string(&source_text)?));
        } else {
            output.extend(lines[index..=ending_index].iter().map(|line| (*line).to_string()));
        }
        index = ending_index + 1;
    }
    let mut result = output.join("\n");
    if contents.ends_with('\n') {
        result.push('\n');
    }
    ensure!(!result.lines().any(|line| line.ends_with([' ', '\t'])), "generated TOML still has trailing whitespace");
    Ok(result)
}

pub fn export_ddobuilder_tree(db: &Connection, data_files_dir: &Path, root: &Path) -> Result<DatasetFileReport> {
    let report = export_database(db, root)?;
    crate::icons::export_icons(data_files_dir, &root.join("icons"))?;
    let icon_report = crate::icons::complete_referenced_icons(root)?;
    let mut image_problems = Vec::new();
    if !icon_report.missing_icon_uses.is_empty() {
        image_problems.push(format!("missing image files: {:?}", icon_report.missing_icon_uses));
    }
    if !icon_report.unresolved_case_aliases.is_empty() {
        image_problems.push(format!(
            "icon references differ from upstream filenames; correct the references with notes: {:?}",
            icon_report.unresolved_case_aliases
        ));
    }
    crate::problems::reject_problems("kinds of image problem", &image_problems)?;
    crate::icons::place_enhancement_icons_beside_trees(root)?;
    ensure!(report.icon_actions.is_empty(), "export has HARD image layout failures");
    Ok(report)
}

pub fn export_database(db: &Connection, root: &Path) -> Result<DatasetFileReport> {
    rendered_export(db)?.write_to(root)
}

pub(crate) struct RenderedExport {
    pub(crate) contents_by_path: FileTexts,
    report: DatasetFileReport,
}

impl RenderedExport {
    fn write_to(mut self, root: &Path) -> Result<DatasetFileReport> {
        let obsolete = obsolete_export_paths(root, &self.contents_by_path)?;
        for (relative, contents) in self.contents_by_path {
            let path = root.join(&relative);
            write_data_file(&path, &contents)?;
            if !schemas::in_generated_folder(&relative) {
                bump_file_count(&mut self.report, &path, root);
            }
        }
        obsolete.remove()?;
        self.report.icon_actions = crate::icons::enhancement_icon_actions(root)?;
        Ok(self.report)
    }
}

pub(crate) fn rendered_export(db: &Connection) -> Result<RenderedExport> {
    let upstream =
        UpstreamCommitFile::from_rows(db).context("export requires a dataset version from a completed build")?;
    let mut report = DatasetFileReport::default();
    let mut contents_by_path = BTreeMap::new();
    let mut add_file = |relative: &Path, contents: String| -> Result<()> {
        let previous = contents_by_path.insert(relative.to_path_buf(), contents);
        ensure!(previous.is_none(), "duplicate export path {}", relative.display());
        Ok(())
    };
    let mut add_toml =
        |relative: &Path, contents: &str| add_file(relative, escape_trailing_space_multiline_literals(contents)?);
    let annotations = annotations::EntityAnnotations::from_database(db)?;
    let notes = CorrectionNoteIndex::from_database(db)?;
    let layout = ExportLayout::from_database(db)?;
    report.layout_warnings.extend(layout.warnings.iter().cloned());
    let mut sources = sources::sources_by_owner(db)?;
    let mut modifiers = modifier_rows_by_owner(db)?;
    for (id, file) in kinds::ItemFile::all_from_rows(db, &annotations, &notes, &mut sources, &mut modifiers)? {
        let relative = layout.path("items", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::AugmentFile::all_from_rows(db, &annotations, &notes, &mut sources, &mut modifiers)? {
        let relative = layout.path("augments", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::SetFile::all_from_rows(db, &annotations, &notes, &mut modifiers)? {
        let relative = layout.path("set_bonuses", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::QuestFile::all_from_rows(db, &annotations, &notes)? {
        let relative = layout.path("quests", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::EffectFile::all_from_rows(db, &annotations, &notes)? {
        let relative = layout.path("effects", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::StatFile::all_from_rows(db, &annotations, &notes)? {
        let relative = layout.path("effects", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::StatGroupFile::all_from_rows(db, &annotations)? {
        let relative = layout.path("effects", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in
        kinds::QuestSeriesFile::all_from_rows(db, &annotations, "quest_chains", "quest_chain_quests", "chain_id")?
    {
        let relative = layout.path("quest_chains", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::QuestSeriesFile::all_from_rows(db, &annotations, "sagas", "saga_quests", "saga_id")? {
        let relative = layout.path("sagas", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::PackFile::all_from_rows(db, &annotations, &notes)? {
        let relative = layout.path("adventure_packs", id)?;
        add_toml(relative, &toml::to_string_pretty(&file)?)?;
    }
    for (id, file) in kinds::PatronFile::all_from_rows(db, &annotations, &notes)? {
        let relative = layout.path("patrons", id)?;
        add_toml(relative, &toml::to_string_pretty(&file)?)?;
    }
    for (id, file) in kinds::EffectTierFile::all_from_rows(db, &annotations)? {
        let relative = layout.path("effect_tier_groups", id)?;
        add_toml(relative, &toml::to_string_pretty(&file)?)?;
    }
    for (id, file) in kinds::EventFile::all_from_rows(db, &annotations)? {
        let relative = layout.path("events", id)?;
        add_toml(relative, &toml::to_string_pretty(&file)?)?;
    }
    for (id, file) in kinds::VendorFile::all_from_rows(db, &annotations)? {
        let relative = layout.path("vendors", id)?;
        add_toml(relative, &toml::to_string_pretty(&file)?)?;
    }
    for (id, file) in kinds::RaceFile::all_from_rows(db, &annotations)? {
        let relative = layout.path("races", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::ClassFile::all_from_rows(db, &annotations)? {
        let relative = layout.path("classes", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::CraftingSystemFile::all_from_rows(db, &annotations, &mut modifiers)? {
        let relative = layout.path("crafting_systems", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    for (id, file) in kinds::SocketOptionSetFile::all_from_rows(db, &annotations, &notes, &mut modifiers)? {
        add_toml(layout.path("socket_option_sets", id)?, &typed_file_text(&file)?)?;
    }
    for (id, file) in kinds::ItemListFile::all_from_rows(db, &annotations)? {
        add_toml(layout.path("item_lists", id)?, &typed_file_text(&file)?)?;
    }
    for (id, file) in kinds::ItemRuleFile::all_from_rows(db, &annotations)? {
        add_toml(layout.path("item_rules", id)?, &typed_file_text(&file)?)?;
    }
    for (id, file) in kinds::CraftingIngredientFile::all_from_rows(db, &annotations)? {
        add_toml(layout.path("crafting_ingredients", id)?, &typed_file_text(&file)?)?;
    }
    for (id, file) in kinds::EnhancementTreeFile::all_from_rows(db, &annotations, &notes, &mut modifiers)? {
        let relative = layout.path("enhancement_trees", id)?;
        add_toml(relative, &file.file_text()?)?;
    }
    let mut groups = BTreeMap::<PathBuf, kinds::SpellListFile>::new();
    for (id, file) in kinds::SpellListFile::all_from_rows(db, &annotations, &notes, &mut modifiers)? {
        groups
            .entry(layout.path("spells", id)?.to_path_buf())
            .or_insert_with(|| kinds::SpellListFile { row: Vec::new() })
            .row
            .push(file);
    }
    for (relative, mut file) in groups {
        file.row.sort_by_key(|row| row.name.clone());
        add_toml(&relative, &typed_file_text(&file)?)?;
    }
    let mut groups = BTreeMap::<PathBuf, kinds::FeatCategoryFile>::new();
    for (id, file) in kinds::FeatCategoryFile::all_from_rows(db, &annotations, &notes, &mut modifiers)? {
        groups
            .entry(layout.path("feats", id)?.to_path_buf())
            .or_insert_with(|| kinds::FeatCategoryFile { row: Vec::new() })
            .row
            .push(file);
    }
    for (relative, mut file) in groups {
        file.row.sort_by_key(|row| (row.name.clone(), row.variant.clone()));
        add_toml(&relative, &typed_file_text(&file)?)?;
    }
    let mut groups = BTreeMap::<PathBuf, kinds::FiligreeSetFile>::new();
    for (id, file) in kinds::FiligreeSetFile::all_from_rows(db, &annotations, &mut modifiers, &notes)? {
        groups
            .entry(layout.path("filigrees", id)?.to_path_buf())
            .or_insert_with(|| kinds::FiligreeSetFile { row: Vec::new() })
            .row
            .push(file);
    }
    for (relative, mut file) in groups {
        file.row.sort_by_key(|row| row.name.clone());
        add_toml(&relative, &typed_file_text(&file)?)?;
    }
    let file = kinds::StancesFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("stances")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::ClickiesFile::from_rows(db, &annotations, &mut modifiers, &notes)?;
    add_toml(fixed_data_file("clickies")?, &typed_file_text(&file)?)?;
    let file = kinds::GuildBuffsFile::from_rows(db, &annotations, &mut modifiers)?;
    add_toml(fixed_data_file("guild_buffs")?, &typed_file_text(&file)?)?;
    let file = kinds::OptionalBuffsFile::from_rows(db, &annotations, &mut modifiers, &notes)?;
    add_toml(fixed_data_file("optional_buffs")?, &typed_file_text(&file)?)?;
    let file = kinds::BonusTypesFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("bonus_types")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::ItemMaterialsFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("item_materials")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::TriggersFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("triggers")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::WeaponProficienciesFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("weapon_proficiencies")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::EquipmentSlotsFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("equipment_slots")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::DamageTypesFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("damage_types")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::WeaponTypesFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("weapon_types")?, &toml::to_string_pretty(&file)?)?;
    let redirects = kinds::RedirectsFile::from_rows(db)?;
    add_toml(fixed_data_file("redirects")?, &toml::to_string_pretty(&redirects)?)?;
    let file = kinds::ExcludedItemsFile::from_rows(db)?;
    add_toml(fixed_data_file("excluded_items")?, &toml::to_string_pretty(&file)?)?;
    let file = kinds::KnownHandInsFile::from_rows(db)?;
    add_toml(fixed_data_file("known_hand_ins")?, &toml::to_string_pretty(&file)?)?;
    for (id, file) in kinds::SentientGemFile::all_from_rows(db, &annotations)? {
        add_toml(layout.path("sentient_gems", id)?, &typed_file_text(&file)?)?;
    }
    let file = kinds::AugmentSlotTypesFile::from_rows(db, &annotations)?;
    add_toml(fixed_data_file("augment_slot_types")?, &typed_file_text(&file)?)?;
    ensure!(sources.items.is_empty() && sources.augments.is_empty(), "sources remain without an item or augment file");
    ensure!(modifiers.is_empty(), "modifiers remain without an owner file: {:?}", modifiers.keys().collect::<Vec<_>>());
    for table in table_names(db)? {
        report.row_count +=
            db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get::<_, i64>(0))? as usize;
    }
    let currencies = kinds::VendorCurrenciesFile::from_rows(db, &annotations)?;
    let stations = kinds::CraftingStationsFile::from_rows(db, &annotations)?;
    if !stations.row.is_empty() {
        add_toml(fixed_data_file("crafting_stations")?, &typed_file_text(&stations)?)?;
    }
    add_toml(fixed_data_file("vendor_currencies")?, &toml::to_string_pretty(&currencies)?)?;
    let folders = pack_folders(db)?;
    for (pack, file) in kinds::ExceptionsFile::all_from_rows(db)? {
        add_file(&folders[&pack].join("exceptions.toml"), toml::to_string_pretty(&file)?)?;
    }
    let aliases = annotations.files.get("upstream/source-aliases.toml").context("database has no source aliases")?;
    add_file(fixed_data_file("source_aliases")?, aliases.clone())?;
    add_file(fixed_data_file("dataset_version")?, toml::to_string(&upstream)?)?;
    for (folder, files) in schemas::generated_folder_contents()? {
        for (name, contents) in files {
            add_file(&Path::new(folder).join(name), contents)?;
        }
    }
    Ok(RenderedExport { contents_by_path, report })
}

#[derive(Debug, Default)]
pub struct DataFileChanges {
    pub written: usize,
    pub removed: usize,
}

fn managed_data_files(root: &Path) -> Result<BTreeMap<PathBuf, PathBuf>> {
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(root) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let relative = entry.path().strip_prefix(root)?;
        let extension = relative.extension().and_then(|extension| extension.to_str());
        if matches!(extension, Some("toml" | "png"))
            || (extension == Some("json") && relative.parent() == Some(Path::new(".schemas")))
        {
            files.insert(relative.to_path_buf(), entry.path().to_path_buf());
        }
    }
    Ok(files)
}

pub fn replace_data_files(staging: &Path, data_dir: &Path) -> Result<DataFileChanges> {
    let staged = managed_data_files(staging)?;
    let current = managed_data_files(data_dir)?;
    let mut changes = DataFileChanges::default();
    for (relative, source) in &staged {
        let target = data_dir.join(relative);
        if current.get(relative).map(std::fs::read).transpose()? == Some(std::fs::read(source)?) {
            continue;
        }
        std::fs::create_dir_all(target.parent().context("data file has no parent")?)?;
        std::fs::copy(source, target)?;
        changes.written += 1;
    }
    for (relative, path) in current {
        if !staged.contains_key(&relative) {
            std::fs::remove_file(path)?;
            changes.removed += 1;
        }
    }
    for entry in WalkDir::new(data_dir).contents_first(true) {
        let entry = entry?;
        if entry.file_type().is_dir() && entry.path() != data_dir && std::fs::read_dir(entry.path())?.next().is_none() {
            std::fs::remove_dir(entry.path())?;
        }
    }
    Ok(changes)
}
