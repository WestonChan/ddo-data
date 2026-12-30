use super::{
    api_response, baseline_response, json_differences, json_response, nested_requests, project_rows, shared_columns,
    table_columns, table_names, DiffReport, PAGE_SIZE,
};
use anyhow::{ensure, Context, Result};
use ddo_api::{app, AppState};
use ddo_etl::delta::{polymorphic_table, sql_text, IdentityIndex};
use rusqlite::Connection;
use serde_json::Value as JsonValue;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

const RESPONSES_READ_AHEAD: usize = 16;

type DetailPairs = BTreeMap<String, BTreeMap<String, (Option<i64>, Option<i64>)>>;

fn compare_tables_by_slug(
    first: &Connection,
    second: &Connection,
    first_index: &mut IdentityIndex,
    second_index: &mut IdentityIndex,
    report: &mut DiffReport,
) -> Result<()> {
    let first_tables = table_names(first)?;
    let second_tables = table_names(second)?;
    for table in first_tables.union(&second_tables) {
        if !first_tables.contains(table) || !second_tables.contains(table) {
            report.table_differences.push(format!("table {table}: present in only one database"));
            continue;
        }
        report.compared_tables += 1;
        let first_columns = table_columns(first, table)?;
        let second_columns = table_columns(second, table)?;
        let columns = shared_columns(table, &first_columns, &second_columns, report);
        if columns.is_empty() {
            continue;
        }
        let mut first_rows = project_rows(first_index.normalized_rows(first, table)?, &first_columns, &columns);
        let mut second_rows = project_rows(second_index.normalized_rows(second, table)?, &second_columns, &columns);
        first_rows.sort();
        second_rows.sort();
        if first_rows != second_rows {
            let key_columns: &[&str] = match table.as_str() {
                "search_texts" | "search_sources" => &["owner_kind", "owner_id"],
                "effect_vocabulary_bonus_types" => &["kind", "id", "bonus_type_id"],
                _ => &["id"],
            };
            let positions =
                key_columns.iter().map(|key| columns.iter().position(|name| name == key)).collect::<Option<Vec<_>>>();
            let rows_by_key = |rows: Vec<Vec<String>>| {
                let mut counts = BTreeMap::<String, usize>::new();
                rows.into_iter()
                    .map(|row| {
                        let identity = positions.as_ref().map_or_else(
                            || row.join("/"),
                            |indices| indices.iter().map(|&index| row[index].as_str()).collect::<Vec<_>>().join("/"),
                        );
                        let count = counts.entry(identity.clone()).or_default();
                        let key = format!("{identity} occurrence {count}");
                        *count += 1;
                        (key, row)
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            let first_by_key = rows_by_key(first_rows);
            let second_by_key = rows_by_key(second_rows);
            for key in first_by_key.keys().chain(second_by_key.keys()).collect::<BTreeSet<_>>() {
                match (first_by_key.get(key), second_by_key.get(key)) {
                    (Some(left), Some(right)) => {
                        for (column, (before, after)) in columns.iter().zip(left.iter().zip(right)) {
                            if before != after {
                                report
                                    .table_differences
                                    .push(format!("table {table}: {key} column {column}: {before} vs {after}"));
                            }
                        }
                    }
                    (Some(_), None) => {
                        report.table_differences.push(format!("table {table}: {key} missing from second"))
                    }
                    (None, Some(_)) => {
                        report.table_differences.push(format!("table {table}: {key} missing from first"))
                    }
                    (None, None) => {}
                }
            }
        }
    }
    Ok(())
}

fn route_table(path: &str) -> Option<&'static str> {
    ddo_model::enums::EntityKind::parse(path.strip_prefix("/v1/")?).map(|kind| kind.table_name())
}

fn response_reference_table(column: &str, owner_table: Option<&str>) -> Option<&'static str> {
    Some(match column {
        "effect_id" => "effects",
        "set_id" if owner_table == Some("socket_options") => "socket_option_sets",
        "set_id" => "set_bonuses",
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum ResponseIdentity {
    Table(&'static str),
    ByKind(fn(&str) -> Result<Option<&'static str>>),
}

fn cost_line_table(kind: &str) -> Result<Option<&'static str>> {
    Ok(Some(
        ddo_model::enums::CostLineKind::parse(kind)
            .with_context(|| format!("unknown cost kind {kind:?}"))?
            .table_name(),
    ))
}

fn loot_source_table(kind: &str) -> Result<Option<&'static str>> {
    Ok(ddo_model::enums::SourceKind::ALL
        .iter()
        .find(|source| source.as_str() == kind)
        .with_context(|| format!("unknown loot source kind {kind:?}"))?
        .entity_table())
}

fn response_collection_identity(field: &str, owner_table: Option<&str>) -> Option<ResponseIdentity> {
    Some(ResponseIdentity::Table(match field {
        "cost" | "price" => return Some(ResponseIdentity::ByKind(cost_line_table)),
        "sources" => return Some(ResponseIdentity::ByKind(loot_source_table)),
        "clickies" if owner_table == Some("items") => {
            return Some(ResponseIdentity::ByKind(|kind| {
                polymorphic_table(kind).map(Some).with_context(|| format!("unknown clickie kind {kind:?}"))
            }))
        }
        "clickies" => "clickies",
        "socket_option_sets" | "option_sets" | "option_set" => "socket_option_sets",
        "set_options" => "socket_options",
        "set" if owner_table == Some("socket_options") => "socket_option_sets",
        "set" => "set_bonuses",
        "crafting_system" | "system" => "crafting_systems",
        "stations" => "crafting_stations",
        "adventure_packs" | "pack" | "packs" => "adventure_packs",
        "augment_slot_types" | "grants_sockets" | "socket" | "slot_type" | "slot" | "slots" | "grants_slot" => {
            "augment_slot_types"
        }
        "augments" => "augments",
        "classes" | "base_class" => "classes",
        "enhancements" => "enhancements",
        "selections" => "enhancement_selections",
        "events" => "events",
        "feats" | "feat" | "automatic_feats" | "granted_feats" => "feats",
        "filigrees" => "filigrees",
        "ingredients" | "crafting_ingredient" | "yields_ingredient" => "crafting_ingredients",
        "item_lists" => ddo_model::enums::CostLineKind::ItemList.table_name(),
        "item_rules" => ddo_model::enums::CostLineKind::ItemRule.table_name(),
        "items" | "item" | "upgrades_items" => "items",
        "patrons" | "patron" => "patrons",
        "quest_chains" => "quest_chains",
        "quests" | "quest" => "quests",
        "races" => "races",
        "sagas" => "sagas",
        "sets" => "set_bonuses",
        "spells" => "spells",
        "vendors" => "vendors",
        "group" | "effect" | "stat" | "target" => "effects",
        _ => return None,
    }))
}

fn normalize_response(
    value: &mut JsonValue,
    index: &mut IdentityIndex,
    root_table: Option<&'static str>,
) -> Result<()> {
    normalize_response_at(value, index, root_table.map(ResponseIdentity::Table), "$")
}

fn normalize_response_at(
    value: &mut JsonValue,
    index: &mut IdentityIndex,
    identity: Option<ResponseIdentity>,
    path: &str,
) -> Result<()> {
    match value {
        JsonValue::Array(rows) => {
            for (position, row) in rows.iter_mut().enumerate() {
                normalize_response_at(row, index, identity, &format!("{path}[{position}]"))?;
            }
        }
        JsonValue::Object(fields) => {
            let root_table = match identity {
                Some(ResponseIdentity::Table(table)) => Some(table),
                Some(ResponseIdentity::ByKind(_))
                    if fields.get("id") == Some(&JsonValue::Null) && fields.get("kind") == Some(&JsonValue::Null) =>
                {
                    None
                }
                Some(ResponseIdentity::ByKind(resolve)) => {
                    let kind = fields
                        .get("kind")
                        .and_then(JsonValue::as_str)
                        .with_context(|| format!("{path}.kind: reference has no kind"))?;
                    resolve(kind).with_context(|| format!("{path}.kind"))?
                }
                None => None,
            };
            let named_identity = match (fields.get("id").and_then(JsonValue::as_i64), root_table) {
                (Some(id), Some(table)) => Some(index.identity(table, id)?),
                _ => None,
            };
            let source_table = fields.get("source_kind").and_then(JsonValue::as_str).and_then(polymorphic_table);
            let child_table = if fields.contains_key("id") { None } else { root_table };
            for (field, child) in fields.iter_mut() {
                if field != "id" && !field.ends_with("_id") {
                    normalize_response_at(
                        child,
                        index,
                        if field == "source" {
                            source_table.map(ResponseIdentity::Table)
                        } else {
                            response_collection_identity(field, root_table).or(child_table.map(ResponseIdentity::Table))
                        },
                        &format!("{path}.{field}"),
                    )?;
                }
            }
            let keys = fields.keys().cloned().collect::<Vec<_>>();
            for field in keys {
                if field.ends_with("_id") {
                    let Some(id) = fields.get(&field).and_then(JsonValue::as_i64) else { continue };
                    let target = response_reference_table(&field, root_table);
                    if let Some(target) = target {
                        fields.insert(field, JsonValue::String(index.identity(target, id)?));
                    }
                }
            }
            if fields.get("id").and_then(JsonValue::as_i64).is_some() {
                let identity = named_identity.or_else(|| {
                    fields.get("name").and_then(JsonValue::as_str).map(|name| {
                        let family = fields.get("family").and_then(JsonValue::as_str).unwrap_or("");
                        let level = fields
                            .get("min_level")
                            .and_then(JsonValue::as_i64)
                            .map_or_else(String::new, |n| n.to_string());
                        format!("{name}/{family}/{level}")
                    })
                });
                let identity = identity.unwrap_or_else(|| {
                    let mut contents = fields.clone();
                    contents.remove("id");
                    format!("row:{}", JsonValue::Object(contents))
                });
                fields.insert("id".to_string(), JsonValue::String(identity.clone()));
                if let Some(JsonValue::String(detail_path)) = fields.get_mut("detail_path") {
                    if let Some((prefix, tail)) = detail_path.rsplit_once('/') {
                        if tail.parse::<i64>().is_ok() {
                            *detail_path = format!("{prefix}/{identity}");
                        }
                    }
                }
            }
            if fields.contains_key("built_at") {
                fields.insert("built_at".to_string(), JsonValue::String("build-time".to_string()));
            }
        }
        _ => {}
    }
    Ok(())
}

struct ResponseComparison<'a> {
    first_index: &'a mut IdentityIndex,
    second_index: &'a mut IdentityIndex,
    report: &'a mut DiffReport,
}

impl ResponseComparison<'_> {
    fn record_pair(
        &mut self,
        path: &str,
        first: Result<JsonValue>,
        second: Result<JsonValue>,
        root_table: Option<&'static str>,
    ) -> Result<(JsonValue, JsonValue)> {
        let has_error = first.is_err() || second.is_err();
        let mut first = first.unwrap_or_else(|error| JsonValue::String(format!("response error: {error}")));
        let mut second = second.unwrap_or_else(|error| JsonValue::String(format!("response error: {error}")));
        let first_identity = normalize_response(&mut first, self.first_index, root_table);
        let second_identity = normalize_response(&mut second, self.second_index, root_table);
        let mut pairing_failed = false;
        for (side, result) in [("baseline", first_identity), ("current", second_identity)] {
            if let Err(error) = result {
                self.report.pairing_failures.insert(format!("route {path}: {side} pairing failed: {error:#}"));
                pairing_failed = true;
            }
        }
        self.report.compared_responses += 1;
        if pairing_failed {
            if path.contains("/{") {
                self.report.failed_details.insert(path.to_string());
            }
            return Ok((first, second));
        }
        if first != second || has_error {
            self.report.total_response_differences += 1;
            self.report.response_differences.extend(
                json_differences(&first, &second, "$")
                    .into_iter()
                    .map(|difference| format!("route {path}: {difference}")),
            );
        }
        Ok((first, second))
    }
}

fn collect_detail_ids(
    response: &JsonValue,
    route: &str,
    index: &mut IdentityIndex,
    pairs: &mut BTreeMap<String, (Option<i64>, Option<i64>)>,
    side: usize,
    report: &mut DiffReport,
) -> Result<()> {
    let Some(table) = route_table(route) else { return Ok(()) };
    let rows = response.as_object().and_then(|fields| fields.values().find_map(JsonValue::as_array));
    for row in rows.into_iter().flatten() {
        let Some(id) = row.get("id").and_then(JsonValue::as_i64) else { continue };
        let identity = match row
            .get("slug")
            .and_then(JsonValue::as_str)
            .map(|slug| Ok(format!("{table}/{slug}")))
            .unwrap_or_else(|| index.identity(table, id))
        {
            Ok(identity) => identity,
            Err(error) => {
                let side = if side == 0 { "baseline" } else { "current" };
                let label = format!("route {route}/{id}: {side} table {table} id {id}");
                report.failed_details.insert(label.clone());
                report.pairing_failures.insert(format!("{label}: {error:#}"));
                continue;
            }
        };
        let pair = pairs.entry(identity.clone()).or_default();
        if side == 0 {
            ensure!(pair.0.is_none(), "{route}: duplicate slug {identity:?} for ids {:?} and {id}", pair.0);
            pair.0 = Some(id)
        } else {
            ensure!(pair.1.is_none(), "{route}: duplicate slug {identity:?} for ids {:?} and {id}", pair.1);
            pair.1 = Some(id)
        }
    }
    Ok(())
}

struct ResponsesReadAhead<'a> {
    router: &'a axum::Router,
    runtime: &'a Runtime,
    unsent_requests: std::vec::IntoIter<String>,
    pending_responses: VecDeque<JoinHandle<Result<JsonValue>>>,
}

impl<'a> ResponsesReadAhead<'a> {
    fn new(router: &'a axum::Router, runtime: &'a Runtime, requests: Vec<String>) -> Self {
        Self { router, runtime, unsent_requests: requests.into_iter(), pending_responses: VecDeque::new() }
    }
}

impl Iterator for ResponsesReadAhead<'_> {
    type Item = Result<JsonValue>;

    fn next(&mut self) -> Option<Self::Item> {
        let free_places = RESPONSES_READ_AHEAD - self.pending_responses.len();
        for request in self.unsent_requests.by_ref().take(free_places) {
            let router = self.router.clone();
            self.pending_responses.push_back(self.runtime.spawn(async move { json_response(&router, &request).await }));
        }
        let response = self.pending_responses.pop_front()?;
        Some(self.runtime.block_on(response).unwrap_or_else(|error| Err(error.into())))
    }
}

fn compare_responses_by_slug(
    first_path: &Path,
    second_path: &Path,
    against_api: Option<&str>,
    first_index: &mut IdentityIndex,
    second_index: &mut IdentityIndex,
    report: &mut DiffReport,
) -> Result<()> {
    let first_router = app(AppState::open(first_path)?);
    let second_router = app(AppState::open(second_path)?);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let specification = baseline_response(&first_router, "/v1/openapi.json", &runtime, against_api)?;
    let paths = specification["paths"].as_object().context("OpenAPI paths are absent")?;
    let detail_paths: BTreeSet<String> = paths
        .keys()
        .filter_map(|path| path.strip_suffix("/{slug}").or_else(|| path.strip_suffix("/{id}")).map(str::to_string))
        .collect();
    let mut detail_pairs = DetailPairs::new();
    let mut comparison = ResponseComparison { first_index, second_index, report };
    for (path, route) in paths {
        if ddo_api::request_paths::NestedCollection::for_route(path)?.is_some()
            || path.ends_with("/{id}")
            || path.ends_with("/{slug}")
            || route["get"]["responses"]["200"]["content"]["application/json"].get("schema").is_none()
        {
            continue;
        }
        let mut offset = 0;
        loop {
            let request_path = crate::response_examples::page_or_example(path, route, PAGE_SIZE, offset)?;
            let first = baseline_response(&first_router, &request_path, &runtime, against_api);
            let second = runtime.block_on(json_response(&second_router, &request_path));
            if detail_paths.contains(path) {
                let pairs = detail_pairs.entry(path.clone()).or_default();
                if let Ok(response) = &first {
                    collect_detail_ids(response, path, comparison.first_index, pairs, 0, comparison.report)?;
                }
                if let Ok(response) = &second {
                    collect_detail_ids(response, path, comparison.second_index, pairs, 1, comparison.report)?;
                }
            }
            let (first, second) = comparison.record_pair(&request_path, first, second, route_table(path))?;
            let first_rows = first.as_object().and_then(|fields| fields.values().find_map(JsonValue::as_array));
            let second_rows = second.as_object().and_then(|fields| fields.values().find_map(JsonValue::as_array));
            let Some(total) = first["total"].as_u64().max(second["total"].as_u64()) else { break };
            let page_length = first_rows.map_or(0, Vec::len).max(second_rows.map_or(0, Vec::len));
            offset += page_length;
            if page_length == 0 || offset as u64 >= total {
                break;
            }
        }
    }

    for path in paths.keys() {
        let Some(collection) = ddo_api::request_paths::NestedCollection::for_route(path)? else {
            continue;
        };
        let requests = nested_requests(&first_router, &collection, &runtime, against_api)?
            .into_iter()
            .chain(nested_requests(&second_router, &collection, &runtime, None)?)
            .collect::<BTreeSet<_>>();
        for request in requests {
            let mut offset = 0;
            loop {
                let request = format!("{request}?limit={PAGE_SIZE}&offset={offset}");
                let first = baseline_response(&first_router, &request, &runtime, against_api);
                let second = runtime.block_on(json_response(&second_router, &request));
                let (first, second) = comparison.record_pair(&request, first, second, None)?;
                let total = first["total"].as_u64().max(second["total"].as_u64()).unwrap_or(0);
                let length = [&first, &second]
                    .into_iter()
                    .filter_map(|value| value.as_object()?.values().find_map(JsonValue::as_array))
                    .map(Vec::len)
                    .max()
                    .unwrap_or(0);
                offset += length;
                if length == 0 || offset as u64 >= total {
                    break;
                }
            }
        }
    }
    for path in detail_paths {
        let pairs = detail_pairs.remove(&path).unwrap_or_default();
        let Some(table) = route_table(&path) else { continue };
        let is_addressed_by_id = paths.contains_key(&format!("{path}/{{id}}"));
        let mut baseline_requests = Vec::new();
        let mut current_requests = Vec::new();
        for (identity, pair) in &pairs {
            let (Some(baseline_id), Some(_current_id)) = pair else { continue };
            let slug = identity.strip_prefix(&format!("{table}/")).context("detail identity lacks its table")?;
            let baseline_key = if is_addressed_by_id { baseline_id.to_string() } else { slug.to_string() };
            baseline_requests.push(format!("{path}/{baseline_key}"));
            current_requests.push(format!("{path}/{slug}"));
        }
        let mut baseline_responses: Box<dyn Iterator<Item = Result<JsonValue>>> = match against_api {
            Some(base_url) => {
                Box::new(baseline_requests.into_iter().map(move |request| api_response(base_url, &request)))
            }
            None => Box::new(ResponsesReadAhead::new(&first_router, &runtime, baseline_requests)),
        };
        let mut current_responses = ResponsesReadAhead::new(&second_router, &runtime, current_requests);
        for (identity, (first_id, second_id)) in pairs {
            let label = format!("{path}/{{{identity}}}");
            match (first_id, second_id) {
                (Some(_baseline_id), Some(_current_id)) => {
                    let first = baseline_responses.next().context("detail pair has no baseline response")?;
                    let second = current_responses.next().context("detail pair has no current response")?;
                    comparison.record_pair(&label, first, second, Some(table))?;
                    if !comparison.report.failed_details.contains(&label) {
                        comparison.report.paired_details += 1;
                    }
                }
                (baseline_id, current_id) => {
                    let (index, id, change) = if let Some(id) = baseline_id {
                        comparison.report.removed_details += 1;
                        (&comparison.first_index, id, "removed")
                    } else {
                        comparison.report.added_details += 1;
                        (&comparison.second_index, current_id.context("detail pair has no ids")?, "added")
                    };
                    let fields = index.row(table, id).context("detail has no row")?;
                    let name = fields
                        .get(
                            ddo_model::enums::EntityKind::from_table_name(table)
                                .context("unknown detail table")?
                                .name_column(),
                        )
                        .and_then(sql_text)
                        .context("detail has no name")?;
                    comparison.report.total_response_differences += 1;
                    comparison
                        .report
                        .response_differences
                        .push(format!("route {path}/{id}: table {table} name {name:?} {change}"));
                }
            }
        }
    }
    ensure!(comparison.report.paired_details > 0, "no detail responses were paired by slug");
    Ok(())
}

pub fn diff_databases_by_slug(first_path: &Path, second_path: &Path) -> Result<DiffReport> {
    diff_databases_by_slug_against_api(first_path, second_path, None)
}

pub fn diff_databases_by_slug_against_api(
    first_path: &Path,
    second_path: &Path,
    against_api: Option<&str>,
) -> Result<DiffReport> {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let first = Connection::open_with_flags(first_path, flags)?;
    let second = Connection::open_with_flags(second_path, flags)?;
    let mut first_index = IdentityIndex::from_db(&first)?;
    let mut second_index = IdentityIndex::from_db(&second)?;
    let mut report = DiffReport::default();
    compare_tables_by_slug(&first, &second, &mut first_index, &mut second_index, &mut report)?;
    if let Some(base_url) = against_api {
        let dump = super::api_baseline::baseline_dump(base_url)?;
        first_index = IdentityIndex::from_db(&Connection::open_with_flags(dump, flags)?)?;
        first_index.pair_response_names(&mut second_index)?;
    }
    compare_responses_by_slug(first_path, second_path, against_api, &mut first_index, &mut second_index, &mut report)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_database() -> Connection {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ddo-etl/tests/fixtures");
        let mut db = Connection::open_in_memory().unwrap();
        ddo_etl::tree::build_from_data(&fixtures.join("data"), &mut db).unwrap();
        db
    }

    fn fixture_responses() -> &'static Vec<(String, JsonValue)> {
        static RESPONSES: std::sync::OnceLock<Vec<(String, JsonValue)>> = std::sync::OnceLock::new();
        RESPONSES.get_or_init(|| {
            let scratch = tempfile::tempdir().unwrap();
            let path = scratch.path().join("fixture.db");
            fixture_database().execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
            let router = app(AppState::open(&path).unwrap());
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let specification = runtime.block_on(json_response(&router, "/v1/openapi.json")).unwrap();
            let paths = specification["paths"].as_object().unwrap();
            let mut responses = Vec::new();
            for (route, operation) in paths {
                if route.contains('{')
                    || operation["get"]["responses"]["200"]["content"]["application/json"].get("schema").is_none()
                {
                    continue;
                }
                let mut offset = 0;
                loop {
                    let request =
                        crate::response_examples::page_or_example(route, operation, PAGE_SIZE, offset).unwrap();
                    let response = runtime.block_on(json_response(&router, &request)).unwrap();
                    let rows = response.as_object().and_then(|fields| fields.values().find_map(JsonValue::as_array));
                    if paths.contains_key(&format!("{route}/{{slug}}")) {
                        for row in rows.unwrap() {
                            let detail = format!("{route}/{}", row["slug"].as_str().unwrap());
                            responses
                                .push((detail.clone(), runtime.block_on(json_response(&router, &detail)).unwrap()));
                        }
                    }
                    let total = response["total"].as_u64().unwrap_or(0) as usize;
                    let length = rows.map_or(0, Vec::len);
                    responses.push((route.clone(), response));
                    offset += length;
                    if length == 0 || offset >= total {
                        break;
                    }
                }
            }
            responses
        })
    }

    #[test]
    fn every_fixture_reference_collection_uses_its_kind_for_identity() {
        fn inspect(before: &JsonValue, after: &JsonValue, path: &str, counts: &mut BTreeMap<String, usize>) {
            match before {
                JsonValue::Object(fields) => {
                    for (field, child) in fields {
                        if matches!(field.as_str(), "item_lists" | "item_rules") {
                            for (position, definition) in child.as_array().unwrap().iter().enumerate() {
                                assert_eq!(
                                    after[field][position]["id"],
                                    format!("{field}/{}", definition["slug"].as_str().unwrap()),
                                    "{path}.{field}[{position}]"
                                );
                            }
                        }
                        if let Some(lines) =
                            child.as_array().filter(|_| matches!(field.as_str(), "cost" | "price" | "sources"))
                        {
                            for (position, line) in lines.iter().enumerate() {
                                let kind = line["kind"].as_str().unwrap();
                                let table = if field == "sources" {
                                    ddo_model::enums::SourceKind::ALL
                                        .iter()
                                        .find(|source| source.as_str() == kind)
                                        .unwrap()
                                        .entity_table()
                                } else {
                                    Some(ddo_model::enums::CostLineKind::parse(kind).unwrap().table_name())
                                };
                                if let Some(table) = table {
                                    let slug = line["slug"].as_str().unwrap();
                                    assert_eq!(
                                        after[field][position]["id"],
                                        format!("{table}/{slug}"),
                                        "{path}.{field}[{position}]"
                                    );
                                } else {
                                    assert!(
                                        line["id"].is_null() && after[field][position]["id"].is_null(),
                                        "{path}.{field}[{position}]"
                                    );
                                }
                                *counts.entry(field.clone()).or_default() += 1;
                            }
                        }
                        inspect(child, &after[field], &format!("{path}.{field}"), counts);
                    }
                }
                JsonValue::Array(rows) => {
                    for (position, row) in rows.iter().enumerate() {
                        inspect(row, &after[position], &format!("{path}[{position}]"), counts);
                    }
                }
                _ => {}
            }
        }
        let db = fixture_database();
        let mut index = IdentityIndex::from_db(&db).unwrap();
        let mut counts = BTreeMap::new();
        for (route, response) in fixture_responses() {
            let table =
                route_table(route).or_else(|| route.rsplit_once('/').and_then(|(parent, _)| route_table(parent)));
            let mut normalized = response.clone();
            normalize_response(&mut normalized, &mut index, table).unwrap_or_else(|error| panic!("{route}: {error:#}"));
            inspect(response, &normalized, route, &mut counts);
        }
        assert_eq!(counts.keys().map(String::as_str).collect::<Vec<_>>(), ["cost", "price", "sources"]);
        assert!(counts.values().all(|count| *count > 0));
    }

    #[test]
    fn classification_kinds_do_not_change_collection_identity() {
        fn classification(value: &JsonValue, kind: &str) -> Option<JsonValue> {
            match value {
                JsonValue::Object(fields) => {
                    if fields.get("kind").and_then(JsonValue::as_str) == Some(kind)
                        && fields.get("id").is_some_and(JsonValue::is_i64)
                    {
                        Some(value.clone())
                    } else {
                        fields.values().find_map(|child| classification(child, kind))
                    }
                }
                JsonValue::Array(rows) => rows.iter().find_map(|row| classification(row, kind)),
                _ => None,
            }
        }
        let db = fixture_database();
        let mut index = IdentityIndex::from_db(&db).unwrap();
        for (kind, table) in [("stat", "effects"), ("class", "enhancement_trees"), ("npc", "crafting_stations")] {
            let mut classified =
                fixture_responses().iter().find_map(|(_, response)| classification(response, kind)).unwrap();
            let mut without_kind = classified.clone();
            without_kind.as_object_mut().unwrap().remove("kind");
            normalize_response(&mut without_kind, &mut index, Some(table)).unwrap();
            without_kind["kind"] = kind.into();
            normalize_response(&mut classified, &mut index, Some(table)).unwrap();
            assert_eq!(classified, without_kind, "{kind}");
        }
    }

    #[test]
    fn loot_source_identity_survives_renumbering_its_vendor() {
        let db = fixture_database();
        let mut before_index = IdentityIndex::from_db(&db).unwrap();
        let route = "/v1/items/ethereal-great-crossbow";
        let before = &fixture_responses().iter().find(|(path, _)| path == route).unwrap().1;
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("renumbered.db");
        db.execute("PRAGMA foreign_keys=OFF", []).unwrap();
        let old_id: i64 =
            db.query_row("SELECT id FROM vendors WHERE slug='morten-edgewright'", [], |row| row.get(0)).unwrap();
        let new_id = old_id + 1;
        db.execute("UPDATE vendor_offers SET vendor_id=?1 WHERE vendor_id=?2", [new_id, old_id]).unwrap();
        db.execute("UPDATE vendors SET id=?1 WHERE id=?2", [new_id, old_id]).unwrap();
        db.execute("UPDATE entity_identity SET entity_id=?1 WHERE kind='vendors' AND entity_id=?2", [new_id, old_id])
            .unwrap();
        db.execute("UPDATE citations SET owner_id=?1 WHERE owner_kind='vendors' AND owner_id=?2", [new_id, old_id])
            .unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| row.get::<_, i64>(0)).unwrap(),
            0
        );
        db.execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
        let router = app(AppState::open(&path).unwrap());
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let after = runtime.block_on(json_response(&router, route)).unwrap();
        assert_ne!(before["sources"][0]["id"], after["sources"][0]["id"]);
        let mut before_sources = serde_json::json!({"sources":before["sources"]});
        let mut after_sources = serde_json::json!({"sources":after["sources"]});
        normalize_response(&mut before_sources, &mut before_index, None).unwrap();
        normalize_response(&mut after_sources, &mut IdentityIndex::from_db(&db).unwrap(), None).unwrap();
        assert_eq!(before_sources, after_sources);
    }

    #[test]
    fn unknown_reference_kinds_name_the_route_and_json_field() {
        fn reference(value: &JsonValue, collection: &str) -> Option<JsonValue> {
            match value {
                JsonValue::Object(fields) => fields
                    .get(collection)
                    .and_then(JsonValue::as_array)
                    .and_then(|rows| rows.first())
                    .cloned()
                    .or_else(|| fields.values().find_map(|child| reference(child, collection))),
                JsonValue::Array(rows) => rows.iter().find_map(|row| reference(row, collection)),
                _ => None,
            }
        }
        let db = fixture_database();
        for collection in ["cost", "price", "sources"] {
            let (route, line) = fixture_responses()
                .iter()
                .find_map(|(route, response)| reference(response, collection).map(|line| (route, line)))
                .unwrap();
            let mut invalid = line.clone();
            invalid["kind"] = "unknown-reference-kind".into();
            for has_id in [true, false] {
                if !has_id {
                    invalid["id"] = JsonValue::Null;
                }
                let mut report = DiffReport::default();
                ResponseComparison {
                    first_index: &mut IdentityIndex::from_db(&db).unwrap(),
                    second_index: &mut IdentityIndex::from_db(&db).unwrap(),
                    report: &mut report,
                }
                .record_pair(
                    route,
                    Ok(serde_json::json!({collection:[invalid]})),
                    Ok(serde_json::json!({collection:[line]})),
                    None,
                )
                .unwrap();
                assert!(
                    report.pairing_failures.iter().any(|error| error.contains(route)
                        && error.contains(&format!("$.{collection}[0].kind"))
                        && error.contains("unknown-reference-kind")),
                    "{report}"
                );
            }
        }
    }

    #[test]
    fn schema_changes_keep_slugged_rows_and_references_comparable() {
        let first = fixture_database();
        let second = fixture_database();
        second.execute_batch("ALTER TABLE items ADD COLUMN review_text TEXT; UPDATE items SET description='Changed across schema' WHERE id=(SELECT MIN(id) FROM items)").unwrap();
        for (before, after, schema_change) in [(&first, &second, "added columns"), (&second, &first, "removed columns")]
        {
            let mut report = DiffReport::default();
            compare_tables_by_slug(
                before,
                after,
                &mut IdentityIndex::from_db(before).unwrap(),
                &mut IdentityIndex::from_db(after).unwrap(),
                &mut report,
            )
            .unwrap();
            assert!(
                report
                    .table_differences
                    .iter()
                    .any(|line| line.contains("column description:") && line.contains("Changed across schema")),
                "{report}"
            );
            assert!(
                report
                    .table_differences
                    .iter()
                    .any(|line| line.contains(&format!("{schema_change}: [\"review_text\"]"))),
                "{report}"
            );
        }
    }

    #[test]
    fn a_changed_items_search_text_is_one_difference() {
        for table in ["search_texts", "search_sources"] {
            let first = fixture_database();
            let second = fixture_database();
            let slug: String =
                second.query_row("SELECT slug FROM items ORDER BY slug LIMIT 1", [], |row| row.get(0)).unwrap();
            second
            .execute(
                &format!("UPDATE {table} SET text = 'edited' WHERE owner_kind = 'items' AND owner_id = (SELECT id FROM items WHERE slug = ?1)"),
                [&slug],
            )
            .unwrap();
            let mut report = DiffReport::default();
            compare_tables_by_slug(
                &first,
                &second,
                &mut IdentityIndex::from_db(&first).unwrap(),
                &mut IdentityIndex::from_db(&second).unwrap(),
                &mut report,
            )
            .unwrap();
            let [difference] = report.table_differences.as_slice() else { panic!("{report}") };
            assert!(difference.contains(&format!("table {table}:")) && difference.contains("column text:"), "{report}");
            assert!(difference.contains(&slug) && difference.contains("edited"), "{report}");
        }
    }

    #[test]
    fn legacy_response_ids_use_the_baseline_names_for_roots_and_references() {
        let db = fixture_database();
        let mut baseline = IdentityIndex::from_db_without_columns(&db, &["slug", "variant"]).unwrap();
        let mut current = IdentityIndex::from_db(&db).unwrap();
        let effect_id: i64 =
            db.query_row("SELECT id FROM effects WHERE name = 'Armor Class'", [], |row| row.get(0)).unwrap();
        let expected_slug: String =
            db.query_row("SELECT slug FROM effects WHERE id = ?1", [effect_id], |row| row.get(0)).unwrap();
        baseline.pair_response_names(&mut current).unwrap();
        let mut response =
            serde_json::json!({"id": effect_id, "name": "Armor Class", "bonuses": [{"effect_id": effect_id}]});
        normalize_response(&mut response, &mut baseline, Some("effects")).unwrap();
        assert_eq!(response["id"], format!("effects/{expected_slug}"));
        assert_eq!(response["bonuses"][0]["effect_id"], response["id"]);
        let mut sets = db.prepare("SELECT id,slug FROM socket_option_sets").unwrap();
        for row in sets.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))).unwrap() {
            let (id, slug) = row.unwrap();
            assert_eq!(baseline.identity("socket_option_sets", id).unwrap(), format!("socket_option_sets/{slug}"));
            let mut recipe = serde_json::json!({"set_options":[{"set_id":id,"set_slug":slug,"name":"Choice"}]});
            normalize_response(&mut recipe, &mut baseline, None).unwrap();
            assert_eq!(recipe["set_options"][0]["set_id"], format!("socket_option_sets/{slug}"));
        }
        assert!(baseline
            .identity("effects", i64::MAX)
            .unwrap_err()
            .to_string()
            .contains(&format!("effects id {}", i64::MAX)));
    }

    #[test]
    fn nested_crafting_references_use_their_entity_identity() {
        let db = fixture_database();
        let mut index = IdentityIndex::from_db(&db).unwrap();
        for (table, field, parent, is_array) in [
            ("crafting_systems", "crafting_system", "augment_slot_types", false),
            ("socket_option_sets", "set", "socket_options", false),
            ("set_bonuses", "set", "items", false),
            ("items", "item", "socket_options", false),
            ("items", "upgrades_items", "crafting_recipes", true),
        ] {
            let (id, slug, name): (i64, String, String) = db
                .query_row(&format!("SELECT id,slug,name FROM {table} LIMIT 1"), [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .unwrap();
            let reference = serde_json::json!({"id":id,"slug":slug,"name":name});
            let mut response =
                serde_json::json!({field:if is_array { serde_json::json!([reference]) } else { reference }});
            normalize_response(&mut response, &mut index, Some(parent)).unwrap();
            let reference = if is_array { &response[field][0] } else { &response[field] };
            assert_eq!(reference["id"], format!("{table}/{slug}"));
        }
    }

    #[test]
    fn legacy_ambiguous_names_fail_with_route_table_and_id() {
        let db = fixture_database();
        let mut baseline = IdentityIndex::from_db_without_columns(&db, &["slug", "variant"]).unwrap();
        let mut current = IdentityIndex::from_db(&db).unwrap();
        baseline.pair_response_names(&mut current).unwrap();
        let mut select = db.prepare("SELECT id, name FROM feats WHERE name = 'Lay on Hands'").unwrap();
        let rows = select
            .query_map([], |row| Ok(serde_json::json!({"id": row.get::<_, i64>(0)?, "name": row.get::<_, String>(1)?})))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows.len(), 2);
        let mut report = DiffReport::default();
        let mut pairs = BTreeMap::new();
        collect_detail_ids(&serde_json::json!({"feats": rows}), "/v1/feats", &mut baseline, &mut pairs, 0, &mut report)
            .unwrap();
        assert!(pairs.is_empty());
        assert_eq!(report.failed_details.len(), 2);
        assert_eq!(report.pairing_failures.len(), 2);
        for row in rows {
            let id = row["id"].as_i64().unwrap();
            assert!(report.pairing_failures.iter().any(|error| error.contains(&format!("route /v1/feats/{id}"))
                && error.contains(&format!("table feats id {id}"))
                && error.contains("ambiguous name")));
        }
    }

    #[test]
    fn missing_names_are_removals_and_additions_while_missing_dump_records_fail() {
        let db = fixture_database();
        let mut baseline = IdentityIndex::from_db_without_columns(&db, &["slug", "variant"]).unwrap();
        let mut current = IdentityIndex::from_db(&db).unwrap();
        let mut select = db.prepare("SELECT id, name FROM items ORDER BY name LIMIT 3").unwrap();
        let rows = select
            .query_map([], |row| Ok(serde_json::json!({"id": row.get::<_, i64>(0)?, "name": row.get::<_, String>(1)?})))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let removed_id = rows[0]["id"].as_i64().unwrap();
        let added_id = rows[1]["id"].as_i64().unwrap();
        current.remove_row("items", removed_id);
        baseline.remove_row("items", added_id);
        baseline.pair_response_names(&mut current).unwrap();
        let mut pairs = BTreeMap::new();
        let mut report = DiffReport::default();
        collect_detail_ids(
            &serde_json::json!({"items": [&rows[0], &rows[2]]}),
            "/v1/items",
            &mut baseline,
            &mut pairs,
            0,
            &mut report,
        )
        .unwrap();
        collect_detail_ids(
            &serde_json::json!({"items": [&rows[1], &rows[2]]}),
            "/v1/items",
            &mut current,
            &mut pairs,
            1,
            &mut report,
        )
        .unwrap();
        assert_eq!(pairs.values().filter(|(first, second)| first.is_some() && second.is_some()).count(), 1);
        assert_eq!(pairs.values().filter(|(first, second)| first.is_some() && second.is_none()).count(), 1);
        assert_eq!(pairs.values().filter(|(first, second)| first.is_none() && second.is_some()).count(), 1);
        assert!(report.pairing_failures.is_empty());
        collect_detail_ids(
            &serde_json::json!({"items": [&rows[1]]}),
            "/v1/items",
            &mut baseline,
            &mut pairs,
            0,
            &mut report,
        )
        .unwrap();
        let error = report.pairing_failures.iter().next().unwrap();
        assert!(error.contains(&format!("route /v1/items/{added_id}")), "{error}");
        assert!(error.contains(&format!("table items id {added_id}")), "{error}");
        assert!(error.contains("has no row"), "{error}");
    }

    #[test]
    fn list_response_order_is_part_of_the_comparison() {
        let db = fixture_database();
        let mut first_index = IdentityIndex::from_db(&db).unwrap();
        let mut second_index = IdentityIndex::from_db(&db).unwrap();
        let mut select = db.prepare("SELECT id, name FROM items ORDER BY id LIMIT 2").unwrap();
        let rows = select
            .query_map([], |row| Ok(serde_json::json!({"id": row.get::<_, i64>(0)?, "name": row.get::<_, String>(1)?})))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows.len(), 2);
        let mut reversed = rows.clone();
        reversed.reverse();
        let mut report = DiffReport::default();
        let mut comparison =
            ResponseComparison { first_index: &mut first_index, second_index: &mut second_index, report: &mut report };
        comparison
            .record_pair(
                "/v1/items",
                Ok(serde_json::json!({"items": rows})),
                Ok(serde_json::json!({"items": reversed})),
                None,
            )
            .unwrap();
        assert_eq!(report.total_response_differences, 1, "{report}");
    }
}
