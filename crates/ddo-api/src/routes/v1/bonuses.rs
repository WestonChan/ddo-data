use super::vocabularies::VocabularySource;
use super::ValueVocabulary;
use crate::db::RowSearch;
use crate::db::{
    attach_rows, effects_via_with_link_order, grouped_rows, json_rows, notes_for_owners, paged_query, paged_table_json,
    records_by_row_id, row_ids, ListPage, Records, TableListSource, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{
    declare_list_parameters, declare_query_parameters, ApiFilterQuery, ApiQuery, EffectSlugParameters, EntityFilter,
    EFFECT_NAME_SEARCH,
};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::EffectOwner;
use rusqlite::Connection;
use serde_json::value::{to_raw_value, RawValue};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(bonus_types)).routes(routes!(effects)).routes(routes!(effect_detail))
}

const BONUS_TYPES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("stacks_with_self", "listed.stacks_with_self"),
];

declare_list_parameters!(BonusTypesParameters, BONUS_TYPES_SORT_FIELDS, "", crate::query::NAME_SEARCH);

#[utoipa::path(
    get,
    path = "/v1/bonus-types",
    tag = "bonuses",
    summary = "List bonus types",
    description = "Lists bonus types and whether each type stacks with itself.",
    params(BonusTypesParameters),
    responses((status = 200, description = "Paged bonus types", body = crate::routes::v1::response_schemas::BonusTypesPageResponse),
        (status = 400, description = "Invalid query", body = crate::error::ErrorBody))
)]
async fn bonus_types(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: "SELECT id, name, stacks_with_self FROM bonus_types",
            rows_key: "bonus_types",
            search: RowSearch::Name("listed.name"),
            default_order: "listed.name",
            sortable_fields: BONUS_TYPES_SORT_FIELDS,
            flag_columns: &["stacks_with_self"],
        },
    )
    .await
}

declare_query_parameters! {
    pub(super) struct EffectFilters {
        pub kind: Option<String>,
        #[serde(default)]
        pub slug: EntityFilter<true>,
        pub view: Option<String>,
        pub items_limit: Option<i64>,
        pub items_offset: Option<i64>,
        pub augments_limit: Option<i64>,
        pub augments_offset: Option<i64>,
        pub set_tiers_limit: Option<i64>,
        pub set_tiers_offset: Option<i64>,
        pub include_legacy: Option<bool>,
    }
    vocabularies: {
        slug => EffectSlugs, "Repeat current or redirected slugs or numeric ids from /v1/effects to match any; unknown values are ignored and omitted applies no filter.",
        view => RecordViews, "Use `summary` (default) for compact rows or `full` for detail records; full pages cap at 50 rows."; example = "full",
        kind => EffectKinds, "Keep effect, group or stat rows only; omitted includes every kind.",
    }
}

impl EffectFilters {
    fn carrier_pages(&self) -> BacklinkPages {
        BacklinkPages {
            items_limit: self.items_limit,
            items_offset: self.items_offset,
            augments_limit: self.augments_limit,
            augments_offset: self.augments_offset,
            set_tiers_limit: self.set_tiers_limit,
            set_tiers_offset: self.set_tiers_offset,
            include_legacy: self.include_legacy,
        }
    }
}

pub(super) fn effect_slugs_vocabulary() -> VocabularySource {
    VocabularySource::new("slug", &["slug"], "SELECT slug FROM effects")
        .without_menu()
        .served_by("/v1/effects", "effects")
        .for_entities(ddo_model::enums::EntityKind::Effect)
}

const EFFECT_KINDS: [&str; 3] = ["stat", "effect", "group"];

pub(super) fn effect_kinds_vocabulary() -> VocabularySource {
    VocabularySource::of_names(EFFECT_KINDS)
}

const EFFECT_VOCABULARY_SQL: &str = "
    SELECT e.id, e.slug, e.name, CASE WHEN e.is_stat = 1 THEN 'stat' WHEN e.is_group = 1 THEN 'group' ELSE 'effect' END AS kind,
           '/v1/effects/' || e.id AS detail_path,
           c.item_count, c.augment_count, c.set_count
      FROM effects e JOIN effect_vocabulary_counts c ON c.id = e.id
       AND c.kind = CASE WHEN e.is_stat = 1 THEN 'stat' WHEN e.is_group = 1 THEN 'group' ELSE 'effect' END";

pub(super) fn effect_names_vocabulary() -> VocabularySource {
    VocabularySource::new("name", &["name", "kind"], EFFECT_VOCABULARY_SQL)
        .searched_by_card(ddo_model::enums::SearchedKind::Effect)
        .served_by("/v1/effects", "effects")
}

const EFFECT_TYPES_SQL: &str = "
    SELECT v.kind, v.id, bt.name, v.item_count
      FROM effect_vocabulary_bonus_types v JOIN bonus_types bt ON bt.id = v.bonus_type_id
     ORDER BY v.kind, v.id, bt.name";

const EFFECTS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("matched_alias", "matched_alias"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("kind", "listed.kind"),
    ("detail_path", "listed.detail_path"),
    ("item_count", "listed.item_count"),
    ("augment_count", "listed.augment_count"),
    ("set_count", "listed.set_count"),
];

declare_list_parameters!(
    EffectsParameters,
    EFFECTS_SORT_FIELDS,
    "",
    EFFECT_NAME_SEARCH.within("the effect's card text, including aliases and granted stats")
);

#[derive(serde::Serialize)]
#[serde(untagged)]
enum EffectsResponse {
    Summary(Value),
    Full { effects: Vec<Box<RawValue>>, limit: i64, offset: i64, total: i64 },
}

#[utoipa::path(
    get,
    path = "/v1/effects",
    tag = "bonuses",
    summary = "List effects, groups and stats",
    description = "Lists effects, groups and stats as summaries with carrier counts or full detail records with paged carriers.",
    params(EffectsParameters, EffectFilters, BacklinkPages),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `effects` page", body = crate::routes::v1::response_schemas::EffectsPageResponse),
        (status = 400, description = "Invalid kind or query", body = crate::error::ErrorBody))
)]
async fn effects(
    State(state): State<AppState>,
    ApiQuery(mut query, filters): ApiQuery<EffectFilters>,
) -> Result<Json<EffectsResponse>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let full_view = filters.view.as_deref() == Some("full");
            if full_view {
                query.limit = Some(query.limit.unwrap_or(50).min(50));
            }
            let mut where_clause = WhereClause::default();
            if filters.slug.is_present() {
                where_clause.add_bound_list_condition("listed.id IN (?)", filters.slug.ids().iter().copied());
            }
            if let Some(kind) = &filters.kind {
                where_clause.add_bound_condition("kind = ?", kind.clone());
            }
            let search = where_clause.add_effect_search(db, &query.q, ValueVocabulary::EffectNames.search())?;
            let mut page = paged_query(
                db,
                &format!("listed.*, {} AS matched_alias", search.matched_alias_sql),
                &format!("({EFFECT_VOCABULARY_SQL}) listed"),
                &query,
                &search.order.then(ValueVocabulary::EffectNames.default_order()),
                EFFECTS_SORT_FIELDS,
                &where_clause,
            )?;
            if full_view {
                return Ok(Json(EffectsResponse::Full {
                    effects: full_effect_records(db, &row_ids(&page.rows), &filters.carrier_pages())?,
                    limit: page.limit,
                    offset: page.offset,
                    total: page.total,
                }));
            }
            let types = json_rows(db, EFFECT_TYPES_SQL, [])?;
            let mut types_by_row: HashMap<(String, i64), Vec<Value>> = HashMap::new();
            let mut aliases_by_effect: HashMap<i64, Vec<Value>> = HashMap::new();
            for alias in json_rows(db, "SELECT effect_id, name FROM effect_aliases ORDER BY effect_id, sort_order", [])?
            {
                aliases_by_effect
                    .entry(alias["effect_id"].as_i64().unwrap_or_default())
                    .or_default()
                    .push(alias["name"].clone());
            }
            for row in types {
                let key = (row["kind"].as_str().unwrap_or("").to_string(), row["id"].as_i64().unwrap_or(0));
                types_by_row
                    .entry(key)
                    .or_default()
                    .push(json!({"name": row["name"], "item_count": row["item_count"]}));
            }
            for row in &mut page.rows {
                let key = (row["kind"].as_str().unwrap_or("").to_string(), row["id"].as_i64().unwrap_or(0));
                row["bonus_types"] = Value::Array(types_by_row.remove(&key).unwrap_or_default());
                row["aliases"] = Value::Array(aliases_by_effect.remove(&key.1).unwrap_or_default());
            }
            Ok(Json(EffectsResponse::Summary(page.into_json("effects"))))
        })
        .await
}

declare_query_parameters! {
    pub(super) struct BacklinkPages {
        pub items_limit: Option<i64>,
        pub items_offset: Option<i64>,
        pub augments_limit: Option<i64>,
        pub augments_offset: Option<i64>,
        pub set_tiers_limit: Option<i64>,
        pub set_tiers_offset: Option<i64>,
        pub include_legacy: Option<bool>,
    }
    parameters: {
        items_limit => "Maximum items per effect; defaults to 100, clamps to 0–10000, and 0 returns no rows.",
        items_offset => "Items to skip per effect; defaults to 0 and negative values clamp to 0.",
        augments_limit => "Maximum augments per effect; defaults to 100, clamps to 0–10000, and 0 returns no rows.",
        augments_offset => "Augments to skip per effect; defaults to 0 and negative values clamp to 0.",
        set_tiers_limit => "Maximum set tiers per effect; defaults to 100, clamps to 0–10000, and 0 returns no rows.",
        set_tiers_offset => "Set tiers to skip per effect; defaults to 0 and negative values clamp to 0.",
        include_legacy => "Use true to include legacy items in each effect's carrier links; defaults to false.",
    }
}

struct CarrierSource {
    owner: EffectOwner,
    collection: &'static str,
    columns: &'static str,
    joins: &'static str,
    order: &'static str,
    limit: Option<i64>,
    offset: Option<i64>,
}

impl BacklinkPages {
    fn sources(&self) -> [CarrierSource; 3] {
        let current_items = if self.include_legacy == Some(true) {
            "JOIN items i ON i.id = j.item_id"
        } else {
            "JOIN items i ON i.id = j.item_id AND NOT i.is_legacy"
        };
        [
            CarrierSource {
                owner: EffectOwner::Item,
                collection: "items",
                columns: "i.slug, i.name",
                joins: current_items,
                order: "i.name, i.minimum_level, i.description, i.id",
                limit: self.items_limit,
                offset: self.items_offset,
            },
            CarrierSource {
                owner: EffectOwner::Augment,
                collection: "augments",
                columns: "a.slug, a.name",
                joins: "JOIN augments a ON a.id = j.augment_id",
                order: "a.name, a.family, a.min_level, a.description, a.id",
                limit: self.augments_limit,
                offset: self.augments_offset,
            },
            CarrierSource {
                owner: EffectOwner::SetBonusTier,
                collection: "set_tiers",
                columns: "s.id AS set_id, s.slug AS set_slug, s.name AS set_name, t.equipped_count,
                          s.name || ' (' || t.equipped_count || ')' AS name",
                joins: "JOIN set_bonus_tiers t ON t.id = j.tier_id JOIN set_bonuses s ON s.id = t.set_id",
                order: "name, s.name, t.equipped_count, t.id",
                limit: self.set_tiers_limit,
                offset: self.set_tiers_offset,
            },
        ]
    }
}

impl CarrierSource {
    fn links_sql(&self, kind: &str, limit: i64) -> String {
        let (table, owner_column) = self.owner.table();
        let owner_kind = self.owner.as_str();
        let (match_id, distinct, bonus_join) = match kind {
            "effect" => ("j.effect_id", "", "LEFT JOIN bonus_types bt ON bt.id = j.bonus_type_id".to_string()),
            "stat" | "group" => {
                let (match_id, distinct) =
                    if kind == "stat" { ("ob.stat_id", "") } else { ("ob.group_effect_id", "DISTINCT") };
                let join = format!(
                    "JOIN owner_bonuses ob ON ob.owner_kind = '{owner_kind}'
                      AND ob.owner_id = j.{owner_column} AND ob.effect_link_order = j.sort_order
                     LEFT JOIN bonus_types bt ON bt.id = ob.bonus_type_id"
                );
                (match_id, distinct, join)
            }
            _ => unreachable!("effect kind"),
        };
        let keys = format!("{match_id} AS match_id, j.{owner_column} AS owner_id, j.sort_order AS link_order");
        let from = format!("FROM {table} j {} {bonus_join}", self.joins);
        let filter = format!("WHERE ?1 <> '[]' AND {match_id} IN (SELECT value FROM json_each(?1))");
        if limit == 0 {
            return format!("SELECT {keys} {from} {filter} ORDER BY match_id, owner_id");
        }
        let columns = self.columns;
        let order = self.order;
        if kind == "stat" {
            format!(
                "SELECT {keys}, {columns}, e.id AS effect_id, e.slug AS effect_slug, e.name AS effect,
                        bt.name AS bonus_type, ob.amount AS value, ob.amount_source, ob.scale
                   {from} JOIN effects e ON e.id = COALESCE(ob.via_effect_id, ob.stat_id)
                   {filter}
                  ORDER BY match_id, {order}, j.sort_order, ob.effect_bonus_order, ob.group_member_order"
            )
        } else {
            format!(
                "SELECT {distinct} {keys}, {columns},
                        COALESCE(bt.name, (SELECT fixed_type.name FROM ({fixed_types}) fixed_type
                         WHERE fixed_type.effect_id = j.effect_id)) AS bonus_type, j.value, j.value2
                   {from} {filter}
                  ORDER BY match_id, {order}, j.sort_order",
                fixed_types = ddo_model::bonus_type_wording::FIXED_EFFECT_BONUS_TYPES_SQL,
            )
        }
    }

    fn load_pages(&self, db: &Connection, effects: &Records) -> Result<CarrierPages, ApiError> {
        let limit = self.limit.unwrap_or(100).clamp(0, 10_000);
        let offset = self.offset.unwrap_or(0).max(0);
        let mut selected_links = BTreeSet::new();
        let mut pages = HashMap::<i64, CarrierPage>::new();
        for kind in EFFECT_KINDS {
            let ids =
                effects.iter().filter_map(|(&id, effect)| (effect["kind"] == kind).then_some(id)).collect::<Vec<_>>();
            let mut statement = db.prepare_cached(&self.links_sql(kind, limit))?;
            let mut rows = statement.query([serde_json::to_string(&ids).unwrap()])?;
            let mut last_owner = None;
            while let Some(row) = rows.next()? {
                let match_id: i64 = row.get("match_id")?;
                let owner_id: i64 = row.get("owner_id")?;
                let link_order: i64 = row.get("link_order")?;
                let page = pages.entry(match_id).or_default();
                let is_new_owner = last_owner != Some((match_id, owner_id));
                if is_new_owner {
                    page.total += 1;
                    last_owner = Some((match_id, owner_id));
                }
                if page.total <= offset || page.total - offset > limit {
                    continue;
                }
                if is_new_owner {
                    page.owners.push(Carrier::from_row(self.owner, owner_id, row)?);
                }
                selected_links.insert((owner_id, link_order));
                let carrier = page.owners.last_mut().expect("current carrier");
                carrier.links.push((link_order, carrier_line(row, kind)?));
            }
        }
        let lines_by_link = carrier_lines(db, self.owner, selected_links)?;
        Ok(CarrierPages { collection: self.collection, limit, offset, pages, lines_by_link })
    }
}

struct CarrierPages {
    collection: &'static str,
    limit: i64,
    offset: i64,
    pages: HashMap<i64, CarrierPage>,
    lines_by_link: CarrierLines,
}

impl CarrierPages {
    fn take_page(&mut self, id: i64, kind: &str) -> Result<Value, ApiError> {
        let page = self.pages.remove(&id).unwrap_or_default();
        let rows = page
            .owners
            .into_iter()
            .map(|owner| owner.into_row(id, kind, &self.lines_by_link))
            .collect::<Result<_, _>>()?;
        Ok(ListPage { total: page.total, limit: self.limit, offset: self.offset, rows }.into_json(self.collection))
    }
}

#[derive(Default)]
struct CarrierPage {
    total: i64,
    owners: Vec<Carrier>,
}

struct Carrier {
    id: i64,
    fields: Value,
    links: Vec<(i64, Value)>,
}

fn carrier_line(row: &rusqlite::Row<'_>, kind: &str) -> rusqlite::Result<Value> {
    let mut line = json!({
        "effect_id": null, "effect_slug": null, "effect": null,
        "bonus_type": row.get::<_, Option<String>>("bonus_type")?,
        "value": row.get::<_, Option<i64>>("value")?,
        "value2": null, "amount_source": null, "scale": null
    });
    if kind == "stat" {
        line["effect_id"] = row.get::<_, i64>("effect_id")?.into();
        line["effect_slug"] = row.get::<_, String>("effect_slug")?.into();
        line["effect"] = row.get::<_, String>("effect")?.into();
        line["amount_source"] = row.get::<_, String>("amount_source")?.into();
        line["scale"] = row.get::<_, f64>("scale")?.into();
    } else {
        line["value2"] = row.get::<_, Option<i64>>("value2")?.into();
    }
    Ok(line)
}

type CarrierLines = HashMap<(i64, i64), Value>;

fn carrier_lines(db: &Connection, owner: EffectOwner, links: BTreeSet<(i64, i64)>) -> Result<CarrierLines, ApiError> {
    let (table, owner_column) = owner.table();
    let condition = format!(
        "(j.{owner_column}, j.sort_order) IN
         (SELECT json_extract(value, '$[0]'), json_extract(value, '$[1]') FROM json_each(?1))"
    );
    let by_owner =
        effects_via_with_link_order(db, table, owner_column, &condition, [serde_json::to_string(&links).unwrap()])?;
    Ok(by_owner
        .into_iter()
        .flat_map(|(owner_id, lines)| lines.into_iter().map(move |(link_order, line)| ((owner_id, link_order), line)))
        .collect())
}

impl Carrier {
    fn from_row(owner: EffectOwner, id: i64, row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        let name: String = row.get("name")?;
        let fields = if owner == EffectOwner::SetBonusTier {
            json!({
                "name": name,
                "set_id": row.get::<_, i64>("set_id")?,
                "set_slug": row.get::<_, String>("set_slug")?,
                "set_name": row.get::<_, String>("set_name")?,
                "equipped_count": row.get::<_, i64>("equipped_count")?
            })
        } else {
            json!({"id": id, "slug": row.get::<_, String>("slug")?, "name": name})
        };
        Ok(Self { id, fields, links: Vec::new() })
    }

    fn into_row(self, match_id: i64, kind: &str, lines: &CarrierLines) -> Result<Value, ApiError> {
        let mut owner_lines = Vec::with_capacity(self.links.len());
        let mut row = self.fields;
        for (link_order, mut carrier_line) in self.links {
            let line = lines
                .get(&(self.id, link_order))
                .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("missing effect line {}:{link_order}", self.id)))?;
            if kind != "stat" {
                let bonuses = line["bonuses"]
                    .as_array()
                    .expect("line bonuses")
                    .iter()
                    .filter(|bonus| kind == "effect" || bonus["group"]["id"] == match_id)
                    .cloned()
                    .collect();
                carrier_line["bonuses"] = Value::Array(bonuses);
            }
            carrier_line["line"] = line.clone();
            owner_lines.push(carrier_line);
        }
        row.as_object_mut().unwrap().extend(owner_lines[0].as_object().unwrap().clone());
        row["lines"] = Value::Array(owner_lines);
        Ok(row)
    }
}

#[utoipa::path(
    get, path = "/v1/effects/{slug}", tag = "bonuses", summary = "Get an effect",
    description = "Returns an effect, group or stat with its aliases, bonus and damage rules, tier group and paged carriers, one row per owner with its lines.",
    params(EffectSlugParameters, BacklinkPages),
    responses((status = 200, description = "Effect and paged carriers", body = crate::routes::v1::response_schemas::EffectsDetailResponse),
        (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No effect has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn effect_detail(
    State(state): State<AppState>,
    EntityPath(id): EntityPath,
    ApiFilterQuery(pages): ApiFilterQuery<BacklinkPages>,
) -> Result<Json<Box<RawValue>>, ApiError> {
    state
        .read_db(move |db| {
            let pages = pages.validated(db)?;
            full_effect_records(db, &[id], &pages)?.pop().map(Json).ok_or(ApiError::NotFound)
        })
        .await
}

fn full_effect_records(db: &Connection, ids: &[i64], pages: &BacklinkPages) -> Result<Vec<Box<RawValue>>, ApiError> {
    let mut effects = effect_records(db, ids)?;
    let mut carriers =
        pages.sources().into_iter().map(|source| source.load_pages(db, &effects)).collect::<Result<Vec<_>, _>>()?;
    let mut records = Vec::with_capacity(ids.len());
    for id in ids {
        let mut effect = effects.remove(id).ok_or(ApiError::NotFound)?;
        for source in &mut carriers {
            let page = source.take_page(*id, effect["kind"].as_str().expect("effect kind"))?;
            effect[source.collection] = page;
        }
        records.push(to_raw_value(&effect).map_err(anyhow::Error::from)?);
    }
    Ok(records)
}

pub(crate) fn effect_records(db: &Connection, ids: &[i64]) -> Result<Records, ApiError> {
    let mut effects = records_by_row_id(json_rows(
        db,
        "SELECT e.id, e.slug, e.name, e.category, e.verbose_name_template, e.description_template, e.wiki_url,
                e.default_value, e.default_value2, e.tier_group_id, g.name AS tier_group, e.tier,
                CASE WHEN e.is_stat = 1 THEN 'stat' WHEN e.is_group = 1 THEN 'group' ELSE 'effect' END AS kind
           FROM effects e LEFT JOIN effect_tier_groups g ON g.id = e.tier_group_id
          WHERE e.id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(ids).unwrap()],
    )?);
    attach_rows(&mut effects, "notes", notes_for_owners(db, "effects", ids)?);
    attach_rows(
        &mut effects,
        "aliases",
        grouped_rows(
            db,
            ids,
            "SELECT effect_id AS owner_id, name, slug, verbose_name_template
           FROM effect_aliases WHERE effect_id IN ({ids}) ORDER BY effect_id, sort_order",
        )?,
    );
    attach_rows(
        &mut effects,
        "bonuses",
        grouped_rows(
            db,
            ids,
            "SELECT es.effect_id AS owner_id, s.name AS target,
                CASE WHEN s.is_group = 1 THEN 'group' ELSE 'stat' END AS target_kind,
                bt.name AS bonus_type, es.amount_from, es.constant, es.scale, es.rounding
           FROM effect_bonuses es JOIN effects s ON s.id = es.target_effect_id
           LEFT JOIN bonus_types bt ON bt.id = es.bonus_type_id
          WHERE es.effect_id IN ({ids}) ORDER BY es.effect_id, es.sort_order",
        )?,
    );
    attach_rows(
        &mut effects,
        "damage",
        grouped_rows(
            db,
            ids,
            "SELECT ed.effect_id AS owner_id, t.name AS trigger, dt.name AS damage_type, ed.dice_number, ed.dice_sides,
                ed.dice_bonus, ed.amount_from, ed.scale FROM effect_damage ed
           JOIN triggers t ON t.id = ed.trigger_id JOIN damage_types dt ON dt.id = ed.damage_type_id
          WHERE ed.effect_id IN ({ids}) ORDER BY ed.effect_id, ed.sort_order",
        )?,
    );
    let group_ids = effects.values().filter_map(|effect| effect["tier_group_id"].as_i64()).collect::<Vec<_>>();
    let steps = grouped_rows(
        db,
        &group_ids,
        "SELECT tier_group_id AS owner_id, id, slug, name, tier AS rank
           FROM effects WHERE tier_group_id IN ({ids}) ORDER BY tier_group_id, tier",
    )?;
    for effect in effects.values_mut() {
        let fields = effect.as_object_mut().expect("effect object");
        let group_id = fields.remove("tier_group_id").unwrap();
        let group = fields.remove("tier_group").unwrap();
        if let Some(id) = group_id.as_i64() {
            effect["tier"] = json!({"group": group, "rank": effect["tier"], "steps": steps[&id]});
        }
    }
    Ok(effects)
}
