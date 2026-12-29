use crate::error::ApiError;
use crate::query::{sort_order, ListQuery};
pub use ddo_model::bonus_type_wording::{bonus_type_line_word, BonusTypeWording};
use ddo_model::effect_line::{
    effect_line_tables_sql, text_with_single_spaces, EffectLine, EffectLineAmounts, EFFECT_LINE_AMOUNTS_AND_TYPES_SQL,
    EFFECT_LINE_NAMES_SQL,
};
use ddo_model::enums::{EntityKind, ModifierSource, SearchedKind};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Params, Row};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};

mod references;
pub(crate) use references::{coalesced_reference_columns, reference_columns};
mod word_search;
pub(crate) use word_search::SearchText;

pub(crate) type Records = BTreeMap<i64, Value>;

pub(crate) fn detail(
    db: &Connection,
    id: i64,
    records: impl FnOnce(&Connection, &[i64]) -> Result<Records, ApiError>,
) -> Result<Value, ApiError> {
    records(db, &[id])?.remove(&id).ok_or(ApiError::NotFound)
}

pub(crate) fn records_by_id(ids: &[i64], record: impl Fn(i64) -> Result<Value, ApiError>) -> Result<Records, ApiError> {
    ids.iter().map(|&id| Ok((id, record(id)?))).collect()
}

pub(crate) fn attach_rows(records: &mut Records, name: &str, mut rows: BTreeMap<i64, Vec<Value>>) {
    for (id, record) in records {
        record[name] = Value::Array(rows.remove(id).unwrap_or_default());
    }
}

pub(crate) fn json_rows<P: Params>(db: &Connection, sql: &str, params: P) -> Result<Vec<Value>, ApiError> {
    let mut rows = json_rows_without_slugs(db, sql, params)?;
    attach_stored_entity_slugs(db, &mut rows)?;
    Ok(rows)
}

fn json_rows_without_slugs<P: Params>(db: &Connection, sql: &str, params: P) -> Result<Vec<Value>, ApiError> {
    let mut statement = db.prepare_cached(sql)?;
    let column_names: Vec<String> = statement.column_names().into_iter().map(str::to_string).collect();
    let rows = statement.query_map(params, |row| Ok(json_object_from_row(row, &column_names)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn json_row<P: Params>(db: &Connection, sql: &str, params: P) -> Result<Value, ApiError> {
    let mut statement = db.prepare_cached(sql)?;
    let column_names: Vec<String> = statement.column_names().into_iter().map(str::to_string).collect();
    let mut rows = statement.query(params)?;
    match rows.next()? {
        Some(row) => {
            let mut entity = json_object_from_row(row, &column_names);
            attach_stored_entity_slug(db, &mut entity)?;
            Ok(entity)
        }
        None => Err(ApiError::NotFound),
    }
}

fn attach_stored_entity_slug(db: &Connection, entity: &mut Value) -> Result<(), ApiError> {
    let Some(fields) = entity.as_object_mut() else { return Ok(()) };
    if fields.contains_key("slug") {
        return Ok(());
    }
    let Some(id) = fields.get("id").and_then(Value::as_i64) else { return Ok(()) };
    let Some(name) = fields.get("name").or_else(|| fields.get("label")).and_then(Value::as_str) else {
        return Ok(());
    };
    let mut statement =
        db.prepare_cached("SELECT DISTINCT slug FROM entity_identity WHERE entity_id = ?1 AND name = ?2 LIMIT 2")?;
    let slugs =
        statement.query_map((id, name), |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if slugs.len() > 1 {
        return Err(ApiError::Internal(anyhow::anyhow!("entity {name:?} id {id} has ambiguous slugs")));
    }
    if let Some(slug) = slugs.into_iter().next() {
        fields.insert("slug".to_string(), Value::String(slug));
    }
    Ok(())
}

fn attach_stored_entity_slugs(db: &Connection, entities: &mut [Value]) -> Result<(), ApiError> {
    let mut positions = BTreeMap::<(i64, String), Vec<usize>>::new();
    for (index, entity) in entities.iter().enumerate() {
        let Some(fields) = entity.as_object() else { continue };
        if fields.contains_key("slug") {
            continue;
        }
        let Some(id) = fields.get("id").and_then(Value::as_i64) else { continue };
        let Some(name) = fields.get("name").or_else(|| fields.get("label")).and_then(Value::as_str) else {
            continue;
        };
        positions.entry((id, name.to_string())).or_default().push(index);
    }
    if positions.is_empty() {
        return Ok(());
    }
    let mut ids = positions.keys().map(|(id, _)| *id).collect::<Vec<_>>();
    ids.dedup();
    let sql =
        format!("SELECT entity_id, name, slug FROM entity_identity WHERE entity_id IN ({})", sql_integer_list(&ids));
    let mut statement = db.prepare(&sql)?;
    let matches = statement
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?;
    let mut slugs = BTreeMap::<(i64, String), String>::new();
    for matched in matches {
        let (id, name, slug) = matched?;
        let key = (id, name);
        if positions.contains_key(&key) {
            if let Some(previous) = slugs.insert(key.clone(), slug.clone()) {
                if previous != slug {
                    return Err(ApiError::Internal(anyhow::anyhow!("entity {:?} id {id} has ambiguous slugs", key.1)));
                }
            }
        }
    }
    for (key, indices) in positions {
        if let Some(slug) = slugs.get(&key) {
            for index in indices {
                entities[index]["slug"] = Value::String(slug.clone());
            }
        }
    }
    Ok(())
}

pub(crate) fn sql_integer_list(ids: &[i64]) -> String {
    if ids.is_empty() {
        "NULL".to_string()
    } else {
        ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
    }
}

pub(crate) fn socket_kind_fields(row: &Value) -> serde_json::Map<String, Value> {
    row["classification"].as_object().expect("socket classification is an object").clone()
}

pub(crate) fn socket_json(row: &Value) -> Value {
    let mut socket = serde_json::json!({
        "slot_type_id": row["id"], "slot_type_slug": row["slug"], "label": row["label"],
        "family": row["family"], "variant": row["variant"], "qualifier": row["qualifier"]
    });
    socket.as_object_mut().unwrap().extend(socket_kind_fields(row));
    socket
}

pub(crate) fn socket_types_by_id(db: &Connection) -> Result<BTreeMap<i64, Value>, ApiError> {
    let system = reference_columns(EntityKind::CraftingSystem, "system", "crafting_system");
    Ok(json_rows(
        db,
        &format!(
            "SELECT slot.id,slot.slug,slot.label,slot.family,slot.variant,slot.qualifier,
                slot.not_crafting_reason,recipe_group.name AS recipe_group_name,
                kind.kind,{system}
         FROM augment_slot_types slot
         JOIN slot_type_kinds kind ON kind.slot_id=slot.id
         LEFT JOIN crafting_systems system ON system.id=kind.crafting_system_id
         LEFT JOIN crafting_recipe_groups recipe_group ON recipe_group.slot_id=slot.id"
        ),
        [],
    )?
    .into_iter()
    .map(|mut row| {
        row["classification"] = serde_json::json!({"kind":row["kind"],"crafting_system":row["crafting_system"]});
        (row["id"].as_i64().expect("socket id"), row)
    })
    .collect())
}

pub(crate) fn sockets_by_id(db: &Connection) -> Result<BTreeMap<i64, Value>, ApiError> {
    Ok(socket_types_by_id(db)?.into_iter().map(|(id, row)| (id, socket_json(&row))).collect())
}

pub(crate) fn grouped_rows(db: &Connection, ids: &[i64], sql: &str) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    group_by_owner(json_rows(
        db,
        &sql.replace("{ids}", "SELECT value FROM json_each(?1)"),
        [serde_json::to_string(ids).unwrap()],
    )?)
}

pub(crate) fn group_by_owner(rows: Vec<Value>) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let mut grouped = BTreeMap::new();
    for mut row in rows {
        let owner_id =
            row["owner_id"].as_i64().ok_or_else(|| anyhow::anyhow!("grouped row has no numeric owner_id"))?;
        row.as_object_mut().ok_or_else(|| anyhow::anyhow!("grouped row is not an object"))?.remove("owner_id");
        grouped.entry(owner_id).or_insert_with(Vec::new).push(row);
    }
    Ok(grouped)
}

pub(crate) fn row_count<P: Params>(db: &Connection, sql: &str, params: P) -> Result<i64, ApiError> {
    Ok(db.query_row(sql, params, |row| row.get(0))?)
}

fn json_object_from_row(row: &Row, column_names: &[String]) -> Value {
    let mut object = Map::with_capacity(column_names.len());
    for (column_index, column_name) in column_names.iter().enumerate() {
        let column_value = match row.get_ref(column_index) {
            Ok(ValueRef::Null) | Err(_) => Value::Null,
            Ok(ValueRef::Integer(n)) => Value::from(n),
            Ok(ValueRef::Real(f)) => Value::from(f),
            Ok(ValueRef::Text(text)) => json_from_text(std::str::from_utf8(text).unwrap_or("")),
            Ok(ValueRef::Blob(_)) => Value::Null,
        };
        if let Some((field, key)) = column_name.split_once('.') {
            let nested = object.entry(field).or_insert_with(|| Value::Object(Map::new()));
            nested[key] = column_value;
        } else {
            object.insert(column_name.clone(), column_value);
        }
    }
    for field in object.values_mut() {
        if field.as_object().is_some_and(|nested| nested.values().all(Value::is_null)) {
            *field = Value::Null;
        }
    }
    Value::Object(object)
}

fn json_from_text(text: &str) -> Value {
    if text.starts_with('[') && text.ends_with(']') {
        if let Ok(array @ Value::Array(_)) = serde_json::from_str::<Value>(text) {
            return array;
        }
    }
    Value::String(text.to_string())
}

pub(crate) fn convert_to_booleans(row: &mut Value, flag_columns: &[&str]) {
    if let Value::Object(object) = row {
        for column in flag_columns {
            if let Some(Value::Number(n)) = object.get(*column) {
                let is_set = n.as_i64().unwrap_or(0) != 0;
                object.insert((*column).to_string(), Value::Bool(is_set));
            }
        }
    }
}

pub(crate) fn clamped_page(limit: Option<i64>, offset: Option<i64>) -> (i64, i64) {
    (limit.unwrap_or(100).clamp(1, 10_000), offset.unwrap_or(0).max(0))
}

pub(crate) struct ListPage {
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
    pub rows: Vec<Value>,
}

impl ListPage {
    pub(crate) fn into_json(self, rows_key: &str) -> Value {
        let mut envelope = Map::new();
        envelope.insert("total".into(), self.total.into());
        envelope.insert("limit".into(), self.limit.into());
        envelope.insert("offset".into(), self.offset.into());
        envelope.insert(rows_key.into(), Value::Array(self.rows));
        Value::Object(envelope)
    }
}

pub(crate) enum RowSearch<'a> {
    Name(&'a str),
    Card(SearchedKind, &'a str),
    SlotChoice(SearchedKind, &'a str),
}

pub(crate) fn paged_rows(
    db: &Connection,
    select_sql: &str,
    query: &ListQuery,
    search: RowSearch<'_>,
    default_order: &str,
    sortable_fields: &[(&str, &str)],
) -> Result<ListPage, ApiError> {
    paged_rows_with_filter(db, select_sql, query, search, default_order, sortable_fields, WhereClause::default())
}

pub(crate) fn paged_rows_with_filter(
    db: &Connection,
    select_sql: &str,
    query: &ListQuery,
    search: RowSearch<'_>,
    default_order: &str,
    sortable_fields: &[(&str, &str)],
    where_clause: WhereClause,
) -> Result<ListPage, ApiError> {
    let list = NamedRows {
        columns: "*",
        tables: &format!("({select_sql}) listed"),
        search,
        default_order,
        sortable_fields,
        tie_order: None,
    };
    list.page(db, query, where_clause)
}

pub(crate) struct NamedRows<'a> {
    pub columns: &'a str,
    pub tables: &'a str,
    pub search: RowSearch<'a>,
    pub default_order: &'a str,
    pub sortable_fields: &'a [(&'a str, &'a str)],
    pub tie_order: Option<&'a str>,
}

impl NamedRows<'_> {
    pub(crate) fn page(
        &self,
        db: &Connection,
        query: &ListQuery,
        mut where_clause: WhereClause,
    ) -> Result<ListPage, ApiError> {
        let search_order = match self.search {
            RowSearch::Name(column) => where_clause.add_name_search(db, &query.q, self.tables, column)?,
            RowSearch::Card(kind, column) => where_clause.add_card_search(db, &query.q, kind, column, false)?,
            RowSearch::SlotChoice(kind, column) => {
                where_clause.add_card_search(db, &query.q, kind, column, query.sort.is_empty())?
            }
        };
        let mut order_sql = sort_order(&query.sort, self.sortable_fields, &search_order.then(self.default_order))?;
        if let Some(tie_order) = self.tie_order {
            order_sql = format!("{order_sql}, {tie_order}");
        }
        paged_query_ordered(db, self.columns, self.tables, query, &order_sql, &where_clause)
    }
}

pub(crate) fn paged_query(
    db: &Connection,
    columns: &str,
    tables: &str,
    query: &ListQuery,
    default_order: &str,
    sortable_fields: &[(&str, &str)],
    where_clause: &WhereClause,
) -> Result<ListPage, ApiError> {
    let order_sql = sort_order(&query.sort, sortable_fields, default_order)?;
    paged_query_ordered(db, columns, tables, query, &order_sql, where_clause)
}

fn paged_query_ordered(
    db: &Connection,
    columns: &str,
    tables: &str,
    query: &ListQuery,
    order_sql: &str,
    where_clause: &WhereClause,
) -> Result<ListPage, ApiError> {
    let (limit, offset) = clamped_page(query.limit, query.offset);
    let from_sql = format!("FROM {tables} {}", where_clause.to_sql());
    let total = row_count(db, &format!("SELECT COUNT(*) {from_sql}"), where_clause.params())?;
    let rows = json_rows(
        db,
        &format!("SELECT {columns} {from_sql} ORDER BY {order_sql} LIMIT {limit} OFFSET {offset}"),
        where_clause.params(),
    )?;
    Ok(ListPage { total, limit, offset, rows })
}

pub(crate) fn row_ids(rows: &[Value]) -> Vec<i64> {
    rows.iter().map(|row| row["id"].as_i64().expect("record id")).collect()
}

pub(crate) fn attach_requirements(
    db: &Connection,
    owner_kind: &str,
    owners: &mut [Value],
    field: &str,
) -> Result<(), ApiError> {
    let ids = row_ids(owners);
    let mut requirements = group_by_owner(json_rows(
        db,
        &format!(
            "SELECT owner_id, group_kind, group_index, req_type, items, value FROM requirements
          WHERE owner_kind = ?1 AND owner_id IN ({}) ORDER BY owner_id, group_index, sort_order",
            sql_integer_list(&ids)
        ),
        [owner_kind],
    )?)?;
    for (id, owner) in ids.into_iter().zip(owners) {
        owner[field] = Value::Array(requirements.remove(&id).unwrap_or_default());
    }
    Ok(())
}

pub(crate) fn attach_modifiers(db: &Connection, source_kind: &str, owners: &mut [Value]) -> Result<(), ApiError> {
    let ids = row_ids(owners);
    let mut modifiers = modifiers_for_owners(db, source_kind, &ids)?;
    for (id, owner) in ids.into_iter().zip(owners) {
        owner["modifiers"] = Value::Array(modifiers.remove(&id).unwrap_or_default());
    }
    Ok(())
}

pub(crate) fn modifiers_for_owners(
    db: &Connection,
    source_kind: &str,
    source_ids: &[i64],
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let source_id_list = sql_integer_list(source_ids);
    let modifiers = json_rows(
        db,
        &format!("SELECT m.source_id AS owner_id, m.id, m.sort_order, m.effect_type, m.extra_types, m.bonus, bt.name AS bonus_type, m.amount_type, m.amounts,
                m.targets, m.value, m.dice_number, m.dice_sides, m.dice_bonus, m.dice_damage, m.damage, m.percent, m.rank,
                m.cap, m.stack_source, m.display_name, m.apply_as_item_effect, m.is_item_specific, m.is_rare
           FROM modifiers m LEFT JOIN bonus_types bt ON bt.id = m.bonus_type_id
          WHERE m.source_kind = ?1 AND m.source_id IN ({source_id_list}) ORDER BY m.source_id, m.sort_order"),
        [source_kind],
    )?;
    let modifier_ids: Vec<i64> = modifiers.iter().filter_map(|modifier| modifier["id"].as_i64()).collect();
    let modifier_id_list = sql_integer_list(&modifier_ids);
    let mut requirements = json_rows(
        db,
        &format!("SELECT owner_id, group_kind, group_index, req_type, items, value FROM requirements
          WHERE owner_kind = 'modifier' AND owner_id IN ({modifier_id_list}) ORDER BY owner_id, group_index, sort_order"),
        [],
    )?;
    let mut requirements_by_modifier: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    for mut requirement in requirements.drain(..) {
        let modifier_id = requirement["owner_id"].as_i64().unwrap_or_default();
        requirement.as_object_mut().expect("requirement row").remove("owner_id");
        requirements_by_modifier.entry(modifier_id).or_default().push(requirement);
    }
    let mut modifiers_by_owner: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    for mut modifier in modifiers {
        convert_to_booleans(&mut modifier, &["percent", "apply_as_item_effect", "is_item_specific", "is_rare"]);
        let modifier_id = modifier["id"].as_i64().unwrap_or(0);
        let source_id = modifier["owner_id"].as_i64().unwrap_or_default();
        modifier.as_object_mut().expect("modifier row").remove("owner_id");
        modifier["requirements"] = Value::Array(requirements_by_modifier.remove(&modifier_id).unwrap_or_default());
        modifier.as_object_mut().expect("modifier row").remove("id");
        modifiers_by_owner.entry(source_id).or_default().push(modifier);
    }
    Ok(modifiers_by_owner)
}

const STANCE_COLUMNS: &str = "id, name, description, icon, group_name, auto_controlled, incompatible";

fn stance_filter(owner_kind: &str, owner_id: i64) -> WhereClause {
    let mut where_clause = WhereClause::default();
    where_clause.add_bound_condition("owner_kind = ?", owner_kind.to_string());
    where_clause.add_bound_condition("owner_id = ?", owner_id);
    where_clause
}

pub(crate) fn attach_stances(db: &Connection, owner_kind: &str, owners: &mut [Value]) -> Result<(), ApiError> {
    let ids = row_ids(owners);
    let mut stances = json_rows_without_slugs(
        db,
        &format!("SELECT owner_id, {STANCE_COLUMNS} FROM stances WHERE owner_kind=?1 AND owner_id IN ({}) ORDER BY owner_id, sort_order",sql_integer_list(&ids)),
        [owner_kind],
    )?;
    attach_stance_children(db, &mut stances)?;
    for stance in &mut stances {
        let fields = stance.as_object_mut().expect("stance row");
        fields.remove("id");
    }
    let mut grouped = group_by_owner(stances)?;
    for (id, owner) in ids.into_iter().zip(owners) {
        owner["stances"] = Value::Array(grouped.remove(&id).unwrap_or_default());
    }
    Ok(())
}

pub(crate) fn paged_stances_for(
    db: &Connection,
    owner_kind: &str,
    owner_id: i64,
    query: &ListQuery,
    sortable_fields: &[(&str, &str)],
) -> Result<ListPage, ApiError> {
    let list = NamedRows {
        columns: STANCE_COLUMNS,
        tables: "stances",
        search: RowSearch::Card(SearchedKind::Stance, "id"),
        default_order: "sort_order",
        sortable_fields,
        tie_order: None,
    };
    let mut page = list.page(db, query, stance_filter(owner_kind, owner_id))?;
    attach_stance_children(db, &mut page.rows)?;
    Ok(page)
}

pub(crate) fn stance_records(db: &Connection) -> Result<Records, ApiError> {
    let mut stances = json_rows(db, &format!("SELECT {STANCE_COLUMNS} FROM stances"), [])?;
    attach_stance_children(db, &mut stances)?;
    Ok(records_by_row_id(stances))
}

fn attach_stance_children(db: &Connection, stances: &mut [Value]) -> Result<(), ApiError> {
    attach_requirements(db, "stance", stances, "requirements")?;
    attach_modifiers(db, "stance", stances)?;
    for stance in stances {
        convert_to_booleans(stance, &["auto_controlled"]);
    }
    Ok(())
}

pub(crate) fn attach_ability_children(
    db: &Connection,
    owner: ddo_model::enums::AbilityOwner,
    abilities: &mut [Value],
) -> Result<(), ApiError> {
    let kind = owner.as_str();
    attach_requirements(db, kind, abilities, "requirements")?;
    attach_modifiers(db, kind, abilities)?;
    attach_stances(db, kind, abilities)?;
    let ids = row_ids(abilities);
    let mut follow_on = modifiers_for_owners(db, &format!("{kind}_follow_on"), &ids)?;
    let mut this_attack = modifiers_for_owners(db, &format!("{kind}_this_attack"), &ids)?;
    let mut attacks = grouped_rows(
        db,
        &ids,
        &format!(
            "SELECT owner_id, name, description, icon, cooldown_seconds, duration_seconds FROM attacks
          WHERE owner_kind = '{kind}' AND owner_id IN ({{ids}})"
        ),
    )?;
    let mut dcs = grouped_rows(db, &ids, &format!(
        "SELECT owner_id, name, description, icon, dc_type, dc_versus, mod_ability, amount, tactical, other, skill, class_level, base_class_level
           FROM dcs WHERE owner_kind = '{kind}' AND owner_id IN ({{ids}}) ORDER BY owner_id, sort_order"
    ))?;
    for (id, ability) in ids.into_iter().zip(abilities) {
        ability["follow_on_modifiers"] = Value::Array(follow_on.remove(&id).unwrap_or_default());
        ability["this_attack_modifiers"] = Value::Array(this_attack.remove(&id).unwrap_or_default());
        ability["attack"] = attacks.remove(&id).and_then(|mut rows| rows.pop()).unwrap_or(Value::Null);
        ability["dcs"] = Value::Array(dcs.remove(&id).unwrap_or_default());
    }
    Ok(())
}

const NOTES_SQL: &str = "SELECT 'game_bug' AS kind, id AS note_id, owner_kind AS annotation_owner_kind,
    owner_id AS annotation_owner_id, NULLIF(field, '') AS field, NULLIF(qualifier, '') AS qualifier,
    reason AS text, intended_value AS intended, NULL AS assumed, in_game, read AS recorded
    FROM game_bug_corrections UNION ALL
    SELECT 'unverified', id, owner_kind, owner_id, NULLIF(field, ''), NULLIF(qualifier, ''),
    question, NULL, assumed_value, 0, raised FROM verification_requests";

const NOTE_FIELDS: &str = "notes.kind, notes.field, notes.qualifier, notes.text, notes.intended,
    notes.assumed, notes.in_game, notes.recorded";

fn decode_note_values(note: &mut Value) -> Result<(), ApiError> {
    for field in ["intended", "assumed"] {
        if let Some(encoded) = note[field].as_str() {
            note[field] = serde_json::from_str(encoded).map_err(|error| ApiError::Internal(error.into()))?;
        }
    }
    convert_to_booleans(note, &["in_game"]);
    Ok(())
}

pub(crate) fn notes_for_owners(
    db: &Connection,
    owner_kind: &str,
    owner_ids: &[i64],
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let rows = json_rows(db, &format!(
        "WITH notes AS ({NOTES_SQL})
         SELECT notes.annotation_owner_id AS owner_id, {NOTE_FIELDS} FROM notes
         WHERE notes.annotation_owner_kind = ?1 AND notes.annotation_owner_id IN ({})
           AND NOT EXISTS (SELECT 1 FROM note_lines line WHERE line.note_kind = notes.kind AND line.note_id = notes.note_id)
         ORDER BY notes.annotation_owner_id, notes.kind, notes.field, notes.qualifier",
        sql_integer_list(owner_ids)
    ), [owner_kind])?;
    let mut by_owner = BTreeMap::<i64, Vec<Value>>::new();
    for mut note in rows {
        decode_note_values(&mut note)?;
        let owner = note.as_object_mut().expect("note row").remove("owner_id").unwrap().as_i64().unwrap();
        by_owner.entry(owner).or_default().push(note);
    }
    Ok(by_owner)
}

fn line_notes_for_owners(
    db: &Connection,
    owner_kind: &str,
    owner_ids: &[i64],
) -> Result<BTreeMap<(i64, i64), Vec<Value>>, ApiError> {
    let rows = json_rows(
        db,
        &format!(
            "WITH notes AS ({NOTES_SQL})
         SELECT line.owner_id, line.link_sort_order, {NOTE_FIELDS} FROM note_lines line
         JOIN notes ON notes.kind = line.note_kind AND notes.note_id = line.note_id
         WHERE line.owner_kind = ?1 AND line.owner_id IN ({})
         ORDER BY line.owner_id, line.link_sort_order, notes.kind, notes.field, notes.qualifier",
            sql_integer_list(owner_ids)
        ),
        [owner_kind],
    )?;
    let mut by_line = BTreeMap::<(i64, i64), Vec<Value>>::new();
    for mut note in rows {
        decode_note_values(&mut note)?;
        let fields = note.as_object_mut().expect("note row");
        let owner = fields.remove("owner_id").unwrap().as_i64().unwrap();
        let order = fields.remove("link_sort_order").unwrap().as_i64().unwrap();
        by_line.entry((owner, order)).or_default().push(note);
    }
    Ok(by_line)
}

pub(crate) fn feat_bonuses(db: &Connection, ids: &[i64]) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let ids_sql = sql_integer_list(ids);
    let sql = format!(
        "SELECT j.feat_id AS owner_id, {effect}, {EFFECT_LINE_NAMES_SQL}, home_bt.name AS home_bonus_type, j.sort_order AS link_sort_order, e.description_template, {stat}, s.category AS stat_category,
                bt.name AS bonus_type,
                ob.amount AS value,
                CASE WHEN es.amount_from = 2 THEN ob.amount END AS value2,
                COALESCE(j.value, e.default_value) AS template_value,
                COALESCE(j.value2, e.default_value2) AS template_value2
           FROM feat_effects j JOIN effects e ON e.id = j.effect_id
           LEFT JOIN effect_aliases a ON a.effect_id = j.effect_id AND a.name = j.alias
           JOIN owner_bonuses ob ON ob.owner_kind = 'feat' AND ob.owner_id = j.feat_id
                AND ob.effect_link_order = j.sort_order
           JOIN effects s ON s.id = ob.stat_id
           LEFT JOIN effect_bonuses es ON es.effect_id = e.id AND es.target_effect_id = COALESCE(ob.group_effect_id, ob.stat_id)
                AND (es.bonus_type_id IS ob.bonus_type_id OR es.bonus_type_id IS NULL)
           LEFT JOIN bonus_types bt ON bt.id = ob.bonus_type_id
           LEFT JOIN bonus_types home_bt ON home_bt.id = e.home_bonus_type_id
          WHERE j.feat_id IN ({ids_sql})
          ORDER BY j.feat_id, j.sort_order, ob.effect_bonus_order, ob.group_member_order",
        effect = reference_columns(EntityKind::Effect, "e", "effect"),
        stat = reference_columns(EntityKind::Effect, "s", "stat")
    );
    let mut bonuses = json_rows(db, &sql, [])?;
    let notes = line_notes_for_owners(db, "feat", ids)?;
    for bonus in &mut bonuses {
        let stat_name = bonus["stat"]["name"].as_str().unwrap_or("");
        let value = bonus["value"].as_i64();
        let name = match value {
            Some(value) if value < 0 => format!("{stat_name} {value}"),
            Some(value) => format!("{stat_name} +{value}"),
            None => stat_name.to_string(),
        };
        let description = bonus["description_template"].as_str().map(|template| {
            let rendered_title = render_verbose_name(bonus);
            format!("{rendered_title}: {}", render_description_template(template, bonus))
        });
        let object = bonus.as_object_mut().expect("query returns objects");
        let owner_id = object["owner_id"].as_i64().unwrap();
        let order = object.remove("link_sort_order").unwrap().as_i64().unwrap();
        object.insert("notes".into(), Value::Array(notes.get(&(owner_id, order)).cloned().unwrap_or_default()));
        object.remove("verbose_name_template");
        object.remove("description_template");
        object.remove("template_value");
        object.remove("template_value2");
        object.remove("home_bonus_type");
        object.remove("omits_bonus_type");
        object.insert("name".to_string(), Value::String(name));
        object.insert("description".to_string(), description.map_or(Value::Null, Value::String));
    }
    group_by_owner(bonuses)
}

pub(crate) fn effects_via<P: Params>(
    db: &Connection,
    junction_table: &str,
    owner_column: &str,
    owner_condition: &str,
    selector_params: P,
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    Ok(effects_via_with_link_order(db, junction_table, owner_column, owner_condition, selector_params)?
        .into_iter()
        .map(|(owner_id, lines)| (owner_id, lines.into_iter().map(|(_, line)| line).collect()))
        .collect())
}

pub fn served_effect_lines(
    db: &Connection,
    junction_table: &str,
    owner_column: &str,
) -> Result<BTreeMap<i64, Vec<(i64, Value)>>, ApiError> {
    effects_via_with_link_order(db, junction_table, owner_column, "1 = 1", [])
}

pub(crate) fn effects_via_with_link_order<P: Params>(
    db: &Connection,
    junction_table: &str,
    owner_column: &str,
    owner_condition: &str,
    selector_params: P,
) -> Result<BTreeMap<i64, Vec<(i64, Value)>>, ApiError> {
    let owner_kind =
        ddo_model::enums::EffectOwner::from_table(junction_table).expect("known effect owner table").as_str();
    let bonus_owner_condition = owner_condition
        .replace(&format!("j.{owner_column}"), "filtered_bonus.owner_id")
        .replace("j.sort_order", "filtered_bonus.effect_link_order");
    let sql = format!(
        "SELECT j.{owner_column} AS owner_id, j.sort_order, {effect}, {EFFECT_LINE_NAMES_SQL},
                j.alias,
                e.set_bonus_line_template, e.description_template, j.value, j.value2,
                {EFFECT_LINE_AMOUNTS_AND_TYPES_SQL},
                link_type.name AS template_bonus_type,
                tg.name AS tier_group, e.tier AS tier_rank,
                {stat}, s.category AS stat_category,
                stat_type.name AS stat_bonus_type, ob.amount AS stat_value,
                ob.amount_source, ob.scale, {group}
           FROM {effect_line_tables}
           LEFT JOIN effect_tier_groups tg ON tg.id = e.tier_group_id
           LEFT JOIN (SELECT * FROM owner_bonuses filtered_bonus
                       WHERE filtered_bonus.owner_kind = '{owner_kind}' AND {bonus_owner_condition}) ob
                ON ob.owner_id = j.{owner_column}
                AND ob.effect_link_order = j.sort_order
           LEFT JOIN effects s ON s.id = ob.stat_id
           LEFT JOIN effects g ON g.id = ob.group_effect_id
           LEFT JOIN bonus_types stat_type ON stat_type.id = ob.bonus_type_id
          WHERE {owner_condition}
          ORDER BY j.{owner_column}, j.sort_order, ob.effect_bonus_order, ob.group_member_order",
        effect = reference_columns(EntityKind::Effect, "e", "effect"),
        stat = reference_columns(EntityKind::Effect, "s", "stat"),
        effect_line_tables = effect_line_tables_sql(junction_table),
        group = reference_columns(EntityKind::Effect, "g", "group"),
    );
    let rows = json_rows(db, &sql, selector_params)?;
    let owner_ids = rows.iter().filter_map(|row| row["owner_id"].as_i64()).collect::<std::collections::BTreeSet<_>>();
    let notes = line_notes_for_owners(db, owner_kind, &owner_ids.into_iter().collect::<Vec<_>>())?;
    let damage_rows = json_rows(
        db,
        "SELECT ed.effect_id, t.name AS trigger, dt.name AS damage_type, ed.dice_number,
                ed.dice_sides, ed.dice_bonus, ed.amount_from, ed.scale
           FROM effect_damage ed JOIN triggers t ON t.id = ed.trigger_id
           JOIN damage_types dt ON dt.id = ed.damage_type_id
          ORDER BY ed.effect_id, ed.sort_order",
        [],
    )?;
    let mut damage_by_effect: HashMap<i64, Vec<Value>> = HashMap::new();
    for mut damage in damage_rows {
        let effect_id = damage["effect_id"].as_i64().unwrap_or_default();
        damage.as_object_mut().expect("damage row").remove("effect_id");
        damage_by_effect.entry(effect_id).or_default().push(damage);
    }
    let mut by_owner: BTreeMap<i64, Vec<(i64, Value)>> = BTreeMap::new();
    let mut position_by_link: HashMap<(i64, i64), usize> = HashMap::new();
    for row in rows {
        let owner_id = row["owner_id"].as_i64().unwrap_or_default();
        let sort_order = row["sort_order"].as_i64().unwrap_or_default();
        let lines = by_owner.entry(owner_id).or_default();
        let position = match position_by_link.get(&(owner_id, sort_order)) {
            Some(position) => *position,
            None => {
                let tier = if row["tier_group"].is_null() {
                    Value::Null
                } else {
                    serde_json::json!({
                        "group": row["tier_group"], "rank": row["tier_rank"]
                    })
                };
                let verbose_name =
                    if owner_kind == "set_bonus_tier" && !row["stat_value"].is_null() && row["alias"].is_null() {
                        render_set_bonus_line(&row)
                    } else {
                        render_verbose_name(&row)
                    };
                let description = row["description_template"]
                    .as_str()
                    .map(|template| Value::String(render_description_template(template, &row)))
                    .unwrap_or(Value::Null);
                let position = lines.len();
                lines.push((sort_order, serde_json::json!({
                    "effect": row["effect"], "name": row["name"], "tier": tier,
                    "verbose_name": verbose_name, "description": description,
                    "value": row["template_value"], "value2": row["template_value2"],
                    "bonus_type": row["bonus_type"], "bonuses": [],
                    "notes": notes.get(&(owner_id, sort_order)).cloned().unwrap_or_default(),
                    "damage": damage_by_effect.get(&row["effect"]["id"].as_i64().unwrap_or_default()).cloned().unwrap_or_default()
                })));
                position_by_link.insert((owner_id, sort_order), position);
                position
            }
        };
        if !row["stat_value"].is_null() {
            lines[position].1["bonuses"].as_array_mut().expect("bonus array").push(serde_json::json!({
                "stat": row["stat"], "stat_category": row["stat_category"],
                "bonus_type": row["stat_bonus_type"], "value": row["stat_value"],
                "amount_source": row["amount_source"], "scale": row["scale"],
                "group": row["group"]
            }));
        }
    }
    Ok(by_owner)
}

fn effect_line_amounts(row: &Value) -> EffectLineAmounts {
    EffectLineAmounts { first: row["template_value"].as_i64(), second: row["template_value2"].as_i64() }
}

fn linked_or_line_bonus_type(row: &Value) -> &str {
    row["template_bonus_type"].as_str().or_else(|| row["bonus_type"].as_str()).unwrap_or("")
}

fn render_effect_template(template: &str, row: &Value) -> String {
    effect_line_amounts(row).fill_template(template, linked_or_line_bonus_type(row))
}

fn render_description_template(template: &str, row: &Value) -> String {
    let mut signed_template = String::with_capacity(template.len());
    for clause in template.split_inclusive(['.', ';', ':']) {
        let mut remainder = clause;
        while let Some(position) = remainder.find(['{']) {
            let (prefix, candidate) = remainder.split_at(position);
            signed_template.push_str(prefix);
            let amount_slot = if candidate.starts_with("{1}") {
                Some("{1}")
            } else if candidate.starts_with("{2}") {
                Some("{2}")
            } else {
                None
            };
            if let Some(slot) = amount_slot {
                let suffix = &candidate[slot.len()..];
                let is_bonus_amount = !suffix.starts_with('%')
                    && (suffix.to_ascii_lowercase().contains("bonus")
                        || (clause.to_ascii_lowercase().contains("bonus") && suffix.starts_with(" Damage")));
                if is_bonus_amount && !signed_template.ends_with(['+', '-']) {
                    signed_template.push('+');
                }
                signed_template.push_str(slot);
                remainder = suffix;
            } else {
                signed_template.push('{');
                remainder = &candidate[1..];
            }
        }
        signed_template.push_str(remainder);
    }
    let line_template = row["verbose_name_template"].as_str().unwrap_or("");
    for slot in [1, 2] {
        if ddo_model::effect_amount::template_slot_states_percent(line_template, slot)
            && !ddo_model::effect_amount::template_slot_states_percent(template, slot)
        {
            signed_template = signed_template.replace(&format!("{{{slot}}}"), &format!("{{{slot}}}%"));
        }
    }
    render_effect_template(&signed_template, row)
}

fn render_verbose_name(row: &Value) -> String {
    EffectLine {
        name: row["name"].as_str().unwrap_or(""),
        verbose_name_template: row["verbose_name_template"].as_str().unwrap_or(""),
        omits_bonus_type: row["omits_bonus_type"] == 1,
        amounts: effect_line_amounts(row),
        bonus_type: row["bonus_type"].as_str().unwrap_or(""),
        home_bonus_type: row["home_bonus_type"].as_str(),
    }
    .verbose_name()
}

fn render_set_bonus_line(row: &Value) -> String {
    let template = row["set_bonus_line_template"].as_str().map(str::to_string).unwrap_or_else(|| {
        let unit = if row["verbose_name_template"]
            .as_str()
            .is_some_and(|template| ddo_model::effect_amount::template_slot_states_percent(template, 1))
        {
            "%"
        } else {
            ""
        };
        format!("+{{1}}{unit} %b1 Bonus to {}", row["name"].as_str().unwrap_or(""))
    });
    let bonus_type = bonus_type_line_word(
        linked_or_line_bonus_type(row),
        row["home_bonus_type"].as_str(),
        BonusTypeWording::SetBonus,
    )
    .unwrap_or("");
    text_with_single_spaces(&effect_line_amounts(row).fill_template(&template, bonus_type))
}

#[derive(Default)]
pub(crate) struct WhereClause {
    conditions: Vec<String>,
    bound_values: Vec<rusqlite::types::Value>,
}

impl WhereClause {
    pub(crate) fn add_repeated_filter<V: Clone + Into<rusqlite::types::Value>>(
        &mut self,
        any_condition: &str,
        all_condition: &str,
        values: &[V],
        match_mode: Option<&str>,
    ) {
        if values.is_empty() {
            return;
        }
        if match_mode == Some("all") {
            for value in values {
                self.add_bound_condition(all_condition, value.clone());
            }
        } else {
            self.add_bound_list_condition(any_condition, values.iter().cloned());
        }
    }

    fn bind(&mut self, bound_value: impl Into<rusqlite::types::Value>) -> String {
        self.bound_values.push(bound_value.into());
        format!("?{}", self.bound_values.len())
    }

    pub(crate) fn add_bound_condition(
        &mut self,
        condition: &str,
        bound_value: impl Into<rusqlite::types::Value>,
    ) -> String {
        let placeholder = self.bind(bound_value);
        self.conditions.push(condition.replace('?', &placeholder));
        placeholder
    }

    pub(crate) fn add_bound_list_condition(
        &mut self,
        condition: &str,
        bound_values: impl IntoIterator<Item = impl Into<rusqlite::types::Value>>,
    ) {
        let first_placeholder_number = self.bound_values.len() + 1;
        self.bound_values.extend(bound_values.into_iter().map(Into::into));
        let placeholders: Vec<String> =
            (first_placeholder_number..=self.bound_values.len()).map(|number| format!("?{number}")).collect();
        self.conditions.push(condition.replace('?', &placeholders.join(", ")));
    }

    pub(crate) fn add_condition(&mut self, condition: &str) {
        self.conditions.push(condition.to_string());
    }

    pub(crate) fn to_sql(&self) -> String {
        if self.conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", self.conditions.join(" AND "))
        }
    }

    pub(crate) fn params(&self) -> impl Params + '_ {
        rusqlite::params_from_iter(self.bound_values.iter())
    }
}

pub(crate) struct CardList {
    pub kind: SearchedKind,
    pub select_sql: &'static str,
    pub modifiers: Option<ModifierSource>,
}

pub(crate) fn records_by_row_id(rows: Vec<Value>) -> Records {
    rows.into_iter().map(|row| (row["id"].as_i64().expect("record id"), row)).collect()
}

impl CardList {
    fn attach(&self, db: &Connection, rows: &mut [Value]) -> Result<(), ApiError> {
        if let Some(source) = self.modifiers {
            attach_modifiers(db, source.as_str(), rows)?;
        }
        Ok(())
    }

    pub(crate) fn records(&self, db: &Connection) -> Result<Records, ApiError> {
        let mut rows = json_rows(db, self.select_sql, [])?;
        self.attach(db, &mut rows)?;
        Ok(records_by_row_id(rows))
    }

    pub(crate) async fn page(
        &'static self,
        state: crate::AppState,
        query: ListQuery,
        order: &'static str,
        sortable_fields: &'static [(&'static str, &'static str)],
    ) -> Result<axum::Json<Value>, ApiError> {
        state
            .read_db(move |db| {
                let mut page = paged_rows(
                    db,
                    self.select_sql,
                    &query,
                    RowSearch::Card(self.kind, "listed.id"),
                    order,
                    sortable_fields,
                )?;
                self.attach(db, &mut page.rows)?;
                Ok(axum::Json(page.into_json(self.kind.table_name())))
            })
            .await
    }
}

pub(crate) struct TableListSource {
    pub select_sql: &'static str,
    pub rows_key: &'static str,
    pub search: RowSearch<'static>,
    pub default_order: &'static str,
    pub sortable_fields: &'static [(&'static str, &'static str)],
    pub flag_columns: &'static [&'static str],
}

pub(crate) async fn paged_table_json(
    state: crate::state::AppState,
    query: ListQuery,
    list: TableListSource,
) -> Result<axum::Json<Value>, ApiError> {
    let envelope = state
        .read_db(move |db| {
            let mut page =
                paged_rows(db, list.select_sql, &query, list.search, list.default_order, list.sortable_fields)?;
            for row in &mut page.rows {
                convert_to_booleans(row, list.flag_columns);
            }
            Ok(page.into_json(list.rows_key))
        })
        .await?;
    Ok(axum::Json(envelope))
}

#[cfg(test)]
mod effect_template_tests {
    use super::{render_description_template, render_effect_template, render_set_bonus_line, render_verbose_name};
    use serde_json::json;

    #[test]
    fn a_negative_amount_replaces_an_explicit_plus_sign() {
        let row = json!({"template_value": -1, "template_value2": null, "bonus_type": "Penalty"});
        assert_eq!(render_effect_template("Curse of Weakness +{1}: {1} %b1", &row), "Curse of Weakness -1: -1 Penalty");
        assert_eq!(render_effect_template("Curse +{2}", &row), "Curse ");
        assert_eq!(render_effect_template("Unwieldy: -{1} Dexterity", &row), "Unwieldy: -1 Dexterity");
    }

    #[test]
    fn wiki_line_formats_keep_their_per_effect_number_positions() {
        let row = json!({
            "name": "Orb Bonus", "verbose_name_template": "+{1} Orb Bonus",
            "template_value": 15, "template_value2": null,
            "bonus_type": "Orb", "home_bonus_type": "Orb"
        });
        assert_eq!(render_verbose_name(&row), "+15 Orb Bonus");
        let row = json!({
            "name": "Combustion", "verbose_name_template": "%b1 Combustion +{1}",
            "template_value": 71, "template_value2": null,
            "bonus_type": "Insight", "home_bonus_type": "Equipment"
        });
        assert_eq!(render_verbose_name(&row), "Insightful Combustion +71");
        let tiered = json!({
            "name": "Spell Penetration I", "verbose_name_template": "%b1 Spell Penetration I",
            "template_value": 1, "template_value2": null,
            "bonus_type": "Insight", "home_bonus_type": "Equipment"
        });
        assert_eq!(render_verbose_name(&tiered), "Insightful Spell Penetration I");
        let sheltering = json!({
            "name": "Physical Sheltering", "verbose_name_template": "Physical Sheltering +{1}",
            "template_value": 18, "template_value2": null,
            "bonus_type": "Insight", "home_bonus_type": "Equipment"
        });
        assert_eq!(render_verbose_name(&sheltering), "Insightful Physical Sheltering +18");
    }

    #[test]
    fn type_prefixes_are_added_once_at_word_boundaries() {
        let mut differences = Vec::new();
        for (name, bonus_type, expected) in [
            ("Armor Class", "Armor", "Armor Class +15"),
            ("Armor Check Penalty", "Armor", "Armor Check Penalty +15"),
            ("False Life", "False Life", "False Life +15"),
            ("armor Class", "Armor", "armor Class +15"),
            ("Armor: Class", "Armor", "Armor: Class +15"),
            ("Armored", "Armor", "Armor Armored +15"),
            ("False Lifespan", "False Life", "False Life False Lifespan +15"),
            ("Armor Class", "Quality", "Quality Armor Class +15"),
            ("Armor Class", "Insight", "Insightful Armor Class +15"),
            ("Armor Class", "Equipment", "Armor Class +15"),
        ] {
            for prefix in ["%b1 ", ""] {
                let row = json!({
                    "name": name, "verbose_name_template": format!("{prefix}{name} +{{1}}"),
                    "template_value": 15, "template_value2": null, "bonus_type": bonus_type
                });
                let actual = render_verbose_name(&row);
                if actual != expected {
                    differences.push((row["verbose_name_template"].clone(), actual, expected));
                }
            }
        }
        assert!(differences.is_empty(), "{differences:#?}");
    }

    #[test]
    fn natural_armor_set_line_names_the_natural_armor_it_grants() {
        let row = json!({
            "name": "Natural Armor", "set_bonus_line_template": "+{1} %b1 Bonus to Natural Armor",
            "template_value": 5, "template_value2": null, "template_bonus_type": "Profane"
        });
        assert_eq!(render_set_bonus_line(&row), "+5 Profane Bonus to Natural Armor");
    }

    #[test]
    fn descriptions_sign_bonus_amounts_without_signing_other_numbers() {
        let row = json!({
            "template_value": 29, "template_value2": 4,
            "template_bonus_type": "Implement", "bonus_type": "Implement"
        });
        assert_eq!(
            render_description_template("Passive: {1} %b1 bonus to Universal spell power.", &row),
            "Passive: +29 Implement bonus to Universal spell power."
        );
        assert_eq!(
            render_description_template("This item gives a {1} Luck bonus to all saves.", &row),
            "This item gives a +29 Luck bonus to all saves."
        );
        assert_eq!(
            render_description_template("The spell has DC {1} and lasts {2} seconds.", &row),
            "The spell has DC 29 and lasts 4 seconds."
        );
        assert_eq!(
            render_description_template("Gain {1}% Enhancement bonus to Ranged attack speed.", &row),
            "Gain 29% Enhancement bonus to Ranged attack speed."
        );
        assert_eq!(
            render_description_template("Maximum Dexterity bonus {1} higher than normal.", &row),
            "Maximum Dexterity bonus 29 higher than normal."
        );
        let percentage = json!({
            "template_value": 13, "template_value2": null,
            "verbose_name_template": "%b1 Dodge +{1}%",
            "template_bonus_type": "Enhancement", "bonus_type": "Enhancement"
        });
        assert_eq!(
            render_description_template("Passive: {1} %b1 bonus to Dodge.", &percentage),
            "Passive: +13% Enhancement bonus to Dodge."
        );
        let penalty = json!({
            "template_value": -2, "template_value2": null,
            "template_bonus_type": "Penalty", "bonus_type": "Penalty"
        });
        assert_eq!(
            render_description_template("{1} %b1 bonus to Dexterity.", &penalty),
            "-2 Penalty bonus to Dexterity."
        );
    }
}
