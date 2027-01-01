#![allow(dead_code)]

pub(crate) mod kinds;

use ddo_model::enums::EntityKind;
use utoipa::openapi::schema::{AllOfBuilder, AnyOfBuilder, Schema};
use utoipa::openapi::RefOr;
use utoipa::PartialSchema;

pub(crate) fn described_schema<T: PartialSchema>(description: &str) -> RefOr<Schema> {
    match T::schema() {
        RefOr::T(mut schema) => {
            let slot = match &mut schema {
                Schema::Array(array) => &mut array.description,
                Schema::Object(object) => &mut object.description,
                Schema::OneOf(one_of) => &mut one_of.description,
                Schema::AllOf(all_of) => &mut all_of.description,
                Schema::AnyOf(any_of) => &mut any_of.description,
                _ => return AllOfBuilder::new().item(schema).description(Some(description)).into(),
            };
            *slot = Some(description.to_string());
            RefOr::T(schema)
        }
        reference => AllOfBuilder::new().item(reference).description(Some(description)).into(),
    }
}

fn schema_spell_slots() -> RefOr<Schema> {
    utoipa::openapi::schema::ObjectBuilder::new()
        .additional_properties(Some(<Vec<i64> as PartialSchema>::schema()))
        .into()
}

pub(crate) use crate::db::EntityReference;

fn entity_reference(kinds: &[EntityKind]) -> RefOr<Schema> {
    AllOfBuilder::new()
        .item(utoipa::schema!(EntityReference))
        .extensions(Some([("x-entity-kinds", serde_json::json!(kinds))].into_iter().collect()))
        .into()
}

fn optional_reference(kinds: &[EntityKind]) -> RefOr<Schema> {
    utoipa::openapi::schema::OneOfBuilder::new()
        .item(entity_reference(kinds))
        .item(utoipa::openapi::schema::ObjectBuilder::new().schema_type(utoipa::openapi::schema::Type::Null))
        .into()
}

fn item_reference() -> RefOr<Schema> {
    entity_reference(&[EntityKind::Item])
}

fn item_references() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new().items(item_reference()).into()
}

fn pack_references() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new().items(entity_reference(&[EntityKind::AdventurePack])).into()
}

fn set_references() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new().items(entity_reference(&[EntityKind::Set])).into()
}

fn augment_reference() -> RefOr<Schema> {
    entity_reference(&[EntityKind::Augment])
}

fn slot_type_reference() -> RefOr<Schema> {
    entity_reference(&[EntityKind::AugmentSlotType])
}

fn slot_type_references() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new().items(slot_type_reference()).into()
}

fn optional_slot_type() -> RefOr<Schema> {
    optional_reference(&[EntityKind::AugmentSlotType])
}

fn socket_option_set_reference() -> RefOr<Schema> {
    entity_reference(&[EntityKind::SocketOptionSet])
}

fn crafting_system_reference() -> RefOr<Schema> {
    entity_reference(&[EntityKind::CraftingSystem])
}

fn optional_crafting_system() -> RefOr<Schema> {
    optional_reference(&[EntityKind::CraftingSystem])
}

fn optional_pack() -> RefOr<Schema> {
    optional_reference(&[EntityKind::AdventurePack])
}

fn series_pack() -> RefOr<Schema> {
    AllOfBuilder::new().item(optional_pack()).description(Some("The pack its page states.")).into()
}

fn optional_patron() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Patron])
}

fn optional_vendor() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Vendor])
}

fn optional_event() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Event])
}

fn optional_quest() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Quest])
}

fn optional_item() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Item])
}

fn optional_ingredient() -> RefOr<Schema> {
    optional_reference(&[EntityKind::CraftingIngredient])
}

fn optional_feat() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Feat])
}

fn optional_class() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Class])
}

fn optional_feat_source() -> RefOr<Schema> {
    optional_reference(&kinds::FEAT_SOURCES.iter().filter_map(|(_, kind)| *kind).collect::<Vec<_>>())
}

fn optional_set() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Set])
}

fn set_reference() -> RefOr<Schema> {
    entity_reference(&[EntityKind::Set])
}

fn effect_reference() -> RefOr<Schema> {
    entity_reference(&[EntityKind::Effect])
}

fn optional_option_set() -> RefOr<Schema> {
    optional_reference(&[EntityKind::SocketOptionSet])
}

fn optional_effect() -> RefOr<Schema> {
    optional_reference(&[EntityKind::Effect])
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectStatBonus {
    #[schema(schema_with = effect_reference)]
    pub(crate) stat: EntityReference,
    #[schema(schema_with = schema_stat_category)]
    pub(crate) stat_category: String,
    #[schema(schema_with = schema_stat_bonus_type)]
    pub(crate) bonus_type: String,
    #[schema(schema_with = schema_stat_value)]
    pub(crate) value: i64,
    pub(crate) amount_source: String,
    pub(crate) scale: f64,
    #[schema(schema_with = optional_effect)]
    pub(crate) group: Option<EntityReference>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectTierPosition {
    pub(crate) group: String,
    pub(crate) rank: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectDamage {
    pub(crate) trigger: String,
    pub(crate) damage_type: String,
    pub(crate) dice_number: i64,
    pub(crate) dice_sides: i64,
    pub(crate) dice_bonus: i64,
    pub(crate) amount_from: i64,
    pub(crate) scale: f64,
}

#[derive(utoipa::ToSchema)]
#[schema(rename_all = "snake_case")]
pub(crate) enum NoteKind {
    GameBug,
    Unverified,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct Note {
    pub(crate) kind: NoteKind,
    #[schema(required = true, schema_with = schema_note_field)]
    pub(crate) field: Option<String>,
    #[schema(required = true, schema_with = schema_note_qualifier)]
    pub(crate) qualifier: Option<String>,
    #[schema(schema_with = schema_note_text)]
    pub(crate) text: String,
    #[schema(schema_with = schema_note_intended)]
    pub(crate) intended: serde_json::Value,
    #[schema(schema_with = schema_note_assumed)]
    pub(crate) assumed: serde_json::Value,
    #[schema(schema_with = schema_note_in_game)]
    pub(crate) in_game: bool,
    #[schema(schema_with = schema_note_recorded)]
    pub(crate) recorded: String,
}

fn schema_note_field() -> RefOr<Schema> {
    described_schema::<Option<String>>("Correction field addressed by the note; null for a whole-entity question.")
}
fn schema_note_qualifier() -> RefOr<Schema> {
    described_schema::<Option<String>>("Bonus or nested target within the entity; null when unqualified.")
}
fn schema_note_text() -> RefOr<Schema> {
    described_schema::<String>("Observed game bug or open verification question.")
}
fn schema_note_intended() -> RefOr<Schema> {
    described_schema::<serde_json::Value>("Intended value for a game bug; null for an unverified note.")
}
fn schema_note_assumed() -> RefOr<Schema> {
    described_schema::<serde_json::Value>("Current assumption for an unverified note; null for a game bug.")
}
fn schema_note_in_game() -> RefOr<Schema> {
    described_schema::<bool>("Whether the game bug was observed in game; false for unverified notes.")
}
fn schema_note_recorded() -> RefOr<Schema> {
    described_schema::<String>("Game-bug observation or verification-request date, in YYYY-MM-DD form.")
}
fn schema_notes() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new()
        .items(utoipa::schema!(Note))
        .description(Some("Game-bug and unverified notes for this target, with game bugs first."))
        .into()
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectLine {
    #[schema(schema_with = schema_notes)]
    pub(crate) notes: Vec<Note>,
    #[schema(schema_with = effect_reference)]
    pub(crate) effect: EntityReference,
    #[schema(schema_with = schema_line_name)]
    pub(crate) name: String,
    #[schema(schema_with = schema_line_tier)]
    pub(crate) tier: Option<EffectTierPosition>,
    #[schema(schema_with = schema_line_verbose_name)]
    pub(crate) verbose_name: String,
    #[schema(schema_with = schema_line_description)]
    pub(crate) description: Option<String>,
    #[schema(schema_with = schema_line_value)]
    pub(crate) value: Option<i64>,
    #[schema(schema_with = schema_line_value2)]
    pub(crate) value2: Option<i64>,
    #[schema(schema_with = schema_line_bonus_type)]
    pub(crate) bonus_type: Option<String>,
    #[schema(schema_with = schema_line_bonuses)]
    pub(crate) bonuses: Vec<EffectStatBonus>,
    #[schema(schema_with = schema_line_damage)]
    pub(crate) damage: Vec<EffectDamage>,
}

fn schema_stat_category() -> RefOr<Schema> {
    described_schema::<String>("Category of the affected stat.")
}
fn schema_stat_bonus_type() -> RefOr<Schema> {
    described_schema::<String>("Fixed or linked type of this stat bonus.")
}
fn schema_stat_value() -> RefOr<Schema> {
    described_schema::<i64>("Final amount after defaults, scaling and rounding.")
}
fn schema_line_name() -> RefOr<Schema> {
    described_schema::<String>("Concise effect label, including any qualifier.")
}
fn schema_line_tier() -> RefOr<Schema> {
    described_schema::<Option<EffectTierPosition>>("Tier group and rank, if any.")
}
fn schema_line_verbose_name() -> RefOr<Schema> {
    described_schema::<String>("Rendered effect label with its displayed type and amount.")
}
fn schema_line_description() -> RefOr<Schema> {
    described_schema::<Option<String>>("Description rendered from the family template, if any.")
}
fn schema_line_value() -> RefOr<Schema> {
    described_schema::<Option<i64>>("Effective first amount from this owner, a default or a fixed bonus.")
}
fn schema_line_value2() -> RefOr<Schema> {
    described_schema::<Option<i64>>("Effective second amount from this owner or the effect default.")
}
fn schema_line_bonus_type() -> RefOr<Schema> {
    described_schema::<Option<String>>("Type supplied by the link or fixed by the effect.")
}
fn schema_line_bonuses() -> RefOr<Schema> {
    described_schema::<Vec<EffectStatBonus>>("Stat bonuses derived from this owner link.")
}
fn schema_line_damage() -> RefOr<Schema> {
    described_schema::<Vec<EffectDamage>>("Triggered damage dice granted by this effect.")
}

#[derive(utoipa::ToSchema)]
#[schema(
    description = "A source row has no identity of its own: id and slug identify the referenced source entity. Both are null for starter gear, which has no source entity. Challenge sources reference an adventure pack. loot_label is the searchable card label for how the item or augment is obtained. It is null where the card shows no label. Filters use loot_type."
)]
pub(crate) struct LootSource {
    #[schema(schema_with = optional_quest)]
    pub(crate) quest: Option<EntityReference>,
    #[schema(schema_with = optional_event)]
    pub(crate) event: Option<EntityReference>,
    pub(crate) location: Option<String>,
    #[schema(schema_with = schema_source_recipes)]
    pub(crate) recipes: Vec<CraftingRecipe>,
    #[schema(schema_with = schema_no_recipe_reason)]
    pub(crate) no_recipe_reason: Option<String>,
    pub(crate) character_level: Option<i64>,
    pub(crate) chest: Option<String>,
    pub(crate) price: Vec<CostLine>,
    #[schema(required = true)]
    pub(crate) id: Option<i64>,
    #[schema(required = true, extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: Option<String>,
    pub(crate) is_rare: bool,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) kind: String,
    #[schema(required = true)]
    pub(crate) loot_label: Option<String>,
    pub(crate) loot_type: Option<String>,
    pub(crate) name: String,
    pub(crate) tier: Option<String>,
    pub(crate) wiki_url: Option<String>,
}

fn schema_source_recipes() -> RefOr<Schema> {
    described_schema::<Vec<CraftingRecipe>>(
        "Recipes in this crafting system that make the item or augment; empty on other source kinds or when no recipe is linked.",
    )
}

fn schema_no_recipe_reason() -> RefOr<Schema> {
    described_schema::<Option<String>>(
        "The item's own reason for having no making recipe at this crafting system; null when recipes are present, for other sources and for augments.",
    )
}

fn schema_pack_update() -> RefOr<Schema> {
    described_schema::<Option<String>>(
        "The game update in which the pack shipped, such as Update 39, Module 1.4 or Public Beta Test; null when unknown.",
    )
}

fn schema_pack_release_date() -> RefOr<Schema> {
    described_schema::<Option<String>>("Release date in YYYY-MM-DD form; null when unknown.")
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AdventurePacksPageResponseAdventurePacksEntry {
    #[schema(schema_with = schema_pack_update)]
    pub(crate) update: Option<String>,
    #[schema(schema_with = schema_pack_release_date)]
    pub(crate) released: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::AdventurePack]))))]
    pub(crate) slug: String,
    pub(crate) is_free_to_play: bool,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AdventurePacksPageResponse {
    pub(crate) adventure_packs: Vec<AdventurePacksPageResponseAdventurePacksEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AdventurePacksDetailResponseItemsEntry {
    pub(crate) chest: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) loot_type: String,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    pub(crate) slot: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestsDetailResponseItemsEntry {
    #[schema(schema_with = optional_vendor)]
    pub(crate) vendor: Option<EntityReference>,
    pub(crate) price: Vec<CostLine>,
    pub(crate) chest: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) loot_type: Option<String>,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    pub(crate) slot: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AdventurePacksDetailResponse {
    #[schema(schema_with = schema_pack_update)]
    pub(crate) update: Option<String>,
    #[schema(schema_with = schema_pack_release_date)]
    pub(crate) released: Option<String>,
    pub(crate) augments: Vec<AdventurePacksDetailResponseAugmentsEntry>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::AdventurePack]))))]
    pub(crate) slug: String,
    pub(crate) is_free_to_play: bool,
    pub(crate) items: Vec<AdventurePacksDetailResponseItemsEntry>,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentSlotTypesPageResponseAugmentSlotTypesEntry {
    #[schema(schema_with = slot_type_kind)]
    pub(crate) kind: String,
    #[schema(schema_with = optional_crafting_system)]
    pub(crate) crafting_system: Option<EntityReference>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    pub(crate) family: String,
    pub(crate) item_count: i64,
    pub(crate) name: String,
    pub(crate) not_crafting_reason: Option<String>,
    pub(crate) qualifier: Option<String>,
    pub(crate) variant: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentSlotTypesPageResponse {
    pub(crate) augment_slot_types: Vec<AugmentSlotTypesPageResponseAugmentSlotTypesEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentsPageResponseAugmentsEntry {
    pub(crate) id: i64,
    #[serde(flatten)]
    pub(crate) augment: AugmentFields,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentFields {
    pub(crate) grants_sockets: Vec<SocketResponse>,
    pub(crate) adds_augment: Option<String>,
    pub(crate) choose_level: bool,
    pub(crate) crafting: Vec<CraftingRecipe>,
    pub(crate) description: String,
    pub(crate) dual_values: bool,
    pub(crate) effect_description: Option<String>,
    pub(crate) effects: Vec<EffectLine>,
    pub(crate) enter_value: bool,
    pub(crate) family: String,
    pub(crate) grants_augment: Option<String>,
    pub(crate) icon: Option<String>,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) level_values: Option<Vec<f64>>,
    pub(crate) level_values2: Option<Vec<i64>>,
    pub(crate) levels: Option<Vec<i64>>,
    pub(crate) min_level: Option<i64>,
    pub(crate) name: String,
    #[schema(schema_with = schema_augment_sets)]
    pub(crate) sets: Vec<EntityReference>,
    #[schema(schema_with = slot_type_references)]
    pub(crate) slots: Vec<EntityReference>,
    pub(crate) suppress_set_bonus: bool,
    pub(crate) weapon_class: Option<String>,
}

fn schema_augment_sets() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new()
        .items(entity_reference(&[EntityKind::Set]))
        .description(Some("Sets this augment counts toward, ordered by name. Empty if it counts toward none."))
        .into()
}

#[derive(utoipa::ToSchema)]
#[schema(
    description = "Evidence for bonus and set filters. Own matching effect positions, selected sets as identity references, and bonus-matching set tiers are separate lists. Sets and tiers are ordered by set name, slug and tier; duplicate identities are merged. Search evidence uses the same positions for every matching word."
)]
pub(crate) struct MatchEvidence {
    #[schema(schema_with = choice_match_positions)]
    pub(crate) effects: Vec<i64>,
    #[schema(schema_with = set_references)]
    pub(crate) sets: Vec<EntityReference>,
    pub(crate) set_tiers: Vec<MatchedSetTier>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct MatchedAugment {
    #[serde(flatten)]
    pub(crate) augment: AugmentsPageResponseAugmentsEntry,
    #[schema(required = true)]
    pub(crate) matched: Option<MatchEvidence>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentsPageResponse {
    pub(crate) augments: Vec<MatchedAugment>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
#[schema(description = "Pack-wide drops only.")]
pub(crate) struct AugmentsDetailResponseAdventurePacksEntry {
    pub(crate) chest: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::AdventurePack]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) loot_type: String,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

fn slot_type_kind() -> RefOr<Schema> {
    kinds::tag::<SocketResponse>()
        .description(Some("The slot type classification: augment socket, crafting slot or effect rolled on drop."))
        .into()
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketResponse {
    #[schema(schema_with = slot_type_kind)]
    pub(crate) kind: String,
    #[schema(schema_with = optional_crafting_system)]
    pub(crate) crafting_system: Option<EntityReference>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) family: String,
    pub(crate) variant: String,
    pub(crate) qualifier: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingUnlockResponse {
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) kind: String,
    pub(crate) value: Option<i64>,
    pub(crate) text: String,
    #[schema(schema_with = optional_quest)]
    pub(crate) quest: Option<EntityReference>,
    #[schema(schema_with = optional_patron)]
    pub(crate) patron: Option<EntityReference>,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    #[schema(schema_with = optional_item)]
    pub(crate) item: Option<EntityReference>,
    #[schema(schema_with = optional_ingredient)]
    pub(crate) crafting_ingredient: Option<EntityReference>,
    #[schema(schema_with = optional_feat)]
    pub(crate) feat: Option<EntityReference>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingStationResponse {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) variant: Option<String>,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) kind: String,
    pub(crate) place: Option<String>,
    #[schema(schema_with = optional_quest)]
    pub(crate) quest: Option<EntityReference>,
    pub(crate) note: Option<String>,
    pub(crate) unlocks: Vec<CraftingUnlockResponse>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingRecipeGroupEffect {
    #[serde(flatten)]
    pub(crate) effect: EffectLine,
    pub(crate) equipment_slot: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingRecipeGroupResponse {
    pub(crate) consumed_outputs: Option<i64>,
    pub(crate) name: String,
    pub(crate) socket: Option<SocketResponse>,
    pub(crate) is_random: bool,
    pub(crate) effects: Vec<CraftingRecipeGroupEffect>,
    pub(crate) modifiers: Vec<SocketOptionModifier>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingSetOptionResponse {
    #[schema(schema_with = socket_option_set_reference)]
    pub(crate) set: EntityReference,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketOptionSetRow {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::SocketOptionSet]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) variant: Option<String>,
    #[schema(schema_with = slot_type_reference)]
    pub(crate) slot: EntityReference,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct MatchedOption {
    #[serde(flatten)]
    pub(crate) option: SocketOption,
    #[schema(schema_with = socket_option_set_reference)]
    pub(crate) option_set: EntityReference,
    #[schema(schema_with = slot_type_reference)]
    pub(crate) slot: EntityReference,
    pub(crate) position: i64,
    #[schema(required = true)]
    pub(crate) matched: Option<MatchEvidence>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RandomEffectsPageResponse {
    pub(crate) random_effects: Vec<MatchedOption>,
    pub(crate) total: i64,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct OptionsPageResponse {
    pub(crate) options: Vec<MatchedOption>,
    pub(crate) total: i64,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketOptionSetsResponse {
    pub(crate) socket_option_sets: Vec<SocketOptionSetRow>,
    pub(crate) total: i64,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketOptionSetItem {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) minimum_level: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketOptionSetResponse {
    #[serde(flatten)]
    pub(crate) set: SocketOptionSetRow,
    pub(crate) options: Vec<SocketOption>,
    pub(crate) items: Vec<SocketOptionSetItem>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketCraftingRecipeGroup {
    #[serde(flatten)]
    pub(crate) recipe_group: CraftingRecipeGroupResponse,
    #[schema(schema_with = crafting_system_reference)]
    pub(crate) crafting_system: EntityReference,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketCandidatesResponse {
    #[serde(flatten)]
    pub(crate) socket: SocketResponse,
    pub(crate) not_crafting_reason: Option<String>,
    pub(crate) recipe_groups: Vec<SocketCraftingRecipeGroup>,
    pub(crate) augments: Vec<AugmentsPageResponseAugmentsEntry>,
    pub(crate) recipes: Vec<CraftingSystemsDetailResponseRecipesEntry>,
    pub(crate) option_sets: Vec<SocketOptionSetRow>,
}

fn schema_cost_line_kind() -> RefOr<Schema> {
    kinds::tag::<CostLine>()
        .description(Some("Kind of ingredient, currency or item reference accepted by the line."))
        .into()
}

fn schema_cost_line_quantity() -> RefOr<Schema> {
    use utoipa::openapi::schema::{KnownFormat, ObjectBuilder, SchemaFormat, Type};
    ObjectBuilder::new()
        .schema_type(Type::Integer)
        .format(Some(SchemaFormat::KnownFormat(KnownFormat::Int64)))
        .minimum(Some(1))
        .description(Some("Number required. For a list or rule, choose this many accepted items."))
        .into()
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CostLine {
    #[schema(schema_with = schema_cost_line_kind)]
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    #[schema(schema_with = schema_cost_line_quantity)]
    pub(crate) quantity: i64,
}

fn schema_cost_item_lists() -> RefOr<Schema> {
    described_schema::<Vec<ItemListDefinition>>(
        "Definitions of the item lists used by this detail's cost lines, each included once.",
    )
}

fn schema_cost_item_rules() -> RefOr<Schema> {
    described_schema::<Vec<ItemRuleDefinition>>(
        "Definitions of the item rules used by this detail's cost lines, each included once.",
    )
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemListDefinition {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::ItemList]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[schema(schema_with = item_references)]
    pub(crate) items: Vec<EntityReference>,
}

fn schema_item_rule_fact() -> RefOr<Schema> {
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::Type::String)
        .enum_values(Some(ddo_model::enums::ItemFact::ALL.iter().map(|fact| fact.as_str())))
        .description(Some("Item fact tested by this condition; any listed value satisfies it."))
        .into()
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemRuleCondition {
    #[schema(schema_with = schema_item_rule_fact)]
    pub(crate) fact: String,
    #[schema(min_items = 1)]
    pub(crate) values: Vec<String>,
}

fn schema_item_rule_conditions() -> RefOr<Schema> {
    described_schema::<Vec<ItemRuleCondition>>("Every condition must match; an empty alternative accepts every item.")
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemRuleAlternative {
    #[schema(schema_with = schema_item_rule_conditions)]
    pub(crate) conditions: Vec<ItemRuleCondition>,
}

fn schema_item_rule_alternatives() -> RefOr<Schema> {
    described_schema::<Vec<ItemRuleAlternative>>(
        "An item must satisfy at least one alternative; no alternatives accept no items.",
    )
}

fn schema_item_rule_requirement() -> RefOr<Schema> {
    described_schema::<Option<String>>(
        "Required item state, such as Attuned, in addition to the modeled conditions; null when none is stated.",
    )
}

fn schema_item_rule_count() -> RefOr<Schema> {
    described_schema::<i64>(
        "Number of distinct non-legacy items matching the modeled conditions; item state is not evaluated.",
    )
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemRuleDefinition {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::ItemRule]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[schema(required = true, schema_with = schema_item_rule_requirement)]
    pub(crate) requirement: Option<String>,
    #[schema(schema_with = schema_item_rule_alternatives)]
    pub(crate) alternatives: Vec<ItemRuleAlternative>,
    #[schema(schema_with = schema_item_rule_count)]
    pub(crate) item_count: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingCost {
    #[serde(flatten)]
    pub(crate) accepts: CostLine,
    pub(crate) tier: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingRecipe {
    pub(crate) consumed_outputs: Option<i64>,
    pub(crate) recipe_group: Option<String>,
    pub(crate) cost: Vec<CraftingCost>,
    pub(crate) option: String,
    #[schema(schema_with = crafting_system_reference)]
    pub(crate) system: EntityReference,
    pub(crate) tier: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentsDetailResponseModifiersEntryRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentsDetailResponseModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentsDetailResponseQuestsEntry {
    pub(crate) chest: Option<String>,
    pub(crate) difficulties: Vec<String>,
    pub(crate) epic_level: Option<i64>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Quest]))))]
    pub(crate) slug: String,
    pub(crate) is_free_to_play: bool,
    pub(crate) is_raid: bool,
    pub(crate) is_rare: bool,
    pub(crate) level: i64,
    pub(crate) loot_type: Option<String>,
    pub(crate) name: String,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    #[schema(schema_with = optional_patron)]
    pub(crate) patron: Option<EntityReference>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AugmentsDetailResponse {
    pub(crate) grants_sockets: Vec<SocketResponse>,
    #[schema(schema_with = schema_notes)]
    pub(crate) notes: Vec<Note>,
    pub(crate) adds_augment: Option<String>,
    pub(crate) adventure_packs: Vec<AugmentsDetailResponseAdventurePacksEntry>,
    pub(crate) choose_level: bool,
    pub(crate) crafting: Vec<CraftingRecipe>,
    pub(crate) description: String,
    pub(crate) dual_values: bool,
    pub(crate) effect_description: Option<String>,
    pub(crate) effects: Vec<EffectLine>,
    pub(crate) enter_value: bool,
    pub(crate) family: String,
    pub(crate) grants_augment: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) level_values: Option<Vec<f64>>,
    pub(crate) level_values2: Option<Vec<i64>>,
    pub(crate) levels: Option<Vec<i64>>,
    pub(crate) min_level: Option<i64>,
    pub(crate) modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) quests: Vec<AugmentsDetailResponseQuestsEntry>,
    #[schema(schema_with = schema_augment_sets)]
    pub(crate) sets: Vec<EntityReference>,
    #[schema(schema_with = slot_type_references)]
    pub(crate) slots: Vec<EntityReference>,
    pub(crate) sources: Vec<LootSource>,
    pub(crate) suppress_set_bonus: bool,
    pub(crate) weapon_class: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct BonusTypesPageResponseBonusTypesEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::BonusType]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) stacks_with_self: bool,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct BonusTypesPageResponse {
    pub(crate) bonus_types: Vec<BonusTypesPageResponseBonusTypesEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClassesPageResponseClassesEntry {
    pub(crate) alignments: Vec<String>,
    pub(crate) bab: Vec<f64>,
    #[schema(schema_with = optional_class)]
    pub(crate) base_class: Option<EntityReference>,
    pub(crate) casting_stats: Option<Vec<String>>,
    pub(crate) class_specific_feat_types: Option<Vec<String>>,
    pub(crate) description: String,
    pub(crate) fortitude: String,
    pub(crate) hit_points: i64,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Class]))))]
    pub(crate) slug: String,
    pub(crate) large_icon: String,
    pub(crate) name: String,
    pub(crate) not_heroic: bool,
    pub(crate) reflex: String,
    pub(crate) skill_points: i64,
    pub(crate) small_icon: String,
    pub(crate) spell_points_per_level: Vec<i64>,
    pub(crate) will: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClassesPageResponse {
    pub(crate) classes: Vec<ClassesPageResponseClassesEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClassesDetailResponseAutomaticFeatsEntry {
    pub(crate) id: Option<i64>,
    #[schema(required = true, extensions(("x-entity-kinds" = json!([EntityKind::Feat]))))]
    pub(crate) slug: Option<String>,
    pub(crate) level: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClassesDetailResponseFeatSlotsEntry {
    pub(crate) auto_populate: bool,
    pub(crate) feat_type: String,
    pub(crate) level: i64,
    pub(crate) singular: bool,
    pub(crate) update_list: Option<Vec<String>>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClassesDetailResponseFeatsEntry {
    pub(crate) acquire: String,
    pub(crate) description: Option<String>,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Feat]))))]
    pub(crate) slug: String,
    pub(crate) max_times_acquire: Option<i64>,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClassesDetailResponseSpellsEntry {
    pub(crate) cost: Option<i64>,
    pub(crate) max_caster_level: Option<i64>,
    pub(crate) name: String,
    pub(crate) id: Option<i64>,
    #[schema(required = true, extensions(("x-entity-kinds" = json!([EntityKind::Spell]))))]
    pub(crate) slug: Option<String>,
    pub(crate) spell_level: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClassesDetailResponse {
    pub(crate) alignments: Vec<String>,
    pub(crate) auto_buy_skills: Vec<String>,
    pub(crate) automatic_feats: Vec<ClassesDetailResponseAutomaticFeatsEntry>,
    pub(crate) bab: Vec<f64>,
    #[schema(schema_with = optional_class)]
    pub(crate) base_class: Option<EntityReference>,
    pub(crate) casting_stats: Option<Vec<String>>,
    pub(crate) class_skills: Vec<String>,
    pub(crate) class_specific_feat_types: Option<Vec<String>>,
    pub(crate) description: String,
    pub(crate) feat_slots: Vec<ClassesDetailResponseFeatSlotsEntry>,
    pub(crate) feats: Vec<ClassesDetailResponseFeatsEntry>,
    pub(crate) fortitude: String,
    pub(crate) hit_points: i64,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Class]))))]
    pub(crate) slug: String,
    pub(crate) large_icon: String,
    pub(crate) name: String,
    pub(crate) not_heroic: bool,
    pub(crate) reflex: String,
    pub(crate) skill_points: i64,
    pub(crate) small_icon: String,
    pub(crate) spell_points_per_level: Vec<i64>,
    #[schema(schema_with = schema_spell_slots)]
    pub(crate) spell_slots: std::collections::BTreeMap<String, Vec<i64>>,
    pub(crate) spells: Vec<ClassesDetailResponseSpellsEntry>,
    pub(crate) will: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClickiesPageResponseClickiesEntry {
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Clickie]))))]
    pub(crate) slug: String,
    pub(crate) modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) school: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ClickiesPageResponse {
    pub(crate) clickies: Vec<ClickiesPageResponseClickiesEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

fn schema_crafting_npc() -> RefOr<Schema> {
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::SchemaType::from_iter([
            utoipa::openapi::schema::Type::String,
            utoipa::openapi::schema::Type::Null,
        ]))
        .description(Some(
            "Deprecated display text derived from the first station; use stations for location and unlocks.",
        ))
        .deprecated(Some(utoipa::openapi::Deprecated::True))
        .into()
}

fn schema_crafting_item_count() -> RefOr<Schema> {
    described_schema::<i64>("Non-legacy items this system makes or upgrades in place.")
}

fn schema_has_items() -> RefOr<Schema> {
    described_schema::<bool>(
        "Whether this system makes or upgrades at least one non-legacy item; only these systems are accepted by /v1/items?crafting_system=.",
    )
}

fn schema_has_item_input() -> RefOr<Schema> {
    described_schema::<bool>("Whether an item goes into this system, including an item upgraded in place.")
}

fn schema_has_item_output() -> RefOr<Schema> {
    described_schema::<bool>("Whether this system makes or returns equipment, including a changed input item.")
}

fn schema_crafting_slot_order() -> RefOr<Schema> {
    use utoipa::openapi::schema::{ObjectBuilder, Type};
    ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::SchemaType::from_iter([Type::String, Type::Null]))
        .enum_values(Some(ddo_model::enums::CraftingSlotOrder::ALL.into_iter().map(|order| serde_json::json!(order.as_str())).chain(std::iter::once(serde_json::Value::Null))))
        .description(Some("Whether an item's crafting slots must be filled in recipe group display order (sequential) or in any order (any); only that item's own slots apply. Groups without a slot are outside this rule; null means the system has not been reviewed yet."))
        .into()
}

fn schema_can_apply_to_any_item() -> RefOr<Schema> {
    described_schema::<bool>(
        "For a system with items, whether a recipe or recipe group cost accepts items by rule; otherwise the system's stated fact.",
    )
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingSystemsPageResponseCraftingSystemsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::CraftingSystem]))))]
    pub(crate) slug: String,
    pub(crate) families: Vec<String>,
    pub(crate) ingredient_count: i64,
    #[schema(schema_with = schema_crafting_item_count)]
    pub(crate) item_count: i64,
    #[schema(schema_with = schema_has_items)]
    pub(crate) has_items: bool,
    #[schema(schema_with = schema_has_item_input)]
    pub(crate) has_item_input: bool,
    #[schema(schema_with = schema_has_item_output)]
    pub(crate) has_item_output: bool,
    #[schema(schema_with = schema_can_apply_to_any_item)]
    pub(crate) can_apply_to_any_item: bool,
    #[schema(required = true, schema_with = schema_crafting_slot_order)]
    pub(crate) slot_order: Option<String>,
    pub(crate) name: String,
    #[schema(schema_with = schema_crafting_npc)]
    pub(crate) npc: Option<String>,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) page: String,
    pub(crate) recipe_count: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingSystemsPageResponse {
    pub(crate) crafting_systems: Vec<CraftingSystemsPageResponseCraftingSystemsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingSystemsDetailResponseIngredientsEntry {
    pub(crate) bind: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::CraftingIngredient]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) source: Option<String>,
    pub(crate) tier: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingSystemsDetailResponseRecipesEntryAugmentsEntry {
    #[serde(flatten)]
    #[schema(schema_with = augment_reference)]
    pub(crate) augment: EntityReference,
    pub(crate) min_level: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingSystemsDetailResponseRecipesEntry {
    #[schema(schema_with = item_references)]
    pub(crate) upgrades_items: Vec<EntityReference>,
    #[schema(schema_with = item_references)]
    pub(crate) items: Vec<EntityReference>,
    pub(crate) consumed_outputs: Option<i64>,
    pub(crate) recipe_group: Option<String>,
    #[schema(schema_with = optional_ingredient)]
    pub(crate) yields_ingredient: Option<EntityReference>,
    pub(crate) grants_sockets: Vec<SocketResponse>,
    pub(crate) unlocks: Vec<CraftingUnlockResponse>,
    pub(crate) set_options: Vec<CraftingSetOptionResponse>,
    pub(crate) augments: Vec<CraftingSystemsDetailResponseRecipesEntryAugmentsEntry>,
    pub(crate) cost: Vec<CraftingCost>,
    #[schema(schema_with = optional_slot_type)]
    pub(crate) grants_slot: Option<EntityReference>,
    pub(crate) note: Option<String>,
    pub(crate) option: String,
    #[schema(schema_with = optional_slot_type)]
    pub(crate) slot: Option<EntityReference>,
    pub(crate) tier: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct CraftingSystemsDetailResponse {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::CraftingSystem]))))]
    pub(crate) slug: String,
    pub(crate) families: Vec<String>,
    pub(crate) ingredient_count: i64,
    pub(crate) ingredients: Vec<CraftingSystemsDetailResponseIngredientsEntry>,
    #[schema(schema_with = schema_cost_item_lists)]
    pub(crate) item_lists: Vec<ItemListDefinition>,
    #[schema(schema_with = schema_cost_item_rules)]
    pub(crate) item_rules: Vec<ItemRuleDefinition>,
    #[schema(schema_with = schema_crafting_item_count)]
    pub(crate) item_count: i64,
    #[schema(schema_with = schema_has_items)]
    pub(crate) has_items: bool,
    #[schema(schema_with = schema_has_item_input)]
    pub(crate) has_item_input: bool,
    #[schema(schema_with = schema_has_item_output)]
    pub(crate) has_item_output: bool,
    #[schema(schema_with = schema_can_apply_to_any_item)]
    pub(crate) can_apply_to_any_item: bool,
    #[schema(required = true, schema_with = schema_crafting_slot_order)]
    pub(crate) slot_order: Option<String>,
    pub(crate) name: String,
    #[schema(schema_with = schema_crafting_npc)]
    pub(crate) npc: Option<String>,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) page: String,
    pub(crate) recipe_count: i64,
    pub(crate) recipes: Vec<CraftingSystemsDetailResponseRecipesEntry>,
    pub(crate) stations: Vec<CraftingStationResponse>,
    pub(crate) recipe_groups: Vec<CraftingRecipeGroupResponse>,
    pub(crate) unlocks: Vec<CraftingUnlockResponse>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct DamageTypesPageResponseDamageTypesEntry {
    pub(crate) category: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::DamageType]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct DamageTypesPageResponse {
    pub(crate) damage_types: Vec<DamageTypesPageResponseDamageTypesEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsPageResponseEffectsEntryBonusTypesEntry {
    pub(crate) item_count: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsPageResponseEffectsEntry {
    pub(crate) aliases: Vec<String>,
    #[schema(required = true, schema_with = schema_matched_alias)]
    pub(crate) matched_alias: Option<String>,
    pub(crate) augment_count: i64,
    pub(crate) bonus_types: Vec<EffectsPageResponseEffectsEntryBonusTypesEntry>,
    pub(crate) detail_path: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    pub(crate) item_count: i64,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) set_count: i64,
}

fn schema_matched_alias() -> RefOr<Schema> {
    described_schema::<Option<String>>(
        "The alias whose name matched `q`, when the effect's own name did not; null otherwise.",
    )
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsPageResponse {
    #[schema(schema_with = schema_effects_page_rows)]
    pub(crate) effects: Vec<EffectsPageResponseEffectsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

fn schema_carrier_value() -> RefOr<Schema> {
    described_schema::<Option<i64>>("First amount stated by this owner link, if any.")
}
fn schema_carrier_value2() -> RefOr<Schema> {
    described_schema::<Option<i64>>("Second amount stated by this owner link, if any.")
}
fn schema_carrier_lines() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new()
        .items(utoipa::schema!(EffectCarrierLine))
        .description(Some("Every link of this owner to the effect, ordered as the owner lists them. The fields above repeat the first."))
        .into()
}
fn schema_carrier_line() -> RefOr<Schema> {
    AllOfBuilder::new()
        .item(utoipa::schema!(EffectLine))
        .description(Some("Rendered effect line carried by this owner link."))
        .into()
}
fn schema_resolved_bonus_value() -> RefOr<Schema> {
    described_schema::<Option<i64>>("Stat bonus after applying the effect default, scale and rounding.")
}
fn schema_set_tier_carriers() -> RefOr<Schema> {
    utoipa::openapi::ArrayBuilder::new()
        .items(utoipa::schema!(EffectSetTierCarrier))
        .description(Some("Set tiers carrying this family or stat."))
        .into()
}
fn schema_stat_rule_bonus_type() -> RefOr<Schema> {
    described_schema::<Option<String>>("Fixed type of this stat row, or the link type when absent.")
}
fn schema_stat_rule_constant() -> RefOr<Schema> {
    described_schema::<Option<i64>>("Final amount for a static stat row.")
}
fn schema_family_default_value() -> RefOr<Schema> {
    described_schema::<Option<i64>>("Definition amount used when the link omits its first amount.")
}
fn schema_family_default_value2() -> RefOr<Schema> {
    described_schema::<Option<i64>>("Definition amount used when the link omits its second amount.")
}
fn schema_family_description_template() -> RefOr<Schema> {
    described_schema::<Option<String>>("Template for the rendered description, if defined.")
}
fn schema_family_tier() -> RefOr<Schema> {
    described_schema::<Option<EffectTierDetail>>("Tier group and ordered steps for this effect, if any.")
}
fn schema_family_wiki_url() -> RefOr<Schema> {
    described_schema::<Option<String>>("Wiki page for this family, if known.")
}
fn schema_tier_steps() -> RefOr<Schema> {
    described_schema::<Vec<EffectTierStep>>("Effects in this tier group ordered by rank.")
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectCarrierLine {
    #[schema(schema_with = schema_carrier_line)]
    pub(crate) line: EffectLine,
    #[schema(schema_with = schema_carrier_value)]
    pub(crate) value: Option<i64>,
    #[schema(schema_with = schema_carrier_value2)]
    pub(crate) value2: Option<i64>,
    #[schema(required = true, schema_with = optional_effect)]
    pub(crate) effect: Option<EntityReference>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) amount_source: Option<String>,
    pub(crate) scale: Option<f64>,
    pub(crate) bonuses: Option<Vec<EffectStatBonus>>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsDetailResponseAugmentsAugmentsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[serde(flatten)]
    pub(crate) first: EffectCarrierLine,
    #[schema(schema_with = schema_carrier_lines)]
    pub(crate) lines: Vec<EffectCarrierLine>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsDetailResponseAugments {
    pub(crate) augments: Vec<EffectsDetailResponseAugmentsAugmentsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsDetailResponseItemsItemsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[serde(flatten)]
    pub(crate) first: EffectCarrierLine,
    #[schema(schema_with = schema_carrier_lines)]
    pub(crate) lines: Vec<EffectCarrierLine>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsDetailResponseItems {
    pub(crate) items: Vec<EffectsDetailResponseItemsItemsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectSetTierCarrier {
    pub(crate) name: String,
    #[schema(schema_with = set_reference)]
    pub(crate) set: EntityReference,
    pub(crate) equipped_count: i64,
    #[serde(flatten)]
    pub(crate) first: EffectCarrierLine,
    #[schema(schema_with = schema_carrier_lines)]
    pub(crate) lines: Vec<EffectCarrierLine>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsDetailResponseSetTiers {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    #[schema(schema_with = schema_set_tier_carriers)]
    pub(crate) set_tiers: Vec<EffectSetTierCarrier>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsDetailResponseBonusesEntry {
    pub(crate) amount_from: i64,
    #[schema(schema_with = schema_stat_rule_bonus_type)]
    pub(crate) bonus_type: Option<String>,
    #[schema(schema_with = schema_stat_rule_constant)]
    pub(crate) constant: Option<i64>,
    pub(crate) rounding: String,
    pub(crate) scale: f64,
    #[schema(schema_with = effect_reference)]
    pub(crate) target: EntityReference,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) target_kind: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectTierStep {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Effect]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) rank: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectTierDetail {
    pub(crate) group: String,
    pub(crate) rank: i64,
    #[schema(schema_with = schema_tier_steps)]
    pub(crate) steps: Vec<EffectTierStep>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectAlias {
    pub(crate) name: String,
    pub(crate) slug: Option<String>,
    pub(crate) verbose_name_template: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EffectsDetailResponse {
    pub(crate) aliases: Vec<EffectAlias>,
    #[schema(schema_with = schema_notes)]
    pub(crate) notes: Vec<Note>,
    pub(crate) augments: EffectsDetailResponseAugments,
    #[schema(schema_with = schema_family_default_value)]
    pub(crate) default_value: Option<i64>,
    #[schema(schema_with = schema_family_default_value2)]
    pub(crate) default_value2: Option<i64>,
    #[schema(schema_with = schema_family_description_template)]
    pub(crate) description_template: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    pub(crate) items: EffectsDetailResponseItems,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) kind: String,
    pub(crate) category: Option<String>,
    #[schema(schema_with = schema_family_tier)]
    pub(crate) tier: Option<EffectTierDetail>,
    pub(crate) name: String,
    pub(crate) set_tiers: EffectsDetailResponseSetTiers,
    pub(crate) bonuses: Vec<EffectsDetailResponseBonusesEntry>,
    pub(crate) damage: Vec<EffectDamage>,
    pub(crate) verbose_name_template: Option<String>,
    #[schema(schema_with = schema_family_wiki_url)]
    pub(crate) wiki_url: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesPageResponseEnhancementTreesEntryRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesPageResponseEnhancementTreesEntry {
    pub(crate) background: String,
    pub(crate) enhancement_count: i64,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    pub(crate) is_legacy: bool,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) requirements: Vec<EnhancementTreesPageResponseEnhancementTreesEntryRequirementsEntry>,
    pub(crate) version: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesPageResponse {
    pub(crate) enhancement_trees: Vec<EnhancementTreesPageResponseEnhancementTreesEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesDetailResponseEnhancementsEntryDcsEntry {
    pub(crate) amount: Option<Vec<f64>>,
    pub(crate) base_class_level: Option<String>,
    pub(crate) class_level: Option<String>,
    pub(crate) dc_type: String,
    pub(crate) dc_versus: String,
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) mod_ability: Option<Vec<String>>,
    pub(crate) name: String,
    pub(crate) other: Option<String>,
    pub(crate) skill: Option<String>,
    pub(crate) tactical: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesDetailResponseEnhancementsEntryModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesDetailResponseEnhancementsEntryRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesDetailResponseEnhancementsEntry {
    pub(crate) arrows: Option<Vec<String>>,
    pub(crate) attack: Option<FeatsDetailResponseAttack>,
    pub(crate) cooldown_seconds: Option<i64>,
    pub(crate) cost_per_rank: Vec<i64>,
    pub(crate) dcs: Vec<EnhancementTreesDetailResponseEnhancementsEntryDcsEntry>,
    pub(crate) description: String,
    pub(crate) duration_seconds: Option<i64>,
    pub(crate) exclusions: Vec<String>,
    pub(crate) follow_on_modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Enhancement]))))]
    pub(crate) slug: String,
    pub(crate) internal_name: String,
    pub(crate) is_clickie: bool,
    pub(crate) is_tier5: bool,
    pub(crate) min_spent: i64,
    pub(crate) modifiers: Vec<EnhancementTreesDetailResponseEnhancementsEntryModifiersEntry>,
    pub(crate) name: String,
    pub(crate) ranks: i64,
    pub(crate) requirements: Vec<EnhancementTreesDetailResponseEnhancementsEntryRequirementsEntry>,
    pub(crate) selections: Vec<EnhancementTreesDetailResponseEnhancementsEntrySelectionsEntry>,
    pub(crate) stances: Vec<FeatsDetailResponseStancesEntry>,
    pub(crate) this_attack_modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) x: i64,
    pub(crate) y: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesDetailResponseRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesDetailResponse {
    pub(crate) background: String,
    pub(crate) enhancement_count: i64,
    pub(crate) enhancements: Vec<EnhancementTreesDetailResponseEnhancementsEntry>,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: String,
    pub(crate) is_legacy: bool,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) kind: String,
    pub(crate) name: String,
    pub(crate) requirements: Vec<EnhancementTreesDetailResponseRequirementsEntry>,
    pub(crate) version: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EquipmentSlotsPageResponseEquipmentSlotsEntry {
    pub(crate) category: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::EquipmentSlot]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) sort_order: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EquipmentSlotsPageResponse {
    pub(crate) equipment_slots: Vec<EquipmentSlotsPageResponseEquipmentSlotsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EventsPageResponseEventsEntry {
    pub(crate) augment_count: i64,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Event]))))]
    pub(crate) slug: String,
    pub(crate) item_count: i64,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EventsPageResponse {
    pub(crate) events: Vec<EventsPageResponseEventsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EventsDetailResponseItemsEntry {
    #[schema(schema_with = optional_vendor)]
    pub(crate) vendor: Option<EntityReference>,
    pub(crate) price: Vec<CostLine>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    pub(crate) slot: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EventsDetailResponse {
    pub(crate) augment_count: i64,
    pub(crate) augments: Vec<EventsDetailResponseAugmentsEntry>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Event]))))]
    pub(crate) slug: String,
    pub(crate) item_count: i64,
    pub(crate) items: Vec<EventsDetailResponseItemsEntry>,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsPageResponseFeatsEntry {
    pub(crate) acquire: String,
    pub(crate) auto_acquire_ignores_requirements: bool,
    pub(crate) description: Option<String>,
    pub(crate) groups: Vec<String>,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Feat]))))]
    pub(crate) slug: String,
    pub(crate) max_times_acquire: Option<i64>,
    pub(crate) name: String,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) source_kind: String,
    #[schema(schema_with = optional_feat_source)]
    pub(crate) source: Option<EntityReference>,
    pub(crate) sphere: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsPageResponse {
    pub(crate) feats: Vec<FeatsPageResponseFeatsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseAttack {
    pub(crate) cooldown_seconds: Option<i64>,
    pub(crate) description: Option<String>,
    pub(crate) duration_seconds: Option<i64>,
    pub(crate) icon: Option<String>,
    pub(crate) name: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseAutoAcquireRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
#[schema(description = "A resolved feat bonus with its granting effect and affected stat.")]
pub(crate) struct FeatsDetailResponseBonusesEntry {
    #[schema(schema_with = schema_notes)]
    pub(crate) notes: Vec<Note>,
    pub(crate) bonus_type: String,
    pub(crate) description: Option<String>,
    #[schema(schema_with = effect_reference)]
    pub(crate) effect: EntityReference,
    pub(crate) name: String,
    #[schema(schema_with = effect_reference)]
    pub(crate) stat: EntityReference,
    pub(crate) stat_category: String,
    pub(crate) value: i64,
    pub(crate) value2: Option<i64>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseConditionalGroupsEntryRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseConditionalGroupsEntry {
    pub(crate) groups: Vec<String>,
    pub(crate) requirements: Vec<FeatsDetailResponseConditionalGroupsEntryRequirementsEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseDcsEntry {
    pub(crate) amount: Option<Vec<f64>>,
    pub(crate) base_class_level: Option<String>,
    pub(crate) class_level: Option<String>,
    pub(crate) dc_type: String,
    pub(crate) dc_versus: String,
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) mod_ability: Option<Vec<String>>,
    pub(crate) name: String,
    pub(crate) other: Option<String>,
    pub(crate) skill: Option<String>,
    pub(crate) tactical: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseFollowOnModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseModifiersEntryRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseStancesEntry {
    pub(crate) auto_controlled: bool,
    pub(crate) description: String,
    pub(crate) group_name: Option<String>,
    pub(crate) icon: String,
    pub(crate) incompatible: Option<Vec<String>>,
    pub(crate) modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseSubItemsEntry {
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponseThisAttackModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FeatsDetailResponse {
    #[schema(schema_with = schema_notes)]
    pub(crate) notes: Vec<Note>,
    pub(crate) acquire: String,
    pub(crate) attack: Option<FeatsDetailResponseAttack>,
    pub(crate) auto_acquire_ignores_requirements: bool,
    pub(crate) auto_acquire_requirements: Vec<FeatsDetailResponseAutoAcquireRequirementsEntry>,
    pub(crate) bonuses: Vec<FeatsDetailResponseBonusesEntry>,
    pub(crate) conditional_groups: Vec<FeatsDetailResponseConditionalGroupsEntry>,
    pub(crate) dcs: Vec<FeatsDetailResponseDcsEntry>,
    pub(crate) description: Option<String>,
    pub(crate) follow_on_modifiers: Vec<FeatsDetailResponseFollowOnModifiersEntry>,
    pub(crate) groups: Vec<String>,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Feat]))))]
    pub(crate) slug: String,
    pub(crate) max_times_acquire: Option<i64>,
    pub(crate) modifiers: Vec<FeatsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) requirements: Vec<FeatsDetailResponseRequirementsEntry>,
    #[schema(schema_with = kinds::tag::<Self>)]
    pub(crate) source_kind: String,
    #[schema(schema_with = optional_feat_source)]
    pub(crate) source: Option<EntityReference>,
    pub(crate) sphere: Option<String>,
    pub(crate) stances: Vec<FeatsDetailResponseStancesEntry>,
    pub(crate) sub_items: Vec<FeatsDetailResponseSubItemsEntry>,
    pub(crate) this_attack_modifiers: Vec<FeatsDetailResponseThisAttackModifiersEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FiligreesPageResponseFiligreesEntryModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FiligreesPageResponseFiligreesEntry {
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Filigree]))))]
    pub(crate) slug: String,
    pub(crate) menu: String,
    pub(crate) modifiers: Vec<FiligreesPageResponseFiligreesEntryModifiersEntry>,
    pub(crate) name: String,
    #[schema(schema_with = optional_set)]
    pub(crate) set: Option<EntityReference>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FiligreesPageResponse {
    pub(crate) filigrees: Vec<FiligreesPageResponseFiligreesEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct GuildBuffsPageResponseGuildBuffsEntryModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct GuildBuffsPageResponseGuildBuffsEntry {
    pub(crate) description: String,
    pub(crate) guild_level: i64,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::GuildBuff]))))]
    pub(crate) slug: String,
    pub(crate) modifiers: Vec<GuildBuffsPageResponseGuildBuffsEntryModifiersEntry>,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct GuildBuffsPageResponse {
    pub(crate) guild_buffs: Vec<GuildBuffsPageResponseGuildBuffsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemMaterialsPageResponseItemMaterialsEntry {
    pub(crate) item_count: i64,
    pub(crate) name: String,
    pub(crate) sort_order: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemMaterialsPageResponse {
    pub(crate) item_materials: Vec<ItemMaterialsPageResponseItemMaterialsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schema(
    description = "The first filter choice carries matching_names in request spelling for the bonus and set values it satisfies that its name does not show. Empty when the name explains them all."
)]
pub(crate) enum MatchedSlotChoice {
    Augment {
        #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
        slug: String,
        name: String,
        matched: MatchEvidence,
        matching_names: Vec<String>,
    },
    Option {
        option_set_slug: String,
        position: i64,
        name: String,
        matched: MatchEvidence,
        matching_names: Vec<String>,
    },
}

#[derive(utoipa::ToSchema)]
pub(crate) struct MatchedSlot {
    pub(crate) sort_order: i64,
    pub(crate) count: usize,
    pub(crate) first: MatchedSlotChoice,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct MatchedSetTier {
    pub(crate) set_slug: String,
    #[schema(schema_with = matched_tier_count)]
    pub(crate) tier: i64,
    pub(crate) effects: Vec<usize>,
}

#[derive(utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SearchChoice {
    Augment {
        #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
        slug: String,
        name: String,
    },
    Option {
        option_set_slug: String,
        position: i64,
        name: String,
    },
}

#[derive(utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum EffectNames {
    Effect { position: usize, matching_names: Vec<String> },
    SetTier { set_slug: String, tier: i64, position: usize, matching_names: Vec<String> },
}

#[derive(utoipa::ToSchema, serde::Serialize, Default)]
#[schema(description = "Distinct search words in typed order and the filters with matching values.")]
pub(crate) struct MatchingFiltersResponse {
    pub(crate) words: Vec<String>,
    pub(crate) matching_filters: Vec<MatchingFilter>,
}

#[derive(utoipa::ToSchema, serde::Serialize)]
#[schema(
    description = "A list path and filter parameter whose menu matches. Words follow SearchSlot’s group rule. Count and first are the menu’s answer for these words as q, in its usual search order."
)]
pub(crate) struct MatchingFilter {
    pub(crate) list: String,
    pub(crate) parameter: String,
    #[schema(min_items = 1)]
    pub(crate) words: Vec<String>,
    pub(crate) count: usize,
    pub(crate) first: FirstFilterValue,
}

#[derive(utoipa::ToSchema, serde::Serialize, Clone)]
#[schema(
    description = "Use `value` (sometimes a slug) as the filter parameter and `name` as the label. The names or lines in `matching_names` explain words absent from that label."
)]
pub(crate) struct FirstFilterValue {
    pub(crate) value: String,
    pub(crate) name: String,
    pub(crate) matching_names: Vec<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct FirstSearchChoice {
    #[serde(flatten)]
    pub(crate) choice: SearchChoice,
    pub(crate) matching_names: Vec<String>,
}

#[derive(utoipa::ToSchema)]
#[schema(
    description = "Words in typed order shared by one compatible choice, using its name and what it gives. The slot explaining missing words must include them all. Prefer the largest group, then fewer interior matches (including inside names), then more name starts, then earlier typed words. Count includes every choice the picker finds with these words anywhere on its card. First is the first row in that slot’s picker with these words as q and no explicit sort. Its matching_names gives the fewest names covering words absent from the choice name, widest coverage first, then word order."
)]
pub(crate) struct SearchSlot {
    #[schema(min_items = 1)]
    pub(crate) words: Vec<String>,
    pub(crate) sort_order: i64,
    pub(crate) count: usize,
    pub(crate) first: FirstSearchChoice,
}

#[derive(utoipa::ToSchema)]
#[schema(
    description = "Each effect_names entry identifies an own effect or a set tier effect by position and supplies the fewest matching_names covering words absent from the printed line, widest coverage first, then word order. All hits for any typed word, independent of filter switches. Fields are JSON pointers into item detail. /packs/N/name identifies a pack in name order. Socket type names are fields. Each matching slot supplies its own nonempty words for the choice list."
)]
pub(crate) struct ItemSearchEvidence {
    pub(crate) effect_names: Vec<EffectNames>,
    pub(crate) words: Vec<String>,
    pub(crate) fields: Vec<String>,
    #[serde(flatten)]
    pub(crate) evidence: MatchEvidence,
    pub(crate) augment_sockets: Vec<SearchSlot>,
    pub(crate) crafting_slots: Vec<SearchSlot>,
    pub(crate) random_effects: Vec<SearchSlot>,
}

#[derive(utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ItemSlotKind {
    AugmentSocket,
    CraftingSlot,
    RandomEffect,
}

#[derive(utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ItemReasonSource {
    Field {
        path: String,
    },
    Effect {
        position: usize,
    },
    Set {
        #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Set]))))]
        slug: String,
    },
    Choice {
        slot: ItemSlotKind,
        sort_order: i64,
        choice: SearchChoice,
    },
}

#[derive(utoipa::ToSchema)]
#[serde(tag = "filter", rename_all = "snake_case")]
pub(crate) enum ItemReasonFilter {
    Bonus { value: String },
    Set { value: String },
}

#[derive(utoipa::ToSchema)]
#[schema(
    description = "matching_names lists the fewest original stat names, aliases or lines covering words absent from text. Names covering more missing words come first, then typed word order and declaration order. Additional hidden filter names follow in request spelling. It is empty when text explains every match."
)]
pub(crate) struct ItemReason {
    pub(crate) source: ItemReasonSource,
    pub(crate) matching_names: Vec<String>,
    pub(crate) text: String,
    pub(crate) words: Vec<String>,
    pub(crate) filters: Vec<ItemReasonFilter>,
}

#[derive(utoipa::ToSchema)]
#[schema(
    description = "Effect names identify each matching own or set tier position and contain only requested bonus names missing from its printed line. Reasons group the winning source of each distinct typed word in order, then each matching bonus and set value. Search is null without effective words. The six filter arrays remain independent of search. Effects are zero-based positions in the owner's effects array; slot choices are distinct and ordered by minimum level, then name."
)]
pub(crate) struct ItemMatch {
    pub(crate) effect_names: Vec<EffectNames>,
    pub(crate) reasons: Vec<ItemReason>,
    #[schema(required = true)]
    pub(crate) search: Option<ItemSearchEvidence>,
    #[serde(flatten)]
    pub(crate) evidence: MatchEvidence,
    pub(crate) augment_sockets: Vec<MatchedSlot>,
    pub(crate) crafting_slots: Vec<MatchedSlot>,
    pub(crate) random_effects: Vec<MatchedSlot>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsFullPageEntry {
    #[serde(flatten)]
    pub(crate) item: ItemsDetailResponse,
    #[schema(schema_with = item_match_evidence)]
    pub(crate) matched: Option<ItemMatch>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsPageResponseItemsEntry {
    #[schema(schema_with = item_match_evidence)]
    pub(crate) matched: Option<ItemMatch>,
    pub(crate) category: String,
    pub(crate) enhancement_bonus: Option<i64>,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_legacy: bool,
    pub(crate) is_raid: bool,
    pub(crate) is_rare: bool,
    pub(crate) item_type: Option<String>,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    #[schema(schema_with = pack_references)]
    pub(crate) packs: Vec<EntityReference>,
    #[schema(schema_with = set_references)]
    pub(crate) sets: Vec<EntityReference>,
    pub(crate) slot: String,
}

fn choice_match_positions() -> RefOr<Schema> {
    described_schema::<Vec<i64>>(
        "Zero-based positions of this row's matching effects; empty when only a set, tier or other field matches.",
    )
}

fn matched_tier_count() -> RefOr<Schema> {
    described_schema::<i64>("The tier's equipped_count, which identifies it within the set.")
}
fn item_match_evidence() -> RefOr<Schema> {
    described_schema::<Option<ItemMatch>>("Evidence when q has words or bonus or set is present; null otherwise. Slot evidence unions contributors across requested bonuses and sets: query choices once per bonus or set and union by identity, or use bonus_match=any for bonuses alone.")
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsPageResponse {
    #[schema(schema_with = schema_item_page_rows)]
    pub(crate) items: Vec<ItemsPageResponseItemsEntry>,
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
}

fn schema_item_page_rows() -> RefOr<Schema> {
    AnyOfBuilder::new()
        .item(<Vec<ItemsPageResponseItemsEntry> as PartialSchema>::schema())
        .item(<Vec<ItemsFullPageEntry> as PartialSchema>::schema())
        .into()
}

#[derive(utoipa::ToSchema)]
#[schema(description = "Pack-wide drops only.")]
pub(crate) struct ItemsDetailResponseAdventurePacksEntry {
    pub(crate) chest: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::AdventurePack]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) loot_type: Option<String>,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseArmor {
    pub(crate) adamantine_body: Option<i64>,
    pub(crate) arcane_spell_failure: Option<i64>,
    pub(crate) armor_bonus: Option<i64>,
    pub(crate) armor_check_penalty: Option<i64>,
    pub(crate) armor_type: String,
    pub(crate) damage_reduction: Option<i64>,
    pub(crate) max_dex_bonus: Option<i64>,
    pub(crate) mithral_body: Option<i64>,
    pub(crate) shield_bonus: Option<i64>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketOptionModifier {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct OptionCraftingRecipe {
    #[serde(flatten)]
    pub(crate) recipe: CraftingRecipe,
    #[schema(schema_with = item_references)]
    pub(crate) upgrades_items: Vec<EntityReference>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct OptionNoRecipeReason {
    #[schema(schema_with = item_reference)]
    pub(crate) item: EntityReference,
    pub(crate) no_recipe_reason: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SocketOption {
    pub(crate) no_recipe_reasons: Vec<OptionNoRecipeReason>,
    pub(crate) grants_sockets: Vec<SocketResponse>,
    pub(crate) crafting: Vec<OptionCraftingRecipe>,
    pub(crate) description: Option<String>,
    pub(crate) effects: Vec<EffectLine>,
    pub(crate) icon: Option<String>,
    pub(crate) min_level: Option<i64>,
    pub(crate) modifiers: Vec<SocketOptionModifier>,
    pub(crate) name: String,
    #[schema(schema_with = set_references)]
    pub(crate) sets: Vec<EntityReference>,
}

fn item_crafting_slot_name() -> RefOr<Schema> {
    described_schema::<Option<String>>(
        "The directly associated recipe group's name; null for mirror slots and legacy slots without a system.",
    )
}

fn item_crafting_slot_reason() -> RefOr<Schema> {
    described_schema::<Option<String>>(
        "The recorded reason for a legacy slot without a crafting system; null otherwise.",
    )
}

fn item_random_effect_reason() -> RefOr<Schema> {
    described_schema::<Option<String>>("The slot type's recorded explanation of the effect rolled on drop.")
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemAugmentSocket {
    pub(crate) sort_order: i64,
    #[schema(schema_with = slot_type_reference)]
    pub(crate) slot_type: EntityReference,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemCraftingSlot {
    pub(crate) sort_order: i64,
    #[schema(schema_with = slot_type_reference)]
    pub(crate) slot_type: EntityReference,
    #[schema(schema_with = item_crafting_slot_name)]
    pub(crate) name: Option<String>,
    #[schema(schema_with = optional_crafting_system)]
    pub(crate) crafting_system: Option<EntityReference>,
    #[schema(schema_with = optional_option_set)]
    pub(crate) option_set: Option<EntityReference>,
    pub(crate) options: Vec<SocketOption>,
    #[schema(schema_with = item_crafting_slot_reason)]
    pub(crate) not_crafting_reason: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemRandomEffect {
    pub(crate) sort_order: i64,
    #[schema(schema_with = slot_type_reference)]
    pub(crate) slot_type: EntityReference,
    #[schema(schema_with = optional_option_set)]
    pub(crate) option_set: Option<EntityReference>,
    pub(crate) options: Vec<SocketOption>,
    #[schema(schema_with = item_random_effect_reason)]
    pub(crate) not_crafting_reason: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseChallengePacksEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::AdventurePack]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseClickiesEntry {
    #[schema(required = true, schema_with = kinds::tag::<Self>)]
    pub(crate) kind: Option<String>,
    #[schema(required = true)]
    pub(crate) id: Option<i64>,
    #[schema(required = true, extensions(("x-entity-kinds" = json!(kinds::row_kinds::<Self>()))))]
    pub(crate) slug: Option<String>,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) icon: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseCraftingSystemsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::CraftingSystem]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseEventsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Event]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseQuestChainsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::QuestChain]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseQuestsEntry {
    pub(crate) chest: Option<String>,
    pub(crate) difficulties: Vec<String>,
    pub(crate) epic_level: Option<i64>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Quest]))))]
    pub(crate) slug: String,
    pub(crate) is_free_to_play: bool,
    pub(crate) is_raid: bool,
    pub(crate) is_rare: bool,
    pub(crate) level: i64,
    pub(crate) loot_type: Option<String>,
    pub(crate) name: String,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    #[schema(schema_with = optional_patron)]
    pub(crate) patron: Option<EntityReference>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseSagasEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Saga]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) name: String,
    pub(crate) tier: Option<String>,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseSet {
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Set]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseStarterRewardsEntry {
    pub(crate) character_level: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseVendorsEntry {
    #[schema(schema_with = optional_quest)]
    pub(crate) quest: Option<EntityReference>,
    #[schema(schema_with = optional_event)]
    pub(crate) event: Option<EntityReference>,
    pub(crate) price: Vec<CostLine>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Vendor]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) location: Option<String>,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponseWeapon {
    pub(crate) attack_abilities: Vec<String>,
    pub(crate) base_dice_bonus: Option<i64>,
    pub(crate) base_dice_count: Option<i64>,
    pub(crate) base_dice_sides: Option<i64>,
    pub(crate) critical: Option<String>,
    pub(crate) critical_multiplier: Option<i64>,
    pub(crate) critical_threat_range: Option<i64>,
    pub(crate) damage: Option<String>,
    pub(crate) damage_abilities: Vec<String>,
    pub(crate) damage_multiplier: Option<f64>,
    pub(crate) dr_bypass: Vec<String>,
    pub(crate) handedness: String,
    pub(crate) proficiency: Option<String>,
    pub(crate) weapon_type: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct ItemsDetailResponse {
    #[schema(schema_with = schema_notes)]
    pub(crate) notes: Vec<Note>,
    pub(crate) accepts_sentience: bool,
    pub(crate) adventure_packs: Vec<ItemsDetailResponseAdventurePacksEntry>,
    pub(crate) armor: Option<ItemsDetailResponseArmor>,
    pub(crate) augment_sockets: Vec<ItemAugmentSocket>,
    pub(crate) crafting_slots: Vec<ItemCraftingSlot>,
    pub(crate) random_effects: Vec<ItemRandomEffect>,
    pub(crate) category: String,
    pub(crate) challenge_packs: Vec<ItemsDetailResponseChallengePacksEntry>,
    pub(crate) clickies: Vec<ItemsDetailResponseClickiesEntry>,
    pub(crate) crafting_systems: Vec<ItemsDetailResponseCraftingSystemsEntry>,
    pub(crate) description: Option<String>,
    pub(crate) drop_location: Option<String>,
    pub(crate) effects: Vec<EffectLine>,
    pub(crate) enhancement_bonus: Option<i64>,
    pub(crate) events: Vec<ItemsDetailResponseEventsEntry>,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_legacy: bool,
    pub(crate) is_minor_artifact: bool,
    pub(crate) item_type: Option<String>,
    pub(crate) material: Option<String>,
    pub(crate) minimum_level: i64,
    pub(crate) modifiers: Vec<ItemsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) quest_chains: Vec<ItemsDetailResponseQuestChainsEntry>,
    pub(crate) quests: Vec<ItemsDetailResponseQuestsEntry>,
    pub(crate) race_required: Option<String>,
    pub(crate) sagas: Vec<ItemsDetailResponseSagasEntry>,
    #[schema(schema_with = pack_references)]
    pub(crate) packs: Vec<EntityReference>,
    pub(crate) sets: Vec<ItemsDetailResponseSet>,
    pub(crate) slot: String,
    pub(crate) sources: Vec<LootSource>,
    pub(crate) starter_rewards: Vec<ItemsDetailResponseStarterRewardsEntry>,
    pub(crate) vendors: Vec<ItemsDetailResponseVendorsEntry>,
    pub(crate) weapon: Option<ItemsDetailResponseWeapon>,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct OptionalBuffsPageResponseOptionalBuffsEntryModifiersEntryRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct OptionalBuffsPageResponseOptionalBuffsEntryModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

fn schema_qualified_icon() -> RefOr<Schema> {
    described_schema::<Option<String>>("Image path relative to /icons, without .png; null when artwork is unavailable.")
}

#[derive(utoipa::ToSchema)]
pub(crate) struct OptionalBuffsPageResponseOptionalBuffsEntry {
    pub(crate) description: String,
    #[schema(schema_with = schema_qualified_icon)]
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::OptionalBuff]))))]
    pub(crate) slug: String,
    pub(crate) modifiers: Vec<OptionalBuffsPageResponseOptionalBuffsEntryModifiersEntry>,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct OptionalBuffsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) optional_buffs: Vec<OptionalBuffsPageResponseOptionalBuffsEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct PatronsPageResponsePatronsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Patron]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct PatronsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) patrons: Vec<PatronsPageResponsePatronsEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestChainsPageResponseQuestChainsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::QuestChain]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[schema(schema_with = series_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) quest_count: i64,
    pub(crate) reward_count: i64,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestChainsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) quest_chains: Vec<QuestChainsPageResponseQuestChainsEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestChainsDetailResponseQuestsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Quest]))))]
    pub(crate) slug: String,
    pub(crate) level: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestChainsDetailResponseRewardsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    pub(crate) slot: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestChainsDetailResponse {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::QuestChain]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[schema(schema_with = series_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) quest_count: i64,
    pub(crate) quests: Vec<QuestChainsDetailResponseQuestsEntry>,
    pub(crate) reward_count: i64,
    pub(crate) rewards: Vec<QuestChainsDetailResponseRewardsEntry>,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestsPageResponseQuestsEntry {
    pub(crate) bestowed_by: Option<String>,
    pub(crate) difficulties: Vec<String>,
    pub(crate) epic_level: Option<i64>,
    pub(crate) epic_name: Option<String>,
    pub(crate) favor: Option<i64>,
    pub(crate) flagging: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Quest]))))]
    pub(crate) slug: String,
    pub(crate) is_challenge: bool,
    pub(crate) is_free_to_play: bool,
    pub(crate) is_raid: bool,
    pub(crate) legendary_level: Option<i64>,
    pub(crate) level: i64,
    pub(crate) max_level: Option<i64>,
    pub(crate) name: String,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    #[schema(schema_with = optional_patron)]
    pub(crate) patron: Option<EntityReference>,
    pub(crate) zone: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) quests: Vec<QuestsPageResponseQuestsEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestsDetailResponseQuestChainsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::QuestChain]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestsDetailResponseSagasEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Saga]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestsDetailResponse {
    pub(crate) augments: Vec<QuestsDetailResponseAugmentsEntry>,
    pub(crate) bestowed_by: Option<String>,
    pub(crate) difficulties: Vec<String>,
    pub(crate) epic_level: Option<i64>,
    pub(crate) epic_name: Option<String>,
    pub(crate) favor: Option<i64>,
    pub(crate) flagging: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Quest]))))]
    pub(crate) slug: String,
    pub(crate) is_challenge: bool,
    pub(crate) is_free_to_play: bool,
    pub(crate) is_raid: bool,
    pub(crate) items: Vec<QuestsDetailResponseItemsEntry>,
    pub(crate) legendary_level: Option<i64>,
    pub(crate) level: i64,
    pub(crate) max_level: Option<i64>,
    pub(crate) name: String,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    #[schema(schema_with = optional_patron)]
    pub(crate) patron: Option<EntityReference>,
    pub(crate) quest_chains: Vec<QuestsDetailResponseQuestChainsEntry>,
    pub(crate) sagas: Vec<QuestsDetailResponseSagasEntry>,
    pub(crate) zone: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RacesPageResponseRacesEntry {
    pub(crate) build_points: Vec<i64>,
    pub(crate) description: String,
    pub(crate) iconic_class: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Race]))))]
    pub(crate) slug: String,
    pub(crate) is_construct: bool,
    pub(crate) name: String,
    pub(crate) no_past_life: bool,
    pub(crate) short_name: String,
    pub(crate) skill_points: Option<i64>,
    pub(crate) starting_world: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RacesPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) races: Vec<RacesPageResponseRacesEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RacesDetailResponseAbilityModifiersEntry {
    pub(crate) modifier: i64,
    #[schema(schema_with = effect_reference)]
    pub(crate) stat: EntityReference,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RacesDetailResponseFeatSlotsEntry {
    pub(crate) feat_type: String,
    pub(crate) level: i64,
    pub(crate) update_list: Option<Vec<String>>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RacesDetailResponseFeatsEntry {
    pub(crate) acquire: String,
    pub(crate) description: Option<String>,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Feat]))))]
    pub(crate) slug: String,
    pub(crate) max_times_acquire: Option<i64>,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RacesDetailResponseGrantedFeatsEntry {
    pub(crate) id: Option<i64>,
    #[schema(required = true, extensions(("x-entity-kinds" = json!([EntityKind::Feat]))))]
    pub(crate) slug: Option<String>,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct RacesDetailResponse {
    pub(crate) ability_modifiers: Vec<RacesDetailResponseAbilityModifiersEntry>,
    pub(crate) auto_buy_skills: Vec<String>,
    pub(crate) build_points: Vec<i64>,
    pub(crate) description: String,
    pub(crate) feat_slots: Vec<RacesDetailResponseFeatSlotsEntry>,
    pub(crate) feats: Vec<RacesDetailResponseFeatsEntry>,
    pub(crate) granted_feats: Vec<RacesDetailResponseGrantedFeatsEntry>,
    pub(crate) iconic_class: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Race]))))]
    pub(crate) slug: String,
    pub(crate) is_construct: bool,
    pub(crate) name: String,
    pub(crate) no_past_life: bool,
    pub(crate) short_name: String,
    pub(crate) skill_points: Option<i64>,
    pub(crate) starting_world: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SagasPageResponseSagasEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Saga]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[schema(schema_with = series_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) quest_count: i64,
    pub(crate) reward_count: i64,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SagasPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) sagas: Vec<SagasPageResponseSagasEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SagasDetailResponseQuestsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Quest]))))]
    pub(crate) slug: String,
    pub(crate) level: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SagasDetailResponseRewardsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    pub(crate) slot: String,
    pub(crate) tier: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SagasDetailResponse {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Saga]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
    #[schema(schema_with = series_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) quest_count: i64,
    pub(crate) quests: Vec<SagasDetailResponseQuestsEntry>,
    pub(crate) reward_count: i64,
    pub(crate) rewards: Vec<SagasDetailResponseRewardsEntry>,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SentientGemsPageResponseSentientGemsEntry {
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::SentientGem]))))]
    pub(crate) slug: String,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SentientGemsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) sentient_gems: Vec<SentientGemsPageResponseSentientGemsEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsPageResponseSetsEntry {
    pub(crate) augment_count: i64,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Set]))))]
    pub(crate) slug: String,
    pub(crate) is_filigree_set: bool,
    pub(crate) item_count: i64,
    pub(crate) name: String,
    pub(crate) tier_count: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    #[schema(schema_with = schema_sets_page_rows)]
    pub(crate) sets: Vec<SetsPageResponseSetsEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsDetailResponseAugmentsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) min_level: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsDetailResponseFiligreesEntryModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsDetailResponseFiligreesEntry {
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Filigree]))))]
    pub(crate) slug: String,
    pub(crate) menu: String,
    pub(crate) modifiers: Vec<SetsDetailResponseFiligreesEntryModifiersEntry>,
    pub(crate) name: String,
    #[schema(schema_with = set_reference)]
    pub(crate) set: EntityReference,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsDetailResponseItemsEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    pub(crate) slot: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsDetailResponseTiersEntryModifiersEntry {
    pub(crate) amount_type: Option<String>,
    pub(crate) amounts: Option<Vec<f64>>,
    pub(crate) apply_as_item_effect: bool,
    pub(crate) bonus: Option<String>,
    pub(crate) bonus_type: Option<String>,
    pub(crate) cap: Option<String>,
    pub(crate) damage: Option<String>,
    pub(crate) dice_bonus: Option<Vec<f64>>,
    pub(crate) dice_damage: Option<String>,
    pub(crate) dice_number: Option<Vec<f64>>,
    pub(crate) dice_sides: Option<Vec<f64>>,
    pub(crate) display_name: Option<String>,
    pub(crate) effect_type: String,
    pub(crate) extra_types: Option<Vec<String>>,
    pub(crate) is_item_specific: bool,
    pub(crate) is_rare: bool,
    pub(crate) percent: bool,
    pub(crate) rank: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) sort_order: i64,
    pub(crate) stack_source: Option<String>,
    pub(crate) targets: Option<Vec<String>>,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsDetailResponseTiersEntry {
    pub(crate) effects: Vec<EffectLine>,
    pub(crate) equipped_count: i64,
    pub(crate) modifiers: Vec<SetsDetailResponseTiersEntryModifiersEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SetsDetailResponse {
    #[schema(schema_with = schema_notes)]
    pub(crate) notes: Vec<Note>,
    pub(crate) augments: Vec<SetsDetailResponseAugmentsEntry>,
    pub(crate) filigrees: Vec<SetsDetailResponseFiligreesEntry>,
    pub(crate) icon: Option<String>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Set]))))]
    pub(crate) slug: String,
    pub(crate) is_filigree_set: bool,
    pub(crate) items: Vec<SetsDetailResponseItemsEntry>,
    pub(crate) name: String,
    pub(crate) tiers: Vec<SetsDetailResponseTiersEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SpellsPageResponseSpellsEntry {
    pub(crate) cost: Option<i64>,
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Spell]))))]
    pub(crate) slug: String,
    pub(crate) max_caster_level: Option<i64>,
    pub(crate) metamagics: Option<Vec<String>>,
    pub(crate) name: String,
    pub(crate) schools: Option<Vec<String>>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SpellsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) spells: Vec<SpellsPageResponseSpellsEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SpellsDetailResponseClassesEntry {
    pub(crate) name: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Class]))))]
    pub(crate) slug: String,
    pub(crate) cost: Option<i64>,
    pub(crate) max_caster_level: Option<i64>,
    pub(crate) spell_level: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SpellsDetailResponseDamageEntry {
    pub(crate) base_dice_bonus: Option<i64>,
    pub(crate) base_dice_number: Option<i64>,
    pub(crate) base_dice_sides: Option<i64>,
    pub(crate) bonus_dice_bonus: Option<i64>,
    pub(crate) bonus_dice_number: Option<i64>,
    pub(crate) bonus_dice_sides: Option<i64>,
    pub(crate) damage: Option<String>,
    pub(crate) per_caster_levels: Option<i64>,
    pub(crate) spell_power: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SpellsDetailResponseDcsEntry {
    pub(crate) amount: Option<Vec<f64>>,
    pub(crate) casting_stat_mod: bool,
    pub(crate) dc_type: String,
    pub(crate) dc_versus: String,
    pub(crate) mod_abilities: Option<Vec<String>>,
    pub(crate) schools: Option<Vec<String>>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct SpellsDetailResponse {
    pub(crate) classes: Vec<SpellsDetailResponseClassesEntry>,
    pub(crate) cost: Option<i64>,
    pub(crate) damage: Vec<SpellsDetailResponseDamageEntry>,
    pub(crate) dcs: Vec<SpellsDetailResponseDcsEntry>,
    pub(crate) description: String,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Spell]))))]
    pub(crate) slug: String,
    pub(crate) max_caster_level: Option<i64>,
    pub(crate) metamagics: Option<Vec<String>>,
    pub(crate) modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) schools: Option<Vec<String>>,
    pub(crate) stances: Vec<FeatsDetailResponseStancesEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct StancesPageResponseStancesEntryRequirementsEntry {
    pub(crate) group_index: i64,
    pub(crate) group_kind: String,
    pub(crate) items: Option<Vec<String>>,
    pub(crate) req_type: String,
    pub(crate) value: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct StancesPageResponseStancesEntry {
    pub(crate) auto_controlled: bool,
    pub(crate) description: String,
    pub(crate) group_name: String,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Stance]))))]
    pub(crate) slug: String,
    pub(crate) incompatible: Option<Vec<String>>,
    pub(crate) modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) requirements: Vec<StancesPageResponseStancesEntryRequirementsEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct StancesPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) stances: Vec<StancesPageResponseStancesEntry>,
    pub(crate) total: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct VendorsPageResponseVendorsEntry {
    pub(crate) augment_count: i64,
    #[schema(schema_with = optional_quest)]
    pub(crate) quest: Option<EntityReference>,
    #[schema(schema_with = optional_event)]
    pub(crate) event: Option<EntityReference>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Vendor]))))]
    pub(crate) slug: String,
    pub(crate) item_count: i64,
    pub(crate) location: Option<String>,
    pub(crate) name: String,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct VendorsPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
    pub(crate) vendors: Vec<VendorsPageResponseVendorsEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct VendorsDetailResponseItemsEntry {
    pub(crate) price: Vec<CostLine>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Item]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) minimum_level: i64,
    pub(crate) name: String,
    pub(crate) slot: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct VendorsDetailResponse {
    pub(crate) augment_count: i64,
    pub(crate) augments: Vec<VendorsDetailResponseAugmentsEntry>,
    #[schema(schema_with = optional_quest)]
    pub(crate) quest: Option<EntityReference>,
    #[schema(schema_with = optional_event)]
    pub(crate) event: Option<EntityReference>,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Vendor]))))]
    pub(crate) slug: String,
    pub(crate) item_count: i64,
    pub(crate) items: Vec<VendorsDetailResponseItemsEntry>,
    #[schema(schema_with = schema_cost_item_lists)]
    pub(crate) item_lists: Vec<ItemListDefinition>,
    #[schema(schema_with = schema_cost_item_rules)]
    pub(crate) item_rules: Vec<ItemRuleDefinition>,
    pub(crate) location: Option<String>,
    pub(crate) name: String,
    #[schema(schema_with = optional_pack)]
    pub(crate) pack: Option<EntityReference>,
    pub(crate) wiki_url: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct WeaponAbilitiesPageResponseWeaponAbilitiesEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Effect]))))]
    pub(crate) slug: String,
    pub(crate) attack_item_count: i64,
    pub(crate) damage_item_count: i64,
    pub(crate) name: String,
    pub(crate) sort_order: i64,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct WeaponAbilitiesPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
    pub(crate) weapon_abilities: Vec<WeaponAbilitiesPageResponseWeaponAbilitiesEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct WeaponTypesPageResponseWeaponTypesEntry {
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::WeaponType]))))]
    pub(crate) slug: String,
    pub(crate) is_shield: bool,
    pub(crate) name: String,
    pub(crate) proficiency: Option<String>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct WeaponTypesPageResponse {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
    pub(crate) total: i64,
    pub(crate) weapon_types: Vec<WeaponTypesPageResponseWeaponTypesEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EnhancementTreesDetailResponseEnhancementsEntrySelectionsEntry {
    pub(crate) attack: Option<FeatsDetailResponseAttack>,
    pub(crate) cooldown_seconds: Option<i64>,
    pub(crate) cost_per_rank: Vec<i64>,
    pub(crate) dcs: Vec<EnhancementTreesDetailResponseEnhancementsEntryDcsEntry>,
    pub(crate) description: Option<String>,
    pub(crate) duration_seconds: Option<i64>,
    pub(crate) follow_on_modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) icon: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::EnhancementSelection]))))]
    pub(crate) slug: String,
    pub(crate) is_clickie: bool,
    pub(crate) min_spent: Option<i64>,
    pub(crate) modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
    pub(crate) name: String,
    pub(crate) ranks: Option<i64>,
    pub(crate) requirements: Vec<AugmentsDetailResponseModifiersEntryRequirementsEntry>,
    pub(crate) stances: Vec<FeatsDetailResponseStancesEntry>,
    pub(crate) this_attack_modifiers: Vec<AugmentsDetailResponseModifiersEntry>,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct QuestsDetailResponseAugmentsEntry {
    #[schema(schema_with = optional_vendor)]
    pub(crate) vendor: Option<EntityReference>,
    pub(crate) price: Vec<CostLine>,
    pub(crate) chest: Option<String>,
    pub(crate) family: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) loot_type: Option<String>,
    pub(crate) min_level: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct AdventurePacksDetailResponseAugmentsEntry {
    pub(crate) chest: Option<String>,
    pub(crate) family: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) loot_type: String,
    pub(crate) min_level: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct VendorsDetailResponseAugmentsEntry {
    pub(crate) price: Vec<CostLine>,
    pub(crate) family: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) min_level: i64,
    pub(crate) name: String,
}

#[derive(utoipa::ToSchema)]
pub(crate) struct EventsDetailResponseAugmentsEntry {
    #[schema(schema_with = optional_vendor)]
    pub(crate) vendor: Option<EntityReference>,
    pub(crate) price: Vec<CostLine>,
    pub(crate) family: String,
    pub(crate) id: i64,
    #[schema(extensions(("x-entity-kinds" = json!([EntityKind::Augment]))))]
    pub(crate) slug: String,
    pub(crate) is_rare: bool,
    pub(crate) min_level: i64,
    pub(crate) name: String,
}

fn schema_effects_page_rows() -> RefOr<Schema> {
    AnyOfBuilder::new()
        .item(<Vec<EffectsPageResponseEffectsEntry> as PartialSchema>::schema())
        .item(<Vec<EffectsDetailResponse> as PartialSchema>::schema())
        .into()
}

fn schema_sets_page_rows() -> RefOr<Schema> {
    AnyOfBuilder::new()
        .item(<Vec<SetsPageResponseSetsEntry> as PartialSchema>::schema())
        .item(<Vec<SetsDetailResponse> as PartialSchema>::schema())
        .into()
}
