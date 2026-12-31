use crate::db::RowSearch;
pub(super) mod matching;
mod search_evidence;
pub(crate) use search_evidence::{ItemSearch, RelatedMatches};
pub(crate) mod records;
pub(super) mod slot_choices;

use super::vocabularies::VocabularySource;
use super::ValueVocabulary;

use crate::db::{
    convert_to_booleans, paged_query, paged_rows_with_filter, paged_table_json, reference_columns, reference_object,
    TableListSource, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{
    declare_list_parameters, declare_query_parameters, repeated_key_values, ApiQuery, EntityFilter, EFFECT_NAME_SEARCH,
    NAME_SEARCH,
};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::{EntityKind, ItemCategory};

use matching::{declare_match_filters, MatchSourceParameters};
use serde_json::Value;

use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

fn slot_collection_key(kind: ddo_model::enums::SlotTypeKind) -> &'static str {
    match kind {
        ddo_model::enums::SlotTypeKind::AugmentSocket => "augment_sockets",
        ddo_model::enums::SlotTypeKind::CraftingSlot => "crafting_slots",
        ddo_model::enums::SlotTypeKind::RandomEffect => "random_effects",
    }
}

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(items))
        .routes(routes!(item_detail))
        .routes(routes!(equipment_slots))
        .routes(routes!(weapon_types))
        .routes(routes!(weapon_abilities))
        .routes(routes!(item_materials))
        .routes(routes!(damage_types))
        .routes(routes!(augment_slot_types))
        .routes(routes!(augment_slot_type_detail))
}

declare_match_filters! {
    pub(super) struct ItemFilters {
        #[serde(default)]
        pub slug: EntityFilter<true>,
        #[serde(default, deserialize_with = "repeated_key_values")]
        pub slot: Vec<String>,
        #[serde(default, deserialize_with = "repeated_key_values")]
        pub category: Vec<String>,
        #[serde(default, deserialize_with = "repeated_key_values")]
        pub attack_ability: Vec<String>,
        pub attack_ability_match: Option<String>,
        #[serde(default, deserialize_with = "repeated_key_values")]
        pub damage_ability: Vec<String>,
        pub damage_ability_match: Option<String>,
        #[serde(default, deserialize_with = "repeated_key_values")]
        pub material: Vec<String>,
        #[serde(default, deserialize_with = "repeated_key_values")]
        pub socket: Vec<String>,
        pub socket_match: Option<String>,
        pub min_level: Option<i64>,
        pub max_level: Option<i64>,
        #[serde(default, deserialize_with = "repeated_key_values")]
        pub pack: Vec<String>,
        pub pack_match: Option<String>,
        #[serde(default)]
        pub crafting_system: EntityFilter,
        pub crafting_system_match: Option<String>,
        pub raid: Option<bool>,
        pub rare: Option<bool>,
        #[serde(default)]
        pub quest: EntityFilter,
        pub quest_match: Option<String>,
        #[serde(default)]
        pub quest_chain: EntityFilter,
        pub quest_chain_match: Option<String>,
        #[serde(default)]
        pub saga: EntityFilter,
        pub saga_match: Option<String>,
        pub include_legacy: Option<bool>,
        pub view: Option<String>,
    }
    vocabularies: {
        slug => ItemSlugs, "Repeat current or redirected slugs or numeric ids from /v1/items to match any; unknown values are ignored and omitted applies no filter.",
        slot => EquipmentSlots, "Repeat equipment slot names from /v1/equipment-slots to match any; omitted applies no filter.",
        category => ItemCategories, "Repeat Armor, Shield, Weapon, Jewelry or Clothing to match any; omitted applies no filter.",
        attack_ability => WeaponAbilities, "Repeat exact names from /v1/weapon-abilities to match a weapon's attack abilities; omitted applies no filter.",
        damage_ability => WeaponAbilities, "Repeat exact names from /v1/weapon-abilities to match a weapon's damage abilities; omitted applies no filter.",
        material => ItemMaterials, "Repeat names from /v1/item-materials to match any material; omitted applies no filter.",
        socket => AugmentSlotTypes, "Repeat case-insensitive names from /v1/augment-slot-types to match item sockets; omitted applies no filter."; menu = ItemSocketMenu,
        crafting_system => ItemCraftingSystems, "Repeat current or redirected slugs or numeric ids from /v1/crafting-systems?has_items=true to match items made or upgraded; omitted applies no filter.",
        pack => AdventurePacks, "Repeat pack names from /v1/adventure-packs to match any item source, including each quest's pack for a saga or chain, which counts as Free to Play only when all its quests are free.",
        quest => Quests, "Repeat current or redirected slugs or numeric ids from /v1/quests to match their item drops and vendor offers; omitted applies no filter."; menu = RaidQuests,
        quest_chain => QuestChains, "Repeat current or redirected slugs or numeric ids from /v1/quest-chains to match end rewards; omitted applies no filter.",
        saga => Sagas, "Repeat current or redirected slugs or numeric ids from /v1/sagas to match end rewards; omitted applies no filter.",
        view => RecordViews, "Use `summary` (default) for compact rows or `full` for detail records; full pages cap at 50 rows."; example = "full",
    }
    matchable: ["attack_ability", "damage_ability", "socket", "pack", "crafting_system", "quest", "quest_chain", "saga"]
    single_value_match: ["slot", "category", "material"]
}

pub(super) fn item_categories_vocabulary() -> VocabularySource {
    VocabularySource::of_names(ItemCategory::ALL.iter().map(|category| category.as_str()))
}

pub(super) fn item_slugs_vocabulary() -> VocabularySource {
    VocabularySource::new("slug", &["slug"], "SELECT slug FROM items")
        .for_entities(ddo_model::enums::EntityKind::Item)
        .without_accepted_values()
        .without_menu()
}

pub(super) fn record_views_vocabulary() -> VocabularySource {
    VocabularySource::of_names(["summary", "full"]).without_menu()
}

macro_rules! member_set_order {
    () => {
        "(s.name <> i.set_bonus), s.name"
    };
}
const MEMBER_SET_ORDER: &str = member_set_order!();

fn raid_source(sources: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM {sources} ql WHERE ql.item_id = i.id AND ql.kind = 'quest' AND ql.loot_type = 'raid')"
    )
}

fn rare_source(sources: &str) -> String {
    format!("EXISTS (SELECT 1 FROM {sources} ql WHERE ql.item_id = i.id AND ql.kind IN ('quest', 'adventure_pack') AND ql.is_rare)")
}

pub(crate) fn item_list_columns(sources: &str, only_for_sort: Option<&[String]>) -> String {
    let mut columns =
        "i.id, i.slug, i.name, es.name AS slot, i.item_category AS category, i.item_type, i.minimum_level,
                       i.enhancement_bonus, i.icon, i.is_legacy"
            .to_owned();
    if only_for_sort.is_some() {
        columns.push_str(", i.set_bonus");
    } else {
        let set = reference_object(EntityKind::Set, "s", &["id"]);
        columns.push_str(&format!(
            ", (SELECT json_group_array({set} ORDER BY {MEMBER_SET_ORDER})
               FROM set_bonus_items member JOIN set_bonuses s ON s.id = member.set_id
               WHERE member.item_id = i.id) AS sets"
        ));
    }
    for (alias, expression) in [("is_raid", raid_source(sources)), ("is_rare", rare_source(sources))] {
        if only_for_sort.is_none_or(|keys| {
            keys.iter().any(|key| ITEMS_SORT_FIELDS.contains(&(key.strip_prefix('-').unwrap_or(key), alias)))
        }) {
            columns.push_str(&format!(", {expression} AS {alias}"));
        }
    }
    columns
}

pub(crate) const ITEMS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "i.name"),
    ("slug", "i.slug"),
    ("id", "i.id"),
    ("minimum_level", "i.minimum_level"),
    ("slot", "es.name"),
    ("category", "i.item_category"),
    ("attack_ability", "(SELECT w.attack_modifier FROM item_weapon_stats w WHERE w.item_id = i.id)"),
    ("damage_ability", "(SELECT w.damage_modifier FROM item_weapon_stats w WHERE w.item_id = i.id)"),
    ("material", "(SELECT m.name FROM item_materials m WHERE m.id = i.material_id)"),
    (
        "socket",
        "(SELECT MIN(t.label) FROM item_augment_slots s JOIN augment_slot_types t ON t.id = s.slot_id WHERE s.item_id = i.id)",
    ),
    ("pack", "(SELECT first_pack.name FROM (
        SELECT packs.item_id, MIN(p.name) AS name FROM loot_adventure_packs packs
        JOIN adventure_packs p ON p.id = packs.pack_id GROUP BY packs.item_id
    ) first_pack WHERE first_pack.item_id = i.id)"),
    ("crafting_system", "(SELECT MIN(crafting_system_id) FROM crafting_system_items WHERE item_id = i.id)"),
    ("set", concat!("(SELECT s.name FROM set_bonus_items member JOIN set_bonuses s ON s.id = member.set_id
        WHERE member.item_id = i.id ORDER BY ", member_set_order!(), " LIMIT 1)")),
    ("enhancement_bonus", "i.enhancement_bonus"),
    ("icon", "icon"),
    ("is_legacy", "is_legacy"),
    ("is_raid", "is_raid"),
    ("is_rare", "is_rare"),
    ("item_type", "item_type"),
    ("min_level", "i.minimum_level"),
    ("max_level", "i.minimum_level"),
    ("raid", "is_raid"),
    ("rare", "is_rare"),
    ("quest", "first_quest.quest_id"),
    ("quest_chain", "(SELECT MIN(chain_id) FROM sources WHERE item_id = i.id AND kind = 'quest_chain')"),
    ("saga", "(SELECT MIN(saga_id) FROM sources WHERE item_id = i.id AND kind = 'saga')"),
    (
        "bonus",
        "(SELECT MIN(e.name) FROM item_effects ie JOIN effects e ON e.id = ie.effect_id WHERE ie.item_id = i.id)",
    ),
];

declare_list_parameters!(
    ItemsParameters,
    ITEMS_SORT_FIELDS,
    "",
    EFFECT_NAME_SEARCH.within("the item's card text and the names and bonuses of its sets and compatible choices")
);

#[utoipa::path(
    get,
    path = "/v1/items",
    tag = "items",
    summary = "List items",
    description = "Lists equipment matching the declared filters; `view=full` returns complete item details.",
    params(
        ItemsParameters,
        ItemFilters,
        MatchSourceParameters,
        ("min_level" = Option<i64>, Query, description = "Minimum item level to include."),
        ("max_level" = Option<i64>, Query, description = "Maximum item level to include."),
        ("raid" = Option<bool>, Query, description = "Use true to keep items from raid quests."),
        ("rare" = Option<bool>, Query, description = "Use true to keep rare loot from quests or packs."),
        ("include_legacy" = Option<bool>, Query, description = "Use true to include legacy item versions in the list."),
    ),
    responses(
        (status = 200, description = "`total`, `limit`, `offset` and the `items` page", body = crate::routes::v1::response_schemas::ItemsPageResponse),
        (status = 400, description = "Unknown filter value, or an unknown or malformed query parameter", body = crate::error::ErrorBody)
    )
)]
async fn items(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<ItemFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let full_view = filters.view.as_deref() == Some("full");
            let mut query = query;
            if full_view {
                query.limit = Some(query.limit.unwrap_or(50).min(50));
            }
            let mut where_clause = WhereClause::default();
            if filters.slug.is_present() {
                where_clause.add_bound_list_condition("i.id IN (?)", filters.slug.ids().iter().copied());
            }
            if filters.include_legacy != Some(true) {
                where_clause.add_condition("NOT i.is_legacy");
            }
            let (ranks, search_order, search) = where_clause.add_item_search(db, &query.q, !query.sort.is_empty())?;
            where_clause.add_repeated_filter("es.name IN (?)", "es.name = ?", &filters.slot, None);
            where_clause.add_repeated_filter("i.item_category IN (?)", "i.item_category = ?", &filters.category, None);
            for (role, abilities, mode) in [
                ("attack", &filters.attack_ability, filters.attack_ability_match.as_deref()),
                ("damage", &filters.damage_ability, filters.damage_ability_match.as_deref()),
            ] {
                where_clause.add_repeated_filter(
                    &format!("EXISTS (SELECT 1 FROM item_weapon_abilities wa WHERE wa.item_id = i.id AND wa.role = '{role}' AND wa.ability IN (?))"),
                    &format!("EXISTS (SELECT 1 FROM item_weapon_abilities wa WHERE wa.item_id = i.id AND wa.role = '{role}' AND wa.ability = ?)"),
                    abilities, mode,
                );
            }
            where_clause.add_repeated_filter(
                "i.material_id IN (SELECT id FROM item_materials WHERE name IN (?))",
                "i.material_id IN (SELECT id FROM item_materials WHERE name = ?)",
                &filters.material, None,
            );
            where_clause.add_repeated_filter(
                "EXISTS (SELECT 1 FROM item_augment_slots s JOIN augment_slot_types t ON t.id = s.slot_id WHERE s.item_id = i.id AND t.label IN (?))",
                "EXISTS (SELECT 1 FROM item_augment_slots s JOIN augment_slot_types t ON t.id = s.slot_id WHERE s.item_id = i.id AND t.label = ?)",
                &filters.socket, filters.socket_match.as_deref(),
            );
            if let Some(min_level) = filters.min_level {
                where_clause.add_bound_condition("i.minimum_level >= ?", min_level);
            }
            if let Some(max_level) = filters.max_level {
                where_clause.add_bound_condition("i.minimum_level <= ?", max_level);
            }
            where_clause.add_repeated_filter(
                "i.id IN (SELECT packs.item_id FROM loot_adventure_packs packs JOIN adventure_packs ap ON ap.id = packs.pack_id WHERE ap.name IN (?))",
                "i.id IN (SELECT packs.item_id FROM loot_adventure_packs packs JOIN adventure_packs ap ON ap.id = packs.pack_id WHERE ap.name = ?)",
                &filters.pack, filters.pack_match.as_deref(),
            );
            where_clause.add_repeated_filter(
                "i.id IN (SELECT reach.item_id FROM crafting_system_items reach WHERE reach.crafting_system_id IN (?))",
                "i.id IN (SELECT reach.item_id FROM crafting_system_items reach WHERE reach.crafting_system_id = ?)",
                filters.crafting_system.ids(), filters.crafting_system_match.as_deref(),
            );
            let matches = filters.resolved_matches(db)?;
            matches.add_conditions(&mut where_clause);
            if filters.raid == Some(true) {
                where_clause.add_condition(&raid_source("sources"));
            }
            if filters.rare == Some(true) {
                where_clause.add_condition(&rare_source("sources"));
            }
            where_clause.add_repeated_filter(
                "i.id IN (SELECT d.item_id FROM source_places d WHERE d.quest_id IN (?))",
                "i.id IN (SELECT d.item_id FROM source_places d WHERE d.quest_id = ?)",
                filters.quest.ids(), filters.quest_match.as_deref(),
            );
            where_clause.add_repeated_filter(
                "i.id IN (SELECT d.item_id FROM sources d WHERE d.kind = 'quest_chain' AND d.chain_id IN (?))",
                "i.id IN (SELECT d.item_id FROM sources d WHERE d.kind = 'quest_chain' AND d.chain_id = ?)",
                filters.quest_chain.ids(), filters.quest_chain_match.as_deref(),
            );
            where_clause.add_repeated_filter(
                "i.id IN (SELECT d.item_id FROM sources d WHERE d.kind = 'saga' AND d.saga_id IN (?))",
                "i.id IN (SELECT d.item_id FROM sources d WHERE d.kind = 'saga' AND d.saga_id = ?)",
                filters.saga.ids(), filters.saga_match.as_deref(),
            );
            let columns = if ranks.is_empty() {
                item_list_columns("sources", Some(&query.sort))
            } else {
                "i.id".to_owned()
            };
            let mut from = format!("{ranks}items i JOIN equipment_slots es ON es.id = i.slot_id");
            if query.sort.iter().any(|key| matches!(key.as_str(), "quest" | "-quest")) {
                from.push_str(" LEFT JOIN (
                    SELECT CAST(item_id AS INTEGER) AS item_id, MIN(quest_id) AS quest_id FROM source_places
                    WHERE quest_id IS NOT NULL GROUP BY item_id
                ) first_quest ON first_quest.item_id = i.id");
            }
            let mut page = paged_query(
                db,
                &columns,
                &from,
                &query,
                &search_order.then("i.name"),
                ITEMS_SORT_FIELDS,
                &where_clause,
            )?;
            let item_ids = crate::db::row_ids(&page.rows);
            if full_view {
                let mut records = records::item_records(db, &item_ids)?;
                page.rows = item_ids
                    .into_iter()
                    .map(|id| records.remove(&id).ok_or(ApiError::NotFound))
                    .collect::<Result<Vec<_>, _>>()?;
            } else {
                let columns = item_list_columns("page_sources", None);
                page.rows = crate::db::json_rows(
                    db,
                    &format!("WITH page_sources AS MATERIALIZED (
                                SELECT item_id,kind,loot_type,is_rare FROM sources WHERE item_id IN (SELECT value FROM json_each(?1))
                              )
                              SELECT {columns} FROM json_each(?1) page CROSS JOIN items i
                              JOIN equipment_slots es ON es.id=i.slot_id WHERE i.id=page.value ORDER BY page.key"),
                    [serde_json::to_string(&item_ids).unwrap()],
                )?;
                let mut packs = records::item_packs(db, &item_ids)?;
                for item in &mut page.rows {
                    let id = item["id"].as_i64().unwrap();
                    item["packs"] = Value::Array(packs.remove(&id).unwrap_or_default());
                    convert_to_booleans(item, &["is_raid", "is_rare", "is_legacy"]);
                }
            }
            search_evidence::attach(db, &mut page.rows, search, matches)?;
            if !full_view {
                for item in &mut page.rows {
                    for set in item["sets"].as_array_mut().unwrap() {
                        *set = crate::db::EntityReference::project(set);
                    }
                }
            }
            Ok(Json(page.into_json("items")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/items/{slug}",
    tag = "items",
    summary = "Get an item",
    description = "Returns an item with rendered effects, sockets, modifiers and drop sources.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")), responses((status = 200, description = "The item with its child collections", body = crate::routes::v1::response_schemas::ItemsDetailResponse), (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No item has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn item_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, records::item_records).map(Json)).await
}

pub(super) fn equipment_slots_vocabulary() -> VocabularySource {
    VocabularySource::new("name", &["name"], "SELECT name,sort_order FROM equipment_slots")
        .listed_by(&["sort_order"])
        .served_by("/v1/equipment-slots", "equipment_slots")
}

const EQUIPMENT_SLOTS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("sort_order", "listed.sort_order"),
    ("category", "listed.category"),
];

declare_list_parameters!(EquipmentSlotsParameters, EQUIPMENT_SLOTS_SORT_FIELDS, "", NAME_SEARCH);

#[utoipa::path(
    get,
    path = "/v1/equipment-slots",
    tag = "items",
    summary = "List equipment slots",
    description = "Lists equipment slots, their categories and display order.",
    params(
        EquipmentSlotsParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `equipment_slots` page", body = crate::routes::v1::response_schemas::EquipmentSlotsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn equipment_slots(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: "SELECT id, name, sort_order, category FROM equipment_slots",
            rows_key: "equipment_slots",
            search: ValueVocabulary::EquipmentSlots.search(),
            default_order: ValueVocabulary::EquipmentSlots.default_order(),
            sortable_fields: EQUIPMENT_SLOTS_SORT_FIELDS,
            flag_columns: &[],
        },
    )
    .await
}

const WEAPON_TYPES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("proficiency", "listed.proficiency"),
    ("is_shield", "is_shield"),
];

declare_list_parameters!(WeaponTypesParameters, WEAPON_TYPES_SORT_FIELDS, "", NAME_SEARCH);

#[utoipa::path(
    get,
    path = "/v1/weapon-types",
    tag = "items",
    summary = "List weapon types",
    description = "Lists weapon and shield types with proficiency and shield status.",
    params(
        WeaponTypesParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `weapon_types` page", body = crate::routes::v1::response_schemas::WeaponTypesPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn weapon_types(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: "SELECT wt.id, wt.name, p.name AS proficiency, wt.is_shield FROM weapon_types wt
                         LEFT JOIN weapon_proficiencies p ON p.id = wt.proficiency_id",
            rows_key: "weapon_types",
            search: RowSearch::Name("listed.name"),
            default_order: "listed.name",
            sortable_fields: WEAPON_TYPES_SORT_FIELDS,
            flag_columns: &["is_shield"],
        },
    )
    .await
}

pub(super) fn weapon_abilities_vocabulary() -> VocabularySource {
    VocabularySource::new(
        "name",
        &["sort_order"],
        format!(
            "SELECT e.id, e.slug, e.name, {} AS sort_order FROM effects e
                 WHERE e.is_stat = 1 AND e.category = 'ability'",
            ddo_model::stats::ability_sort_order_sql()
        ),
    )
    .with_counted_listing(
        |vocabulary| {
            format!(
                "{vocabulary}.*, COALESCE(counted.attack_item_count, 0) AS attack_item_count,
             COALESCE(counted.damage_item_count, 0) AS damage_item_count"
            )
        },
        |vocabulary| {
            format!(
                "LEFT JOIN (
                SELECT wa.ability,
                    COUNT(DISTINCT wa.item_id) FILTER (WHERE wa.role = 'attack') AS attack_item_count,
                    COUNT(DISTINCT wa.item_id) FILTER (WHERE wa.role = 'damage') AS damage_item_count
                FROM item_weapon_abilities wa JOIN items i ON i.id = wa.item_id
                WHERE NOT i.is_legacy GROUP BY wa.ability
            ) counted ON counted.ability = {vocabulary}.name"
            )
        },
    )
    .served_by("/v1/weapon-abilities", "weapon_abilities")
}

const WEAPON_ABILITIES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.slug"),
    ("id", "listed.id"),
    ("sort_order", "listed.sort_order"),
    ("attack_item_count", "listed.attack_item_count"),
    ("damage_item_count", "listed.damage_item_count"),
];

declare_list_parameters!(WeaponAbilitiesParameters, WEAPON_ABILITIES_SORT_FIELDS, "", NAME_SEARCH);

#[utoipa::path(
    get, path = "/v1/weapon-abilities", tag = "items", summary = "List weapon abilities",
    description = "Lists the six abilities in game order with non-legacy weapon counts for attack and damage.",
    params(WeaponAbilitiesParameters),
    responses(
        (status = 200, description = "The weapon abilities page with attack and damage item counts", body = super::response_schemas::WeaponAbilitiesPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn weapon_abilities(
    State(state): State<AppState>,
    ApiQuery(query, _): ApiQuery,
) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: ValueVocabulary::WeaponAbilities.select_sql(),
            rows_key: "weapon_abilities",
            search: ValueVocabulary::WeaponAbilities.search(),
            default_order: ValueVocabulary::WeaponAbilities.default_order(),
            sortable_fields: WEAPON_ABILITIES_SORT_FIELDS,
            flag_columns: &[],
        },
    )
    .await
}

pub(super) fn item_materials_vocabulary() -> VocabularySource {
    VocabularySource::new("name", &["sort_order", "name"], "SELECT id, name, sort_order FROM item_materials")
        .with_counted_listing(
            |vocabulary| {
                format!("{vocabulary}.name, {vocabulary}.sort_order, COALESCE(counted.item_count, 0) AS item_count")
            },
            |vocabulary| {
                format!(
                    "LEFT JOIN (
                SELECT material_id, COUNT(*) AS item_count FROM items WHERE NOT is_legacy GROUP BY material_id
            ) counted ON counted.material_id = {vocabulary}.id"
                )
            },
        )
        .served_by("/v1/item-materials", "item_materials")
}

const ITEM_MATERIALS_SORT_FIELDS: &[(&str, &str)] =
    &[("name", "listed.name"), ("sort_order", "listed.sort_order"), ("item_count", "listed.item_count")];

declare_list_parameters!(ItemMaterialsParameters, ITEM_MATERIALS_SORT_FIELDS, "", NAME_SEARCH);

#[utoipa::path(
    get, path = "/v1/item-materials", tag = "items", summary = "List item materials",
    description = "Lists item materials with their display order and non-legacy item counts.",
    params(ItemMaterialsParameters),
    responses(
        (status = 200, description = "The item materials page with item counts", body = super::response_schemas::ItemMaterialsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn item_materials(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: ValueVocabulary::ItemMaterials.select_sql(),
            rows_key: "item_materials",
            search: ValueVocabulary::ItemMaterials.search(),
            default_order: ValueVocabulary::ItemMaterials.default_order(),
            sortable_fields: ITEM_MATERIALS_SORT_FIELDS,
            flag_columns: &[],
        },
    )
    .await
}

const DAMAGE_TYPES_SORT_FIELDS: &[(&str, &str)] =
    &[("name", "listed.name"), ("slug", "listed.name"), ("id", "listed.id"), ("category", "listed.category")];

declare_list_parameters!(DamageTypesParameters, DAMAGE_TYPES_SORT_FIELDS, "", NAME_SEARCH);

#[utoipa::path(
    get,
    path = "/v1/damage-types",
    tag = "items",
    summary = "List damage types",
    description = "Lists damage types and their categories.",
    params(
        DamageTypesParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `damage_types` page", body = crate::routes::v1::response_schemas::DamageTypesPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn damage_types(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: "SELECT id, name, category FROM damage_types",
            rows_key: "damage_types",
            search: RowSearch::Name("listed.name"),
            default_order: "listed.name",
            sortable_fields: DAMAGE_TYPES_SORT_FIELDS,
            flag_columns: &[],
        },
    )
    .await
}

pub(super) fn augment_slot_types_vocabulary() -> VocabularySource {
    VocabularySource::new(
        "name",
        &["family", "name"],
        "SELECT id, slug, label AS name, family, variant, qualifier, not_crafting_reason FROM augment_slot_types",
    )
    .with_counted_listing(
        |vocabulary| {
            let system = reference_columns(EntityKind::CraftingSystem, "system", "crafting_system");
            format!("{vocabulary}.*, kind.kind, {system}, COALESCE(counted.item_count, 0) AS item_count")
        },
        |vocabulary| {
            format!(
                "JOIN slot_type_kinds kind ON kind.slot_id = {vocabulary}.id
                LEFT JOIN crafting_systems system ON system.id = kind.crafting_system_id
                LEFT JOIN (
                SELECT s.slot_id, COUNT(DISTINCT s.item_id) AS item_count
                FROM item_augment_slots s JOIN items i ON i.id = s.item_id
                WHERE NOT i.is_legacy GROUP BY s.slot_id
            ) counted ON counted.slot_id = {vocabulary}.id"
            )
        },
    )
    .served_by("/v1/augment-slot-types", "augment_slot_types")
    .case_insensitive()
}

declare_query_parameters! {
    struct AugmentSlotTypeFilters {
        #[serde(default, deserialize_with = "repeated_key_values")]
        family: Vec<String>,
    }
    vocabularies: {
        family => AugmentSlotFamilies, "Repeat family names present in /v1/augment-slot-types to match any; omitted includes every family.",
    }
}

pub(super) fn augment_slot_families_vocabulary() -> VocabularySource {
    VocabularySource::new("family", &["family"], "SELECT DISTINCT family FROM augment_slot_types")
        .distinct_column()
        .served_by("/v1/augment-slot-types", "augment_slot_types")
}

const AUGMENT_SLOT_TYPES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("family", "listed.family"),
    ("kind", "listed.kind"),
    ("variant", "listed.variant"),
    ("qualifier", "listed.qualifier"),
    ("label", "listed.name"),
    ("crafting_system", "listed.\"crafting_system.name\""),
    ("not_crafting_reason", "not_crafting_reason"),
    ("item_count", "listed.item_count"),
];

declare_list_parameters!(AugmentSlotTypesParameters, AUGMENT_SLOT_TYPES_SORT_FIELDS, "", NAME_SEARCH);

#[utoipa::path(
    get,
    path = "/v1/augment-slot-types",
    tag = "items",
    summary = "List augment slot types",
    description = "Lists socket names, their family, variant and qualifier, and non-legacy item counts.",
    params(
        AugmentSlotTypesParameters,
        AugmentSlotTypeFilters,
    ),
    responses(
        (status = 200, description = "`total`, `limit`, `offset` and the `augment_slot_types` page", body = crate::routes::v1::response_schemas::AugmentSlotTypesPageResponse),
        (status = 400, description = "Unknown family, invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn augment_slot_types(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<AugmentSlotTypeFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let mut where_clause = WhereClause::default();
            where_clause.add_repeated_filter("listed.family IN (?)", "listed.family = ?", &filters.family, None);
            let page = paged_rows_with_filter(
                db,
                ValueVocabulary::AugmentSlotTypes.select_sql(),
                &query,
                ValueVocabulary::AugmentSlotTypes.search(),
                ValueVocabulary::AugmentSlotTypes.default_order(),
                AUGMENT_SLOT_TYPES_SORT_FIELDS,
                where_clause,
            )?;
            Ok(Json(page.into_json("augment_slot_types")))
        })
        .await
}

#[utoipa::path(get,path="/v1/augment-slot-types/{slug}",tag="items",summary="Get a socket's candidates",
    description="Returns the socket, crafting recipe groups, fitting augments, fixed option sets and recipes that yield no augment.",
    params(("slug"=String,Path,description="Socket slug or numeric id from /v1/augment-slot-types.")),
    responses((status=200,description="The socket and every candidate pool",body=super::response_schemas::SocketCandidatesResponse),
        (status=308,description="Renamed slug; follow Location to its current slug."),
        (status=404,description="No socket has this slug or numeric id",body=crate::error::ErrorBody)))]
async fn augment_slot_type_detail(
    State(state): State<AppState>,
    EntityPath(id): EntityPath,
) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| {
        let row = crate::db::socket_types_by_id(db)?.remove(&id).ok_or(ApiError::NotFound)?;
        let mut socket = crate::db::socket_json(&row);
        socket["not_crafting_reason"] = row["not_crafting_reason"].clone();
        socket["augments"] = Value::Array(super::augments::augments_fitting_socket(db,id)?);
        let system = reference_columns(EntityKind::CraftingSystem, "system", "crafting_system");
        let mut recipe_groups = crate::db::json_rows(db, &format!("SELECT recipe_group.id, {system}
            FROM crafting_recipe_groups recipe_group JOIN crafting_systems system ON system.id=recipe_group.system_id
            WHERE recipe_group.slot_id=?1 ORDER BY system.name,recipe_group.sort_order"), [id])?;
        let recipe_group_ids = recipe_groups.iter().filter_map(|recipe_group| recipe_group["id"].as_i64()).collect::<Vec<_>>();
        let mut details = super::crafting::recipe_groups_by_id(db,&recipe_group_ids)?;
        for recipe_group in &mut recipe_groups {
            let id = recipe_group["id"].as_i64().unwrap();
            let fields = recipe_group.as_object_mut().unwrap();
            fields.remove("id");
            fields.extend(details.remove(&id).unwrap().as_object().unwrap().clone());
        }
        socket["recipe_groups"] = Value::Array(recipe_groups);
        let recipe_ids = crate::db::json_rows(db,"SELECT r.id FROM crafting_recipes r JOIN crafting_recipe_groups recipe_group ON recipe_group.id=r.recipe_group_id JOIN crafting_systems system ON system.id=r.system_id WHERE recipe_group.slot_id=?1 AND NOT EXISTS (SELECT 1 FROM crafting_recipe_augments yielded WHERE yielded.recipe_id=r.id) ORDER BY system.name,r.sort_order",[id])?.iter().filter_map(|row| row["id"].as_i64()).collect::<Vec<_>>();
        let mut recipes = super::crafting::recipes_by_id(db,&recipe_ids)?;
        socket["recipes"] = Value::Array(recipe_ids.into_iter().filter_map(|id| recipes.remove(&id)).collect());
        socket["option_sets"] = Value::Array(crate::db::json_rows(db,&format!("{} WHERE s.slot_id=?1 ORDER BY s.name,s.variant,s.slug", super::socket_option_sets::option_set_select()),[id])?);
        Ok(Json(socket))
    }).await
}
