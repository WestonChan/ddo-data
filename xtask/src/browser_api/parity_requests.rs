use super::parity::router_answer;
use anyhow::{bail, ensure, Context, Result};
use axum::Router;
use ddo_api::request_paths::NestedCollection;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

const ROWS_PER_DETAIL_ROUTE: usize = 8;
const ROWS_PER_PAGE: usize = 10_000;
const UNKNOWN_VALUE: &str = "no-such-value";
const INTEGER_VALUES: [&str; 4] = ["0", "1", "7", "4294967296"];
const SEARCH_TEXTS: [&str; 3] = ["er", "+5 sword", "zzz"];

type QueryPairs = Vec<(String, String)>;

pub(super) async fn parity_requests(document: &Value, server: &Router) -> Result<Vec<String>> {
    let server_only_paths = ddo_api::server_only_paths();
    let mut served_rows = ServedRows { server, rows_by_path: HashMap::new() };
    let mut requests = Vec::new();
    for (route, operations) in document["paths"].as_object().context("the document has no paths")? {
        if server_only_paths.contains(route) {
            requests.push(route.clone());
        } else {
            let parameters = operations["get"]["parameters"].as_array().map_or(&[][..], Vec::as_slice);
            requests.extend(requests_for_route(route, parameters, &mut served_rows).await?);
        }
    }
    Ok(requests)
}

async fn requests_for_route(
    route: &str,
    parameters: &[Value],
    served_rows: &mut ServedRows<'_>,
) -> Result<Vec<String>> {
    let mut requests = route_addresses(route, served_rows).await?;
    let address = longest_answered(&requests, served_rows.server).await?;
    requests.push(format!("{address}?{UNKNOWN_VALUE}=1"));
    for parameter in parameters.iter().filter(|parameter| parameter["in"] != "path") {
        let queries = parameter_queries(&address, parameter, parameters, served_rows)
            .await
            .with_context(|| format!("choosing values for {} of {route}", parameter["name"]))?;
        for query in queries {
            requests.push(format!("{address}?{}", serde_urlencoded::to_string(query)?));
        }
    }
    Ok(requests)
}

async fn route_addresses(route: &str, served_rows: &mut ServedRows<'_>) -> Result<Vec<String>> {
    if let Some(collection) = NestedCollection::for_route(route)? {
        let server = served_rows.server;
        let addresses = collection.enumerate(|path| async move { json_body(server, &path).await }).await?;
        return Ok(spread(&addresses));
    }
    let Some(list_route) = route.strip_suffix("/{slug}") else {
        return Ok(vec![route.to_string()]);
    };
    let rows = served_rows.at(list_route).await?;
    let slugs = rows.iter().map(|row| row["slug"].as_str().map(str::to_string)).collect::<Option<Vec<_>>>();
    let mut addressed_by = spread(&slugs.with_context(|| format!("a row of {list_route} has no slug"))?);
    if let Some(first_row) = rows.first() {
        let id = first_row["id"].as_i64().with_context(|| format!("a row of {list_route} has no id"))?;
        addressed_by.push(id.to_string());
    }
    addressed_by.push(UNKNOWN_VALUE.to_string());
    Ok(addressed_by.into_iter().map(|address| format!("{list_route}/{address}")).collect())
}

fn spread(values: &[String]) -> Vec<String> {
    let last_index = values.len().saturating_sub(1);
    let picked: BTreeSet<usize> =
        (0..ROWS_PER_DETAIL_ROUTE).map(|step| step * last_index / (ROWS_PER_DETAIL_ROUTE - 1)).collect();
    picked.into_iter().filter_map(|index| values.get(index).cloned()).collect()
}

async fn longest_answered(addresses: &[String], server: &Router) -> Result<String> {
    let mut longest = (0, addresses.first().context("a route has no address")?);
    if addresses.len() > 1 {
        for address in addresses {
            let body_byte_count = router_answer(server, address).await?.body.len();
            if body_byte_count > longest.0 {
                longest = (body_byte_count, address);
            }
        }
    }
    Ok(longest.1.clone())
}

async fn parameter_queries(
    address: &str,
    parameter: &Value,
    parameters: &[Value],
    served_rows: &mut ServedRows<'_>,
) -> Result<Vec<QueryPairs>> {
    let name = parameter["name"].as_str().context("a parameter has no name")?;
    let single = |value: &str| vec![(name.to_string(), value.to_string())];
    if let Some(filter_name) = parameter["x-match-key"].as_str() {
        let filter = parameters
            .iter()
            .find(|candidate| candidate["name"] == filter_name)
            .with_context(|| format!("{name} controls {filter_name}, which is not documented"))?;
        let filter_pairs: QueryPairs = accepted_values(address, filter, served_rows)
            .await?
            .into_iter()
            .map(|value| (filter_name.to_string(), value))
            .collect();
        return Ok(["any", "all"].map(|mode| [filter_pairs.clone(), single(mode)].concat()).to_vec());
    }
    if parameter.get("x-vocabulary").is_some() {
        let mut values = accepted_values(address, parameter, served_rows).await?;
        values.push(UNKNOWN_VALUE.to_string());
        return Ok(values.iter().map(|value| single(value)).collect());
    }
    let values: Vec<String> = match (name, documented_type(&parameter["schema"])) {
        ("q", Some("string")) => SEARCH_TEXTS.map(str::to_string).to_vec(),
        ("sort", Some("array")) => sort_keys(parameter)?,
        (_, Some("string" | "array")) if parameter["x-effect-name"] == true => {
            accepted_values(address, parameter, served_rows).await?
        }
        (_, Some("integer")) => INTEGER_VALUES.map(str::to_string).to_vec(),
        (_, Some("boolean")) => ["true", "false"].map(str::to_string).to_vec(),
        (_, other_type) => bail!("no values are declared for a parameter of type {other_type:?} like this one"),
    };
    Ok(values.iter().map(|value| single(value)).collect())
}

fn documented_type(schema: &Value) -> Option<&str> {
    schema["type"]
        .as_str()
        .or_else(|| schema["type"].as_array()?.iter().filter_map(Value::as_str).find(|t| *t != "null"))
}

fn sort_keys(parameter: &Value) -> Result<Vec<String>> {
    let description = parameter["description"].as_str().unwrap_or_default();
    let (_, after_label) = description.split_once("Allowed fields: ").context("sort lists no allowed fields")?;
    let (fields, _) = after_label.split_once('.').context("the allowed fields do not end")?;
    Ok(fields.split(", ").flat_map(|field| [field.to_string(), format!("-{field}")]).collect())
}

async fn accepted_values(address: &str, filter: &Value, served_rows: &mut ServedRows<'_>) -> Result<Vec<String>> {
    let vocabulary = &filter["x-vocabulary"];
    let (path, value_key) = if filter["x-effect-name"] == true {
        ("/v1/effects".to_string(), "name")
    } else if vocabulary["name"] == "ItemSlugs" {
        ("/v1/items".to_string(), "slug")
    } else if let Some(route) = vocabulary["route"].as_str() {
        let fixed_query = vocabulary.get("parameters").map(serde_urlencoded::to_string).transpose()?;
        let path = fixed_query.map_or_else(|| route.to_string(), |query| format!("{route}?{query}"));
        (path, vocabulary["value_key"].as_str().context("a vocabulary names no value key")?)
    } else {
        return values_listed_in_refusal(address, filter, served_rows.server).await;
    };
    let rows = served_rows.at(&path).await?;
    let values = rows.iter().map(|row| row[value_key].as_str()).collect::<Option<BTreeSet<_>>>();
    let values = values.with_context(|| format!("a row of {path} has no {value_key}"))?;
    Ok(first_and_last(values.into_iter().map(str::to_string)))
}

async fn values_listed_in_refusal(address: &str, filter: &Value, server: &Router) -> Result<Vec<String>> {
    let name = filter["name"].as_str().context("a filter has no name")?;
    let refusal = router_answer(server, &format!("{address}?{name}={UNKNOWN_VALUE}")).await?;
    let error: Value = serde_json::from_slice(&refusal.body)?;
    let message = error["error"].as_str().unwrap_or_default();
    let (_, listed) =
        message.split_once("; accepted values: ").with_context(|| format!("no accepted values in {message:?}"))?;
    Ok(first_and_last(listed.split(", ").filter(|value| !value.is_empty()).map(str::to_string)))
}

fn first_and_last(mut values: impl Iterator<Item = String>) -> Vec<String> {
    let first = values.next();
    first.into_iter().chain(values.last()).collect()
}

struct ServedRows<'server> {
    server: &'server Router,
    rows_by_path: HashMap<String, Vec<Value>>,
}

impl ServedRows<'_> {
    async fn at(&mut self, path: &str) -> Result<&[Value]> {
        if !self.rows_by_path.contains_key(path) {
            self.rows_by_path.insert(path.to_string(), every_row(self.server, path).await?);
        }
        Ok(&self.rows_by_path[path])
    }
}

async fn every_row(server: &Router, path: &str) -> Result<Vec<Value>> {
    let separator = if path.contains('?') { '&' } else { '?' };
    let mut every_row = Vec::new();
    loop {
        let page_path = format!("{path}{separator}limit={ROWS_PER_PAGE}&offset={}", every_row.len());
        let page = json_body(server, &page_path).await?;
        let total = page["total"].as_u64().with_context(|| format!("{path} has no total"))?;
        let rows = page.as_object().and_then(|fields| fields.values().find_map(Value::as_array));
        let rows = rows.with_context(|| format!("{path} has no rows"))?;
        every_row.extend(rows.iter().cloned());
        if every_row.len() as u64 >= total {
            return Ok(every_row);
        }
        ensure!(!rows.is_empty(), "{path} stopped before its total of {total}");
    }
}

async fn json_body(server: &Router, path: &str) -> Result<Value> {
    let answer = router_answer(server, path).await?;
    ensure!(answer.status == 200, "GET {path} answered {}", answer.status);
    Ok(serde_json::from_slice(&answer.body)?)
}
