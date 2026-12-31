mod augments;
pub(crate) use augments::insert_augment_socket_grants;
mod bonus_types;
mod buffs;
mod characters;
mod corrections;
pub use corrections::CorrectionNotes;
pub(crate) use corrections::{data_correction_value, line_bonuses_by_owner, SocketOptionTargets};
pub(crate) use corrections::{AmountTarget, CorrectionNote, LineAmount};
mod drop_text;
pub(crate) mod effect_vocabulary;
mod effects;
pub(crate) use effects::{amount_count, delete_unowned_effect, validate_templates};
mod items;
pub(crate) use items::{
    filter_imported_rune_arm_sockets, remove_low_level_rune_arm_extra_slots, unreferenced_socket_type_deletion,
    weapon_damage_text,
};
mod modifiers;
pub use modifiers::{stat_links_at_routed_types, StatLinkRoute};
mod quest_series;
mod sets;
mod socket_option_sets;
pub(crate) use socket_option_sets::delete_socket_option_set;
pub(crate) use socket_option_sets::SocketOptionList;
pub use socket_option_sets::{ExistingSocketOptionSets, CARRIERLESS_SOCKET_OPTION_SETS};
mod trees_spells;
mod vendors_and_events;
mod wiki;
mod wiki_previous;

use crate::corrections::{Correction, Corrections};
use crate::map::augment_slot::AugmentSlotType;
use crate::map::buff::BuffResolver;
use crate::map::drop_location::{names_saga, reward_giver_name, segment_head};
use crate::map::effect::EffectResolver;
use crate::map::effect_map::EffectTargetQualifiers;
use crate::map::legacy_drop_source::LegacyDropSources;
use crate::map::source_alias::SourceAliases;
use crate::problems::{record_owner_problems, record_problem, reject_problems};
use crate::wiki::WikiOverrides;
use crate::xml::challenges::{self, Challenge};
use crate::xml::items::parse_item_file;
use crate::xml::quests::Quest;
use crate::xml::{classes, clickies, item_buffs, patrons, quests, spells};
use anyhow::{ensure, Context, Result};
use bonus_types::{BonusOrigin, UntypedBonusCorrections};
use ddo_model::enums::{BonusType, CorrectionKind, FeatSource, ModifierSource};
use ddo_model::{seeds, DatasetVersion, SCHEMA_VERSION};
use drop_text::DropTextLinker;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum XmlOwner {
    Item(PathBuf, usize),
    Option(PathBuf, usize, usize, usize),
    Feat(PathBuf, usize),
    Augment(PathBuf, usize),
    Tier(PathBuf, usize, usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct BuffInputs {
    pub values: [Option<usize>; 2],
    pub effects: Vec<usize>,
    pub stat_defaults: Vec<(&'static str, i64, Option<usize>)>,
}

impl XmlOwner {
    pub fn kind(&self) -> ModifierSource {
        match self {
            Self::Item(..) => ModifierSource::Item,
            Self::Feat(..) => ModifierSource::Feat,
            Self::Augment(..) => ModifierSource::Augment,
            Self::Tier(..) => ModifierSource::SetBonusTier,
            Self::Option(..) => ModifierSource::SocketOption,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CorrectionKey {
    pub kind: String,
    pub name: String,
    pub qualifier: String,
    pub field: String,
}

impl CorrectionKey {
    pub fn from_correction(correction: &Correction) -> Self {
        Self {
            kind: correction.kind.as_str().into(),
            name: correction.name.clone(),
            qualifier: correction.qualifier(),
            field: correction.field.clone(),
        }
    }

    pub fn matches(&self, stale: &StaleCorrection) -> bool {
        self.kind == stale.kind
            && self.name == stale.name
            && self.qualifier == stale.qualifier
            && self.field == stale.field
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Removals {
    pub(crate) owners: BTreeMap<(&'static str, i64), CorrectionKey>,
    pub(crate) sockets: BTreeMap<(i64, usize), CorrectionKey>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BuildReport {
    pub removals: Removals,
    pub correction_notes: CorrectionNotes,
    pub owner_ids: BTreeMap<XmlOwner, i64>,
    pub derived_effect_lines: Vec<DerivedEffectLines>,
    pub line_splits: Vec<DerivedEffectSplit>,
    pub held_back_effects: Vec<DerivedEffectSplit>,
    pub matched_set_tier_prose: BTreeSet<SetTierProseMatch>,
    pub written_item_count: usize,
    pub skipped_cosmetic_item_count: usize,
    pub legacy_item_count: usize,
    pub bonus_count: usize,
    pub effect_count: usize,
    pub text_only_effect_count: usize,
    pub family_buff_count: usize,
    pub effect_fallback_buff_count: usize,
    pub effect_buff_count: usize,
    pub quest_count: usize,
    pub challenge_count: usize,
    pub quest_loot_link_count: usize,
    pub drop_text_rare_link_count: usize,
    pub drop_text_wiki_quest_link_count: usize,
    pub quest_augment_loot_link_count: usize,
    pub drop_text_rare_augment_link_count: usize,
    pub pack_loot_link_count: usize,
    pub pack_augment_loot_link_count: usize,
    pub legacy_source_flagged_count: usize,
    pub augment_slot_type_count: usize,
    pub augment_count: usize,
    pub set_bonus_count: usize,
    pub filigree_count: usize,
    pub clickie_count: usize,
    pub modifier_count: usize,
    pub feat_count: usize,
    pub race_count: usize,
    pub class_count: usize,
    pub enhancement_tree_count: usize,
    pub enhancement_count: usize,
    pub skipped_duplicate_tree_count: usize,
    pub spell_count: usize,
    pub skipped_duplicate_spell_count: usize,
    pub standalone_stance_count: usize,
    pub guild_buff_count: usize,
    pub optional_buff_count: usize,
    pub sentient_gem_count: usize,
    pub wiki_quest_loot_entry_count: usize,
    pub wiki_rare_drop_count: usize,
    pub wiki_added_quest_loot_link_count: usize,
    pub wiki_loot_drop_count: usize,
    pub wiki_rare_augment_drop_count: usize,
    pub wiki_added_quest_augment_loot_link_count: usize,
    pub wiki_loot_augment_drop_count: usize,
    pub superseded_wiki_adventure_packs: Vec<SupersededWikiEntry>,
    pub wiki_quest_created_count: usize,
    pub wiki_quest_superseded_count: usize,
    pub wiki_quest_probable_duplicate_count: usize,
    pub superseded_wiki_quests: Vec<SupersededWikiEntry>,
    pub probable_duplicate_wiki_quests: Vec<ProbableDuplicateWikiEntry>,
    pub wiki_crafting_system_count: usize,
    pub wiki_crafting_recipe_count: usize,
    pub wiki_crafting_ingredient_count: usize,
    pub wiki_item_written_count: usize,
    pub wiki_item_superseded_count: usize,
    pub wiki_item_probable_duplicate_count: usize,
    pub superseded_wiki_items: Vec<SupersededWikiEntry>,
    pub probable_duplicate_wiki_items: Vec<ProbableDuplicateWikiEntry>,
    pub wiki_augment_written_count: usize,
    pub wiki_augment_superseded_count: usize,
    pub wiki_augment_probable_duplicate_count: usize,
    pub superseded_wiki_augments: Vec<SupersededWikiEntry>,
    pub probable_duplicate_wiki_augments: Vec<ProbableDuplicateWikiEntry>,
    pub wiki_quest_chain_count: usize,
    pub quest_chain_quest_link_count: usize,
    pub quest_chain_reward_count: usize,
    pub wiki_saga_count: usize,
    pub saga_quest_link_count: usize,
    pub saga_reward_count: usize,
    pub drop_text_quest_chain_reward_count: usize,
    pub drop_text_saga_reward_count: usize,
    pub drop_text_crafting_system_source_count: usize,
    pub drop_text_challenge_source_count: usize,
    pub drop_text_starter_source_count: usize,
    pub wiki_vendor_count: usize,
    pub vendor_item_count: usize,
    pub drop_text_vendor_source_count: usize,
    pub wiki_event_count: usize,
    pub event_item_count: usize,
    pub drop_text_event_source_count: usize,
    pub unresolved_source_aliases: Vec<String>,
    pub correction_applied_count: usize,
    pub correction_stale_count: usize,
    pub stale_corrections: Vec<StaleCorrection>,
    pub unmapped_effect_type_counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedEffectLines {
    pub owner_kind: String,
    pub owner_name: String,
    pub stat_names: Vec<String>,
    pub link_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedEffectSplit {
    pub source_index: usize,
    pub owner_kind: String,
    pub owner_name: String,
    pub owner_id: i64,
    pub effect_types: Vec<String>,
    pub targets: Vec<String>,
    pub stats: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SetTierProseMatch {
    pub set_name: String,
    pub equipped_count: i64,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupersededWikiEntry {
    pub name: String,
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleCorrection {
    pub qualifier: String,
    pub kind: String,
    pub name: String,
    pub field: String,
    pub cause: StaleCorrectionCause,
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaleCorrectionCause {
    ValueChanged { expected_value: String, maetrim_value: String },
    ValuesDisagree { expected_value: String, maetrim_values: Vec<String> },
    RenameDoneUpstream { new_name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbableDuplicateWikiEntry {
    pub name: String,
    pub maetrim_name: String,
}

pub fn build_database(
    groupings: &crate::groupings::Groupings,
    data_files_dir: &Path,
    wiki_overrides: &WikiOverrides,
    corrections: &Corrections,
    db: &mut Connection,
    dataset_version: &DatasetVersion,
) -> Result<BuildReport> {
    build_with_wiki_references(
        groupings,
        data_files_dir,
        wiki_overrides,
        corrections,
        db,
        dataset_version,
        WikiBuildOptions::default(),
    )
}

pub fn build_previous_database(
    groupings: &crate::groupings::Groupings,
    data_files_dir: &Path,
    wiki_overrides: &WikiOverrides,
    corrections: &Corrections,
    db: &mut Connection,
    dataset_version: &DatasetVersion,
) -> Result<BuildReport> {
    build_with_wiki_references(
        groupings,
        data_files_dir,
        wiki_overrides,
        corrections,
        db,
        dataset_version,
        WikiBuildOptions { is_previous: true, ..Default::default() },
    )
}

const UNWRITABLE_ENTRIES: &str = "entries of his files that cannot be written";

fn upstream_file_name(data_files_dir: &Path, path: &Path) -> String {
    path.strip_prefix(data_files_dir).unwrap_or(path).display().to_string()
}

fn record_file_problems(problems: &mut Vec<String>, file_name: &str, mut in_file: Vec<String>, written: Result<()>) {
    record_problem(&mut in_file, written);
    record_owner_problems(problems, file_name, in_file);
}

fn parsed_files<Parsed>(
    data_files_dir: &Path,
    paths: impl IntoIterator<Item = PathBuf>,
    parse: impl Fn(&Path) -> Result<Parsed>,
) -> Result<Vec<(PathBuf, Parsed)>> {
    let mut problems = Vec::new();
    let mut parsed_files = Vec::new();
    for path in paths {
        let parsed = parse(&path).with_context(|| upstream_file_name(data_files_dir, &path));
        if let Some(parsed) = record_problem(&mut problems, parsed) {
            parsed_files.push((path, parsed));
        }
    }
    reject_problems("files of his that cannot be read", &problems)?;
    Ok(parsed_files)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct WikiBuildOptions {
    pub(crate) is_previous: bool,
    pub(crate) defer_rune_arm_slots: bool,
}

pub(crate) struct XmlVocabulary {
    pub(crate) definitions: Vec<(String, item_buffs::ItemBuffDefinition)>,
    pub(crate) item_buff_definitions: HashMap<String, item_buffs::ItemBuffDefinition>,
    pub(crate) parsed_spells: Vec<spells::Spell>,
    pub(crate) buff_resolver: BuffResolver,
    pub(crate) effect_resolver: EffectResolver,
}

pub(crate) fn xml_vocabulary(data_files_dir: &Path) -> Result<XmlVocabulary> {
    let definitions = item_buffs::definitions_in_file_order(&data_files_dir.join("ItemBuffs.xml"))?;
    let item_buff_definitions = definitions.iter().cloned().collect();
    let class_paths = files_with_extension(&data_files_dir.join("Classes"), "xml")?;
    let class_names = parsed_files(data_files_dir, class_paths, |path| classes::parse(path).map(|class| class.name))?
        .into_iter()
        .map(|(_, name)| name)
        .collect::<Vec<_>>();
    let parsed_spells = if data_files_dir.join("Spells.xml").is_file() {
        spells::parse(&data_files_dir.join("Spells.xml"))?
    } else {
        Vec::new()
    };
    let qualifiers = EffectTargetQualifiers::from_vocabularies(class_names, &parsed_spells);
    let buff_resolver = BuffResolver::from_definitions(&item_buff_definitions).with_qualifiers(qualifiers.clone());
    let effect_resolver = EffectResolver::new().with_qualifiers(qualifiers);

    Ok(XmlVocabulary { definitions, item_buff_definitions, parsed_spells, buff_resolver, effect_resolver })
}

pub(crate) fn build_with_wiki_references(
    groupings: &crate::groupings::Groupings,
    data_files_dir: &Path,
    wiki_overrides: &WikiOverrides,
    corrections: &Corrections,
    db: &mut Connection,
    dataset_version: &DatasetVersion,
    options: WikiBuildOptions,
) -> Result<BuildReport> {
    crate::tree::reject_invalid_xml_identity_catalog()?;
    let is_previous = options.is_previous;
    let existing_socket_option_sets = &wiki_overrides.socket_option_sets;
    let mut previous_wiki = wiki_overrides.clone();
    db.execute_batch(ddo_model::ddl()).context("applying DDL")?;
    seeds::insert_all(db).context("inserting seed tables")?;

    let XmlVocabulary { definitions: _, item_buff_definitions, parsed_spells, buff_resolver, effect_resolver } =
        xml_vocabulary(data_files_dir)?;
    let parsed_quests = quests::parse(&data_files_dir.join("Quests.xml"))?;
    let parsed_patrons = patrons::parse(&data_files_dir.join("Patrons.xml"))?;
    let challenges_path = data_files_dir.join("Challenges.xml");
    let parsed_challenges = if challenges_path.is_file() { challenges::parse(&challenges_path)? } else { Vec::new() };
    let parsed_clickies = clickies::parse(&data_files_dir.join("ItemClickies.xml"))?;
    let source_aliases = SourceAliases::embedded()?;

    let transaction = db.transaction()?;
    let mut report = BuildReport::default();
    effects::insert_triggers(&transaction, &item_buff_definitions)?;
    let mut effects = effects::EffectCache::new(&transaction, groupings);
    effects.write_aliases()?;
    let stat_type_definitions = crate::map::effect_map::EFFECT_MAP.stat_type_effect_definitions(groupings)?;
    for definition in crate::map::effect_map::EFFECT_MAP.item_named_definitions(groupings)? {
        effects.ensure_indexed_effect(definition)?;
    }

    transaction.execute("DELETE FROM schema_version", [])?;
    transaction.execute("INSERT INTO schema_version (version) VALUES (?1)", params![SCHEMA_VERSION])?;
    transaction.execute("DELETE FROM dataset_version", [])?;
    transaction.execute(
        "INSERT INTO dataset_version (upstream_sha, built_at) VALUES (?1, ?2)",
        params![dataset_version.upstream_sha, dataset_version.built_at],
    )?;

    for patron in &parsed_patrons {
        transaction.execute(
            "INSERT INTO patrons (name, slug) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING",
            params![patron.name.trim(), crate::tree::xml_entity_slug("patrons", patron.name.trim(), None)],
        )?;
    }
    report.quest_count = write_quests(&transaction, &parsed_quests, &source_aliases)?;
    report.challenge_count = write_challenges(&transaction, &parsed_challenges, &source_aliases)?;
    let overlay_references = wiki::OverlayReferences::default();
    overlay_references.capture_renames(&transaction, corrections)?;
    wiki::write_wiki_adventure_packs(&transaction, &overlay_references, &wiki_overrides.adventure_packs, &mut report)?;
    if is_previous {
        wiki_previous::omit_unresolved_previous_facts(&transaction, &overlay_references, &mut previous_wiki, true)?;
    }
    let wiki_overrides = &previous_wiki;
    corrections::apply_quest_corrections(&transaction, corrections, options, &mut report)?;
    wiki::write_wiki_quests(&transaction, &overlay_references, &wiki_overrides.quests, &mut report)?;
    quest_series::write_wiki_quest_series(&transaction, &overlay_references, wiki_overrides, &mut report)?;
    crate::tree::insert_xml_vendor_currencies(&transaction)?;
    wiki::write_wiki_crafting_systems(&transaction, wiki_overrides)?;
    vendors_and_events::write_wiki_vendors_and_events(&transaction, wiki_overrides, &mut report)?;
    let drop_text_linker =
        DropTextLinker::from_written_tables(&transaction, &LegacyDropSources::embedded()?, &source_aliases)?;
    report.unresolved_source_aliases = drop_text_linker.unresolved_alias_texts().to_vec();

    let tree_paths = files_with_extension(&data_files_dir.join("EnhancementTrees"), "xml")?
        .into_iter()
        .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(".tree.xml")));
    let parsed_trees = parsed_files(data_files_dir, tree_paths, crate::xml::trees::parse)?;
    let mut enhancement_name_counts = HashMap::<String, usize>::new();
    let mut counted_trees = HashSet::new();
    for (_, tree) in &parsed_trees {
        if counted_trees.insert(&tree.name) {
            for enhancement in &tree.enhancements {
                *enhancement_name_counts.entry(enhancement.internal_name.clone()).or_default() += 1;
            }
        }
    }

    let mut writer = TableWriter {
        transaction: &transaction,
        overlay_references: &overlay_references,
        buff_resolver: &buff_resolver,
        effect_resolver: &effect_resolver,
        drop_text_linker: &drop_text_linker,
        untyped_bonus_corrections: UntypedBonusCorrections::from_corrections(corrections)?,
        effects,
        groupings,
        grouping_answers: HashSet::new(),
        deferred_augment_splits: HashMap::new(),
        derived_effect_lines: Vec::new(),
        line_splits: Vec::new(),
        line_corrections: corrections.entries.iter().filter(|correction| correction.field == "lines").collect(),
        applied_link_corrections: Vec::new(),
        observed_bonus_corrections: Vec::new(),
        correction_notes: CorrectionNotes::default(),
        bonus_additions: corrections
            .entries
            .iter()
            .filter(|correction| correction.kind.corrects_a_bonus() && correction.field == "add")
            .collect(),
        bonus_link_corrections: corrections
            .entries
            .iter()
            .filter(|correction| {
                correction.kind.corrects_a_bonus() && matches!(correction.field.as_str(), "value" | "bonus_type")
            })
            .collect(),
        socket_option_targets: None,
        existing_socket_option_sets,
        socket_option_name_corrections: corrections
            .entries
            .iter()
            .filter(|correction| correction.kind == CorrectionKind::SocketOption && correction.field == "name")
            .collect(),
        held_back_effects: Vec::new(),
        matched_set_tier_prose: BTreeSet::new(),
        written: WrittenRows::default(),
        socket_label_corrections: corrections
            .entries
            .iter()
            .filter(|correction| correction.kind == CorrectionKind::SocketLabel && correction.field == "name")
            .flat_map(|correction| correction.upstream_names().into_iter().map(move |spelling| (spelling, correction)))
            .collect(),
        applied_socket_label_corrections: Vec::new(),
        socket_relabels: corrections
            .entries
            .iter()
            .filter(|correction| correction.kind == CorrectionKind::ItemSocket && correction.field == "label")
            .collect(),
        retired_socket_removals: corrections
            .entries
            .iter()
            .filter(|correction| {
                correction.kind == CorrectionKind::ItemSocket
                    && correction.field == "remove"
                    && correction
                        .socket
                        .as_ref()
                        .is_some_and(|label| wiki_overrides.retired_socket_labels.contains(label))
            })
            .collect(),
        applied_item_socket_corrections: Vec::new(),
        bonus_removal_corrections: corrections
            .entries
            .iter()
            .filter(|correction| correction.kind.corrects_a_bonus() && correction.field == "remove")
            .collect(),
        augment_description_corrections: corrections
            .entries
            .iter()
            .filter(|correction| correction.kind == CorrectionKind::Augment && correction.field == "description")
            .fold(HashMap::new(), |mut by_name, correction| {
                by_name.entry(correction.name.as_str()).or_default().push(correction);
                by_name
            }),
        pending_set_item_links: Vec::new(),
        pending_set_augment_links: Vec::new(),
        pending_set_option_links: Vec::new(),
        pending_socket_options: Vec::new(),
        pending_derived_effects: Vec::new(),
        pending_effect_links: Vec::new(),
    };
    writer.insert_per_item_slot_types(&wiki_overrides.per_item_slot_types)?;

    let file_name = |path: &Path| upstream_file_name(data_files_dir, path);
    let mut problems = Vec::new();
    let mut in_file = Vec::new();
    let written = writer.write_standard_feats(&data_files_dir.join("Feats.xml"), &mut in_file, &mut report);
    record_file_problems(&mut problems, "Feats.xml", in_file, written);
    for path in files_with_extension(&data_files_dir.join("Races"), "xml")? {
        let mut in_file = Vec::new();
        let written = writer.write_race_file(&path, &mut in_file, &mut report);
        record_file_problems(&mut problems, &file_name(&path), in_file, written);
    }
    for path in files_with_extension(&data_files_dir.join("Classes"), "xml")? {
        let mut in_file = Vec::new();
        let written = writer.write_class_file(&path, &mut in_file, &mut report);
        record_file_problems(&mut problems, &file_name(&path), in_file, written);
    }
    reject_problems(UNWRITABLE_ENTRIES, &problems)?;
    writer.link_base_classes()?;
    for (path, tree) in &parsed_trees {
        let mut in_file = Vec::new();
        let written = writer.write_tree(tree, &enhancement_name_counts, &mut in_file, &mut report);
        record_file_problems(&mut problems, &file_name(path), in_file, written);
    }
    writer.write_spells(&parsed_spells, &mut problems, &mut report);

    for clickie in &parsed_clickies {
        let written =
            writer.write_clickie(clickie).with_context(|| format!("ItemClickies.xml: clickie {:?}", clickie.name));
        record_problem(&mut problems, written);
    }
    reject_problems(UNWRITABLE_ENTRIES, &problems)?;
    report.clickie_count = writer.written.clickie_ids_by_name.len();

    let drop_location_corrections: HashMap<_, _> = corrections
        .entries
        .iter()
        .filter(|correction| correction.kind == CorrectionKind::Item && correction.field == "drop_location")
        .map(|correction| (correction.name.as_str(), correction))
        .collect();
    let mut applied_drop_location_corrections = Vec::new();
    let item_paths = files_with_extension(&data_files_dir.join("Items"), "item")?;
    let parsed_items = parsed_files(data_files_dir, item_paths, parse_item_file)?;
    for (path, item_file) in &parsed_items {
        for item in &item_file.items {
            let prepared = writer.prepare_item_socket_types(item).with_context(|| file_name(path));
            record_problem(&mut problems, prepared);
        }
    }
    reject_problems(UNWRITABLE_ENTRIES, &problems)?;
    overlay_references.capture_renames(&transaction, corrections)?;
    writer.apply_socket_label_corrections()?;
    for (path, item_file) in &parsed_items {
        for item in &item_file.items {
            let mut drop_location = item.drop_location.as_deref();
            if let Some(correction) = drop_location_corrections.get(item.name.trim()) {
                let source = correction.from.as_text().context("drop-location correction source must be text")?;
                if drop_location == Some(source) {
                    drop_location =
                        Some(correction.to.as_text().context("drop-location correction target must be text")?);
                    applied_drop_location_corrections.push(*correction);
                }
            }
            let written = writer.write_item(item, drop_location, &mut report, path).with_context(|| file_name(path));
            record_problem(&mut problems, written);
        }
    }
    reject_problems(UNWRITABLE_ENTRIES, &problems)?;
    overlay_references.capture_renames(&transaction, corrections)?;
    writer.write_socket_option_sets(&wiki_overrides.socket_option_sets, &overlay_references, &mut report)?;
    if corrections.entries.iter().any(Correction::targets_socket_option) {
        let mut targets = SocketOptionTargets::from_database(&transaction)?;
        targets.include_upstream_names(corrections);
        writer.socket_option_targets = Some(targets);
    }
    for path in files_with_extension(&data_files_dir.join("Augments"), "xml")? {
        let mut in_file = Vec::new();
        let written = writer.write_augments_file(&path, &mut in_file, &mut report);
        record_file_problems(&mut problems, &file_name(&path), in_file, written);
    }
    let mut in_file = Vec::new();
    let written = writer.write_set_bonus_file(&data_files_dir.join("SetBonuses.xml"), false, &mut in_file, &mut report);
    record_file_problems(&mut problems, "SetBonuses.xml", in_file, written);
    for path in files_with_extension(&data_files_dir.join("FiligreeSets"), "xml")? {
        let mut in_file = Vec::new();
        let written = writer.write_set_bonus_file(&path, true, &mut in_file, &mut report);
        record_file_problems(&mut problems, &file_name(&path), in_file, written);
    }
    reject_problems(UNWRITABLE_ENTRIES, &problems)?;
    writer.link_pending_derived_effects()?;
    writer.write_pending_effect_links()?;
    overlay_references.capture_renames(&transaction, corrections)?;
    if is_previous {
        wiki_previous::omit_unresolved_previous_facts(&transaction, &overlay_references, &mut previous_wiki, false)?;
    }
    let wiki_overrides = &previous_wiki;
    writer.write_wiki_items(&wiki_overrides.items, &mut report)?;
    writer.write_wiki_augments(&wiki_overrides.augments, &mut report)?;
    writer.link_pending_set_members()?;
    writer.write_sentient_gems(&data_files_dir.join("Sentient.gems.xml"), &mut report)?;
    writer.link_spell_references()?;
    writer.write_standalone_stances(&data_files_dir.join("Stances.xml"), &mut report)?;
    writer.write_guild_buffs(&data_files_dir.join("GuildBuffs.xml"), &mut report)?;
    writer.write_optional_buffs(&data_files_dir.join("SelfAndPartyBuffs.xml"), &mut report)?;
    let mut corrections_applied_while_writing = writer.untyped_bonus_corrections.applied_corrections();
    corrections_applied_while_writing.extend(applied_drop_location_corrections);
    corrections_applied_while_writing.extend(&writer.applied_socket_label_corrections);
    corrections_applied_while_writing.extend(&writer.applied_item_socket_corrections);
    corrections_applied_while_writing.extend(&writer.applied_link_corrections);
    corrections::record_observed_corrections(
        &transaction,
        corrections_applied_while_writing
            .iter()
            .flat_map(|correction| {
                if correction.kind == CorrectionKind::SocketLabel {
                    correction
                        .upstream_names()
                        .into_iter()
                        .map(|name| (*correction, crate::corrections::CorrectionValue::Text(name.to_string())))
                        .collect::<Vec<_>>()
                } else {
                    vec![(*correction, correction.from.clone())]
                }
            })
            .chain(writer.observed_bonus_corrections.iter().cloned()),
        &mut report,
    )?;
    corrections_applied_while_writing
        .extend(writer.observed_bonus_corrections.iter().map(|(correction, _)| *correction));
    report.correction_notes = std::mem::take(&mut writer.correction_notes);
    corrections::apply_non_quest_corrections(
        &transaction,
        &mut writer.effects,
        corrections,
        &corrections_applied_while_writing,
        &corrections::CorrectionContext {
            set_tier_descriptions_by_id: &writer.written.set_tier_descriptions_by_id,
            buff_resolver: &buff_resolver,
            groupings,
            grouping_answers: &writer.grouping_answers,
            socket_options: writer.socket_option_targets.as_ref(),
        },
        options,
        &mut report,
    )?;
    writer.write_stat_type_effects(&stat_type_definitions)?;
    corrections::record_final_set_names(&transaction)?;
    writer.effects.write_missing_linked_stat_templates()?;
    let overrides = wiki::apply_wiki_overrides(
        &transaction,
        &overlay_references,
        wiki_overrides,
        &mut writer.effects,
        &mut report,
        is_previous,
    );
    record_problem(&mut problems, overrides);
    let rewards =
        quest_series::write_wiki_quest_series_rewards(&transaction, &overlay_references, wiki_overrides, &mut report);
    record_problem(&mut problems, rewards);
    let listed_items = vendors_and_events::write_wiki_vendor_and_event_items(
        &transaction,
        &overlay_references,
        wiki_overrides,
        &mut report,
    );
    record_problem(&mut problems, listed_items);
    reject_problems("groups of wiki facts that do not fit", &problems)?;
    if !options.defer_rune_arm_slots {
        filter_imported_rune_arm_sockets(&transaction, &BTreeMap::new())?;
    }
    socket_option_sets::remove_unreferenced_carrierless_sets(&transaction, &mut writer.effects)?;
    for owner in ddo_model::enums::EffectOwner::ALL {
        let (table, owner_column) = owner.table();
        remove_duplicate_effect_links(&transaction, table, owner_column)?;
    }
    remove_duplicate_modifiers(&transaction)?;
    for (table, owners) in [("effect_bonuses", "effect_id"), ("modifiers", "source_kind, source_id")] {
        compact_sort_orders(&transaction, table, owners)?;
    }
    effects::insert_tier_groups(&writer.effects, &crate::map::effect_map::EFFECT_MAP.tier_groups)?;
    effect_vocabulary::insert_effect_vocabulary(&transaction)?;
    effect_vocabulary::write_effect_home_types(&transaction, groupings)?;
    report.legacy_item_count =
        transaction.query_row("SELECT COUNT(*) FROM items WHERE is_legacy", [], |r| r.get::<_, i64>(0))? as usize;
    report.bonus_count =
        transaction.query_row("SELECT COUNT(*) FROM effect_bonuses", [], |r| r.get::<_, i64>(0))? as usize;
    report.effect_count = transaction.query_row("SELECT COUNT(*) FROM effects", [], |r| r.get::<_, i64>(0))? as usize;
    report.text_only_effect_count = transaction.query_row(
        "SELECT COUNT(*) FROM effects WHERE is_stat = 0 AND NOT EXISTS (SELECT 1 FROM effect_bonuses s WHERE s.effect_id = effects.id)",
        [],
        |r| r.get::<_, i64>(0),
    )? as usize;
    report.augment_slot_type_count =
        transaction.query_row("SELECT COUNT(*) FROM augment_slot_types", [], |r| r.get::<_, i64>(0))? as usize;
    report.set_bonus_count = writer.written.set_bonus_ids_by_name.len();
    report.modifier_count =
        transaction.query_row("SELECT COUNT(*) FROM modifiers", [], |row| row.get::<_, i64>(0))? as usize;
    report.unmapped_effect_type_counts = effect_resolver.unmapped_type_counts();
    for table in ["item_materials", "triggers", "weapon_proficiencies"] {
        transaction.execute_batch(&format!(
            "WITH positions AS (SELECT id, ROW_NUMBER() OVER (ORDER BY name) - 1 AS position FROM {table})
             UPDATE {table} SET sort_order = (SELECT position FROM positions WHERE positions.id = {table}.id)"
        ))?;
    }
    crate::tree::reject_row_ids_outside_their_provenance_range(&transaction)?;
    let annotations = crate::tree::EntityAnnotations::from_xml_inputs(&transaction, &writer.written.xml_identity_rows)?;
    crate::tree::assign_xml_entity_slugs(&transaction, &annotations)?;
    corrections::record_built_item_effect_values(&transaction)?;
    crate::tree::store_xml_annotations(&transaction, &annotations)?;
    crate::loot_sources::reject_missing_source_references(&transaction)?;
    report.derived_effect_lines = std::mem::take(&mut writer.derived_effect_lines);
    report.line_splits = std::mem::take(&mut writer.line_splits);
    report.held_back_effects = std::mem::take(&mut writer.held_back_effects);
    report.matched_set_tier_prose = std::mem::take(&mut writer.matched_set_tier_prose);
    transaction.commit()?;
    Ok(report)
}

fn compact_sort_orders(transaction: &Transaction<'_>, table: &str, owners: &str) -> Result<()> {
    let partition = if owners.is_empty() { String::new() } else { format!("PARTITION BY {owners} ") };
    transaction.execute_batch(&format!(
        "WITH ranks AS (
            SELECT rowid AS row_id, ROW_NUMBER() OVER ({partition}ORDER BY sort_order, rowid) - 1 AS position
              FROM {table}
         )
         UPDATE {table} SET sort_order = (SELECT position FROM ranks WHERE ranks.row_id = {table}.rowid)"
    ))?;
    Ok(())
}

fn remove_duplicate_effect_links(
    transaction: &rusqlite::Transaction<'_>,
    table: &str,
    owner_column: &str,
) -> Result<()> {
    let equipment_scope =
        if table == ddo_model::enums::EffectOwner::CraftingRecipeGroup.table().0 { ", equipment_slot_id" } else { "" };
    transaction.execute_batch(&format!(
        "DELETE FROM {table} WHERE rowid IN (
            SELECT rowid FROM (
                SELECT rowid, ROW_NUMBER() OVER (
                    PARTITION BY {owner_column}, effect_id, bonus_type_id, value, value2{equipment_scope}
                    ORDER BY sort_order, rowid
                ) AS duplicate_number FROM {table}
            ) WHERE duplicate_number > 1
        );
        UPDATE {table} SET sort_order = -sort_order - 1;
        WITH ordered AS (
            SELECT rowid, ROW_NUMBER() OVER (
                PARTITION BY {owner_column} ORDER BY sort_order DESC, rowid
            ) - 1 AS position FROM {table}
        )
        UPDATE {table} SET sort_order = (SELECT position FROM ordered WHERE ordered.rowid = {table}.rowid);"
    ))?;
    Ok(())
}

fn remove_duplicate_modifiers(transaction: &Transaction<'_>) -> Result<()> {
    let mut columns_query = transaction.prepare("PRAGMA table_info(modifiers)")?;
    let columns = columns_query.query_map([], |row| row.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let key_columns =
        columns.into_iter().filter(|column| !matches!(column.as_str(), "id" | "sort_order")).collect::<Vec<_>>();
    let grouped_ids = transaction
        .prepare(&format!(
            "SELECT GROUP_CONCAT(id) FROM modifiers GROUP BY {} HAVING COUNT(*) > 1",
            key_columns.join(", ")
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for group in grouped_ids {
        let mut ids = group.split(',').map(str::parse::<i64>).collect::<std::result::Result<Vec<_>, _>>()?;
        ids.sort_unstable();
        let mut seen_requirements = Vec::new();
        for id in ids {
            let requirements = transaction
                .prepare(
                    "SELECT group_kind, group_index, sort_order, req_type, items, value
                       FROM requirements WHERE owner_kind = 'modifier' AND owner_id = ?1
                      ORDER BY group_index, sort_order",
                )?
                .query_map([id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if seen_requirements.contains(&requirements) {
                transaction
                    .execute("DELETE FROM requirements WHERE owner_kind = 'modifier' AND owner_id = ?1", [id])?;
                transaction.execute("DELETE FROM modifiers WHERE id = ?1", [id])?;
            } else {
                seen_requirements.push(requirements);
            }
        }
    }
    transaction.execute_batch(
        "WITH ordered AS (
            SELECT id, ROW_NUMBER() OVER (PARTITION BY source_kind, source_id ORDER BY sort_order, id) - 1 AS position
              FROM modifiers
        )
        UPDATE modifiers SET sort_order = (SELECT position FROM ordered WHERE ordered.id = modifiers.id);",
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlinkedRewardGiver {
    pub name: String,
    pub is_saga: bool,
    pub item_count: usize,
}

pub fn unlinked_reward_givers(db: &Connection) -> Result<Vec<UnlinkedRewardGiver>> {
    let drop_text_linker =
        DropTextLinker::from_written_tables(db, &LegacyDropSources::embedded()?, &SourceAliases::embedded()?)?;
    let drop_texts = maetrim_item_drop_texts_with_minimum_levels(db)?;
    let mut item_counts_by_reward_giver: BTreeMap<(bool, String), usize> = BTreeMap::new();
    for (drop_text, item_minimum_level) in &drop_texts {
        let mut reward_givers_in_item: Vec<(bool, String)> = drop_text_linker
            .unlinked_reward_segments(drop_text, *item_minimum_level)
            .into_iter()
            .filter_map(|segment| reward_giver_name(segment).map(|name| (names_saga(segment), name)))
            .collect();
        reward_givers_in_item.sort();
        reward_givers_in_item.dedup();
        for reward_giver in reward_givers_in_item {
            *item_counts_by_reward_giver.entry(reward_giver).or_default() += 1;
        }
    }
    Ok(item_counts_by_reward_giver
        .into_iter()
        .map(|((is_saga, name), item_count)| UnlinkedRewardGiver { name, is_saga, item_count })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlinkedDropSegmentHead {
    pub head: String,
    pub item_count: usize,
}

pub fn unlinked_drop_segment_heads(db: &Connection) -> Result<Vec<UnlinkedDropSegmentHead>> {
    unlinked_segment_heads(db, |segment| Some(segment.split([',', '(']).next().unwrap_or(segment).trim().to_string()))
}

pub fn unlinked_trade_segment_heads(db: &Connection) -> Result<Vec<UnlinkedDropSegmentHead>> {
    unlinked_segment_heads(db, |segment| {
        let lowercase_segment = segment.to_lowercase();
        if !TRADE_MARKERS.iter().any(|marker| lowercase_segment.contains(marker)) {
            return None;
        }
        let head = segment_head(segment);
        Some(head.split(" sells ").next().unwrap_or(head).trim().to_string())
    })
}

const TRADE_MARKERS: [&str; 4] = ["turn in", "sells", "exchange", "trade"];

fn unlinked_segment_heads(
    db: &Connection,
    head_of_segment: impl Fn(&str) -> Option<String>,
) -> Result<Vec<UnlinkedDropSegmentHead>> {
    let drop_text_linker =
        DropTextLinker::from_written_tables(db, &LegacyDropSources::embedded()?, &SourceAliases::embedded()?)?;
    let mut item_counts_by_head: BTreeMap<String, usize> = BTreeMap::new();
    for (drop_text, item_minimum_level) in &maetrim_item_drop_texts_with_minimum_levels(db)? {
        let mut heads_in_item: Vec<String> = drop_text_linker
            .unlinked_segments(drop_text, *item_minimum_level)
            .into_iter()
            .filter_map(&head_of_segment)
            .filter(|head| !head.is_empty())
            .collect();
        heads_in_item.sort();
        heads_in_item.dedup();
        for head in heads_in_item {
            *item_counts_by_head.entry(head).or_default() += 1;
        }
    }
    let mut unlinked_heads: Vec<UnlinkedDropSegmentHead> = item_counts_by_head
        .into_iter()
        .map(|(head, item_count)| UnlinkedDropSegmentHead { head, item_count })
        .collect();
    unlinked_heads.sort_by(|a, b| b.item_count.cmp(&a.item_count).then_with(|| a.head.cmp(&b.head)));
    Ok(unlinked_heads)
}

fn maetrim_item_drop_texts_with_minimum_levels(db: &Connection) -> Result<Vec<(String, Option<i64>)>> {
    let mut statement = db.prepare(
        "SELECT drop_location, minimum_level FROM items WHERE provenance = ?1 AND drop_location IS NOT NULL ORDER BY id",
    )?;
    let drop_texts = statement
        .query_map(params![ddo_model::enums::Provenance::Maetrim.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(drop_texts)
}

pub(crate) fn files_with_extension(dir: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("listing {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == extension))
        .collect();
    paths.sort();
    Ok(paths)
}

fn ensure_adventure_pack(
    transaction: &Transaction,
    pack_name: Option<&str>,
    source_aliases: &SourceAliases,
) -> Result<Option<i64>> {
    let Some(pack_name) = pack_name else {
        return Ok(None);
    };
    let pack_name = source_aliases.pack_name(pack_name);
    transaction.execute(
        "INSERT INTO adventure_packs (name, is_free_to_play, slug) VALUES (?1, ?2, ?3) ON CONFLICT(name) DO NOTHING",
        params![
            pack_name,
            pack_name == "Free to Play",
            crate::tree::xml_entity_slug("adventure_packs", pack_name, None)
        ],
    )?;
    Ok(Some(transaction.query_row("SELECT id FROM adventure_packs WHERE name = ?1", params![pack_name], |r| r.get(0))?))
}

fn patron_id(transaction: &Transaction, patron_name: Option<&str>) -> Result<Option<i64>> {
    match patron_name {
        Some(name) => Ok(transaction
            .query_row("SELECT id FROM patrons WHERE name = ?1", params![name], |r| r.get(0))
            .optional()?),
        None => Ok(None),
    }
}

fn write_quests(transaction: &Transaction, quests: &[Quest], source_aliases: &SourceAliases) -> Result<usize> {
    for quest in quests {
        transaction.execute(
            "INSERT INTO quests (name, pack_id, patron_id, level, epic_level, favor, is_raid, epic_name, difficulties, slug) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT(name) DO NOTHING",
            params![quest.name, ensure_adventure_pack(transaction, quest.adventure_pack.as_deref(), source_aliases)?, patron_id(transaction, quest.patron.as_deref())?, quest.levels.first(), quest.levels.get(1), quest.favor, quest.is_raid, quest.epic_name, serde_json::to_string(&quest.difficulties.iter().map(|d| d.as_str()).collect::<Vec<_>>())?, crate::tree::xml_entity_slug("quests", &quest.name, None)],
        )?;
    }
    Ok(quests.len())
}

fn write_challenges(
    transaction: &Transaction,
    challenges: &[Challenge],
    source_aliases: &SourceAliases,
) -> Result<usize> {
    let mut inserted_count = 0;
    for challenge in challenges {
        inserted_count += transaction.execute(
            "INSERT INTO quests (name, pack_id, patron_id, level, max_level, is_challenge, slug) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6) ON CONFLICT(name) DO NOTHING",
            params![challenge.name, ensure_adventure_pack(transaction, challenge.adventure_pack.as_deref(), source_aliases)?, patron_id(transaction, challenge.patron.as_deref())?, challenge.level_range.first(), challenge.level_range.get(1), crate::tree::xml_entity_slug("quests", &challenge.name, None)],
        )?;
    }
    Ok(inserted_count)
}

type FeatKey = (String, FeatSource, Option<i64>);

#[derive(Default)]
pub(crate) struct WrittenRows {
    xml_identity_rows: crate::tree::XmlIdentityRows,
    material_ids_by_name: HashMap<String, i64>,
    augment_slot_type_ids_by_label: HashMap<String, i64>,
    augment_slot_labels_by_slug: HashMap<String, String>,
    augment_slugs: HashSet<String>,
    clickie_ids_by_name: HashMap<String, i64>,
    set_bonus_ids_by_name: HashMap<String, i64>,
    feat_ids_by_key: HashMap<FeatKey, i64>,
    set_tier_descriptions_by_id: HashMap<i64, String>,
    written_effect_defaults: HashSet<(i64, Option<i64>, Option<i64>)>,
}

pub(crate) struct PendingDerivedEffects {
    owner_kind: effects::EffectOwner,
    owner_id: i64,
    owner_name: String,
    family: Option<String>,
    source: PendingEffectSource,
}

pub(crate) enum PendingEffectSource {
    Effects { effects: Vec<crate::xml::effect::Effect>, option_name: Option<String> },
    SetTier(crate::xml::set_bonuses::SetBonusTier),
}

pub(crate) struct TableWriter<'a> {
    transaction: &'a Transaction<'a>,
    overlay_references: &'a wiki::OverlayReferences,
    buff_resolver: &'a BuffResolver,
    effect_resolver: &'a EffectResolver,
    drop_text_linker: &'a DropTextLinker,
    untyped_bonus_corrections: UntypedBonusCorrections<'a>,
    effects: effects::EffectCache<'a>,
    groupings: &'a crate::groupings::Groupings,
    grouping_answers: HashSet<i64>,
    deferred_augment_splits: HashMap<i64, &'static crate::line_exceptions::DeferredAugmentSplit>,
    derived_effect_lines: Vec<DerivedEffectLines>,
    line_splits: Vec<DerivedEffectSplit>,
    line_corrections: Vec<&'a Correction>,
    applied_link_corrections: Vec<&'a Correction>,
    correction_notes: CorrectionNotes,
    observed_bonus_corrections: Vec<(&'a Correction, crate::corrections::CorrectionValue)>,
    bonus_additions: Vec<&'a Correction>,
    bonus_link_corrections: Vec<&'a Correction>,
    socket_option_targets: Option<SocketOptionTargets>,
    existing_socket_option_sets: &'a ExistingSocketOptionSets,
    socket_option_name_corrections: Vec<&'a Correction>,
    held_back_effects: Vec<DerivedEffectSplit>,
    matched_set_tier_prose: BTreeSet<SetTierProseMatch>,
    written: WrittenRows,
    socket_label_corrections: HashMap<&'a str, &'a Correction>,
    applied_socket_label_corrections: Vec<&'a Correction>,
    socket_relabels: Vec<&'a Correction>,
    retired_socket_removals: Vec<&'a Correction>,
    applied_item_socket_corrections: Vec<&'a Correction>,
    bonus_removal_corrections: Vec<&'a Correction>,
    augment_description_corrections: HashMap<&'a str, Vec<&'a Correction>>,
    pending_set_item_links: Vec<(i64, String)>,
    pending_set_augment_links: Vec<(i64, String)>,
    pending_set_option_links: Vec<(i64, String)>,
    pending_socket_options: Vec<SocketOptionList<crate::xml::items::AugmentSlotOption>>,
    pending_derived_effects: Vec<PendingDerivedEffects>,
    pending_effect_links: Vec<modifiers::PendingEffectLinks>,
}

impl TableWriter<'_> {
    fn insert_per_item_slot_types(&mut self, slot_types: &[crate::wiki::PerItemSlotType]) -> Result<()> {
        for declared in slot_types {
            let slot_type = &declared.slot_type;
            self.transaction.execute(
                "INSERT INTO augment_slot_types(label,family,variant,qualifier,slug) VALUES (?1,?2,?3,?4,?5)",
                params![slot_type.label, slot_type.family, slot_type.variant, slot_type.qualifier, declared.slug],
            )?;
            let id = self.transaction.last_insert_rowid();
            self.written.augment_slot_type_ids_by_label.insert(slot_type.label.clone(), id);
            self.written.augment_slot_labels_by_slug.insert(declared.slug.clone(), slot_type.label.clone());
        }
        Ok(())
    }

    fn bonus_type_of(&mut self, bonus_origin: &BonusOrigin, bonus_type: Option<BonusType>) -> Result<BonusType> {
        match bonus_type {
            Some(bonus_type) => Ok(bonus_type),
            None => self.untyped_bonus_corrections.bonus_type_for(bonus_origin),
        }
    }

    fn ensure_material(&mut self, name: &str) -> Result<i64> {
        if let Some(id) = self.written.material_ids_by_name.get(name) {
            return Ok(*id);
        }
        self.transaction.execute("INSERT INTO item_materials (name) VALUES (?1)", params![name])?;
        let id = self.transaction.last_insert_rowid();
        self.written.material_ids_by_name.insert(name.to_string(), id);
        Ok(id)
    }

    fn ensure_augment_slot_type(&mut self, upstream_name: &str) -> Result<i64> {
        let slot_type = AugmentSlotType::parse(upstream_name);
        if let Some(id) = self.written.augment_slot_type_ids_by_label.get(&slot_type.label) {
            return Ok(*id);
        }
        let identity = crate::tree::slug(&slot_type.label);
        if let Some(existing_label) = self.written.augment_slot_labels_by_slug.get(&identity).cloned() {
            let correction = [slot_type.label.as_str(), existing_label.as_str()].into_iter()
                .filter_map(|label| self.socket_label_corrections.get(label).copied())
                .find(|correction| {
                    let spellings = correction.upstream_names();
                    let renames_between_them = correction
                        .to
                        .as_text()
                        .is_some_and(|target| target == slot_type.label || target == existing_label);
                    let merges_both = spellings.contains(&slot_type.label.as_str())
                        && spellings.contains(&existing_label.as_str());
                    renames_between_them || merges_both
                })
                .with_context(|| format!("socket labels {existing_label:?} and {:?} share slug {identity:?} without a correction joining them", slot_type.label))?;
            ensure!(
                correction.upstream_names().len() <= 2,
                "socket labels {existing_label:?} and {:?} share slug {identity:?}; {} merges more than those two",
                slot_type.label,
                correction.label()
            );
            let target = correction.to.as_text().context("a socket label rename has a target")?;
            ensure!(!correction.upstream_names().contains(&target), "socket label correction must change the label");
            let id = self.written.augment_slot_type_ids_by_label[&existing_label];
            if target != existing_label && target != slot_type.label {
                self.written.augment_slot_type_ids_by_label.insert(slot_type.label, id);
                return Ok(id);
            }
            if existing_label != target {
                corrections::rename_socket_label(self.transaction, id, target)?;
            }
            self.written.augment_slot_labels_by_slug.insert(identity, target.to_string());
            self.written.augment_slot_type_ids_by_label.insert(slot_type.label, id);
            self.applied_socket_label_corrections.push(correction);
            return Ok(id);
        }
        self.transaction.execute(
            "INSERT INTO augment_slot_types (label, family, variant, qualifier, slug) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                slot_type.label,
                slot_type.family,
                slot_type.variant,
                slot_type.qualifier,
                crate::tree::xml_entity_slug("augment_slot_types", &slot_type.label, None)
            ],
        )?;
        let id = self.transaction.last_insert_rowid();
        self.written.augment_slot_labels_by_slug.insert(identity, slot_type.label.clone());
        self.written.augment_slot_type_ids_by_label.insert(slot_type.label, id);
        Ok(id)
    }

    fn write_clickie(&mut self, clickie: &clickies::Clickie) -> Result<()> {
        let name = clickie.name.trim();
        self.transaction.execute(
            "INSERT INTO clickies (name, description, icon, school, slug) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(name) DO NOTHING",
            params![
                name,
                trimmed_non_empty(clickie.description.as_deref()),
                trimmed_non_empty(clickie.icon.as_deref()),
                trimmed_non_empty(clickie.school.as_deref()),
                crate::tree::xml_entity_slug("clickies", name, None)
            ],
        )?;
        let id: i64 =
            self.transaction.query_row("SELECT id FROM clickies WHERE name = ?1", params![name], |r| r.get(0))?;
        if self.written.clickie_ids_by_name.insert(name.to_string(), id).is_none() {
            self.write_modifiers(ModifierSource::Clickie, id, &clickie.effects)?;
        }
        Ok(())
    }
}

pub(crate) fn trimmed_non_empty(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|s| !s.is_empty())
}

pub(crate) fn joined_non_empty(parts: &[String], separator: &str) -> Option<String> {
    let non_empty_parts: Vec<&str> = parts.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if non_empty_parts.is_empty() {
        None
    } else {
        Some(non_empty_parts.join(separator))
    }
}

pub(crate) fn json_number_array(numbers: &[f64]) -> Option<String> {
    if numbers.is_empty() {
        return None;
    }
    let formatted_numbers: Vec<String> =
        numbers.iter().map(|v| if v.fract() == 0.0 { format!("{}", *v as i64) } else { v.to_string() }).collect();
    Some(format!("[{}]", formatted_numbers.join(",")))
}

pub(crate) fn json_string_array(strings: &[String]) -> Option<String> {
    if strings.is_empty() {
        None
    } else {
        serde_json::to_string(strings).ok()
    }
}

#[cfg(test)]
mod duplicate_effect_link_tests {
    use rusqlite::Connection;

    #[test]
    fn recipe_group_lines_with_different_equipment_scopes_remain_distinct() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE crafting_recipe_group_effects (
            recipe_group_id INTEGER NOT NULL, effect_id INTEGER NOT NULL, bonus_type_id INTEGER,
            value REAL, value2 REAL, sort_order INTEGER NOT NULL, equipment_slot_id INTEGER,
            PRIMARY KEY (recipe_group_id, sort_order));
            INSERT INTO crafting_recipe_group_effects VALUES (1,10,1,10,NULL,0,1),(1,10,1,10,NULL,1,2),(1,10,1,10,NULL,2,1),
                (2,10,1,10,NULL,0,NULL),(2,10,1,10,NULL,1,NULL);",
        )
        .unwrap();
        let transaction = db.transaction().unwrap();
        super::remove_duplicate_effect_links(&transaction, "crafting_recipe_group_effects", "recipe_group_id").unwrap();
        transaction.commit().unwrap();
        let rows = db
            .prepare(
                "SELECT recipe_group_id,equipment_slot_id,sort_order FROM crafting_recipe_group_effects ORDER BY recipe_group_id,sort_order",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, i64>(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows, [(1, Some(1), 0), (1, Some(2), 1), (2, None, 0)]);
    }

    #[test]
    fn identical_links_are_removed_and_remaining_order_is_contiguous() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE item_effects (
                item_id INTEGER NOT NULL,
                effect_id INTEGER NOT NULL,
                bonus_type_id INTEGER,
                value INTEGER,
                value2 INTEGER,
                sort_order INTEGER NOT NULL,
                PRIMARY KEY (item_id, sort_order)
            );
            INSERT INTO item_effects VALUES (1, 10, NULL, NULL, NULL, 0);
            INSERT INTO item_effects VALUES (1, 11, NULL, NULL, NULL, 1);
            INSERT INTO item_effects VALUES (1, 10, NULL, NULL, NULL, 2);
            INSERT INTO item_effects VALUES (2, 10, NULL, NULL, NULL, 0);",
        )
        .unwrap();
        let transaction = db.transaction().unwrap();
        super::remove_duplicate_effect_links(&transaction, "item_effects", "item_id").unwrap();
        transaction.commit().unwrap();
        let mut query =
            db.prepare("SELECT item_id, effect_id, sort_order FROM item_effects ORDER BY item_id, sort_order").unwrap();
        let rows = query
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows, vec![(1, 10, 0), (1, 11, 1), (2, 10, 0)]);
    }
}

#[cfg(test)]
mod duplicate_modifier_tests {
    use rusqlite::Connection;

    #[test]
    fn equal_modifiers_and_requirements_collapse_but_distinct_requirements_remain() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE modifiers (
                id INTEGER PRIMARY KEY,
                source_kind TEXT NOT NULL,
                source_id INTEGER NOT NULL,
                sort_order INTEGER NOT NULL,
                effect_type TEXT NOT NULL
            );
            CREATE TABLE requirements (
                owner_kind TEXT NOT NULL,
                owner_id INTEGER NOT NULL,
                group_kind TEXT NOT NULL,
                group_index INTEGER NOT NULL,
                sort_order INTEGER NOT NULL,
                req_type TEXT NOT NULL,
                items TEXT,
                value TEXT
            );
            INSERT INTO modifiers VALUES (1, 'item', 10, 0, 'Strength');
            INSERT INTO modifiers VALUES (2, 'item', 10, 1, 'Strength');
            INSERT INTO modifiers VALUES (3, 'item', 10, 2, 'Strength');
            INSERT INTO requirements VALUES ('modifier', 3, 'all', 0, 0, 'Stance', '[\"Power Attack\"]', NULL);",
        )
        .unwrap();
        let transaction = db.transaction().unwrap();
        super::remove_duplicate_modifiers(&transaction).unwrap();
        transaction.commit().unwrap();
        let ids = db
            .prepare("SELECT id, sort_order FROM modifiers ORDER BY sort_order")
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(ids, vec![(1, 0), (3, 1)]);
        let requirement_count: i64 = db.query_row("SELECT COUNT(*) FROM requirements", [], |row| row.get(0)).unwrap();
        assert_eq!(requirement_count, 1);
    }
}

#[cfg(test)]
mod compact_sort_order_tests {
    use rusqlite::Connection;

    #[test]
    fn gaps_compact_within_each_owner_without_reordering_rows() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE effect_bonuses (effect_id INTEGER, name TEXT, sort_order INTEGER);
             INSERT INTO effect_bonuses VALUES (1, 'first', 0), (1, 'second', 6), (2, 'other', 4);",
        )
        .unwrap();
        let transaction = db.transaction().unwrap();
        super::compact_sort_orders(&transaction, "effect_bonuses", "effect_id").unwrap();
        transaction.commit().unwrap();
        let rows = db
            .prepare("SELECT effect_id, name, sort_order FROM effect_bonuses ORDER BY effect_id, sort_order")
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows, vec![(1, "first".to_string(), 0), (1, "second".to_string(), 1), (2, "other".to_string(), 0)]);
    }
}
