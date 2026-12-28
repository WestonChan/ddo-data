use anyhow::{bail, ensure, Context, Result};
use axum::body::Body;
use axum::http::StatusCode;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::io::{BufWriter, Write};
use std::path::Path;
use tower::ServiceExt;

const TRIMMED_ARRAY_LENGTH: usize = 3;
const VERSION_EXAMPLE_NAME: &str = "version";
const EXAMPLES_KEPT_UNTIL_A_WIKI_FILE_RECORDS_A_ROW: &[&str] =
    &["quest-chains", "quest-chains_slug", "sagas", "sagas_slug", "vendors", "vendors_slug", "events", "events_slug"];

pub struct ExampleRequest<'a> {
    pub example_name: &'a str,
    pub path: &'a str,
}

const fn sample(example_name: &'static str, path: &'static str) -> ExampleRequest<'static> {
    ExampleRequest { example_name, path }
}

pub const EXAMPLE_REQUESTS: &[ExampleRequest<'static>] = &[
    sample("version", "/v1/version"),
    sample("matching-filters", "/v1/matching-filters?list=/v1/items&q=ring%20wisdom"),
    sample("bonus-types", "/v1/bonus-types"),
    sample("effects", "/v1/effects?q=absorption"),
    sample("effects_full", "/v1/effects?slug=legendary-dust&slug=legendary-radiance&view=full&items_limit=0&augments_limit=0&set_tiers_limit=0"),
    sample("effects_slug", "/v1/effects/strength"),
    sample("equipment-slots", "/v1/equipment-slots"),
    sample("weapon-types", "/v1/weapon-types"),
    sample("weapon-abilities", "/v1/weapon-abilities"),
    sample("item-materials", "/v1/item-materials"),
    sample("damage-types", "/v1/damage-types"),
    sample("augment-slot-types", "/v1/augment-slot-types"),
    sample("augment-slot-types_slug", "/v1/augment-slot-types/sun"),
    sample("random-effects", "/v1/random-effects?slot=crafting%3A%20variant&bonus=Spell%20Points&limit=2"),
    sample("socket-option-sets", "/v1/socket-option-sets"),
    sample("socket-option-sets_slug", "/v1/socket-option-sets/crafting-add-augment-1-cannith-crafted-belt"),
    sample("adventure-packs", "/v1/adventure-packs"),
    sample("adventure-packs_slug", "/v1/adventure-packs/the-chill-of-ravenloft"),
    sample("patrons", "/v1/patrons"),
    sample("quests", "/v1/quests"),
    sample("quests_slug", "/v1/quests/venns-trail-venns-fate"),
    sample("quest-chains", "/v1/quest-chains"),
    sample("quest-chains_slug", "/v1/quest-chains/the-lost-seekers"),
    sample("sagas", "/v1/sagas"),
    sample("sagas_slug", "/v1/sagas/the-haunting-of-saltmarsh"),
    sample("vendors", "/v1/vendors"),
    sample("vendors_slug", "/v1/vendors/morten-edgewright"),
    sample("events", "/v1/events"),
    sample("events_slug", "/v1/events/treasure-of-crystal-cove"),
    sample("items", "/v1/items?q=ring&bonus=Strength&bonus=Charisma&bonus=Manslayer&limit=3"),
    sample("items_full", "/v1/items?view=full&q=ring&bonus=Strength&bonus=Charisma&bonus=Manslayer&limit=2"),
    sample("items_slug", "/v1/items/stolen-necklace-level-25"),
    sample("items_weapon_slug", "/v1/items/legendary-rapier-of-the-oozing-hunger"),
    sample("augments", "/v1/augments?slot=blue&bonus=False%20Life&sort=min_level&sort=name&limit=2"),
    sample("augments_slug", "/v1/augments/solar-gem-of-physical-resistance-rating-heroic"),
    sample("crafting-systems", "/v1/crafting-systems"),
    sample("crafting-system-options", "/v1/crafting-systems/nearly-finished/options?option_set=crafting-nearly-finished-celestial-emerald-ring&bonus=Constitution"),
    sample("crafting-system-augments", "/v1/crafting-systems/dinosaur-bone-crafting/augments?slot=isle%20of%20dread%3A%20artifact%20claw%20(accessory)&sort=min_level&sort=name&limit=2"),
    sample("crafting-systems_slug", "/v1/crafting-systems/slave-lords-crafting"),
    sample("sets", "/v1/sets"),
    sample("sets_full", "/v1/sets?slug=legendary-dreadkeeper&slug=legendary-feywild-dreamer&view=full"),
    sample("sets_slug", "/v1/sets/devoted-heart"),
    sample("filigrees", "/v1/filigrees"),
    sample("sentient-gems", "/v1/sentient-gems"),
    sample("feats", "/v1/feats?q=cleave&limit=2"),
    sample("feats_slug", "/v1/feats/cleave"),
    sample("stances", "/v1/stances"),
    sample("guild-buffs", "/v1/guild-buffs"),
    sample("optional-buffs", "/v1/optional-buffs"),
    sample("races", "/v1/races"),
    sample("races_slug", "/v1/races/aasimar"),
    sample("classes", "/v1/classes"),
    sample("classes_slug", "/v1/classes/wizard"),
    sample("enhancement-trees", "/v1/enhancement-trees"),
    sample("enhancement-trees_slug", "/v1/enhancement-trees/ravager-barbarian"),
    sample("spells", "/v1/spells?q=fireball&limit=2"),
    sample("spells_slug", "/v1/spells/fireball"),
    sample("clickies", "/v1/clickies"),
];

pub(crate) fn page_or_example(path: &str, route: &Value, limit: usize, offset: usize) -> Result<String> {
    if route["get"]["parameters"].as_array().into_iter().flatten().any(|p| p["name"] == "limit") {
        return Ok(format!("{path}?limit={limit}&offset={offset}"));
    }
    let sample = EXAMPLE_REQUESTS
        .iter()
        .find(|sample| sample.path.split('?').next() == Some(path))
        .with_context(|| format!("missing sample for {path}"))?;
    Ok(sample.path.to_owned())
}

#[derive(Debug)]
pub struct WrittenExample {
    pub file_name: String,
    pub size_bytes: usize,
}

pub fn write_response_examples(
    db_path: &Path,
    requests: &[ExampleRequest],
    examples_dir: &Path,
) -> Result<Vec<WrittenExample>> {
    reject_unmatched_requests(requests)?;
    std::fs::create_dir_all(examples_dir)?;
    let state = AppState::open(db_path)?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let mut example_texts = Vec::with_capacity(requests.len());
    for request in requests {
        let example_path = examples_dir.join(example_file_name(request.example_name));
        let request_path = request.path;
        let sampled_response = runtime.block_on(sampled_response(&state, request_path))?;
        if let Some(committed_text) = committed_example_to_keep(request.example_name, &sampled_response, &example_path)
        {
            example_texts.push((example_file_name(request.example_name), committed_text));
            continue;
        }
        let mut example = sampled_response
            .into_json()
            .with_context(|| format!("example {}: GET {request_path}", request.example_name))?;
        if request.example_name == VERSION_EXAMPLE_NAME {
            keep_committed_api_commit(&mut example, &example_path)?;
        }
        let example_text = serde_json::to_string_pretty(&trimmed_example(example))? + "\n";
        example_texts.push((example_file_name(request.example_name), example_text));
    }
    example_texts
        .into_iter()
        .map(|(file_name, example_text)| {
            let example_path = examples_dir.join(&file_name);
            std::fs::write(&example_path, &example_text)
                .with_context(|| format!("writing {}", example_path.display()))?;
            Ok(WrittenExample { file_name, size_bytes: example_text.len() })
        })
        .collect()
}

pub fn write_v1_detail_snapshot(db_path: &Path, out_path: &Path) -> Result<usize> {
    let state = AppState::open(db_path)?;
    let db = rusqlite::Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let mut output = BufWriter::new(std::fs::File::create(out_path)?);
    let mut count = 0;
    for entity_kind in [
        ddo_model::enums::EntityKind::Item,
        ddo_model::enums::EntityKind::Augment,
        ddo_model::enums::EntityKind::Set,
        ddo_model::enums::EntityKind::Feat,
    ] {
        let kind = entity_kind.as_str();
        let table = entity_kind.table_name();
        let mut statement = db.prepare(&format!("SELECT slug FROM {table} ORDER BY slug"))?;
        let slugs = statement.query_map([], |row| row.get::<_, String>(0))?;
        for slug in slugs {
            let slug = slug?;
            let path = format!("/v1/{kind}/{slug}");
            let detail =
                runtime.block_on(sampled_response(&state, &path))?.into_json().with_context(|| path.clone())?;
            writeln!(output, "{kind}\t{slug}\t{}", serde_json::to_string(&detail)?)?;
            count += 1;
        }
    }
    output.flush()?;
    Ok(count)
}

fn example_file_name(example_name: &str) -> String {
    format!("{example_name}.json")
}

fn reject_unmatched_requests(requests: &[ExampleRequest]) -> Result<()> {
    let requested_file_names: BTreeSet<String> =
        requests.iter().map(|request| example_file_name(request.example_name)).collect();
    ensure!(requested_file_names.len() == requests.len(), "two sample requests write the same example file");
    let documented_file_names: BTreeSet<String> =
        ddo_api::v1_response_examples().iter().map(|example| example.file_name.to_string()).collect();
    let unsampled: Vec<_> = documented_file_names.difference(&requested_file_names).collect();
    let undocumented: Vec<_> = requested_file_names.difference(&documented_file_names).collect();
    if !unsampled.is_empty() || !undocumented.is_empty() {
        bail!(
            "sample requests do not match RESPONSE_EXAMPLES: no sample for {unsampled:?}; no documented route for {undocumented:?}"
        );
    }
    Ok(())
}

struct SampledResponse {
    status: StatusCode,
    body_bytes: Vec<u8>,
}

impl SampledResponse {
    fn into_json(self) -> Result<Value> {
        ensure!(
            self.status == StatusCode::OK,
            "returned {}: {}",
            self.status,
            String::from_utf8_lossy(&self.body_bytes)
        );
        serde_json::from_slice(&self.body_bytes).context("response is not JSON")
    }

    fn is_empty_or_missing(&self) -> bool {
        self.status == StatusCode::NOT_FOUND
            || (self.status == StatusCode::OK
                && serde_json::from_slice::<Value>(&self.body_bytes).is_ok_and(|body| match body {
                    Value::Array(rows) => rows.is_empty(),
                    Value::Object(fields) => {
                        fields.get("total").and_then(Value::as_i64) == Some(0)
                            && fields.values().any(|field| field.as_array().is_some_and(Vec::is_empty))
                    }
                    _ => false,
                }))
    }
}

async fn sampled_response(state: &AppState, path: &str) -> Result<SampledResponse> {
    let response = app(state.clone())
        .oneshot(axum::http::request::Builder::new().method("GET").uri(path).body(Body::empty())?)
        .await?;
    let status = response.status();
    let body_bytes = response.into_body().collect().await?.to_bytes().to_vec();
    Ok(SampledResponse { status, body_bytes })
}

fn committed_example_to_keep(
    example_name: &str,
    sampled_response: &SampledResponse,
    example_path: &Path,
) -> Option<String> {
    if !EXAMPLES_KEPT_UNTIL_A_WIKI_FILE_RECORDS_A_ROW.contains(&example_name) || !sampled_response.is_empty_or_missing()
    {
        return None;
    }
    std::fs::read_to_string(example_path).ok()
}

fn keep_committed_api_commit(version_example: &mut Value, committed_version_path: &Path) -> Result<()> {
    let Ok(committed_text) = std::fs::read_to_string(committed_version_path) else {
        return Ok(());
    };
    let committed_version: Value = serde_json::from_str(&committed_text)
        .with_context(|| format!("parsing {}", committed_version_path.display()))?;
    if let (Some(committed_api_commit), Some(served_fields)) =
        (committed_version.get("api_commit"), version_example.as_object_mut())
    {
        served_fields.insert("api_commit".to_string(), committed_api_commit.clone());
    }
    Ok(())
}

fn trimmed_example(example: Value) -> Value {
    match example {
        Value::Array(elements) => {
            Value::Array(elements.into_iter().take(TRIMMED_ARRAY_LENGTH).map(trimmed_example).collect())
        }
        Value::Object(fields) => {
            let mut sorted_fields: Vec<(String, Value)> = fields.into_iter().collect();
            sorted_fields.sort_by(|(left_key, _), (right_key, _)| left_key.cmp(right_key));
            Value::Object(
                sorted_fields.into_iter().map(|(key, field)| (key, trimmed_example(field))).collect::<Map<_, _>>(),
            )
        }
        scalar => scalar,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn detail_examples_use_the_committed_slugs() {
        for example in ddo_api::v1_response_examples().iter().filter(|example| example.route.ends_with("/{slug}")) {
            let request = super::EXAMPLE_REQUESTS
                .iter()
                .find(|request| format!("{}.json", request.example_name) == example.file_name)
                .unwrap();
            let body: serde_json::Value = serde_json::from_str(example.example_json).unwrap();
            let slug_field = if example.route == "/v1/augment-slot-types/{slug}" { "slot_type_slug" } else { "slug" };
            assert_eq!(request.path.rsplit_once('/').unwrap().1, body[slug_field].as_str().unwrap());
        }
    }
}
