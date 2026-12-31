use common::{fixture_db_path_with_data_edits, input_file};

mod common;
mod costs;
mod search;

use axum::body::Body;
use axum::http::{header, StatusCode};
use ddo_api::drop_validation::{detail_has_unique_drop_locations, source_pack_names};
use ddo_api::schema_validation::response_matches_schema;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use tower::ServiceExt;

fn fixture_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data")
}

fn build_fixture_database(db: &mut rusqlite::Connection) {
    ddo_etl::tree::build_from_data(&fixture_data_dir(), db).expect("fixture build");
}

fn fixture_db_path() -> &'static PathBuf {
    static FIXTURE_DB_PATH: OnceLock<PathBuf> = OnceLock::new();
    FIXTURE_DB_PATH.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("ddo-api-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = rusqlite::Connection::open(&path).unwrap();
        build_fixture_database(&mut db);
        path
    })
}

fn fixture_state() -> AppState {
    AppState::open(fixture_db_path()).expect("state opens")
}

fn authored_db_path() -> &'static PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("ddo-api-authored-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = rusqlite::Connection::open(&path).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        ddo_etl::tree::build_from_data(&root, &mut db).unwrap();
        path
    })
}

fn fixture_state_with_data_edits(test_name: &str, edit: impl FnOnce(&Path)) -> AppState {
    AppState::open(&fixture_db_path_with_data_edits(test_name, edit)).unwrap()
}

fn item_filter_fixture_path() -> &'static PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        fixture_db_path_with_data_edits("item-filters", |root| {
            let staff_path = input_file(root, "packs/eveningstar-challenge-pack/gear/alarphons-staff.toml");
            let staff = std::fs::read_to_string(&staff_path).unwrap();
            assert!(staff.contains("attack_modifier = \"Strength\"\n"));
            assert!(staff.contains("damage_modifier = \"Strength\"\n"));
            let without_abilities =
                staff.replace("attack_modifier = \"Strength\"\n", "").replace("damage_modifier = \"Strength\"\n", "");
            std::fs::write(staff_path, without_abilities).unwrap();

            let orb_path = input_file(root, "packs/shared/crafting/thunder-forged/gear/thunder-forged-orb.toml");
            let mut orb = std::fs::read_to_string(&orb_path).unwrap();
            orb.push_str(
                "\n[[socket]]\nslot = \"red\"\n\n[[socket]]\nslot = \"red\"\n\n[[socket]]\nslot = \"blue\"\n\n[[source]]\nkind = \"crafting_system\"\nname = \"Heroic Green Steel\"\n",
            );
            std::fs::write(orb_path, orb).unwrap();

            let fish_path = input_file(root, "packs/unsourced/gear/fried-sword-fish.toml");
            let fish = std::fs::read_to_string(&fish_path).unwrap();
            std::fs::write(fish_path, format!("is_legacy = true\n{fish}")).unwrap();
        })
    })
}

fn note_fixture_path() -> &'static PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        fixture_db_path_with_data_edits("notes", |root| {
            common::add_note_fixtures(root);
            let append = |relative: &str, notes: &str| {
                let path = input_file(root, relative);
                let original = std::fs::read_to_string(&path).unwrap();
                std::fs::write(path, format!("{original}\n{notes}")).unwrap();
            };
            append(
                "packs/free-to-play/the-harpers/quests/search-and-rescue/gear/heartwood.toml",
                r#"
[[verification_request]]
kind = "item_bonus"
field = "lines"
qualifier = "Sheltering / Insight"
question = "Are these separate Insight lines?"
assumed = "Separate Physical and Magical Sheltering"
raised = "2026-10-23"
[[verification_request.source]]
url = "https://ddowiki.com/page/Item:Heartwood"
read = "2026-10-23"
says = "The tooltip lists two Insight lines."
[[game_bug_correction]]
kind = "item_bonus"
field = "value"
qualifier = "Physical Sheltering / Insight"
intended = 9
reason = "The observed amount is ten instead of nine."
in_game = true
read = "2026-10-23"
"#,
            );
            append(
                "packs/m5-the-necropolis-part-4/quests/desecrated-temple-of-vol/gear/epic-deaths-rampart.toml",
                r#"
[[verification_request]]
kind = "item_bonus"
field = "bonus_type"
qualifier = "Elemental Resistance / Competence"
question = "Which type applies in game?"
assumed = "Competence"
raised = "2026-10-23"
[[verification_request.source]]
url = "https://ddowiki.com/page/Item:Epic_Death%27s_Rampart"
read = "2026-10-23"
says = "The title says Competence; the text says Insight."
"#,
            );
            append(
                "packs/shared/sets/the-inevitable-grave.toml",
                r#"
[[verification_request]]
kind = "set_tier_bonus"
field = "value"
qualifier = "equipped_count 3, Will Save / Stacking"
question = "Is the tier's Will Save amount current?"
assumed = 2
raised = "2026-10-23"
[[verification_request.source]]
in_game = true
read = "2026-10-23"
says = "Two on the Will Save line."
"#,
            );
            for relative in [
                "packs/shared/events/treasure-of-crystal-cove/gear/cutthroats-smallblade-level-4.toml",
                "packs/shared/crafting/dinosaur-bone-crafting/augments/silverscale.toml",
                "effects/striding.toml",
            ] {
                append(
                    relative,
                    r#"
[[verification_request]]
question = "Is this the current version?"
assumed = "As recorded"
raised = "2026-10-23"
[[verification_request.source]]
in_game = true
read = "2026-10-23"
says = "The recorded version is awaiting confirmation."
"#,
                );
            }
        })
    })
}

fn note_fixture_state() -> AppState {
    AppState::open(note_fixture_path()).unwrap()
}

async fn get(path: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    get_from(fixture_state(), path).await
}

async fn get_from(state: AppState, path: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    get_from_router(&app(state), path).await
}

async fn get_from_router(router: &axum::Router, path: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    let path = if path.contains('{') {
        ddo_api::request_paths::example_request_path(router, path).await.unwrap()
    } else {
        path.to_string()
    };
    let response = router
        .clone()
        .oneshot(axum::http::request::Builder::new().method("GET").uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body_json = if body_bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body_bytes).unwrap_or(Value::String(String::from_utf8_lossy(&body_bytes).into()))
    };
    (status, headers, body_json)
}

async fn get_list_rows(path: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    let separator = if path.contains('?') { "&" } else { "?" };
    let (status, headers, page) = get(&format!("{path}{separator}limit=10000")).await;
    let rows_key = path.split('?').next().unwrap().trim_start_matches("/v1/").replace('-', "_");
    (status, headers, page[&rows_key].clone())
}

#[tokio::test]
async fn effect_name_flags_cover_filters_and_exempt_declared_match_controls() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    assert!(unflagged_effect_name_parameters(&spec).is_empty(), "{:?}", unflagged_effect_name_parameters(&spec));
    let parameters = spec["paths"]["/v1/items"]["get"]["parameters"].as_array().unwrap();
    let control = parameters.iter().find(|parameter| parameter["name"] == "bonus_match").unwrap();
    assert_eq!(control["x-match-key"], "bonus");
    assert_ne!(control["x-effect-name"], true);
    let mut injected = spec.clone();
    let mut parameter = parameters.iter().find(|parameter| parameter["name"] == "bonus").unwrap().clone();
    parameter["name"] = Value::String("bonus_extra".into());
    parameter.as_object_mut().unwrap().remove("x-effect-name");
    injected["paths"]["/v1/items"]["get"]["parameters"].as_array_mut().unwrap().push(parameter);
    assert_eq!(unflagged_effect_name_parameters(&injected), ["/v1/items: bonus_extra"]);
}

fn unflagged_effect_name_parameters(spec: &Value) -> Vec<String> {
    let mut missing = Vec::new();
    for (path, route) in spec["paths"].as_object().unwrap() {
        for parameter in route["get"]["parameters"].as_array().into_iter().flatten() {
            let name = parameter["name"].as_str().unwrap();
            let is_match_control = parameter["x-match-key"].as_str().is_some_and(|key| name == format!("{key}_match"));
            if (name == "bonus" || name.starts_with("bonus_"))
                && !is_match_control
                && parameter["x-effect-name"] != true
            {
                missing.push(format!("{path}: {name}"));
            }
        }
    }
    missing
}

fn effect_name_fixture_state() -> AppState {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    AppState::open(PATH.get_or_init(|| {
        fixture_db_path_with_data_edits("effect-name-contract", |root| {
            let group = include_str!(
                "../../ddo-etl/tests/fixtures/effect-groups/data/effects/stat-groups/strength-skills.toml"
            );
            std::fs::write(
                root.join("effects/stat-groups/strength-skills.toml"),
                format!("{group}\n[[alias]]\nname = 'Mighty Athletics'\n"),
            )
            .unwrap();
            for relative in [
                "packs/shared/gear/alabaster-of-the-twelve.toml",
                "packs/free-to-play/gear/acrobats-ring.toml",
                "packs/shared/augments/named/test-gem-of-oozing-resistance.toml",
                "packs/shared/crafting/thunder-forged/augments/dwarvencraft-focus.toml",
            ] {
                let path = input_file(root, relative);
                let original = std::fs::read_to_string(&path).unwrap();
                std::fs::write(
                    path,
                    format!(
                        "{original}\n[[effect]]\nname = 'Strength Skills'\nbonus_type = 'Exceptional'\nvalue = 3\n"
                    ),
                )
                .unwrap();
            }
            for relative in [
                "packs/shared/sockets/upgrade-tier-3-test-upgrade-altar/epic-ring-of-master-artifice.toml",
                "packs/shadowfell-conspiracy/sockets/crafting-variant/prismatic-cloak-grey-level-27.toml",
            ] {
                let path=input_file(root, relative);
                let original=std::fs::read_to_string(&path).unwrap();
                std::fs::write(path,format!("{original}\n[[option.effect]]\neffect = 'Strength Skills'\nbonus_type = 'Exceptional'\nvalue = 3\n")).unwrap();
            }
        })
    }))
    .unwrap()
}

fn remove_matched_alias(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.remove("matched_alias");
            for field in fields.values_mut() {
                remove_matched_alias(field);
            }
        }
        Value::Array(rows) => {
            for row in rows {
                remove_matched_alias(row);
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn every_declared_effect_name_parameter_resolves_aliases() {
    let state = effect_name_fixture_state();
    let (_, _, spec) = get_from(state.clone(), "/v1/openapi.json").await;
    assert!(unflagged_effect_name_parameters(&spec).is_empty());
    let mut checked = Vec::new();
    for (path, route) in spec["paths"].as_object().unwrap() {
        for parameter in route["get"]["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|parameter| parameter["x-effect-name"] == true)
        {
            let name = parameter["name"].as_str().unwrap();
            checked.push(format!("{path}: {name}"));
            if parameter["in"] == "path" {
                let alias_path = path.replace(&format!("{{{name}}}"), "mighty-skills-bonus");
                let (status, headers, _) = get_from(state.clone(), &alias_path).await;
                assert_eq!(status, StatusCode::PERMANENT_REDIRECT, "{alias_path}");
                assert_eq!(headers[header::LOCATION], path.replace(&format!("{{{name}}}"), "strength-skills"));
            } else {
                let address =
                    if let Some(collection) = ddo_api::request_paths::NestedCollection::for_route(path).unwrap() {
                        let paths = collection
                            .enumerate(|path| {
                                let state = state.clone();
                                async move { Ok(get_from(state, &path).await.2) }
                            })
                            .await
                            .unwrap();
                        let mut matched = None;
                        for address in paths {
                            let (_, _, response) =
                                get_from(state.clone(), &format!("{address}?{name}=Strength%20Skills")).await;
                            if response["total"].as_u64().unwrap_or(0) > 0 {
                                matched = Some(address);
                                break;
                            }
                        }
                        matched.expect("a real owner of the test effect")
                    } else {
                        path.clone()
                    };
                let slugs = |page: &Value| {
                    let rows = page.as_object().unwrap().values().find_map(Value::as_array).unwrap();
                    rows.iter()
                        .map(|row| row["slug"].as_str().unwrap().to_string())
                        .collect::<std::collections::BTreeSet<_>>()
                };
                let searched_effect =
                    if path == "/v1/effects" { "slug=strength-skills" } else { "bonus=Strength%20Skills" };
                let mut responses = Vec::new();
                let names = ["Strength Skills", "Mighty Skills Bonus", "Mighty Athletics"];
                for text in names {
                    let query = serde_urlencoded::to_string([(name, text), ("limit", "10000")]).unwrap();
                    let (status, _, mut response) = get_from(state.clone(), &format!("{address}?{query}")).await;
                    assert_eq!(status, StatusCode::OK, "{path}: {response}");
                    assert!(response["total"].as_u64().unwrap() > 0, "{path}: {response}");
                    if name == "q" {
                        let (_, _, carriers) =
                            get_from(state.clone(), &format!("{address}?limit=10000&{searched_effect}")).await;
                        assert!(!slugs(&carriers).is_empty(), "{path}");
                        assert!(slugs(&response).is_superset(&slugs(&carriers)), "{path}: {text}");
                        continue;
                    }
                    if path == "/v1/items" && name == "bonus" {
                        rename_requested_bonus(state.clone(), &mut response, text, names[0]).await;
                    }
                    remove_matched_alias(&mut response);
                    responses.push(response);
                }
                assert!(responses.windows(2).all(|pair| pair[0] == pair[1]), "{path}: {name}");
            }
        }
    }
    assert!(!checked.is_empty());
}

async fn rename_requested_bonus(state: AppState, page: &mut Value, requested: &str, name: &str) {
    let router = app(state);
    let expected = |text: &Value, value: &str| serde_json::json!(hidden_filter_names(text, [value]));
    for item in page["items"].as_array_mut().unwrap() {
        let reasons = item["matched"]["reasons"].as_array_mut().unwrap();
        assert_eq!(reasons.len(), 1);
        let filters = &mut reasons[0]["filters"];
        assert_eq!(*filters, serde_json::json!([{"filter":"bonus","value":requested}]));
        filters[0]["value"] = name.into();
        assert_eq!(reasons[0]["matching_names"], expected(&reasons[0]["text"], requested));
        reasons[0]["matching_names"] = expected(&reasons[0]["text"], name);
        let path = format!("/v1/items/{}", item["slug"].as_str().unwrap());
        let (status, _, detail) = get_from_router(&router, &path).await;
        assert_eq!(status, StatusCode::OK);
        for row in item["matched"]["effect_names"].as_array_mut().unwrap() {
            assert_eq!(row["kind"], "effect");
            let text = &detail["effects"][row["position"].as_u64().unwrap() as usize]["verbose_name"];
            assert_eq!(row["matching_names"], expected(text, requested));
            row["matching_names"] = expected(text, name);
        }
    }
}

#[tokio::test]
async fn effect_search_reports_only_the_first_matching_alias() {
    let state = effect_name_fixture_state();
    for (search, expected) in [
        (Some("mighty"), Some("Mighty Skills Bonus")),
        (Some("athletics"), Some("Mighty Athletics")),
        (Some("strength"), None),
        (Some("jump"), None),
        (Some(""), None),
        (Some("%"), None),
        (None, None),
    ] {
        let query = serde_urlencoded::to_string(
            search.map(|text| ("q", text)).into_iter().chain([("limit", "10000")]).collect::<Vec<_>>(),
        )
        .unwrap();
        let (status, _, response) = get_from(state.clone(), &format!("/v1/effects?{query}")).await;
        assert_eq!(status, StatusCode::OK);
        let row = response["effects"].as_array().unwrap().iter().find(|row| row["name"] == "Strength Skills").unwrap();
        assert!(row.get("matched_alias").is_some());
        assert_eq!(row["matched_alias"], serde_json::json!(expected));
    }
}

#[tokio::test]
async fn attack_bonus_alias_resolves_to_the_single_accuracy_stat() {
    let (status, headers, _) = get("/v1/effects/attack-bonus").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/v1/effects/accuracy");
    let (status, _, response) = get("/v1/effects?q=Attack%20Bonus&limit=10000").await;
    assert_eq!(status, StatusCode::OK);
    let rows = response["effects"].as_array().unwrap();
    assert!(!rows.iter().any(|row| row["name"] == "Attack Bonus"));
    let accuracy = rows.iter().find(|row| row["name"] == "Accuracy").unwrap();
    assert_eq!(accuracy["matched_alias"], "Attack Bonus");
    let mut filtered = Vec::new();
    for name in ["Accuracy", "Attack Bonus"] {
        let query = serde_urlencoded::to_string([("bonus", name)]).unwrap();
        let (status, _, mut response) = get(&format!("/v1/items?{query}")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(response["total"].as_u64().unwrap() > 0);
        rename_requested_bonus(fixture_state(), &mut response, name, "Accuracy").await;
        filtered.push(response);
    }
    assert_eq!(filtered[0], filtered[1]);
}

#[tokio::test]
async fn effect_aliases_choose_line_wording_and_expand_search() {
    let state = fixture_state_with_data_edits("effect-aliases", |root| {
        let append = |relative: &str, suffix: &str| {
            let path = input_file(root, relative);
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{original}\n{suffix}")).unwrap();
        };
        append(
            "effects/stat-groups/doublestrike-and-doubleshot.toml",
            "[[alias]]\nname = 'Combat Grace'\nverbose_name_template = '%b1 Combat Grace +{1}%'\n[[alias]]\nname = 'Doublestrike'\nverbose_name_template = '%b1 Doublestrike +{1}%'\n",
        );
        append(
            "packs/shared/gear/alabaster-of-the-twelve.toml",
            "[[effect]]\nname = 'Doublestrike and Doubleshot'\nalias = 'Combat Grace'\nbonus_type = 'Insight'\nvalue = 3\n",
        );
        append(
            "packs/free-to-play/gear/acrobats-ring.toml",
            "[[effect]]\nname = 'Doublestrike and Doubleshot'\nalias = 'Doublestrike'\nbonus_type = 'Quality'\nvalue = 2\n",
        );
    });
    let (status, headers, _) = get_from(state.clone(), "/v1/effects/combat-grace").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/v1/effects/doublestrike-and-doubleshot");
    let (status, _, stat) = get_from(state.clone(), "/v1/effects/doublestrike").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stat["kind"], "stat");
    let (_, _, group) = get_from(state.clone(), "/v1/effects/doublestrike-and-doubleshot").await;
    assert_eq!(
        group["aliases"],
        serde_json::json!([
            {"name":"Combat Grace","slug":"combat-grace","verbose_name_template":"%b1 Combat Grace +{1}%"},
            {"name":"Doublestrike","slug":null,"verbose_name_template":"%b1 Doublestrike +{1}%"}
        ])
    );
    let (_, _, effects) = get_from(state.clone(), "/v1/effects?q=Combat%20Grace").await;
    assert_eq!(effects["total"], 1);
    assert_eq!(effects["effects"][0]["name"], "Doublestrike and Doubleshot");
    assert_eq!(effects["effects"][0]["aliases"], serde_json::json!(["Combat Grace", "Doublestrike"]));
    for query in ["q=Combat%20Grace", "bonus=Combat%20Grace", "bonus=combat-grace"] {
        let (status, _, items) = get_from(state.clone(), &format!("/v1/items?{query}&limit=200")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {items}");
        for name in ["Alabaster of the Twelve", "Acrobat's Ring"] {
            assert!(item_names(&items).contains(&name), "{query}: {items}");
        }
    }
    for (slug, alias, verbose, amount) in [
        ("alabaster-of-the-twelve", "Combat Grace", "Insightful Combat Grace +3%", 3),
        ("acrobats-ring", "Doublestrike", "Quality Doublestrike +2%", 2),
    ] {
        let (_, _, item) = get_from(state.clone(), &format!("/v1/items/{slug}")).await;
        let line = item["effects"].as_array().unwrap().iter().find(|line| line["name"] == alias).unwrap();
        assert_eq!(line["verbose_name"], verbose);
        assert_eq!(line["effect"]["name"], "Doublestrike and Doubleshot");
        assert_eq!(line["effect"]["slug"], "doublestrike-and-doubleshot");
        assert!(line["description"].as_str().unwrap().contains("Doublestrike"));
        let bonuses = line["bonuses"].as_array().unwrap();
        assert_eq!(bonuses.len(), 2);
        assert!(bonuses.iter().all(|bonus| bonus["value"] == amount));
    }
}

#[tokio::test]
async fn declared_stat_home_keeps_wording_when_a_carrier_changes_the_majority() {
    let root = std::env::temp_dir().join(format!("ddo-api-stat-home-{}", std::process::id()));
    let source = root.join("xml");
    let fixtures = fixture_data_dir().parent().unwrap().to_path_buf();
    common::copy_files(&fixtures.join("DataFiles"), &source);
    let cases = fixtures.join("effect-groups");
    let definitions = std::fs::read_to_string(input_file(&source, "ItemBuffs.xml")).unwrap();
    let additional = std::fs::read_to_string(input_file(&cases, "AbjurationFocus.Buffs.xml")).unwrap();
    std::fs::write(source.join("ItemBuffs.xml"), definitions.replace("</Buffs>", &format!("{additional}</Buffs>")))
        .unwrap();
    let item = std::fs::read_to_string(input_file(&cases, "AbjurationFocus.item")).unwrap();
    for (bonus_type, count) in [("Insight", 4), ("Equipment", 3)] {
        for index in 0..count {
            std::fs::write(
                source.join(format!("Items/Home{bonus_type}{index}.item")),
                item.replace("Abjuration Focus Carrier", &format!("Home {bonus_type} {index}"))
                    .replace("<BonusType>Insight</BonusType>", &format!("<BonusType>{bonus_type}</BonusType>")),
            )
            .unwrap();
        }
    }
    let canonical_path = fixture_db_path_with_data_edits("stat-home-canonical", |_| {});
    let canonical = rusqlite::Connection::open(canonical_path).unwrap();
    let groupings = ddo_etl::groupings::Groupings::from_database(&canonical).unwrap();
    let mut wording = Vec::new();
    for added in [false, true] {
        if added {
            std::fs::write(
                source.join("Items/HomeEquipment3.item"),
                item.replace("Abjuration Focus Carrier", "Home Equipment 3")
                    .replace("<BonusType>Insight</BonusType>", "<BonusType>Equipment</BonusType>"),
            )
            .unwrap();
        }
        let database_path = root.join(format!("home-{added}.db"));
        let _ = std::fs::remove_file(&database_path);
        let mut db = rusqlite::Connection::open(&database_path).unwrap();
        ddo_etl::build::build_database(
            &groupings,
            &source,
            &ddo_etl::wiki::WikiOverrides::default(),
            &ddo_etl::corrections::Corrections::default(),
            &mut db,
            &ddo_model::DatasetVersion { upstream_sha: "home-fixture".into(), built_at: "2026-10-28T00:00:00Z".into() },
        )
        .unwrap();
        let (_, _, response) = get_from(AppState::open(&database_path).unwrap(), "/v1/items/home-insight-0").await;
        let line = &response["effects"][0];
        wording.push((line["verbose_name"].clone(), line["description"].clone()));
    }
    assert_eq!(wording[0].0, "Insightful Abjuration Focus +2");
    assert_eq!(wording[0], wording[1]);
}

#[test]
fn feat_bonus_types_are_unnamed_on_enchantment_lines() {
    use ddo_api::{bonus_type_line_word, BonusTypeWording};
    assert_eq!(bonus_type_line_word("Feat", None, BonusTypeWording::Enchantment), None);
    assert_eq!(bonus_type_line_word("Feat", None, BonusTypeWording::SetBonus), Some("Feat"));
}

#[tokio::test]
async fn two_slot_feat_bonuses_match_the_response_schema() {
    let root = std::env::temp_dir().join(format!("ddo-api-two-slot-feat-{}", std::process::id()));
    let source = root.join("xml");
    let fixtures = fixture_data_dir().parent().unwrap().to_path_buf();
    common::copy_files(&fixtures.join("DataFiles"), &source);
    let path = input_file(&source, "Feats.xml");
    let feats = std::fs::read_to_string(&path).unwrap();
    let captured = std::fs::read_to_string(input_file(&fixtures, "effect-groups/Feats.xml")).unwrap();
    std::fs::write(path, feats.replace("</Feats>", &format!("{captured}</Feats>"))).unwrap();
    let canonical = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let groupings = ddo_etl::groupings::Groupings::from_database(&canonical).unwrap();
    let path = root.join("feat.db");
    let _ = std::fs::remove_file(&path);
    let mut db = rusqlite::Connection::open(&path).unwrap();
    ddo_etl::build::build_database(
        &groupings,
        &source,
        &ddo_etl::wiki::WikiOverrides::default(),
        &ddo_etl::corrections::Corrections::default(),
        &mut db,
        &ddo_model::DatasetVersion { upstream_sha: "two-slot-feat".into(), built_at: "2026-10-31T00:00:00Z".into() },
    )
    .unwrap();
    let state = AppState::open(&path).unwrap();
    let (status, _, response) = get_from(state.clone(), "/v1/feats/past-life-ranger-dark-hunter").await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert!(response["bonuses"].as_array().unwrap().iter().any(|bonus| bonus["value2"] == 1));
    let (_, _, spec) = get_from(state, "/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    response_matches_schema(&response, &schemas["FeatsDetailResponse"], schemas, "Dark Hunter").unwrap();
}

#[tokio::test]
async fn fixed_bonus_rows_supply_the_line_type_without_a_home() {
    let (_, _, response) = get("/v1/items/kundarak-delving-boots").await;
    let speed = response["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Speed").unwrap();
    assert_eq!(speed["bonus_type"], "Enhancement");
    assert!(speed["bonuses"].as_array().unwrap().iter().all(|bonus| bonus["bonus_type"] == "Enhancement"));
}

#[tokio::test]
async fn strength_aliases_preserve_tooltip_names_and_share_search() {
    let root = std::env::temp_dir().join(format!("ddo-api-strength-aliases-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let source = root.join("xml");
    let fixtures = fixture_data_dir().parent().unwrap().to_path_buf();
    common::copy_files(&fixtures.join("DataFiles"), &source);
    let cases = fixtures.join("effect-groups");
    let mut definitions = std::fs::read_to_string(input_file(&source, "ItemBuffs.xml")).unwrap();
    for file in ["StrengthSkills.Buffs.xml", "MightySkills.Buffs.xml"] {
        let additional = std::fs::read_to_string(input_file(&cases, file)).unwrap();
        definitions = definitions.replace("</Buffs>", &format!("{additional}</Buffs>"));
    }
    std::fs::write(source.join("ItemBuffs.xml"), definitions).unwrap();
    for file in ["StrengthSkills.item", "MightySkills.item"] {
        std::fs::copy(input_file(&cases, file), source.join("Items").join(file)).unwrap();
    }
    let canonical_path = fixture_db_path_with_data_edits("strength-alias-canonical", |root| {
        let relative = "effects/stat-groups/strength-skills.toml";
        std::fs::copy(input_file(&cases.join("data"), relative), root.join(relative)).unwrap();
    });
    let canonical = rusqlite::Connection::open(canonical_path).unwrap();
    let groupings = ddo_etl::groupings::Groupings::from_database(&canonical).unwrap();
    let database_path = root.join("aliases.db");
    let mut db = rusqlite::Connection::open(&database_path).unwrap();
    ddo_etl::build::build_database(
        &groupings,
        &source,
        &ddo_etl::wiki::WikiOverrides::default(),
        &ddo_etl::corrections::Corrections::default(),
        &mut db,
        &ddo_model::DatasetVersion { upstream_sha: "31ef0201".into(), built_at: "2026-10-23T00:00:00Z".into() },
    )
    .unwrap();
    ddo_etl::tree::rederive_data_build_tables(&db).unwrap();
    let state = AppState::open(&database_path).unwrap();
    for query in ["q=mighty", "q=strength", "bonus=Mighty%20Skills%20Bonus"] {
        let (status, _, response) = get_from(state.clone(), &format!("/v1/items?{query}&limit=200")).await;
        assert_eq!(status, StatusCode::OK, "{response}");
        for name in ["Pale Blue Ioun Stone (unsuppressed)", "The Repulsor Boots"] {
            assert!(item_names(&response).contains(&name), "{query}: {response}");
        }
    }
    let (_, _, effects) = get_from(state.clone(), "/v1/effects?q=mighty").await;
    assert_eq!(effects["total"], 1);
    assert_eq!(effects["effects"][0]["name"], "Strength Skills");
    let (status, headers, _) = get_from(state.clone(), "/v1/effects/mighty-skills-bonus").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/v1/effects/strength-skills");
    for (slug, expected) in [
        ("pale-blue-ioun-stone-unsuppressed", vec![("Strength Skills - Exceptional Bonus +2", 2)]),
        ("the-repulsor-boots", vec![("Insightful Mighty Skills Bonus +10", 10), ("Quality Mighty Skills Bonus +5", 5)]),
    ] {
        let (status, _, response) = get_from(state.clone(), &format!("/v1/items/{slug}")).await;
        assert_eq!(status, StatusCode::OK, "{response}");
        let lines = response["effects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["effect"]["slug"] == "strength-skills")
            .collect::<Vec<_>>();
        assert_eq!(lines.len(), expected.len(), "{response}");
        for (line, (name, amount)) in lines.into_iter().zip(expected) {
            assert_eq!(line["verbose_name"], name);
            assert_eq!(line["bonuses"].as_array().unwrap().len(), 2);
            assert!(line["bonuses"].as_array().unwrap().iter().all(|bonus| bonus["value"] == amount));
            assert!(line["description"].as_str().unwrap().contains("all Strength based skills"));
        }
    }
}

#[tokio::test]
async fn line_notes_follow_every_derived_target_and_preserve_kind_order() {
    let (status, _, heartwood) = get_from(note_fixture_state(), "/v1/items/heartwood").await;
    assert_eq!(status, StatusCode::OK, "{heartwood}");
    assert_eq!(heartwood["notes"], serde_json::json!([]));
    let lines = heartwood["effects"].as_array().unwrap();
    assert_eq!(
        lines[0]["notes"],
        serde_json::json!([
            {"kind":"game_bug","field":"value","qualifier":"Physical Sheltering / Insight","text":"The observed amount is ten instead of nine.","intended":9,"assumed":null,"in_game":true,"recorded":"2026-10-23"},
            {"kind":"unverified","field":"lines","qualifier":"Sheltering / Insight","text":"Are these separate Insight lines?","intended":null,"assumed":"Separate Physical and Magical Sheltering","in_game":false,"recorded":"2026-10-23"}
        ])
    );
    assert_eq!(lines[1]["notes"], serde_json::json!([lines[0]["notes"][1]]));
    for line in &lines[2..] {
        assert_eq!(line["notes"], serde_json::json!([]));
    }
    let (_, _, rampart) = get_from(note_fixture_state(), "/v1/items/epic-deaths-rampart").await;
    let lines = rampart["effects"].as_array().unwrap();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line["name"] == "Elemental Resistance" && line["bonus_type"] == "Competence")
            .count(),
        1
    );
    for line in lines {
        if line["name"] == "Elemental Resistance" && line["bonus_type"] == "Competence" {
            assert_eq!(line["notes"][0]["kind"], "unverified");
            assert_eq!(line["notes"][0]["assumed"], "Competence");
        } else {
            assert_eq!(line["notes"], serde_json::json!([]));
        }
    }
    assert_eq!(rampart["notes"], serde_json::json!([]));
}

#[tokio::test]
async fn removed_bonus_notes_stay_on_the_feat_detail() {
    let (status, _, feat) = get_from(note_fixture_state(), "/v1/feats/wild-shape-plague-wolf").await;
    assert_eq!(status, StatusCode::OK, "{feat}");
    let bonuses = feat["bonuses"].as_array().unwrap();
    assert!(!bonuses.iter().any(|bonus| bonus["stat"]["name"] == "Intelligence"));
    let charisma = bonuses.iter().find(|bonus| bonus["stat"]["name"] == "Charisma").unwrap();
    assert_eq!(charisma["value"], -4);
    assert_eq!(charisma["notes"].as_array().unwrap().len(), 1);
    assert_eq!(charisma["notes"][0]["kind"], "game_bug");
    assert_eq!(charisma["notes"][0]["intended"], -2);
    assert_eq!(charisma["notes"][0]["assumed"], Value::Null);
    assert_eq!(charisma["notes"][0]["in_game"], true);
    assert_eq!(feat["notes"].as_array().unwrap().len(), 1);
    assert_eq!(feat["notes"][0]["field"], "remove");
    assert_eq!(feat["notes"][0]["qualifier"], "Intelligence / Penalty");
    for bonus in bonuses.iter().filter(|bonus| bonus["stat"]["name"] != "Charisma") {
        assert_eq!(bonus["notes"], serde_json::json!([]));
    }
}

#[tokio::test]
async fn entity_notes_and_set_tier_notes_match_their_response_schemas() {
    let state = note_fixture_state();
    let (_, _, spec) = get_from(state.clone(), "/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    for (path, schema) in [
        ("/v1/items/cutthroats-smallblade-level-4", "ItemsDetailResponse"),
        ("/v1/augments/silverscale", "AugmentsDetailResponse"),
        ("/v1/effects/striding", "EffectsDetailResponse"),
    ] {
        let (status, _, detail) = get_from(state.clone(), path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {detail}");
        assert_eq!(
            detail["notes"],
            serde_json::json!([{"kind":"unverified","field":null,"qualifier":null,"text":"Is this the current version?","intended":null,"assumed":"As recorded","in_game":false,"recorded":"2026-10-23"}])
        );
        response_matches_schema(&detail, &schemas[schema], schemas, path).unwrap();
    }
    for (path, schema) in [
        ("/v1/items/heartwood", "ItemsDetailResponse"),
        ("/v1/items/epic-deaths-rampart", "ItemsDetailResponse"),
        ("/v1/feats/wild-shape-plague-wolf", "FeatsDetailResponse"),
        ("/v1/sets/the-inevitable-grave", "SetsDetailResponse"),
    ] {
        let (status, _, detail) = get_from(state.clone(), path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {detail}");
        response_matches_schema(&detail, &schemas[schema], schemas, path).unwrap();
        if path.starts_with("/v1/sets/") {
            assert_eq!(detail["notes"], serde_json::json!([]));
            let tiers = detail["tiers"].as_array().unwrap();
            assert_eq!(tiers.len(), 3);
            for tier in tiers {
                let lines = tier["effects"].as_array().unwrap();
                if tier["equipped_count"] == 3 {
                    let save = lines.iter().find(|line| line["name"] == "Will Save").unwrap();
                    assert_eq!(save["notes"][0]["assumed"], 2);
                    assert_eq!(lines.iter().filter(|line| !line["notes"].as_array().unwrap().is_empty()).count(), 1);
                } else {
                    assert!(lines.iter().all(|line| line["notes"] == serde_json::json!([])));
                }
            }
        }
    }
}

#[test]
fn note_json_values_accept_the_declared_schema_without_weakening_record_fields() {
    let json_schema = serde_json::to_value(<Value as utoipa::PartialSchema>::schema()).unwrap();
    let schemas = serde_json::Map::new();
    let record_schema =
        serde_json::json!({"type":"object","properties":{"assumed":json_schema},"required":["assumed"]});
    for assumed in [
        Value::Null,
        serde_json::json!(-2),
        serde_json::json!(true),
        serde_json::json!("As recorded"),
        serde_json::json!([1, "two", null]),
        serde_json::json!({"line":{"value":-4},"members":["Charisma"]}),
    ] {
        response_matches_schema(&serde_json::json!({"assumed":assumed}), &record_schema, &schemas, "note").unwrap();
    }
    for invalid in [serde_json::json!({}), serde_json::json!({"assumed":3,"undocumented":true})] {
        assert!(response_matches_schema(&invalid, &record_schema, &schemas, "note").is_err());
    }
    assert!(response_matches_schema(
        &serde_json::json!({"untyped":3}),
        &serde_json::json!({"type":"object"}),
        &schemas,
        "record"
    )
    .is_err());
    assert!(response_matches_schema(&Value::Null, &Value::Null, &schemas, "missing schema").is_err());
    assert!(response_matches_schema(&Value::Null, &serde_json::json!(false), &schemas, "forbidden").is_err());
}

#[tokio::test]
async fn note_queries_do_not_grow_from_one_to_fifty_owners() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state_with_data_edits("note-query-count", |root| {
        common::add_note_fixtures(root);
        let relative = "packs/free-to-play/the-harpers/quests/search-and-rescue/gear/heartwood.toml";
        let original =
            std::fs::read_to_string(input_file(&note_fixture_path().parent().unwrap().join("data"), relative)).unwrap();
        std::fs::write(root.join(relative), &original).unwrap();
        let folder = root.join(relative).parent().unwrap().to_owned();
        for index in 1..50 {
            std::fs::write(
                folder.join(format!("heartwood-review-{index}.toml")),
                original.replacen("name = \"Heartwood\"", &format!("name = \"Heartwood Review {index}\""), 1),
            )
            .unwrap();
        }
    });
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(_, _) = event {
                        QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let mut counts = Vec::new();
    for limit in [1, 50] {
        QUERY_COUNT.store(0, Ordering::SeqCst);
        let (status, _, page) =
            get_from(state.clone(), &format!("/v1/items?q=Heartwood&view=full&limit={limit}")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), limit);
        for item in items {
            assert_eq!(item["effects"][0]["notes"].as_array().unwrap().len(), 2);
            assert_eq!(item["effects"][1]["notes"].as_array().unwrap().len(), 1);
            assert_eq!(item["notes"], serde_json::json!([]));
        }
        counts.push(QUERY_COUNT.load(Ordering::SeqCst));
    }
    assert_eq!(counts[0], counts[1], "notes must be batched across owners");
}

#[tokio::test]
async fn packs_without_release_metadata_serve_explicit_nulls() {
    let (status, _, page) = get("/v1/adventure-packs").await;
    assert_eq!(status, StatusCode::OK);
    for pack in page["adventure_packs"].as_array().unwrap() {
        assert_eq!(pack.get("update"), Some(&Value::Null));
        assert_eq!(pack.get("released"), Some(&Value::Null));
        let (_, _, detail) = get(&format!("/v1/adventure-packs/{}", pack["id"])).await;
        assert_eq!(detail.get("update"), pack.get("update"));
        assert_eq!(detail.get("released"), pack.get("released"));
    }
}

#[tokio::test]
async fn data_entities_build_and_serve_authored_fields_without_ids() {
    let root = std::env::temp_dir().join(format!("ddo-api-data_dir-new-item-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    common::copy_files(&fixture_data_dir(), &data_dir);
    let new_item_file = data_dir.join("packs/magic-of-myth-drannor/quests/book-burning/gear/new-api-item.toml");
    std::fs::create_dir_all(new_item_file.parent().unwrap()).unwrap();
    std::fs::write(
        new_item_file,
        "name = 'New API Item'\nslot = 'Feet'\nitem_category = 'Clothing'\nwiki_url = 'https://ddowiki.com/page/Item:New_API_Item'\nminimum_level = 1\n[[source]]\nkind = 'quest'\nname = 'Book Burning'\nloot_type = 'chest'\n[[source]]\nkind = 'vendor'\nname = 'Morten Edgewright'\n[[modifier]]\neffect_type = 'Strength'\nbonus_type = 'Enhancement'\namount_type = 'Simple'\namounts = [6]\n[[modifier.requirement]]\nreq_type = 'Feat'\nitems = ['Power Attack']\n[[modifier]]\neffect_type = 'Constitution'\nbonus_type = 'Enhancement'\namount_type = 'Simple'\namounts = [2]\n",
    )
    .unwrap();
    let old_pack_folder = data_dir.join("packs/magic-of-myth-drannor");
    let pack_folder = data_dir.join("packs/u069-magic-of-myth-drannor");
    std::fs::rename(&old_pack_folder, &pack_folder).unwrap();
    std::fs::write(pack_folder.join("pack.toml"), "name = 'Magic of Myth Drannor'\nupdate = 'Update 69'\nreleased = '2024-08-14'\n[[citation]]\nurl = 'https://ddowiki.com/page/Magic_of_Myth_Drannor'\nread = '2026-10-13'\nnote = 'Release research fixture'\n").unwrap();
    let db_path = root.join("built.db");
    let mut db = rusqlite::Connection::open(&db_path).unwrap();
    ddo_etl::tree::build_from_data(&data_dir, &mut db).unwrap();
    let id: i64 = db.query_row("SELECT id FROM items WHERE name = 'New API Item'", [], |row| row.get(0)).unwrap();
    let exported_files = root.join("exported");
    ddo_etl::tree::export_database(&db, &exported_files).unwrap();
    let exported_item = std::fs::read_to_string(input_file(
        &exported_files,
        "packs/u069-magic-of-myth-drannor/quests/book-burning/gear/new-api-item.toml",
    ))
    .unwrap();
    assert!(exported_item.find("amounts = [6]").unwrap() < exported_item.find("amounts = [2]").unwrap());
    let exported_pack =
        std::fs::read_to_string(input_file(&exported_files, "packs/u069-magic-of-myth-drannor/pack.toml")).unwrap();
    assert!(exported_pack.contains("[[citation]]"));
    assert!(exported_pack.contains("note = \"Release research fixture\""));
    assert!(!exported_pack.contains("ddobuilder_correction"));
    let release_note: Option<String> = db
        .query_row(
            "SELECT note FROM citations WHERE owner_kind = 'adventure_packs' AND url = 'https://ddowiki.com/page/Magic_of_Myth_Drannor'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let release_corrections: i64 =
        db.query_row("SELECT COUNT(*) FROM corrections WHERE kind = 'release'", [], |row| row.get(0)).unwrap();
    assert_eq!(release_note.as_deref(), Some("Release research fixture"));
    assert_eq!(release_corrections, 0);
    drop(db);
    let state = AppState::open(&db_path).unwrap();
    let (status, _, packs) = get_from(state.clone(), "/v1/adventure-packs?q=Magic&sort=-released&sort=update").await;
    assert_eq!(status, StatusCode::OK);
    let pack = &packs["adventure_packs"][0];
    assert_eq!(pack["update"], "Update 69");
    assert_eq!(pack["released"], "2024-08-14");
    let (status, _, detail) = get_from(state.clone(), &format!("/v1/adventure-packs/{}", pack["id"])).await;
    assert_eq!(status, StatusCode::OK);
    for field in ["id", "slug", "update", "released"] {
        assert_eq!(detail[field], pack[field]);
    }
    let (status, _, item) = get_from(state.clone(), &format!("/v1/items/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(item["slug"], "new-api-item");
    assert_eq!(item["sources"][0]["name"], "Book Burning");
    assert_eq!(item["sources"][1]["name"], "Morten Edgewright");
    for (source, resource) in item["sources"].as_array().unwrap().iter().zip(["quests", "vendors"]) {
        let source_id = source["id"].as_i64().unwrap();
        let (status, _, entity) = get_from(state.clone(), &format!("/v1/{resource}/{source_id}")).await;
        assert_eq!(status, StatusCode::OK);
        for field in ["id", "slug", "name"] {
            assert_eq!(source[field], entity[field]);
        }
    }
    assert_eq!(item["modifiers"][0]["amounts"][0], 6);
    assert_eq!(item["modifiers"][1]["amounts"][0], 2);
    assert_eq!(item["modifiers"][0]["requirements"][0]["items"][0], "Power Attack");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn placeholder_icons_keep_their_served_names_when_the_data_omits_files() {
    let db_path = std::env::temp_dir().join(format!("ddo-api-placeholder-icons-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let mut db = rusqlite::Connection::open(&db_path).unwrap();
    build_fixture_database(&mut db);
    db.execute("INSERT INTO classes (name, large_icon, small_icon, slug) VALUES ('Unknown', 'Unknown', 'Unknown_Small', 'unknown')", [])
        .unwrap();
    let class_id = db.last_insert_rowid();
    db.execute("INSERT INTO spells (name, icon, slug) VALUES ('No spell trained', 'Unknown', 'no-spell-trained')", [])
        .unwrap();
    let spell_id = db.last_insert_rowid();
    ddo_etl::tree::rederive_data_build_tables(&db).unwrap();
    drop(db);
    let state = AppState::open(&db_path).unwrap();
    let (_, _, class) = get_from(state.clone(), &format!("/v1/classes/{class_id}")).await;
    let (_, _, spell) = get_from(state.clone(), &format!("/v1/spells/{spell_id}")).await;
    assert_eq!(class["large_icon"], "Unknown");
    assert_eq!(class["small_icon"], "Unknown_Small");
    assert_eq!(spell["icon"], "Unknown");
    let (_, _, classes) = get_from(state.clone(), "/v1/classes?limit=10000").await;
    let (_, _, spells) = get_from(state, "/v1/spells?limit=10000").await;
    assert_eq!(
        classes["classes"].as_array().unwrap().iter().find(|row| row["id"] == class_id).unwrap()["large_icon"],
        "Unknown"
    );
    assert_eq!(
        spells["spells"].as_array().unwrap().iter().find(|row| row["id"] == spell_id).unwrap()["icon"],
        "Unknown"
    );
    std::fs::remove_file(db_path).unwrap();
}

#[tokio::test]
async fn item_detail_serves_every_set_with_the_primary_first() {
    let db_path = std::env::temp_dir().join(format!("ddo-api-set-order-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let mut db = rusqlite::Connection::open(&db_path).unwrap();
    build_fixture_database(&mut db);
    let (item_id, primary_set_id): (i64, i64) = db
        .query_row(
            "SELECT i.id, s.id FROM items i JOIN set_bonuses s ON s.name = i.set_bonus ORDER BY i.id LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let secondary_set_ids = db
        .prepare("SELECT id FROM set_bonuses WHERE id <> ?1 ORDER BY id DESC LIMIT 2")
        .unwrap()
        .query_map([primary_set_id], |row| row.get::<_, i64>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(secondary_set_ids.len(), 2);
    db.execute("DELETE FROM set_bonus_items WHERE item_id = ?1", [item_id]).unwrap();
    for set_id in [secondary_set_ids[0], secondary_set_ids[1], primary_set_id] {
        db.execute("INSERT INTO set_bonus_items (item_id, set_id) VALUES (?1, ?2)", (item_id, set_id)).unwrap();
    }
    drop(db);
    let (_, _, item) = get_from(AppState::open(&db_path).unwrap(), &format!("/v1/items/{item_id}")).await;
    assert!(item.get("set").is_none() && item.get("set_name").is_none());
    let served_set_ids =
        item["sets"].as_array().unwrap().iter().map(|set| set["id"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!(served_set_ids[0], primary_set_id);
    assert_eq!(served_set_ids.len(), 3);
    assert!(secondary_set_ids.iter().all(|set_id| served_set_ids.contains(set_id)));
    std::fs::remove_file(db_path).unwrap();
}

#[tokio::test]
async fn detail_effects_render_family_stats_and_text_only_lines() {
    let item = item_detail_named("oozing").await;
    let lines = item["effects"].as_array().expect("item effects");
    assert!(item.get("bonuses").is_none());
    assert!(lines.iter().all(|line| {
        ["effect", "name", "tier", "verbose_name", "description", "value", "value2", "bonus_type", "bonuses", "damage"]
            .iter()
            .all(|key| line.get(*key).is_some())
    }));
    assert!(lines.iter().any(|line| line["bonuses"].as_array().is_some_and(|rows| !rows.is_empty())));
    assert!(lines.iter().any(|line| line["bonuses"] == serde_json::json!([])));

    let rune_arm = item_detail_named("echoes%20of%20night").await;
    let charge_rate =
        rune_arm["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Rune Arm Charge Rate").unwrap();
    assert_eq!(charge_rate["bonus_type"], "Enhancement");

    let (_, _, augment_list) = get("/v1/augments?q=Silverscale").await;
    let augment_id = augment_list["augments"][0]["id"].as_i64().unwrap();
    let (_, _, augment) = get(&format!("/v1/augments/{augment_id}")).await;
    assert!(augment.get("bonuses").is_none());
    assert!(augment["effects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|line| line["bonuses"].as_array().unwrap())
        .any(|bonus| bonus["stat"]["name"] == "Healing Amplification"));

    let (_, _, sets) = get("/v1/sets").await;
    let (_, _, set) = get(&format!("/v1/sets/{}", sets["sets"][0]["id"])).await;
    for tier in set["tiers"].as_array().unwrap() {
        assert!(tier.get("description").is_none());
        assert!(tier["effects"].is_array());
        assert!(tier.get("bonuses").is_none());
    }
}

#[tokio::test]
async fn complete_named_effect_titles_omit_types_without_changing_descriptions_or_other_templates() {
    let state = fixture_state_with_data_edits("omitted-bonus-type", |root| {
        let path = input_file(root, "effects/command.toml");
        let original = std::fs::read_to_string(&path).unwrap().replace("omits_bonus_type = true\n", "");
        std::fs::write(path, format!("omits_bonus_type = true\n{original}\n[[alias]]\nname = 'Quiet Command'\nverbose_name_template = 'Quiet Command +{{1}}'\nomits_bonus_type = true\n[[alias]]\nname = 'Typed Command'\nverbose_name_template = '%b1 Typed Command +{{1}}'\n")).unwrap();
        for (name, bonus_type, amount, alias) in [
            ("Nocturne Ring", "Insight", 3, None),
            ("Ring of Power", "Competence", 2, None),
            ("Quiet Command Ring", "Insight", 3, Some("Quiet Command")),
            ("Typed Command Ring", "Insight", 3, Some("Typed Command")),
        ] {
            let alias = alias.map_or(String::new(), |name| format!("alias = {name:?}\n"));
            std::fs::write(root.join(format!("packs/unsourced/gear/{}.toml", ddo_model::identity::slug(name))), format!("name = {name:?}\nslot = 'Ring'\nminimum_level = 8\nitem_category = 'Jewelry'\n[[effect]]\nname = 'Command'\n{alias}bonus_type = {bonus_type:?}\nvalue = {amount}\nvalue2 = -6\n")).unwrap();
        }
        let path = input_file(root, "packs/shared/gear/alabaster-of-the-twelve.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        let source = input_file(
            fixture_data_dir().parent().unwrap(),
            "effect-groups/data/effects/stat-groups/strength-skills.toml",
        );
        std::fs::copy(source, root.join("effects/stat-groups/strength-skills.toml")).unwrap();
        std::fs::write(
            path,
            format!("{original}\n[[effect]]\nname = 'Strength Skills'\nbonus_type = 'Insight'\nvalue = 5\n"),
        )
        .unwrap();
    });
    for (owner, title, description) in [
        ("nocturne-ring", "Command +3", "+3 Insight bonus"),
        ("ring-of-power", "Command +2", "+2 Competence bonus"),
        ("quiet-command-ring", "Quiet Command +3", "+3 Insight bonus"),
        ("typed-command-ring", "Insightful Typed Command +3", "+3 Insight bonus"),
    ] {
        let (status, _, response) = get_from(state.clone(), &format!("/v1/items/{owner}")).await;
        assert_eq!(status, StatusCode::OK, "{response}");
        let line = &response["effects"][0];
        assert_eq!(line["verbose_name"], title);
        assert!(line["description"].as_str().unwrap().contains(description));
        assert!(line["description"].as_str().unwrap().contains("-6 penalty on Hide"));
    }
    let (_, _, item) = get_from(state, "/v1/items/alabaster-of-the-twelve").await;
    let line = item["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Strength Skills").unwrap();
    assert_eq!(line["verbose_name"], "Insightful Strength Skills +5");
}

#[tokio::test]
async fn command_expands_charisma_skills_and_group_filters_find_its_item() {
    let plate = item_detail_named("grudgebearer").await;
    let command = plate["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Command").unwrap();
    let bonuses = command["bonuses"].as_array().unwrap();
    let grouped: Vec<_> = bonuses.iter().filter(|bonus| bonus["group"]["name"] == "Charisma Skills").collect();
    assert_eq!(grouped.len(), 6);
    assert!(grouped.iter().all(|bonus| bonus["value"] == command["value"] && bonus["bonus_type"] == "Insight"));
    assert!(bonuses.iter().any(|bonus| bonus["stat"]["name"] == "Hide" && bonus["bonus_type"] == "Penalty"));
    let (_, _, vocabulary) = get_list_rows("/v1/effects?kind=group").await;
    let group = effect_named(&vocabulary, "Charisma Skills", "group").unwrap();
    let (_, _, detail) = get(group["detail_path"].as_str().unwrap()).await;
    assert_eq!(detail["bonuses"].as_array().unwrap().len(), 6);
    for filter in ["Bluff", "Charisma%20Skills"] {
        let (_, _, page) = get(&format!("/v1/items?bonus={filter}")).await;
        assert!(item_names(&page).contains(&"Grudgebearer's Plate"), "{filter}");
    }
}

#[tokio::test]
async fn direct_skill_group_links_render_the_group_description() {
    let item = item_detail_named("lindal").await;
    let line = item["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Charisma Skills").unwrap();
    assert_eq!(line["description"], "+4 Insight bonus to all Charisma based skills.");
    assert_eq!(line["name"], "Charisma Skills");
    assert_eq!(line["verbose_name"], "Insightful Charisma Skills +4");
    assert!(line.get("text").is_none());
}

#[tokio::test]
async fn school_focus_uses_the_game_name_in_lines_and_filter_vocabulary() {
    let visor = item_detail_named("Visor%20of%20Fraz-Urb%27luu").await;
    assert!(visor["effects"].as_array().unwrap().iter().any(|line| line["name"] == "Illusion Focus"));
    let (_, _, rows) = get("/v1/effects?q=Illusion%20Focus").await;
    assert!(rows["effects"].as_array().unwrap().iter().any(|row| row["name"] == "Illusion Focus"));
    let (_, _, items) = get("/v1/items?bonus=Illusion%20Focus&limit=10000").await;
    assert!(item_names(&items).contains(&"Visor of Fraz-Urb'luu"));
    let (status, _, error) = get("/v1/items?bonus=Illusion%20Spell%20Focus").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
}

#[tokio::test]
async fn effect_lines_separate_labels_from_rendered_names() {
    let bracers = item_detail_named("Epic%20Ethereal%20Bracers").await;
    let lines = bracers["effects"].as_array().unwrap();
    let dexterity = lines.iter().find(|line| line["name"] == "Dexterity").unwrap();
    assert_eq!(dexterity["verbose_name"], "Dexterity +11");
    assert_eq!(dexterity["bonus_type"], "Enhancement");
    let riposte = lines.iter().find(|line| line["name"] == "Riposte IX").unwrap();
    assert_eq!(riposte["verbose_name"], "Riposte IX");
    assert!(riposte["value"].is_null());
    let speed = lines.iter().find(|line| line["name"] == "Speed XIV").unwrap();
    assert_eq!(speed["value"], 30);
    assert_eq!(speed["value2"], 14);
    assert!(lines.iter().all(|line| line.get("text").is_none()));

    let rune_arm = item_detail_named("Echoes%20of%20Night").await;
    let lore = rune_arm["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Sonic Lore").unwrap();
    assert_eq!(lore["verbose_name"], "Sonic Lore +8%");
    assert_eq!(lore["bonus_type"], "Equipment");
}

#[tokio::test]
async fn fixture_tooltip_templates_render_signed_units_types_groups_and_tiers() {
    let cases = [
        ("Epic%20Ethereal%20Bracers", "Dexterity", "Dexterity +11"),
        ("Epic%20Ethereal%20Bracers", "Riposte IX", "Riposte IX"),
        ("Epic%20Ethereal%20Bracers", "Speed XIV", "Speed XIV"),
        ("Echoes%20of%20Night", "Sonic Lore", "Sonic Lore +8%"),
        ("Alaric%27s%20Grim%20Gauntlets", "Wisdom", "Wisdom +14"),
        ("Alaric%27s%20Grim%20Gauntlets", "Dark Restoration Lore", "Dark Restoration Lore +23%"),
        ("Alaric%27s%20Grim%20Gauntlets", "Parrying", "Parrying +5"),
        ("Kardin%27s%20Eye", "Heightened Awareness", "Heightened Awareness 6"),
        ("Lindal%27s%20Mighty%20Belt", "Charisma Skills", "Insightful Charisma Skills +4"),
        ("Lindal%27s%20Mighty%20Belt", "Unwieldy", "Unwieldy"),
        ("Epic%20Ring%20of%20the%20Stalker", "Deception", "Deception +3"),
        ("Alarphon%27s%20Staff", "Spell Lore", "Spell Lore +6%"),
    ];
    for (item_search, effect_name, expected) in cases {
        let item = item_detail_named(item_search).await;
        let line = item["effects"].as_array().unwrap().iter().find(|line| line["name"] == effect_name).unwrap();
        assert_eq!(line["verbose_name"], expected, "{item_search} {effect_name}");
    }
    let belt = item_detail_named("Lindal%27s%20Mighty%20Belt").await;
    let unwieldy = belt["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Unwieldy").unwrap();
    assert_eq!(unwieldy["description"], "-2 Dexterity");
    assert_eq!(unwieldy["value"], -2);
    let invisibility = belt["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Invisibility").unwrap();
    assert_eq!(invisibility["verbose_name"], "Invisibility");
    assert_eq!(invisibility["value"], 2);
    let bracers = item_detail_named("Epic%20Ethereal%20Bracers").await;
    let speed = bracers["effects"].as_array().unwrap().iter().find(|line| line["name"] == "Speed XIV").unwrap();
    assert_eq!((speed["value"].as_i64(), speed["value2"].as_i64()), (Some(30), Some(14)));
    let (_, _, sets) = get("/v1/sets?q=Cooking%20By%20the%20Book").await;
    let set_id = sets["sets"][0]["id"].as_i64().unwrap();
    let (_, _, set) = get(&format!("/v1/sets/{set_id}")).await;
    let tier_line = &set["tiers"][0]["effects"][0];
    assert_eq!(tier_line["name"], "Universal Spell Power");
    assert_eq!(tier_line["verbose_name"], "+20 Artifact Bonus to Universal Spell Power");
    let (_, _, winter) = get("/v1/sets?q=Eminence%20of%20Winter").await;
    let winter_id = winter["sets"][0]["id"].as_i64().unwrap();
    let (_, _, winter) = get(&format!("/v1/sets/{winter_id}")).await;
    let armor = winter["tiers"].as_array().unwrap().iter().find(|tier| tier["equipped_count"] == 7).unwrap();
    assert_eq!(armor["effects"][0]["verbose_name"], "+15% Artifact Bonus to Armor Class");
}

#[tokio::test]
async fn effects_and_stats_share_one_slug_space() {
    let (_, _, page) = get("/v1/effects?limit=10000").await;
    let rows = page["effects"].as_array().unwrap();
    let family = rows.iter().find(|row| row["kind"] == "effect").unwrap();
    let stat = rows.iter().find(|row| row["kind"] == "stat").unwrap();
    let group = rows.iter().find(|row| row["kind"] == "group").unwrap();
    let slugs = rows.iter().map(|row| row["slug"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(slugs.len(), rows.len());
    for row in [family, stat, group] {
        assert_eq!(row["detail_path"], format!("/v1/effects/{}", row["id"]));
        assert!(row["bonus_types"].is_array());
        let (status, _, detail) = get(&format!("/v1/effects/{}", row["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        assert_eq!(detail["slug"], row["slug"]);
    }
}

#[tokio::test]
async fn repeated_item_vocabulary_filters_support_any_and_all() {
    let (_, _, feet) = get("/v1/items?slot=Feet").await;
    let (_, _, hands) = get("/v1/items?slot=Main%20Hand").await;
    let (_, _, either) = get("/v1/items?slot=Feet&slot=Main%20Hand").await;
    assert_eq!(either["total"].as_i64(), Some(feet["total"].as_i64().unwrap() + hands["total"].as_i64().unwrap()));
    let (status, _, invalid) = get("/v1/items?slot=Feet&slot_match=all").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid}");
    assert!(invalid["error"].as_str().unwrap().contains("slot"));
    let (status, _, invalid) = get("/v1/items?category=Armor&category_match=all").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid}");
    assert!(invalid["error"].as_str().unwrap().contains("category"));

    let (_, _, strength) = get("/v1/items?bonus=Strength").await;
    let (_, _, charisma) = get("/v1/items?bonus=Charisma").await;
    let (_, _, both) = get("/v1/items?bonus=Strength&bonus=Charisma&bonus_match=all").await;
    let strength_ids: std::collections::BTreeSet<_> =
        strength["items"].as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect();
    let charisma_ids: std::collections::BTreeSet<_> =
        charisma["items"].as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect();
    let expected: std::collections::BTreeSet<_> = strength_ids.intersection(&charisma_ids).copied().collect();
    let actual: std::collections::BTreeSet<_> =
        both["items"].as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect();
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn items_filter_by_any_or_all_sets_and_sort_by_first_set_name() {
    let first_set = "Cooking%20By%20the%20Book";
    let second_set = "Fried%20%26%20Frozen%20Frenzy";
    let (_, _, cooking) = get(&format!("/v1/items?set={first_set}&limit=10000")).await;
    let (_, _, fried) = get(&format!("/v1/items?set={second_set}&limit=10000")).await;
    let (_, _, either) = get(&format!("/v1/items?set={first_set}&set={second_set}&limit=10000")).await;
    let (_, _, both) = get(&format!("/v1/items?set={first_set}&set={second_set}&set_match=all&limit=10000")).await;
    let ids = |page: &Value| -> std::collections::BTreeSet<i64> {
        page["items"].as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect()
    };
    assert_eq!(ids(&either), ids(&cooking).union(&ids(&fried)).copied().collect());
    assert_eq!(ids(&both), ids(&cooking).intersection(&ids(&fried)).copied().collect());
    assert!(item_names(&both).contains(&"Fried Sword Fish"));

    let (status, _, unknown) = get("/v1/items?set=Unknown%20Set").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(unknown["error"].as_str().unwrap().contains("Unknown Set"));

    let (_, _, sorted) = get("/v1/items?sort=set&limit=10000").await;
    let set_names: Vec<_> =
        sorted["items"].as_array().unwrap().iter().filter_map(|row| row["sets"][0]["name"].as_str()).collect();
    assert!(set_names.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(sorted["items"].as_array().unwrap().last().unwrap()["sets"] == serde_json::json!([]));
    let fish = sorted["items"].as_array().unwrap().iter().find(|row| row["name"] == "Fried Sword Fish").unwrap();
    assert!(fish.get("set").is_none());
    assert_eq!(
        fish["sets"].as_array().unwrap().iter().map(|set| set["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Cooking By the Book", "Fried & Frozen Frenzy"]
    );

    let (_, _, spec) = get("/v1/openapi.json").await;
    let params = spec["paths"]["/v1/items"]["get"]["parameters"].as_array().unwrap();
    assert!(params.iter().any(|param| param["name"] == "set"));
    assert!(params.iter().any(|param| param["name"] == "set_match"));
}

#[tokio::test]
async fn sets_picker_supports_search_and_paging() {
    let (_, _, page) = get("/v1/sets?q=Cooking%20By%20the%20Book&limit=1&offset=0").await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["limit"], 1);
    assert_eq!(page["sets"][0]["name"], "Cooking By the Book");
    let (_, _, second_page) = get("/v1/sets?q=Cooking%20By%20the%20Book&limit=1&offset=1").await;
    assert_eq!(second_page["total"], 1);
    assert_eq!(second_page["sets"], serde_json::json!([]));
}

#[tokio::test]
async fn family_and_stat_detail_page_their_real_carriers() {
    let (_, _, vocabulary) = get_list_rows("/v1/effects").await;
    let freedom = effect_named(&vocabulary, "Freedom of Movement", "effect").unwrap();
    let family_path = freedom["detail_path"].as_str().unwrap();
    let (status, _, family) = get(&format!("{family_path}?items_limit=1&items_offset=1")).await;
    assert_eq!(status, StatusCode::OK, "{family}");
    assert_eq!(family["name"], "Freedom of Movement");
    assert_eq!(family["items"]["total"], 3);
    assert_eq!(family["items"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(family["items"]["offset"], 1);

    let strength = effect_named(&vocabulary, "Strength", "stat").unwrap();
    let (status, _, stat) = get(strength["detail_path"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{stat}");
    assert_eq!(stat["name"], "Strength");
    assert!(stat["items"]["total"].as_i64().unwrap() >= 3);
    let (_, _, stat_page) =
        get(&format!("{}?items_limit=1&items_offset=1", strength["detail_path"].as_str().unwrap())).await;
    assert_eq!(stat_page["items"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(stat_page["items"]["offset"], 1);

    let attack_speed = effect_named(&vocabulary, "Melee Attack Speed", "stat").unwrap();
    let (_, _, attack_speed_detail) = get(attack_speed["detail_path"].as_str().unwrap()).await;
    let bracers = attack_speed_detail["items"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Epic Ethereal Bracers")
        .unwrap();
    let speed = entity_reference(effect_named(&vocabulary, "Speed XIV", "effect").unwrap());
    assert_eq!(bracers["effect"], speed);
    assert_eq!(bracers["lines"][0]["effect"], speed);
    assert_eq!(bracers["bonus_type"], "Enhancement");
    assert_eq!(bracers["value"], 14);
    assert!(bracers["value2"].is_null());
    let (status, _, _) = get("/v1/effects/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let sneak_attack = effect_named(&vocabulary, "Deception", "effect").unwrap();
    let (_, _, sneak_attack_detail) = get(sneak_attack["detail_path"].as_str().unwrap()).await;
    assert!(sneak_attack_detail["tier"].is_null());
    let deception = effect_named(&vocabulary, "Deception +3", "effect").unwrap();
    let (_, _, step) = get(deception["detail_path"].as_str().unwrap()).await;
    assert_eq!(step["tier"]["group"], "Deception");
    assert_eq!(
        step["tier"]["steps"].as_array().unwrap().iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Deception +3", "Improved Deception"]
    );
    let carrier_id = step["items"]["items"][0]["id"].as_i64().unwrap();
    let (_, _, carrier) = get(&format!("/v1/items/{carrier_id}")).await;
    assert!(carrier["effects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|line| line["effect"]["id"] == deception["id"] && line["tier"]["group"] == "Deception"));

    let spell_focus = effect_named(&vocabulary, "Spell Focus Mastery", "effect").unwrap();
    let expected_id: i64 = rusqlite::Connection::open(fixture_db_path())
        .unwrap()
        .query_row("SELECT id FROM effects WHERE name = 'Spell Focus Mastery' AND is_stat = 0", [], |row| row.get(0))
        .unwrap();
    assert_eq!(spell_focus["id"], expected_id);
    let (_, _, mastery) = get(spell_focus["detail_path"].as_str().unwrap()).await;
    assert!(mastery["items"]["total"].as_i64().unwrap() > 0);
    let carrier = item_detail_named("Band%20of%20Diani%20ir%27Wynarn").await;
    let line =
        carrier["effects"].as_array().unwrap().iter().find(|line| line["effect"]["id"] == spell_focus["id"]).unwrap();
    assert_eq!(line["bonuses"].as_array().unwrap().len(), 1);
    assert_eq!(line["bonuses"][0]["stat"]["name"], "Spell DCs");

    let all_abilities = effect_named(&vocabulary, "All Ability Scores", "group").unwrap();
    assert!(all_abilities["bonus_types"]
        .as_array()
        .unwrap()
        .iter()
        .any(|kind| kind["name"] == "Artifact" && kind["item_count"] == 0));
    let (_, _, family) = get(all_abilities["detail_path"].as_str().unwrap()).await;
    assert_eq!(family["bonuses"].as_array().unwrap().len(), 6);
    let tier = &family["set_tiers"]["set_tiers"][0];
    let (_, _, set) = get(&format!("/v1/sets/{}", tier["set"]["id"])).await;
    assert_eq!(tier["set"], entity_reference(&set));
    let tier_line = set["tiers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["equipped_count"] == tier["equipped_count"])
        .unwrap()["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["effect"]["id"] == all_abilities["id"])
        .unwrap();
    assert_eq!(tier_line["bonuses"].as_array().unwrap().len(), 6);

    let combustion = effect_named(&vocabulary, "Combustion", "effect").unwrap();
    assert_eq!(combustion["item_count"], 0);
    let (_, _, current) = get(combustion["detail_path"].as_str().unwrap()).await;
    assert_eq!(current["items"]["total"], combustion["item_count"]);
    let (_, _, all) = get(&format!("{}?include_legacy=true", combustion["detail_path"].as_str().unwrap())).await;
    assert_eq!(all["items"]["total"], 1);
}

#[tokio::test]
async fn named_effect_carriers_page_links_and_nest_each_resolved_bonus() {
    let (_, _, vocabulary) = get_list_rows("/v1/effects").await;
    let riposte_id = effect_named(&vocabulary, "Riposte IX", "effect").unwrap()["id"].as_i64().unwrap();
    let (_, _, riposte) = get(&format!("/v1/effects/{riposte_id}?items_limit=100")).await;
    let bracers: Vec<_> = riposte["items"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["name"] == "Epic Ethereal Bracers")
        .collect();
    assert_eq!(bracers.len(), 1);
    assert!(bracers[0]["value"].is_null());
    assert_eq!(bracers[0]["bonus_type"], "Insight");
    assert_eq!(bracers[0]["effect"], Value::Null);
    assert_eq!(bracers[0]["lines"][0]["effect"], Value::Null);
    assert_eq!(bracers[0]["line"]["name"], "Riposte IX");
    assert_eq!(bracers[0]["line"]["verbose_name"], "Riposte IX");
    assert!(bracers[0]["line"].get("text").is_none());
    assert_eq!(bracers[0]["bonuses"].as_array().unwrap().len(), 2);
    for (name, value) in [("Armor Class", 5), ("Saving Throws", 4)] {
        let stat = entity_reference(effect_named(&vocabulary, name, "stat").unwrap());
        assert!(bracers[0]["bonuses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["stat"] == stat && row["value"] == value));
        assert!(riposte["bonuses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["target"] == stat && row["target_kind"] == "stat"));
    }
    assert_eq!(riposte["items"]["total"], riposte["items"]["items"].as_array().unwrap().len());

    let deception_id = effect_named(&vocabulary, "Improved Deception", "effect").unwrap()["id"].as_i64().unwrap();
    let (_, _, deception) = get(&format!("/v1/effects/{deception_id}?items_limit=100")).await;
    assert!(deception["items"]["items"].as_array().unwrap().iter().any(|row| row["bonus_type"] == "Enhancement"));

    let strength_id = effect_named(&vocabulary, "Strength", "stat").unwrap()["id"].as_i64().unwrap();
    let (_, _, strength) = get(&format!("/v1/effects/{strength_id}?augments_limit=100")).await;
    assert!(strength["augments"]["augments"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["name"] == "Solar Gem of Strength (Heroic)" && row["line"]["name"] == "Strength"));
    let all_abilities_id = effect_named(&vocabulary, "All Ability Scores", "group").unwrap()["id"].as_i64().unwrap();
    let (_, _, all_abilities) = get(&format!("/v1/effects/{all_abilities_id}")).await;
    assert!(all_abilities["set_tiers"]["set_tiers"].as_array().unwrap().iter().any(|row| {
        row["bonuses"].as_array().is_some_and(|rows| rows.len() == 6)
            && row["line"]["name"] == "All Ability Scores"
            && row["line"]["verbose_name"].as_str().is_some_and(|line| line.contains("All Ability Scores"))
    }));
}

fn fixture_state_with_sql(injected_sql: &str, test_name: &str) -> AppState {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    build_fixture_database(&mut db);
    db.execute_batch(injected_sql).unwrap();
    let path = std::env::temp_dir().join(format!("ddo-api-{test_name}-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    db.execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
    AppState::open(&path).unwrap()
}

#[tokio::test]
async fn effect_detail_totals_count_distinct_owners_and_match_the_vocabulary_row() {
    let state = fixture_state_with_sql(
        "INSERT INTO item_effects (item_id, effect_id, bonus_type_id, value, sort_order)
         SELECT item_id, effect_id, bonus_type_id, value, 990 FROM item_effects
          WHERE effect_id = (SELECT id FROM effects WHERE name = 'Strength' AND is_stat = 1) AND value IS NOT NULL
          LIMIT 1;",
        "repeated-link",
    );
    let (_, _, vocabulary) = get_from(state.clone(), "/v1/effects?limit=10000").await;
    let mut repeated_owner_rows = 0;
    for row in vocabulary["effects"].as_array().unwrap() {
        let path = format!(
            "{}?items_limit=10000&augments_limit=10000&set_tiers_limit=10000&include_legacy=false",
            row["detail_path"].as_str().unwrap()
        );
        let (_, _, detail) = get_from(state.clone(), &path).await;
        for (page_key, count_key) in [("items", "item_count"), ("augments", "augment_count")] {
            let owners = detail[page_key][page_key].as_array().unwrap();
            let distinct_owner_ids: std::collections::BTreeSet<i64> =
                owners.iter().map(|owner| owner["id"].as_i64().unwrap()).collect();
            assert_eq!(distinct_owner_ids.len(), owners.len(), "{} {page_key} rows are owners", row["name"]);
            assert_eq!(detail[page_key]["total"], row[count_key], "{} {page_key} total", row["name"]);
            repeated_owner_rows +=
                owners.iter().filter(|owner| owner["lines"].as_array().map_or(0, Vec::len) > 1).count();
        }
        let tiers = detail["set_tiers"]["set_tiers"].as_array().unwrap();
        let distinct_tiers: std::collections::BTreeSet<(i64, i64)> = tiers
            .iter()
            .map(|tier| (tier["set"]["id"].as_i64().unwrap(), tier["equipped_count"].as_i64().unwrap()))
            .collect();
        assert_eq!(distinct_tiers.len(), tiers.len(), "{} set tier rows are owners", row["name"]);
        assert_eq!(detail["set_tiers"]["total"], tiers.len(), "{} set tier total", row["name"]);
        let distinct_set_ids: std::collections::BTreeSet<i64> =
            tiers.iter().map(|tier| tier["set"]["id"].as_i64().unwrap()).collect();
        assert_eq!(distinct_set_ids.len() as i64, row["set_count"].as_i64().unwrap(), "{} sets", row["name"]);
    }
    assert!(repeated_owner_rows > 0, "the injected second Strength link groups under its owner");
}

fn item_ids_in_page(page: &Value) -> std::collections::BTreeSet<i64> {
    page["items"].as_array().unwrap().iter().map(|item| item["id"].as_i64().unwrap()).collect()
}

async fn item_ids_matching(state: &AppState, query: &str) -> std::collections::BTreeSet<i64> {
    let (status, _, page) = get_from(state.clone(), &format!("/v1/items?{query}&limit=10000")).await;
    assert_eq!(status, StatusCode::OK, "{query}: {page}");
    let ids = item_ids_in_page(&page);
    assert_eq!(page["total"], ids.len(), "{query}: expected the complete page");
    ids
}

async fn assert_item_filter_vocabulary(
    state: &AppState,
    parameter: &str,
    route: &str,
    rows_key: &str,
    value_key: &str,
    count_key: &str,
) {
    let separator = if route.contains('?') { '&' } else { '?' };
    let (status, _, vocabulary) = get_from(state.clone(), &format!("{route}{separator}limit=10000")).await;
    assert_eq!(status, StatusCode::OK, "{vocabulary}");
    let rows = vocabulary[rows_key].as_array().unwrap();
    assert!(!rows.is_empty(), "{route}");
    assert_eq!(vocabulary["total"], rows.len());
    let values = rows.iter().map(|row| row[value_key].as_str().unwrap()).collect::<Vec<_>>();
    for row in rows {
        let query = serde_urlencoded::to_string([(parameter, row[value_key].as_str().unwrap())]).unwrap();
        let ids = item_ids_matching(state, &query).await;
        assert_eq!(row[count_key], ids.len(), "{parameter}: {row}");
    }
    let (status, _, rejected) = get_from(state.clone(), &format!("/v1/items?{parameter}=not-a-value")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        rejected["error"],
        format!("unknown {parameter} \"not-a-value\"; accepted values: {}", values.join(", "))
    );
}

#[tokio::test]
async fn items_filter_by_weapon_ability_on_whole_abilities() {
    let state = AppState::open(item_filter_fixture_path()).unwrap();
    let orb = item_ids_matching(&state, "q=Thunder-Forged%20Orb").await;
    let staff = item_ids_matching(&state, "q=Alarphon").await;
    let sireth = item_ids_matching(&state, "q=Sireth").await;
    assert_eq!(orb.len(), 1);
    assert_eq!(staff.len(), 1);
    assert_eq!(sireth.len(), 1);
    let (_, _, staff_detail) = get_from(state.clone(), "/v1/items/alarphons-staff").await;
    assert_eq!(staff_detail["weapon"]["attack_abilities"], serde_json::json!([]));
    assert_eq!(staff_detail["weapon"]["damage_abilities"], serde_json::json!([]));
    for role in ["attack", "damage"] {
        let parameter = format!("{role}_ability");
        assert_item_filter_vocabulary(
            &state,
            &parameter,
            "/v1/weapon-abilities",
            "weapon_abilities",
            "name",
            &format!("{role}_item_count"),
        )
        .await;
        let strength = item_ids_matching(&state, &format!("{parameter}=Strength")).await;
        assert!(sireth.is_subset(&strength));
        assert!(staff.is_disjoint(&strength));
        for ability in ["Intelligence", "Charisma"] {
            assert_eq!(item_ids_matching(&state, &format!("{parameter}={ability}")).await, orb);
        }
        for mode in ["any", "all"] {
            assert_eq!(
                item_ids_matching(
                    &state,
                    &format!("{parameter}=Intelligence&{parameter}=Charisma&{parameter}_match={mode}")
                )
                .await,
                orb
            );
        }
        for chosen in [vec!["Intelligence", "Charisma", "Wisdom"], vec!["Strength", "Dexterity"]] {
            let chosen_query =
                serde_urlencoded::to_string(chosen.iter().map(|ability| (&parameter, ability)).collect::<Vec<_>>())
                    .unwrap();
            let query = format!("{chosen_query}&{parameter}_match=all");
            assert!(item_ids_matching(&state, &query).await.is_empty(), "{query}");
        }
        assert_eq!(
            item_ids_matching(
                &state,
                &format!("{parameter}=Intelligence&{parameter}=Intelligence&{parameter}_match=all")
            )
            .await,
            orb
        );
        for query in [format!("{parameter}="), format!("{parameter}=%20"), format!("{parameter}_match=all")] {
            assert_eq!(item_ids_matching(&state, &query).await, item_ids_matching(&state, "").await);
        }
        for invalid in ["dexterity", "Dex", "Strength%2C%20Dexterity"] {
            let (status, _, rejected) = get_from(state.clone(), &format!("/v1/items?{parameter}={invalid}")).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
            assert!(rejected["error"]
                .as_str()
                .unwrap()
                .ends_with("accepted values: Strength, Dexterity, Constitution, Intelligence, Wisdom, Charisma"));
        }
        let (status, _, rejected) = get_from(state.clone(), &format!("/v1/items?{parameter}_match=neither")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
    }
    let dexterity = item_ids_matching(&state, "attack_ability=Dexterity").await;
    assert_eq!(dexterity.len(), 5);
    assert!(item_ids_matching(&state, "damage_ability=Dexterity").await.is_empty());
    assert!(orb.is_disjoint(&dexterity));
    assert!(staff.is_disjoint(&dexterity));
    let strength = item_ids_matching(&state, "attack_ability=Strength").await;
    assert_eq!(
        item_ids_matching(&state, "attack_ability=Strength&attack_ability=Dexterity").await,
        strength.union(&dexterity).copied().collect()
    );
    assert_eq!(item_ids_matching(&state, "attack_ability=Intelligence&damage_ability=Charisma").await, orb);
    assert!(item_ids_matching(&state, "attack_ability=Strength&damage_ability=Charisma").await.is_empty());
}

#[tokio::test]
async fn items_filter_by_material_socket_and_crafting_system() {
    let state = AppState::open(item_filter_fixture_path()).unwrap();
    for (parameter, route, rows_key, value_key) in [
        ("material", "/v1/item-materials", "item_materials", "name"),
        ("socket", "/v1/augment-slot-types", "augment_slot_types", "name"),
        ("crafting_system", "/v1/crafting-systems?has_items=true", "crafting_systems", "slug"),
    ] {
        assert_item_filter_vocabulary(&state, parameter, route, rows_key, value_key, "item_count").await;
    }
    let orb = item_ids_matching(&state, "q=Thunder-Forged%20Orb").await;
    let steel = item_ids_matching(&state, "material=Steel").await;
    let leather = item_ids_matching(&state, "material=Leather").await;
    assert!(!steel.is_empty());
    assert!(!leather.is_empty());
    assert_eq!(
        item_ids_matching(&state, "material=Steel&material=Leather").await,
        steel.union(&leather).copied().collect()
    );
    for mode in ["any", "all", "neither"] {
        let (status, _, rejected) =
            get_from(state.clone(), &format!("/v1/items?material=Steel&material_match={mode}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(rejected["error"], "material does not support a match mode");
    }
    let red = item_ids_matching(&state, "socket=red").await;
    let blue = item_ids_matching(&state, "socket=blue").await;
    assert_eq!(item_ids_matching(&state, "socket=Red").await, red);
    assert_eq!(item_ids_matching(&state, "socket=%20Red%20").await, red);
    assert_eq!(item_ids_matching(&state, "socket=red&socket=blue").await, red.union(&blue).copied().collect());
    let both = item_ids_matching(&state, "socket=red&socket=blue&socket_match=all").await;
    assert_eq!(both, red.intersection(&blue).copied().collect());
    assert_eq!(both, orb);
    assert_eq!(item_ids_matching(&state, "socket=red&socket=red&socket_match=all").await, red);
    let (_, _, detail) = get_from(state.clone(), "/v1/items/thunder-forged-orb").await;
    assert_eq!(item_slots(&detail).into_iter().filter(|slot| slot["slot_type"]["name"] == "red").count(), 2);
    assert_eq!(detail["crafting_systems"].as_array().unwrap().len(), 2);
    assert_eq!(item_ids_matching(&state, "crafting_system=thunder-forged").await, orb);
    assert_eq!(
        item_ids_matching(
            &state,
            "crafting_system=thunder-forged&crafting_system=heroic-green-steel&crafting_system_match=all"
        )
        .await,
        orb
    );
    let system_id = detail["crafting_systems"][0]["id"].as_i64().unwrap();
    let system_slug = detail["crafting_systems"][0]["slug"].as_str().unwrap();
    assert_eq!(
        item_ids_matching(&state, &format!("crafting_system={system_id}")).await,
        item_ids_matching(&state, &format!("crafting_system={system_slug}")).await
    );
    let query = "attack_ability=Intelligence&damage_ability=Charisma&material=Adamantine&socket=red&crafting_system=thunder-forged";
    assert_eq!(item_ids_matching(&state, query).await, orb);
    assert!(item_ids_matching(&state, &format!("{query}&category=Armor")).await.is_empty());
    for parameter in ["material", "socket", "crafting_system"] {
        assert_eq!(item_ids_matching(&state, &format!("{parameter}=%20")).await, item_ids_matching(&state, "").await);
    }
    let (_, _, materials) = get_from(state.clone(), "/v1/item-materials?limit=10000").await;
    let flesh = materials["item_materials"].as_array().unwrap().iter().find(|row| row["name"] == "Flesh").unwrap();
    assert_eq!(flesh["item_count"], 0);
    assert!(item_ids_matching(&state, "material=Flesh").await.is_empty());
    let fish = item_ids_matching(&state, "material=Flesh&include_legacy=true").await;
    assert_eq!(fish.len(), 1);
    assert_eq!(fish, item_ids_matching(&state, "q=Fried%20Sword%20Fish&include_legacy=true").await);
}

#[tokio::test]
async fn repeated_source_and_socket_filters_use_union_or_intersection() {
    let path = fixture_db_path_with_data_edits("source-intersection", |data_dir| {
        std::fs::write(
            data_dir.join("packs/free-to-play/chains/second-fixture-chain.toml"),
            "name = \"Second Fixture Chain\"\npack = \"Free to Play\"\nquests = [\"The Grotto\"]\n\n[[citation]]\nurl = \"https://ddowiki.com/page/The_Lost_Seekers\"\nread = \"2026-10-02\"\n",
        )
        .unwrap();
        let reward =
            input_file(data_dir, "packs/the-necropolis-part-3/quests/the-cursed-crypt/gear/docent-of-defiance.toml");
        let mut contents = std::fs::read_to_string(&reward).unwrap();
        contents.push_str("\n[[source]]\nkind = \"quest_chain\"\nname = \"Second Fixture Chain\"\n");
        std::fs::write(reward, contents).unwrap();
    });
    let state = AppState::open(&path).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    for (filter, sql) in [
        (
            "pack",
            "SELECT DISTINCT ap.name FROM loot_adventure_packs lp JOIN adventure_packs ap ON ap.id = lp.pack_id ORDER BY ap.name LIMIT 2",
        ),
        (
            "quest",
            "SELECT DISTINCT quest_id FROM sources WHERE kind = 'quest' AND quest_id IS NOT NULL ORDER BY quest_id LIMIT 2",
        ),
        (
            "quest_chain",
            "SELECT DISTINCT chain_id FROM sources WHERE kind = 'quest_chain' AND chain_id IS NOT NULL ORDER BY chain_id LIMIT 2",
        ),
        (
            "saga",
            "SELECT DISTINCT saga_id FROM sources WHERE kind = 'saga' AND saga_id IS NOT NULL ORDER BY saga_id LIMIT 2",
        ),
        (
            "socket",
            "SELECT DISTINCT t.label FROM item_augment_slots s JOIN augment_slot_types t ON t.id = s.slot_id ORDER BY t.label LIMIT 2",
        ),
        (
            "crafting_system",
            "SELECT DISTINCT cs.slug FROM sources s JOIN crafting_systems cs ON cs.id = s.crafting_system_id WHERE s.kind = 'crafting_system' ORDER BY cs.slug LIMIT 2",
        ),
    ] {
        let mut statement = db.prepare(sql).unwrap();
        let values: Vec<String> = statement
            .query_map([], |row| row.get::<_, rusqlite::types::Value>(0))
            .unwrap()
            .map(|result| match result.unwrap() {
                rusqlite::types::Value::Text(text) => text,
                rusqlite::types::Value::Integer(number) => number.to_string(),
                other => panic!("unexpected filter value {other:?}"),
            })
            .collect();
        assert_eq!(values.len(), 2, "{filter} fixture needs two values");
        let single_paths: Vec<String> = values
            .iter()
            .map(|value| format!("/v1/items?{}&limit=10000", serde_urlencoded::to_string([(filter, value)]).unwrap()))
            .collect();
        let (first_status, _, first) = get_from(state.clone(), &single_paths[0]).await;
        let (second_status, _, second) = get_from(state.clone(), &single_paths[1]).await;
        assert_eq!(first_status, StatusCode::OK, "{}: {first}", single_paths[0]);
        assert_eq!(second_status, StatusCode::OK, "{}: {second}", single_paths[1]);
        assert_ne!(item_ids_in_page(&first), item_ids_in_page(&second), "{filter} needs distinct result sets");
        let base_query = serde_urlencoded::to_string([(filter, &values[0]), (filter, &values[1])]).unwrap();
        let (status, _, any) = get_from(state.clone(), &format!("/v1/items?{base_query}&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{filter}: {any}");
        let (status, _, all) = get_from(state.clone(), &format!("/v1/items?{base_query}&{filter}_match=all&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{filter}: {all}");
        assert_eq!(item_ids_in_page(&any), item_ids_in_page(&first).union(&item_ids_in_page(&second)).copied().collect(), "{filter} any");
        assert_eq!(item_ids_in_page(&all), item_ids_in_page(&first).intersection(&item_ids_in_page(&second)).copied().collect(), "{filter} all");
        let (status, _, invalid) = get_from(state.clone(), &format!("/v1/items?{filter}_match=neither")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{filter}: {invalid}");
    }
}

#[tokio::test]
async fn effect_filter_matches_families_ladders_and_typed_stats() {
    let (_, _, deception) = get("/v1/items?bonus=Deception&limit=10000").await;
    let (_, _, improved) = get("/v1/items?bonus=Improved%20Deception&limit=10000").await;
    assert!(item_ids_in_page(&improved).is_subset(&item_ids_in_page(&deception)));

    let (_, _, typed) = get("/v1/items?bonus=Strength%3AEnhancement&limit=10000").await;
    assert!(typed["total"].as_i64().unwrap() > 0);
    for item in typed["items"].as_array().unwrap() {
        let (_, _, detail) = get(&format!("/v1/items/{}", item["id"])).await;
        assert!(detail["effects"].as_array().unwrap().iter().any(|line| {
            line["bonuses"]
                .as_array()
                .unwrap()
                .iter()
                .any(|bonus| bonus["stat"]["name"] == "Strength" && bonus["bonus_type"] == "Enhancement")
        }));
    }
    let (status, _, unknown_type) = get("/v1/items?bonus=Strength%3ANotAType").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(unknown_type["error"], r#"unknown bonus "Strength:NotAType""#);

    let (status, _, canonical) = get("/v1/items?bonus=Constitution%3AInsight").await;
    assert_eq!(status, StatusCode::OK, "{canonical}");
    let (status, _, alias) = get("/v1/items?bonus=Constitution%3AInsightful").await;
    assert_eq!(status, StatusCode::OK, "{alias}");
    assert_eq!(canonical, alias);

    let (status, _, unknown_slot) = get("/v1/items?slot=Bogus").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(unknown_slot["error"].as_str().unwrap().contains("slot"));
}

const BONUS_FILTER_ROUTES: [&str; 5] = [
    "/v1/items",
    "/v1/augments",
    "/v1/random-effects",
    "/v1/crafting-systems/nearly-finished/options",
    "/v1/crafting-systems/nearly-finished/augments",
];

#[tokio::test]
async fn bonus_filter_routes_match_openapi() {
    let (status, _, spec) = get("/v1/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    let declared_routes = spec["paths"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, route)| {
            route["get"]["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|parameter| parameter["in"] == "query" && parameter["name"] == "bonus")
        })
        .map(|(path, _)| path.replace("{slug}", "nearly-finished"))
        .collect::<std::collections::BTreeSet<_>>();
    let tested_routes = BONUS_FILTER_ROUTES.into_iter().map(str::to_owned).collect();
    assert_eq!(declared_routes, tested_routes);
}

#[tokio::test]
async fn bonus_filter_accepts_every_served_name_with_a_colon_on_every_route() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, catalogue) = get_from(state.clone(), "/v1/effects?limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{catalogue}");
    let effects = catalogue["effects"].as_array().unwrap();
    assert_eq!(catalogue["total"].as_u64().unwrap(), effects.len() as u64);
    let colon_names = effects
        .iter()
        .flat_map(|effect| {
            let aliases = effect["aliases"].as_array().unwrap().iter().map(|alias| ("alias", alias));
            std::iter::once(("name", &effect["name"]))
                .chain(aliases)
                .map(move |(field, name)| (effect, field, name.as_str().unwrap()))
        })
        .filter(|(_, _, name)| name.contains(':'))
        .collect::<Vec<_>>();
    for field in ["name", "alias"] {
        assert!(colon_names.iter().any(|(_, name_field, _)| *name_field == field), "no {field} holds a colon");
    }
    let mut mismatches = Vec::new();
    for (effect, field, name) in colon_names {
        let query = serde_urlencoded::to_string([("bonus", name)]).unwrap();
        for route in BONUS_FILTER_ROUTES {
            let path = format!("{route}?{query}");
            let (status, _, page) = get_from(state.clone(), &path).await;
            if status != StatusCode::OK {
                mismatches.push(format!("{path}: expected 200, got {status} {page}"));
            } else if route == "/v1/items" && effect["kind"] == "effect" && field == "name" {
                assert_eq!(page["total"], effect["item_count"], "{path}");
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[tokio::test]
async fn bonus_filter_whole_names_take_precedence_over_typed_stats() {
    let mut mismatches = Vec::new();
    for (label, files, effect_name) in [
        (
            "effect",
            &[
                (
                    "effects/strength-enhancement.toml",
                    "name = 'Strength:Enhancement'\nverbose_name_template = 'Strength:Enhancement'\n",
                ),
            ][..],
            "Strength:Enhancement",
        ),
        (
            "tier-group",
            &[
                ("effects/tiers/strength-enhancement.toml", "name = 'Strength:Enhancement'\n"),
                ("effects/colon-precedence.toml", "name = 'Colon Precedence'\nverbose_name_template = 'Colon Precedence'\ntier_group = 'Strength:Enhancement'\ntier = 1\n"),
            ][..],
            "Colon Precedence",
        ),
    ] {
        let state = fixture_state_with_data_edits(&format!("bonus-colon-{label}"), |root| {
            for (relative_path, contents) in files {
                std::fs::write(root.join(relative_path), contents).unwrap();
            }
            let item_path = input_file(root, "packs/shared/gear/alabaster-of-the-twelve.toml");
            let item = std::fs::read_to_string(&item_path).unwrap();
            std::fs::write(item_path, format!("{item}\n[[effect]]\nname = '{effect_name}'\n")).unwrap();
        });
        let (status, _, page) = get_from(state, "/v1/items?bonus=Strength%3AEnhancement&limit=10000").await;
        if status != StatusCode::OK || page["total"] != 1 || item_names(&page) != ["Alabaster of the Twelve"] {
            mismatches.push(format!("{label}: expected only Alabaster of the Twelve, got {status} {page}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[tokio::test]
async fn bonus_filter_rejections_echo_the_whole_trimmed_value_on_every_route() {
    let mut mismatches = Vec::new();
    for route in BONUS_FILTER_ROUTES {
        for (encoded_bonus, expected_error) in [
            ("Strength%3ANotAType", r#"unknown bonus "Strength:NotAType""#),
            ("%20Strength%3ANotAType%20", r#"unknown bonus "Strength:NotAType""#),
            ("Strength%3A", r#"unknown bonus "Strength:""#),
            ("NotAStat%3AEnhancement", r#"unknown bonus "NotAStat:Enhancement""#),
            ("NotAStat", r#"unknown bonus "NotAStat""#),
        ] {
            let path = format!("{route}?bonus={encoded_bonus}");
            let (status, _, rejection) = get(&path).await;
            if status != StatusCode::BAD_REQUEST || rejection["error"] != expected_error {
                mismatches.push(format!("{path}: expected 400 {expected_error}, got {status} {rejection}"));
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[tokio::test]
async fn item_effect_rendering_uses_one_query_at_small_and_large_link_counts() {
    static EFFECT_QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    static OPTION_EFFECT_QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let mut statement =
        db.prepare("SELECT item_id, COUNT(*) FROM item_effects GROUP BY item_id ORDER BY COUNT(*)").unwrap();
    let counts: Vec<(i64, i64)> =
        statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect();
    assert!(counts.last().unwrap().1 > counts.first().unwrap().1);
    let state = fixture_state();
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(statement, _) = event {
                        if statement.sql().contains("FROM item_effects j JOIN effects e") {
                            EFFECT_QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                        }
                        if statement.sql().contains("FROM socket_option_effects j JOIN effects e") {
                            OPTION_EFFECT_QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    for (item_id, _) in [counts[0], *counts.last().unwrap()] {
        EFFECT_QUERY_COUNT.store(0, Ordering::SeqCst);
        OPTION_EFFECT_QUERY_COUNT.store(0, Ordering::SeqCst);
        let (status, _, item) = get_from(state.clone(), &format!("/v1/items/{item_id}")).await;
        assert_eq!(status, StatusCode::OK, "{item}");
        assert_eq!(EFFECT_QUERY_COUNT.load(Ordering::SeqCst), 1, "item {item_id}");
        assert_eq!(OPTION_EFFECT_QUERY_COUNT.load(Ordering::SeqCst), 1, "item {item_id}");
    }
}

#[tokio::test]
async fn augment_page_query_count_does_not_grow_with_rows() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    static EFFECT_QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state();
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(statement, _) = event {
                        QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                        if statement.sql().contains("FROM augment_effects j JOIN effects e") {
                            EFFECT_QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let mut counts = Vec::new();
    for limit in [1_usize, 4, 100] {
        QUERY_COUNT.store(0, Ordering::SeqCst);
        EFFECT_QUERY_COUNT.store(0, Ordering::SeqCst);
        let (status, _, page) = get_from(state.clone(), &format!("/v1/augments?limit={limit}")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert!(page["total"].as_u64().unwrap() >= 4);
        assert_eq!(page["augments"].as_array().unwrap().len(), limit.min(page["total"].as_u64().unwrap() as usize));
        assert_eq!(EFFECT_QUERY_COUNT.load(Ordering::SeqCst), 1, "limit {limit}");
        counts.push(QUERY_COUNT.load(Ordering::SeqCst));
    }
    assert_eq!(counts, [counts[0]; 3]);
}

#[tokio::test]
async fn version_reports_dataset_and_schema() {
    let (status, headers, json) = get("/v1/version").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["dataset"]["upstream_sha"], "fixture");
    assert_eq!(json["schema_version"], ddo_model::SCHEMA_VERSION);
    for count_name in [
        "effects",
        "effect_bonuses",
        "item_effects",
        "augment_effects",
        "set_bonus_tier_effects",
        "feat_effects",
        "socket_option_effects",
    ] {
        assert!(json["counts"][count_name].is_number(), "missing {count_name}");
    }
    assert!(json["counts"].get("bonuses").is_none());
    assert!(json.get("api_commit").is_some(), "version must report the API build commit, null when unknown");
    assert_eq!(json["counts"]["items"], 62, "60 XML items and the wiki fixture's axe and second crafted ring");
    assert_eq!(
        json["counts"]["legacy_items"], 3,
        "a legacy and a historic version, and an axe that drops only in a retired Temple of Elemental Evil part"
    );
    assert_eq!(json["counts"]["quest_augment_loot"], 7);
    assert_eq!(
        (
            &json["counts"]["crafting_systems"],
            &json["counts"]["crafting_recipes"],
            &json["counts"]["crafting_ingredients"]
        ),
        (&serde_json::json!(13), &serde_json::json!(25), &serde_json::json!(17))
    );
    assert_eq!(headers.get("x-dataset-version").unwrap(), "fixture");
    assert!(headers.get(header::ETAG).is_some());
}

#[tokio::test]
async fn items_list_filters_and_pages() {
    let (status, _, json) = get("/v1/items?q=sireth").await;
    assert_eq!(status, StatusCode::OK);
    let sireth_matches = json["items"].as_array().unwrap();
    assert_eq!(sireth_matches.len(), 1);
    assert_eq!(sireth_matches[0]["name"], "Sireth, Spear of the Sky");
    assert_eq!(sireth_matches[0]["slot"], "Main Hand");
    assert_eq!(sireth_matches[0]["category"], "Weapon");
    assert_eq!(sireth_matches[0]["minimum_level"], 23);
    assert_eq!(sireth_matches[0]["is_raid"], true, "Caught in the Web is a raid");
    assert_eq!(json["total"], 1);

    let (_, _, first_page) = get("/v1/items?limit=5&offset=0").await;
    assert_eq!(first_page["items"].as_array().unwrap().len(), 5);
    assert_eq!(first_page["total"], 59, "the three legacy items are left out by default");
    let (_, _, armor) = get("/v1/items?category=Armor").await;
    assert!(armor["items"].as_array().unwrap().iter().all(|i| i["category"] == "Armor"));
    let (_, _, level_range) = get("/v1/items?min_level=20&max_level=25").await;
    assert!(level_range["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| (20..=25).contains(&i["minimum_level"].as_i64().unwrap())));
    assert_eq!(sireth_matches[0]["is_rare"], false);
    let (_, _, rare) = get("/v1/items?rare=true").await;
    let rare = rare["items"].as_array().unwrap();
    let rare_names: Vec<&str> = rare.iter().map(|item| item["name"].as_str().unwrap()).collect();
    assert_eq!(
        rare_names,
        ["Buckler of the Golden Age", "Light Crossbow of the Golden Age"],
        "a rare Book Burning drop by his text and the wiki, and a rare drop of any Magic of Myth Drannor end chest"
    );
    assert!(rare.iter().all(|item| item["is_rare"] == true));
    let (_, _, unfiltered) = get("/v1/items?rare=false").await;
    assert_eq!(unfiltered["total"], 59);
    let (status, _, _) = get("/v1/items?category=Hat").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "unknown category is a client error");
}

#[tokio::test]
async fn item_full_pages_match_detail_under_filters_sort_and_paging() {
    for query in [
        "limit=5&sort=-minimum_level&offset=2",
        "category=Weapon&min_level=20&sort=name&limit=5",
        "bonus=Strength&sort=-name&limit=2&offset=1",
        "include_legacy=true&sort=id&limit=5&offset=0",
    ] {
        let (_, _, summary) = get(&format!("/v1/items?{query}")).await;
        let (status, _, full) = get(&format!("/v1/items?{query}&view=full")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {full}");
        for key in ["total", "limit", "offset"] {
            assert_eq!(full[key], summary[key], "{query}: {key}");
        }
        let summary_items = summary["items"].as_array().unwrap();
        let full_items = full["items"].as_array().unwrap();
        assert_eq!(full_items.len(), summary_items.len(), "{query}");
        for (summary_item, full_item) in summary_items.iter().zip(full_items) {
            assert_eq!(full_item["id"], summary_item["id"], "{query}");
            let (status, _, mut detail) = get(&format!("/v1/items/{}", full_item["id"])).await;
            assert_eq!(status, StatusCode::OK);
            detail["matched"] = summary_item["matched"].clone();
            assert_eq!(*full_item, detail, "{query}: {}", full_item["id"]);
        }
    }
    for offset in [0, 50] {
        let (status, _, page) = get(&format!("/v1/items?view=full&limit=50&offset={offset}")).await;
        assert_eq!(status, StatusCode::OK);
        for item in page["items"].as_array().unwrap() {
            let (_, _, mut detail) = get(&format!("/v1/items/{}", item["id"])).await;
            detail["matched"] = Value::Null;
            assert_eq!(*item, detail, "fixture item {}", item["id"]);
        }
    }
}

#[tokio::test]
async fn item_view_defaults_to_summary_and_caps_full_pages() {
    let (_, summary_headers, summary) = get("/v1/items?limit=100").await;
    let (_, explicit_headers, explicit_summary) = get("/v1/items?limit=100&view=summary").await;
    assert_eq!(summary, explicit_summary);
    assert!(summary["items"][0].get("effects").is_none());
    assert_ne!(summary_headers[header::ETAG], explicit_headers[header::ETAG]);
    for blank in ["", "%20%09%20"] {
        let (status, _, page) = get(&format!("/v1/items?limit=100&view={blank}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page, summary);
    }

    let (status, full_headers, full) = get("/v1/items?limit=100&view=full").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(full["limit"], 50);
    assert_eq!(full["items"].as_array().unwrap().len(), 50);
    assert_ne!(summary_headers[header::ETAG], full_headers[header::ETAG]);
    assert_eq!(summary_headers[header::CACHE_CONTROL], full_headers[header::CACHE_CONTROL]);
    for (requested_limit, expected_limit) in [("0", 1), ("1", 1), ("10000", 50)] {
        let (status, _, page) = get(&format!("/v1/items?view=full&limit={requested_limit}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["limit"], expected_limit);
        assert_eq!(page["items"].as_array().unwrap().len(), expected_limit as usize);
    }
    let (_, _, empty) = get("/v1/items?view=full&offset=10000").await;
    assert_eq!(empty["items"], serde_json::json!([]));
    assert_eq!(empty["limit"], 50);

    for value in ["expanded", "FULL"] {
        let (status, _, invalid) = get(&format!("/v1/items?view={value}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(invalid["error"], format!("unknown view {value:?}; accepted values: full, summary"));
    }
    let (status, _, duplicate) = get("/v1/items?view=full&view=summary").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{duplicate}");
}

#[tokio::test]
async fn item_detail_weapon_abilities_are_the_split_of_the_stored_modifier_text() {
    let db_path = item_filter_fixture_path();
    let db = rusqlite::Connection::open(db_path).unwrap();
    let state = AppState::open(db_path).unwrap();
    let mut statement = db.prepare("SELECT i.slug, w.attack_modifier, w.damage_modifier FROM item_weapon_stats w JOIN items i ON i.id = w.item_id").unwrap();
    let weapons = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?))
        })
        .unwrap();
    for stored in weapons {
        let (slug, attack, damage) = stored.unwrap();
        let (status, _, item) = get_from(state.clone(), &format!("/v1/items/{slug}")).await;
        assert_eq!(status, StatusCode::OK);
        let weapon = item["weapon"].as_object().unwrap();
        for (role, stored_text) in [("attack", attack), ("damage", damage)] {
            assert!(!weapon.contains_key(&format!("{role}_modifier")), "{slug}: served {role}_modifier");
            let abilities = weapon[&format!("{role}_abilities")].as_array().unwrap();
            assert_eq!(abilities.is_empty(), stored_text.is_none(), "{slug} {role}");
            assert_eq!(
                abilities.iter().map(|ability| ability.as_str().unwrap()).collect::<Vec<_>>().join(", "),
                stored_text.unwrap_or_default(),
                "{slug} {role}"
            );
        }
        if slug == "thunder-forged-orb" {
            assert_eq!(weapon["attack_abilities"], serde_json::json!(["Intelligence", "Charisma"]));
        }
    }
}

#[tokio::test]
async fn crafting_sources_serve_making_recipes_and_ordered_outputs() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let (_, _, item) = get("/v1/items/test-cannith-crafted-ring").await;
    let source = item["sources"].as_array().unwrap().iter().find(|source| source["kind"] == "crafting_system").unwrap();
    let recipes = source["recipes"].as_array().expect("crafting source recipes");
    assert_eq!(recipes.len(), 1);
    let recipe = &recipes[0];
    assert_eq!(recipe["option"], "Make test rings");
    assert_eq!(recipe["system"]["name"], "Test Upgrade Altar");
    assert_eq!(recipe["tier"], "heroic");
    assert_eq!(recipe["recipe_group"], "Make rings");
    assert!(source["no_recipe_reason"].is_null());
    let costs = recipe["cost"].as_array().unwrap();
    assert_eq!(costs.len(), 2);
    assert_eq!((costs[0]["name"].as_str(), costs[0]["quantity"].as_i64()), (Some("Thread of Fate"), Some(1)));
    assert_eq!((costs[1]["name"].as_str(), costs[1]["quantity"].as_i64()), (Some("Test Upgrade Token"), Some(2)));
    for cost in costs {
        assert_eq!(keys_of(cost), ["id", "kind", "name", "quantity", "slug", "tier"]);
    }
    response_matches_schema(
        &item,
        &spec["paths"]["/v1/items/{slug}"]["get"]["responses"]["200"]["content"]["application/json"]["schema"],
        spec["components"]["schemas"].as_object().unwrap(),
        "/v1/items/{slug}",
    )
    .unwrap();
    let (_, _, system) = get("/v1/crafting-systems/test-upgrade-altar").await;
    let output =
        system["recipes"].as_array().unwrap().iter().find(|recipe| recipe["option"] == "Make test rings").unwrap();
    let outputs = output["items"].as_array().unwrap();
    assert_eq!(outputs.len(), 2);
    for (reference, slug, name) in [
        (&outputs[0], "test-cannith-crafted-ring", "Test Cannith Crafted Ring"),
        (&outputs[1], "second-test-crafted-ring", "Second Test Crafted Ring"),
    ] {
        let (_, _, detail) = get(&format!("/v1/items/{slug}")).await;
        assert_eq!(reference, &serde_json::json!({"id":detail["id"],"slug":slug,"name":name}));
    }
    assert_eq!(output["cost"], recipe["cost"]);
    response_matches_schema(
        &system,
        &spec["paths"]["/v1/crafting-systems/{slug}"]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"],
        spec["components"]["schemas"].as_object().unwrap(),
        "/v1/crafting-systems/{slug}",
    )
    .unwrap();
}

#[tokio::test]
async fn crafting_sources_with_recipes_never_serve_a_no_recipe_reason() {
    let state = fixture_state_with_data_edits("linked-recipe-reason", |root| {
        let path = input_file(root, "packs/shared/crafting/test-upgrade-altar/gear/test-cannith-crafted-ring.toml");
        let contents = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            path,
            contents.replace(
                "kind = \"crafting_system\"",
                "kind = \"crafting_system\"\nno_recipe_reason = \"Receives upgrades here.\"",
            ),
        )
        .unwrap();
    });
    let (_, _, item) = get_from(state, "/v1/items/test-cannith-crafted-ring").await;
    let source = item["sources"].as_array().unwrap().iter().find(|source| source["kind"] == "crafting_system").unwrap();
    assert!(!source["recipes"].as_array().unwrap().is_empty());
    assert!(source["no_recipe_reason"].is_null(), "a making recipe excludes a reason: {source}");
}

#[tokio::test]
async fn crafting_source_reasons_belong_to_unlinked_items_and_other_sources_stay_empty() {
    let (_, _, item) = get("/v1/items/thunder-forged-orb").await;
    let source = item["sources"].as_array().unwrap().iter().find(|source| source["kind"] == "crafting_system").unwrap();
    assert_eq!(source["recipes"], serde_json::json!([]));
    assert_eq!(source["no_recipe_reason"], "This orb receives upgrades at the forge.");
    let state = fixture_state_with_data_edits("missing-item-recipe-reason", |root| {
        let path = input_file(root, "packs/shared/crafting/thunder-forged/gear/thunder-forged-orb.toml");
        let contents = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, contents.replace("no_recipe_reason = \"This orb receives upgrades at the forge.\"\n", ""))
            .unwrap();
    });
    let (_, _, fallback) = get_from(state, "/v1/items/thunder-forged-orb").await;
    let fallback =
        fallback["sources"].as_array().unwrap().iter().find(|source| source["kind"] == "crafting_system").unwrap();
    assert!(fallback["no_recipe_reason"].is_null());
    let (_, _, other) = get("/v1/items/sireth-spear-of-the-sky").await;
    assert!(!other["sources"].as_array().unwrap().is_empty());
    for source in other["sources"].as_array().unwrap() {
        assert_eq!(source["recipes"], serde_json::json!([]));
        assert!(source.get("no_recipe_reason").unwrap().is_null());
    }
}

#[tokio::test]
async fn augment_crafting_sources_share_the_existing_recipe_contract() {
    let state = fixture_state_with_data_edits("augment-making-recipes", |root| {
        let path = input_file(root, "packs/shared/crafting/thunder-forged/augments/dwarvencraft-focus.toml");
        let contents = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{contents}\n[[source]]\nkind='crafting_system'\nname='Thunder-Forged'\n"))
            .unwrap();
    });
    let (_, _, augment) = get_from(state, "/v1/augments/dwarvencraft-focus").await;
    let source =
        augment["sources"].as_array().unwrap().iter().find(|source| source["kind"] == "crafting_system").unwrap();
    assert!(!augment["crafting"].as_array().unwrap().is_empty());
    assert_eq!(source["recipes"], augment["crafting"]);
    assert!(source["no_recipe_reason"].is_null());
    let (_, _, spec) = get("/v1/openapi.json").await;
    response_matches_schema(
        &augment,
        &spec["paths"]["/v1/augments/{slug}"]["get"]["responses"]["200"]["content"]["application/json"]["schema"],
        spec["components"]["schemas"].as_object().unwrap(),
        "/v1/augments/{slug}",
    )
    .unwrap();
}

#[tokio::test]
async fn crafting_source_recipes_use_one_query_for_a_detail_or_full_page() {
    static RECIPE_QUERIES: AtomicUsize = AtomicUsize::new(0);
    static ALL_QUERIES: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state_with_data_edits("source-recipe-query-count", |root| {
        let path = input_file(root, "packs/shared/crafting/test-upgrade-altar/crafting.toml");
        let mut contents = std::fs::read_to_string(&path).unwrap();
        for index in 0..3 {
            contents.push_str(&format!("\n[[recipe]]\noption='Alternative ring {index}'\ntier='heroic'\n[[recipe.item]]\nname='Test Cannith Crafted Ring'\n"));
        }
        std::fs::write(path, contents).unwrap();
    });
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(statement, _) = event {
                        ALL_QUERIES.fetch_add(1, Ordering::SeqCst);
                        if statement.sql().contains("FROM crafting_recipe_items WHERE item_id IN") {
                            RECIPE_QUERIES.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let mut full_counts = Vec::new();
    for route in [
        "/v1/items/test-cannith-crafted-ring",
        "/v1/items?view=full&limit=5",
        "/v1/items?view=full&limit=50",
        "/v1/items?limit=50",
    ] {
        RECIPE_QUERIES.store(0, Ordering::SeqCst);
        ALL_QUERIES.store(0, Ordering::SeqCst);
        let (status, _, body) = get_from(state.clone(), route).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(RECIPE_QUERIES.load(Ordering::SeqCst), usize::from(route != "/v1/items?limit=50"), "{route}");
        if route.contains("view=full") {
            full_counts.push(ALL_QUERIES.load(Ordering::SeqCst));
        } else if route.contains("test-cannith") {
            assert_eq!(body["sources"][0]["recipes"].as_array().unwrap().len(), 4);
            assert_eq!(body["sources"][0]["recipes"][1]["cost"], serde_json::json!([]));
        }
    }
    assert_eq!(full_counts[0], full_counts[1]);
    let (_, _, page) = get_from(state.clone(), "/v1/items?view=full&q=Test%20Cannith%20Crafted%20Ring").await;
    let (_, _, mut detail) = get_from(state, "/v1/items/test-cannith-crafted-ring").await;
    detail["matched"] = page["items"][0]["matched"].clone();
    assert_eq!(page["items"][0], detail);
}

#[tokio::test]
async fn crystal_cove_socket_recipes_share_item_outputs() {
    let state = AppState::open(authored_db_path()).unwrap();
    for tier in [2, 3] {
        let (_, _, socket) =
            get_from(state.clone(), &format!("/v1/augment-slot-types/upgrade-tier-{tier}-crystal-cove")).await;
        let recipes = socket["recipes"].as_array().unwrap();
        assert!(!recipes.is_empty());
        for recipe in recipes {
            assert!(recipe["items"].is_array(), "{recipe}");
        }
        let name = format!("Glass Cannon (legacy) (tier {tier})");
        let slug = format!("glass-cannon-legacy-tier-{tier}");
        let recipe = recipes.iter().find(|recipe| recipe["option"] == name).unwrap();
        let (_, _, item) = get_from(state.clone(), &format!("/v1/items/{slug}")).await;
        assert_eq!(recipe["items"], serde_json::json!([{"id":item["id"],"slug":slug,"name":name}]));
        let source =
            item["sources"].as_array().unwrap().iter().find(|source| source["kind"] == "crafting_system").unwrap();
        let making_recipe =
            source["recipes"].as_array().unwrap().iter().find(|recipe| recipe["option"] == name).unwrap();
        assert_eq!(making_recipe["tier"], "epic");
        assert_eq!(making_recipe["cost"], recipe["cost"]);
    }
}

#[tokio::test]
async fn full_item_rows_match_their_detail_and_match_schema() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let page_schema = &spec["paths"]["/v1/items"]["get"]["responses"]["200"]["content"]["application/json"]["schema"];
    let detail_schema = &serde_json::json!({"$ref":"#/components/schemas/ItemsFullPageEntry"});
    let (_, _, page) = get("/v1/items?view=full&limit=50").await;
    response_matches_schema(&page, page_schema, schemas, "/v1/items?view=full").unwrap();
    for item in page["items"].as_array().unwrap() {
        response_matches_schema(item, detail_schema, schemas, "/v1/items?view=full")
            .unwrap_or_else(|error| panic!("item {}: {error}", item["id"]));
    }
    let (_, _, empty_page) = get("/v1/items?view=full&offset=10000").await;
    response_matches_schema(&empty_page, page_schema, schemas, "/v1/items?view=full&offset=10000").unwrap();
}

#[tokio::test]
async fn item_full_page_query_count_does_not_grow_with_rows() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state();
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(_, _) = event {
                        QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let mut counts = Vec::new();
    for limit in [5, 50] {
        QUERY_COUNT.store(0, Ordering::SeqCst);
        let (status, _, page) = get_from(state.clone(), &format!("/v1/items?view=full&limit={limit}")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["items"].as_array().unwrap().len(), limit);
        counts.push(QUERY_COUNT.load(Ordering::SeqCst));
    }
    assert_eq!(counts, [42, 42], "41 listing and detail queries plus one view vocabulary check at each page size");
}

#[tokio::test]
async fn item_match_query_count_is_fixed_for_summary_and_full_pages() {
    static QUERIES: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state();
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(_, _) = event {
                        QUERIES.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    for view in ["summary", "full"] {
        for filter in ["", "bonus=Strength&include_crafting=true&include_color_augments=true&"] {
            for sort in ["", "&sort=-minimum_level"] {
                let mut searched = std::collections::BTreeSet::new();
                for typed in ["", "q=e&", "q=a+b+c+d+e+f+g+h+i+j+k+l+m+n+o+p+q+r+s+t&", "q=zzzzzzzzzzzzzzzzzzzzzzzz&"] {
                    let mut counts = Vec::new();
                    for limit in [1, 4, 50] {
                        let path = format!("/v1/items?{filter}{typed}view={view}&limit={limit}{sort}");
                        QUERIES.store(0, Ordering::SeqCst);
                        let (status, _, page) = get_from(state.clone(), &path).await;
                        assert_eq!(status, StatusCode::OK, "{path}: {page}");
                        let expected = page["total"].as_u64().unwrap().min(limit);
                        assert_eq!(page["items"].as_array().unwrap().len() as u64, expected);
                        if typed.is_empty() && limit <= 4 {
                            assert_eq!(expected, limit);
                        }
                        counts.push(QUERIES.load(Ordering::SeqCst));
                    }
                    assert!(
                        counts.iter().all(|count| *count == counts[0]),
                        "{view} {filter} {typed} {sort}: {counts:?}"
                    );
                    if !typed.is_empty() {
                        searched.extend(counts);
                    }
                }
                assert_eq!(searched.len(), 1, "{view} {filter} {sort}: {searched:?}");
            }
        }
    }
}

#[tokio::test]
async fn items_list_leaves_out_legacy_items_unless_asked_to_include_them() {
    let legacy_names = ["+3 Combustion Scorched Battle Axe", "Allegiance (historic)", "Ratkiller (legacy) (level 4)"];
    for path in ["/v1/items?limit=10000", "/v1/items?limit=10000&include_legacy=false"] {
        let (status, _, current) = get(path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(current["total"], 59, "{path}");
        let rows = current["items"].as_array().unwrap();
        assert!(rows.iter().all(|row| row["is_legacy"] == false), "{path}");
        assert!(legacy_names.iter().all(|name| rows.iter().all(|row| row["name"] != *name)), "{path}");
    }
    let (_, _, with_legacy) = get("/v1/items?limit=10000&include_legacy=true").await;
    assert_eq!(with_legacy["total"], 62);
    let legacy_rows: Vec<&Value> =
        with_legacy["items"].as_array().unwrap().iter().filter(|row| row["is_legacy"] == true).collect();
    assert_eq!(legacy_rows.iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>(), legacy_names);

    let legacy_item_id = legacy_rows[0]["id"].as_i64().unwrap();
    let (status, _, detail) = get(&format!("/v1/items/{legacy_item_id}")).await;
    assert_eq!(status, StatusCode::OK, "a legacy item's detail is still served");
    assert_eq!(detail["is_legacy"], true);
    let (_, _, current_detail) = get(&format!("/v1/items/{}", sireth_id().await)).await;
    assert_eq!(current_detail["is_legacy"], false);
    let (status, _, current_steel) = get("/v1/items?material=Steel&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{current_steel}");
    assert_eq!(current_steel["total"], 21);
    let (status, _, all_steel) = get("/v1/items?material=Steel&include_legacy=true&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{all_steel}");
    assert_eq!(all_steel["total"], 24);
    assert!(item_ids_in_page(&current_steel).is_subset(&item_ids_in_page(&all_steel)));
    assert_eq!(
        item_ids_in_page(&all_steel)
            .difference(&item_ids_in_page(&current_steel))
            .copied()
            .collect::<std::collections::BTreeSet<_>>(),
        legacy_rows.iter().map(|row| row["id"].as_i64().unwrap()).collect()
    );
}

async fn sireth_id() -> i64 {
    let (_, _, json) = get("/v1/items?q=Sireth").await;
    json["items"][0]["id"].as_i64().unwrap()
}

fn item_names(list_response: &Value) -> Vec<&str> {
    list_response["items"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn items_filter_by_any_of_several_stat_effects_given_as_repeated_keys() {
    let (status, _, repeated) = get("/v1/items?bonus=Strength&bonus=Charisma").await;
    assert_eq!(status, StatusCode::OK, "repeated effect keys are rejected: {repeated}");
    assert_eq!(
        item_names(&repeated),
        [
            "Battle Axe of the Oozing Hunger",
            "Fabricator's Gauntlets",
            "Legendary Ring of Unbridled Might",
            "Ring of the Kraken"
        ]
    );
    assert_eq!(repeated["total"], 4);

    let (status, _, unknown) = get("/v1/items?bonus=Strength&bonus=Strenght").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "an unknown bonus is a client error, not an empty page");
    assert_eq!(unknown["error"], r#"unknown bonus "Strenght""#);
    let (status, _, retired) = get("/v1/items?stat=Strength").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "`stat` gave way to `effect`: {retired}");
}

#[tokio::test]
async fn items_filter_by_an_effect_whose_name_contains_a_comma() {
    let (status, _, poisoned) = get("/v1/items?bonus=Constitution%20Poison%2C%20Lesser").await;
    assert_eq!(status, StatusCode::OK, "a comma inside one effect name must not split it: {poisoned}");
    assert_eq!(item_names(&poisoned), ["Ivy Wraps (Level 15)"]);

    let (_, _, poison_or_vorpal) = get("/v1/items?bonus=Constitution%20Poison%2C%20Lesser&bonus=Vorpal").await;
    assert_eq!(item_names(&poison_or_vorpal), ["Ivy Wraps (Level 15)", "Light Crossbow of the Golden Age"]);

    let (status, _, comma_list) = get("/v1/items?bonus=Strength,Charisma").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a comma no longer separates names: {comma_list}");
    assert_eq!(comma_list["error"], r#"unknown bonus "Strength,Charisma""#);
}

#[tokio::test]
async fn items_filter_by_effect_effects_alone_or_beside_stats() {
    let (status, _, vorpal) = get("/v1/items?bonus=Vorpal").await;
    assert_eq!(status, StatusCode::OK, "{vorpal}");
    assert_eq!(item_names(&vorpal), ["Light Crossbow of the Golden Age"]);

    let (_, _, effect_or_stat) = get("/v1/items?bonus=Freedom%20of%20Movement&bonus=Charisma").await;
    assert_eq!(
        item_names(&effect_or_stat),
        ["Epic Kundarak Delving Boots", "Kundarak Delving Boots", "Ring of the Kraken", "Sireth, Spear of the Sky"],
        "three items carry the Freedom of Movement effect and the ring a Charisma bonus"
    );

    let (_, _, effect_and_search_text) = get("/v1/items?bonus=Freedom%20of%20Movement&q=sireth").await;
    assert_eq!(
        item_names(&effect_and_search_text),
        ["Sireth, Spear of the Sky"],
        "other filters still narrow the match"
    );

    let (status, _, mut slug) = get("/v1/items?bonus=vorpal").await;
    assert_eq!(status, StatusCode::OK);
    rename_requested_bonus(fixture_state(), &mut slug, "vorpal", "Vorpal").await;
    assert_eq!(slug, vorpal, "the resolver accepts canonical slugs as well as names");
    let (status, _, mixed_case) = get("/v1/items?bonus=vOrPaL").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "exact names and slugs remain case-sensitive: {mixed_case}");
}

#[tokio::test]
async fn items_match_a_stat_effect_on_their_sets_tiers_only_when_set_bonuses_are_included() {
    let (_, _, own_bonuses_only) = get("/v1/items?bonus=Sneak%20Attack%20Dice").await;
    assert_eq!(own_bonuses_only["total"], 0, "no fixture item has its own Sneak Attack Dice bonus");
    let (status, _, with_set_bonuses) = get("/v1/items?bonus=Sneak%20Attack%20Dice&include_set_bonuses=true").await;
    assert_eq!(status, StatusCode::OK, "{with_set_bonuses}");
    assert_eq!(item_names(&with_set_bonuses), ["Kundarak Delving Boots"], "its set's three-piece tier gives the dice");

    let (_, _, own_or_set) =
        get("/v1/items?bonus=Hide&bonus=Physical%20Resistance%20Rating&include_set_bonuses=true").await;
    assert_eq!(
        item_names(&own_or_set),
        [
            "Gravekeeper's Docent",
            "Grudgebearer's Plate",
            "Kundarak Delving Boots",
            "Legendary Cloak of Winter",
            "Sightless"
        ],
        "Hide bonuses and Sightless's Sheltering match beside the cloak's Eminence of Winter PRR tier"
    );
    let (_, _, explicitly_excluded) = get("/v1/items?bonus=Sneak%20Attack%20Dice&include_set_bonuses=false").await;
    assert_eq!(explicitly_excluded["total"], 0);
}

async fn item_names_from(state: AppState, path: &str) -> Vec<String> {
    let (status, _, page) = get_from(state, path).await;
    assert_eq!(status, StatusCode::OK, "{path}: {page}");
    item_names(&page).into_iter().map(str::to_string).collect()
}

async fn item_names_for(path: &str) -> Vec<String> {
    item_names_from(fixture_state(), path).await
}

#[tokio::test]
async fn items_match_effects_from_enabled_slot_choices() {
    for (bonus, item, route) in [
        ("Healing%20Amplification", "Gravekeeper's Docent", "a Melancholic Converter in its Lamordia socket"),
        ("Accuracy", "Prismatic Cloak, Grey (Level 27)", "an option rolled on drop"),
    ] {
        let own_only = item_names_for(&format!("/v1/items?bonus={bonus}&limit=1000")).await;
        assert!(!own_only.iter().any(|name| name == item), "{item} has no {bonus} of its own: {own_only:?}");
        let explicitly_excluded = item_names_for(&format!(
            "/v1/items?bonus={bonus}&include_crafting=false&include_random_effects=false&limit=1000"
        ))
        .await;
        assert_eq!(explicitly_excluded, own_only);
        let with_crafting = item_names_for(&format!(
            "/v1/items?bonus={bonus}&include_crafting=true&include_random_effects=true&limit=1000"
        ))
        .await;
        assert!(
            with_crafting.iter().any(|name| name == item),
            "{item} reaches {bonus} through {route}: {with_crafting:?}"
        );
        assert!(own_only.iter().all(|name| with_crafting.contains(name)), "crafting only adds matches");
    }
}

#[tokio::test]
async fn crafting_slots_do_not_take_options_from_another_items_recipe() {
    let path = "/v1/items?slug=bazmorath-the-curator-of-decay&bonus=Constitution&include_crafting=true";
    let (status, _, page) = get_from(fixture_state(), path).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 0, "Baz'Morath's own set grants Purple; a recipe yielding another item's Constitution option must not match it: {page}");
}

#[tokio::test]
async fn a_crafted_socket_reaches_an_augment_that_fits_it_and_one_a_recipe_yields_for_it() {
    let docent = "Gravekeeper's Docent".to_string();
    let path = "/v1/items?bonus=Healing%20Amplification&include_crafting=true&limit=1000";
    let fitting_only = fixture_state_with_sql(
        "DELETE FROM crafting_recipe_augments WHERE augment_id IN (SELECT id FROM augments WHERE name LIKE 'Melancholic Converter%');",
        "crafting-reach-fitting-only",
    );
    assert!(item_names_from(fitting_only, path).await.contains(&docent), "the converter fits the Lamordia socket");
    let recipe_only = fixture_state_with_sql(
        "DELETE FROM augment_slots WHERE augment_id IN (SELECT id FROM augments WHERE name LIKE 'Melancholic Converter%');",
        "crafting-reach-recipe-only",
    );
    assert!(
        item_names_from(recipe_only, path).await.contains(&docent),
        "a recipe yields the converter for that socket's step"
    );
}

#[tokio::test]
async fn color_socket_augments_match_only_when_color_augments_are_included() {
    let visor = "Visor of Fraz-Urb'luu".to_string();
    let with_crafting = item_names_for("/v1/items?bonus=Acid%20Absorption&include_crafting=true&limit=1000").await;
    assert!(!with_crafting.contains(&visor), "a color socket is no crafting option: {with_crafting:?}");
    let with_color = item_names_for("/v1/items?bonus=Acid%20Absorption&include_color_augments=true&limit=1000").await;
    assert!(with_color.contains(&visor), "an augment for its color socket gives Acid Absorption: {with_color:?}");
    assert!(with_color.contains(&"Gravekeeper's Docent".to_string()));
}

#[tokio::test]
async fn items_match_a_set_an_augment_they_can_take_grants() {
    assert!(item_names_for("/v1/items?set=Perfect%20Silence").await.is_empty(), "the set has no member items");
    assert!(item_names_for("/v1/items?set=Perfect%20Silence&include_crafting=true").await.is_empty());
    let with_color = item_names_for("/v1/items?set=Perfect%20Silence&include_color_augments=true&limit=1000").await;
    assert!(
        with_color.contains(&"Gravekeeper's Docent".to_string()),
        "its blue socket takes the Perfect Silence augment: {with_color:?}"
    );

    let crafted_grant = fixture_state_with_sql(
        "INSERT INTO set_bonus_augments (set_id, augment_id)
         SELECT (SELECT id FROM set_bonuses WHERE name = 'Perfect Silence'), id FROM augments WHERE name = 'Blinding Fear';",
        "crafting-reach-set-grant",
    );
    let with_crafting =
        item_names_from(crafted_grant.clone(), "/v1/items?set=Perfect%20Silence&include_crafting=true&limit=1000")
            .await;
    assert!(
        with_crafting.contains(&"Thunder-Forged Orb".to_string()),
        "a recipe yields Blinding Fear for the orb: {with_crafting:?}"
    );
    let all_of_them = item_names_from(
        crafted_grant,
        "/v1/items?set=Perfect%20Silence&set=Eminence%20of%20Winter&set_match=all&include_crafting=true&include_color_augments=true&limit=1000",
    )
    .await;
    assert!(!all_of_them.contains(&"Thunder-Forged Orb".to_string()), "the orb reaches no Eminence of Winter augment");
}

#[tokio::test]
async fn each_socket_choice_path_matches_without_the_other_paths() {
    let cases = [
        ("fitting", "Gravekeeper's Docent", "Healing Amplification"),
        ("recipe-augment", "Gravekeeper's Docent", "Healing Amplification"),
        ("own-option", "Fabricator's Gauntlets", ""),
    ];
    for (path, item, bonus) in cases {
        let sql = match path {
            "fitting" => {
                "DELETE FROM crafting_recipe_augments; DELETE FROM crafting_recipe_upgrade_options; DELETE FROM crafting_recipe_upgrades; DELETE FROM item_option_no_recipe_reasons; DELETE FROM item_augment_slots WHERE option_set_id IS NOT NULL;"
            }
            "recipe-augment" => {
                "DELETE FROM augment_slots; DELETE FROM crafting_recipe_upgrade_options; DELETE FROM crafting_recipe_upgrades; DELETE FROM item_option_no_recipe_reasons; DELETE FROM item_augment_slots WHERE option_set_id IS NOT NULL;"
            }
            "own-option" => {
                "DELETE FROM augment_slots; DELETE FROM crafting_recipe_augments; DELETE FROM crafting_recipe_upgrade_options; DELETE FROM crafting_recipe_upgrades; DELETE FROM item_option_no_recipe_reasons;"
            }
            _ => unreachable!(),
        };
        let state = fixture_state_with_sql(sql, &format!("isolated-choice-{path}"));
        let parameter = if bonus.is_empty() { ("set", "Fabricator's Ingenuity") } else { ("bonus", bonus) };
        let query = serde_urlencoded::to_string([parameter]).unwrap();
        let parameters = format!("{query}&include_crafting=true");
        let (status, _, page) = get_from(state.clone(), &format!("/v1/items?{parameters}&limit=1000")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let found = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == item)
            .unwrap_or_else(|| panic!("{path} alone must reach {item}: {page}"));
        let sockets = item_slots(&found["matched"]);
        assert!(!sockets.is_empty(), "{path} must supply socket evidence for {item}");
        for socket in sockets {
            assert!(socket["count"].as_u64().unwrap() > 0);
            assert!(socket["first"]["name"].is_string());
        }
    }
}

#[tokio::test]
async fn item_matches_name_the_socket_evidence_and_are_null_without_match_filters() {
    let (_, _, page) = get_from(
        AppState::open(authored_db_path()).unwrap(),
        "/v1/items?bonus=Constitution&include_crafting=true&limit=10000",
    )
    .await;
    let goggles =
        page["items"].as_array().unwrap().iter().find(|row| row["slug"] == "legendary-collective-sight").unwrap();
    assert!(goggles["matched"].is_object(), "the socket-only match must carry evidence: {goggles}");
    assert_eq!(goggles["matched"]["effects"], serde_json::json!([]));
    assert!(!goggles["matched"]["crafting_slots"].as_array().unwrap().is_empty());
    for view in ["summary", "full"] {
        let (_, _, page) = get(&format!("/v1/items?view={view}&limit=1000")).await;
        for row in page["items"].as_array().unwrap() {
            assert_eq!(row.get("matched"), Some(&Value::Null), "{view}: {}", row["slug"]);
        }
    }
}

#[tokio::test]
async fn item_match_fallback_agrees_with_the_page_and_accepts_repeated_ids_or_slugs() {
    let (_, _, page) =
        get("/v1/items?bonus=Strength&include_crafting=true&include_color_augments=true&limit=1000").await;
    for row in page["items"].as_array().unwrap() {
        for identity in [row["slug"].as_str().unwrap().to_string(), row["id"].to_string()] {
            let (status, _, fallback) = get(&format!(
                "/v1/items?slug={identity}&bonus=Strength&include_crafting=true&include_color_augments=true&limit=1"
            ))
            .await;
            assert_eq!(status, StatusCode::OK, "{fallback}");
            assert_eq!(fallback["total"], 1);
            assert_eq!(fallback["items"][0], *row);
        }
    }
    let rows = page["items"].as_array().unwrap();
    let (status, _, selected) =
        get(&format!("/v1/items?slug={}&slug={}&limit=1000", rows[0]["slug"].as_str().unwrap(), rows[1]["id"])).await;
    assert_eq!(status, StatusCode::OK, "{selected}");
    assert_eq!(selected["total"], 2);
}

fn item_slots(item: &Value) -> Vec<&Value> {
    let mut rows = ["augment_sockets", "crafting_slots", "random_effects"]
        .into_iter()
        .flat_map(|key| item[key].as_array().into_iter().flatten())
        .collect::<Vec<_>>();
    rows.sort_by_key(|slot| slot["sort_order"].as_i64());
    rows
}

fn has_item_match(value: &Value) -> bool {
    ["effects", "sets", "set_tiers", "augment_sockets", "crafting_slots", "random_effects"]
        .iter()
        .any(|field| value[*field].as_array().is_some_and(|rows| !rows.is_empty()))
}

#[tokio::test]
async fn matched_slot_choices_use_served_set_names() {
    let router = app(fixture_state());
    let mut matched_kinds = std::collections::BTreeSet::new();
    let mut saw_no_set = false;
    for filter in ["set=Fabricator%27s%20Ingenuity", "set=Perfect%20Silence", "bonus=Constitution"] {
        let parameters = format!("{filter}&include_crafting=true&include_color_augments=true");
        let (status, _, page) = get_from_router(&router, &format!("/v1/items?{parameters}&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        for item in page["items"].as_array().unwrap() {
            for socket in item_slots(&item["matched"]) {
                let first = &socket["first"];
                let sets = first["matched"]["sets"].as_array().unwrap();
                for matched_set in sets {
                    let (status, _, set) =
                        get_from_router(&router, &format!("/v1/sets/{}", matched_set["slug"].as_str().unwrap())).await;
                    assert_eq!(status, StatusCode::OK, "{set}");
                    for field in ["id", "slug", "name"] {
                        assert_eq!(matched_set[field], set[field], "matched set must equal its detail: {first}");
                    }
                    matched_kinds.insert(first["kind"].as_str().unwrap().to_string());
                }
                saw_no_set |= sets.is_empty();
                assert!(first.get("set_slug").is_none() && first.get("set_name").is_none());
            }
        }
    }
    assert_eq!(matched_kinds, std::collections::BTreeSet::from(["augment".to_string(), "option".to_string()]));
    assert!(saw_no_set, "the fixture must exercise a socket matching only through its effects");
}

#[tokio::test]
async fn item_match_pages_and_fallbacks_agree_for_every_fixture_item_and_slot_kind() {
    let router = app(fixture_state());
    let (_, _, spec) = get_from_router(&router, "/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let page_schema = &spec["paths"]["/v1/items"]["get"]["responses"]["200"]["content"]["application/json"]["schema"];
    let (_, _, all) = get_from_router(&router, "/v1/items?include_legacy=true&limit=10000").await;
    let mut details = Vec::new();
    for row in all["items"].as_array().unwrap() {
        let (_, _, detail) = get_from_router(&router, &format!("/v1/items/{}", row["slug"].as_str().unwrap())).await;
        assert!(detail.get("augment_slots").is_none());
        details.push(detail);
    }
    let mut seen = std::collections::BTreeSet::new();
    for crafting in [false, true] {
        for color in [false, true] {
            for random in [false, true] {
                for (key, value, tiers) in [
                    ("bonus", "Constitution", false),
                    ("bonus", "Accuracy", false),
                    ("bonus", "Healing Amplification", false),
                    ("set", "Fabricator's Ingenuity", false),
                    ("set", "Perfect Silence", false),
                    ("bonus", "Sneak Attack Dice", true),
                ] {
                    let parameters = serde_urlencoded::to_string([
                        (key, value.to_string()),
                        ("include_crafting", crafting.to_string()),
                        ("include_color_augments", color.to_string()),
                        ("include_random_effects", random.to_string()),
                        ("include_set_bonuses", tiers.to_string()),
                    ])
                    .unwrap();
                    let (status, _, page) =
                        get_from_router(&router, &format!("/v1/items?{parameters}&include_legacy=true&limit=10000"))
                            .await;
                    assert_eq!(status, StatusCode::OK, "{page}");
                    response_matches_schema(&page, page_schema, schemas, "items").unwrap();
                    let rows = page["items"].as_array().unwrap();
                    assert_eq!(page["total"], rows.len());
                    for detail in &details {
                        let slug = detail["slug"].as_str().unwrap();
                        let listed = rows.iter().find(|row| row["slug"] == slug);
                        let (status, _, fallback) = get_from_router(
                            &router,
                            &format!("/v1/items?slug={slug}&{parameters}&include_legacy=true&limit=1"),
                        )
                        .await;
                        assert_eq!(status, StatusCode::OK, "{fallback}");
                        assert_eq!(fallback["total"], usize::from(listed.is_some()), "{slug}: {parameters}");
                        let matched = listed.map_or(&Value::Null, |row| &row["matched"]);
                        assert_eq!(listed.is_some(), has_item_match(matched), "{slug}: {parameters}: {matched}");
                        if let Some(row) = listed {
                            assert_eq!(fallback["items"][0]["matched"], row["matched"], "{slug}: {parameters}");
                            for (kind, enabled) in
                                [("augment_sockets", color), ("crafting_slots", crafting), ("random_effects", random)]
                            {
                                let evidence_rows = matched[kind].as_array().unwrap();
                                assert!(enabled || evidence_rows.is_empty(), "{slug}: disabled {kind}: {parameters}");
                                for slot in evidence_rows {
                                    seen.insert(kind);
                                    assert!(
                                        detail[kind]
                                            .as_array()
                                            .unwrap()
                                            .iter()
                                            .any(|actual| actual["sort_order"] == slot["sort_order"]),
                                        "{slug}: {kind} {slot}"
                                    );
                                    assert!(slot["count"].as_u64().unwrap() > 0);
                                    assert!(slot["first"]["name"].is_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(seen, std::collections::BTreeSet::from(["augment_sockets", "crafting_slots", "random_effects"]));
}

#[tokio::test]
async fn slot_matches_deduplicate_paths_and_include_recipe_yields_that_do_not_fit() {
    let path = "/v1/items?slug=gravekeepers-docent&bonus=Healing%20Amplification&include_crafting=true";
    let mut previous = None;
    for state in [
        fixture_state(),
        fixture_state_with_sql(
            "DELETE FROM augment_slots WHERE augment_id IN (SELECT id FROM augments WHERE name LIKE 'Melancholic Converter%')",
            "choice-recipe-only",
        ),
    ] {
        let (status, _, page) = get_from(state, path).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let slots = page["items"][0]["matched"]["crafting_slots"].as_array().unwrap();
        assert_eq!(slots.len(), 1, "{page}");
        assert_eq!(slots[0]["count"], 2, "heroic and legendary converters, each once: {page}");
        assert_eq!(slots[0]["first"]["slug"], "melancholic-converter-heroic");
        for field in ["effects","sets","set_tiers"] { assert!(slots[0]["first"]["matched"][field].is_array()); }
        if let Some(previous) = previous { assert_eq!(page["items"][0]["matched"],previous); }
        previous = Some(page["items"][0]["matched"].clone());
    }
}

#[tokio::test]
async fn items_match_a_set_their_socket_options_grant() {
    let gauntlets = "Fabricator's Gauntlets".to_string();
    let path = "/v1/items?set=Fabricator%27s%20Ingenuity&limit=1000";
    assert!(!item_names_for(path).await.contains(&gauntlets));
    assert!(!item_names_for(&format!("{path}&include_color_augments=true")).await.contains(&gauntlets));
    let with_crafting = item_names_for(&format!("{path}&include_crafting=true")).await;
    assert!(with_crafting.contains(&gauntlets), "its Nearly Finished option grants the set: {with_crafting:?}");
}

#[tokio::test]
async fn set_bonuses_count_for_a_set_an_item_reaches_through_an_augment() {
    let kardins_eye = "Kardin's Eye (Level 24)".to_string();
    let path = "/v1/items?bonus=Melee%20Threat%20Generation&include_set_bonuses=true&limit=1000";
    let members_only = item_names_for(path).await;
    assert!(members_only.contains(&"Legendary Cloak of Winter".to_string()), "{members_only:?}");
    assert!(!members_only.contains(&kardins_eye));
    let with_color = item_names_for(&format!("{path}&include_color_augments=true")).await;
    assert!(
        with_color.contains(&kardins_eye),
        "its colorless socket takes the augment that grants Eminence of Winter: {with_color:?}"
    );
    let without_set_bonuses =
        item_names_for("/v1/items?bonus=Melee%20Threat%20Generation&include_color_augments=true&limit=1000").await;
    assert!(!without_set_bonuses.contains(&kardins_eye), "the set's tiers count only with set bonuses included");
}

fn effect_named<'a>(effects: &'a Value, name: &str, kind: &str) -> Option<&'a Value> {
    effects.as_array().unwrap().iter().find(|row| row["name"] == name && row["kind"] == kind)
}

#[tokio::test]
async fn mixed_unit_set_lines_render_each_stat_with_its_own_unit() {
    let (_, _, set) = get("/v1/sets/inevitable-balance").await;
    let line = &set["tiers"][0]["effects"][0];
    assert_eq!(line["verbose_name"], "+5 Stacking Bonus to Melee Power and +5% Stacking Bonus to Doublestrike");
    let (_, _, group) = get("/v1/effects/doublestrike-and-doubleshot").await;
    assert_eq!(group["verbose_name_template"], "%b1 Doublestrike and Doubleshot +{1}%");
}

#[tokio::test]
async fn combat_mastery_composition_keeps_bonuses_filters_and_carriers() {
    let path = fixture_db_path_with_data_edits("combat-mastery-compose", |root| {
        let cases = fixture_data_dir().parent().unwrap().join("effect-groups/data");
        common::copy_files(&cases, root);
    });
    let db = rusqlite::Connection::open(&path).unwrap();
    let bonuses = db
        .prepare(
            "SELECT stat.name,bt.name,b.amount FROM owner_bonuses b
         JOIN items i ON i.id=b.owner_id JOIN effects stat ON stat.id=b.stat_id
         JOIN effects g ON g.id=b.group_effect_id JOIN bonus_types bt ON bt.id=b.bonus_type_id
         WHERE b.owner_kind='item' AND i.name='Echo of Heartcleaver' AND g.name='Combat Mastery' ORDER BY stat.name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        bonuses,
        ["Stun DC", "Sunder DC", "Trip DC"].map(|stat| (stat.to_string(), "Enhancement".to_string(), 13))
    );
    let state = AppState::open(&path).unwrap();
    let (status, _, items) = get_from(state.clone(), "/v1/items?bonus=Combat%20Mastery&limit=1000").await;
    assert_eq!(status, StatusCode::OK);
    assert!(item_names(&items).contains(&"Echo of Heartcleaver"), "{items}");
    let (status, _, group) = get_from(state.clone(), "/v1/effects/combat-mastery?items_limit=1000").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        group["items"]["items"].as_array().unwrap().iter().any(|item| item["name"] == "Echo of Heartcleaver"),
        "{group}"
    );
    let (status, headers, _) = get_from(state, "/v1/effects/tactics").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/v1/effects/combat-mastery");
}

#[tokio::test]
async fn grouped_hruit_spell_power_matches_each_stat_on_items_sets_and_carriers() {
    let state = fixture_state_with_data_edits("hruit-group-filters", |root| {
        let item = root.join("packs/unsourced/gear/legendary-bronze-dragonscale-plate.toml");
        std::fs::create_dir_all(item.parent().unwrap()).unwrap();
        std::fs::write(item, "name = 'Legendary Bronze Dragonscale Plate'\nitem_category = 'Armor'\nitem_type = 'Heavy'\nminimum_level = 29\nslot = 'Body'\n[[armor]]\narmor_type = 'Heavy'\narmor_bonus = 25\narmor_check_penalty = -5\narcane_spell_failure = 35\nmax_dex_bonus = 6\n").unwrap();
        let set = input_file(root, "packs/shared/sets/legendary-hruits-influence.toml");
        let contents = std::fs::read_to_string(&set).unwrap();
        std::fs::write(set, format!("{contents}\n[[item]]\nname = 'Legendary Bronze Dragonscale Plate'\n")).unwrap();
    });
    for (name, slug) in [("Fire", "fire"), ("Cold", "cold"), ("Electric", "electric"), ("Positive", "positive")] {
        let filter = format!("{name}%20Spell%20Power");
        let (status, _, items) =
            get_from(state.clone(), &format!("/v1/items?bonus={filter}&include_set_bonuses=true&limit=1000")).await;
        assert_eq!(status, StatusCode::OK, "{items}");
        assert!(item_names(&items).contains(&"Legendary Bronze Dragonscale Plate"), "{name}: {items}");
        let (status, _, carriers) =
            get_from(state.clone(), &format!("/v1/effects/{slug}-spell-power?set_tiers_limit=1000")).await;
        assert_eq!(status, StatusCode::OK, "{carriers}");
        assert!(
            carriers["set_tiers"]["set_tiers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tier| tier["set"]["name"] == "Legendary Hruit's Influence" && tier["equipped_count"] == 3),
            "{carriers}"
        );
    }
    let (_, _, set) = get_from(state.clone(), "/v1/sets/legendary-hruits-influence").await;
    assert_eq!(set["tiers"][0]["effects"].as_array().unwrap().len(), 4);
    let lines = set["tiers"][0]["effects"].as_array().unwrap();
    let power = lines.iter().find(|line| line["name"] == "Fire, Cold, Electric and Positive Spell Power").unwrap();
    let bonuses = power["bonuses"].as_array().unwrap();
    assert_eq!(bonuses.len(), 4);
    for stat in ["Fire Spell Power", "Cold Spell Power", "Electric Spell Power", "Positive Spell Power"] {
        assert!(bonuses
            .iter()
            .any(|bonus| bonus["stat"]["name"] == stat && bonus["value"] == 30 && bonus["bonus_type"] == "Artifact"));
    }
    let (status, _, group) =
        get_from(state, "/v1/effects/fire-cold-electric-and-positive-spell-power?set_tiers_limit=1000").await;
    assert_eq!(status, StatusCode::OK, "{group}");
    assert!(group["set_tiers"]["set_tiers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|tier| tier["set"]["name"] == "Legendary Hruit's Influence" && tier["equipped_count"] == 3));
}

#[tokio::test]
async fn effect_vocabulary_lists_each_family_and_stat_with_carrier_counts() {
    let (status, _, rows) = get_list_rows("/v1/effects").await;
    assert_eq!(status, StatusCode::OK);
    let rows = rows.as_array().unwrap();
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let expected_count: i64 = db.query_row("SELECT COUNT(*) FROM effects", [], |row| row.get(0)).unwrap();
    assert_eq!(rows.len(), expected_count as usize);
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM effect_vocabulary_counts", [], |row| row.get::<_, i64>(0)).unwrap(),
        expected_count
    );
    let strength = rows.iter().find(|row| row["name"] == "Strength" && row["kind"] == "stat").unwrap();
    assert_eq!(strength["item_count"], 3);
    assert!(strength["augment_count"].as_i64().unwrap() > 0);
    assert!(strength["bonus_types"].as_array().unwrap().iter().any(|kind| kind["name"] == "Enhancement"));
    let freedom = rows.iter().find(|row| row["name"] == "Freedom of Movement" && row["kind"] == "effect").unwrap();
    assert_eq!(freedom["item_count"], 3);
    assert_eq!(freedom["detail_path"], format!("/v1/effects/{}", freedom["id"]));
    assert!(rows.iter().all(|row| row["id"].is_i64() && row["detail_path"].is_string()));
}

#[tokio::test]
async fn effect_vocabulary_searches_both_kinds_and_rejects_unknown_kind() {
    let (_, _, resistances) = get_list_rows("/v1/effects?q=RESISTANCE").await;
    assert!(resistances.as_array().unwrap().iter().any(|row| row["name"] == "Acid Resistance"));
    let (_, _, families) = get_list_rows("/v1/effects?kind=effect").await;
    assert!(families.as_array().unwrap().iter().all(|row| row["kind"] == "effect"));
    let (_, _, stat_rows) = get_list_rows("/v1/effects?kind=stat&q=strength").await;
    assert!(stat_rows.as_array().unwrap().iter().any(|row| row["name"] == "Strength"));
    let (status, _, unknown) = get("/v1/effects?kind=unknown").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(unknown["error"].as_str().unwrap().contains("unknown"));
}

#[tokio::test]
async fn retired_enchantment_routes_and_filters_have_no_aliases() {
    let (status, _, _) = get("/v1/enchantments").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = get("/v1/enchantments/1").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, response) = get("/v1/items?enchantment=Strength").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(response["error"].as_str().unwrap().contains("enchantment"));

    let (_, _, version) = get("/v1/version").await;
    assert!(version["counts"]["effects"].is_number());
    assert!(version["counts"]["effect_bonuses"].is_number());
    assert!(version["counts"].get("enchantments").is_none());
}

#[tokio::test]
async fn effect_search_matches_its_own_name_then_granted_stats_in_one_direction() {
    let (_, _, strength_page) = get("/v1/effects?q=strength&limit=10000").await;
    let strength_rows = strength_page["effects"].as_array().unwrap();
    let own_matches = strength_rows.iter().take_while(|row| row["name"] == "Strength").count();
    assert_eq!(own_matches, 1);
    assert!(strength_rows.iter().skip(own_matches).any(|row| row["name"] == "All Ability Scores"));
    let (_, _, alphabetic_page) = get("/v1/effects?q=strength&sort=name&limit=10000").await;
    assert_eq!(alphabetic_page["effects"][0]["name"], "All Ability Scores");

    let (_, _, family_page) = get("/v1/effects?q=all%20ability%20scores&limit=10000").await;
    let family_rows = family_page["effects"].as_array().unwrap();
    assert!(family_rows.iter().any(|row| row["name"] == "All Ability Scores"));
    assert!(!family_rows.iter().any(|row| row["name"] == "Strength" && row["kind"] == "stat"));

    let (_, _, stats_only) = get("/v1/effects?kind=stat&q=strength&limit=10000").await;
    assert!(stats_only["effects"].as_array().unwrap().iter().all(|row| row["kind"] == "stat"));

    let (_, _, many_stats) = get("/v1/effects?q=n&limit=10000").await;
    assert_eq!(
        many_stats["effects"].as_array().unwrap().iter().filter(|row| row["name"] == "All Ability Scores").count(),
        1
    );
}

#[tokio::test]
async fn effect_search_finds_firestorm_lore_through_electric_spell_lore_in_one_direction() {
    let (_, _, electric_page) = get("/v1/effects?q=electric%20spell%20lore&limit=10000").await;
    let electric_rows = electric_page["effects"].as_array().unwrap();
    let electric_stat = electric_rows
        .iter()
        .position(|row| row["name"] == "Electric Spell Lore" && row["kind"] == "stat")
        .expect("Electric Spell Lore stat");
    let firestorm_family = electric_rows
        .iter()
        .position(|row| row["name"] == "Firestorm Lore" && row["kind"] == "effect")
        .expect("Firestorm Lore family");
    assert_eq!(electric_stat, 0);
    assert!(electric_stat < firestorm_family);

    let (_, _, firestorm_page) = get("/v1/effects?q=firestorm&limit=10000").await;
    let firestorm_rows = firestorm_page["effects"].as_array().unwrap();
    assert!(firestorm_rows.iter().any(|row| row["name"] == "Firestorm Lore" && row["kind"] == "effect"));
    assert!(firestorm_rows.iter().all(|row| row["name"].as_str().unwrap().to_ascii_lowercase().contains("firestorm")));

    let (_, _, lore_page) = get("/v1/effects?q=spell%20lore&limit=10000").await;
    assert_eq!(
        lore_page["effects"].as_array().unwrap().iter().filter(|row| row["name"] == "Firestorm Lore").count(),
        1
    );
}

#[tokio::test]
async fn effect_search_ranks_exact_prefix_substring_then_granted_stat_matches() {
    let (_, _, page) = get("/v1/effects?q=dodge&limit=10000").await;
    let rows = page["effects"].as_array().unwrap();
    let names: Vec<&str> = rows.iter().map(|row| row["name"].as_str().unwrap()).collect();
    assert_eq!(names[0], "Dodge");
    let prefix_end = names.iter().position(|name| !name.to_ascii_lowercase().starts_with("dodge")).unwrap();
    assert!(names[1..prefix_end].contains(&"Dodge Bypass"));
    assert_eq!(names[prefix_end], "Hireling Dodge");
    assert_eq!(names[prefix_end + 1], "Song Dodge");
    assert!(names[prefix_end + 2..].iter().all(|name| !name.to_ascii_lowercase().contains("dodge")));
}

async fn id_in_list_named(list_path: &str, name: &str) -> i64 {
    let (_, _, rows) = get_list_rows(list_path).await;
    let rows = rows.as_array().unwrap_or_else(|| panic!("{list_path} is not a list"));
    rows.iter().find(|row| row["name"] == name).unwrap_or_else(|| panic!("{list_path} has no {name}"))["id"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn items_reject_an_unknown_pack_and_name_every_filter_vocabulary() {
    for (parameter, route, rows_key, value_key) in [
        ("pack", "/v1/adventure-packs", "adventure_packs", "name"),
        ("set", "/v1/sets", "sets", "name"),
        ("slot", "/v1/equipment-slots", "equipment_slots", "name"),
        ("quest", "/v1/quests", "quests", "slug"),
        ("quest_chain", "/v1/quest-chains", "quest_chains", "slug"),
        ("saga", "/v1/sagas", "sagas", "slug"),
        ("category", "", "", ""),
        ("view", "", "", ""),
    ] {
        let accepted = if parameter == "category" {
            let mut names: Vec<_> = ddo_model::enums::ItemCategory::ALL.iter().map(|kind| kind.as_str()).collect();
            names.sort_unstable();
            names.join(", ")
        } else if parameter == "view" {
            "full, summary".to_string()
        } else {
            let (status, _, page) = get(&format!("{route}?limit=10000&sort=name")).await;
            assert_eq!(status, StatusCode::OK, "{page}");
            assert_eq!(page[rows_key].as_array().unwrap().len() as u64, page["total"].as_u64().unwrap());
            page[rows_key]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row[value_key].as_str().unwrap())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (status, _, rejected) = get(&format!("/v1/items?{parameter}=made-up")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{parameter}: {rejected}");
        assert_eq!(rejected["error"], format!("unknown {parameter} \"made-up\"; accepted values: {accepted}"));
        if parameter == "pack" {
            let (status, _, page) = get("/v1/items?pack=Shadowfell%20Conspiracy").await;
            assert_eq!(status, StatusCode::OK, "{page}");
            for (suffix, unknown) in [
                ("pack=made-up&pack_match=all", "made-up"),
                ("pack=Free%20to%20Play&pack=made-up&pack_match=all", "made-up"),
                ("pack=shadowfell", "shadowfell"),
                ("pack=shadowfell%20conspiracy", "shadowfell conspiracy"),
            ] {
                let (status, _, rejected) = get(&format!("/v1/items?{suffix}")).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
                assert_eq!(rejected["error"], format!("unknown pack {unknown:?}; accepted values: {accepted}"));
            }
        }
    }
    let (_, _, unfiltered) = get("/v1/items").await;
    let (status, _, blank) = get("/v1/items?pack=").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(blank, unfiltered);

    let mut addresses = Vec::new();
    for (parameter, kind, name) in [
        ("quest", "quests", "Ghosts of Perdition"),
        ("quest_chain", "quest-chains", "The Lost Seekers"),
        ("saga", "sagas", "Masterminds of Sharn"),
        ("crafting_system", "crafting-systems", "Thunder-Forged"),
    ] {
        let (_, _, rows) = get_list_rows(&format!("/v1/{kind}")).await;
        let entity = rows.as_array().unwrap().iter().find(|row| row["name"] == name).unwrap();
        addresses.push((parameter, kind, entity["id"].as_i64().unwrap(), entity["slug"].as_str().unwrap().to_string()));
    }
    let state = fixture_state_with_data_edits("item-filter-redirects", |root| {
        let redirects = addresses.iter().map(|(parameter, kind, _, slug)| {
            format!("[[redirect]]\nkind = {kind:?}\nfrom = \"former-{parameter}\"\nto = {slug:?}\nsince = \"2026-11-15\"\n")
        }).collect::<String>();
        std::fs::write(root.join("redirects.toml"), redirects).unwrap();
    });
    for (parameter, _, id, slug) in addresses {
        let (status, _, current) = get_from(state.clone(), &format!("/v1/items?{parameter}={slug}")).await;
        assert_eq!(status, StatusCode::OK, "{current}");
        assert!(current["total"].as_i64().unwrap() > 0, "{parameter}");
        for address in [id.to_string(), format!("former-{parameter}")] {
            let (status, _, resolved) = get_from(state.clone(), &format!("/v1/items?{parameter}={address}")).await;
            assert_eq!(status, StatusCode::OK, "{resolved}");
            assert_eq!(resolved, current, "{parameter}={address}");
        }
    }
}

#[tokio::test]
async fn items_filter_by_the_quest_quest_chain_or_saga_that_drops_or_rewards_them() {
    let ghosts_of_perdition = id_in_list_named("/v1/quests", "Ghosts of Perdition").await;
    let (status, _, quest_loot) = get(&format!("/v1/items?quest={ghosts_of_perdition}")).await;
    assert_eq!(status, StatusCode::OK, "{quest_loot}");
    assert_eq!(
        item_names(&quest_loot),
        ["Argenti's Armor", "Battle Axe of the Oozing Hunger", "Epic Ethereal Bracers"],
        "a chest drop and an end reward of the quest both count"
    );
    let (status, _, unknown_quest) = get("/v1/items?quest=999999").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(unknown_quest["error"].as_str().unwrap().contains("999999"));
    let (status, _, malformed) = get("/v1/items?quest=perdition").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(malformed["error"].as_str().unwrap().contains("quest"), "{malformed}");

    let lost_seekers = id_in_list_named("/v1/quest-chains", "The Lost Seekers").await;
    let (_, _, chain_rewards) = get(&format!("/v1/items?quest_chain={lost_seekers}")).await;
    assert_eq!(item_names(&chain_rewards), ["Acrobat's Ring", "Docent of Defiance", "Kundarak Delving Boots"]);

    let masterminds = id_in_list_named("/v1/sagas", "Masterminds of Sharn").await;
    let (_, _, saga_rewards) = get(&format!("/v1/items?saga={masterminds}")).await;
    assert_eq!(
        item_names(&saga_rewards),
        ["Alabaster of the Twelve", "Band of Diani ir'Wynarn", "Five Rings"],
        "an item offered in two tiers is listed once"
    );
    assert_eq!(saga_rewards["total"], 3);
}

#[tokio::test]
async fn item_search_text_also_matches_a_slot_category_or_pack_name_after_the_names() {
    let (_, _, ring) = get("/v1/items?q=ring").await;
    assert_eq!(
        item_names(&ring),
        [
            "Ring of the Kraken",
            "Acrobat's Ring",
            "Celestial Emerald Ring",
            "Epic Ring of Master Artifice",
            "Epic Ring of the Stalker",
            "Five Rings",
            "Legendary Ring of Unbridled Might",
            "Second Test Crafted Ring",
            "Test Cannith Crafted Ring",
            "A Memento of Mori",
            "Lantern of the Abyss",
            "Visor of Fraz-Urb'luu",
            "Epic Kundarak Delving Boots",
            "Kundarak Delving Boots",
            "Sightless",
            "Sireth, Spear of the Sky",
            "Gravekeeper's Docent"
        ],
        "names starting with ring, other names, the Ring slot, a recipe, inside words, then a choice"
    );
    assert_eq!(ring["total"], 17);
    let (_, _, boots) = get("/v1/items?q=Kundarak%20Delving%20Boots").await;
    assert_eq!(item_names(&boots), ["Kundarak Delving Boots", "Epic Kundarak Delving Boots"], "the exact name first");

    let (_, _, feet) = get("/v1/items?q=FEET").await;
    assert_eq!(
        item_names(&feet),
        [
            "Epic Kundarak Delving Boots",
            "Green Steel Weave Boots",
            "Kundarak Delving Boots",
            "Ship Kickers",
            "Gravekeeper's Docent"
        ],
        "the Feet slot before six feet down in a description"
    );
    let (_, _, jewelry) = get("/v1/items?q=jewelry").await;
    assert!(jewelry["items"].as_array().unwrap().iter().all(|item| item["category"] == "Jewelry"), "{jewelry}");
    assert_eq!(jewelry["total"], 18);
    let (_, _, free_to_play) = get("/v1/items?q=free%20to%20play").await;
    assert_eq!(
        item_names(&free_to_play),
        [
            "Acrobat's Ring",
            "Alabaster of the Twelve",
            "Battle Axe of the Oozing Hunger",
            "Docent of Defiance",
            "Ethereal Great Crossbow",
            "Kundarak Delving Boots"
        ],
        "quest, chain and vendor packs all match, including packs after the first one the row shows"
    );
    let (_, _, slot_text_in_a_name) = get("/v1/items?q=fee").await;
    assert_eq!(item_names(&slot_text_in_a_name), item_names(&feet), "a part of the slot's name");
}

#[tokio::test]
async fn items_hide_whether_maetrim_or_the_wiki_supplied_them() {
    let (_, _, axe_matches) = get("/v1/items?q=oozing").await;
    let axe_row = &axe_matches["items"][0];
    assert_eq!(axe_row["name"], "Battle Axe of the Oozing Hunger");
    assert_no_provenance(axe_row);
    let (_, _, sireth_matches) = get("/v1/items?q=sireth").await;
    assert_no_provenance(&sireth_matches["items"][0]);

    let (_, _, axe) = get(&format!("/v1/items/{}", axe_row["id"])).await;
    assert_no_provenance(&axe);
    assert_eq!(axe["weapon"]["weapon_type"], "Battle Axe");
    let (_, _, sireth) = get(&format!("/v1/items/{}", sireth_matches["items"][0]["id"])).await;
    assert_no_provenance(&sireth);

    let (_, _, version) = get("/v1/version").await;
    assert_eq!(version["counts"]["wiki_items"], 2);
}

#[tokio::test]
async fn wiki_only_effects_render_shared_family_templates() {
    let axe = item_detail_named("Battle%20Axe%20of%20the%20Oozing%20Hunger").await;
    let effect = axe["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["name"] == "Test Oozing Hunger")
        .expect("wiki-only effect");
    assert_eq!(effect["description"], "Test description: on hit, the target oozes.");
    let ethereal = axe["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["name"] == "Ethereal")
        .expect("Maetrim family reused by wiki item");
    assert!(ethereal["description"].as_str().unwrap().starts_with("Equipping this item"));
}

#[tokio::test]
async fn augment_sets_are_ordered_references_on_every_route() {
    let router = app(fixture_state_with_sql(
        "INSERT INTO set_bonus_augments (set_id, augment_id)
         SELECT s.id, a.id FROM set_bonuses s CROSS JOIN augments a
         WHERE a.slug = 'blinding-fear' AND s.slug IN ('perfect-silence', 'eminence-of-winter')
         ORDER BY s.name DESC",
        "augment-sets",
    ));
    let mut expected = Vec::new();
    for slug in ["eminence-of-winter", "perfect-silence"] {
        let (status, _, set) = get_from_router(&router, &format!("/v1/sets/{slug}")).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        expected.push(serde_json::json!({"id": set["id"], "slug": slug, "name": set["name"]}));
    }
    let expected = Value::Array(expected);
    for path in [
        "/v1/augments?q=blinding",
        "/v1/augments/blinding-fear",
        "/v1/crafting-systems/thunder-forged/augments?sort=set",
        "/v1/augment-slot-types/crafting-thunderforged-tier-1",
    ] {
        let (status, _, response) = get_from_router(&router, path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {response}");
        let augment = match response["augments"].as_array() {
            Some(rows) => rows.iter().find(|row| row["slug"] == "blinding-fear").unwrap(),
            None => &response,
        };
        assert_eq!(augment["sets"], expected, "{path}");
        assert!(augment.get("set_bonus").is_none(), "{path}");
        assert_eq!(augment["suppress_set_bonus"], false, "{path}");
    }
}

#[tokio::test]
async fn augment_sets_are_empty_without_links() {
    let (status, _, augment) = get("/v1/augments/dwarvencraft-focus").await;
    assert_eq!(status, StatusCode::OK, "{augment}");
    assert_eq!(augment["sets"], serde_json::json!([]));
    assert!(augment.get("set_bonus").is_none());
}

#[tokio::test]
async fn augments_hide_whether_maetrim_or_the_wiki_supplied_them() {
    let (_, _, gem_matches) = get("/v1/augments?q=oozing").await;
    let gem_row = &gem_matches["augments"][0];
    assert_eq!(gem_row["name"], "Test Gem of Oozing Resistance");
    assert_no_provenance(gem_row);
    assert_eq!(
        gem_row["slots"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["colorless", "green"]
    );
    let (_, _, bulwark_matches) = get("/v1/augments?q=bulwark").await;
    assert_eq!(bulwark_matches["total"], 1, "the superseded wiki entry writes no second row");
    assert_no_provenance(&bulwark_matches["augments"][0]);

    let (_, _, gem) = get(&format!("/v1/augments/{}", gem_row["id"])).await;
    assert_no_provenance(&gem);
    assert_eq!(gem["sets"][0]["name"], "Eminence of Winter");
    let (_, _, bulwark) = get(&format!("/v1/augments/{}", bulwark_matches["augments"][0]["id"])).await;
    assert_no_provenance(&bulwark);

    let (_, _, version) = get("/v1/version").await;
    assert_eq!(version["counts"]["wiki_augments"], 1);
}

async fn item_detail_named(search_text: &str) -> Value {
    let (_, _, list) = get(&format!("/v1/items?include_legacy=true&q={search_text}")).await;
    let id = list["items"][0]["id"].as_i64().unwrap();
    let (status, _, item) = get(&format!("/v1/items/{id}")).await;
    assert_eq!(status, StatusCode::OK, "{item}");
    item
}

#[tokio::test]
async fn item_detail_keeps_what_each_slot_option_gives_on_the_option() {
    let axe = item_detail_named("Combustion%20Scorched").await;
    let first_tier = &item_slots(&axe)[0]["options"][0];
    let bonus_lines: Vec<String> = first_tier["effects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|line| line["bonuses"].as_array().unwrap())
        .map(|bonus| format!("{} {} {}", bonus["stat"]["name"], bonus["bonus_type"], bonus["value"]))
        .collect();
    assert_eq!(bonus_lines, ["\"Spell Penetration\" \"Equipment\" 1", "\"Armor Class\" \"Insight\" 1"]);
    assert_eq!(first_tier["modifiers"][1]["effect_type"], "ACBonus");
    assert_eq!(first_tier["grants_sockets"], serde_json::json!([]));
    assert_eq!(first_tier["sets"], serde_json::json!([]));
    assert_eq!(item_slots(&axe)[1]["options"][0]["grants_sockets"][0]["name"], "purple");
    assert!(
        !axe["effects"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|line| line["bonuses"].as_array().unwrap())
            .any(|bonus| bonus["stat"]["name"] == "Spell Penetration"),
        "an option's bonus is not the item's"
    );

    let sireth = item_detail_named("sireth").await;
    assert_eq!(item_slots(&sireth)[0]["options"][0]["icon"], "Heroism");
    assert_eq!(item_slots(&sireth)[3]["options"][0]["grants_sockets"][0]["name"], "red");

    let gauntlets = item_detail_named("Fabricator").await;
    let option_sets = &item_slots(&gauntlets)[0]["options"][0]["sets"];
    assert_eq!(option_sets[0]["name"], "Fabricator's Ingenuity");
    assert!(option_sets[0]["id"].is_i64());
    assert!(gauntlets["sets"] == serde_json::json!([]), "the set is the option's until the player applies it");
}

#[tokio::test]
async fn item_detail_joins_every_satellite() {
    let (_, _, list) = get("/v1/items?q=sireth").await;
    let id = list["items"][0]["id"].as_i64().unwrap();
    let (status, _, json) = get(&format!("/v1/items/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["name"], "Sireth, Spear of the Sky");
    assert_eq!(json["enhancement_bonus"], 7);
    assert_eq!(json["material"], "Steel");
    assert_eq!(json["weapon"]["damage"], "3.6[1d10] + 7 Good, Magic, Pierce, Slash");
    assert_eq!(json["weapon"]["weapon_type"], "Quarterstaff");
    assert_eq!(json["weapon"]["dr_bypass"].as_array().unwrap().len(), 4);
    assert!(json["armor"].is_null());
    assert!(json["effects"].as_array().unwrap().iter().any(|e| e["name"] == "Supreme Good"));
    let slots = item_slots(&json);
    assert_eq!(slots.len(), 4);
    assert_eq!(slots[0]["options"][0]["name"], "Planar Conflux");
    assert_eq!(json["quests"][0]["name"], "Caught in the Web");
    assert_eq!(json["quests"][0]["loot_type"], "raid");
    assert_eq!(json["quests"][0]["difficulties"], serde_json::json!(["normal", "hard", "elite", "reaper"]));
    assert_eq!(json["quests"][0]["is_rare"], false);

    let (status, _, _) = get("/v1/items/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, _, list) = get("/v1/items?q=cloak+of+winter").await;
    let id = list["items"][0]["id"].as_i64().unwrap();
    let (_, _, cloak) = get(&format!("/v1/items/{id}")).await;
    let cold_absorption = cloak["effects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|line| line["bonuses"].as_array().unwrap())
        .find(|bonus| bonus["stat"]["name"] == "Cold Absorption")
        .unwrap();
    assert_eq!(cold_absorption["value"], 34);
    assert_eq!(cold_absorption["bonus_type"], "Enhancement");
    assert_eq!(cloak["sets"][0]["name"], "Eminence of Winter");

    let (_, _, list) = get("/v1/items?q=buckler+of+the+golden").await;
    let id = list["items"][0]["id"].as_i64().unwrap();
    let (_, _, buckler) = get(&format!("/v1/items/{id}")).await;
    assert_eq!(buckler["quests"][0]["name"], "Book Burning");
    assert_eq!(buckler["quests"][0]["loot_type"], "chest");
    assert_eq!(buckler["quests"][0]["is_rare"], true);
    assert_eq!(buckler["quests"][0]["chest"], "end chest");
}

#[tokio::test]
async fn augment_detail_lists_the_quests_it_drops_in_as_item_detail_does() {
    let (_, _, list) = get("/v1/augments?q=elemental+absorption").await;
    let id = list["augments"][0]["id"].as_i64().unwrap();
    let (_, _, augment) = get(&format!("/v1/augments/{id}")).await;
    let quests = augment["quests"].as_array().unwrap();
    assert_eq!(quests.len(), 1, "{quests:?}");
    assert_eq!(quests[0]["name"], "Land of Lamordia");
    assert_eq!(quests[0]["loot_type"], "chest");
    assert_eq!(quests[0]["is_rare"], true);
    assert_eq!(quests[0]["chest"], "vornir frosthelm's chest");
    assert_no_provenance(&quests[0]);
    assert_eq!(quests[0]["pack"]["name"], "Chill of Ravenloft");

    let (_, _, list) = get("/v1/items?q=buckler+of+the+golden").await;
    let item_id = list["items"][0]["id"].as_i64().unwrap();
    let (_, _, buckler) = get(&format!("/v1/items/{item_id}")).await;
    let mut item_quest_fields: Vec<&String> = buckler["quests"][0].as_object().unwrap().keys().collect();
    let mut augment_quest_fields: Vec<&String> = quests[0].as_object().unwrap().keys().collect();
    item_quest_fields.sort();
    augment_quest_fields.sort();
    assert_eq!(augment_quest_fields, item_quest_fields);

    let (_, _, ruby_list) = get("/v1/augments?q=ruby+of+acid+damage").await;
    let ruby_id = ruby_list["augments"][0]["id"].as_i64().unwrap();
    let (_, _, ruby) = get(&format!("/v1/augments/{ruby_id}")).await;
    assert_eq!(ruby["quests"], serde_json::json!([]));
}

#[tokio::test]
async fn quest_detail_is_the_list_row_plus_the_items_and_augments_it_drops() {
    let (_, _, quest_list) = get_list_rows("/v1/quests").await;
    let book_burning_row =
        quest_list.as_array().unwrap().iter().find(|quest| quest["name"] == "Book Burning").unwrap().clone();
    let id = book_burning_row["id"].as_i64().unwrap();
    let (status, _, quest) = get(&format!("/v1/quests/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    for (field_name, value) in book_burning_row.as_object().unwrap() {
        assert_eq!(&quest[field_name], value, "{field_name} as the list returns it");
    }

    let items = quest["items"].as_array().unwrap();
    let buckler = items.iter().find(|item| item["name"] == "Buckler of the Golden Age").expect("{items:?}");
    let mut item_fields: Vec<&String> = buckler.as_object().unwrap().keys().collect();
    item_fields.sort();
    assert_eq!(
        item_fields,
        ["chest", "id", "is_rare", "loot_type", "minimum_level", "name", "price", "slot", "slug", "vendor"]
    );
    assert_eq!(
        (&buckler["loot_type"], &buckler["is_rare"], &buckler["chest"]),
        (&serde_json::json!("chest"), &serde_json::json!(true), &serde_json::json!("end chest"))
    );
    assert!(buckler["slot"].is_string() && buckler["minimum_level"].is_i64(), "{buckler}");

    let augments = quest["augments"].as_array().unwrap();
    let lunar_gem = augments
        .iter()
        .find(|augment| augment["name"] == "Lunar Gem of Magical Protection (Heroic)")
        .expect("{augments:?}");
    let mut augment_fields: Vec<&String> = lunar_gem.as_object().unwrap().keys().collect();
    augment_fields.sort();
    assert_eq!(
        augment_fields,
        ["chest", "family", "id", "is_rare", "loot_type", "min_level", "name", "price", "slug", "vendor"]
    );
    assert_eq!(lunar_gem["family"], "SunAndMoon");
    assert_eq!(lunar_gem["is_rare"], true);

    let (status, _, _) = get("/v1/quests/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn etag_roundtrip_returns_not_modified() {
    let (_, headers, _) = get("/v1/items?q=sireth").await;
    let etag = headers.get(header::ETAG).unwrap().clone();
    let response = app(fixture_state())
        .oneshot(
            axum::http::request::Builder::new()
                .method("GET")
                .uri("/v1/items?q=sireth")
                .header(header::IF_NONE_MATCH, etag.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);

    let head = app(fixture_state())
        .oneshot(
            axum::http::request::Builder::new().method("HEAD").uri("/v1/items?q=sireth").body(Body::empty()).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(head.headers().get(header::ETAG).unwrap(), &etag);
}

#[tokio::test]
async fn lookups_and_augments() {
    let (_, _, stats) = get_list_rows("/v1/effects?kind=stat").await;
    assert_eq!(stats.as_array().unwrap().len(), ddo_model::stats::STATS.len());
    let (_, _, augment_slot_types) = get_list_rows("/v1/augment-slot-types").await;
    assert!(augment_slot_types.as_array().unwrap().iter().any(|s| s["name"] == "red"));
    let (_, _, red_augments) = get("/v1/augments?slot=red").await;
    let names: Vec<&str> =
        red_augments["augments"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"Ruby of Acid Damage"), "{names:?}");
    let silverscale = red_augments["augments"].as_array().unwrap().iter().find(|a| a["name"] == "Silverscale");
    assert!(silverscale.is_none(), "Silverscale is an Isle of Dread scale slot, not a red gem");
    let (_, _, all_augments) = get("/v1/augments").await;
    let silverscale = all_augments["augments"].as_array().unwrap().iter().find(|a| a["name"] == "Silverscale").unwrap();
    assert_eq!(silverscale["effects"][0]["bonuses"][0]["stat"]["name"], "Healing Amplification");
    assert_eq!(silverscale["slots"][0]["name"], "isle of dread: scale (armor)");
    let id = silverscale["id"].as_i64().unwrap();
    let (_, _, silverscale_detail) = get(&format!("/v1/augments/{id}")).await;
    assert_eq!(silverscale_detail["modifiers"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn quests_carry_difficulties_and_epic_name() {
    let (_, _, quests) = get_list_rows("/v1/quests").await;
    let quests = quests.as_array().unwrap();
    let quest_named = |name: &str| quests.iter().find(|q| q["name"] == name).unwrap_or_else(|| panic!("{name}"));
    let madstone = quest_named("Madstone Crater");
    assert_eq!(madstone["epic_name"], "Return to Madstone Crater");
    assert_eq!(madstone["difficulties"], serde_json::json!(["normal", "hard", "elite", "reaper"]));
    assert_eq!(quest_named("The Grotto")["difficulties"], serde_json::json!(["solo"]));
    assert_eq!(quest_named("Land of Lamordia")["difficulties"], serde_json::json!([]));
    assert!(quest_named("The Grotto")["epic_name"].is_null());
    assert_eq!(quest_named("The Grotto")["is_challenge"], false);
    assert!(quest_named("The Grotto")["max_level"].is_null());
    let moving = quest_named("Dr. Rushmore's Mansion - Moving Targets - EPIC");
    assert_eq!(moving["is_challenge"], true);
    assert_eq!((&moving["level"], &moving["max_level"]), (&serde_json::json!(21), &serde_json::json!(25)));
    assert_eq!(moving["patron"]["name"], "House Cannith");
    assert_eq!(moving["pack"]["name"], "Secrets of the Artificers");
}

#[tokio::test]
async fn quests_carry_the_wiki_facts() {
    let (_, _, quests) = get_list_rows("/v1/quests").await;
    let quests = quests.as_array().unwrap();
    let quest_named = |name: &str| quests.iter().find(|q| q["name"] == name).unwrap_or_else(|| panic!("{name}"));
    let chronoscope = quest_named("The Chronoscope");
    assert_eq!(chronoscope["is_free_to_play"], false);
    assert_eq!(chronoscope["legendary_level"], 34);
    assert_eq!(chronoscope["zone"], "The Harbor");
    assert_eq!(chronoscope["bestowed_by"], "A harbor quest giver");
    assert_eq!(chronoscope["flagging"], "None; open to all.");
    let grotto = quest_named("The Grotto");
    assert_eq!(grotto["is_free_to_play"], true);
    assert!(grotto["legendary_level"].is_null() && grotto["zone"].is_null());
    assert_eq!(quest_named("Land of Lamordia")["is_free_to_play"], false);
    for quest in quests {
        assert!(quest.get("duration").is_none() && quest.get("xp").is_none(), "{quest}");
    }
}

#[tokio::test]
async fn quests_hide_whether_maetrim_or_the_wiki_supplied_them() {
    let (_, _, quests) = get_list_rows("/v1/quests").await;
    let quests = quests.as_array().unwrap();
    let quest_named = |name: &str| quests.iter().find(|q| q["name"] == name).unwrap_or_else(|| panic!("{name}"));
    let ghosts_of_perdition = quest_named("Ghosts of Perdition");
    assert_no_provenance(ghosts_of_perdition);
    assert_eq!(
        (&ghosts_of_perdition["pack"]["name"], &ghosts_of_perdition["level"]),
        (&serde_json::json!("Chill of Ravenloft"), &serde_json::json!(32))
    );
    assert_no_provenance(quest_named("The Grotto"));
    let (_, _, ghosts_of_perdition_detail) = get(&format!("/v1/quests/{}", ghosts_of_perdition["id"])).await;
    assert_eq!(ghosts_of_perdition_detail["name"], "Ghosts of Perdition");
    assert_no_provenance(&ghosts_of_perdition_detail);

    let (_, _, axe_matches) = get("/v1/items?q=oozing").await;
    let (_, _, axe) = get(&format!("/v1/items/{}", axe_matches["items"][0]["id"])).await;
    let axe_quests = axe["quests"].as_array().unwrap();
    assert_eq!(
        axe_quests.iter().map(|quest| quest["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Ghosts of Perdition", "The Grotto"]
    );
    axe_quests.iter().for_each(assert_no_provenance);

    let (_, _, version) = get("/v1/version").await;
    assert_eq!(version["counts"]["wiki_quests"], 1);
}

#[tokio::test]
async fn item_quests_carry_free_to_play() {
    let (_, _, list) = get("/v1/items?q=buckler+of+the+golden").await;
    let id = list["items"][0]["id"].as_i64().unwrap();
    let (_, _, buckler) = get(&format!("/v1/items/{id}")).await;
    let quest = &buckler["quests"][0];
    assert_eq!(quest["name"], "Book Burning");
    assert_eq!(quest["is_free_to_play"], false);
    assert!(quest.get("duration").is_none() && quest.get("xp").is_none() && quest.get("zone").is_none(), "{quest}");
}

#[tokio::test]
async fn feat_and_spell_filters_reject_unknown_values() {
    let mut pages = std::collections::BTreeMap::new();
    for resource in ["feats", "spells", "classes"] {
        let (status, _, page) = get(&format!("/v1/{resource}?limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page[resource].as_array().unwrap().len() as u64, page["total"].as_u64().unwrap());
        pages.insert(resource, page);
    }
    for (resource, parameter, source_resource, field) in [
        ("feats", "group", "feats", "groups"),
        ("feats", "acquire", "feats", "acquire"),
        ("spells", "school", "spells", "schools"),
        ("spells", "class", "classes", "name"),
        ("feats", "source", "", ""),
        ("effects", "kind", "", ""),
    ] {
        let accepted: std::collections::BTreeSet<String> = match parameter {
            "source" => ddo_model::enums::FeatSource::ALL.iter().map(|source| source.as_str().to_string()).collect(),
            "kind" => ["effect", "group", "stat"].into_iter().map(str::to_string).collect(),
            _ => pages[source_resource][source_resource]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|row| match (parameter, &row[field]) {
                    ("acquire" | "class", Value::String(value)) => vec![value.clone()],
                    ("group", Value::Array(values)) => {
                        values.iter().map(|value| value.as_str().unwrap().to_string()).collect()
                    }
                    ("school", schools) => {
                        serde_json::from_value::<Option<Vec<String>>>(schools.clone()).unwrap().unwrap_or_default()
                    }
                    (_, other) => panic!("{resource}.{field} is not a string vocabulary: {other}"),
                })
                .collect(),
        };
        assert!(!accepted.is_empty(), "{resource}.{parameter}");
        let (status, _, rejected) = get(&format!("/v1/{resource}?{parameter}=made-up")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{parameter}: {rejected}");
        assert_eq!(
            rejected["error"],
            format!(
                "unknown {parameter} \"made-up\"; accepted values: {}",
                accepted.iter().map(String::as_str).collect::<Vec<_>>().join(", ")
            )
        );
        for value in accepted {
            let query = serde_urlencoded::to_string([(parameter, value)]).unwrap();
            let (status, _, page) = get(&format!("/v1/{resource}?{query}")).await;
            assert_eq!(status, StatusCode::OK, "{query}: {page}");
        }
    }
}

#[tokio::test]
async fn sets_feats_races_classes_trees_spells() {
    let (_, _, sets) = get_list_rows("/v1/sets").await;
    let winter = sets.as_array().unwrap().iter().find(|s| s["name"] == "Eminence of Winter").unwrap();
    let (_, _, set) = get(&format!("/v1/sets/{}", winter["id"])).await;
    assert!(set["tiers"].as_array().unwrap().iter().all(|t| t["equipped_count"].as_i64().unwrap() >= 2));
    assert_eq!(set["items"][0]["name"], "Legendary Cloak of Winter");
    let two_piece_tier = set["tiers"].as_array().unwrap().iter().find(|t| t["equipped_count"] == 2).unwrap();
    assert_eq!(
        two_piece_tier["effects"][0]["bonuses"][0]["stat"]["name"], "Physical Resistance Rating",
        "tier {two_piece_tier}"
    );
    assert_eq!(two_piece_tier["effects"][0]["bonuses"][0]["value"], 30);
    let winter_augment_names: Vec<&str> =
        set["augments"].as_array().unwrap().iter().map(|augment| augment["name"].as_str().unwrap()).collect();
    assert_eq!(winter_augment_names, ["Test Gem of Oozing Resistance"], "the fixture wiki augment joins its set");
    assert_eq!(winter["augment_count"], 1);
    let silence = sets.as_array().unwrap().iter().find(|s| s["name"] == "Perfect Silence").unwrap();
    assert_eq!((&silence["item_count"], &silence["augment_count"]), (&serde_json::json!(0), &serde_json::json!(1)));
    let (_, _, set) = get(&format!("/v1/sets/{}", silence["id"])).await;
    let augment = &set["augments"][0];
    assert_eq!(
        (&augment["name"], &augment["min_level"]),
        (&serde_json::json!("Perfect Silence"), &serde_json::json!(30))
    );
    assert!(augment["id"].is_number());

    let (_, _, feats) = get("/v1/feats?source=race").await;
    assert_eq!(feats["total"], 7);
    let (_, _, feats) = get("/v1/feats?q=power+attack").await;
    let id = feats["feats"][0]["id"].as_i64().unwrap();
    let (_, _, feat) = get(&format!("/v1/feats/{id}")).await;
    assert_eq!(feat["groups"], serde_json::json!(["Standard", "Epic Feat"]));
    assert_eq!(feat["requirements"][0]["req_type"], "Ability");
    assert_eq!(feat["stances"][0]["name"], "Power Attack");
    assert_eq!(feat["modifiers"].as_array().unwrap().len(), 3);
    assert!(feat["modifiers"][0]["requirements"].as_array().unwrap().iter().any(|r| r["req_type"] == "Stance"));

    let (_, _, races) = get_list_rows("/v1/races").await;
    let dwarf = races.as_array().unwrap().iter().find(|r| r["name"] == "Dwarf").unwrap();
    let (_, _, race) = get(&format!("/v1/races/{}", dwarf["id"])).await;
    let modifier_stats = race["ability_modifiers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|modifier| modifier["stat"]["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(modifier_stats, ["Constitution", "Charisma"]);
    assert_eq!(race["granted_feats"].as_array().unwrap().len(), 5);

    let bladeforged = races.as_array().unwrap().iter().find(|row| row["name"] == "Bladeforged").unwrap();
    let (_, _, bladeforged) = get(&format!("/v1/races/{}", bladeforged["id"])).await;
    let bladeforged_stats = bladeforged["ability_modifiers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|modifier| modifier["stat"]["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(bladeforged_stats, ["Dexterity", "Constitution", "Wisdom"]);

    let (_, _, classes) = get_list_rows("/v1/classes").await;
    let paladin = classes.as_array().unwrap().iter().find(|c| c["name"] == "Paladin").unwrap();
    let (_, _, class) = get(&format!("/v1/classes/{}", paladin["id"])).await;
    assert_eq!(class["fortitude"], "good");
    assert_eq!(class["spell_slots"]["20"], serde_json::json!([4, 4, 4, 4]));
    assert!(class["spells"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["name"] == "Cure Light Wounds" && s["id"].is_number() && s["slug"].is_string()));

    let (_, _, enhancement_trees) = get_list_rows("/v1/enhancement-trees").await;
    let aasimar = enhancement_trees.as_array().unwrap().iter().find(|t| t["name"] == "Aasimar").unwrap();
    assert_eq!(aasimar["kind"], "racial");
    let (_, _, enhancement_tree) = get(&format!("/v1/enhancement-trees/{}", aasimar["id"])).await;
    let enhancements = enhancement_tree["enhancements"].as_array().unwrap();
    assert_eq!(enhancements.len(), 21);
    let selector = enhancements.iter().find(|e| e["internal_name"] == "AasimarCore2").unwrap();
    assert_eq!(selector["selections"].as_array().unwrap().len(), 3);
    assert_eq!(selector["requirements"].as_array().unwrap().len(), 2);

    let kensei = enhancement_trees.as_array().unwrap().iter().find(|t| t["name"] == "Kensei").unwrap();
    let (_, _, enhancement_tree) = get(&format!("/v1/enhancement-trees/{}", kensei["id"])).await;
    let enhancements = enhancement_tree["enhancements"].as_array().unwrap();
    let surge = enhancements.iter().find(|e| e["internal_name"] == "KenseiCore4").unwrap();
    assert_eq!(
        (&surge["cooldown_seconds"], &surge["duration_seconds"]),
        (&serde_json::json!(60), &serde_json::json!(60))
    );
    assert_eq!(surge["follow_on_modifiers"][1]["effect_type"], "BonusDamage");
    assert_eq!(surge["modifiers"].as_array().unwrap().len(), 3);
    let boost = enhancements.iter().find(|e| e["internal_name"] == "KenseiActionBoostI").unwrap();
    assert!(boost["cooldown_seconds"].is_null());
    assert_eq!(boost["follow_on_modifiers"], serde_json::json!([]));
    let haste = &boost["selections"][1];
    assert_eq!(
        (&haste["cooldown_seconds"], &haste["duration_seconds"]),
        (&serde_json::json!(30), &serde_json::json!(20))
    );
    assert_eq!(haste["follow_on_modifiers"][0]["amounts"], serde_json::json!([10, 20, 30]));

    let (_, _, spells) = get("/v1/spells?q=static").await;
    let id = spells["spells"][0]["id"].as_i64().unwrap();
    let (_, _, spell) = get(&format!("/v1/spells/{id}")).await;
    assert_eq!(spell["damage"][0]["base_dice_sides"], 6);
    assert_eq!(spell["dcs"][0]["dc_versus"], "Reflex");
    assert!(spell["metamagics"].as_array().unwrap().len() >= 7);
}

#[tokio::test]
async fn dump_and_openapi() {
    let response = app(fixture_state())
        .oneshot(axum::http::request::Builder::new().method("GET").uri("/v1/dump.sqlite").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers().get(header::CONTENT_TYPE).unwrap(), "application/vnd.sqlite3");
    let dump_bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(dump_bytes.starts_with(b"SQLite format 3\0"));

    let (status, _, spec) = get("/v1/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    let paths = spec["paths"].as_object().unwrap();
    for path in [
        "/v1/version",
        "/v1/items",
        "/v1/items/{slug}",
        "/v1/feats/{slug}",
        "/v1/enhancement-trees/{slug}",
        "/v1/dump.sqlite",
    ] {
        assert!(paths.contains_key(path), "missing {path}");
    }
    let response = app(fixture_state())
        .oneshot(axum::http::request::Builder::new().method("GET").uri("/v1/docs").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn icons_are_served_when_configured() {
    let icons_dir = std::env::temp_dir().join(format!("ddo-api-icons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&icons_dir);
    common::copy_files(&fixture_data_dir().join("icons"), &icons_dir);
    let fixture_state_with_icons = || fixture_state().with_icons_dir(&icons_dir);
    let response = app(fixture_state_with_icons())
        .oneshot(
            axum::http::request::Builder::new()
                .method("GET")
                .uri("/icons/items/Quarterstaff_6a.png")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers().get(header::CONTENT_TYPE).unwrap(), "image/png");
    assert!(response.headers().get(header::ETAG).is_some());
    let response = app(fixture_state_with_icons())
        .oneshot(
            axum::http::request::Builder::new().method("GET").uri("/icons/items/Nope.png").body(Body::empty()).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = app(fixture_state())
        .oneshot(
            axum::http::request::Builder::new()
                .method("GET")
                .uri("/icons/items/Quarterstaff_6a.png")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND, "no icons directory, no route");
    let _ = std::fs::remove_dir_all(&icons_dir);
}

#[tokio::test]
async fn openapi_describes_every_operation_parameter_and_tag() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let spec_info = &spec["info"];
    assert!(spec_info["description"].as_str().is_some_and(|d| d.len() > 200), "info.description is thin");

    for tag in spec["tags"].as_array().expect("tags") {
        let name = tag["name"].as_str().unwrap();
        assert!(tag["description"].as_str().is_some_and(|d| d.len() > 20), "tag {name} needs a real description");
    }

    let mut checked_operation_count = 0;
    for (path, path_item) in spec["paths"].as_object().expect("paths") {
        for (method, operation) in path_item.as_object().unwrap() {
            let operation_label = format!("{} {path}", method.to_uppercase());
            let summary = operation["summary"].as_str().unwrap_or("");
            assert!((8..=60).contains(&summary.len()), "{operation_label}: summary {summary:?} must be a short title");
            assert!(!summary.ends_with('.'), "{operation_label}: summary is a title, not a sentence");
            let description = operation["description"].as_str().unwrap_or("");
            assert!(
                (35..=180).contains(&description.len()),
                "{operation_label}: description {description:?} must name the response in at most two sentences"
            );
            assert!(
                description.split(". ").count() <= 2,
                "{operation_label}: route details belong in schemas and the Introduction: {description:?}"
            );
            for param in operation["parameters"].as_array().into_iter().flatten() {
                let name = param["name"].as_str().unwrap();
                assert!(
                    param["description"].as_str().is_some_and(|d| d.len() >= 15),
                    "{operation_label}: parameter {name} needs a description"
                );
                if name != "sort" {
                    assert!(
                        param["description"].as_str().unwrap().split_whitespace().count() <= 35,
                        "{operation_label}: parameter {name} should be one concise sentence"
                    );
                }
            }
            for (status, response) in operation["responses"].as_object().unwrap() {
                assert!(
                    response["description"].as_str().is_some_and(|d| d.len() >= 10),
                    "{operation_label}: response {status} needs a description"
                );
            }
            checked_operation_count += 1;
        }
    }
    assert!(checked_operation_count >= 25, "only {checked_operation_count} operations in the spec");
}

fn shape_of(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), shape_of(v))).collect()),
        Value::Array(items) => Value::Array(items.iter().take(1).map(shape_of).collect()),
        Value::Null => Value::Null,
        other => Value::String(
            match other {
                Value::Bool(_) => "bool",
                Value::Number(_) => "number",
                _ => "string",
            }
            .into(),
        ),
    }
}

fn schema_property<'a>(
    schema: &'a Value,
    field: &str,
    schemas: &'a serde_json::Map<String, Value>,
) -> Option<&'a Value> {
    let schema = resolved_schema(schema, schemas);
    schema["properties"].get(field).or_else(|| {
        ["allOf", "oneOf", "anyOf"]
            .iter()
            .find_map(|key| schema[*key].as_array()?.iter().find_map(|part| schema_property(part, field, schemas)))
    })
}

fn resolved_schema<'a>(schema: &'a Value, schemas: &'a serde_json::Map<String, Value>) -> &'a Value {
    schema["$ref"].as_str().map_or(schema, |reference| {
        resolved_schema(&schemas[reference.strip_prefix("#/components/schemas/").unwrap()], schemas)
    })
}

fn array_item_schema<'a>(schema: &'a Value, schemas: &'a serde_json::Map<String, Value>) -> Option<&'a Value> {
    let schema = resolved_schema(schema, schemas);
    schema.get("items").or_else(|| {
        ["allOf", "oneOf", "anyOf"]
            .iter()
            .find_map(|key| schema[*key].as_array()?.iter().find_map(|part| array_item_schema(part, schemas)))
    })
}

fn is_kind_union(schema: &Value, schemas: &serde_json::Map<String, Value>) -> bool {
    let schema = resolved_schema(schema, schemas);
    ["oneOf", "anyOf"].iter().any(|key| {
        schema[*key].as_array().is_some_and(|parts| {
            !parts.is_empty() && parts.iter().all(|part| schema_property(part, "kind", schemas).is_some())
        })
    })
}

fn assert_example_shape(
    location: &str,
    example: &Value,
    real: &Value,
    schema: &Value,
    schemas: &serde_json::Map<String, Value>,
) {
    match (example, real) {
        (Value::Object(expected), Value::Object(actual)) => {
            assert_eq!(
                expected.keys().collect::<Vec<_>>(),
                actual.keys().collect::<Vec<_>>(),
                "{location}: example keys differ from a real response"
            );
            for (key, value) in expected {
                assert_example_shape(
                    &format!("{location}.{key}"),
                    value,
                    &actual[key],
                    schema_property(schema, key, schemas).unwrap_or(&Value::Null),
                    schemas,
                );
            }
        }
        (Value::Array(expected), Value::Array(actual)) => {
            let item_schema = array_item_schema(schema, schemas).unwrap_or(&Value::Null);
            let tagged = is_kind_union(item_schema, schemas);
            for (position, value) in expected.iter().enumerate() {
                let counterpart = if tagged {
                    Some(actual.iter().find(|row| row["kind"] == value["kind"]).unwrap_or_else(|| {
                        panic!("{location}[{position}]: example kind {} has no real counterpart", value["kind"])
                    }))
                } else {
                    actual.first()
                };
                if let Some(counterpart) = counterpart {
                    assert_example_shape(&format!("{location}[{position}]"), value, counterpart, item_schema, schemas);
                }
            }
        }
        (Value::Null, _) | (_, Value::Null) => {}
        (example, real) => {
            assert_eq!(shape_of(example), shape_of(real), "{location}: example value type differs from a real response")
        }
    }
}

async fn sample_response_for(
    path: &str,
    example: &Value,
    _schema: &Value,
    _schemas: &serde_json::Map<String, Value>,
) -> Value {
    if ddo_api::request_paths::NestedCollection::for_route(path).unwrap().is_some() {
        let address = ddo_api::request_paths::example_request_path(&app(fixture_state()), path).await.unwrap();
        return get(&address).await.2;
    }
    if let Some(list_path) = path.strip_suffix("/{slug}") {
        let (_, _, list_response) = get_list_rows(list_path).await;
        let list_rows = list_response
            .as_array()
            .cloned()
            .or_else(|| list_response.as_object().and_then(|o| o.values().find_map(|v| v.as_array().cloned())));
        let slug = list_rows
            .and_then(|rows| {
                rows.into_iter()
                    .find(|row| {
                        (path != "/v1/effects/{slug}" || row["kind"] == example["kind"])
                            && (path != "/v1/items/{slug}" || row["category"] == example["category"])
                    })
                    .and_then(|row| row["slug"].as_str().map(str::to_string))
            })
            .expect("a row to sample");
        get(&format!("{list_path}/{slug}")).await.2
    } else {
        get(path).await.2
    }
}

#[tokio::test]
async fn openapi_carries_a_real_example_for_every_json_response() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let mut checked_response_count = 0;
    for (path, path_item) in spec["paths"].as_object().expect("paths") {
        let Some(content) = path_item["get"]["responses"]["200"]["content"]["application/json"].as_object() else {
            continue;
        };
        if let Some(examples) = content.get("examples").and_then(Value::as_object) {
            assert!(!examples.is_empty(), "GET {path}: 200 response has no examples");
            for (name, named_example) in examples {
                let example = &named_example["value"];
                assert!(!example.is_null(), "GET {path}: {name} has no value");
                let real_response =
                    if matches!(path.as_str(), "/v1/items" | "/v1/effects" | "/v1/sets") && name == "full" {
                        get(&format!("{path}?view=full&limit=2")).await.2
                    } else {
                        sample_response_for(
                            path,
                            example,
                            &content["schema"],
                            spec["components"]["schemas"].as_object().unwrap(),
                        )
                        .await
                    };
                assert_example_shape(
                    &format!("GET {path} ({name})"),
                    example,
                    &real_response,
                    &content["schema"],
                    spec["components"]["schemas"].as_object().unwrap(),
                );
            }
        } else {
            let example = content.get("example").unwrap_or(&Value::Null);
            assert!(!example.is_null(), "GET {path}: 200 response has no example");
            let real_response = sample_response_for(
                path,
                example,
                &content["schema"],
                spec["components"]["schemas"].as_object().unwrap(),
            )
            .await;
            assert_example_shape(
                &format!("GET {path}"),
                example,
                &real_response,
                &content["schema"],
                spec["components"]["schemas"].as_object().unwrap(),
            );
        }
        checked_response_count += 1;
    }
    assert!(checked_response_count >= 25, "only {checked_response_count} JSON responses carry examples");
}

#[tokio::test]
async fn item_page_examples_show_summary_and_full_views() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let examples = &spec["paths"]["/v1/items"]["get"]["responses"]["200"]["content"]["application/json"]["examples"];
    let summary = &examples["summary"]["value"];
    let full = &examples["full"]["value"];
    assert!(summary["items"].as_array().is_some_and(|rows| !rows.is_empty()));
    assert!(full["items"].as_array().is_some_and(|rows| !rows.is_empty() && rows.len() <= 2));
    assert!(summary["items"][0].get("effects").is_none());
    assert!(full["items"][0].get("effects").is_some());
    assert!(examples.get("summary").is_some() && examples.get("full").is_some());
}

#[tokio::test]
async fn item_detail_examples_show_weapon_abilities() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let examples =
        &spec["paths"]["/v1/items/{slug}"]["get"]["responses"]["200"]["content"]["application/json"]["examples"];
    let weapon = &examples["weapon"]["value"]["weapon"];
    for field in ["attack_abilities", "damage_abilities"] {
        assert!(
            weapon[field].as_array().is_some_and(|abilities| abilities.len() >= 2),
            "weapon example lacks multiple {field}"
        );
    }
    assert!(examples["jewelry"]["value"].is_object(), "keep the jewelry detail example");
    assert!(examples["jewelry"]["value"]["weapon"].is_null());
    let real = sample_response_for(
        "/v1/items/{slug}",
        &examples["weapon"]["value"],
        &spec["paths"]["/v1/items/{slug}"]["get"]["responses"]["200"]["content"]["application/json"]["schema"],
        spec["components"]["schemas"].as_object().unwrap(),
    )
    .await;
    assert!(real["weapon"].is_object(), "compare the weapon example with a fixture weapon");
    assert_example_shape(
        "weapon example",
        weapon,
        &real["weapon"],
        &Value::Null,
        spec["components"]["schemas"].as_object().unwrap(),
    );
}

#[tokio::test]
async fn typed_response_schemas_resolve_every_reference_and_describe_fields() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    assert!(schemas.len() > 100, "nested response bodies should expose field trees");
    fn inspect(value: &Value, schemas: &serde_json::Map<String, Value>) {
        match value {
            Value::Object(object) => {
                if object.get("type").and_then(Value::as_str) == Some("object") {
                    assert!(
                        object.contains_key("properties") || object.contains_key("additionalProperties"),
                        "untyped object schema"
                    );
                }
                if object.get("type").and_then(Value::as_str) == Some("array") {
                    assert!(object.contains_key("items"), "untyped array schema");
                }
                if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                    let name = reference.strip_prefix("#/components/schemas/").expect("local schema reference");
                    assert!(schemas.contains_key(name), "unresolved {reference}");
                }
                for field in object.values() {
                    inspect(field, schemas);
                }
            }
            Value::Array(values) => {
                for field in values {
                    inspect(field, schemas);
                }
            }
            _ => {}
        }
    }
    inspect(&spec["paths"], schemas);
    inspect(&spec["components"], schemas);
    for (name, schema) in schemas {
        if let Some(fields) = schema["properties"].as_object() {
            for (field_name, field) in fields {
                if let Some(description) = field["description"].as_str() {
                    assert!(!description.contains("for this record"), "{name}.{field_name} has a filler description");
                    assert!(!description.trim().is_empty(), "{name}.{field_name} has an empty description");
                }
            }
        }
    }
}

#[tokio::test]
async fn every_json_route_response_matches_its_openapi_schema() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let mut checked_routes = 0;
    let mut violations = Vec::new();
    for (path, route) in spec["paths"].as_object().unwrap() {
        let Some(schema) = route["get"]["responses"]["200"]["content"]["application/json"].get("schema") else {
            continue;
        };
        if let Some(collection) = ddo_api::request_paths::NestedCollection::for_route(path).unwrap() {
            let requests = collection.enumerate(|path| async move { Ok(get(&path).await.2) }).await.unwrap();
            for request in requests {
                if let Err(error) =
                    response_matches_schema(&get(&format!("{request}?limit=10000")).await.2, schema, schemas, &request)
                {
                    violations.push(error);
                }
            }
        } else if let Some(list_path) = path.strip_suffix("/{slug}") {
            let (_, _, rows) = get_list_rows(list_path).await;
            let rows = rows.as_array().expect("detail list rows");
            let matching_rows: Vec<&Value> =
                rows.iter().filter(|row| list_path != "/v1/effects" || row["kind"] == "effect").collect();
            for index in [0, matching_rows.len() / 2, matching_rows.len().saturating_sub(1)] {
                let slug = matching_rows[index]["slug"].as_str().expect("detail slug");
                let response = get(&format!("{list_path}/{slug}")).await.2;
                if let Err(error) = response_matches_schema(&response, schema, schemas, path) {
                    violations.push(error);
                }
            }
        } else {
            let query = if route["get"]["parameters"].as_array().into_iter().flatten().any(|p| p["name"] == "limit") {
                "?limit=10000"
            } else {
                ""
            };
            let response = get(&format!("{path}{query}")).await.2;
            if let Err(error) = response_matches_schema(&response, schema, schemas, path) {
                violations.push(error);
            }
        }
        checked_routes += 1;
    }
    assert!(checked_routes >= 40, "only {checked_routes} JSON routes checked");
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[tokio::test]
async fn documentation_tags_follow_reader_tasks() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let names: Vec<&str> = spec["tags"].as_array().unwrap().iter().map(|tag| tag["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "meta",
            "search",
            "items",
            "augments",
            "bonuses",
            "sets",
            "crafting",
            "quests",
            "sources",
            "spells",
            "feats",
            "enhancements",
            "classes",
            "races",
            "stances",
            "buffs",
            "bulk"
        ]
    );
}

#[tokio::test]
async fn every_entity_reference_declares_its_kinds() {
    fn check(schema: &Value, path: &str, kinds: &Value) {
        let kinds = schema.get("x-entity-kinds").unwrap_or(kinds);
        if schema["$ref"] == "#/components/schemas/EntityReference" {
            let kinds: Vec<ddo_model::enums::EntityKind> =
                serde_json::from_value(kinds.clone()).unwrap_or_else(|_| panic!("missing or invalid kinds at {path}"));
            assert!(!kinds.is_empty(), "{path}");
        }
        if let Some(fields) = schema.as_object() {
            for (key, child) in fields {
                check(child, &format!("{path}.{key}"), kinds);
            }
        }
        for child in schema.as_array().into_iter().flatten() {
            check(child, path, kinds);
        }
    }
    let (_, _, spec) = get("/v1/openapi.json").await;
    check(&spec["components"]["schemas"], "schemas", &Value::Null);
    check(&spec["paths"], "paths", &Value::Null);
}

#[tokio::test]
async fn crafting_references_share_the_entity_reference_schema() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let reference = |kind: &str| serde_json::json!({"allOf":[{"$ref":"#/components/schemas/EntityReference"}],"x-entity-kinds":[kind]});
    for owner in ["AugmentFields", "AugmentsDetailResponse"] {
        let sets = schema_property(&schemas[owner], "sets", schemas).expect("augment sets");
        assert_eq!(sets["items"], reference("sets"), "{owner}.sets");
        assert!(schema_property(&schemas[owner], "set_bonus", schemas).is_none(), "{owner}");
    }
    let items = schema_property(&schemas["CraftingSystemsDetailResponseRecipesEntry"], "items", schemas).unwrap();
    assert_eq!(items["items"], reference("items"), "recipes[].items[] must use EntityReference");
    for (owner, field, nullable) in [
        ("SocketResponse", "crafting_system", true),
        ("AugmentSlotTypesPageResponseAugmentSlotTypesEntry", "crafting_system", true),
        ("ItemCraftingSlot", "crafting_system", true),
        ("SocketCandidatesResponse", "crafting_system", true),
        ("SocketCraftingRecipeGroup", "crafting_system", false),
        ("CraftingSetOptionResponse", "set", false),
    ] {
        let property = schema_property(&schemas[owner], field, schemas).unwrap();
        let reference = reference(if field == "set" { "socket-option-sets" } else { "crafting-systems" });
        if nullable {
            let variants = property["oneOf"].as_array().expect("nullable reference");
            assert_eq!(variants.len(), 2, "{owner}.{field}");
            assert!(variants.contains(&reference), "{owner}.{field} must use EntityReference");
            assert!(variants.contains(&serde_json::json!({"type":"null"})), "{owner}.{field} must allow null");
        } else {
            assert_eq!(property, &reference, "{owner}.{field}");
        }
    }
    let augments = schema_property(&schemas["CraftingSystemsDetailResponseRecipesEntry"], "augments", schemas).unwrap();
    let augment = resolved_schema(&augments["items"], schemas);
    let parts = augment["allOf"].as_array().expect("augment output extends EntityReference");
    assert_eq!(parts.iter().filter(|part| **part == reference("augments")).count(), 1);
    let added = parts.iter().find_map(|part| part.get("properties")).unwrap();
    assert_eq!(keys_of(added), ["min_level"]);
    assert_eq!(keys_of(&schemas["EntityReference"]["properties"]), ["id", "name", "slug"]);
    assert_eq!(schemas["EntityReference"]["required"], serde_json::json!(["id", "slug", "name"]));
    for (owner, fields) in [
        ("SocketCraftingRecipeGroup", &["system", "system_id", "system_slug"][..]),
        ("CraftingSetOptionResponse", &["set_id", "set_slug"][..]),
        ("ItemRandomEffect", &["reason"][..]),
    ] {
        for field in fields {
            assert!(schema_property(&schemas[owner], field, schemas).is_none(), "retired {owner}.{field}");
        }
    }
    assert!(schema_property(&schemas["ItemRandomEffect"], "not_crafting_reason", schemas).is_some());
}

#[tokio::test]
async fn loot_source_schemas_share_required_nullable_references() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = &spec["components"]["schemas"];
    for owner_schema in ["ItemsDetailResponse", "AugmentsDetailResponse"] {
        assert_eq!(schemas[owner_schema]["properties"]["sources"]["items"]["$ref"], "#/components/schemas/LootSource");
    }
    let source_schema = &schemas["LootSource"];
    assert!(source_schema["description"].as_str().unwrap().contains("no identity of its own"));
    for field in ["id", "slug", "loot_label"] {
        assert!(source_schema["required"].as_array().unwrap().iter().any(|required| required == field));
        assert!(source_schema["properties"][field]["type"].as_array().unwrap().iter().any(|kind| kind == "null"));
    }
}

#[tokio::test]
async fn every_cost_line_uses_the_shared_reference_shape() {
    type AcceptedReferences = std::collections::BTreeMap<(String, i64), (String, String)>;
    fn inspect(
        value: &Value,
        path: &str,
        kinds: &mut std::collections::BTreeSet<String>,
        references: &AcceptedReferences,
    ) {
        match value {
            Value::Object(fields) => {
                for removed in ["from_step", "cost_from_step", "crafting_steps"] {
                    assert!(!fields.contains_key(removed), "{path} still serves {removed}");
                }
                if fields.contains_key("option") && fields.contains_key("cost") {
                    assert!(fields.contains_key("recipe_group"), "{path} lacks recipe_group");
                    assert!(!fields.contains_key("step"), "{path} still serves step");
                }
                if fields.contains_key("stations") || fields.contains_key("option_sets") {
                    assert!(fields.contains_key("recipe_groups"), "{path} lacks recipe_groups");
                    assert!(!fields.contains_key("steps"), "{path} still serves steps");
                }
                if let Some(groups) = fields.get("recipe_groups").and_then(Value::as_array) {
                    for group in groups {
                        assert!(group.get("costs").is_none(), "{path}.recipe_groups still serves costs");
                    }
                }
                for (field, child) in fields {
                    if matches!(field.as_str(), "cost" | "price") {
                        if let Some(lines) = child.as_array() {
                            for line in lines {
                                let kind = line["kind"].as_str().unwrap_or_else(|| panic!("{path}.{field}: {line}"));
                                assert!(
                                    ddo_model::enums::CostLineKind::ALL.iter().any(|known| known.as_str() == kind),
                                    "{path}.{field}: {line}"
                                );
                                assert!(
                                    line["name"].as_str().is_some_and(|name| !name.is_empty()),
                                    "{path}.{field}: {line}"
                                );
                                assert!(
                                    line["slug"].as_str().is_some_and(|slug| !slug.is_empty()),
                                    "{path}.{field}: {line}"
                                );
                                assert!(line["id"].is_i64(), "{path}.{field}: {line}");
                                let identity = references
                                    .get(&(kind.to_string(), line["id"].as_i64().unwrap()))
                                    .unwrap_or_else(|| panic!("{path}.{field}: missing reference {line}"));
                                assert_eq!(
                                    (line["name"].as_str().unwrap(), line["slug"].as_str().unwrap()),
                                    (identity.0.as_str(), identity.1.as_str()),
                                    "{path}.{field}: {line}"
                                );
                                assert!(
                                    line["quantity"].as_i64().is_some_and(|quantity| quantity > 0),
                                    "{path}.{field}: {line}"
                                );
                                let mut expected = vec!["id", "kind", "name", "quantity", "slug"];
                                if field == "cost" {
                                    expected.push("tier");
                                }
                                expected.sort_unstable();
                                assert_eq!(keys_of(line), expected, "{path}.{field}");
                                kinds.insert(kind.to_string());
                            }
                        }
                    }
                    inspect(child, &format!("{path}.{field}"), kinds, references);
                }
            }
            Value::Array(rows) => {
                for (position, row) in rows.iter().enumerate() {
                    inspect(row, &format!("{path}[{position}]"), kinds, references);
                }
            }
            _ => {}
        }
    }
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let mut references = AcceptedReferences::new();
    for kind in ddo_model::enums::CostLineKind::ALL {
        let mut query = db.prepare(&format!("SELECT id,name,slug FROM {}", kind.table_name())).unwrap();
        for row in query
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))
            .unwrap()
        {
            let (id, name, slug) = row.unwrap();
            references.insert((kind.as_str().to_string(), id), (name, slug));
        }
    }
    let (_, _, spec) = get("/v1/openapi.json").await;
    let mut kinds = std::collections::BTreeSet::new();
    for (path, route) in spec["paths"].as_object().unwrap() {
        if route["get"]["responses"]["200"]["content"]["application/json"].get("schema").is_none() {
            continue;
        }
        if let Some(collection) = ddo_api::request_paths::NestedCollection::for_route(path).unwrap() {
            let requests = collection.enumerate(|path| async move { Ok(get(&path).await.2) }).await.unwrap();
            for request in requests {
                inspect(&get(&format!("{request}?limit=10000")).await.2, &request, &mut kinds, &references);
            }
        } else if let Some(list_path) = path.strip_suffix("/{slug}") {
            let (_, _, rows) = get_list_rows(list_path).await;
            for row in rows.as_array().unwrap() {
                let response = get(&format!("{list_path}/{}", row["slug"].as_str().unwrap())).await.2;
                inspect(&response, path, &mut kinds, &references);
            }
        } else {
            inspect(&get(&format!("{path}?limit=10000")).await.2, path, &mut kinds, &references);
        }
    }
    let (_, _, page) = get("/v1/items?view=full&limit=10000").await;
    inspect(&page, "items full view", &mut kinds, &references);
    assert_eq!(kinds, ddo_model::enums::CostLineKind::ALL.iter().map(|kind| kind.as_str().to_string()).collect());
}

#[tokio::test]
async fn cost_definitions_describe_fixture_lists_and_rules_once() {
    let (_, _, system) = get("/v1/crafting-systems/test-upgrade-altar").await;
    let rules = system["item_rules"].as_array().expect("rule definitions");
    assert_eq!(rules.len(), 1);
    let rule = &rules[0];
    assert_eq!(rule["name"], "Fixture Attuned Weapons");
    assert_eq!(rule["requirement"], "Attuned");
    assert_eq!(
        rule["alternatives"],
        serde_json::json!([
            {"conditions":[{"fact":"category","values":["Weapon"]}]},
            {"conditions":[{"fact":"item_type","values":["Orb"]}]}
        ])
    );
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let non_legacy_matches: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM items WHERE NOT is_legacy AND (item_category='Weapon' OR item_type='Orb')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rule["item_count"], non_legacy_matches);
    let line = system["recipes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|recipe| recipe["cost"].as_array().unwrap())
        .find(|line| line["kind"] == "item_rule")
        .unwrap();
    for field in ["id", "slug", "name"] {
        assert_eq!(line[field], rule[field]);
    }
    assert_eq!(system["item_lists"], serde_json::json!([]));
    let (_, _, thunder) = get("/v1/crafting-systems/thunder-forged").await;
    let (_, _, vendor) = get("/v1/vendors/morten-edgewright").await;
    assert_eq!(thunder["item_lists"], vendor["item_lists"]);
    let lists = vendor["item_lists"].as_array().expect("list definitions");
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0]["name"], "Fixture Trade Items");
    let members = lists[0]["items"].as_array().unwrap();
    assert_eq!(
        members.iter().map(|item| item["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Ethereal Great Crossbow", "Acrobat's Ring"]
    );
    for member in members {
        let (status, _, item) = get(&format!("/v1/items/{}", member["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK);
        for field in ["id", "slug", "name"] {
            assert_eq!(member[field], item[field]);
        }
    }
    assert_eq!(vendor["item_rules"], system["item_rules"]);
}

fn cost_definition_fixture_path(test_name: &str, additional: usize) -> PathBuf {
    fixture_db_path_with_data_edits(test_name, |root| {
        let system_path = input_file(root, "packs/shared/crafting/test-upgrade-altar/crafting.toml");
        let item_path = input_file(root, "packs/shared/gear/alabaster-of-the-twelve.toml");
        let mut system = std::fs::read_to_string(&system_path).unwrap();
        let mut item = std::fs::read_to_string(&item_path).unwrap();
        let members = ["Acrobat's Ring", "Ethereal Great Crossbow", "Allegiance (historic)"];
        let rules = [
            "requirement = \"Unbound\"\n[[alternative]]\ncategory = [\"Weapon\"]\n[[alternative]]\nitem_type = [\"Orb\"]\n",
            "[[alternative]]\n",
            "requirement = \"Attuned\"\n[[alternative]]\nequipment_slot = [\"Goggles\", \"Ring\", \"Trinket\", \"Head\", \"Wrists\"]\n",
        ];
        for index in 0..additional {
            let list_path = root.join(format!("packs/shared/item-lists/detail-choices-{index}.toml"));
            let rule_path = root.join(format!("packs/shared/item-rules/detail-rule-{index}.toml"));
            std::fs::create_dir_all(rule_path.parent().unwrap()).unwrap();
            std::fs::write(
                list_path,
                format!("name = \"Detail Choices {index}\"\n[[item]]\nname = \"{}\"\n", members[index]),
            )
            .unwrap();
            std::fs::write(rule_path, format!("name = \"Detail Rule {index}\"\n{}", rules[index])).unwrap();
            system.push_str(&format!("\n[[recipe]]\noption = \"Definition choice {index}\"\ntier = \"any\"\n[[recipe.ingredient]]\nitem_list = \"Detail Choices {index}\"\nquantity = 1\n[[recipe.ingredient]]\nitem_rule = \"Detail Rule {index}\"\nquantity = 1\n"));
            item.push_str(&format!("\n[[source.price]]\nitem_list = \"Detail Choices {index}\"\nquantity = 1\n[[source.price]]\nitem_rule = \"Detail Rule {index}\"\nquantity = 1\n"));
        }
        system.push_str("\n[[recipe_group]]\nname = \"Definition costs\"\n[[recipe_group.cost]]\ntier = \"any\"\nitem_list = \"Detail Choices 0\"\nquantity = 1\n[[recipe_group.cost]]\ntier = \"any\"\nitem_rule = \"Detail Rule 0\"\nquantity = 1\n");
        system.push_str(
            "\n[[recipe]]\noption=\"Use definition costs\"\nrecipe_group=\"Definition costs\"\ntier=\"any\"\n",
        );
        std::fs::write(system_path, system).unwrap();
        std::fs::write(item_path, item).unwrap();
    })
}

async fn cost_definition_query_counts(
    route: &str,
    counter: &'static AtomicUsize,
    trace: fn(TraceEvent<'_>),
) -> Vec<usize> {
    let mut counts = Vec::new();
    for additional in [1, 3] {
        let path =
            cost_definition_fixture_path(&format!("definitions-{}-{additional}", route.replace('/', "-")), additional);
        let state = AppState::open(&path).unwrap();
        state
            .read_db(move |db| {
                db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
                Ok(())
            })
            .await
            .unwrap();
        counter.store(0, Ordering::SeqCst);
        let (status, _, detail) = get_from(state, route).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        counts.push(counter.load(Ordering::SeqCst));
        for collection in ["item_lists", "item_rules"] {
            let definitions = detail[collection].as_array().expect("definitions array");
            assert_eq!(
                definitions.iter().filter(|record| record["name"].as_str().unwrap().starts_with("Detail ")).count(),
                additional
            );
            let ids = definitions
                .iter()
                .map(|record| record["id"].as_i64().unwrap())
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(ids.len(), definitions.len());
        }
        if additional == 3 {
            let rules = detail["item_rules"].as_array().unwrap();
            let all_items = rules.iter().find(|rule| rule["name"] == "Detail Rule 1").unwrap();
            assert!(all_items["requirement"].is_null());
            assert_eq!(all_items["alternatives"], serde_json::json!([{"conditions":[]}]));
            let db = rusqlite::Connection::open(path).unwrap();
            let non_legacy_count: i64 =
                db.query_row("SELECT COUNT(*) FROM items WHERE NOT is_legacy", [], |row| row.get(0)).unwrap();
            assert_eq!(all_items["item_count"], non_legacy_count);
            let slots_rule = rules.iter().find(|rule| rule["name"] == "Detail Rule 2").unwrap();
            assert_eq!(
                slots_rule["alternatives"],
                serde_json::json!([{"conditions":[{"fact":"equipment_slot","values":["Goggles","Ring","Trinket","Head","Wrists"]}]}])
            );
            let legacy_list = detail["item_lists"]
                .as_array()
                .unwrap()
                .iter()
                .find(|list| list["name"] == "Detail Choices 2")
                .unwrap();
            assert_eq!(legacy_list["items"][0]["name"], "Allegiance (historic)");
        }
    }
    println!("{route}: {counts:?}");
    counts
}

#[tokio::test]
async fn cost_definitions_on_crafting_details_use_fixed_query_counts() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let counts = cost_definition_query_counts("/v1/crafting-systems/test-upgrade-altar", &COUNT, |event| {
        if let TraceEvent::Stmt(_, _) = event {
            COUNT.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await;
    assert_eq!(counts[0], counts[1]);
}

#[tokio::test]
async fn cost_definitions_on_vendor_details_use_fixed_query_counts() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let counts = cost_definition_query_counts("/v1/vendors/morten-edgewright", &COUNT, |event| {
        if let TraceEvent::Stmt(_, _) = event {
            COUNT.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await;
    assert_eq!(counts[0], counts[1]);
}

#[tokio::test]
async fn cost_definitions_share_schemas_on_both_details() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = &spec["components"]["schemas"];
    for field in ["item_lists", "item_rules"] {
        let crafting = &schemas["CraftingSystemsDetailResponse"]["properties"][field];
        assert!(crafting.is_object(), "{field}");
        assert_eq!(crafting, &schemas["VendorsDetailResponse"]["properties"][field]);
        for owner in ["CraftingSystemsDetailResponse", "VendorsDetailResponse"] {
            assert!(schemas[owner]["required"].as_array().unwrap().iter().any(|required| required == field));
        }
    }
    assert_eq!(
        schemas["ItemRuleCondition"]["properties"]["fact"]["enum"],
        serde_json::json!(ddo_model::enums::ItemFact::ALL.iter().map(|fact| fact.as_str()).collect::<Vec<_>>())
    );
    for owner in ["CraftingSystemsPageResponseCraftingSystemsEntry", "CraftingSystemsDetailResponse"] {
        assert!(schemas[owner]["properties"]["can_apply_to_any_item"]["description"]
            .as_str()
            .unwrap()
            .contains("rule"));
    }
    for (route, schema) in [
        ("/v1/crafting-systems/test-upgrade-altar", "CraftingSystemsDetailResponse"),
        ("/v1/vendors/morten-edgewright", "VendorsDetailResponse"),
    ] {
        let state = AppState::open(&cost_definition_fixture_path(&format!("definition-schema-{schema}"), 3)).unwrap();
        let (status, _, detail) = get_from(state, route).await;
        assert_eq!(status, StatusCode::OK);
        response_matches_schema(&detail, &schemas[schema], schemas.as_object().unwrap(), route).unwrap();
    }
}

#[tokio::test]
async fn cost_definitions_include_inherited_costs() {
    let state = fixture_state_with_data_edits("step-only-definitions", |root| {
        let path = input_file(root, "packs/shared/crafting/test-upgrade-altar/crafting.toml");
        let system = std::fs::read_to_string(&path).unwrap();
        let rule_cost = "\n[[recipe.ingredient]]\nitem_rule = \"Fixture Attuned Weapons\"\nquantity = 1\n";
        assert_eq!(system.matches(rule_cost).count(), 1);
        let mut contents = system.replace(rule_cost, "");
        contents.push_str("\n[[recipe_group]]\nname = \"Definition costs\"\n[[recipe_group.cost]]\ntier = \"any\"\nitem_list = \"Fixture Trade Items\"\nquantity = 2\n[[recipe_group.cost]]\ntier = \"any\"\nitem_rule = \"Fixture Attuned Weapons\"\nquantity = 1\n");
        contents.push_str(
            "\n[[recipe]]\noption=\"Accept defined items\"\nrecipe_group=\"Definition costs\"\ntier=\"any\"\n",
        );
        std::fs::write(path, contents).unwrap();
    });
    let (status, _, detail) = get_from(state, "/v1/crafting-systems/test-upgrade-altar").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["item_lists"].as_array().unwrap().len(), 1);
    assert_eq!(detail["item_rules"].as_array().unwrap().len(), 1);
    assert_eq!(detail["item_lists"][0]["name"], "Fixture Trade Items");
    assert_eq!(detail["item_rules"][0]["name"], "Fixture Attuned Weapons");
}

#[tokio::test]
async fn crafting_and_vendor_lines_share_the_cost_line_schema() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let cost = &schemas["CostLine"];
    let expected = ["id", "kind", "name", "quantity", "slug"];
    assert_eq!(cost["properties"].as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), expected);
    let required = cost["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(required, expected.into_iter().collect());
    assert_eq!(cost["properties"]["quantity"]["minimum"], 1);
    assert_eq!(
        cost["properties"]["kind"]["enum"],
        serde_json::json!(ddo_model::enums::CostLineKind::ALL.iter().map(|kind| kind.as_str()).collect::<Vec<_>>())
    );
    assert!(schemas["CraftingCost"]["allOf"]
        .as_array()
        .unwrap()
        .iter()
        .any(|schema| schema["$ref"] == "#/components/schemas/CostLine"));
}

#[tokio::test]
async fn vendor_price_schemas_share_entries_without_display_cost() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for name in ["LootSource", "VendorsDetailResponseItemsEntry", "ItemsDetailResponseVendorsEntry"] {
        let fields = &spec["components"]["schemas"][name]["properties"];
        assert!(fields.get("cost").is_none(), "{name}");
        assert_eq!(fields["price"]["items"]["$ref"], "#/components/schemas/CostLine", "{name}");
    }
}

#[tokio::test]
async fn owner_response_schemas_share_one_typed_effect_line() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = &spec["components"]["schemas"];
    let line = &schemas["EffectLine"]["properties"];
    let expected: std::collections::BTreeSet<&str> = [
        "effect",
        "name",
        "tier",
        "verbose_name",
        "description",
        "value",
        "value2",
        "bonus_type",
        "bonuses",
        "damage",
        "notes",
    ]
    .into_iter()
    .collect();
    let actual: std::collections::BTreeSet<&str> = line.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(actual, expected);
    let set_tier = schema_reference(&schemas["SetsDetailResponse"]["properties"]["tiers"]["items"], schemas);
    for owner_line in [
        schema_reference(&schemas["ItemsDetailResponse"]["properties"]["effects"]["items"], schemas),
        schema_reference(&schemas["AugmentsDetailResponse"]["properties"]["effects"]["items"], schemas),
        schema_reference(&set_tier["properties"]["effects"]["items"], schemas),
    ] {
        let owner_line = &owner_line["properties"];
        let owner_keys: std::collections::BTreeSet<&str> =
            owner_line.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(owner_keys, expected);
        assert_eq!(
            schema_reference(&owner_line["bonuses"]["items"], schemas)["properties"],
            schemas["EffectStatBonus"]["properties"]
        );
    }
}

fn schema_reference<'a>(schema: &'a Value, schemas: &'a Value) -> &'a Value {
    match schema["$ref"].as_str() {
        Some(reference) => schema_reference(&schemas[reference.trim_start_matches("#/components/schemas/")], schemas),
        None => schema["allOf"]
            .as_array()
            .and_then(|items| items.first())
            .map_or(schema, |item| schema_reference(item, schemas)),
    }
}

#[tokio::test]
async fn effect_and_stat_detail_schemas_type_every_backlink_and_rule() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = &spec["components"]["schemas"];
    let family = &schemas["EffectsDetailResponse"]["properties"];
    for owner in [family] {
        for page in ["items", "augments", "set_tiers"] {
            let page_schema = schema_reference(&owner[page], schemas);
            let entry_schema = schema_reference(&page_schema["properties"][page]["items"], schemas);
            assert!(entry_schema["properties"].is_object(), "{page} backlink entries need typed fields");
        }
    }
    assert!(schema_reference(&family["bonuses"]["items"], schemas)["properties"]["amount_from"]["type"].is_string());
    let tier_schema = schema_reference(&family["tier"]["oneOf"][1], schemas);
    assert!(schema_reference(&tier_schema["properties"]["steps"]["items"], schemas)["properties"].is_object());
}

#[tokio::test]
async fn item_and_quest_examples_show_the_quest_chains_they_belong_to() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for (path, name) in [("/v1/items/{slug}", "jewelry"), ("/v1/quests/{slug}", "chain")] {
        let content = &spec["paths"][path]["get"]["responses"]["200"]["content"]["application/json"];
        let example = &content["examples"][name]["value"];
        let chain_count = example["quest_chains"].as_array().map_or(0, Vec::len);
        assert!(chain_count > 0, "GET {path}: example belongs to no quest chain");
    }
}

#[tokio::test]
async fn quest_offer_example_shows_a_vendor_and_its_price() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let examples =
        &spec["paths"]["/v1/quests/{slug}"]["get"]["responses"]["200"]["content"]["application/json"]["examples"];
    let items = examples["offer"]["value"]["items"].as_array().expect("items in the quest offer example");
    assert!(items.iter().any(|item| {
        item["vendor"]["slug"] == "galrias-the-smith"
            && item["price"].as_array().is_some_and(|lines| {
                lines
                    .iter()
                    .any(|line| line["slug"] == "adamantine-ore" && line["quantity"].as_i64().is_some_and(|n| n > 0))
            })
    }));
}

#[tokio::test]
async fn each_api_version_has_its_own_docs_and_the_bare_paths_point_at_the_latest() {
    let (status, _, spec) = get("/v1/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    assert!(spec["paths"].as_object().unwrap().keys().all(|p| p.starts_with("/v1/")), "v1 spec lists other versions");
    let response = app(fixture_state())
        .oneshot(axum::http::request::Builder::new().method("GET").uri("/v1/docs").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    for (from, to) in [("/docs", "/v1/docs"), ("/openapi.json", "/v1/openapi.json"), ("/", "/v1/docs")] {
        let response = app(fixture_state())
            .oneshot(axum::http::request::Builder::new().method("GET").uri(from).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(response.status().is_redirection(), "{from} should redirect");
        assert_eq!(response.headers()[header::LOCATION], to, "{from} should point at the latest version");
    }
}

#[tokio::test]
async fn openapi_and_docs_serve_identical_bytes_across_app_builds() {
    let state = fixture_state();
    let mut first_bodies = [None, None];
    let mut differing_routes = std::collections::BTreeSet::new();
    for _ in 0..16 {
        let router = app(state.clone());
        for (route_index, path) in ["/v1/openapi.json", "/v1/docs"].into_iter().enumerate() {
            let response = router
                .clone()
                .oneshot(axum::http::request::Builder::new().method("GET").uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
            if path == "/v1/openapi.json" && first_bodies[route_index].is_none() {
                let document: Value = serde_json::from_slice(&body_bytes).unwrap();
                let has_multiple_extensions = document["paths"].as_object().unwrap().values().any(|route| {
                    route["get"]["parameters"].as_array().into_iter().flatten().any(|parameter| {
                        parameter.as_object().unwrap().keys().filter(|key| key.starts_with("x-")).count() >= 2
                    })
                });
                assert!(has_multiple_extensions, "{path} needs a parameter with multiple extensions");
            }
            if let Some(first_body) = &first_bodies[route_index] {
                if body_bytes != *first_body {
                    differing_routes.insert(path);
                }
            } else {
                first_bodies[route_index] = Some(body_bytes);
            }
        }
    }
    assert!(differing_routes.is_empty(), "response bytes changed across app builds for {differing_routes:?}");
}

#[tokio::test]
async fn docs_page_carries_the_api_title_and_the_site_mark_as_its_icon() {
    let response = app(fixture_state())
        .oneshot(axum::http::request::Builder::new().method("GET").uri("/v1/docs").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let page_bytes = response.into_body().collect().await.unwrap().to_bytes();
    let page = String::from_utf8(page_bytes.to_vec()).unwrap();
    assert!(page.contains("<title>DDO Tools data API</title>"), "docs page title is not the API title");
    assert!(page.contains(r#"<link rel="icon" type="image/svg+xml""#), "docs page has no SVG icon");
    assert!(page.contains(r#""paths":"#), "docs page no longer embeds the spec");
}

const ALL_LIST_PATHS: &[(&str, &str)] = &[
    ("/v1/items", "items"),
    ("/v1/augments", "augments"),
    ("/v1/feats", "feats"),
    ("/v1/spells", "spells"),
    ("/v1/quests", "quests"),
    ("/v1/quest-chains", "quest_chains"),
    ("/v1/sagas", "sagas"),
    ("/v1/vendors", "vendors"),
    ("/v1/events", "events"),
    ("/v1/sets", "sets"),
    ("/v1/enhancement-trees", "enhancement_trees"),
    ("/v1/classes", "classes"),
    ("/v1/races", "races"),
    ("/v1/stances", "stances"),
    ("/v1/guild-buffs", "guild_buffs"),
    ("/v1/optional-buffs", "optional_buffs"),
    ("/v1/crafting-systems", "crafting_systems"),
    ("/v1/socket-option-sets", "socket_option_sets"),
    ("/v1/effects", "effects"),
    ("/v1/adventure-packs", "adventure_packs"),
    ("/v1/patrons", "patrons"),
    ("/v1/bonus-types", "bonus_types"),
    ("/v1/equipment-slots", "equipment_slots"),
    ("/v1/augment-slot-types", "augment_slot_types"),
    ("/v1/damage-types", "damage_types"),
    ("/v1/weapon-types", "weapon_types"),
    ("/v1/weapon-abilities", "weapon_abilities"),
    ("/v1/item-materials", "item_materials"),
    ("/v1/filigrees", "filigrees"),
    ("/v1/sentient-gems", "sentient_gems"),
    ("/v1/clickies", "clickies"),
];

#[tokio::test]
async fn unlinked_automatic_feats_keep_their_name_and_standard_feats_have_no_source() {
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let (class, feat): (String, String) = db
        .query_row(
            "SELECT c.slug,a.feat_name FROM class_auto_feats a JOIN classes c ON c.id=a.class_id
         WHERE a.feat_id IS NULL LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let (_, _, detail) = get(&format!("/v1/classes/{class}")).await;
    let entry = detail["automatic_feats"].as_array().unwrap().iter().find(|row| row["name"] == feat).unwrap();
    for key in ["id", "slug"] {
        assert_eq!(entry.get(key), Some(&Value::Null), "{entry}");
    }
    let (_, _, page) = get("/v1/feats?source=standard").await;
    let feats = page["feats"].as_array().unwrap();
    assert!(!feats.is_empty());
    for row in feats {
        assert_eq!(row["source_kind"], "standard");
        assert_eq!(row.get("source"), Some(&Value::Null));
    }
}

#[tokio::test]
async fn legacy_reference_sorts_keep_their_order() {
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let class_keys =
        [("base_class", "x.base_class"), ("base_class_id", "x.base_class_id"), ("base_class_slug", "base.slug")];
    let set_keys = [("set", "s.name"), ("set_name", "s.name"), ("set_id", "x.set_id"), ("set_slug", "s.slug")];
    let source_keys = [
        ("source_id", "x.source_id"),
        ("source_name", "coalesce(c.name,r.name)"),
        ("source_slug", "coalesce(c.slug,r.slug)"),
        ("source", "x.source_kind"),
    ];
    let sources = "feats x LEFT JOIN classes c ON x.source_kind='class' AND c.id=x.source_id
                   LEFT JOIN races r ON x.source_kind='race' AND r.id=x.source_id";
    for (path, from, keys) in [
        ("classes", "classes x LEFT JOIN classes base ON base.id=x.base_class_id", &class_keys[..]),
        ("filigrees", "filigrees x LEFT JOIN set_bonuses s ON s.id=x.set_id", &set_keys[..]),
        ("feats", sources, &source_keys[..]),
    ] {
        for (key, expression) in keys {
            let (status, _, page) = get(&format!("/v1/{path}?sort={key}&sort=id&limit=10000")).await;
            assert_eq!(status, StatusCode::OK, "{path}.{key}");
            let sql = format!("SELECT x.id FROM {from} ORDER BY ({expression}) IS NULL,{expression},x.id");
            let expected = db
                .prepare(&sql)
                .unwrap()
                .query_map([], |row| row.get::<_, i64>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let actual =
                page[path].as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
            assert_eq!(actual, expected, "{path}.{key}");
        }
    }
}

#[tokio::test]
async fn item_clickies_identify_clickies_spells_and_unlinked_names() {
    let state = fixture_state_with_data_edits("spell-clickie", common::add_spell_clickie);
    for (item, name, kind, slug) in [
        ("acid-rune-arm", "Acid Shot", Some("clickie"), Some("acid-shot")),
        ("epic-ring-of-master-artifice", "Lionheart", Some("spell"), Some("lionheart")),
        ("alarphons-staff", "Alaphon's Staff: Spell Selection", None, None),
    ] {
        let (_, _, detail) = get_from(state.clone(), &format!("/v1/items/{item}")).await;
        let entry = &detail["clickies"][0];
        assert_eq!(entry["name"], name, "{item}");
        assert_eq!(entry.get("kind"), Some(&serde_json::json!(kind)), "{item}");
        assert_eq!(entry.get("slug"), Some(&serde_json::json!(slug)), "{item}");
        assert_eq!(entry.get("id").unwrap().is_i64(), kind.is_some());
    }
}

fn fixture_identities() -> ddo_api::served_names::EntityIdentities {
    ddo_api::served_names::EntityIdentities::from_db(&rusqlite::Connection::open(fixture_db_path()).unwrap()).unwrap()
}

#[tokio::test]
async fn printed_kinds_require_the_corresponding_identity() {
    let identities = fixture_identities();
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let mut accepted = Vec::new();
    let mut reject = |name: &str, original: &Value, changes: Value| {
        let validate = |row| identities.check_response(row, &schemas[name], schemas, name);
        validate(original).unwrap();
        let mut wrong = original.clone();
        for (key, value) in changes.as_object().unwrap() {
            wrong[key] = value.clone();
        }
        assert_ne!(&wrong, original);
        if validate(&wrong).is_ok() {
            accepted.push(format!("{name} {changes}"));
        }
    };
    use serde_json::json;
    let (_, _, feats) = get_list_rows("/v1/feats").await;
    let class = feats.as_array().unwrap().iter().find(|feat| feat["source_kind"] == "class").unwrap();
    let (_, _, detail) = get(&format!("/v1/feats/{}", class["slug"].as_str().unwrap())).await;
    for (name, row) in [("FeatsPageResponseFeatsEntry", class), ("FeatsDetailResponse", &detail)] {
        reject(name, row, json!({"source_kind":"race"}));
        reject(name, row, json!({"source":null}));
        reject(name, row, json!({"source_kind":"standard"}));
    }
    let (_, _, item) = get("/v1/items/acid-rune-arm").await;
    let clickie = &item["clickies"][0];
    reject("ItemsDetailResponseClickiesEntry", clickie, json!({"kind":"spell"}));
    reject("ItemsDetailResponseClickiesEntry", clickie, json!({"id":null,"slug":null}));
    reject("ItemsDetailResponseClickiesEntry", clickie, json!({"kind":null}));
    let (_, _, ring) = get("/v1/items/acrobats-ring").await;
    let source = &ring["sources"][0];
    reject("LootSource", source, json!({"kind":"quest"}));
    reject("LootSource", source, json!({"kind":"starter"}));
    reject("LootSource", source, json!({"id":null,"slug":null}));
    let (_, _, system) = get("/v1/crafting-systems/catalyst-crafting").await;
    let cost = system["recipes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["cost"].as_array().unwrap())
        .find(|c| c["kind"] == "item")
        .unwrap();
    reject("CostLine", cost, json!({"kind":"ingredient"}));
    let (_, _, system) = get("/v1/crafting-systems/viktranium-experiment-crafting").await;
    let unlock = system["unlocks"].as_array().unwrap().iter().find(|u| u["kind"] == "favor").unwrap();
    reject("CraftingUnlockResponse", unlock, json!({"kind":"quest"}));
    reject("CraftingUnlockResponse", unlock, json!({"patron":null}));
    let (_, _, effect) = get("/v1/effects/doublestrike-and-doubleshot").await;
    reject("EffectsDetailResponseBonusesEntry", &effect["bonuses"][0], json!({"target_kind":"group"}));
    reject("EffectsDetailResponse", &effect, json!({"kind":"stat"}));
    reject("CraftingStationResponse", &system["stations"][0], json!({"kind":"npc"}));
    let (_, _, slots) = get_list_rows("/v1/augment-slot-types").await;
    let slot = slots.as_array().unwrap().iter().find(|row| row["kind"] == "crafting_slot").unwrap();
    reject("AugmentSlotTypesPageResponseAugmentSlotTypesEntry", slot, json!({"kind":"random_effect"}));
    let (_, _, trees) = get_list_rows("/v1/enhancement-trees").await;
    let tree = trees.as_array().unwrap().iter().find(|row| row["kind"] == "class").unwrap();
    reject("EnhancementTreesPageResponseEnhancementTreesEntry", tree, json!({"kind":"racial"}));
    let (_, _, choices) = get_list_rows("/v1/items?set=Perfect%20Silence&include_color_augments=true").await;
    let choice = choices.as_array().unwrap().iter().find_map(|row| row["matched"]["augment_sockets"].get(0)).unwrap();
    reject("MatchedSlotChoice", &choice["first"], json!({"kind":"option"}));
    assert!(accepted.is_empty(), "accepted {accepted:?}");
}

#[tokio::test]
async fn references_reject_wrong_names_ids_and_kinds() {
    let identities = fixture_identities();
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let schema = &schemas["AugmentFields"]["properties"]["sets"]["items"];
    let (_, _, page) = get_list_rows("/v1/augments").await;
    let original = page.as_array().unwrap().iter().find_map(|row| row["sets"].get(0)).unwrap();
    let (_, _, options) = get_list_rows("/v1/socket-option-sets").await;
    let option = &options[0];
    let other = entity_reference(option);
    for field in ["name", "slug", "id", "kind"] {
        let mut wrong = original.clone();
        if field == "kind" {
            wrong = other.clone();
        } else {
            wrong[field] = other[field].clone();
        }
        assert_ne!(&wrong, original);
        assert!(identities.check_response(&wrong, schema, schemas, "sets").is_err(), "accepted wrong {field}");
    }
}

#[tokio::test]
async fn reference_slug_validation_rejects_missing_partners_and_mismatched_nulls() {
    let identities = fixture_identities();
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = spec["components"]["schemas"].as_object().unwrap();
    let schema = &schemas["ClassesDetailResponseAutomaticFeatsEntry"];
    let (_, _, class) = get("/v1/classes/paladin").await;
    let feats = class["automatic_feats"].as_array().unwrap();
    let linked = feats.iter().find(|row| row["id"].is_number()).unwrap();
    let unlinked = feats.iter().find(|row| row["id"].is_null()).unwrap();
    for original in [linked, unlinked] {
        let mut missing = original.clone();
        missing.as_object_mut().unwrap().remove("slug");
        assert!(identities.check_response(&missing, schema, schemas, "feat").unwrap_err().contains("slug"));
        let mut mismatched = original.clone();
        mismatched["slug"] = if original["slug"].is_null() { linked["slug"].clone() } else { Value::Null };
        assert!(identities.check_response(&mismatched, schema, schemas, "feat").unwrap_err().contains("slug"));
    }
}

#[tokio::test]
async fn quest_references_sort_by_name_with_nulls_last() {
    for field in ["pack", "patron"] {
        let (status, _, page) = get(&format!("/v1/quests?sort={field}&limit=10000")).await;
        assert_eq!(status, StatusCode::OK);
        let rows = page["quests"].as_array().unwrap();
        let keys: Vec<_> = rows
            .iter()
            .map(|row| {
                let entry = &row[field];
                (entry.is_null(), (!entry.is_null()).then(|| entry["name"].as_str().expect("reference name")))
            })
            .collect();
        assert!(keys.iter().any(|(empty, _)| !empty));
        assert!(keys.is_sorted(), "{field} {keys:?}");
    }
}

fn is_single_reference(schema: &Value, schemas: &serde_json::Map<String, Value>) -> bool {
    let schema = resolved_schema(schema, schemas);
    schema.get("x-entity-kinds").is_some()
        || ["allOf", "anyOf", "oneOf"].iter().any(|key| {
            schema[*key].as_array().is_some_and(|parts| parts.iter().any(|part| is_single_reference(part, schemas)))
        })
}

#[tokio::test]
async fn socket_types_sort_by_crafting_system_name_and_keep_label_order() {
    let (_, _, by_name) = get("/v1/augment-slot-types?sort=name&limit=10000").await;
    let (_, _, by_label) = get("/v1/augment-slot-types?sort=label&limit=10000").await;
    assert_eq!(by_label, by_name);
    let (status, _, page) = get("/v1/augment-slot-types?sort=crafting_system&limit=10000").await;
    assert_eq!(status, StatusCode::OK);
    let names = page["augment_slot_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["crafting_system"]["name"].as_str())
        .collect::<Vec<_>>();
    assert!(names.iter().any(Option::is_some) && names.iter().any(Option::is_none));
    assert!(names.is_sorted_by_key(|name| (name.is_none(), *name)));
}

fn schema_has_structure(schema: &Value, schemas: &serde_json::Map<String, Value>) -> bool {
    let schema = resolved_schema(schema, schemas);
    schema["type"] == "object"
        || schema["type"] == "array"
        || schema["type"].as_array().is_some_and(|types| types.iter().any(|kind| kind == "object" || kind == "array"))
        || ["allOf", "anyOf", "oneOf"].iter().any(|key| {
            schema[*key].as_array().is_some_and(|parts| parts.iter().any(|part| schema_has_structure(part, schemas)))
        })
}

#[tokio::test]
async fn every_scalar_list_column_and_filter_has_a_sort_key() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let filter_only_toggles = [
        "include_set_bonuses",
        "include_crafting",
        "include_color_augments",
        "include_random_effects",
        "include_legacy",
        "view",
    ];
    for &(path, rows_key) in ALL_LIST_PATHS {
        let parameters = spec["paths"][path]["get"]["parameters"].as_array().unwrap();
        let sort_description =
            parameters.iter().find(|parameter| parameter["name"] == "sort").unwrap()["description"].as_str().unwrap();
        let allowed: std::collections::BTreeSet<&str> =
            sort_description.split("Allowed fields: ").nth(1).unwrap().split('.').next().unwrap().split(", ").collect();
        let (_, _, page) = get(&format!("{path}?limit=10000")).await;
        let rows = page[rows_key].as_array().unwrap();
        let column_names: std::collections::BTreeSet<&str> =
            rows.iter().flat_map(|row| row.as_object().unwrap().keys()).map(String::as_str).collect();
        let sortable_columns: std::collections::BTreeSet<&str> = column_names
            .into_iter()
            .filter(|name| {
                let schema = &spec["paths"][path]["get"]["responses"]["200"]["content"]["application/json"]["schema"];
                let schemas = spec["components"]["schemas"].as_object().unwrap();
                let row_schema =
                    array_item_schema(schema_property(schema, rows_key, schemas).unwrap(), schemas).unwrap();
                let column = schema_property(row_schema, name, schemas).unwrap();
                is_single_reference(column, schemas)
                    || (!schema_has_structure(column, schemas)
                        && rows.iter().all(|row| !row[*name].is_array() && !row[*name].is_object()))
            })
            .collect();
        for column in sortable_columns {
            assert!(allowed.contains(column), "{path}: row column {column} cannot be sorted");
        }
        for parameter in parameters {
            if parameter["in"] != "query" {
                continue;
            }
            let name = parameter["name"].as_str().unwrap();
            if ["q", "limit", "offset", "sort"].contains(&name)
                || name.ends_with("_match")
                || filter_only_toggles.contains(&name)
                || (path == "/v1/effects"
                    && matches!(
                        name,
                        "items_limit"
                            | "items_offset"
                            | "augments_limit"
                            | "augments_offset"
                            | "set_tiers_limit"
                            | "set_tiers_offset"
                    ))
            {
                continue;
            }
            assert!(allowed.contains(name), "{path}: filter {name} cannot be sorted");
        }
    }
}

#[tokio::test]
async fn boolean_sort_fields_put_false_before_true_and_keep_null_last() {
    for key in ["is_raid", "is_rare", "is_legacy"] {
        let (_, _, ascending) = get(&format!("/v1/items?include_legacy=true&sort={key}&limit=10000")).await;
        let values: Vec<bool> =
            ascending["items"].as_array().unwrap().iter().map(|item| item[key].as_bool().unwrap()).collect();
        assert!(values.windows(2).all(|pair| !pair[0] || pair[1]), "{key} ascending");
        let (_, _, descending) = get(&format!("/v1/items?include_legacy=true&sort=-{key}&limit=10000")).await;
        let values: Vec<bool> =
            descending["items"].as_array().unwrap().iter().map(|item| item[key].as_bool().unwrap()).collect();
        assert!(values.windows(2).all(|pair| pair[0] || !pair[1]), "{key} descending");
    }
}

#[tokio::test]
async fn list_parameter_docs_share_descriptions_and_match_runtime_sort_fields() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let reference_params = spec["paths"]["/v1/patrons"]["get"]["parameters"].as_array().unwrap();
    let reference_q = reference_params.iter().find(|param| param["name"] == "q").unwrap();
    for (path, operations) in spec["paths"].as_object().unwrap() {
        let mut parameters = operations["get"]["parameters"].as_array().into_iter().flatten();
        if !parameters.clone().any(|p| p["name"] == "limit") {
            continue;
        }
        let Some(parameter) = parameters.find(|p| p["name"] == "q") else {
            continue;
        };
        let card =
            ddo_model::enums::SearchedKind::ALL.into_iter().flat_map(search::card_lists).any(|&route| route == path);
        let scope = match path.as_str() {
            "/v1/items" => "the item's card text and the names and bonuses of its sets and compatible choices",
            "/v1/effects" => "the effect's card text, including aliases and granted stats",
            _ if card => "card text and directly related names",
            _ => "the name",
        };
        let mut expected = reference_q.clone();
        expected["description"] =
            format!("Every word (up to 20 distinct) must match in {scope}, ignoring order, case and punctuation.")
                .into();
        if matches!(path.as_str(), "/v1/items" | "/v1/effects") {
            expected["x-effect-name"] = true.into();
        }
        assert_eq!(parameter, &expected, "{path} q");
    }
    for &(path, _) in ALL_LIST_PATHS {
        let params = spec["paths"][path]["get"]["parameters"].as_array().unwrap();
        for name in ["limit", "offset"] {
            let reference = reference_params.iter().find(|param| param["name"] == name).unwrap();
            let parameter = params.iter().find(|param| param["name"] == name).unwrap();
            assert_eq!(parameter, reference, "{path}: {name} must use the common parameter contract");
        }
        let sort = params.iter().find(|param| param["name"] == "sort").unwrap();
        assert_eq!(sort["style"], "form", "{path}");
        assert_eq!(sort["explode"], true, "{path}");
        let documented_fields =
            sort["description"].as_str().unwrap().split("Allowed fields: ").nth(1).unwrap().split('.').next().unwrap();
        let (status, _, response) = get(&format!("{path}?sort=unknown_sort_field")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let runtime_fields = response["error"].as_str().unwrap().split("allowed fields: ").nth(1).unwrap();
        assert_eq!(documented_fields, runtime_fields, "{path}");
    }
}

#[tokio::test]
async fn every_list_route_has_paging_sorting_and_an_envelope() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for &(path, rows_key) in ALL_LIST_PATHS {
        let operation = &spec["paths"][path]["get"];
        let parameters = operation["parameters"].as_array().unwrap_or_else(|| panic!("{path} has no parameters"));
        for name in ["q", "limit", "offset", "sort"] {
            let parameter = parameters
                .iter()
                .find(|parameter| parameter["name"] == name && parameter["in"] == "query")
                .unwrap_or_else(|| panic!("{path} has no {name} query parameter"));
            assert!(parameter["description"].as_str().is_some_and(|description| !description.is_empty()));
        }
        let (status, _, page) = get(&format!("{path}?limit=1&offset=0&sort=-name")).await;
        assert_eq!(status, StatusCode::OK, "{path}: {page}");
        assert_eq!(page["limit"], 1, "{path}");
        assert_eq!(page["offset"], 0, "{path}");
        assert!(page["total"].is_number(), "{path}");
        assert!(page[rows_key].is_array(), "{path}: {page}");
        assert!(page[rows_key].as_array().unwrap().len() <= 1, "{path}");
    }
}

#[tokio::test]
async fn repeated_sort_keys_and_invalid_keys_follow_route_allow_lists() {
    let (_, _, sorted) = get("/v1/items?sort=-name&sort=minimum_level&limit=10000").await;
    let rows = sorted["items"].as_array().unwrap();
    assert!(rows.windows(2).all(|pair| {
        let first_name = pair[0]["name"].as_str().unwrap();
        let second_name = pair[1]["name"].as_str().unwrap();
        first_name > second_name
            || first_name == second_name && pair[0]["minimum_level"].as_i64() <= pair[1]["minimum_level"].as_i64()
    }));
    let (_, _, grouped) = get("/v1/items?sort=category&sort=-name&limit=10000").await;
    let grouped_rows = grouped["items"].as_array().unwrap();
    assert!(grouped_rows.windows(2).all(|pair| {
        let first_category = pair[0]["category"].as_str().unwrap();
        let second_category = pair[1]["category"].as_str().unwrap();
        first_category < second_category
            || first_category == second_category && pair[0]["name"].as_str() >= pair[1]["name"].as_str()
    }));
    for bad_sort in ["missing", "-", "", "name,minimum_level"] {
        let (status, _, response) = get(&format!("/v1/items?sort={bad_sort}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let message = response["error"].as_str().unwrap();
        assert!(message.contains(bad_sort) && message.contains("minimum_level"), "{message}");
    }
}

#[tokio::test]
async fn every_documented_sort_key_runs_and_paging_is_clamped() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for &(path, rows_key) in ALL_LIST_PATHS {
        let params = spec["paths"][path]["get"]["parameters"].as_array().unwrap();
        let fields = params
            .iter()
            .find(|param| param["name"] == "sort")
            .map(|parameter| {
                parameter["description"]
                    .as_str()
                    .unwrap()
                    .split("Allowed fields: ")
                    .nth(1)
                    .unwrap()
                    .split('.')
                    .next()
                    .unwrap()
            })
            .unwrap_or("");
        for field in fields.split(", ").filter(|field| !field.is_empty()) {
            for prefix in ["", "-"] {
                let (status, _, response) = get(&format!("{path}?sort={prefix}{field}&limit=1")).await;
                assert_eq!(status, StatusCode::OK, "{path} sort={prefix}{field}: {response}");
            }
        }
        let (status, _, page) = get(&format!("{path}?limit=-4&offset=-5")).await;
        assert_eq!(status, StatusCode::OK, "{path}: {page}");
        assert_eq!(page["limit"], 1);
        assert_eq!(page["offset"], 0);
        assert!(page[rows_key].as_array().unwrap().len() <= 1);
        let (status, _, capped_page) = get(&format!("{path}?limit=20000&offset=100000")).await;
        assert_eq!(status, StatusCode::OK, "{path}: {capped_page}");
        assert_eq!(capped_page["limit"], 10000);
        assert_eq!(capped_page["offset"], 100000);
        assert!(capped_page[rows_key].as_array().unwrap().is_empty());
        let (status, _, invalid) = get(&format!("{path}?sort=not_a_field")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {invalid}");
        assert!(invalid["error"].as_str().unwrap().contains("not_a_field"));
    }
}

#[tokio::test]
async fn every_list_query_searches_its_display_name() {
    for &(path, rows_key) in ALL_LIST_PATHS {
        let (_, _, first_page) = get(&format!("{path}?limit=1")).await;
        let Some(first_row) = first_page[rows_key].as_array().unwrap().first() else { continue };
        let display_name = &first_row["name"];
        let search_letter = display_name.as_str().unwrap().chars().find(char::is_ascii_alphabetic).unwrap();
        let (status, _, matched_page) = get(&format!("{path}?q={}&limit=1", search_letter.to_ascii_uppercase())).await;
        assert_eq!(status, StatusCode::OK, "{path}: {matched_page}");
        assert!(matched_page["total"].as_i64().unwrap() > 0, "{path}: {matched_page}");
        let matched_name = &matched_page[rows_key][0]["name"];
        assert!(
            matched_name.as_str().unwrap().to_ascii_lowercase().contains(search_letter.to_ascii_lowercase()),
            "{path}: {matched_page}"
        );
    }
}

#[tokio::test]
async fn quest_raid_filter_partitions_the_complete_list() {
    let router = app(fixture_state());
    let (status, _, all) = get_from_router(&router, "/v1/quests?limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let quests = all["quests"].as_array().unwrap();
    assert_eq!(all["total"], quests.len());
    let mut total = 0;
    for is_raid in [true, false] {
        let expected = quests.iter().filter(|quest| quest["is_raid"] == is_raid).collect::<Vec<_>>();
        assert!(!expected.is_empty());
        let (status, _, page) = get_from_router(&router, &format!("/v1/quests?is_raid={is_raid}&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], expected.len());
        assert_eq!(page["quests"], serde_json::json!(expected));
        total += page["total"].as_u64().unwrap();
    }
    assert_eq!(all["total"], total);
}

#[tokio::test]
async fn quest_raid_filter_applies_before_paging_search_results() {
    let router = app(fixture_state());
    let search = "/v1/quests?q=the&sort=-name";
    let (status, _, matches) = get_from_router(&router, &format!("{search}&limit=10000")).await;
    assert_eq!(status, StatusCode::OK, "{matches}");
    let quests = matches["quests"].as_array().unwrap();
    assert_eq!(matches["total"], quests.len());
    for is_raid in [true, false] {
        let expected = quests.iter().filter(|quest| quest["is_raid"] == is_raid).collect::<Vec<_>>();
        assert!(expected.len() >= 2);
        for (offset, rows) in [(1, serde_json::json!([expected[1]])), (expected.len(), serde_json::json!([]))] {
            let path = format!("{search}&is_raid={is_raid}&limit=1&offset={offset}");
            let (status, _, page) = get_from_router(&router, &path).await;
            assert_eq!(status, StatusCode::OK, "{path}: {page}");
            assert_eq!(page["total"], expected.len());
            assert_eq!(page["quests"], rows);
        }
    }
}

#[tokio::test]
async fn quest_raid_filter_rejects_invalid_booleans_like_has_items() {
    let router = app(fixture_state());
    for query in ["has_items=maybe", "has_items=", "has_items=1", "has_items=true&has_items=false"] {
        let (status, _, error) = get_from_router(&router, &format!("/v1/crafting-systems?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {error}");
        let raid_query = query.replace("has_items", "is_raid");
        let (status, _, rejected) = get_from_router(&router, &format!("/v1/quests?{raid_query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{raid_query}: {rejected}");
        assert_eq!(rejected["error"], error["error"].as_str().unwrap().replace("has_items", "is_raid"));
    }
}

#[tokio::test]
async fn nullable_quest_sort_fields_put_null_last_in_both_directions() {
    for direction in ["legendary_level", "-legendary_level"] {
        let (status, _, page) = get(&format!("/v1/quests?sort={direction}&limit=10000")).await;
        assert_eq!(status, StatusCode::OK);
        let rows = page["quests"].as_array().unwrap();
        assert!(rows.iter().any(|row| row["legendary_level"].is_null()));
        assert!(rows.iter().any(|row| row["legendary_level"].is_number()));
        let first_null = rows.iter().position(|row| row["legendary_level"].is_null()).unwrap();
        assert!(rows[first_null..].iter().all(|row| row["legendary_level"].is_null()), "{direction}");
    }
}

fn param_schema_type(param: &Value) -> &str {
    let schema_type = &param["schema"]["type"];
    schema_type
        .as_str()
        .or_else(|| schema_type.as_array().into_iter().flatten().filter_map(Value::as_str).find(|t| *t != "null"))
        .unwrap_or("string")
}

fn accepted_sample_value(param_name: &str, schema_type: &str) -> &'static str {
    match (param_name, schema_type) {
        ("sort", _) => "name",
        ("category", _) => "Armor",
        ("source", _) => "standard",
        ("family", _) => "SunAndMoon",
        ("group", _) => "Standard",
        ("acquire", _) => "Train",
        ("school", _) => "Evocation",
        ("view", _) => "full",
        ("bonus", _) => "Strength",
        ("kind", _) => "stat",
        ("bonus_match" | "pack_match" | "quest_match" | "quest_chain_match" | "saga_match" | "set_match", _) => "any",
        ("attack_ability_match" | "damage_ability_match" | "socket_match" | "crafting_system_match", _) => "any",
        (_, "boolean") => "true",
        (_, "integer" | "number") => "1",
        _ => "x",
    }
}

#[tokio::test]
async fn list_endpoints_reject_unknown_query_parameters_as_json() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for &(path, _) in ALL_LIST_PATHS {
        let (status, headers, json) = get(&format!("{path}?bogus=1")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}?bogus=1 must be rejected");
        assert!(
            headers.get(header::CONTENT_TYPE).is_some_and(|v| v.to_str().unwrap().starts_with("application/json")),
            "{path}?bogus=1 must answer with JSON"
        );
        let error = json["error"].as_str().unwrap_or_else(|| panic!("{path}?bogus=1 body {json} has no error string"));
        assert!(error.contains("bogus"), "{path}?bogus=1 error {error:?} must name the parameter");
        let accepted_parameters = error
            .split("; allowed parameters: ")
            .nth(1)
            .unwrap_or_else(|| panic!("{path}: {error} must list all accepted parameters"));
        let accepted_parameters: std::collections::BTreeSet<_> = accepted_parameters.split(", ").collect();
        let documented_parameters: std::collections::BTreeSet<_> = spec["paths"][path]["get"]["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|parameter| parameter["in"] == "query")
            .map(|parameter| parameter["name"].as_str().unwrap())
            .collect();
        assert_eq!(accepted_parameters, documented_parameters, "{path}: {error}");
    }

    let (status, _, json) = get("/v1/items?raid=maybe").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(json["error"].as_str().is_some_and(|e| e.contains("raid")), "malformed raid body {json} must be JSON");
}

#[tokio::test]
async fn list_endpoints_reject_duplicate_or_malformed_common_parameters() {
    for &(path, _) in ALL_LIST_PATHS {
        for (query_string, bad_parameter) in [
            ("q=one&q=two", "q"),
            ("limit=1&limit=2", "limit"),
            ("offset=0&offset=1", "offset"),
            ("limit=all", "limit"),
            ("offset=first", "offset"),
        ] {
            let (status, _, response) = get(&format!("{path}?{query_string}")).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}?{query_string}: {response}");
            assert!(response["error"].as_str().unwrap().contains(bad_parameter), "{response}");
        }
    }
}

#[tokio::test]
async fn list_endpoints_accept_every_documented_query_parameter() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for &(path, _) in ALL_LIST_PATHS {
        let operation = &spec["paths"][path]["get"];
        assert!(operation["responses"]["400"]["description"].is_string(), "{path} must document its 400 response");
        let documented_params =
            operation["parameters"].as_array().unwrap_or_else(|| panic!("{path} documents no parameters"));
        let query_params: Vec<&Value> = documented_params.iter().filter(|p| p["in"] == "query").collect();
        assert!(query_params.len() >= 4, "{path} documents only {} query parameters", query_params.len());
        for param in query_params {
            let name = param["name"].as_str().unwrap();
            if param["x-single-value"] == true {
                continue;
            }
            let vocabulary = &param["x-vocabulary"];
            let sample_value = if let Some(route) = vocabulary["route"].as_str() {
                let rows_key = vocabulary["rows_key"].as_str().unwrap();
                let value_key = vocabulary["value_key"].as_str().unwrap();
                let mut parameters = vec![("limit", "1")];
                if let Some(fixed) = vocabulary["parameters"].as_object() {
                    parameters.extend(fixed.iter().map(|(key, value)| (key.as_str(), value.as_str().unwrap())));
                }
                let query = serde_urlencoded::to_string(parameters).unwrap();
                let (status, _, page) = get(&format!("{route}?{query}")).await;
                assert_eq!(status, StatusCode::OK, "{route}: {page}");
                let sample = page[rows_key][0][value_key]
                    .as_str()
                    .unwrap_or_else(|| panic!("{route} has no {value_key} sample"));
                serde_urlencoded::to_string([(name, sample)]).unwrap().split_once('=').unwrap().1.to_string()
            } else {
                accepted_sample_value(name, param_schema_type(param)).to_string()
            };
            let (status, _, json) = get(&format!("{path}?{name}={sample_value}")).await;
            assert_eq!(status, StatusCode::OK, "{path}?{name}={sample_value} is documented but rejected: {json}");
        }
    }
}

#[tokio::test]
async fn openapi_documents_item_filters_and_shared_query_conventions() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let operation = &spec["paths"]["/v1/items"]["get"];
    let parameters = operation["parameters"].as_array().unwrap();
    let names: std::collections::BTreeSet<_> =
        parameters.iter().map(|parameter| parameter["name"].as_str().unwrap()).collect();
    for name in [
        "slot",
        "slot_match",
        "category",
        "category_match",
        "attack_ability",
        "attack_ability_match",
        "damage_ability",
        "damage_ability_match",
        "material",
        "material_match",
        "socket",
        "socket_match",
        "crafting_system",
        "crafting_system_match",
        "pack",
        "pack_match",
        "quest",
        "quest_match",
        "quest_chain",
        "quest_chain_match",
        "saga",
        "saga_match",
        "bonus",
        "bonus_match",
        "include_set_bonuses",
        "include_crafting",
        "include_color_augments",
        "include_legacy",
        "view",
    ] {
        assert!(names.contains(name), "missing {name}");
    }
    for name in [
        "slot",
        "category",
        "pack",
        "set",
        "quest",
        "quest_chain",
        "saga",
        "bonus",
        "attack_ability",
        "damage_ability",
        "material",
        "socket",
        "crafting_system",
    ] {
        let parameter = parameters.iter().find(|parameter| parameter["name"] == name).unwrap();
        assert_eq!(parameter["schema"]["type"], "array", "{name}");
        assert_eq!(parameter["style"], "form", "{name}");
        assert_eq!(parameter["explode"], true, "{name}");
        let control = parameters.iter().find(|parameter| parameter["name"] == format!("{name}_match")).unwrap();
        assert_eq!(control["x-match-key"], name);
        assert_eq!(control["x-single-value"] == true, ["slot", "category", "material"].contains(&name));
    }
    let view = parameters.iter().find(|parameter| parameter["name"] == "view").unwrap();
    assert_eq!(view["example"], "full");
    assert!(view["description"].as_str().unwrap().contains("50"));
    let introduction = spec["info"]["description"].as_str().unwrap();
    for phrase in [
        "**Query parameters.**",
        "**Effects and bonuses.**",
        "one id space",
        "detail_path",
        "bonus_match",
        "slot_match",
        "stat:bonus type",
        "attack_ability",
        "damage_ability",
        "material_match",
        "socket_match",
        "crafting_system_match",
    ] {
        assert!(introduction.contains(phrase), "missing {phrase} in Introduction");
    }
}

fn introduction_reference_errors(spec: &Value, text: &str) -> std::collections::BTreeSet<String> {
    use std::collections::BTreeSet;
    fn identifier(word: &str) -> bool {
        !word.is_empty()
            && word.bytes().all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == b'_')
    }
    fn schema_identifiers(value: &Value, words: &mut BTreeSet<String>) {
        match value {
            Value::Object(fields) => {
                if let Some(properties) = fields.get("properties").and_then(Value::as_object) {
                    words.extend(properties.keys().cloned());
                }
                for child in fields.values() {
                    schema_identifiers(child, words);
                }
            }
            Value::Array(rows) => {
                for child in rows {
                    schema_identifiers(child, words);
                }
            }
            Value::String(word) if identifier(word) => {
                words.insert(word.clone());
            }
            _ => {}
        }
    }
    let parameters = spec["paths"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(|path| path["get"]["parameters"].as_array())
        .flatten()
        .filter(|parameter| parameter["in"] == "query")
        .map(|parameter| parameter["name"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    let mut known = parameters.iter().map(|name| name.to_string()).collect::<BTreeSet<_>>();
    schema_identifiers(spec, &mut known);
    known.extend(ddo_etl::icons::ICON_KIND_SOURCE_FOLDERS.iter().map(|(kind, _)| kind.to_string()));
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let mut columns = db.prepare("SELECT DISTINCT p.name FROM sqlite_schema s JOIN pragma_table_info(s.name) p WHERE s.type IN ('table','view')").unwrap();
    known.extend(
        columns.query_map([], |row| row.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap(),
    );
    let mut errors = BTreeSet::new();
    let mut parameter_names = BTreeSet::new();
    for tail in text.split("/v1/").skip(1) {
        let suffix = tail
            .split(|letter: char| !(letter.is_ascii_alphanumeric() || "-_/{}.?=&%".contains(letter)))
            .next()
            .unwrap();
        let address = format!("/v1/{suffix}");
        let address = address.trim_end_matches(['.', ',', ';']);
        let (route, query) = address.split_once('?').unwrap_or((address, ""));
        let served = spec["paths"].as_object().unwrap().keys().any(|pattern| {
            let pattern = pattern.split('/').collect::<Vec<_>>();
            let address = route.split('/').collect::<Vec<_>>();
            pattern.len() == address.len()
                && pattern.iter().zip(address).all(|(expected, actual)| {
                    *expected == actual || (expected.starts_with('{') && expected.ends_with('}') && !actual.is_empty())
                })
        });
        if !served {
            errors.insert(format!("unserved route: {route}"));
        }
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            parameter_names.insert(pair.split('=').next().unwrap().to_string());
        }
    }
    let plain = text.replace('`', "");
    let words = plain
        .split(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_' || letter == '-' || letter == '='))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    for (index, word) in words.iter().enumerate() {
        if let Some((name, _)) = word.split_once('=') {
            if identifier(name) {
                parameter_names.insert(name.to_string());
            }
        }
        if matches!(*word, "parameter" | "Repeat" | "repeat") {
            if let Some(next) = words.get(index + 1).filter(|name| identifier(name)) {
                parameter_names.insert(next.to_string());
            }
        }
        if words.get(index + 1) == Some(&"parameter") && identifier(word) {
            parameter_names.insert(word.to_string());
        }
    }
    for name in parameter_names {
        if !parameters.contains(name.as_str()) {
            errors.insert(format!("unserved parameter: {name}"));
        }
    }
    let names = text.split('`').skip(1).step_by(2).chain(words.iter().copied().filter(|word| word.contains('_')));
    for name in names.filter(|name| identifier(name)) {
        if !known.contains(name) && serde_json::from_str::<Value>(name).is_err() {
            errors.insert(format!("undocumented identifier: {name}"));
        }
    }
    errors
}

#[tokio::test]
async fn introduction_names_served_routes_and_match_parameters() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let errors = introduction_reference_errors(&spec, spec["info"]["description"].as_str().unwrap());
    assert!(errors.is_empty(), "{errors:?}");
}

#[tokio::test]
async fn introduction_checks_references_in_every_section_and_format() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let original = spec["info"]["description"].as_str().unwrap();
    assert!(introduction_reference_errors(&spec, original).is_empty());
    assert!(introduction_reference_errors(
        &spec,
        &format!("{original}\n\nUse /v1/items/celestial-emerald-ring?limit=1. Repeat slug for another item.")
    )
    .is_empty());
    for extra in [
        "**Caching probe.** Query /v1/items/{slug}/dead-route and use `nonexistent_parameter`.",
        "**Shapes probe.** Query `/v1/dead-route` with nonexistent_parameter=true.",
        "**Bulk probe.** The parameter nonexistent is accepted.",
        "**Effects probe.** Repeat carrier to select items.",
    ] {
        let errors = introduction_reference_errors(&spec, &format!("{original}\n\n{extra}"));
        assert!(!errors.is_empty(), "introduction bypass accepted: {extra}");
        if extra.contains("dead-route") {
            assert!(errors.iter().any(|error| error.starts_with("unserved route:")), "{errors:?}");
        }
        if extra.contains("nonexistent_parameter") {
            assert!(errors.iter().any(|error| error.contains("nonexistent_parameter")), "{errors:?}");
        }
    }
}

#[tokio::test]
async fn stances_lists_the_standalone_stances_in_file_order() {
    let (status, _, json) = get_list_rows("/v1/stances").await;
    assert_eq!(status, StatusCode::OK);
    let stances = json.as_array().unwrap();
    let names: Vec<&str> = stances.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Two Weapon Fighting", "Two Handed Fighting", "Aura of Good"]);
    assert_eq!(stances[0]["auto_controlled"], true);
    assert_eq!(stances[0]["group_name"], "Auto");
    assert_eq!(stances[0]["requirements"].as_array().unwrap().len(), 10);
    assert_eq!(stances[2]["requirements"][0]["value"], "1");
    assert_eq!(stances[0]["modifiers"], serde_json::json!([]));
    assert!(stances.iter().all(|stance| stance.get("sort_order").is_none()));
    let (_, _, page) = get("/v1/stances?sort=name&limit=1&offset=1").await;
    assert_eq!(page["total"], 3);
    assert_eq!(page["stances"], serde_json::json!([stances[1]]));
}

#[tokio::test]
async fn guild_buffs_carry_their_unlock_level_and_per_level_modifiers() {
    let (status, _, json) = get_list_rows("/v1/guild-buffs").await;
    assert_eq!(status, StatusCode::OK);
    let guild_buffs = json.as_array().unwrap();
    let guild_levels: Vec<i64> = guild_buffs.iter().map(|b| b["guild_level"].as_i64().unwrap()).collect();
    assert_eq!(guild_levels, [10, 17, 21]);
    let flame = &guild_buffs[0];
    assert_eq!(flame["name"], "Sign of the Silver Flame I");
    assert_eq!(flame["modifiers"][0]["amount_type"], "TotalLevel");
    assert_eq!(flame["modifiers"][0]["bonus_type"], "Guild");
    assert_eq!(flame["modifiers"][0]["amounts"].as_array().unwrap().len(), 40);
}

#[tokio::test]
async fn optional_buffs_list_by_name_with_modifiers() {
    let (status, _, json) = get_list_rows("/v1/optional-buffs").await;
    assert_eq!(status, StatusCode::OK);
    let optional_buffs = json.as_array().unwrap();
    let names: Vec<&str> = optional_buffs.iter().map(|b| b["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Barkskin", "Bless", "Deadly Weapons", "Stone of Change: Alchemical Shield Eldritch Ritual"]);
    assert_eq!(optional_buffs[0]["icon"], "spells/Barkskin");
    assert_eq!(optional_buffs[0]["modifiers"][0]["effect_type"], "NaturalArmor");
    assert_eq!(optional_buffs[3]["modifiers"][0]["requirements"][0]["req_type"], "Stance");
}

#[tokio::test]
async fn sentient_gems_list_by_name() {
    let (status, _, json) = get_list_rows("/v1/sentient-gems").await;
    assert_eq!(status, StatusCode::OK);
    let sentient_gems = json.as_array().unwrap();
    let names: Vec<&str> = sentient_gems.iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["Sentient Jewel of the Hopeful", "Sentient Jewel of the Inquisitive", "Sentient Jewel of the Resolute"]
    );
    assert_eq!(sentient_gems[2]["icon"], "SentientJewel_Blue");
    assert_eq!(sentient_gems[2]["description"], "Voiced by: Ally Murphy");
}

#[tokio::test]
async fn aliased_titles_agree_across_every_effect_owner() {
    let cases = [
        ("Quiet Deception", "Quiet Deception +{1}", true, "Quiet Deception +5"),
        ("Typed Deception", "%b1 Typed Deception +{1}", false, "Insightful Typed Deception +5"),
    ];
    let path = fixture_db_path_with_data_edits("alias-title-parity", |root| {
        let append = |relative: &str, suffix: &str| {
            let path = input_file(root, relative);
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{original}\n{suffix}")).unwrap();
        };
        for (alias, template, omits, _) in cases {
            let omitted_type = if omits { "omits_bonus_type = true\n" } else { "" };
            append(
                "effects/improved-deception.toml",
                &format!("[[alias]]\nname = {alias:?}\nverbose_name_template = {template:?}\n{omitted_type}"),
            );
            let name = format!("{alias} Carrier");
            let slug = ddo_model::identity::slug(&name);
            let link = format!("alias = {alias:?}\nbonus_type = 'Insight'\nvalue = 5\n");
            for (directory, content) in [
                (
                    "gear",
                    format!("name = {name:?}\nslot = 'Ring'\nminimum_level = 8\nitem_category = 'Jewelry'\n[[effect]]\nname = 'Improved Deception'\n{link}\n[[socket]]\nslot = 'upgrade: tier 2 (test upgrade altar)'\nset = {name:?}\n"),
                ),
                (
                    "sockets/upgrade-tier-2-test-upgrade-altar",
                    format!("name = {name:?}\nlabel = 'upgrade: tier 2 (test upgrade altar)'\n[[option]]\nname = {alias:?}\n[[option.effect]]\neffect = 'Improved Deception'\n{link}"),
                ),
                (
                    "augments",
                    format!("name = {name:?}\ndescription = {alias:?}\nfamily = 'Named'\nmin_level = 8\n[[effect]]\nname = 'Improved Deception'\n{link}\n[[slot]]\nslot = 'red'\n"),
                ),
                (
                    "sets",
                    format!("name = {name:?}\n[[tier]]\nequipped_count = 2\n[[tier.effect]]\neffect = 'Improved Deception'\n{link}"),
                ),
            ] {
                let directory = root.join("packs/unsourced").join(directory);
                std::fs::create_dir_all(&directory).unwrap();
                std::fs::write(directory.join(format!("{slug}.toml")), content).unwrap();
            }
            append(
                "characters/feats/other.toml",
                &format!("[[row]]\nname = {name:?}\nacquire = 'Train'\n[[row.effect]]\neffect = 'Improved Deception'\n{link}"),
            );
            let directory = root.join("packs/shared/crafting").join(&slug);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("crafting.toml"),format!("name={name:?}\npage='https://ddowiki.com/page/Test'\ncitation=[]\n[[recipe_group]]\nname='Alias step'\n[[recipe_group.effect]]\neffect='Improved Deception'\n{link}")).unwrap();
        }
    });
    let db = rusqlite::Connection::open(&path).unwrap();
    let state = AppState::open(&path).unwrap();
    for owner_kind in ddo_model::enums::EffectOwner::ALL
        .into_iter()
        .filter(|owner| !matches!(owner, ddo_model::enums::EffectOwner::SocketOption))
    {
        let (table, column) = owner_kind.table();
        let lines = ddo_api::served_effect_lines(&db, table, column).unwrap();
        for (alias, _, _, expected) in cases {
            let matching = lines
                .iter()
                .flat_map(|(owner, lines)| lines.iter().map(move |(_, line)| (*owner, line)))
                .filter(|(_, line)| line["name"] == alias)
                .collect::<Vec<_>>();
            assert_eq!(matching.len(), 1, "{owner_kind:?}: {alias}");
            let (owner, line) = matching[0];
            assert_eq!(line["verbose_name"], expected, "{owner_kind:?}");
            if owner_kind == ddo_model::enums::EffectOwner::Feat {
                let (status, _, detail) = get_from(state.clone(), &format!("/v1/feats/{owner}")).await;
                assert_eq!(status, StatusCode::OK);
                let bonuses = detail["bonuses"].as_array().unwrap();
                assert_eq!(bonuses.len(), 1);
                assert_eq!(bonuses[0]["description"], format!("{expected}: {}", line["description"].as_str().unwrap()));
            }
        }
    }
}

#[tokio::test]
async fn feat_bonus_description_titles_match_enchantment_lines() {
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let lines = ddo_api::served_effect_lines(&db, "feat_effects", "feat_id").unwrap();
    let mut checked = 0;
    for (owner, owner_lines) in lines {
        let (status, _, detail) = get(&format!("/v1/feats/{owner}")).await;
        assert_eq!(status, StatusCode::OK);
        for bonus in detail["bonuses"].as_array().unwrap() {
            let Some(description) = bonus["description"].as_str() else { continue };
            assert!(
                owner_lines.iter().any(|(_, line)| line["effect"]["id"] == bonus["effect"]["id"]
                    && description.starts_with(&format!("{}: ", line["verbose_name"].as_str().unwrap()))),
                "{}: {bonus}",
                detail["name"]
            );
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[tokio::test]
async fn feat_bonus_references_match_the_granting_effect() {
    let (_, _, feats) = get_list_rows("/v1/feats").await;
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let mut checked_bonuses = 0;
    for feat in feats.as_array().unwrap() {
        let (_, _, detail) = get(&format!("/v1/feats/{}", feat["id"])).await;
        for bonus in detail["bonuses"].as_array().unwrap() {
            let effect_id = bonus["effect"]["id"].as_i64().expect("a feat bonus references its granting effect");
            let (status, _, effect) = get(&format!("/v1/effects/{effect_id}")).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(bonus["effect"]["slug"], effect["slug"]);
            assert_eq!(bonus["effect"]["name"], effect["name"]);
            let is_granted: bool = db
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM owner_bonuses ob JOIN effects s ON s.id = ob.stat_id
                 WHERE ob.owner_kind = 'feat' AND ob.owner_id = ?1 AND COALESCE(ob.via_effect_id, ob.stat_id) = ?2
                   AND s.name = ?3 AND ob.amount = ?4)",
                    rusqlite::params![
                        feat["id"].as_i64().unwrap(),
                        effect_id,
                        bonus["stat"]["name"].as_str().unwrap(),
                        bonus["value"].as_i64().unwrap()
                    ],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(is_granted, "{}: {bonus}", feat["name"]);
            checked_bonuses += 1;
        }
    }
    assert!(checked_bonuses > 0);
}

#[tokio::test]
async fn feat_attacks_carry_cooldown_and_their_bonuses() {
    let (_, _, feats) = get("/v1/feats?q=improved+feint").await;
    let id = feats["feats"][0]["id"].as_i64().unwrap();
    let (_, _, feat) = get(&format!("/v1/feats/{id}")).await;
    assert_eq!(feat["attack"]["cooldown_seconds"], 6);
    assert_eq!(feat["attack"]["duration_seconds"], 4);
    assert_eq!(feat["follow_on_modifiers"][0]["effect_type"], "AllowSneakAttack");
    assert_eq!(feat["this_attack_modifiers"][0]["effect_type"], "BonusDamagePercent");
    assert_eq!(feat["this_attack_modifiers"][0]["amounts"], serde_json::json!([20]));

    let (_, _, enhancement_trees) = get_list_rows("/v1/enhancement-trees").await;
    let kensei = enhancement_trees.as_array().unwrap().iter().find(|t| t["name"] == "Kensei").unwrap();
    let (_, _, enhancement_tree) = get(&format!("/v1/enhancement-trees/{}", kensei["id"])).await;
    let enhancements = enhancement_tree["enhancements"].as_array().unwrap();
    let reed = enhancements.iter().find(|e| e["internal_name"] == "KenseiReedInTheWind").unwrap();
    assert_eq!(reed["this_attack_modifiers"][0]["amounts"], serde_json::json!([20, 40, 60]));
    assert_eq!(reed["attack"]["cooldown_seconds"], 8);
    let shattering = enhancements.iter().find(|e| e["internal_name"] == "KenseiShatteringStrike").unwrap();
    assert_eq!(shattering["selections"][1]["this_attack_modifiers"][0]["effect_type"], "BonusDamagePercent");
}

#[tokio::test]
async fn crafting_system_filter_finds_made_and_upgraded_items() {
    let (_, _, original_orb) = get("/v1/items/thunder-forged-orb").await;
    let (_, _, original_docent) = get("/v1/items/docent-of-defiance").await;
    assert_eq!(original_docent["crafting_systems"], serde_json::json!([]));
    assert_eq!(original_orb["crafting_systems"][0]["slug"], "thunder-forged");
    let pack_query =
        serde_urlencoded::to_string([("pack", "The Necropolis, Part 3"), ("q", "Docent of Defiance")]).unwrap();
    let unchanged_queries = [
        (format!("/v1/items?{pack_query}"), 1),
        ("/v1/items?quest=the-cursed-crypt&q=Docent+of+Defiance".to_string(), 1),
        ("/v1/items?pack=Magic+of+Myth+Drannor&q=Docent+of+Defiance".to_string(), 0),
    ];
    let mut original_pages = Vec::new();
    for (query, expected_total) in &unchanged_queries {
        let (status, _, page) = get(query).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], *expected_total);
        if *expected_total > 0 {
            assert!(!page["items"][0]["packs"][0]["name"].as_str().unwrap().is_empty());
        }
        original_pages.push(page);
    }
    let state = fixture_state_with_data_edits("crafting-reach", |root| {
        let original = input_file(root, "packs/shared/crafting/nearly-finished/crafting.toml");
        let contents = std::fs::read_to_string(&original).unwrap();
        let moved = root.join("packs/magic-of-myth-drannor/crafting/nearly-finished/crafting.toml");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::write(moved, format!("pack = \"Magic of Myth Drannor\"\n{contents}")).unwrap();
        std::fs::remove_file(original).unwrap();
        for relative in [
            "packs/shared/crafting/thunder-forged/gear/thunder-forged-orb.toml",
            "packs/the-necropolis-part-3/quests/the-cursed-crypt/gear/docent-of-defiance.toml",
            "packs/unsourced/gear/fried-sword-fish.toml",
        ] {
            let path = input_file(root, relative);
            let mut contents = std::fs::read_to_string(&path).unwrap();
            contents.push_str("\n[[socket]]\nslot = \"crafting: nearly finished\"\n");
            if relative.ends_with("thunder-forged-orb.toml") {
                contents.push_str("\n[[socket]]\nslot = \"crafting: nearly finished\"\n\n[[socket]]\nslot = \"crafting: finishing touch\"\n");
            }
            if relative.ends_with("fried-sword-fish.toml") {
                contents = format!("is_legacy = true\n{contents}");
            }
            std::fs::write(path, contents).unwrap();
        }
        let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
        let contents = std::fs::read_to_string(&path).unwrap();
        let recipe_step = "recipe_group = \"Catalyst upgrade\"\n";
        assert_eq!(contents.matches(recipe_step).count(), 1);
        std::fs::write(
            path,
            contents.replace(recipe_step, &format!("{recipe_step}grants_slot = \"crafting: nearly finished\"\n")),
        )
        .unwrap();
    });
    for (slug, original) in [("thunder-forged-orb", original_orb), ("docent-of-defiance", original_docent)] {
        let (status, _, detail) = get_from(state.clone(), &format!("/v1/items/{slug}")).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        for field in ["crafting_systems", "sources", "adventure_packs"] {
            assert_eq!(detail[field], original[field], "{slug}: {field}");
        }
    }
    for ((query, _), original) in unchanged_queries.iter().zip(original_pages) {
        let (status, _, page) = get_from(state.clone(), query).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page, original, "{query}");
    }
    let (status, _, upgraded) = get_from(state.clone(), "/v1/items?crafting_system=nearly-finished&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{upgraded}");
    let upgraded_slugs =
        upgraded["items"].as_array().unwrap().iter().map(|item| item["slug"].as_str().unwrap()).collect::<Vec<_>>();
    for slug in ["thunder-forged-orb", "docent-of-defiance"] {
        assert_eq!(upgraded_slugs.iter().filter(|found| **found == slug).count(), 1, "{slug}: {upgraded}");
    }
    assert!(!upgraded_slugs.contains(&"fried-sword-fish"));
    let (status, _, with_legacy) =
        get_from(state.clone(), "/v1/items?crafting_system=nearly-finished&include_legacy=true&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{with_legacy}");
    assert!(with_legacy["items"].as_array().unwrap().iter().any(|item| item["slug"] == "fried-sword-fish"));
    let (status, _, both) = get_from(
        state.clone(),
        "/v1/items?crafting_system=thunder-forged&crafting_system=nearly-finished&crafting_system_match=all",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{both}");
    assert_eq!(both["total"], 1);
    assert_eq!(both["items"][0]["slug"], "thunder-forged-orb");
    let (status, _, sorted) = get_from(state.clone(), "/v1/items?sort=crafting_system&sort=name&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{sorted}");
    let sorted_items = sorted["items"].as_array().unwrap();
    let upgraded_position = sorted_items.iter().position(|item| item["slug"] == "docent-of-defiance").unwrap();
    let uncrafted_position = sorted_items.iter().position(|item| item["slug"] == "alarphons-staff").unwrap();
    assert!(upgraded_position < uncrafted_position, "upgraded items must precede items with no crafting system");
    for (system, only_item) in [("thunder-forged", "thunder-forged-orb"), ("catalyst-crafting", "visor-of-fraz-urbluu")]
    {
        let (status, _, made) = get_from(state.clone(), &format!("/v1/items?crafting_system={system}")).await;
        assert_eq!(status, StatusCode::OK, "{made}");
        assert_eq!(made["total"], 1, "{system}: {made}");
        assert_eq!(made["items"][0]["slug"], only_item);
    }
    let (status, _, system) = get_from(state, "/v1/crafting-systems/nearly-finished").await;
    assert_eq!(status, StatusCode::OK, "{system}");
    assert_eq!(system["item_count"], upgraded["total"]);
}

#[tokio::test]
async fn every_crafting_system_count_equals_its_filter_total() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, page) = get_from(state.clone(), "/v1/crafting-systems?limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let systems = page["crafting_systems"].as_array().unwrap();
    assert!(!systems.is_empty());
    assert_eq!(page["total"], systems.len());
    for system in systems {
        let query = serde_urlencoded::to_string([("crafting_system", system["slug"].as_str().unwrap())]).unwrap();
        let (status, _, items) = get_from(state.clone(), &format!("/v1/items?{query}&limit=1")).await;
        if system["item_count"] == 0 {
            assert_eq!(status, StatusCode::BAD_REQUEST, "{system}: {items}");
        } else {
            assert_eq!(status, StatusCode::OK, "{system}: {items}");
            assert_eq!(system["item_count"], items["total"], "{system}");
        }
    }
}

#[tokio::test]
async fn crafting_system_has_items_matches_counts_on_lists_and_details() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, all) = get_from(state.clone(), "/v1/crafting-systems?limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let systems = all["crafting_systems"].as_array().unwrap();
    assert_eq!(all["total"], systems.len());
    for system in systems {
        let expected = system["item_count"].as_i64().unwrap() > 0;
        assert_eq!(system["has_items"], expected, "{system}");
        let (status, _, detail) =
            get_from(state.clone(), &format!("/v1/crafting-systems/{}", system["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        assert_eq!(detail["has_items"], expected, "{detail}");
    }
    for has_items in [false, true] {
        let expected = systems.iter().filter(|system| system["has_items"] == has_items).cloned().collect::<Vec<_>>();
        assert!(!expected.is_empty());
        let (status, _, filtered) =
            get_from(state.clone(), &format!("/v1/crafting-systems?has_items={has_items}&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{filtered}");
        assert_eq!(filtered["total"], expected.len());
        assert_eq!(filtered["crafting_systems"], serde_json::json!(expected));
        let (status, _, page) =
            get_from(state.clone(), &format!("/v1/crafting-systems?has_items={has_items}&limit=1&offset=1")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], expected.len());
        assert_eq!(page["crafting_systems"], serde_json::json!([expected[1]]));
    }
    for descending in [false, true] {
        let sort = if descending { "-has_items" } else { "has_items" };
        let (status, _, sorted) =
            get_from(state.clone(), &format!("/v1/crafting-systems?sort={sort}&sort=name&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{sorted}");
        let mut expected = systems.clone();
        expected.sort_by_key(|system| system["has_items"].as_bool().unwrap() != descending);
        assert_eq!(sorted["crafting_systems"], serde_json::json!(expected));
    }
    let (status, _, malformed) = get_from(state, "/v1/crafting-systems?has_items=maybe").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{malformed}");
}

#[tokio::test]
async fn crafting_item_facts_state_generic_systems_and_derive_named_systems() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (_, _, listing) = get_from(state.clone(), "/v1/crafting-systems?limit=10000").await;
    for (slug, expected) in [
        ("deck-of-many-curses", [false, true, true, true]),
        ("reaper-forge", [false, true, true, true]),
        ("rune-arm-reset", [false, true, true, true]),
        ("handwraps-to-collar-conversion", [false, true, true, true]),
        ("trapmaking", [false, false, false, false]),
        ("thieves-tools-construction", [false, true, false, true]),
        ("soulforge", [false, true, false, false]),
        ("nearly-finished", [true, true, true, false]),
        ("dampened", [true, true, true, false]),
        ("epic-crafting", [true, true, true, false]),
        ("legendary-crafting", [true, true, true, false]),
        ("nebula-fragment-crafting", [true, true, true, false]),
        ("stone-of-change", [true, true, true, true]),
        ("catalyst-crafting", [true, true, true, false]),
    ] {
        let row = listing["crafting_systems"].as_array().unwrap().iter().find(|row| row["slug"] == slug).unwrap();
        let (status, _, detail) = get_from(state.clone(), &format!("/v1/crafting-systems/{slug}")).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        for (field, expected) in
            ["has_items", "has_item_input", "has_item_output", "can_apply_to_any_item"].into_iter().zip(expected)
        {
            assert_eq!(row[field], expected, "{slug}.{field}: {row}");
            assert_eq!(detail[field], expected, "{slug}.{field}: {detail}");
        }
    }
}

#[tokio::test]
async fn crafting_item_input_reads_every_step_cost() {
    for (tier, expected) in [(None, false), (Some("any"), true), (Some("heroic"), true), (Some("epic"), true)] {
        let state = fixture_state_with_data_edits(&format!("item-input-{tier:?}"), |root| {
            let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
            let contents = std::fs::read_to_string(&path)
                .unwrap()
                .replace("[[recipe.ingredient]]\nitem = \"Acrobat's Ring\"\nquantity = 1\n", "");
            let costs = tier.map_or(String::new(), |tier| {
                format!("[[recipe_group.cost]]\ntier='{tier}'\nitem=\"Acrobat's Ring\"\nquantity=1\n")
            });
            std::fs::write(path, contents.replace("[[citation]]", &format!("{costs}\n[[citation]]"))).unwrap();
        });
        let (status, _, system) = get_from(state, "/v1/crafting-systems/catalyst-crafting").await;
        assert_eq!(status, StatusCode::OK, "{system}");
        assert_eq!(system["has_item_input"], expected, "{tier:?}: {system}");
        assert_eq!(system["has_item_output"], true);
        assert_eq!(system["can_apply_to_any_item"], false);
    }
}

#[tokio::test]
async fn crafting_item_input_counts_marked_recipe_and_group_ingredients() {
    for cost_owner in ["recipe", "step", "step without recipes"] {
        for is_item_placeholder in [true, false] {
            let state = fixture_state_with_data_edits(
                &format!("placeholder-{cost_owner}-{is_item_placeholder}"),
                |root| {
                    let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
                    let mut contents = std::fs::read_to_string(&path)
                        .unwrap()
                        .replace("[[recipe.ingredient]]\nitem = \"Acrobat's Ring\"\nquantity = 1\n", "");
                    if cost_owner != "recipe" {
                        contents =
                            contents.replace("[[recipe.ingredient]]\ningredient = \"Abyssal Gem\"\nquantity = 1\n", "");
                        let step = if cost_owner == "step without recipes" {
                            "[[recipe_group]]\nname='Unused base input'\n"
                        } else {
                            ""
                        };
                        contents = contents.replace(
                            "[[citation]]",
                            &format!(
                                "{step}[[recipe_group.cost]]\ntier='any'\ningredient='Abyssal Gem'\nquantity=1\n\n[[citation]]"
                            ),
                        );
                    }
                    std::fs::write(path, contents).unwrap();
                    if is_item_placeholder {
                        let path =
                            input_file(root, "packs/shared/crafting/catalyst-crafting/ingredients/abyssal-gem.toml");
                        let contents = std::fs::read_to_string(&path).unwrap();
                        std::fs::write(path, format!("is_item_placeholder = true\n{contents}")).unwrap();
                    }
                },
            );
            let db = rusqlite::Connection::open(state.db_path()).unwrap();
            let mut consumers = db.prepare("SELECT system.slug FROM crafting_systems system WHERE system.id IN (
                SELECT recipe.system_id FROM crafting_recipe_ingredients cost
                JOIN crafting_recipes recipe ON recipe.id=cost.recipe_id
                JOIN crafting_ingredients ingredient ON ingredient.id=cost.ingredient_id WHERE ingredient.is_item_placeholder
                UNION SELECT step.system_id FROM crafting_recipe_group_costs cost
                JOIN crafting_recipe_groups step ON step.id=cost.recipe_group_id
                JOIN crafting_ingredients ingredient ON ingredient.id=cost.ingredient_id WHERE ingredient.is_item_placeholder
            ) ORDER BY system.slug").unwrap().query_map([], |row| row.get::<_, String>(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
            if is_item_placeholder {
                assert!(consumers.iter().any(|slug| slug == "catalyst-crafting"), "{cost_owner}");
            } else {
                assert!(consumers.is_empty(), "{cost_owner}: {consumers:?}");
                consumers.push("catalyst-crafting".into());
            }
            let (status, _, listing) = get_from(state.clone(), "/v1/crafting-systems?limit=10000").await;
            assert_eq!(status, StatusCode::OK, "{listing}");
            for slug in consumers {
                let row =
                    listing["crafting_systems"].as_array().unwrap().iter().find(|row| row["slug"] == slug).unwrap();
                let (status, _, detail) = get_from(state.clone(), &format!("/v1/crafting-systems/{slug}")).await;
                assert_eq!(status, StatusCode::OK, "{detail}");
                for system in [row, &detail] {
                    assert_eq!(
                        system["has_item_input"], is_item_placeholder,
                        "{cost_owner}, is_item_placeholder={is_item_placeholder}: {system}"
                    );
                    assert_eq!(system["has_items"], true);
                    assert_eq!(system["has_item_output"], true);
                    assert_eq!(system["can_apply_to_any_item"], false);
                }
            }
        }
    }
}

#[tokio::test]
async fn item_crafting_filter_lists_only_systems_reaching_non_legacy_items() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, all) = get_from(state.clone(), "/v1/crafting-systems?limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let accepted = all["crafting_systems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|system| system["item_count"].as_i64().unwrap() > 0)
        .map(|system| system["slug"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join(", ");
    for slug in [
        "trapmaking",
        "thieves-tools-construction",
        "deck-of-many-curses",
        "reaper-forge",
        "soulforge",
        "handwraps-to-collar-conversion",
        "rune-arm-reset",
    ] {
        let (status, _, rejected) = get_from(state.clone(), &format!("/v1/items?crafting_system={slug}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{slug}: {rejected}");
        assert_eq!(rejected["error"], format!("unknown crafting_system {slug:?}; accepted values: {accepted}"));
        let (status, _, augments) = get_from(state.clone(), &format!("/v1/augments?crafting_system={slug}")).await;
        assert_eq!(status, StatusCode::OK, "{slug}: {augments}");
    }
}

#[tokio::test]
async fn item_crafting_filter_requires_non_legacy_items_for_every_address() {
    let state = fixture_state_with_data_edits("legacy-only-crafting-system", |root| {
        let path = input_file(root, "packs/unsourced/gear/fried-sword-fish.toml");
        let contents = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            path,
            format!(
                "is_legacy = true\n{contents}\n[[source]]\nkind = \"crafting_system\"\nname = \"Deck of Many Curses\"\n"
            ),
        )
        .unwrap();
        std::fs::write(root.join("redirects.toml"), "[[redirect]]\nkind = \"crafting-systems\"\nfrom = \"former-deck\"\nto = \"deck-of-many-curses\"\nsince = \"2026-11-15\"\n").unwrap();
    });
    let (status, _, deck) = get_from(state.clone(), "/v1/crafting-systems/deck-of-many-curses").await;
    assert_eq!(status, StatusCode::OK, "{deck}");
    assert_eq!(deck["item_count"], 0);
    let addresses = ["deck-of-many-curses".to_string(), "former-deck".to_string(), deck["id"].to_string()];
    for address in addresses {
        for prefix in ["", "crafting_system=thunder-forged&"] {
            for tail in
                ["", "&include_legacy=true", "&crafting_system=missing-system", "&crafting_system=thunder-forged"]
            {
                let (status, _, rejected) =
                    get_from(state.clone(), &format!("/v1/items?{prefix}crafting_system={address}{tail}")).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{prefix}{address}{tail}: {rejected}");
                assert!(
                    rejected["error"]
                        .as_str()
                        .unwrap()
                        .starts_with(&format!("unknown crafting_system {address:?}; accepted values: ")),
                    "{rejected}"
                );
            }
        }
        let (status, _, accepted) = get_from(state.clone(), &format!("/v1/augments?crafting_system={address}")).await;
        assert_eq!(status, StatusCode::OK, "{accepted}");
    }
}

#[tokio::test]
async fn crafting_system_list_query_count_does_not_grow_with_rows() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state();
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(_, _) = event {
                        QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let mut counts = Vec::new();
    for limit in [1, 12] {
        QUERY_COUNT.store(0, Ordering::SeqCst);
        let (status, _, page) = get_from(state.clone(), &format!("/v1/crafting-systems?limit={limit}")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["crafting_systems"].as_array().unwrap().len(), limit);
        counts.push(QUERY_COUNT.load(Ordering::SeqCst));
    }
    assert_eq!(counts, [3, 3]);
}

#[tokio::test]
async fn item_filter_vocabularies_serve_each_value_with_its_non_legacy_item_count() {
    let (status, _, abilities_page) = get("/v1/weapon-abilities").await;
    assert_eq!(status, StatusCode::OK, "{abilities_page}");
    let abilities = abilities_page["weapon_abilities"].as_array().unwrap();
    let names = abilities.iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>();
    let game_order = ddo_model::stats::STATS
        .iter()
        .filter(|stat| stat.category == ddo_model::enums::StatCategory::Ability)
        .map(|stat| stat.name)
        .collect::<Vec<_>>();
    assert_eq!(names, game_order);
    for (sort_order, ability) in abilities.iter().enumerate() {
        assert_eq!(ability["sort_order"], sort_order);
    }
    assert_eq!(abilities[0]["attack_item_count"], 8);
    assert_eq!(abilities[0]["damage_item_count"], 8);
    assert_eq!(abilities[1]["attack_item_count"], 5);
    for ability in [&abilities[3], &abilities[5]] {
        assert_eq!(ability["attack_item_count"], 1);
        assert_eq!(ability["damage_item_count"], 1);
    }

    let (_, _, items_page) = get("/v1/items?limit=10000").await;
    let mut details = Vec::new();
    for item in items_page["items"].as_array().unwrap() {
        let (status, _, detail) = get(&format!("/v1/items/{}", item["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        assert_eq!(detail["is_legacy"], false);
        details.push(detail);
    }
    for ability in abilities {
        for role in ["attack", "damage"] {
            let count = details
                .iter()
                .filter(|item| {
                    item["weapon"][format!("{role}_abilities")]
                        .as_array()
                        .is_some_and(|names| names.contains(&ability["name"]))
                })
                .count();
            assert_eq!(ability[format!("{role}_item_count")], count, "{ability} {role}");
        }
    }
    let (status, _, materials_page) = get("/v1/item-materials?limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{materials_page}");
    let materials = materials_page["item_materials"].as_array().unwrap();
    assert_eq!(materials.iter().find(|row| row["name"] == "Steel").unwrap()["item_count"], 21);
    for material in materials {
        assert!(material.get("id").is_none(), "material serves an id: {material}");
        assert!(material.get("slug").is_none(), "material serves a slug: {material}");
        let count = details.iter().filter(|item| item["material"] == material["name"]).count();
        assert_eq!(material["item_count"], count, "{material}");
    }
    let (_, _, sockets_page) = get("/v1/augment-slot-types?limit=10000").await;
    let sockets = sockets_page["augment_slot_types"].as_array().unwrap();
    for socket in sockets {
        let count = details
            .iter()
            .filter(|item| item_slots(item).into_iter().any(|slot| slot["slot_type"]["name"] == socket["name"]))
            .count();
        assert_eq!(socket["item_count"], count, "{socket}");
    }
    for families in [vec!["standard"], vec!["standard", "dino"]] {
        let query =
            serde_urlencoded::to_string(families.iter().map(|family| ("family", family)).collect::<Vec<_>>()).unwrap();
        let (status, _, page) = get(&format!("/v1/augment-slot-types?{query}&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let expected = sockets
            .iter()
            .filter(|socket| families.contains(&socket["family"].as_str().unwrap()))
            .cloned()
            .collect::<Vec<_>>();
        assert!(!expected.is_empty());
        assert_eq!(page["augment_slot_types"], serde_json::json!(expected));
        assert_eq!(page["total"], expected.len());
    }
    let (status, _, unknown) = get("/v1/augment-slot-types?family=unknown").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let families =
        sockets.iter().map(|socket| socket["family"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        unknown["error"],
        format!("unknown family \"unknown\"; accepted values: {}", families.into_iter().collect::<Vec<_>>().join(", "))
    );

    let (_, _, systems_page) = get("/v1/crafting-systems?limit=10000").await;
    for system in systems_page["crafting_systems"].as_array().unwrap() {
        let (status, _, detail) = get(&format!("/v1/crafting-systems/{}", system["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        let filled_slots = detail["recipe_groups"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|step| step["socket"]["name"].as_str())
            .collect::<Vec<_>>();
        let count = details
            .iter()
            .filter(|item| {
                item["crafting_systems"].as_array().unwrap().iter().any(|source| source["slug"] == system["slug"])
                    || item_slots(item)
                        .into_iter()
                        .any(|socket| filled_slots.contains(&socket["slot_type"]["name"].as_str().unwrap()))
            })
            .count();
        assert_eq!(system["item_count"], count, "{system}");
        assert_eq!(detail["item_count"], count, "{system}");
        if system["slug"] == "thunder-forged" {
            assert_eq!(count, 1);
        }
    }
}

#[tokio::test]
async fn slot_order_changes_when_an_item_can_gain_a_second_group() {
    for (grants_second, statement, expected) in [
        (false, None, serde_json::json!("any")),
        (true, None, serde_json::Value::Null),
        (false, Some("sequential"), serde_json::json!("sequential")),
    ] {
        let state = fixture_state_with_data_edits(
            &format!("derived-slot-order-{grants_second}-{statement:?}"),
            |root| {
                let slots = input_file(root, "effects/augment-slot-types.toml");
                let mut types = std::fs::read_to_string(&slots).unwrap();
                for name in ["first", "second"] {
                    types.push_str(&format!("\n[[row]]\nfamily='crafting'\nlabel='crafting: structural {name}'\nvariant='structural {name}'\n"));
                }
                std::fs::write(slots, types).unwrap();
                let item =
                    input_file(root, "packs/shared/crafting/test-upgrade-altar/gear/second-test-crafted-ring.toml");
                let item_text = std::fs::read_to_string(&item).unwrap();
                std::fs::write(item, format!("{item_text}\n[[socket]]\nslot='crafting: structural first'\n")).unwrap();
                let system = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
                let mut system_text = std::fs::read_to_string(&system).unwrap();
                if let Some(order) = statement {
                    system_text = format!("slot_order='{order}'\n{system_text}");
                }
                for name in ["first", "second"] {
                    system_text.push_str(&format!(
                        "\n[[recipe_group]]\nname='Structural {name}'\nslot='crafting: structural {name}'\n"
                    ));
                }
                if grants_second {
                    system_text.push_str("\n[[recipe]]\noption='Grant structural second'\ntier='any'\nrecipe_group='Structural first'\ngrants_slot='crafting: structural second'\n");
                }
                std::fs::write(system, system_text).unwrap();
            },
        );
        let (_, _, detail) = get_from(state.clone(), "/v1/crafting-systems/catalyst-crafting").await;
        assert_eq!(detail["slot_order"], expected, "grant={grants_second}, statement={statement:?}");
        let (_, _, page) = get_from(state, "/v1/crafting-systems?sort=slot_order&limit=100").await;
        let row =
            page["crafting_systems"].as_array().unwrap().iter().find(|row| row["slug"] == "catalyst-crafting").unwrap();
        assert_eq!(row["slot_order"], expected);
    }
}

#[tokio::test]
async fn crafting_slot_order_is_served_on_rows_and_details() {
    let (_, _, page) = get("/v1/crafting-systems?limit=100").await;
    for system in page["crafting_systems"].as_array().unwrap() {
        let expected = match system["slug"].as_str().unwrap() {
            "alchemical-crafting" | "mikrom-sum" | "nearly-finished" | "thunder-forged" => {
                serde_json::json!("sequential")
            }
            "catalyst-crafting"
            | "deck-of-many-curses"
            | "heroic-green-steel"
            | "dinosaur-bone-crafting"
            | "essence-crafting"
            | "fountain-of-necrotic-might"
            | "slave-lords-crafting"
            | "test-upgrade-altar"
            | "viktranium-experiment-crafting" => serde_json::json!("any"),
            other => panic!("add the slot-order expectation for fixture system {other}"),
        };
        assert_eq!(system.get("slot_order"), Some(&expected), "{system}");
        let (_, _, detail) = get(&format!("/v1/crafting-systems/{}", system["slug"].as_str().unwrap())).await;
        assert_eq!(detail.get("slot_order"), system.get("slot_order"));
    }
    for order in ["sequential", "any"] {
        let state = fixture_state_with_data_edits(&format!("slot-order-{order}"), |root| {
            let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("slot_order = '{order}'\n{original}")).unwrap();
        });
        let (status, _, page) = get_from(state.clone(), "/v1/crafting-systems?sort=slot_order&limit=100").await;
        assert_eq!(status, StatusCode::OK);
        let row =
            page["crafting_systems"].as_array().unwrap().iter().find(|row| row["slug"] == "catalyst-crafting").unwrap();
        let (status, _, detail) = get_from(state, "/v1/crafting-systems/catalyst-crafting").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(row["slot_order"], order);
        assert_eq!(detail["slot_order"], order);
    }
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = &spec["components"]["schemas"];
    let field = &schemas["CraftingSystemsDetailResponse"]["properties"]["slot_order"];
    assert_eq!(field, &schemas["CraftingSystemsPageResponseCraftingSystemsEntry"]["properties"]["slot_order"]);
    assert_eq!(field["enum"], serde_json::json!(["sequential", "any", null]));
}

#[tokio::test]
async fn crafting_systems_list_their_families_and_counts() {
    let (status, _, json) = get_list_rows("/v1/crafting-systems").await;
    assert_eq!(status, StatusCode::OK);
    let crafting_systems = json.as_array().unwrap();
    let names: Vec<&str> = crafting_systems.iter().map(|system| system["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "Alchemical Crafting",
            "Catalyst Crafting",
            "Deck of Many Curses",
            "Dinosaur Bone crafting",
            "Essence Crafting",
            "Fountain of Necrotic Might",
            "Heroic Green Steel",
            "Mikrom Sum",
            "Nearly Finished",
            "Slave Lords Crafting",
            "Test Upgrade Altar",
            "Thunder-Forged",
            "Viktranium Experiment Crafting"
        ]
    );
    let crafting_system = crafting_systems.iter().find(|row| row["name"] == "Heroic Green Steel").unwrap();
    assert!(crafting_system["id"].is_number());
    assert_eq!(crafting_system["name"], "Heroic Green Steel");
    assert_eq!(crafting_system["page"], "https://ddowiki.com/page/Green_Steel_items");
    assert!(crafting_system["pack"].is_null());
    assert_eq!(crafting_system["npc"], "Altar of Invasion, Inside Caught in the Web");
    assert_eq!(crafting_system["families"], serde_json::json!(["Greensteel_Heroic"]));
    assert_eq!(crafting_system["item_count"], 0);
    assert_eq!(
        (&crafting_system["ingredient_count"], &crafting_system["recipe_count"]),
        (&serde_json::json!(4), &serde_json::json!(3))
    );
    let upgrade_system = crafting_systems.iter().find(|row| row["name"] == "Test Upgrade Altar").unwrap();
    assert_eq!(upgrade_system["name"], "Test Upgrade Altar");
    assert_eq!(upgrade_system["families"], serde_json::json!([]));
}

#[tokio::test]
async fn socket_options_use_own_links_and_never_guess_among_several_step_recipes() {
    for unlinked_count in 0..=2 {
        let state = fixture_state_with_data_edits(&format!("option-pricing-{unlinked_count}"), |root| {
            let path = input_file(root, "packs/shared/crafting/nearly-finished/crafting.toml");
            let mut contents = std::fs::read_to_string(&path).unwrap();
            for index in 0..unlinked_count {
                contents.push_str(&format!(
                    "\n[[recipe]]\noption = \"Uniform choice {index}\"\ntier = \"legendary\"\nrecipe_group = \"Nearly Finished\"\n"
                ));
            }
            contents.push_str(
                "\n[[recipe]]\noption = \"Other step\"\ntier = \"legendary\"\nrecipe_group = \"Almost There\"\n",
            );
            std::fs::write(path, contents).unwrap();
        });
        let (status, _, item) = get_from(state.clone(), "/v1/items/celestial-emerald-ring").await;
        assert_eq!(status, StatusCode::OK);
        let socket = item["crafting_slots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|socket| socket["slot_type"]["name"] == "crafting: nearly finished")
            .unwrap();
        let options = socket["options"].as_array().unwrap();
        assert!(options.len() > 1);
        for option in options {
            let expected = if option["name"] == "+8 Constitution" { vec!["Choose Constitution"] } else { vec![] };
            let recipes = option["crafting"]
                .as_array()
                .unwrap()
                .iter()
                .map(|recipe| recipe["option"].as_str().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(recipes, expected, "{} with {unlinked_count} unlinked group recipes", option["name"]);
        }
        let set_path = format!("/v1/socket-option-sets/{}", socket["option_set"]["slug"].as_str().unwrap());
        let (status, _, set) = get_from(state.clone(), &set_path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(socket["option_set"], entity_reference(&set));
        assert_eq!(set["options"], socket["options"]);
    }
}

#[tokio::test]
async fn exchange_recipe_groups_serve_consumed_outputs_on_the_group_and_its_recipes() {
    let state = fixture_state_with_data_edits("consumed-outputs", |root| {
        for (system, step_name, quantity) in
            [("nearly-finished", "Nearly Finished", 3_i64), ("thunder-forged", "Tier 1", 4_i64)]
        {
            let path = input_file(root, format!("packs/shared/crafting/{system}/crafting.toml"));
            let contents = std::fs::read_to_string(&path).unwrap();
            let prefix = format!("[[recipe_group]]\nname = {step_name:?}\n");
            assert!(contents.contains(&prefix));
            std::fs::write(path, contents.replacen(&prefix, &format!("{prefix}consumed_outputs = {quantity}\n"), 1))
                .unwrap();
        }
    });
    let (_, _, system) = get_from(state.clone(), "/v1/crafting-systems/test-upgrade-altar").await;
    let step = system["recipe_groups"].as_array().unwrap().iter().find(|step| step["name"] == "Item exchange").unwrap();
    assert_eq!(step["consumed_outputs"], 2);
    assert!(step["socket"].is_null());
    let recipe =
        system["recipes"].as_array().unwrap().iter().find(|recipe| recipe["recipe_group"] == "Item exchange").unwrap();
    assert_eq!(recipe["consumed_outputs"], 2);
    assert_eq!(recipe["cost"][0]["quantity"], 1);
    let (_, _, augments) = get_from(state.clone(), "/v1/augments?q=Blinding%20Fear").await;
    assert_eq!(augments["augments"][0]["crafting"][0]["consumed_outputs"], 4);
    let (_, _, item) = get_from(state, "/v1/items/celestial-emerald-ring").await;
    let socket = item["crafting_slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|socket| socket["slot_type"]["name"] == "crafting: nearly finished")
        .unwrap();
    let option =
        socket["options"].as_array().unwrap().iter().find(|option| option["name"] == "+8 Constitution").unwrap();
    assert_eq!(option["crafting"][0]["consumed_outputs"], 3);
}

#[tokio::test]
async fn recipe_costs_list_own_lines_before_inherited_ones() {
    let state = fixture_state_with_data_edits("any-step-cost", |root| {
        let path = input_file(root, "packs/shared/crafting/catalyst-crafting/crafting.toml");
        let mut contents = std::fs::read_to_string(&path).unwrap();
        contents.push_str("\n[[recipe_group]]\nname='Any cost'\n[[recipe_group.cost]]\ntier='any'\ningredient='Thread of Fate'\nquantity=1\n[[recipe_group.cost]]\ntier='any'\ningredient='Small Shard of Power'\nquantity=2\n[[recipe_group.cost]]\ntier='epic'\ningredient='Thread of Fate'\nquantity=3\n");
        for tier in ["heroic", "epic", "legendary", "any"] {
            contents
                .push_str(&format!("[[recipe]]\noption='{tier} default'\nrecipe_group='Any cost'\ntier='{tier}'\n"));
            contents.push_str(&format!("[[recipe]]\noption='{tier} addition'\nrecipe_group='Any cost'\ntier='{tier}'\n[[recipe.ingredient]]\nitem=\"Acrobat's Ring\"\nquantity=4\n"));
        }
        std::fs::write(path, contents).unwrap();
    });
    let (status, _, system) = get_from(state, "/v1/crafting-systems/catalyst-crafting").await;
    assert_eq!(status, StatusCode::OK);
    for tier in ["heroic", "epic", "legendary", "any"] {
        for has_own_cost in [false, true] {
            let option = format!("{tier} {}", if has_own_cost { "addition" } else { "default" });
            let recipe =
                system["recipes"].as_array().unwrap().iter().find(|recipe| recipe["option"] == option).unwrap();
            let actual = recipe["cost"]
                .as_array()
                .unwrap()
                .iter()
                .map(|cost| (cost["name"].as_str().unwrap(), cost["quantity"].as_i64().unwrap()))
                .collect::<Vec<_>>();
            let mut expected = Vec::new();
            if has_own_cost {
                expected.push(("Acrobat's Ring", 4));
            }
            if tier == "epic" {
                expected.push(("Thread of Fate", 3));
            } else {
                expected.extend([("Thread of Fate", 1), ("Small Shard of Power", 2)]);
            }
            assert_eq!(actual, expected, "{option}");
        }
    }
}

#[tokio::test]
async fn recipes_without_a_cost_for_their_grade_serve_an_empty_cost() {
    let state = fixture_state_with_data_edits("missing-step-grade", |root| {
        let path = input_file(root, "packs/shared/crafting/thunder-forged/crafting.toml");
        let mut contents = std::fs::read_to_string(&path).unwrap();
        contents.push_str("\n[[recipe]]\noption = \"No grade cost\"\ntier = \"heroic\"\nrecipe_group = \"Tier 1\"\n\n[[recipe]]\noption = \"No group cost\"\ntier = \"epic\"\n");
        std::fs::write(path, contents).unwrap();
    });
    let (_, _, system) = get_from(state, "/v1/crafting-systems/thunder-forged").await;
    for option in ["No grade cost", "No group cost"] {
        let recipe = system["recipes"].as_array().unwrap().iter().find(|recipe| recipe["option"] == option).unwrap();
        assert_eq!(recipe["cost"], serde_json::json!([]));
        if option == "No group cost" {
            assert!(recipe["recipe_group"].is_null());
            assert!(recipe["slot"].is_null());
        }
    }
}

#[tokio::test]
async fn retired_shared_socket_types_are_not_served_or_accepted() {
    let state = fixture_state();
    let (_, _, vocabulary) = get_from(state.clone(), "/v1/augment-slot-types?limit=10000").await;
    let accepted = vocabulary["augment_slot_types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    for (label, slug) in [
        ("crafting: attuned by heroism: tier 1", "crafting-attuned-by-heroism-tier-1"),
        ("crafting: attuned by heroism: tier 2", "crafting-attuned-by-heroism-tier-2"),
        ("crafting: upgradeable item", "crafting-upgradeable-item"),
        ("upgrade: tier 2", "upgrade-tier-2"),
        ("upgrade: tier 3", "upgrade-tier-3"),
    ] {
        assert!(!accepted.contains(&label), "retired label {label}");
        let (status, _, _) = get_from(state.clone(), &format!("/v1/augment-slot-types/{slug}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{slug}");
        let (status, _, response) =
            get_from(state.clone(), &format!("/v1/items?socket={}", label.replace(' ', "%20"))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"], format!("unknown socket {label:?}; accepted values: {}", accepted.join(", ")));
    }
    for label in ["upgrade: tier 2 (test upgrade altar)", "upgrade: tier 3 (test upgrade altar)"] {
        assert!(accepted.contains(&label), "split label {label}");
        let (status, _, response) =
            get_from(state.clone(), &format!("/v1/items?socket={}", label.replace(' ', "%20"))).await;
        assert_eq!(status, StatusCode::OK, "{response}");
        assert!(response["total"].as_u64().unwrap() > 0);
    }
}

#[tokio::test]
async fn every_served_socket_object_has_one_shape() {
    let router = app(fixture_state());
    let keys = ["crafting_system", "family", "id", "kind", "name", "qualifier", "slug", "variant"];
    let (_, _, vocabulary) = get_from_router(&router, "/v1/augment-slot-types?limit=10000").await;
    let mut canonical = std::collections::BTreeMap::new();
    for row in vocabulary["augment_slot_types"].as_array().unwrap() {
        let (status, _, detail) =
            get_from_router(&router, &format!("/v1/augment-slot-types/{}", row["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        assert_eq!(entity_reference(&detail), entity_reference(row));
        assert!(row["name"].is_string());
        assert_eq!(detail["not_crafting_reason"], row["not_crafting_reason"]);
        assert_eq!(detail["kind"], row["kind"]);
        assert_eq!(detail["crafting_system"], row["crafting_system"]);
        canonical.insert(row["slug"].as_str().unwrap().to_string(), detail);
    }
    let (_, _, items) = get_from_router(&router, "/v1/items?view=full&limit=10000").await;
    for item in items["items"].as_array().unwrap() {
        assert!(item.get("augment_slots").is_none());
        for (collection, kind) in [
            ("augment_sockets", "augment_socket"),
            ("crafting_slots", "crafting_slot"),
            ("random_effects", "random_effect"),
        ] {
            for socket in item[collection].as_array().unwrap() {
                let root = &canonical[socket["slot_type"]["slug"].as_str().unwrap()];
                assert_eq!(socket["slot_type"], entity_reference(root));
                assert_eq!(root["kind"], kind);
                if kind == "crafting_slot" {
                    assert_eq!(socket["crafting_system"], root["crafting_system"]);
                }
            }
        }
    }
    for (path, key) in [
        ("/v1/random-effects", "random_effects"),
        ("/v1/crafting-systems/nearly-finished/options", "options"),
        ("/v1/socket-option-sets", "socket_option_sets"),
    ] {
        let (_, _, page) = get_from_router(&router, &format!("{path}?limit=10000")).await;
        let rows = page[key].as_array().unwrap();
        assert!(!rows.is_empty(), "{path}");
        for row in rows {
            let slot = &row["slot"];
            assert_eq!(*slot, entity_reference(&canonical[slot["slug"].as_str().unwrap()]));
            if key == "socket_option_sets" {
                let (_, _, detail) =
                    get_from_router(&router, &format!("{path}/{}", row["slug"].as_str().unwrap())).await;
                assert_eq!(detail["slot"], *slot);
            }
        }
    }
    for root in canonical.values() {
        for row in root["option_sets"].as_array().unwrap().iter().chain(root["recipes"].as_array().unwrap()) {
            assert_eq!(row["slot"], entity_reference(root));
        }
        for step in root["recipe_groups"].as_array().unwrap() {
            let socket = &step["socket"];
            assert_eq!(socket.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), keys);
            for key in keys {
                assert_eq!(socket[key], root[key]);
            }
        }
    }
}

#[tokio::test]
async fn augment_slots_match_the_linked_types_in_name_order() {
    let router = app(fixture_state());
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let mut slots = db.prepare("SELECT t.slug FROM augment_slots link JOIN augment_slot_types t ON t.id=link.slot_id WHERE link.augment_id=?1 ORDER BY t.label").unwrap();
    let (_, _, page) = get_from_router(&router, "/v1/augments?limit=10000").await;
    let rows = page["augments"].as_array().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        let slugs = slots
            .query_map([row["id"].as_i64().unwrap()], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let mut expected = Vec::new();
        for slug in slugs {
            let (status, _, slot) = get_from_router(&router, &format!("/v1/augment-slot-types/{slug}")).await;
            assert_eq!(status, StatusCode::OK);
            expected.push(entity_reference(&slot));
        }
        let (_, _, detail) = get_from_router(&router, &format!("/v1/augments/{}", row["slug"].as_str().unwrap())).await;
        assert_eq!(row["slots"], Value::Array(expected));
        assert_eq!(detail["slots"], row["slots"]);
    }
}

#[tokio::test]
async fn socket_option_augment_and_recipe_grants_serve_every_socket_through_one_shape() {
    let router = app(fixture_state());
    let (_, _, augment) = get_from_router(&router, "/v1/augments/minor-fire-guard").await;
    assert_eq!(augment["grants_sockets"].as_array().unwrap().len(), 2);
    let (_, _, item) = get_from_router(&router, "/v1/items/test-cannith-crafted-ring").await;
    let (_, _, system) = get_from_router(&router, "/v1/crafting-systems/test-upgrade-altar").await;
    let expected_keys = ["crafting_system", "family", "id", "kind", "name", "qualifier", "slug", "variant"];
    let mut grants = augment["grants_sockets"].as_array().unwrap().clone();
    for socket in item["crafting_slots"].as_array().unwrap() {
        assert!(socket["option_set"]["slug"].is_string());
        let (status, _, set) = get_from_router(
            &router,
            &format!("/v1/socket-option-sets/{}", socket["option_set"]["slug"].as_str().unwrap()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(socket["option_set"], entity_reference(&set));
        assert_eq!(socket["options"], set["options"]);
        assert_eq!(socket["slot_type"], set["slot"]);
        for option in socket["options"].as_array().unwrap() {
            assert_eq!(option["crafting"].as_array().unwrap().len(), 1);
            grants.extend(option["grants_sockets"].as_array().unwrap().clone());
        }
    }
    for recipe in system["recipes"].as_array().unwrap() {
        assert_eq!(
            recipe["grants_slot"],
            recipe["grants_sockets"].as_array().unwrap().first().map(entity_reference).unwrap_or(Value::Null)
        );
        grants.extend(recipe["grants_sockets"].as_array().unwrap().clone());
    }
    assert!(grants.len() >= 6);
    for grant in grants {
        assert_eq!(grant.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), expected_keys);
        let (status, _, socket) =
            get_from_router(&router, &format!("/v1/augment-slot-types/{}", grant["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK);
        for key in expected_keys {
            assert_eq!(grant[key], socket[key]);
        }
    }
}

#[tokio::test]
async fn crafting_item_reach_descriptions_agree_on_rows_and_details() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for (field, description) in [
        ("item_count", "Non-legacy items this system makes or upgrades in place."),
        (
            "has_items",
            "Whether this system makes or upgrades at least one non-legacy item; only these systems are accepted by /v1/items?crafting_system=.",
        ),
    ] {
        for name in ["CraftingSystemsPageResponseCraftingSystemsEntry", "CraftingSystemsDetailResponse"] {
            assert_eq!(
                spec["components"]["schemas"][name]["properties"][field]["description"],
                description,
                "{name}.{field}"
            );
        }
    }
}

#[tokio::test]
async fn crafting_npc_is_derived_and_deprecated_in_both_schemas() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    for name in ["CraftingSystemsPageResponseCraftingSystemsEntry", "CraftingSystemsDetailResponse"] {
        assert_eq!(spec["components"]["schemas"][name]["properties"]["npc"]["deprecated"], true);
    }
    let (_, _, system) = get("/v1/crafting-systems/thunder-forged").await;
    let station = &system["stations"][0];
    assert_eq!(system["npc"], format!("{}, {}", station["name"].as_str().unwrap(), station["place"].as_str().unwrap()));
}

#[tokio::test]
async fn crafting_detail_ingredients_are_the_ingredients_its_recipes_groups_yields_and_unlocks_use() {
    for path in [fixture_db_path(), authored_db_path()] {
        let db = rusqlite::Connection::open(path).unwrap();
        let router = app(AppState::open(path).unwrap());
        let mut systems = db.prepare("SELECT id,slug FROM crafting_systems ORDER BY id").unwrap();
        let mut uses = db
            .prepare(&format!(
                "SELECT ingredient_id FROM ({}) WHERE system_id=?1 ORDER BY ingredient_id",
                ddo_model::schema::CRAFTING_INGREDIENT_USES
            ))
            .unwrap();
        for system in systems.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))).unwrap() {
            let (id, slug) = system.unwrap();
            let expected =
                uses.query_map([id], |row| row.get::<_, i64>(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
            let (status, _, detail) = get_from_router(&router, &format!("/v1/crafting-systems/{slug}")).await;
            assert_eq!(status, StatusCode::OK, "{detail}");
            let mut actual = detail["ingredients"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["id"].as_i64().unwrap())
                .collect::<Vec<_>>();
            actual.sort_unstable();
            assert_eq!(actual, expected, "{}: {slug} ingredient membership", path.display());
        }
    }
}

#[tokio::test]
async fn crafting_stations_serve_their_kept_ingredient_unlocks() {
    let (_, _, thunder) = get("/v1/crafting-systems/thunder-forged").await;
    assert_eq!(thunder["npc"], "Magma Forge, The Ruins of Thunderholme");
    let (_, _, altar) = get("/v1/crafting-systems/test-upgrade-altar").await;
    let gates = altar["stations"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|station| station["unlocks"].as_array().unwrap())
        .filter(|gate| gate["kind"] == "kept_item")
        .collect::<Vec<_>>();
    assert_eq!(gates.len(), 2);
    assert!(gates.iter().all(|gate| gate["crafting_ingredient"]["slug"].is_string() && gate["item"].is_null()));
}

async fn crafting_query_counts(
    route: &str,
    add_augments: bool,
    query_count: &'static AtomicUsize,
    trace: fn(TraceEvent<'_>),
) -> Vec<usize> {
    let mut counts = Vec::new();
    for additional in [1, 12] {
        let state = fixture_state_with_data_edits(&format!("crafting-scale-{additional}-{add_augments}"), |root| {
            let path = input_file(root, "packs/shared/crafting/thunder-forged/crafting.toml");
            let mut system = std::fs::read_to_string(&path).unwrap();
            for index in 0..additional {
                system.push_str(&format!(
                    "\n[[recipe]]\noption = \"Scale choice {index}\"\ntier = \"epic\"\nrecipe_group = \"Tier 1\"\n"
                ));
                if add_augments {
                    let original = input_file(root, "packs/shared/crafting/thunder-forged/augments/blinding-fear.toml");
                    let contents = std::fs::read_to_string(original)
                        .unwrap()
                        .replace("name = \"Blinding Fear\"", &format!("name = \"Scale augment {index}\""));
                    std::fs::write(
                        root.join(format!("packs/shared/crafting/thunder-forged/augments/scale-augment-{index}.toml")),
                        contents,
                    )
                    .unwrap();
                }
            }
            std::fs::write(path, system).unwrap();
        });
        state
            .read_db(move |db| {
                db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
                Ok(())
            })
            .await
            .unwrap();
        query_count.store(0, Ordering::SeqCst);
        let (status, _, response) = get_from(state, route).await;
        assert_eq!(status, StatusCode::OK, "{response}");
        let count = query_count.load(Ordering::SeqCst);
        assert!(response[if add_augments { "augments" } else { "recipes" }].as_array().unwrap().len() >= additional);
        counts.push(count);
    }
    counts
}

#[tokio::test]
async fn crafting_detail_query_count_does_not_grow_with_recipes() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let counts = crafting_query_counts("/v1/crafting-systems/thunder-forged", false, &QUERY_COUNT, |event| {
        if let TraceEvent::Stmt(_, _) = event {
            QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await;
    assert_eq!(counts[0], counts[1]);
}

#[tokio::test]
async fn augment_slot_type_detail_query_count_does_not_grow_with_candidates() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let counts =
        crafting_query_counts("/v1/augment-slot-types/crafting-thunderforged-tier-1", true, &QUERY_COUNT, |event| {
            if let TraceEvent::Stmt(_, _) = event {
                QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        })
        .await;
    assert_eq!(counts[0], counts[1]);
}

#[tokio::test]
async fn crafting_system_detail_serves_recipe_groups_with_scoped_properties() {
    let (status, _, system) = get("/v1/crafting-systems/thunder-forged").await;
    assert_eq!(status, StatusCode::OK);
    let steps = system["recipe_groups"].as_array().expect("crafting recipe groups");
    assert_eq!(steps.len(), 3);
    for (index, step) in steps.iter().enumerate() {
        assert_eq!(step["name"], format!("Tier {}", index + 1));
        assert_eq!(step["effects"][0]["equipment_slot"], "Off Hand");
        assert_eq!(step["effects"].as_array().unwrap().len(), 1);
        assert_eq!(step["effects"][0]["value"], 10 + index);
        assert!(!step["modifiers"].as_array().unwrap().is_empty());
    }
    let recipes = system["recipes"].as_array().unwrap();
    let inherited = recipes.iter().find(|recipe| recipe["option"] == "Blinding Fear").unwrap();
    assert_eq!(inherited["recipe_group"], "Tier 1");
    assert_eq!(
        inherited["cost"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| (line["name"].as_str().unwrap(), line["quantity"].as_i64().unwrap()))
            .collect::<Vec<_>>(),
        [("Thunder-Forged Dwarven Ingot", 60), ("Commendation of Valor", 45), ("Fixture Trade Items", 2)]
    );
    assert!(recipes.iter().any(|recipe| recipe["recipe_group"] == "Tier 1" && recipe["cost"] != inherited["cost"]));
    let (_, _, deck) = get("/v1/crafting-systems/deck-of-many-curses").await;
    assert_eq!(deck["recipe_groups"][0]["is_random"], true);
}

#[tokio::test]
async fn crafting_system_detail_serves_stations_and_typed_unlocks_with_linked_rows() {
    let (_, _, system) = get("/v1/crafting-systems/viktranium-experiment-crafting").await;
    assert!(!system["stations"].as_array().expect("stations").is_empty());
    assert!(!system["unlocks"].as_array().expect("unlocks").is_empty());
    for gate in
        system["unlocks"].as_array().unwrap().iter().chain(
            system["stations"].as_array().unwrap().iter().flat_map(|station| station["unlocks"].as_array().unwrap()),
        )
    {
        assert!(gate["text"].is_string());
        for field in ["quest", "patron", "pack", "item", "crafting_ingredient", "feat"] {
            let reference = gate.get(field).unwrap();
            assert!(reference.is_null() || reference["slug"].is_string(), "{gate}");
        }
    }
}

#[tokio::test]
async fn crafting_unlocks_link_only_the_named_thing() {
    let (_, _, system) = get("/v1/crafting-systems/viktranium-experiment-crafting").await;
    let (_, _, altar) = get("/v1/crafting-systems/test-upgrade-altar").await;
    let station = &system["stations"][0];
    let links = [
        (&system, "favor", "patron", "House Cannith"),
        (&system, "pack", "pack", "Chill of Ravenloft"),
        (&system, "feat", "feat", "Adamantine Body"),
        (station, "quest", "quest", "Caught in the Web"),
        (station, "kept_item", "item", "Gravekeeper's Docent"),
        (&altar, "kept_item", "crafting_ingredient", "Test Unlock Ingredient"),
    ];
    for (parent, kind, field, name) in links {
        let line = parent["unlocks"].as_array().unwrap().iter().find(|line| line["kind"] == kind).unwrap();
        for (_, _, key, _) in links {
            let entry = line.get(key).unwrap();
            if key == field {
                assert_eq!(entry["name"], name, "{kind}.{field}");
                assert!(entry["id"].is_i64() && entry["slug"].is_string());
            } else {
                assert!(entry.is_null(), "{kind}.{key}");
            }
        }
    }
}

#[tokio::test]
async fn cost_entries_reference_their_ingredient_or_item_identity() {
    let (_, _, system) = get("/v1/crafting-systems/catalyst-crafting").await;
    let costs = system["recipes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|recipe| recipe["cost"].as_array().unwrap())
        .collect::<Vec<_>>();
    assert!(costs.iter().any(|cost| cost["kind"] == "item"), "{system}");
    assert!(costs.iter().any(|cost| cost["kind"] == "ingredient"));
    for cost in costs {
        if cost["kind"] == "item" {
            let slug = cost["slug"].as_str().unwrap();
            let (status, _, item) = get(&format!("/v1/items/{slug}")).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(cost["name"], item["name"]);
            assert_eq!(cost["id"], item["id"]);
        } else {
            assert!(system["ingredients"]
                .as_array()
                .unwrap()
                .iter()
                .any(|ingredient| ingredient["slug"] == cost["slug"]
                    && ingredient["id"] == cost["id"]
                    && ingredient["name"] == cost["name"]));
        }
    }
}

#[tokio::test]
async fn augment_slot_type_detail_answers_candidates_from_one_slug() {
    for (slug, collection) in [
        ("lamordia-melancholic-armor", "augments"),
        ("crafting-thunderforged-tier-1", "augments"),
        ("crafting-nearly-finished", "option_sets"),
    ] {
        let (status, _, socket) = get(&format!("/v1/augment-slot-types/{slug}")).await;
        assert_eq!(status, StatusCode::OK, "{slug}: {socket}");
        assert!(!socket[collection].as_array().unwrap().is_empty());
        assert!(!socket["recipe_groups"].as_array().unwrap().is_empty());
        assert_eq!(socket["slug"], slug);
    }
    let (_, _, socket) = get("/v1/augment-slot-types/crafting-nearly-finished").await;
    assert_eq!(socket["recipe_groups"].as_array().unwrap().len(), 1);
    assert!(socket["option_sets"].as_array().unwrap().len() >= 2);
    let (_, _, sets) = get("/v1/socket-option-sets?slot=crafting%3A%20nearly%20finished").await;
    for set in sets["socket_option_sets"].as_array().expect("sets") {
        let (status, _, detail) = get(&format!("/v1/socket-option-sets/{}", set["slug"].as_str().unwrap())).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!detail["options"].as_array().unwrap().is_empty());
        assert!(!detail["items"].as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn augment_slot_filters_accept_repeated_labels_as_a_union() {
    let slugs = |page: &Value| {
        page["augments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["slug"].as_str().unwrap().to_string())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let (_, _, blue) = get("/v1/augments?slot=blue&limit=10000").await;
    let (_, _, green) = get("/v1/augments?slot=green&limit=10000").await;
    let expected = slugs(&blue).union(&slugs(&green)).cloned().collect::<std::collections::BTreeSet<_>>();
    assert!(expected.len() > slugs(&blue).len());
    let (status, _, combined) = get("/v1/augments?slot=Blue&slot=green&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{combined}");
    assert_eq!(slugs(&combined), expected);
    assert_eq!(combined["total"].as_u64().unwrap() as usize, expected.len());
}

#[tokio::test]
async fn augment_sort_slug_orders_the_served_slug() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let (status, _, page) = get_from_router(&router, "/v1/augments?sort=slug&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let slugs =
        page["augments"].as_array().unwrap().iter().map(|row| row["slug"].as_str().unwrap()).collect::<Vec<_>>();
    assert!(slugs.windows(2).all(|pair| pair[0] <= pair[1]), "sort=slug must use slug, not name");
    let (status, _, reverse) = get_from_router(&router, "/v1/augments?sort=-slug&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{reverse}");
    let reverse =
        reverse["augments"].as_array().unwrap().iter().map(|row| row["slug"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(reverse, slugs.into_iter().rev().collect::<Vec<_>>());
}

#[tokio::test]
async fn augment_set_bonus_sort_is_rejected_on_both_lists() {
    for path in ["/v1/augments", "/v1/crafting-systems/thunder-forged/augments"] {
        let (status, _, _) = get(&format!("{path}?sort=set_bonus")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
}

#[tokio::test]
async fn augment_sort_set_orders_linked_set_names() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let (status, _, page) = get_from_router(&router, "/v1/augments?sort=set&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let rows = page["augments"].as_array().unwrap();
    let position = |slug| rows.iter().position(|row| row["slug"] == slug).unwrap();
    assert!(
        position("acid-damage-on-being-hit-10d6") < position("11-charisma-skills-3-umd-151-spell-points"),
        "Dominion must sort before Escalation, regardless of raw set text"
    );
}

#[tokio::test]
async fn crafting_choice_descriptions_distinguish_mirror_membership() {
    let (_, _, spec) = get("/v1/openapi.json").await;
    let paths = &spec["paths"];
    assert!(!paths["/v1/crafting-systems/{slug}/options"]["get"]["description"].as_str().unwrap().contains("mirror"));
    assert!(paths["/v1/crafting-systems/{slug}/augments"]["get"]["description"].as_str().unwrap().contains("mirror"));
}

#[tokio::test]
async fn augments_match_bonuses_with_effect_positions() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, page) =
        get_from(state, "/v1/augments?slot=blue&bonus=False%20Life&sort=min_level&sort=name&limit=10000").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let rows = page["augments"].as_array().unwrap();
    assert!(!rows.is_empty(), "the authored blue slot has a False Life augment");
    for row in rows {
        let expected = row["effects"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, effect)| effect["name"] == "False Life")
            .map(|(position, _)| serde_json::json!(position))
            .collect::<Vec<_>>();
        assert!(!expected.is_empty(), "{row}");
        assert_eq!(row["matched"]["effects"], serde_json::json!(expected));
        assert_eq!(row["matched"]["sets"], serde_json::json!([]));
        assert_eq!(row["matched"]["set_tiers"], serde_json::json!([]));
    }
}

#[tokio::test]
async fn choice_evidence_separates_selected_sets_from_bonus_tiers() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let (_, _, ethereal) = get_from_router(&router, "/v1/sets/ethereal").await;
    let (_, _, dominion) = get_from_router(&router, "/v1/sets/dominion").await;
    let reference = |set: &Value| serde_json::json!({"id":set["id"],"slug":set["slug"],"name":set["name"]});
    let (status, _, page) = get_from_router(
        &router,
        "/v1/augments?set=Ethereal&bonus=Spell%20Point%20Augment%20Scaling&include_set_bonuses=true&q=electric",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 3);
    let expected_tiers = dominion["tiers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tier| {
            let effects = tier["effects"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .filter(|(_, line)| line["name"] == "Spell Point Augment Scaling")
                .map(|(position, _)| position)
                .collect::<Vec<_>>();
            (!effects.is_empty())
                .then(|| serde_json::json!({"set_slug":"dominion","tier":tier["equipped_count"],"effects":effects}))
        })
        .collect::<Vec<_>>();
    assert!(!expected_tiers.is_empty());
    for row in page["augments"].as_array().unwrap() {
        assert_eq!(
            row["matched"]["sets"],
            serde_json::json!([reference(&ethereal)]),
            "selected sets must answer only the set filter: {row}"
        );
        assert_eq!(row["matched"]["set_tiers"], serde_json::json!(expected_tiers));
        assert!(row["matched"].get("set").is_none());
    }
}

#[tokio::test]
async fn choice_evidence_keeps_every_selected_set_in_name_order() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let (_, _, ethereal) = get_from_router(&router, "/v1/sets/ethereal").await;
    let (_, _, dominion) = get_from_router(&router, "/v1/sets/dominion").await;
    let reference = |set: &Value| serde_json::json!({"id":set["id"],"slug":set["slug"],"name":set["name"]});
    let (status, _, both) =
        get_from_router(&router, "/v1/augments?set=Ethereal&set=Dominion&set_match=all&q=electric").await;
    assert_eq!(status, StatusCode::OK, "{both}");
    assert_eq!(both["total"], 3);
    for row in both["augments"].as_array().unwrap() {
        assert_eq!(row["matched"]["sets"], serde_json::json!([reference(&dominion), reference(&ethereal)]));
        assert_eq!(row["matched"]["set_tiers"], serde_json::json!([]));
    }
}

#[tokio::test]
async fn every_match_surface_uses_the_shared_evidence_schema() {
    fn has_reference(value: &Value, reference: &str) -> bool {
        match value {
            Value::Object(fields) => {
                fields.get("$ref").and_then(Value::as_str) == Some(reference)
                    || fields.values().any(|child| has_reference(child, reference))
            }
            Value::Array(rows) => rows.iter().any(|child| has_reference(child, reference)),
            _ => false,
        }
    }
    let (_, _, spec) = get("/v1/openapi.json").await;
    let schemas = &spec["components"]["schemas"];
    let reference = "#/components/schemas/MatchEvidence";
    for owner in ["MatchedAugment", "MatchedOption", "ItemMatch", "ItemSearchEvidence", "MatchedSlotChoice"] {
        assert!(has_reference(&schemas[owner], reference), "{owner} must reference MatchEvidence");
    }
    for variant in schemas["MatchedSlotChoice"]["oneOf"].as_array().unwrap() {
        assert_eq!(variant["properties"]["matched"]["$ref"], reference, "every first-choice kind shares evidence");
    }
    for field in ["effects", "sets", "set_tiers"] {
        assert!(schemas["MatchEvidence"]["required"].as_array().unwrap().contains(&serde_json::json!(field)));
    }
    assert!(has_reference(&schemas["MatchEvidence"]["properties"]["sets"], "#/components/schemas/EntityReference"));
    assert!(schemas.get("ChoiceMatch").is_none());
    assert!(schemas.get("MatchedChoiceSet").is_none());
}

#[tokio::test]
async fn slot_choice_picker_breaks_equal_level_and_name_by_identity() {
    let state = fixture_state_with_data_edits("choice-order-ties", |root| {
        let path = input_file(root, "packs/shared/augments/named/test-gem-of-oozing-resistance.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        for variant in ["Amber", "Azure", "Zircon"] {
            std::fs::write(
                path.with_file_name(format!("test-gem-of-oozing-resistance-{}.toml", variant.to_lowercase())),
                format!("variant = '{variant}'\n{original}"),
            )
            .unwrap();
        }
    });
    let (status, _, page) =
        get_from(state, "/v1/augments?q=Test%20Gem%20of%20Oozing%20Resistance&sort=min_level&sort=name").await;
    assert_eq!(status, StatusCode::OK);
    let slugs =
        page["augments"].as_array().unwrap().iter().map(|row| row["slug"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(slugs.len(), 4);
    let mut expected = slugs.clone();
    expected.sort();
    assert_eq!(slugs, expected);
}

#[tokio::test]
async fn crafting_slot_options_are_scoped_and_match_effects() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let path = "/v1/crafting-systems/vaults-of-the-artificers/options?slot=upgrade%3A%20tier%202%20(vaults%20of%20the%20artificers)&option_set=upgrade-tier-2-vaults-of-the-artificers-epic-blasting-chime";
    for filter in ["", "&bonus=Sonic%20Spell%20Lore"] {
        let (status, _, page) = get_from_router(&router, &format!("{path}{filter}")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], 1);
        let option = &page["options"][0];
        assert_eq!(option["name"], "Upgrades Sonic Lore to 17% and Resonance to 116 and a Colorless augment slot");
        if filter.is_empty() {
            assert_eq!(option["matched"], Value::Null);
        } else {
            assert_eq!(option["matched"]["effects"].as_array().unwrap().len(), 1);
        }
    }
}

#[tokio::test]
async fn crafting_slot_augments_include_mirror_choices() {
    let (status, _, page) = get_from(AppState::open(authored_db_path()).unwrap(), "/v1/crafting-systems/dinosaur-bone-crafting/augments?slot=isle%20of%20dread%3A%20artifact%20claw%20(accessory)&sort=min_level&sort=name").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 17);
    assert!(page["augments"].as_array().unwrap().iter().all(|row| row.get("matched") == Some(&Value::Null)));
}

#[tokio::test]
async fn crafting_slot_routes_validate_ownership_and_nested_redirects() {
    let state = fixture_state_with_data_edits("crafting-slot-redirects", |root| {
        std::fs::write(root.join("redirects.toml"), "[[redirect]]\nkind = \"crafting-systems\"\nfrom = \"former-system\"\nto = \"thunder-forged\"\nsince = \"2026-11-15\"\n").unwrap();
    });
    let router = app(state);
    let (_, _, system) = get_from_router(&router, "/v1/crafting-systems/thunder-forged").await;
    for route in ["augments", "options"] {
        let (status, _, _) = get_from_router(&router, &format!("/v1/crafting-systems/missing/{route}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        for key in ["former-system".to_string(), system["id"].to_string()] {
            let (status, headers, _) =
                get_from_router(&router, &format!("/v1/crafting-systems/{key}/{route}?limit=2")).await;
            assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
            assert_eq!(headers["location"], format!("/v1/crafting-systems/thunder-forged/{route}?limit=2"));
        }
        let (status, _, page) =
            get_from_router(&router, &format!("/v1/crafting-systems/thunder-forged/{route}?slot=blue")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 0);
        for parameter in ["slot=missing", "unknown=true"] {
            let (status, _, page) =
                get_from_router(&router, &format!("/v1/crafting-systems/thunder-forged/{route}?{parameter}")).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{page}");
        }
    }
    let (status, _, page) = get_from(AppState::open(authored_db_path()).unwrap(), "/v1/crafting-systems/nearly-finished/options?option_set=upgrade-tier-2-vaults-of-the-artificers-epic-blasting-chime").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["total"], 0);
}

#[tokio::test]
async fn augment_socket_lists_agree_with_item_matches() {
    assert_slot_lists_agree_with_item_matches("augment_socket", "augment_sockets").await;
}

#[tokio::test]
async fn random_effect_options_stay_in_their_kind() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let (status, _, page) =
        get_from_router(&router, "/v1/random-effects?option_set=crafting-variant-prismatic-cloak-blue-level-26").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 14);
    assert!(page["random_effects"].as_array().unwrap().iter().all(|row| row.get("matched") == Some(&Value::Null)));
    let (status, _, page) = get_from_router(
        &router,
        "/v1/random-effects?option_set=upgrade-tier-2-vaults-of-the-artificers-epic-blasting-chime",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], 0);
}

#[tokio::test]
async fn random_effects_match_granted_set_tiers_only_when_enabled() {
    let state = fixture_state_with_data_edits("random-effect-set-tier", |root| {
        let path =
            input_file(root, "packs/shadowfell-conspiracy/sockets/crafting-variant/prismatic-cloak-grey-level-27.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{original}\n[[option.set]]\nset = 'Perfect Silence'\n")).unwrap();
    });
    let router = app(state);
    let (_, _, set) = get_from_router(&router, "/v1/sets/perfect-silence").await;
    let reference = serde_json::json!({"id":set["id"],"slug":set["slug"],"name":set["name"]});
    for (filter, count) in [
        ("bonus=Sneak%20Attack%20Dice", 0),
        ("bonus=Sneak%20Attack%20Dice&include_set_bonuses=false", 0),
        ("bonus=Sneak%20Attack%20Dice&include_set_bonuses=true", 1),
        ("set=Perfect%20Silence", 1),
    ] {
        let (status, _, page) = get_from_router(&router, &format!("/v1/random-effects?{filter}")).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], count, "{filter}: {page}");
        if count == 1 {
            assert_eq!(page["random_effects"][0]["matched"]["effects"], serde_json::json!([]));
            let matched = &page["random_effects"][0]["matched"];
            if filter.starts_with("set=") {
                assert_eq!(matched["sets"], serde_json::json!([reference]));
                assert_eq!(matched["set_tiers"], serde_json::json!([]));
            } else {
                assert_eq!(matched["sets"], serde_json::json!([]));
                let tiers = matched["set_tiers"].as_array().unwrap();
                assert!(!tiers.is_empty());
                assert!(tiers.iter().all(
                    |tier| tier["set_slug"] == "perfect-silence" && !tier["effects"].as_array().unwrap().is_empty()
                ));
            }
        }
    }
}

#[tokio::test]
async fn random_effect_lists_agree_with_item_matches() {
    assert_slot_lists_agree_with_item_matches("random_effect", "random_effects").await;
}

#[tokio::test]
async fn crafting_slot_lists_agree_with_item_matches() {
    assert_slot_lists_agree_with_item_matches("crafting_slot", "crafting_slots").await;
}

fn slot_choice_identity(row: &Value) -> String {
    row["slug"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| serde_json::json!([row["option_set"]["slug"], row["position"]]).to_string())
}

fn hidden_filter_names<'a>(text: &Value, values: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let display = ddo_model::search_words::SearchableText::of_name(text.as_str().unwrap());
    let mut names = Vec::new();
    for value in values {
        let typed = ddo_model::search_words::TypedSearch::from_text(value).unwrap();
        if !names.contains(&value) && typed.distinct_words().iter().any(|word| display.ranked_word(word).is_none()) {
            names.push(value);
        }
    }
    names
}

fn slot_choice_first(row: &Value, values: &[&str]) -> Value {
    let mut first = serde_json::json!({"kind":if row.get("slug").is_some(){"augment"}else{"option"},"name":row["name"],"matched":row["matched"]});
    first["matching_names"] = serde_json::json!(hidden_filter_names(&row["name"], values.iter().copied()));
    if row.get("slug").is_some() {
        first["slug"] = row["slug"].clone();
    } else {
        first["option_set_slug"] = row["option_set"]["slug"].clone();
        first["position"] = row["position"].clone();
    }
    first
}

fn union_match_evidence(target: &mut Value, source: &Value, names: &std::collections::BTreeMap<String, String>) {
    let positions = |a: &Value, b: &Value| {
        a.as_array()
            .unwrap()
            .iter()
            .chain(b.as_array().unwrap())
            .map(|position| position.as_i64().unwrap())
            .collect::<std::collections::BTreeSet<_>>()
    };
    target["effects"] = serde_json::json!(positions(&target["effects"], &source["effects"]));
    let mut sets = target["sets"]
        .as_array()
        .unwrap()
        .iter()
        .chain(source["sets"].as_array().unwrap())
        .map(|set| (set["id"].as_i64().unwrap(), set.clone()))
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_values()
        .collect::<Vec<_>>();
    sets.sort_by_key(|set| (set["name"].as_str().unwrap().to_string(), set["slug"].as_str().unwrap().to_string()));
    target["sets"] = serde_json::json!(sets);
    let mut tiers = std::collections::BTreeMap::<(String, i64), Value>::new();
    for tier in target["set_tiers"].as_array().unwrap().iter().chain(source["set_tiers"].as_array().unwrap()) {
        let row = tiers
            .entry((tier["set_slug"].as_str().unwrap().to_string(), tier["tier"].as_i64().unwrap()))
            .or_insert_with(|| tier.clone());
        row["effects"] = serde_json::json!(positions(&row["effects"], &tier["effects"]));
    }
    let mut tiers = tiers.into_values().collect::<Vec<_>>();
    tiers.sort_by_key(|tier| {
        let slug = tier["set_slug"].as_str().unwrap();
        (names[slug].clone(), slug.to_string(), tier["tier"].as_i64().unwrap())
    });
    target["set_tiers"] = serde_json::json!(tiers);
}

async fn assert_slot_lists_agree_with_item_matches(kind: &str, collection: &str) {
    let router = app(fixture_state());
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let set_names = db
        .prepare("SELECT slug,name FROM set_bonuses")
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<std::collections::BTreeMap<_, _>>>()
        .unwrap();
    let mut statement = db.prepare("SELECT i.slug,s.sort_order,t.label,system.slug,options.slug,s.slot_id,s.option_set_id FROM items i JOIN item_augment_slots s ON s.item_id=i.id JOIN slot_type_kinds k ON k.slot_id=s.slot_id JOIN augment_slot_types t ON t.id=s.slot_id LEFT JOIN crafting_systems system ON system.id=k.crafting_system_id LEFT JOIN socket_option_sets options ON options.id=s.option_set_id WHERE NOT i.is_legacy AND k.kind=?1 ORDER BY i.slug,s.sort_order").unwrap();
    let raw = statement
        .query_map([kind], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<i64>>(6)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(!raw.is_empty());
    let mut slots = Vec::new();
    for (slug, order, label, system, option_set, slot_id, set_id) in raw {
        let option_rows = option_set.is_some();
        let rows_key = if kind == "random_effect" {
            "random_effects"
        } else if option_rows {
            "options"
        } else {
            "augments"
        };
        let route = match kind {
            "augment_socket" => "/v1/augments".to_string(),
            "crafting_slot" => format!("/v1/crafting-systems/{}/{rows_key}", system.unwrap()),
            "random_effect" => "/v1/random-effects".to_string(),
            _ => unreachable!(),
        };
        let mut parameters = vec![("slot", label)];
        if let Some(set) = option_set {
            parameters.push(("option_set", set));
        }
        let address = format!("{route}?{}", serde_urlencoded::to_string(parameters).unwrap());
        let (status, _, page) =
            get_from_router(&router, &format!("{address}&sort=min_level&sort=name&limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{address}: {page}");
        let expected = if let Some(set) = set_id {
            db.prepare("SELECT s.slug,o.option_order FROM socket_options o JOIN socket_option_sets s ON s.id=o.set_id WHERE s.id=?1 ORDER BY o.min_level IS NULL,o.min_level,o.name,s.slug,o.option_order").unwrap().query_map([set],|row|Ok(serde_json::json!([row.get::<_,String>(0)?,row.get::<_,i64>(1)?]).to_string())).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        } else {
            db.prepare("SELECT a.slug FROM augments a WHERE a.id IN (SELECT augment_id FROM augment_slots WHERE slot_id=?1 UNION SELECT yielded.augment_id FROM crafting_recipe_augments yielded JOIN crafting_recipes recipe ON recipe.id=yielded.recipe_id JOIN crafting_recipe_groups g ON g.id=recipe.recipe_group_id WHERE g.slot_id=?1 AND ?2='crafting_slot') ORDER BY a.min_level IS NULL,a.min_level,a.name,a.slug").unwrap().query_map(rusqlite::params![slot_id,kind],|row|row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        let rows = page[rows_key].as_array().unwrap();
        assert_eq!(page["total"], expected.len(), "{address}");
        assert_eq!(rows.iter().map(slot_choice_identity).collect::<Vec<_>>(), expected, "{address}");
        assert!(rows.iter().all(|row| row.get("matched") == Some(&Value::Null)), "{address}");
        slots.push((slug, order, address, rows_key, expected));
    }
    let cases = [
        vec![("bonus", "Strength")],
        vec![("bonus", "Accuracy")],
        vec![("bonus", "Melee Threat Generation")],
        vec![("set", "Perfect Silence")],
        vec![("set", "Eminence of Winter")],
        vec![("bonus", "Strength"), ("bonus", "Accuracy")],
        vec![("bonus", "Strength"), ("bonus", "Doublestrike")],
        vec![("set", "Perfect Silence"), ("set", "Eminence of Winter")],
        vec![("bonus", "Strength"), ("set", "Eminence of Winter")],
        vec![("bonus", "Melee Threat Generation"), ("set", "Perfect Silence")],
    ];
    let mut choices_by_request = std::collections::BTreeMap::<String, Vec<Value>>::new();
    let mut comparisons = 0;
    for crafting in [false, true] {
        for color in [false, true] {
            for random in [false, true] {
                for tiers in [false, true] {
                    for bonus_match in ["any", "all"] {
                        for set_match in ["any", "all"] {
                            for filters in &cases {
                                let parameters = serde_urlencoded::to_string(filters).unwrap();
                                let settings = format!(
                                    "include_set_bonuses={tiers}&bonus_match={bonus_match}&set_match={set_match}"
                                );
                                let (status, _, page) = get_from_router(&router, &format!("/v1/items?{parameters}&{settings}&include_crafting={crafting}&include_color_augments={color}&include_random_effects={random}&limit=10000")).await;
                                assert_eq!(status, StatusCode::OK, "{page}");
                                for item in page["items"].as_array().unwrap() {
                                    for slot in item["matched"][collection].as_array().unwrap() {
                                        let (_, _, address, rows_key, _) = slots
                                            .iter()
                                            .find(|(slug, order, _, _, _)| {
                                                item["slug"] == *slug && slot["sort_order"] == *order
                                            })
                                            .unwrap();
                                        let mut contributors = std::collections::BTreeMap::<String, Value>::new();
                                        let mut values_by_choice =
                                            std::collections::BTreeMap::<String, Vec<&str>>::new();
                                        for &(key, value) in filters {
                                            let parameter = serde_urlencoded::to_string([(key, value)]).unwrap();
                                            let request = format!("{address}&{parameter}&include_set_bonuses={tiers}&sort=min_level&sort=name&limit=10000");
                                            if !choices_by_request.contains_key(&request) {
                                                let (status, _, choices) = get_from_router(&router, &request).await;
                                                assert_eq!(status, StatusCode::OK, "{request}: {choices}");
                                                let rows = choices[rows_key].as_array().unwrap().clone();
                                                assert_eq!(choices["total"], rows.len());
                                                choices_by_request.insert(request.clone(), rows);
                                            }
                                            for row in &choices_by_request[&request] {
                                                values_by_choice
                                                    .entry(slot_choice_identity(row))
                                                    .or_default()
                                                    .push(value);
                                                let existing = contributors
                                                    .entry(slot_choice_identity(row))
                                                    .or_insert_with(|| row.clone());
                                                union_match_evidence(
                                                    &mut existing["matched"],
                                                    &row["matched"],
                                                    &set_names,
                                                );
                                            }
                                        }
                                        let mut contributors = contributors.into_values().collect::<Vec<_>>();
                                        contributors.sort_by_key(|row| {
                                            (
                                                row["min_level"].as_i64().unwrap_or(i64::MAX),
                                                row["name"].as_str().unwrap().to_string(),
                                                row["slug"].as_str().unwrap_or("").to_string(),
                                                row["option_set"]["slug"].as_str().unwrap_or("").to_string(),
                                                row["position"].as_i64().unwrap_or(0),
                                            )
                                        });
                                        assert_eq!(
                                            slot["count"],
                                            contributors.len(),
                                            "{} {address}: {parameters}&{settings}",
                                            item["slug"]
                                        );
                                        let first = &contributors[0];
                                        assert_eq!(
                                            slot["first"],
                                            slot_choice_first(first, &values_by_choice[&slot_choice_identity(first)])
                                        );
                                        comparisons += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(comparisons > 0);
}

#[tokio::test]
async fn augment_match_filters_apply_to_each_row() {
    let router = app(fixture_state());
    for tiers in [false, true] {
        let filters = [
            ("bonus", "Strength"),
            ("bonus", "Charisma Skills"),
            ("bonus", "Doublestrike"),
            ("set", "Eminence of Winter"),
            ("set", "Perfect Silence"),
        ];
        let mut singles = Vec::new();
        for filter in filters {
            let query = serde_urlencoded::to_string([filter]).unwrap();
            let (status, _, page) =
                get_from_router(&router, &format!("/v1/augments?{query}&include_set_bonuses={tiers}&limit=10000"))
                    .await;
            assert_eq!(status, StatusCode::OK, "{page}");
            singles.push(
                page["augments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| row["slug"].as_str().unwrap().to_string())
                    .collect::<std::collections::BTreeSet<_>>(),
            );
        }
        assert!(singles.iter().all(|rows| !rows.is_empty()));
        for selected in [vec![0, 1], vec![0, 2], vec![3, 4], vec![0, 3], vec![1, 3], vec![0, 1, 3, 4]] {
            for all in [false, true] {
                let query =
                    serde_urlencoded::to_string(selected.iter().map(|&index| filters[index]).collect::<Vec<_>>())
                        .unwrap();
                let mode = if all { "all" } else { "any" };
                let (status,_,page)=get_from_router(&router,&format!("/v1/augments?{query}&bonus_match={mode}&set_match={mode}&include_set_bonuses={tiers}&limit=10000")).await;
                assert_eq!(status, StatusCode::OK, "{page}");
                let possible = singles.iter().flatten().cloned().collect::<std::collections::BTreeSet<_>>();
                let expected = possible
                    .into_iter()
                    .filter(|slug| {
                        ["bonus", "set"].into_iter().all(|key| {
                            let group =
                                selected.iter().copied().filter(|&index| filters[index].0 == key).collect::<Vec<_>>();
                            group.is_empty()
                                || if all {
                                    group.iter().all(|&index| singles[index].contains(slug))
                                } else {
                                    group.iter().any(|&index| singles[index].contains(slug))
                                }
                        })
                    })
                    .collect::<std::collections::BTreeSet<_>>();
                assert_eq!(
                    page["augments"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|row| row["slug"].as_str().unwrap().to_string())
                        .collect::<std::collections::BTreeSet<_>>(),
                    expected,
                    "{query} {mode}"
                );
            }
        }
    }
}

#[tokio::test]
async fn augments_filter_by_the_crafting_system_that_yields_them() {
    let (status, _, page) = get("/v1/augments?crafting_system=thunder-forged").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(!page["augments"].as_array().unwrap().is_empty());
    assert!(page["augments"].as_array().unwrap().iter().all(|augment| {
        augment["crafting"].as_array().unwrap().iter().any(|recipe| recipe["system"]["name"] == "Thunder-Forged")
    }));
    let (_, _, both) =
        get("/v1/augments?crafting_system=thunder-forged&crafting_system=deck-of-many-curses&limit=10000").await;
    let (_, _, deck) = get("/v1/augments?crafting_system=deck-of-many-curses").await;
    assert_eq!(both["total"].as_i64().unwrap(), page["total"].as_i64().unwrap() + deck["total"].as_i64().unwrap());
    for (parameter, route, rows_key, value_key) in [
        ("crafting_system", "/v1/crafting-systems", "crafting_systems", "slug"),
        ("slot", "/v1/augment-slot-types", "augment_slot_types", "name"),
        ("family", "/v1/augments", "augments", "family"),
    ] {
        let (status, _, vocabulary) = get(&format!("{route}?limit=10000")).await;
        assert_eq!(status, StatusCode::OK, "{vocabulary}");
        let rows = vocabulary[rows_key].as_array().unwrap();
        assert_eq!(rows.len() as u64, vocabulary["total"].as_u64().unwrap());
        let mut accepted = rows.iter().map(|row| row[value_key].as_str().unwrap()).collect::<Vec<_>>();
        if parameter == "family" {
            accepted.sort_unstable();
            accepted.dedup();
        }
        let expected = format!("unknown {parameter} \"made-up\"; accepted values: {}", accepted.join(", "));
        let (status, _, rejected) = get(&format!("/v1/augments?{parameter}=made-up")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{parameter}: {rejected}");
        assert_eq!(rejected["error"], expected);
        if parameter == "slot" {
            let (status, _, rejected) = get("/v1/socket-option-sets?slot=made-up").await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
            assert_eq!(rejected["error"], expected);
        }
    }
    for route in ["/v1/augments", "/v1/socket-option-sets"] {
        let (status, _, lower) = get(&format!("{route}?slot=sun&limit=2")).await;
        assert_eq!(status, StatusCode::OK, "{lower}");
        let (status, _, upper) = get(&format!("{route}?slot=SUN&limit=2")).await;
        assert_eq!(status, StatusCode::OK, "{upper}");
        assert_eq!(upper, lower);
    }
    let id = id_in_list_named("/v1/crafting-systems", "Thunder-Forged").await;
    let (status, _, numeric) = get(&format!("/v1/augments?crafting_system={id}")).await;
    assert_eq!(status, StatusCode::OK, "{numeric}");
    assert_eq!(numeric, page);
    let state = fixture_state_with_data_edits("augment-filter-redirects", |root| {
        std::fs::write(root.join("redirects.toml"), "[[redirect]]\nkind = \"crafting-systems\"\nfrom = \"former-system\"\nto = \"thunder-forged\"\nsince = \"2026-11-15\"\n").unwrap();
    });
    let (status, _, redirected) = get_from(state, "/v1/augments?crafting_system=former-system").await;
    assert_eq!(status, StatusCode::OK, "{redirected}");
    assert_eq!(redirected, page);
}

fn entity_reference(row: &Value) -> Value {
    serde_json::json!({"id":row["id"],"slug":row["slug"],"name":row["name"]})
}

fn own_ingredient_cost_reference(ingredients: &[Value], name: &str, tier: &str, quantity: i64) -> Value {
    let ingredient = ingredients.iter().find(|ingredient| ingredient["name"] == name).unwrap();
    serde_json::json!({"kind":"ingredient","name":name,"id":ingredient["id"],"slug":ingredient["slug"],
        "tier":tier,"quantity":quantity})
}

#[tokio::test]
async fn crafting_system_detail_carries_ingredients_and_recipes_with_augments_and_cost() {
    let (_, _, list) = get_list_rows("/v1/crafting-systems").await;
    let id = list.as_array().unwrap().iter().find(|row| row["name"] == "Heroic Green Steel").unwrap()["id"]
        .as_i64()
        .unwrap();
    let (status, _, crafting_system) = get(&format!("/v1/crafting-systems/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(crafting_system["name"], "Heroic Green Steel");
    assert_eq!(crafting_system["families"], serde_json::json!(["Greensteel_Heroic"]));
    let ingredients = crafting_system["ingredients"].as_array().unwrap();
    assert_eq!(ingredients.len(), 4);
    assert_eq!(
        ingredients.iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Shroud Commendation", "Small Focus of Earth", "Small Focus of Fire", "Small Shard of Power"]
    );
    let shard = ingredients.iter().find(|row| row["name"] == "Small Shard of Power").unwrap();
    assert_eq!(shard["tier"], "heroic");
    assert_eq!(shard["bind"], "Bound to Account");
    assert_eq!(shard["source"], "The Shroud");
    let recipes = crafting_system["recipes"].as_array().unwrap();
    let recipe_options: Vec<&str> = recipes.iter().map(|r| r["option"].as_str().unwrap()).collect();
    assert_eq!(recipe_options, ["+5 Fortitude Save", "Minor Fire Guard", "Cleanse an item"]);
    let fortitude = &recipes[0];
    assert_eq!(fortitude["tier"], "heroic");
    assert_eq!(fortitude["slot"]["name"], "crafting: accessory invasion");
    assert!(fortitude["note"].is_null());
    assert!(recipes.iter().all(|r| r.get("grants_slot").is_some_and(Value::is_null)), "{recipes:?}");
    let augments = fortitude["augments"].as_array().unwrap();
    assert_eq!(augments.len(), 2, "both +5 Fortitude Save augments in the family");
    assert!(augments.iter().all(|a| a["name"] == "+5 Fortitude Save" && a["min_level"] == 11 && a["id"].is_number()));
    assert_eq!(
        fortitude["cost"],
        serde_json::json!([
            own_ingredient_cost_reference(ingredients, "Small Shard of Power", "heroic", 1),
            own_ingredient_cost_reference(ingredients, "Small Focus of Earth", "heroic", 1)
        ])
    );
    let cleanse = &recipes[2];
    assert!(cleanse["slot"].is_null());
    assert_eq!(cleanse["augments"], serde_json::json!([]));
    assert_eq!(cleanse["note"], "Returns a crafted item to its blank state; no augment counterpart.");
    assert_eq!(cleanse["cost"][0]["tier"], "any");

    let upgrade_id = list.as_array().unwrap().iter().find(|row| row["name"] == "Test Upgrade Altar").unwrap()["id"]
        .as_i64()
        .unwrap();
    let (_, _, upgrade_system) = get(&format!("/v1/crafting-systems/{upgrade_id}")).await;
    let upgrade_recipes = upgrade_system["recipes"].as_array().unwrap();
    let granted_slots: Vec<&Value> = upgrade_recipes
        .iter()
        .filter_map(|r| (!r["grants_slot"].is_null()).then_some(&r["grants_slot"]["name"]))
        .collect();
    assert_eq!(
        granted_slots,
        [
            &serde_json::json!("upgrade: tier 2 (test upgrade altar)"),
            &serde_json::json!("colorless"),
            &serde_json::json!("colorless"),
            &serde_json::json!("colorless")
        ]
    );
    assert!(upgrade_recipes.iter().all(|r| r["augments"] == serde_json::json!([])));
    assert!(upgrade_recipes[..2].iter().all(|r| r["slot"].is_null()));

    let (status, _, _) = get("/v1/crafting-systems/9999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn augment_detail_lists_the_crafting_recipes_that_yield_it() {
    let (_, _, system) = get("/v1/crafting-systems/heroic-green-steel").await;
    let ingredients = system["ingredients"].as_array().unwrap();
    let (_, _, found) = get("/v1/augments?q=minor+fire+guard").await;
    let id = found["augments"][0]["id"].as_i64().unwrap();
    let (_, _, augment) = get(&format!("/v1/augments/{id}")).await;
    assert_eq!(
        augment["crafting"],
        serde_json::json!([{
            "system": entity_reference(&system),
            "recipe_group": "Invasion",
            "consumed_outputs": null,
            "tier": "heroic",
            "option": "Minor Fire Guard",
            "cost": [
                own_ingredient_cost_reference(ingredients,"Small Shard of Power","heroic",1),
                own_ingredient_cost_reference(ingredients,"Small Focus of Fire","heroic",1)
            ]
        }])
    );
    let (_, _, ruby) = get("/v1/augments?q=ruby+of+acid").await;
    let id = ruby["augments"][0]["id"].as_i64().unwrap();
    let (_, _, augment) = get(&format!("/v1/augments/{id}")).await;
    assert_eq!(augment["crafting"], serde_json::json!([]));
}

#[tokio::test]
async fn augment_list_rows_carry_the_crafting_recipes_that_yield_them() {
    let (_, _, system) = get("/v1/crafting-systems/heroic-green-steel").await;
    let ingredients = system["ingredients"].as_array().unwrap();
    let (status, _, found) = get("/v1/augments?q=fortitude+save&family=Greensteel_Heroic").await;
    assert_eq!(status, StatusCode::OK);
    let augments = found["augments"].as_array().unwrap();
    assert_eq!(augments.len(), 2, "{augments:?}");
    for augment in augments {
        assert_eq!(
            augment["crafting"],
            serde_json::json!([{
                "system": entity_reference(&system),
            "recipe_group": "Invasion",
            "consumed_outputs": null,
                "tier": "heroic",
                "option": "+5 Fortitude Save",
                "cost": [
                    own_ingredient_cost_reference(ingredients,"Small Shard of Power","heroic",1),
                    own_ingredient_cost_reference(ingredients,"Small Focus of Earth","heroic",1)
                ]
            }])
        );
    }
    let (_, _, ruby) = get("/v1/augments?q=ruby+of+acid").await;
    assert_eq!(ruby["augments"][0]["crafting"], serde_json::json!([]));
}

#[tokio::test]
async fn an_item_both_dropped_and_given_as_a_quests_end_reward_appears_once_per_loot_type() {
    let crown_id = id_of_item_named("Rusted Crown").await;
    let (_, _, crown) = get(&format!("/v1/items/{crown_id}")).await;
    let crown_links: Vec<(&Value, &Value)> =
        crown["quests"].as_array().unwrap().iter().map(|quest| (&quest["name"], &quest["loot_type"])).collect();
    assert_eq!(
        crown_links,
        [
            (&serde_json::json!("The Tide Turns"), &serde_json::json!("chest")),
            (&serde_json::json!("The Tide Turns"), &serde_json::json!("reward"))
        ]
    );
    let quest_id = crown["quests"][0]["id"].as_i64().unwrap();
    let (_, _, quest) = get(&format!("/v1/quests/{quest_id}")).await;
    let crown_loot_types: Vec<&Value> = quest["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["id"] == crown_id)
        .map(|item| &item["loot_type"])
        .collect();
    assert_eq!(crown_loot_types, [&serde_json::json!("chest"), &serde_json::json!("reward")]);
}

async fn id_of_item_named(item_name: &str) -> i64 {
    let (_, _, items) = get(&format!("/v1/items?q={}", item_name.replace(' ', "+"))).await;
    items["items"].as_array().unwrap().iter().find(|item| item["name"] == item_name).unwrap()["id"].as_i64().unwrap()
}

#[tokio::test]
async fn items_augments_and_quests_carry_corrected_values_without_exposing_the_corrections() {
    let (_, _, docent) = get(&format!("/v1/items/{}", id_of_item_named("Docent of Defiance").await)).await;
    assert_eq!(docent["minimum_level"], 11);
    assert!(docent.get("corrections").is_none(), "item detail exposes corrections: {docent}");

    let (_, _, augments) = get("/v1/augments?q=voidscale").await;
    let voidscale_id = augments["augments"][0]["id"].as_i64().unwrap();
    let (_, _, voidscale) = get(&format!("/v1/augments/{voidscale_id}")).await;
    assert_eq!(voidscale["min_level"], 30);
    assert!(voidscale.get("corrections").is_none(), "augment detail exposes corrections: {voidscale}");

    let (_, _, quests) = get_list_rows("/v1/quests").await;
    let quests = quests.as_array().unwrap();
    let plane_of_night = quests.iter().find(|quest| quest["name"] == "Plane of Night").unwrap();
    assert_eq!(plane_of_night["favor"], 6);
    assert!(
        quests.iter().all(|quest| quest.get("corrections").is_none()),
        "a quest row exposes corrections: {plane_of_night}"
    );

    let (_, _, version) = get("/v1/version").await;
    assert!(version["counts"].get("corrections").is_none(), "version counts expose corrections: {}", version["counts"]);
}

fn assert_no_provenance(response_object: &Value) {
    assert!(response_object.get("provenance").is_none(), "provenance is internal: {response_object}");
}

fn keys_of(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

#[tokio::test]
async fn quest_chains_list_their_pack_page_and_counts() {
    let (status, _, chains) = get_list_rows("/v1/quest-chains").await;
    assert_eq!(status, StatusCode::OK);
    let lost_seekers = &chains[0];
    assert_eq!(keys_of(lost_seekers), ["id", "name", "pack", "quest_count", "reward_count", "slug", "wiki_url"]);
    assert_eq!(
        (&lost_seekers["name"], &lost_seekers["pack"]["name"], &lost_seekers["wiki_url"]),
        (
            &serde_json::json!("The Lost Seekers"),
            &serde_json::json!("Free to Play"),
            &serde_json::json!("https://ddowiki.com/page/The_Lost_Seekers")
        )
    );
    assert_eq!(
        (&lost_seekers["quest_count"], &lost_seekers["reward_count"]),
        (&serde_json::json!(2), &serde_json::json!(3))
    );
}

#[tokio::test]
async fn quest_chain_detail_lists_its_quests_in_order_and_its_rewards() {
    let (_, _, chains) = get_list_rows("/v1/quest-chains").await;
    let (status, _, chain) = get(&format!("/v1/quest-chains/{}", chains[0]["id"])).await;
    assert_eq!(status, StatusCode::OK);
    assert_no_provenance(&chain);
    for (field_name, value) in chains[0].as_object().unwrap() {
        assert_eq!(&chain[field_name], value, "{field_name} as the list returns it");
    }
    let quests = chain["quests"].as_array().unwrap();
    assert_eq!(keys_of(&quests[0]), ["id", "level", "name", "slug"]);
    assert_eq!(quests.iter().map(|q| q["name"].as_str().unwrap()).collect::<Vec<_>>(), ["The Grotto", "Redemption"]);
    let rewards = chain["rewards"].as_array().unwrap();
    assert_eq!(keys_of(&rewards[0]), ["id", "is_rare", "minimum_level", "name", "slot", "slug"]);
    assert_eq!(
        rewards.iter().map(|r| (r["name"].as_str().unwrap(), r["is_rare"].as_bool().unwrap())).collect::<Vec<_>>(),
        [("Acrobat's Ring", false), ("Docent of Defiance", false), ("Kundarak Delving Boots", true)]
    );
    let (status, _, body) = get("/v1/quest-chains/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].is_string(), "{body}");
}

#[tokio::test]
async fn saga_detail_lists_its_rewards_by_tier() {
    let (status, _, sagas) = get_list_rows("/v1/sagas").await;
    assert_eq!(status, StatusCode::OK);
    let sharn = sagas.as_array().unwrap().iter().find(|saga| saga["name"] == "Masterminds of Sharn").unwrap();
    assert_eq!(keys_of(sharn), ["id", "name", "pack", "quest_count", "reward_count", "slug", "wiki_url"]);
    assert_eq!((&sharn["quest_count"], &sharn["reward_count"]), (&serde_json::json!(2), &serde_json::json!(4)));
    let (_, _, saga) = get(&format!("/v1/sagas/{}", sharn["id"])).await;
    assert_no_provenance(&saga);
    let rewards = saga["rewards"].as_array().unwrap();
    assert_eq!(keys_of(&rewards[0]), ["id", "is_rare", "minimum_level", "name", "slot", "slug", "tier"]);
    assert_eq!(
        rewards.iter().map(|r| (r["name"].as_str().unwrap(), r["tier"].clone())).collect::<Vec<_>>(),
        [
            ("Band of Diani ir'Wynarn", serde_json::json!("epic")),
            ("Five Rings", serde_json::json!("epic")),
            ("Five Rings", serde_json::json!("legendary")),
            ("Alabaster of the Twelve", serde_json::json!("any"))
        ],
        "heroic, epic, legendary, then any tier, each by name"
    );
    assert_eq!(
        saga["quests"].as_array().unwrap().iter().map(|q| q["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Project Nemesis", "Ghosts of Perdition"]
    );
    let (status, _, _) = get("/v1/sagas/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn item_and_quest_detail_name_the_quest_chains_and_sagas_they_belong_to() {
    let (_, _, ring) = get(&format!("/v1/items/{}", id_of_item_named("Acrobat's Ring").await)).await;
    assert_eq!(keys_of(&ring["quest_chains"][0]), ["id", "is_rare", "name", "slug", "wiki_url"]);
    assert_eq!(ring["quest_chains"][0]["name"], "The Lost Seekers");
    assert_eq!(ring["quest_chains"][0]["wiki_url"], "https://ddowiki.com/page/The_Lost_Seekers");
    assert_eq!(ring["sagas"], serde_json::json!([]));
    let (_, _, band) = get(&format!("/v1/items/{}", id_of_item_named("Band of Diani ir'Wynarn").await)).await;
    assert_eq!(keys_of(&band["sagas"][0]), ["id", "is_rare", "name", "slug", "tier", "wiki_url"]);
    assert_eq!(band["sagas"][0]["wiki_url"], "https://ddowiki.com/page/Masterminds_of_Sharn_(saga)");
    assert_eq!(
        (&band["sagas"][0]["name"], &band["sagas"][0]["tier"]),
        (&serde_json::json!("Masterminds of Sharn"), &serde_json::json!("epic"))
    );

    let quest_id = band["quests"][0]["id"].as_i64().unwrap();
    let (_, _, project_nemesis) = get(&format!("/v1/quests/{quest_id}")).await;
    assert_eq!(keys_of(&project_nemesis["sagas"][0]), ["id", "name", "slug", "wiki_url"]);
    assert_eq!(project_nemesis["sagas"][0]["wiki_url"], "https://ddowiki.com/page/Masterminds_of_Sharn_(saga)");
    assert_eq!(project_nemesis["sagas"][0]["name"], "Masterminds of Sharn");
    assert_eq!(project_nemesis["quest_chains"], serde_json::json!([]));
}

#[tokio::test]
async fn version_counts_quest_chains_sagas_and_their_rewards() {
    let (_, _, version) = get("/v1/version").await;
    let counts = &version["counts"];
    assert_eq!(
        (&counts["quest_chains"], &counts["quest_chain_rewards"], &counts["sagas"], &counts["saga_rewards"]),
        (&serde_json::json!(1), &serde_json::json!(3), &serde_json::json!(2), &serde_json::json!(5))
    );
}

async fn response_to_cross_origin_get(router: axum::Router, path: &str) -> axum::response::Response {
    let request = axum::http::request::Builder::new()
        .method("GET")
        .uri(path)
        .header(header::ORIGIN, "https://ddo-tools.com")
        .header("x-forwarded-for", "203.0.113.7")
        .body(Body::empty())
        .unwrap();
    router.oneshot(request).await.unwrap()
}

#[tokio::test]
async fn a_rate_limited_response_carries_cors_headers_and_exposes_retry_after() {
    let router = app(fixture_state().with_rate_limit());
    let mut rate_limited_response = None;
    for _ in 0..200 {
        let response = response_to_cross_origin_get(router.clone(), "/v1/version").await;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            rate_limited_response = Some(response);
            break;
        }
    }
    let response = rate_limited_response.expect("the burst of 100 runs out within 200 requests");
    assert_eq!(response.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(|v| v.to_str().unwrap()), Some("*"));
    let exposed_headers =
        response.headers().get(header::ACCESS_CONTROL_EXPOSE_HEADERS).map(|v| v.to_str().unwrap().to_lowercase());
    assert!(exposed_headers.is_some_and(|names| names.contains("retry-after")), "{:?}", response.headers());
    assert!(response.headers().get(header::RETRY_AFTER).is_some(), "{:?}", response.headers());
}

#[tokio::test]
async fn a_client_can_sustain_five_requests_per_second_after_the_burst() {
    let router = app(fixture_state().with_rate_limit());
    for _ in 0..100 {
        assert_eq!(response_to_cross_origin_get(router.clone(), "/v1/version").await.status(), StatusCode::OK);
    }
    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_millis(210)).await;
        assert_eq!(response_to_cross_origin_get(router.clone(), "/v1/version").await.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn a_not_found_response_carries_cors_headers() {
    let response = response_to_cross_origin_get(app(fixture_state().with_rate_limit()), "/v1/items/999999").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(response.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(|v| v.to_str().unwrap()), Some("*"));
    let response = response_to_cross_origin_get(app(fixture_state()), "/no-such-route").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(response.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).map(|v| v.to_str().unwrap()), Some("*"));
}

#[tokio::test]
async fn item_detail_lists_only_pack_wide_drops_in_adventure_packs() {
    let (_, _, crossbow) =
        get(&format!("/v1/items/{}", id_of_item_named("Light Crossbow of the Golden Age").await)).await;
    assert_eq!(crossbow["quests"], serde_json::json!([]));
    let packs = crossbow["adventure_packs"].as_array().unwrap();
    assert_eq!(packs.len(), 1, "{packs:?}");
    assert_eq!(keys_of(&packs[0]), ["chest", "id", "is_rare", "loot_type", "name", "slug", "wiki_url"]);
    assert_eq!(packs[0]["wiki_url"], "https://ddowiki.com/page/Magic_of_Myth_Drannor", "the page named after the pack");
    assert_eq!(
        (&packs[0]["name"], &packs[0]["loot_type"], &packs[0]["chest"], &packs[0]["is_rare"]),
        (
            &serde_json::json!("Magic of Myth Drannor"),
            &serde_json::json!("chest"),
            &serde_json::json!("any end chest"),
            &serde_json::json!(true)
        )
    );
    let (_, _, ring) = get(&format!("/v1/items/{}", id_of_item_named("Acrobat's Ring").await)).await;
    assert_eq!(ring["adventure_packs"], serde_json::json!([]));
}

#[tokio::test]
async fn detail_pack_locations_only_list_sources_that_are_pack_wide() {
    let (_, _, ring) = get(&format!("/v1/items/{}", id_of_item_named("Acrobat's Ring").await)).await;
    assert!(ring["adventure_packs"].as_array().unwrap().is_empty());
    assert_eq!(ring["sources"][0]["kind"], "quest_chain");

    let (_, _, page) = get("/v1/augments?q=elemental+absorption").await;
    let (_, _, augment) = get(&format!("/v1/augments/{}", page["augments"][0]["id"])).await;
    assert!(augment["adventure_packs"].as_array().unwrap().is_empty());
    assert_eq!(augment["sources"][0]["kind"], "quest");

    let (_, _, crossbow) =
        get(&format!("/v1/items/{}", id_of_item_named("Light Crossbow of the Golden Age").await)).await;
    assert_eq!(crossbow["adventure_packs"].as_array().unwrap().len(), 1);
    assert_eq!(crossbow["sources"][0]["kind"], "adventure_pack");
}

#[tokio::test]
async fn detail_drop_locations_are_unique_for_every_fixture_item_and_augment() {
    let source_packs = source_pack_names(&rusqlite::Connection::open(fixture_db_path()).unwrap()).unwrap();
    for resource in ["items", "augments"] {
        let (_, _, rows) = get_list_rows(&format!("/v1/{resource}")).await;
        for row in rows.as_array().unwrap() {
            let path = format!("/v1/{resource}/{}", row["id"]);
            let (status, _, detail) = get(&path).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            detail_has_unique_drop_locations(&detail, &path, &source_packs).unwrap();
        }
    }
}

#[tokio::test]
async fn detail_drop_validation_rejects_repeated_and_rolled_up_locations() {
    let source_packs = source_pack_names(&rusqlite::Connection::open(fixture_db_path()).unwrap()).unwrap();
    let (_, _, mut ring) = get(&format!("/v1/items/{}", id_of_item_named("Acrobat's Ring").await)).await;
    ring["quests"].as_array_mut().unwrap().push(serde_json::json!({"name": "The Grotto"}));
    ring["quests"].as_array_mut().unwrap().push(serde_json::json!({"name": "The Grotto"}));
    assert!(detail_has_unique_drop_locations(&ring, "/v1/items/fixture", &source_packs)
        .unwrap_err()
        .contains("duplicate"));

    let (_, _, mut ring) = get(&format!("/v1/items/{}", id_of_item_named("Acrobat's Ring").await)).await;
    ring["adventure_packs"].as_array_mut().unwrap().push(serde_json::json!({
        "id": 1, "name": "Free to Play", "loot_type": null, "chest": null, "is_rare": false
    }));
    assert!(detail_has_unique_drop_locations(&ring, "/v1/items/fixture", &source_packs)
        .unwrap_err()
        .contains("pack-wide"));

    let (_, _, mut crossbow) =
        get(&format!("/v1/items/{}", id_of_item_named("Light Crossbow of the Golden Age").await)).await;
    crossbow["sources"].as_array_mut().unwrap().push(serde_json::json!({
        "kind": "quest_chain", "name": "Fixture chain", "chest": "any end chest"
    }));
    let mut source_packs_with_overlap = source_packs;
    source_packs_with_overlap
        .entry(("quest_chain".into(), "Fixture chain".into()))
        .or_default()
        .insert("Magic of Myth Drannor".into());
    assert!(detail_has_unique_drop_locations(&crossbow, "/v1/items/fixture", &source_packs_with_overlap)
        .unwrap_err()
        .contains("repeats a"));
}

#[tokio::test]
async fn adventure_pack_detail_lists_the_loot_any_of_its_quests_drops() {
    let (_, _, packs) = get_list_rows("/v1/adventure-packs").await;
    let pack_id = packs.as_array().unwrap().iter().find(|pack| pack["name"] == "Magic of Myth Drannor").unwrap()["id"]
        .as_i64()
        .unwrap();
    let (status, _, pack) = get(&format!("/v1/adventure-packs/{pack_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(keys_of(&pack), ["augments", "id", "is_free_to_play", "items", "name", "released", "slug", "update"]);
    assert_eq!(pack["is_free_to_play"], false);
    let items = pack["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(keys_of(&items[0]), ["chest", "id", "is_rare", "loot_type", "minimum_level", "name", "slot", "slug"]);
    assert_eq!(items[0]["name"], "Light Crossbow of the Golden Age");
    assert_eq!(items[0]["is_rare"], true);
    assert_eq!(pack["augments"], serde_json::json!([]));
    let (status, _, _) = get("/v1/adventure-packs/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn item_and_augment_detail_list_every_source_in_one_array() {
    let (_, _, band) = get(&format!("/v1/items/{}", id_of_item_named("Band of Diani ir'Wynarn").await)).await;
    let sources = band["sources"].as_array().unwrap();
    assert_eq!(
        keys_of(&sources[0]),
        [
            "character_level",
            "chest",
            "event",
            "id",
            "is_rare",
            "kind",
            "location",
            "loot_label",
            "loot_type",
            "name",
            "no_recipe_reason",
            "price",
            "quest",
            "recipes",
            "slug",
            "tier",
            "wiki_url"
        ]
    );
    let source_summaries: Vec<(&str, &str, Option<&str>, Option<&str>)> = sources
        .iter()
        .map(|source| {
            (
                source["kind"].as_str().unwrap(),
                source["name"].as_str().unwrap(),
                source["loot_type"].as_str(),
                source["tier"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        source_summaries,
        [("quest", "Project Nemesis", Some("raid"), None), ("saga", "Masterminds of Sharn", None, Some("epic"))],
        "quests first, then chains, sagas and packs"
    );
    assert_eq!(sources[0]["name"], band["quests"][0]["name"]);
    assert_eq!(sources[0]["wiki_url"], "https://ddowiki.com/page/Project_Nemesis");
    assert_eq!(sources[1]["wiki_url"], "https://ddowiki.com/page/Masterminds_of_Sharn_(saga)");

    let (_, _, crossbow) =
        get(&format!("/v1/items/{}", id_of_item_named("Light Crossbow of the Golden Age").await)).await;
    assert_eq!(crossbow["sources"][0]["kind"], "adventure_pack");
    assert_eq!(crossbow["sources"][0]["name"], crossbow["adventure_packs"][0]["name"]);
    assert_eq!(crossbow["sources"][0]["wiki_url"], "https://ddowiki.com/page/Magic_of_Myth_Drannor");
    let (_, _, ring) = get(&format!("/v1/items/{}", id_of_item_named("Acrobat's Ring").await)).await;
    assert_eq!(ring["sources"][0]["kind"], "quest_chain");
    assert_eq!(ring["sources"][0]["loot_type"], Value::Null);

    let (_, _, list) = get("/v1/augments?q=elemental+absorption").await;
    let (_, _, augment) = get(&format!("/v1/augments/{}", list["augments"][0]["id"])).await;
    assert_eq!(augment["adventure_packs"], serde_json::json!([]));
    assert_eq!(augment["sources"][0]["kind"], "quest");
    assert_eq!(augment["sources"][0]["name"], "Land of Lamordia");
    assert_eq!(augment["sources"][0]["chest"], "vornir frosthelm's chest");
    assert_eq!(augment["sources"][0]["wiki_url"], "https://ddowiki.com/page/Land_of_Lamordia");
}

#[tokio::test]
async fn loot_source_references_match_entity_routes() {
    let mut checked_kinds = std::collections::BTreeSet::new();
    for resource in ["items", "augments"] {
        let (_, _, owners) = get_list_rows(&format!("/v1/{resource}")).await;
        let mut source_count = 0;
        for owner in owners.as_array().unwrap() {
            let path = format!("/v1/{resource}/{}", owner["id"]);
            let (status, _, detail) = get(&path).await;
            assert_eq!(status, StatusCode::OK);
            for source in detail["sources"].as_array().unwrap() {
                let kind = source["kind"].as_str().unwrap();
                checked_kinds.insert(kind.to_string());
                source_count += 1;
                if kind == "starter" {
                    assert_eq!(source.get("id"), Some(&Value::Null));
                    assert_eq!(source.get("slug"), Some(&Value::Null));
                    continue;
                }
                let source_resource = match kind {
                    "quest" => "quests",
                    "quest_chain" => "quest-chains",
                    "saga" => "sagas",
                    "adventure_pack" | "challenge" => "adventure-packs",
                    "crafting_system" => "crafting-systems",
                    "vendor" => "vendors",
                    "event" => "events",
                    _ => panic!("uncovered source kind: {kind}"),
                };
                let source_id = source["id"].as_i64().unwrap_or_else(|| panic!("{path}: {source}"));
                let (status, _, entity) = get(&format!("/v1/{source_resource}/{source_id}")).await;
                assert_eq!(status, StatusCode::OK, "{path}: {source}");
                for field in ["id", "slug", "name"] {
                    assert_eq!(source[field], entity[field], "{path}: {kind}.{field}");
                }
                assert!(source["slug"].is_string());
            }
        }
        assert!(source_count > 0, "{resource}");
    }
    assert_eq!(
        checked_kinds.into_iter().collect::<Vec<_>>(),
        [
            "adventure_pack",
            "challenge",
            "crafting_system",
            "event",
            "quest",
            "quest_chain",
            "saga",
            "starter",
            "vendor"
        ]
    );
}

#[tokio::test]
async fn item_detail_lists_the_crafting_systems_that_make_it() {
    let (_, _, orb) = get(&format!("/v1/items/{}", id_of_item_named("Thunder-Forged Orb").await)).await;
    let (_, _, crafting_systems) = get_list_rows("/v1/crafting-systems").await;
    let thunder_forged = crafting_systems.as_array().unwrap().iter().find(|system| system["name"] == "Thunder-Forged");
    let thunder_forged_id = &thunder_forged.expect("the fixture wiki records Thunder-Forged")["id"];
    assert_eq!(
        orb["crafting_systems"],
        serde_json::json!([{
            "id": thunder_forged_id,
            "name": "Thunder-Forged",
            "slug": "thunder-forged",
            "is_rare": false,
            "wiki_url": "https://ddowiki.com/page/Thunder-Forged"
        }])
    );
    let sources = orb["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 1, "{sources:?}");
    assert_eq!(
        (&sources[0]["kind"], &sources[0]["name"], &sources[0]["wiki_url"]),
        (
            &serde_json::json!("crafting_system"),
            &serde_json::json!("Thunder-Forged"),
            &serde_json::json!("https://ddowiki.com/page/Thunder-Forged")
        )
    );
    let (_, _, version) = get("/v1/version").await;
    assert_eq!(
        version["counts"]["crafting_system_sources"], 4,
        "the Orb, Visor of Fraz-Urb'luu and both test crafted rings"
    );
}

#[tokio::test]
async fn item_detail_lists_the_challenge_pack_whose_ingredients_buy_it() {
    let (_, _, staff) = get(&format!("/v1/items/{}", id_of_item_named("Alarphon's Staff").await)).await;
    let pack_id = id_in_list_named("/v1/adventure-packs", "Eveningstar Challenge Pack").await;
    assert_eq!(
        staff["challenge_packs"],
        serde_json::json!([{
            "id": pack_id,
            "name": "Eveningstar Challenge Pack",
            "slug": "eveningstar-challenge-pack",
            "is_rare": false,
            "wiki_url": "https://ddowiki.com/page/Eveningstar_Challenge_Pack"
        }])
    );
    assert_eq!(staff["adventure_packs"], serde_json::json!([]));
    assert_eq!(
        (&staff["sources"][0]["kind"], &staff["sources"][0]["name"]),
        (&serde_json::json!("challenge"), &serde_json::json!("Eveningstar Challenge Pack"))
    );
    let (_, _, pack) = get(&format!("/v1/adventure-packs/{pack_id}")).await;
    assert_eq!(pack["items"], serde_json::json!([]), "the pack detail lists pack-wide drops only");
    let (_, _, version) = get("/v1/version").await;
    assert_eq!(version["counts"]["challenge_rewards"], 1);
}

#[tokio::test]
async fn item_detail_lists_the_starter_level_that_earns_an_iconic_item() {
    let (_, _, lenses) = get(&format!("/v1/items/{}", id_of_item_named("Blood-Red Lenses").await)).await;
    assert_eq!(lenses["starter_rewards"], serde_json::json!([{ "character_level": 15 }]));
    assert_eq!(
        lenses["sources"],
        serde_json::json!([{
            "kind": "starter",
            "id": null,
            "slug": null,
            "name": "Starter gear at level 15",
            "loot_label": null,
            "loot_type": null,
            "chest": null,
            "is_rare": false,
            "tier": null,
            "character_level": 15,
            "no_recipe_reason": null,
            "location": null,
            "quest": null,
            "event": null,
            "recipes": [],
            "price": [],
            "wiki_url": null
        }])
    );
    for (typed, found) in [("starter gear", true), ("advance", false)] {
        let (_, _, page) = get(&format!("/v1/items?q={}", typed.replace(' ', "%20"))).await;
        let names = page["items"].as_array().unwrap().iter().map(|item| &item["name"]).collect::<Vec<_>>();
        assert_eq!(names.contains(&&lenses["name"]), found, "{typed}");
    }
    let (_, _, version) = get("/v1/version").await;
    assert_eq!(version["counts"]["starter_items"], 1);
}

#[tokio::test]
async fn vendors_list_their_location_pack_page_and_item_count_and_detail_their_items() {
    let (status, _, vendors) = get_list_rows("/v1/vendors").await;
    assert_eq!(status, StatusCode::OK);
    let vendor = &vendors[0];
    assert_eq!(
        keys_of(vendor),
        ["augment_count", "event", "id", "item_count", "location", "name", "pack", "quest", "slug", "wiki_url"]
    );
    assert_eq!(
        (&vendor["name"], &vendor["location"], &vendor["pack"]["name"], &vendor["item_count"]),
        (
            &serde_json::json!("Morten Edgewright"),
            &serde_json::json!("House Jorasco"),
            &serde_json::json!("Free to Play"),
            &serde_json::json!(2)
        )
    );
    let (status, _, detail) = get(&format!("/v1/vendors/{}", vendor["id"])).await;
    assert_eq!(status, StatusCode::OK);
    assert_no_provenance(&detail);
    let items = detail["items"].as_array().unwrap();
    assert_eq!(keys_of(&items[0]), ["id", "is_rare", "minimum_level", "name", "price", "slot", "slug"]);
    assert_eq!(
        items.iter().map(|item| item["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Alabaster of the Twelve", "Ethereal Great Crossbow"]
    );
    let (status, _, _) = get("/v1/vendors/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, _, crossbow) = get(&format!("/v1/items/{}", id_of_item_named("Ethereal Great Crossbow").await)).await;
    let db = rusqlite::Connection::open(fixture_db_path()).unwrap();
    let ingot_id: i64 =
        db.query_row("SELECT id FROM vendor_currencies WHERE slug='ethereal-ingot'", [], |row| row.get(0)).unwrap();
    let ingot = serde_json::json!([{"kind":"vendor_currency","name":"Ethereal Ingot","id":ingot_id,"slug":"ethereal-ingot","quantity":1}]);
    assert_eq!(
        crossbow["vendors"],
        serde_json::json!([{
            "id": vendor["id"],
            "name": "Morten Edgewright",
            "slug": "morten-edgewright",
            "location": "House Jorasco",
            "quest": null,
            "event": null,
            "price": ingot,
            "is_rare": false,
            "wiki_url": "https://ddowiki.com/page/Morten_Edgewright"
        }])
    );
    assert_eq!(
        (&crossbow["sources"][0]["kind"], &crossbow["sources"][0]["wiki_url"]),
        (&serde_json::json!("vendor"), &serde_json::json!("https://ddowiki.com/page/Morten_Edgewright"))
    );
    let (_, _, alabaster) = get(&format!("/v1/items/{}", id_of_item_named("Alabaster of the Twelve").await)).await;
    let vendor_source = alabaster["sources"].as_array().unwrap().iter().find(|source| source["kind"] == "vendor");
    let vendor_source = vendor_source.unwrap();
    let currency_id: i64 =
        db.query_row("SELECT id FROM vendor_currencies WHERE slug='planar-shard'", [], |row| row.get(0)).unwrap();
    let list_id: i64 =
        db.query_row("SELECT id FROM item_lists WHERE slug='fixture-trade-items'", [], |row| row.get(0)).unwrap();
    let ingredient_id: i64 = db
        .query_row("SELECT id FROM crafting_ingredients WHERE slug='test-upgrade-token'", [], |row| row.get(0))
        .unwrap();
    let item_id: i64 =
        db.query_row("SELECT id FROM items WHERE slug='ethereal-great-crossbow'", [], |row| row.get(0)).unwrap();
    let rule_id: i64 =
        db.query_row("SELECT id FROM item_rules WHERE slug='fixture-attuned-weapons'", [], |row| row.get(0)).unwrap();
    assert_eq!(
        vendor_source["price"],
        serde_json::json!([
            {"kind":"vendor_currency","name":"Planar Shard","id":currency_id,"slug":"planar-shard","quantity":10},
            {"kind":"item_list","name":"Fixture Trade Items","id":list_id,"slug":"fixture-trade-items","quantity":2},
            {"kind":"ingredient","name":"Test Upgrade Token","id":ingredient_id,"slug":"test-upgrade-token","quantity":3},
            {"kind":"item","name":"Ethereal Great Crossbow","id":item_id,"slug":"ethereal-great-crossbow","quantity":1},
            {"kind":"item_rule","name":"Fixture Attuned Weapons","id":rule_id,"slug":"fixture-attuned-weapons","quantity":1},
        ])
    );
    assert_eq!(vendor_source["price"], items[0]["price"]);
    assert_eq!(vendor_source["price"], alabaster["vendors"][0]["price"]);
    assert_eq!(items[1]["price"], ingot);
    for item in [&alabaster, &crossbow] {
        let offer = items.iter().find(|offer| offer["id"] == item["id"]).unwrap();
        let source = item["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["kind"] == "vendor" && source["id"] == vendor["id"])
            .unwrap();
        let item_vendor = item["vendors"].as_array().unwrap().iter().find(|entry| entry["id"] == vendor["id"]).unwrap();
        for surface in [offer, source, item_vendor] {
            assert!(surface.get("cost").is_none(), "{surface}");
            assert_eq!(surface["price"], offer["price"]);
        }
    }
}

#[tokio::test]
async fn events_list_their_page_and_item_count_and_detail_their_items() {
    let (status, _, events) = get_list_rows("/v1/events").await;
    assert_eq!(status, StatusCode::OK);
    let event = &events[0];
    assert_eq!(keys_of(event), ["augment_count", "id", "item_count", "name", "slug", "wiki_url"]);
    assert_eq!(
        (&event["name"], &event["item_count"]),
        (&serde_json::json!("Treasure of Crystal Cove"), &serde_json::json!(3))
    );
    let (status, _, detail) = get(&format!("/v1/events/{}", event["id"])).await;
    assert_eq!(status, StatusCode::OK);
    assert_no_provenance(&detail);
    let item_names: Vec<&str> =
        detail["items"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap()).collect();
    assert_eq!(item_names, ["Acrobat's Ring", "Bold Trinket", "Ratkiller (legacy) (level 4)"]);
    assert_eq!(
        keys_of(&detail["items"][0]),
        ["id", "is_rare", "minimum_level", "name", "price", "slot", "slug", "vendor"]
    );
    let (status, _, _) = get("/v1/events/999999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, _, trinket) = get(&format!("/v1/items/{}", id_of_item_named("Bold Trinket").await)).await;
    assert_eq!(
        trinket["events"],
        serde_json::json!([{
            "id": event["id"],
            "name": "Treasure of Crystal Cove",
            "slug": "treasure-of-crystal-cove",
            "is_rare": false,
            "wiki_url": "https://ddowiki.com/page/Treasure_of_Crystal_Cove"
        }])
    );
    let (_, _, version) = get("/v1/version").await;
    let counts = &version["counts"];
    assert_eq!(
        (&counts["vendors"], &counts["vendor_items"], &counts["events"], &counts["event_items"]),
        (&serde_json::json!(1), &serde_json::json!(2), &serde_json::json!(1), &serde_json::json!(3))
    );
}

#[tokio::test]
async fn version_counts_every_source_by_kind() {
    let (_, _, version) = get("/v1/version").await;
    let counts = &version["counts"];
    assert_eq!((&counts["pack_loot"], &counts["pack_augment_loot"]), (&serde_json::json!(2), &serde_json::json!(1)));
    let source_count_by_kind: i64 = [
        "quest_loot",
        "quest_augment_loot",
        "quest_chain_rewards",
        "saga_rewards",
        "pack_loot",
        "pack_augment_loot",
        "crafting_system_sources",
        "challenge_rewards",
        "starter_items",
        "vendor_items",
        "event_items",
    ]
    .iter()
    .map(|count_name| counts[count_name].as_i64().unwrap())
    .sum();
    assert_eq!(counts["sources"].as_i64().unwrap(), source_count_by_kind);
}

#[test]
fn series_sources_are_free_exactly_when_all_quest_packs_are_free() {
    for path in [fixture_db_path(), authored_db_path()] {
        let db = rusqlite::Connection::open(path).unwrap();
        for (table, key) in [("quest_chain_quests", "chain_id"), ("saga_quests", "saga_id")] {
            let mut statement = db
                .prepare(&format!(
                    "SELECT s.id, min(coalesce(p.is_free_to_play, 0)),
                        EXISTS (SELECT 1 FROM loot_adventure_packs lp JOIN adventure_packs a ON a.id = lp.pack_id
                                WHERE lp.source_id = s.id AND a.is_free_to_play)
                 FROM sources s JOIN {table} series ON series.{key} = s.{key}
                 JOIN quests q ON q.id = series.quest_id LEFT JOIN adventure_packs p ON p.id = q.pack_id
                 GROUP BY s.id"
                ))
                .unwrap();
            let mut rows = statement.query([]).unwrap();
            let mut checked = 0;
            while let Some(row) = rows.next().unwrap() {
                let source: i64 = row.get(0).unwrap();
                assert_eq!(row.get::<_, bool>(2).unwrap(), row.get::<_, bool>(1).unwrap(), "{table} source {source}");
                checked += 1;
            }
            assert!(checked > 0);
        }
    }
}

#[tokio::test]
async fn item_pack_and_set_sorts_use_the_first_name_then_id() {
    let router = app(fixture_state());
    let path = "/v1/items?include_legacy=true&limit=10000";
    let (_, _, page) = get_from_router(&router, path).await;
    let items = page["items"].as_array().unwrap();
    for (key, field) in [("set", "sets"), ("pack", "packs")] {
        let mut expected =
            items.iter().map(|row| (row[field][0]["name"].as_str(), row["id"].as_i64().unwrap())).collect::<Vec<_>>();
        assert!(expected.iter().any(|(name, _)| name.is_some()), "{field}");
        assert!(expected.iter().any(|(name, _)| name.is_none()), "{field}");
        for prefix in ["", "-"] {
            expected.sort_by(|(a, x), (b, y)| {
                a.is_none()
                    .cmp(&b.is_none())
                    .then_with(|| if prefix.is_empty() { a.cmp(b) } else { b.cmp(a) })
                    .then(x.cmp(y))
            });
            let (status, _, sorted) = get_from_router(&router, &format!("{path}&sort={prefix}{key}")).await;
            assert_eq!(status, StatusCode::OK);
            let actual =
                sorted["items"].as_array().unwrap().iter().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
            assert_eq!(actual, expected.iter().map(|(_, id)| *id).collect::<Vec<_>>(), "{prefix}{key}");
        }
    }
}

#[tokio::test]
async fn fixture_item_packs_agree_across_filters_and_views() {
    check_item_packs(fixture_db_path()).await;
}

#[tokio::test]
async fn authored_item_packs_agree_across_filters_and_views() {
    check_item_packs(authored_db_path()).await;
}

async fn check_item_packs(path: &Path) {
    let router = app(AppState::open(path).unwrap());
    let db = rusqlite::Connection::open(path).unwrap();
    let total = db.query_row("SELECT count(*) FROM items", [], |row| row.get::<_, i64>(0)).unwrap() as usize;
    let (_, _, summary) = get_from_router(&router, "/v1/items?include_legacy=true&sort=id&limit=10000").await;
    let items = summary["items"].as_array().unwrap();
    assert_eq!(items.len(), total);
    assert_eq!(item_ids_in_page(&summary).len(), total);
    let (_, _, packs) = get_from_router(&router, "/v1/adventure-packs?limit=10000").await;
    let packs = packs["adventure_packs"].as_array().unwrap();
    assert_eq!(
        packs.len(),
        db.query_row("SELECT count(*) FROM adventure_packs", [], |r| r.get::<_, i64>(0)).unwrap() as usize
    );
    let mut expected = std::collections::BTreeMap::new();
    for pack in packs {
        let query = serde_urlencoded::to_string([("pack", pack["name"].as_str().unwrap())]).unwrap();
        let (status, _, page) =
            get_from_router(&router, &format!("/v1/items?include_legacy=true&limit=10000&{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {page}");
        let ids = item_ids_in_page(&page);
        assert_eq!(page["total"], ids.len(), "{query}");
        for id in ids {
            expected.entry(id).or_insert_with(Vec::new).push(entity_reference(pack));
        }
    }
    for (page, chunk) in items.chunks(50).enumerate() {
        let (_, _, full) = get_from_router(
            &router,
            &format!("/v1/items?include_legacy=true&view=full&sort=id&limit=50&offset={}", page * 50),
        )
        .await;
        let rows = full["items"].as_array().unwrap();
        assert_eq!(rows.len(), chunk.len());
        for (item, row) in chunk.iter().zip(rows) {
            let id = item["id"].as_i64().unwrap();
            let mut found = expected.remove(&id).unwrap_or_default();
            found.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            assert_eq!(item["packs"], Value::Array(found), "{id}");
            assert!(item.get("pack").is_none() && item.get("set").is_none());
            let slug = item["slug"].as_str().unwrap();
            let (status, _, detail) = get_from_router(&router, &format!("/v1/items/{slug}")).await;
            assert_eq!(status, StatusCode::OK, "{slug}");
            for view in [row, &detail] {
                assert_eq!(view["id"], id);
                assert_eq!(view["packs"], item["packs"], "{slug}");
                assert!(view.get("set").is_none() && view.get("set_name").is_none() && view.get("pack").is_none());
                let sets = view["sets"].as_array().unwrap().iter().map(entity_reference).collect();
                assert_eq!(item["sets"], Value::Array(sets), "{slug}");
            }
        }
    }
    assert!(expected.is_empty());
}

#[tokio::test]
async fn item_pack_surfaces_follow_every_source_kind() {
    let state = fixture_state_with_data_edits("pack-sources", |data_dir| {
        let ring_path = input_file(data_dir, "packs/free-to-play/gear/acrobats-ring.toml");
        let ring = std::fs::read_to_string(&ring_path).unwrap();
        let event_source = "\n[[source]]\nkind = \"event\"\nname = \"Treasure of Crystal Cove\"\n";
        assert!(ring.contains(event_source));
        std::fs::write(ring_path, ring.replace(event_source, "")).unwrap();
        let crafting_path = input_file(data_dir, "packs/shared/crafting/thunder-forged/crafting.toml");
        let crafting = std::fs::read_to_string(&crafting_path).unwrap();
        std::fs::write(crafting_path, format!("pack = \"Free to Play\"\n{crafting}")).unwrap();
        let vendor_folder = data_dir.join("packs/shared/vendors/test-vendor-without-a-pack");
        std::fs::create_dir_all(&vendor_folder).unwrap();
        std::fs::write(vendor_folder.join("vendor.toml"), "name = \"Test Vendor Without a Pack\"\nlocation = \"The Marketplace\"\n[[citation]]\nurl = \"https://ddowiki.com/page/Test_Vendor\"\nread = \"2026-10-03\"\n").unwrap();
        let boots_path = input_file(data_dir, "packs/unsourced/gear/green-steel-weave-boots.toml");
        let boots = std::fs::read_to_string(&boots_path).unwrap();
        std::fs::write(
            boots_path,
            format!("{boots}\n[[source]]\nkind = \"vendor\"\nname = \"Test Vendor Without a Pack\"\n"),
        )
        .unwrap();
    });
    let (status, _, page) = get_from(state.clone(), "/v1/items?limit=10000").await;
    assert_eq!(status, StatusCode::OK);
    let items = page["items"].as_array().unwrap();
    for (name, kind, pack_name) in [
        ("Acrobat's Ring", "quest_chain", Some("Free to Play")),
        ("Thunder-Forged Orb", "crafting_system", Some("Free to Play")),
        ("Ethereal Great Crossbow", "vendor", Some("Free to Play")),
        ("Alarphon's Staff", "challenge", Some("Eveningstar Challenge Pack")),
        ("Epic Ring of the Stalker", "adventure_pack", Some("Vaults of the Artificers")),
        ("Light Crossbow of the Golden Age", "adventure_pack", Some("Magic of Myth Drannor")),
        ("Bold Trinket", "event", None),
        ("Blood-Red Lenses", "starter", None),
        ("Visor of Fraz-Urb'luu", "crafting_system", None),
        ("Green Steel Weave Boots", "vendor", None),
    ] {
        let item = items.iter().find(|item| item["name"] == name).unwrap();
        assert_eq!(
            item["packs"].as_array().unwrap().iter().map(|pack| pack["name"].as_str().unwrap()).collect::<Vec<_>>(),
            pack_name.into_iter().collect::<Vec<_>>(),
            "{name}"
        );
        let (status, _, detail) = get_from(state.clone(), &format!("/v1/items/{}", item["id"])).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["sources"].as_array().unwrap().len(), 1, "{name}");
        let source = &detail["sources"][0];
        assert_eq!(source["kind"], kind, "{name}");
        let packs = detail["adventure_packs"].as_array().unwrap();
        assert_eq!(packs.len(), usize::from(kind == "adventure_pack"), "{name}");
        if kind == "adventure_pack" {
            let pack_name = pack_name.unwrap();
            assert_eq!(packs[0]["name"], pack_name, "{name}");
            for field in ["loot_type", "is_rare", "chest"] {
                assert_eq!(packs[0][field], source[field], "{name}: {field}");
            }
            assert_eq!(packs[0]["wiki_url"], format!("https://ddowiki.com/page/{}", pack_name.replace(' ', "_")));
        }
        for searched_pack in
            ["Free to Play", "Eveningstar Challenge Pack", "Vaults of the Artificers", "Magic of Myth Drannor"]
        {
            for parameter in ["pack", "q"] {
                let encoded_pack = searched_pack.replace(' ', "%20");
                let (status, _, matches) =
                    get_from(state.clone(), &format!("/v1/items?{parameter}={encoded_pack}&limit=10000")).await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(
                    item_names(&matches).contains(&name),
                    pack_name == Some(searched_pack),
                    "{name}: {parameter}={searched_pack}"
                );
            }
        }
    }
    let unsourced_item = items.iter().find(|item| item["name"] == "Legendary Green Steel Belt").unwrap();
    assert_eq!(unsourced_item["packs"], serde_json::json!([]));
    let (_, _, unsourced_detail) = get_from(state.clone(), &format!("/v1/items/{}", unsourced_item["id"])).await;
    assert_eq!(unsourced_detail["sources"], serde_json::json!([]));
    assert_eq!(unsourced_detail["adventure_packs"], serde_json::json!([]));
    let (status, _, unknown_pack) = get_from(state, "/v1/items?pack=Unknown%20Pack").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(unknown_pack["error"].as_str().unwrap().starts_with("unknown pack \"Unknown Pack\"; accepted values: "));
}

#[tokio::test]
async fn matching_filters_query_count_does_not_grow_with_values() {
    use std::sync::Mutex;
    static STATEMENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn statements() -> Vec<String> {
        let mut statements = std::mem::take(&mut *STATEMENTS.lock().unwrap());
        statements.sort_unstable();
        statements
    }

    async fn measure(path: &Path) -> ([u64; 3], [Vec<String>; 2]) {
        let state = AppState::open(path).unwrap();
        state
            .read_db(|db| {
                db.trace_v2(
                    TraceEventCodes::SQLITE_TRACE_STMT,
                    Some(|event| {
                        if let TraceEvent::Stmt(statement, _) = event {
                            STATEMENTS.lock().unwrap().push(statement.sql().into_owned());
                        }
                    }),
                );
                Ok(())
            })
            .await
            .unwrap();
        let router = app(state);
        let request = |q: &str| format!("/v1/matching-filters?list=/v1/items&q={q}");
        STATEMENTS.lock().unwrap().clear();
        let (status, _, empty) = get_from_router(&router, &request("zzzzzzzz")).await;
        assert_eq!(status, StatusCode::OK, "{empty}");
        assert_eq!(empty["matching_filters"], serde_json::json!([]));
        let miss = statements();
        let (status, _, body) = get_from_router(&router, &request("e")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let hit = statements();
        assert!(
            !miss.is_empty() && miss.len() < hit.len(),
            "no matches: {} statements, many matches: {}",
            miss.len(),
            hit.len()
        );
        let filters = body["matching_filters"].as_array().unwrap();
        let sizes = ["set", "bonus", "quest"]
            .map(|key| filters.iter().find(|filter| filter["parameter"] == key).unwrap()["count"].as_u64().unwrap());
        (sizes, [miss, hit])
    }

    let (small, before) = measure(fixture_db_path()).await;
    let (large, after) = measure(authored_db_path()).await;
    assert!(small.iter().zip(&large).all(|(a, b)| a < b), "{small:?} {large:?}");
    for (fixture, authored) in before.iter().zip(&after) {
        assert_eq!(fixture.len(), authored.len());
        assert_eq!(fixture, authored);
    }
}

#[tokio::test]
async fn item_pack_query_count_does_not_grow_with_rows_or_sources() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    static PACK_QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state_with_data_edits("entity-resolution-counts", |data_dir| {
        std::fs::write(
            data_dir.join("redirects.toml"),
            "[[redirect]]\nkind = \"quests\"\nfrom = \"former-counted-quest\"\nto = \"ghosts-of-perdition\"\nsince = \"2026-11-15\"\n",
        )
        .unwrap();
    });
    let quest_id: i64 = state
        .read_db(|db| {
            Ok(db.query_row("SELECT id FROM quests WHERE slug = 'ghosts-of-perdition'", [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(statement, _) = event {
                        QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                        if statement.sql().contains("loot_adventure_packs") {
                            PACK_QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let mut cases = [
        ("", 0),
        ("&q=free%20to%20play", 5),
        ("&q=free%20to%20play&sort=name", 5),
        ("&pack=Free%20to%20Play", 1),
        ("&pack=Free%20to%20Play&pack=Magic%20of%20Myth%20Drannor", 1),
        ("&slot=Ring", 1),
        ("&pack=Free%20to%20Play&category=Weapon", 2),
        ("&quest=ghosts-of-perdition", 2),
        ("&quest=ghosts-of-perdition&quest=book-burning", 3),
    ]
    .into_iter()
    .map(|(filter, added_queries)| (filter.to_string(), added_queries))
    .collect::<Vec<_>>();
    for (address, resolution_queries) in
        [("ghosts-of-perdition", 1), ("former-counted-quest", 2), (&quest_id.to_string(), 3)]
    {
        for repetitions in [1, 3] {
            cases.push((format!("&quest={address}").repeat(repetitions), resolution_queries + 1));
        }
    }
    for (filter, added_queries) in cases {
        for limit in [1, 10000] {
            QUERY_COUNT.store(0, Ordering::SeqCst);
            let (status, _, page) = get_from(state.clone(), &format!("/v1/items?limit={limit}{filter}")).await;
            assert_eq!(status, StatusCode::OK, "{filter}: {page}");
            assert_eq!(
                QUERY_COUNT.load(Ordering::SeqCst),
                4 + added_queries,
                "four listing queries plus search, vocabulary membership and entity resolution: {filter}, limit {limit}"
            );
            assert!(page["total"].as_i64().unwrap() > 1);
            assert_eq!(
                page["items"].as_array().unwrap().len(),
                if limit == 1 { 1 } else { page["total"].as_u64().unwrap() as usize }
            );
        }
    }
    for (item_name, source_count) in [("Ethereal Great Crossbow", 1), ("Five Rings", 2)] {
        let item_id = id_of_item_named(item_name).await;
        PACK_QUERY_COUNT.store(0, Ordering::SeqCst);
        let (status, _, detail) = get_from(state.clone(), &format!("/v1/items/{item_id}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["sources"].as_array().unwrap().len(), source_count);
        assert_eq!(PACK_QUERY_COUNT.load(Ordering::SeqCst), 1, "detail reads the roll-up once: {item_name}");
    }
}

#[tokio::test]
async fn saga_sources_preserve_rarity_while_item_pack_filters_roll_up_quests() {
    let detail = item_detail_named("Five%20Rings").await;
    let saga_sources: Vec<_> =
        detail["sources"].as_array().unwrap().iter().filter(|source| source["kind"] == "saga").collect();
    assert_eq!(saga_sources.len(), 2);
    assert_eq!(
        saga_sources.iter().map(|source| source["is_rare"].as_bool().unwrap()).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(detail["adventure_packs"], serde_json::json!([]));
    let (_, _, page) = get("/v1/items?q=Five%20Rings").await;
    assert_eq!(
        page["items"][0]["packs"][0]["name"], "Chill of Ravenloft",
        "the alphabetically first of its saga's two quest packs"
    );
    for pack_name in ["Chill%20of%20Ravenloft", "Masterminds%20of%20Sharn"] {
        for parameter in ["pack", "q"] {
            let (_, _, matches) = get(&format!("/v1/items?{parameter}={pack_name}&limit=10000")).await;
            assert!(item_names(&matches).contains(&"Five Rings"), "{parameter}={pack_name}");
        }
    }
}

#[tokio::test]
async fn quest_sources_preserve_distinct_chests_for_items_and_augments() {
    for (case_index, (first_chest, second_chest)) in [
        (Some("end chest"), Some("end chest")),
        (Some("end chest"), Some("optional chest")),
        (Some("end chest"), None),
        (None, Some("end chest")),
        (None, None),
    ]
    .into_iter()
    .enumerate()
    {
        let state = fixture_state_with_data_edits(&format!("pack-chests-{case_index}"), |data_dir| {
            for (relative_path, is_item) in [
                ("packs/shared/events/treasure-of-crystal-cove/gear/bold-trinket.toml", true),
                ("packs/shared/augments/sunandmoon/lunar-gem-of-magical-protection-heroic.toml", false),
            ] {
                let path = input_file(data_dir, relative_path);
                let mut contents = std::fs::read_to_string(&path).unwrap();
                for (quest_name, chest) in [("The Grotto", first_chest), ("Redemption", second_chest)] {
                    contents.push_str(&format!(
                        "\n[[source]]\nkind = \"quest\"\nname = {quest_name:?}\nloot_type = \"chest\"\n"
                    ));
                    if let Some(chest) = chest {
                        contents.push_str(&format!("chest = {chest:?}\n"));
                    }
                    if is_item {
                        contents.push_str(&format!(
                            "\n[[source]]\nkind = \"quest\"\nname = {quest_name:?}\nloot_type = \"reward\"\n"
                        ));
                    }
                }
                std::fs::write(path, contents).unwrap();
            }
        });
        for (resource, search_text) in
            [("items", "Bold%20Trinket"), ("augments", "Lunar%20Gem%20of%20Magical%20Protection")]
        {
            let (_, _, page) = get_from(state.clone(), &format!("/v1/{resource}?q={search_text}")).await;
            let (status, _, detail) =
                get_from(state.clone(), &format!("/v1/{resource}/{}", page[resource][0]["id"])).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(detail["adventure_packs"], serde_json::json!([]));
            let quests: Vec<_> = detail["quests"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|quest| quest["pack"]["name"] == "Free to Play")
                .collect();
            assert_eq!(quests.len(), 2 * (1 + usize::from(resource == "items")), "{resource}: {detail}");
            let chest_rows: Vec<_> = quests.iter().filter(|quest| quest["loot_type"] == "chest").collect();
            let mut observed_chests: Vec<_> = chest_rows.iter().map(|quest| quest["chest"].as_str()).collect();
            observed_chests.sort();
            let mut requested_chests = vec![first_chest, second_chest];
            requested_chests.sort();
            assert_eq!(observed_chests, requested_chests, "{resource}: case {case_index}");
            assert!(quests.iter().all(|quest| quest["is_rare"] == false));
            if resource == "items" {
                assert_eq!(quests.iter().filter(|quest| quest["loot_type"] == "reward").count(), 2);
            }
        }
    }
}

#[tokio::test]
async fn items_list_counts_pack_wide_drops_in_the_pack_and_rare_filters() {
    let (_, _, magic) = get("/v1/items?pack=Magic%20of%20Myth%20Drannor").await;
    let names: Vec<&str> =
        magic["items"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"Light Crossbow of the Golden Age"), "{names:?}");
    let crossbow = magic["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "Light Crossbow of the Golden Age")
        .unwrap();
    assert_eq!(
        (&crossbow["packs"][0]["name"], &crossbow["is_rare"]),
        (&serde_json::json!("Magic of Myth Drannor"), &serde_json::json!(true))
    );
}

fn assert_never_cached(response: &axum::response::Response, what: &str) {
    assert_eq!(
        response.headers().get(header::CACHE_CONTROL).map(|v| v.to_str().unwrap()),
        Some("no-store"),
        "{what} ({}) must not be cached: {:?}",
        response.status(),
        response.headers()
    );
    assert!(response.headers().get(header::ETAG).is_none(), "{what} must carry no ETag: {:?}", response.headers());
}

#[tokio::test]
async fn error_responses_are_never_cached() {
    for (path, expected_status) in [
        ("/v1/items/999999", StatusCode::NOT_FOUND),
        ("/v1/items?category=Hat", StatusCode::BAD_REQUEST),
        ("/no-such-route", StatusCode::NOT_FOUND),
        ("/icons/items/Quarterstaff_6a.png", StatusCode::NOT_FOUND),
    ] {
        let response = response_to_cross_origin_get(app(fixture_state()), path).await;
        assert_eq!(response.status(), expected_status, "{path}");
        assert_never_cached(&response, path);
    }

    let router = app(fixture_state().with_rate_limit());
    let mut rate_limited_response = None;
    for _ in 0..200 {
        let response = response_to_cross_origin_get(router.clone(), "/v1/effects").await;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            rate_limited_response = Some(response);
            break;
        }
    }
    assert_never_cached(&rate_limited_response.expect("the burst of 100 runs out within 200 requests"), "a 429");

    let response_without_client_address = app(fixture_state().with_rate_limit())
        .oneshot(axum::http::request::Builder::new().method("GET").uri("/v1/effects").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response_without_client_address.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_never_cached(&response_without_client_address, "the rate limiter's 500");
}

#[tokio::test]
async fn version_is_revalidated_on_every_use_and_answers_304_while_unchanged() {
    let (_, headers, _) = get("/v1/version").await;
    assert_eq!(headers.get(header::CACHE_CONTROL).unwrap(), "no-cache");
    let etag = headers.get(header::ETAG).expect("version keeps its ETag").clone();
    let response = app(fixture_state())
        .oneshot(
            axum::http::request::Builder::new()
                .method("GET")
                .uri("/v1/version")
                .header(header::IF_NONE_MATCH, etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(response.headers().get(header::CACHE_CONTROL).unwrap(), "no-cache");
}

#[tokio::test]
async fn data_responses_are_revalidated_on_every_use() {
    const DATA_CACHE_CONTROL: &str = "public, max-age=0, must-revalidate";
    let icons_dir = std::env::temp_dir().join(format!("ddo-api-cache-icons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&icons_dir);
    common::copy_files(&fixture_data_dir().join("icons"), &icons_dir);
    let router = app(fixture_state().with_icons_dir(&icons_dir));
    let response_to = |request| router.clone().oneshot(request);

    let data_response = response_to(
        axum::http::request::Builder::new().method("GET").uri("/v1/items?q=sireth").body(Body::empty()).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(data_response.status(), StatusCode::OK);
    assert_eq!(data_response.headers().get(header::CACHE_CONTROL).unwrap(), DATA_CACHE_CONTROL);
    let etag = data_response.headers().get(header::ETAG).unwrap().clone();
    let not_modified_response = response_to(
        axum::http::request::Builder::new()
            .method("GET")
            .uri("/v1/items?q=sireth")
            .header(header::IF_NONE_MATCH, etag)
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(not_modified_response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(not_modified_response.headers().get(header::CACHE_CONTROL).unwrap(), DATA_CACHE_CONTROL);

    for path in ["/v1/dump.sqlite", "/icons/items/Quarterstaff_6a.png"] {
        let response =
            response_to(axum::http::request::Builder::new().method("GET").uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers().get(header::CACHE_CONTROL).unwrap(), DATA_CACHE_CONTROL, "{path}");
    }
}

#[tokio::test]
async fn a_new_api_build_changes_every_etag_even_on_the_same_dataset() {
    let etag_from = |state: AppState| async move {
        let response = app(state)
            .oneshot(
                axum::http::request::Builder::new()
                    .method("GET")
                    .uri("/v1/items?q=sireth")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        response.headers().get(header::ETAG).unwrap().clone()
    };
    let first_build_etag = etag_from(fixture_state().with_api_commit("aaaaaaa")).await;
    let second_build_etag = etag_from(fixture_state().with_api_commit("bbbbbbb")).await;
    assert_ne!(first_build_etag, second_build_etag);

    let response = app(fixture_state().with_api_commit("bbbbbbb"))
        .oneshot(axum::http::request::Builder::new().method("GET").uri("/v1/version").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let version: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(version["api_commit"], "bbbbbbb");
}

#[tokio::test]
async fn batch_slug_filters_resolve_addresses_and_ignore_unknowns() {
    let addresses = [("items", "legendary-cloak-of-winter"), ("effects", "striding"), ("sets", "the-inevitable-grave")];
    let state = fixture_state_with_data_edits("batch-slug-filters", |root| {
        let redirects = addresses
            .iter()
            .map(|(kind, slug)| {
                format!(
                    "[[redirect]]\nkind = {kind:?}\nfrom = \"former-{kind}\"\nto = {slug:?}\n\
                     since = \"2026-11-30\"\n"
                )
            })
            .collect::<String>();
        std::fs::write(root.join("redirects.toml"), redirects).unwrap();
    });
    for (kind, slug) in addresses {
        let (_, _, detail) = get_from(state.clone(), &format!("/v1/{kind}/{slug}")).await;
        let (status, _, summary) = get_from(state.clone(), &format!("/v1/{kind}?slug={slug}")).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {summary}");
        assert_eq!(summary["total"], 1, "{kind}: {summary}");
        assert_eq!(summary[kind][0]["id"], detail["id"]);
        for query in [
            format!("slug=former-{kind}"),
            format!("slug={}", detail["id"]),
            format!("slug=%20{slug}%20&slug=&slug={slug}&slug=unknown-batch-slug"),
        ] {
            let (status, _, page) = get_from(state.clone(), &format!("/v1/{kind}?{query}")).await;
            assert_eq!(status, StatusCode::OK, "{kind}?{query}: {page}");
            assert_eq!(page, summary, "{kind}?{query}");
        }
        let (status, _, empty) = get_from(state.clone(), &format!("/v1/{kind}?slug=unknown-batch-slug")).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {empty}");
        assert_eq!(empty["total"], 0);
        assert_eq!(empty[kind], serde_json::json!([]));
        let (_, _, unfiltered) = get_from(state.clone(), &format!("/v1/{kind}")).await;
        let (_, _, blank) = get_from(state.clone(), &format!("/v1/{kind}?slug=%20&slug=")).await;
        assert_eq!(blank, unfiltered);
    }
}

#[tokio::test]
async fn batch_full_pages_match_modern_details_and_cap_at_fifty() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (_, _, document) = get_from(state.clone(), "/v1/openapi.json").await;
    for (kind, slugs) in [
        (
            "items",
            [
                "legendary-docent-of-the-artblade",
                "legendary-bracelets-of-flourishing-fauna",
                "legendary-cloak-of-the-forests-blade",
            ],
        ),
        ("effects", ["legendary-dust", "legendary-magma-surge-guard", "legendary-radiance"]),
        ("sets", ["legendary-dreadkeeper", "legendary-feywild-dreamer", "legendary-profane-experiment"]),
    ] {
        let parameters =
            slugs.iter().rev().map(|slug| ("slug", *slug)).chain([("slug", "unknown-batch-slug")]).collect::<Vec<_>>();
        let query = serde_urlencoded::to_string(&parameters).unwrap();
        let path = format!("/v1/{kind}");
        let schema = &document["paths"][&path]["get"]["responses"]["200"]["content"]["application/json"]["schema"];
        let schemas = document["components"]["schemas"].as_object().unwrap();
        for carrier_query in if kind == "effects" {
            vec![
                "",
                "&items_limit=0&augments_limit=0&set_tiers_limit=0",
                "&items_limit=2&items_offset=1&augments_limit=1&augments_offset=2\
                 &set_tiers_limit=1&set_tiers_offset=1&include_legacy=true",
            ]
        } else {
            vec![""]
        } {
            let (status, _, page) = get_from(state.clone(), &format!("{path}?{query}&view=full{carrier_query}")).await;
            assert_eq!(status, StatusCode::OK, "{kind}: {page}");
            assert_eq!(page["total"], 3, "{kind}: {page}");
            let rows = page[kind].as_array().unwrap();
            assert_eq!(rows.len(), 3);
            assert!(rows.windows(2).all(|pair| pair[0]["name"].as_str() <= pair[1]["name"].as_str()));
            response_matches_schema(&page, schema, schemas, &path).unwrap();
            for row in rows {
                let slug = row["slug"].as_str().unwrap();
                assert!(slugs.contains(&slug), "{kind}: {slug}");
                let (status, _, mut detail) =
                    get_from(state.clone(), &format!("{path}/{slug}?{}", carrier_query.trim_start_matches('&'))).await;
                assert_eq!(status, StatusCode::OK);
                if kind == "items" {
                    assert_eq!(row.get("matched"), Some(&Value::Null));
                    detail["matched"] = Value::Null;
                }
                assert_eq!(*row, detail, "{kind}/{slug}{carrier_query}");
            }
            let (_, _, repeated) = get_from(state.clone(), &format!("{path}?{query}&view=full{carrier_query}")).await;
            assert_eq!(page, repeated);
        }
        let (status, _, summary) = get_from(state.clone(), &format!("{path}?{query}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(summary["total"], 3);
        assert_eq!(summary[kind].as_array().unwrap().len(), 3);
        for requested_limit in ["", "&limit=51", "&limit=10000"] {
            let (status, _, page) = get_from(state.clone(), &format!("{path}?view=full{requested_limit}")).await;
            assert_eq!(status, StatusCode::OK, "{kind}: {page}");
            assert_eq!(page["limit"], 50);
            assert_eq!(page[kind].as_array().unwrap().len(), 50);
        }
        let (_, _, page) =
            get_from(state.clone(), &format!("{path}?{query}&view=full&sort=-name&limit=1&offset=1")).await;
        assert_eq!(page["total"], 3);
        assert_eq!(page["offset"], 1);
        assert_eq!(page[kind][0]["slug"], summary[kind][1]["slug"]);
    }
}

#[tokio::test]
async fn effect_zero_carrier_limits_keep_totals_without_rows() {
    let (_, _, default_detail) = get("/v1/effects/striding").await;
    assert!(default_detail["items"]["total"].as_i64().unwrap() > 0);
    let (status, _, detail) = get("/v1/effects/striding?items_limit=0&augments_limit=0&set_tiers_limit=0").await;
    assert_eq!(status, StatusCode::OK);
    for key in ["items", "augments", "set_tiers"] {
        assert_eq!(detail[key]["limit"], 0, "{key}: {}", detail[key]);
        assert_eq!(detail[key][key], serde_json::json!([]));
        assert_eq!(detail[key]["total"], default_detail[key]["total"]);
    }
}

#[tokio::test]
async fn batch_view_documentation_shares_carrier_parameters_and_examples() {
    let (_, _, document) = get("/v1/openapi.json").await;
    let detail_parameters = document["paths"]["/v1/effects/{slug}"]["get"]["parameters"].as_array().unwrap();
    let list_parameters = document["paths"]["/v1/effects"]["get"]["parameters"].as_array().unwrap();
    for parameter in detail_parameters.iter().filter(|parameter| parameter["in"] == "query") {
        assert_eq!(Some(parameter), list_parameters.iter().find(|listed| listed["name"] == parameter["name"]));
    }
    for kind in ["items", "effects", "sets"] {
        let operation = &document["paths"][format!("/v1/{kind}")]["get"];
        let parameters = operation["parameters"].as_array().unwrap();
        let slug = parameters.iter().find(|parameter| parameter["name"] == "slug").unwrap();
        assert_eq!(slug["x-unknown-values"], "ignore");
        assert_eq!(slug["explode"], true);
        let examples = &operation["responses"]["200"]["content"]["application/json"]["examples"];
        for view in ["summary", "full"] {
            assert!(
                examples[view]["value"][kind].as_array().is_some_and(|rows| !rows.is_empty()),
                "{kind}: missing {view} example"
            );
        }
    }
}

#[tokio::test]
async fn slots_by_kind_name_the_vaults_recipe_groups() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (_, _, system) = get_from(state.clone(), "/v1/crafting-systems/vaults-of-the-artificers").await;
    let (status, _, item) = get_from(state, "/v1/items/epic-blasting-chime").await;
    assert_eq!(status, StatusCode::OK, "{item}");
    let slots = item["crafting_slots"].as_array().expect("Epic Blasting Chime must serve crafting_slots");
    assert_eq!(slots.len(), 2);
    for (slot, name) in slots.iter().zip(["Tier 2", "Tier 3"]) {
        assert_eq!(slot["name"], name);
        assert_eq!(
            slot["crafting_system"],
            serde_json::json!({"id":system["id"],"slug":"vaults-of-the-artificers","name":"Vaults of the Artificers"})
        );
    }
    assert!(item.get("augment_slots").is_none());
}

#[tokio::test]
async fn slots_by_kind_keep_artifact_mirrors_with_their_system() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, item) = get_from(state, "/v1/items/dinosaur-bone-belt").await;
    assert_eq!(status, StatusCode::OK, "{item}");
    let slots = item["crafting_slots"].as_array().expect("artifact accessory slots must be crafting_slots");
    assert_eq!(slots.len(), 4);
    for (position, slot) in slots.iter().enumerate() {
        assert_eq!(slot["sort_order"], position);
        assert_eq!(slot["crafting_system"]["slug"], "dinosaur-bone-crafting");
        assert_eq!(slot["name"], Value::Null, "a mirror has no directly filling recipe group");
        assert!(slot["slot_type"]["name"].as_str().unwrap().starts_with("isle of dread: artifact "));
    }
}

#[tokio::test]
async fn slots_by_kind_explain_random_effects() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, item) = get_from(state, "/v1/items/prismatic-cloak-blue-level-28").await;
    assert_eq!(status, StatusCode::OK, "{item}");
    let slots = item["random_effects"].as_array().expect("Prismatic Cloak must serve random_effects");
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0]["sort_order"], 0);
    assert_eq!(slots[0]["option_set"]["slug"], "crafting-variant-prismatic-cloak-blue-level-26");
    assert!(!slots[0]["options"].as_array().unwrap().is_empty());
    assert_eq!(slots[0]["not_crafting_reason"], "A random roll of one effect per drop, not a crafting choice.");
}

#[tokio::test]
async fn slots_by_kind_classify_granted_crafting_slots_on_lists_and_details() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, page) =
        get_from(state.clone(), "/v1/augments?slot=crafting%3A%20thunderforged%20tier%201&limit=1000").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let augment =
        page["augments"].as_array().unwrap().iter().find(|row| row["slug"] == "dwarvencraft-combustion").unwrap();
    let (status, _, detail) = get_from(state, "/v1/augments/dwarvencraft-combustion").await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(augment["grants_sockets"], detail["grants_sockets"]);
    let granted = &augment["grants_sockets"][0];
    assert_eq!(granted["name"], "crafting: thunderforged tier 2");
    assert_eq!(granted.get("kind"), Some(&serde_json::json!("crafting_slot")));
    assert_eq!(granted["crafting_system"]["slug"], "thunder-forged");
}

#[tokio::test]
async fn slots_by_kind_classify_granted_color_sockets() {
    let (status, _, set) = get("/v1/socket-option-sets/crafting-nearly-finished-bazmorath-the-curator-of-decay").await;
    assert_eq!(status, StatusCode::OK, "{set}");
    let granted = &set["options"][0]["grants_sockets"][0];
    assert_eq!(granted["name"], "purple");
    assert_eq!(granted.get("kind"), Some(&serde_json::json!("augment_socket")));
    assert_eq!(granted.get("crafting_system"), Some(&Value::Null));
}

#[tokio::test]
async fn an_option_that_adds_two_slots_serves_both_in_order_on_the_item_and_in_the_picker() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, item) = get_from(state.clone(), "/v1/items/the-eclipse-itself").await;
    assert_eq!(status, StatusCode::OK, "{item}");
    let slots = item_slots(&item);
    let socket = slots.iter().find(|slot| slot["slot_type"]["name"] == "crafting: nearly finished").unwrap();
    let (status, _, picker) = get_from(
        state,
        "/v1/crafting-systems/nearly-finished/options?item=the-eclipse-itself&slot=crafting%3A%20nearly%20finished",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{picker}");
    for options in [&socket["options"], &picker["options"]] {
        assert_eq!(options.as_array().unwrap().len(), 1, "{options}");
        let granted = options[0]["grants_sockets"].as_array().unwrap();
        assert_eq!(granted.iter().map(|slot| &slot["name"]).collect::<Vec<_>>(), ["purple", "orange"]);
        assert!(options[0].get("grants_slot").is_none(), "one slot cannot stand for both: {options}");
    }
}

#[tokio::test]
async fn slots_by_kind_keep_legacy_crafting_slots_without_a_system() {
    let state = AppState::open(authored_db_path()).unwrap();
    let (status, _, item) = get_from(state, "/v1/items/3-combustion-scorched-bastard-sword").await;
    assert_eq!(status, StatusCode::OK, "{item}");
    assert_eq!(item["is_legacy"], true);
    let slots = item["crafting_slots"].as_array().expect("legacy slots keep their crafting classification");
    assert_eq!(slots.len(), 2);
    for slot in slots {
        assert_eq!(slot["crafting_system"], Value::Null);
        assert_eq!(slot["name"], Value::Null);
        assert_eq!(
            slot["not_crafting_reason"],
            "ToEE crafting was largely discontinued in Update 56; base items and ingredients no longer drop."
        );
    }
}
