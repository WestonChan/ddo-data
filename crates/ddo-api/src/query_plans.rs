use ddo_model::enums::SourceKind;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, Params, StatementStatus};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

struct PlanStep {
    parent: i64,
    detail: String,
}

impl PlanStep {
    fn reads_whole_table(&self) -> bool {
        let is_unconstrained_search = self.detail.starts_with("SEARCH ") && !self.detail.contains('(');
        self.detail.starts_with("SCAN ") || is_unconstrained_search
    }
}

pub(crate) struct QueryPlan {
    steps: BTreeMap<i64, PlanStep>,
}

impl QueryPlan {
    pub(crate) fn of(db: &Connection, sql: &str, parameters: impl Params) -> Self {
        let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let steps = statement
            .query_map(parameters, |row| Ok((row.get(0)?, PlanStep { parent: row.get(1)?, detail: row.get(3)? })))
            .unwrap();
        Self { steps: steps.collect::<rusqlite::Result<_>>().unwrap() }
    }

    fn scans(&self) -> impl Iterator<Item = (&i64, &PlanStep)> {
        self.steps.iter().filter(|(_, step)| step.reads_whole_table())
    }

    pub(crate) fn correlated_scans(&self) -> Vec<String> {
        self.scans()
            .filter_map(|(_, scan)| {
                std::iter::successors(self.steps.get(&scan.parent), |step| self.steps.get(&step.parent))
                    .find(|step| step.detail.starts_with("CORRELATED "))
                    .map(|subquery| format!("{} -> {}", subquery.detail, scan.detail))
            })
            .collect()
    }

    fn inner_loop_scans(&self) -> Vec<String> {
        self.scans()
            .filter_map(|(id, scan)| {
                self.steps
                    .range(..id)
                    .map(|(_, step)| step)
                    .filter(|step| step.parent == scan.parent)
                    .find(|step| step.detail.starts_with("SCAN ") || step.detail.starts_with("SEARCH "))
                    .map(|outer_loop| format!("{} -> {}", outer_loop.detail, scan.detail))
            })
            .collect()
    }
}

const UPGRADE_VIEW: &str = "crafting_recipe_item_upgrades";

fn scans_repeated_for_each_row(db: &Connection, sql: &str) -> Vec<String> {
    let plan = QueryPlan::of(db, sql, []);
    let scans = plan.correlated_scans().into_iter().chain(plan.inner_loop_scans());
    scans.map(|scan| format!("{scan}\n  {sql}")).collect()
}

fn relations_read(db: &Connection, sql: &str) -> BTreeSet<String> {
    let relations = Arc::new(Mutex::new(BTreeSet::new()));
    let seen = relations.clone();
    db.authorizer(Some(move |context: AuthContext<'_>| {
        let table = if let AuthAction::Read { table_name, .. } = context.action { Some(table_name) } else { None };
        seen.lock().unwrap().extend(table.into_iter().chain(context.accessor).map(str::to_string));
        Authorization::Allow
    }))
    .unwrap();
    db.prepare(sql).unwrap();
    db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>).unwrap();
    let relations = std::mem::take(&mut *relations.lock().unwrap());
    relations
}

pub(crate) struct ServedFixture {
    pub(crate) db: Connection,
    pub(crate) state: crate::AppState,
    _files: tempfile::TempDir,
}

impl ServedFixture {
    pub(crate) fn build() -> Self {
        Self::from_data(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data"))
    }

    pub(crate) fn from_data(data: &std::path::Path) -> Self {
        let files = tempfile::tempdir().unwrap();
        let path = files.path().join("fixture.db");
        let mut db = Connection::open(&path).unwrap();
        ddo_etl::tree::build_from_data(data, &mut db).unwrap();
        let state = crate::AppState::open(&path).unwrap();
        Self { db, state, _files: files }
    }

    pub(crate) fn router(&self) -> axum::Router {
        crate::app(self.state.clone())
    }
}

async fn trace(state: &crate::AppState, events: TraceEventCodes, recorder: fn(TraceEvent<'_>)) {
    let trace_connection = move |db: &Connection| {
        db.trace_v2(events, Some(recorder));
        Ok(())
    };
    state.read_db(trace_connection).await.unwrap();
}

pub(crate) fn item_list_path(parameters: &[(&str, &str)]) -> String {
    format!("/v1/items?{}", serde_urlencoded::to_string(parameters).unwrap())
}

const MATCH_SWITCHES: [&str; 4] =
    ["include_set_bonuses", "include_crafting", "include_color_augments", "include_random_effects"];

pub(crate) fn every_switch_combination() -> impl Iterator<Item = Vec<(&'static str, &'static str)>> {
    (0..1 << MATCH_SWITCHES.len()).map(|combination| {
        let chosen = MATCH_SWITCHES.into_iter().enumerate().filter(|(index, _)| combination & (1 << index) != 0);
        chosen.map(|(_, switch)| (switch, "true")).collect()
    })
}

async fn nested_collection_paths(router: &axum::Router, route: &str) -> Option<Vec<String>> {
    let collection = crate::request_paths::NestedCollection::for_route(route).unwrap()?;
    let paths = collection
        .enumerate(|path| async move { crate::request_paths::json_response(router, &path).await })
        .await
        .unwrap();
    Some(paths)
}

async fn every_json_request_path(router: &axum::Router) -> Vec<String> {
    let document = crate::request_paths::json_response(router, "/v1/openapi.json").await.unwrap();
    let mut paths = Vec::new();
    for (route, operations) in document["paths"].as_object().unwrap() {
        if operations["get"]["responses"]["200"]["content"]["application/json"].is_null() {
            continue;
        }
        if let Some(nested) = nested_collection_paths(router, route).await {
            paths.extend(nested);
        } else if let Some(list) = route.strip_suffix("/{slug}") {
            let page = crate::request_paths::json_response(router, &format!("{list}?limit=10000")).await.unwrap();
            let rows = page.as_object().unwrap().values().filter_map(Value::as_array).flatten();
            paths.extend(rows.map(|row| format!("{list}/{}", row["slug"].as_str().unwrap())));
        } else {
            paths.push(route.clone());
        }
    }
    paths
}

#[tokio::test]
async fn no_served_query_scans_the_upgrade_view_again_for_each_row() {
    static STATEMENTS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let fixture = ServedFixture::build();
    trace(&fixture.state, TraceEventCodes::SQLITE_TRACE_STMT, |event| {
        if let TraceEvent::Stmt(statement, _) = event {
            STATEMENTS.lock().unwrap().extend(statement.expanded_sql());
        }
    })
    .await;
    let router = fixture.router();
    for path in every_json_request_path(&router).await {
        crate::request_paths::json_response(&router, &path).await.unwrap();
    }
    let statements = std::mem::take(&mut *STATEMENTS.lock().unwrap());
    let readers =
        statements.iter().filter(|sql| relations_read(&fixture.db, sql).contains(UPGRADE_VIEW)).collect::<Vec<_>>();
    assert!(!readers.is_empty(), "no request read {UPGRADE_VIEW}");
    let violations = readers.iter().flat_map(|sql| scans_repeated_for_each_row(&fixture.db, sql)).collect::<Vec<_>>();
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn the_upgrade_view_scans_nothing_for_each_row_whichever_columns_filter_it() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(ddo_model::ddl()).unwrap();
    let columns = ["recipe_id", "item_id", "sort_order", "option_id"];
    let violations = (0..1 << columns.len())
        .flat_map(|selection| {
            let filtered = columns.iter().enumerate().filter(|(position, _)| selection & (1 << position) != 0);
            let conditions = filtered.map(|(_, column)| format!("{column} IN (1,2)")).collect::<Vec<_>>();
            let filter = if conditions.is_empty() { "1".into() } else { conditions.join(" AND ") };
            scans_repeated_for_each_row(&db, &format!("SELECT * FROM {UPGRADE_VIEW} WHERE {filter}"))
        })
        .collect::<Vec<_>>();
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

const BONUSES: [(&str, &str); 3] =
    [("bonus", "Healing Amplification"), ("bonus", "Melee Threat Generation"), ("bonus", "Constitution")];

#[tokio::test]
async fn several_bonuses_run_only_the_statements_each_runs_alone() {
    static STATEMENTS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let fixture = ServedFixture::build();
    trace(&fixture.state, TraceEventCodes::SQLITE_TRACE_STMT, |event| {
        if let TraceEvent::Stmt(statement, _) = event {
            STATEMENTS.lock().unwrap().insert(statement.sql().into_owned());
        }
    })
    .await;
    let router = fixture.router();
    for match_mode in ["any", "all"] {
        let switches = MATCH_SWITCHES.map(|switch| (switch, "true"));
        let options = [&switches[..], &[("bonus_match", match_mode)]].concat();
        let mut run_alone = BTreeSet::new();
        for bonus in BONUSES {
            crate::request_paths::json_response(&router, &item_list_path(&[&[bonus], &options[..]].concat()))
                .await
                .unwrap();
            run_alone.append(&mut STATEMENTS.lock().unwrap());
        }
        crate::request_paths::json_response(&router, &item_list_path(&[&BONUSES[..], &options[..]].concat()))
            .await
            .unwrap();
        let run_together = std::mem::take(&mut *STATEMENTS.lock().unwrap());
        let only_together = run_together.difference(&run_alone).collect::<Vec<_>>();
        let only_alone = run_alone.difference(&run_together).collect::<Vec<_>>();
        assert!(only_together.is_empty(), "{match_mode}: only for several bonuses: {only_together:#?}");
        assert!(only_alone.is_empty(), "{match_mode}: only for one bonus: {only_alone:#?}");
    }
}

#[tokio::test]
async fn no_bonus_or_set_filter_tests_each_item_against_effects_or_slot_types() {
    static STATEMENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let fixture = ServedFixture::build();
    trace(&fixture.state, TraceEventCodes::SQLITE_TRACE_STMT, |event| {
        if let TraceEvent::Stmt(statement, _) = event {
            STATEMENTS.lock().unwrap().push(statement.sql().into_owned());
        }
    })
    .await;
    let router = fixture.router();
    for switches in every_switch_combination() {
        let path = item_list_path(&[&BONUSES[..], &[("set", "Eminence of Winter")], &switches[..]].concat());
        crate::request_paths::json_response(&router, &path).await.unwrap();
        let statements = std::mem::take(&mut *STATEMENTS.lock().unwrap());
        let reads = statements.iter().map(|sql| (sql, relations_read(&fixture.db, sql))).collect::<Vec<_>>();
        let readers_of = |relations: &[&str]| {
            let reads_all = |read: &BTreeSet<String>| relations.iter().all(|relation| read.contains(*relation));
            reads.iter().filter(|(_, read)| reads_all(read)).map(|(sql, _)| *sql).collect::<Vec<_>>()
        };
        let per_item_matches = readers_of(&["items", "item_effects"]);
        assert!(per_item_matches.is_empty(), "{path}: {per_item_matches:#?}");
        assert!(!readers_of(&["item_effects"]).is_empty(), "{path}: no statement read the items' effects");
        let classifies_slots = switches.iter().any(|(switch, _)| *switch != "include_set_bonuses");
        let slot_type_readers = readers_of(&["slot_type_kinds"]);
        assert_eq!(slot_type_readers.len(), usize::from(classifies_slots), "{path}: {slot_type_readers:#?}");
    }
}

fn typed_texts() -> [String; 4] {
    ["e".into(), "zzz".into(), ('a'..='t').map(|letter| format!("{letter} ")).collect(), "e".repeat(5_000)]
}

#[tokio::test]
async fn each_card_search_reads_the_stored_texts_once_whatever_is_typed() {
    static STATEMENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let fixture = ServedFixture::build();
    trace(&fixture.state, TraceEventCodes::SQLITE_TRACE_STMT, |event| {
        if let TraceEvent::Stmt(statement, _) = event {
            STATEMENTS.lock().unwrap().push(statement.sql().into_owned());
        }
    })
    .await;
    let router = fixture.router();
    let document = crate::request_paths::json_response(&router, "/v1/openapi.json").await.unwrap();
    let mut name_only = BTreeSet::new();
    for (route, operations) in document["paths"].as_object().unwrap() {
        if !operations["get"]["parameters"].as_array().into_iter().flatten().any(|parameter| parameter["name"] == "q") {
            continue;
        }
        let path = crate::request_paths::example_request_path(&router, route).await.unwrap();
        STATEMENTS.lock().unwrap().clear();
        let mut read_counts = BTreeSet::new();
        let mut item_statements = BTreeSet::new();
        for typed in typed_texts() {
            let query = serde_urlencoded::to_string([("q", &typed)]).unwrap();
            crate::request_paths::json_response(&router, &format!("{path}?{query}")).await.unwrap();
            let statements = std::mem::take(&mut *STATEMENTS.lock().unwrap());
            let reads = statements.iter().map(|sql| relations_read(&fixture.db, sql)).collect::<Vec<_>>();
            let line_reads = reads.iter().filter(|relations| relations.contains("search_texts")).collect::<Vec<_>>();
            read_counts.insert(line_reads.len());
            if !line_reads.is_empty() {
                assert_eq!(
                    line_reads,
                    [&BTreeSet::from(["search_texts".to_string()])],
                    "{path} {} letters",
                    typed.len()
                );
            }
            if route == "/v1/items" {
                assert_eq!(reads.iter().filter(|relations| relations.contains("search_sources")).count(), 1);
                item_statements.insert(statements.len());
            }
        }
        assert!(item_statements.len() <= 1, "{path} {item_statements:?}");
        assert_eq!(read_counts.len(), 1, "{path}");
        if read_counts.contains(&0) {
            name_only.insert(route.as_str());
        }
    }
    assert_eq!(
        name_only,
        BTreeSet::from([
            "/v1/equipment-slots",
            "/v1/weapon-types",
            "/v1/weapon-abilities",
            "/v1/item-materials",
            "/v1/damage-types",
            "/v1/augment-slot-types",
            "/v1/bonus-types",
            "/v1/patrons"
        ])
    );
}

#[tokio::test]
async fn a_long_typed_word_costs_no_more_than_a_short_one() {
    static STEPS: Mutex<i64> = Mutex::new(0);
    let fixture = ServedFixture::build();
    let mut steps = Vec::new();
    for typed in ["qzx".to_string(), "e".repeat(5_000)] {
        let path = item_list_path(&[("q", &typed)]);
        let served_steps = steps_to_serve(&fixture, &path, &STEPS, |event| {
            if let TraceEvent::Profile(statement, _) = event {
                *STEPS.lock().unwrap() += i64::from(statement.get_status(StatementStatus::VmStep));
            }
        });
        steps.push(served_steps.await);
    }
    assert!(steps[1] > 0 && steps[1] <= steps[0], "three letters took {} steps, a long word {}", steps[0], steps[1]);
}

fn copy_every_item(db: &Connection, copies: i64) {
    let item_columns: String = db
        .query_row(
            "SELECT group_concat('\"'||name||'\"') FROM pragma_table_info('items') WHERE name NOT IN ('id','slug','name')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let highest_id: i64 = db.query_row("SELECT MAX(id) FROM items", [], |row| row.get(0)).unwrap();
    for copy in 1..copies {
        let id_offset = highest_id * copy;
        db.execute_batch(&format!(
            "INSERT INTO items(id,slug,name,{item_columns})
             SELECT id+{id_offset},slug||'-copy-{copy}',name||' {copy}',{item_columns} FROM items WHERE id<={highest_id};
             INSERT INTO set_bonus_items(set_id,item_id)
             SELECT set_id,item_id+{id_offset} FROM set_bonus_items WHERE item_id<={highest_id};
             INSERT INTO item_effects(item_id,alias,effect_id,bonus_type_id,value,value2,sort_order)
             SELECT item_id+{id_offset},alias,effect_id,bonus_type_id,value,value2,sort_order
             FROM item_effects WHERE item_id<={highest_id};
             INSERT INTO item_augment_slots(item_id,sort_order,slot_id,option_set_id)
             SELECT item_id+{id_offset},sort_order,slot_id,option_set_id FROM item_augment_slots WHERE item_id<={highest_id};"
        ))
        .unwrap();
        for &source in SourceKind::ALL {
            let table = source.table_name();
            let columns: String = db
                .query_row(
                    "SELECT group_concat(name) FROM pragma_table_info(?1) WHERE name NOT IN ('id','owner_id')",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            db.execute(
                &format!(
                    "INSERT INTO {table}(owner_id,{columns})
                          SELECT owner_id+?1,{columns} FROM {table} WHERE owner_kind='item' AND owner_id<=?2"
                ),
                [id_offset, highest_id],
            )
            .unwrap();
        }
    }
    ddo_etl::tree::rederive_data_build_tables(db).unwrap();
}

async fn steps_to_serve<T: Default>(
    served: &ServedFixture,
    path: &str,
    counted_steps: &Mutex<T>,
    recorder: fn(TraceEvent<'_>),
) -> T {
    let state = crate::AppState::open(served.state.db_path()).unwrap();
    trace(&state, TraceEventCodes::SQLITE_TRACE_PROFILE, recorder).await;
    static ROUTES: std::sync::LazyLock<axum::Router<crate::AppState>> =
        std::sync::LazyLock::new(|| crate::documented_v1_routes().split_for_parts().0);
    crate::request_paths::json_response(&ROUTES.clone().with_state(state), path).await.unwrap();
    std::mem::take(&mut *counted_steps.lock().unwrap())
}

async fn assert_ascending_ids_for_tied_items(fixture: &ServedFixture, router: &axum::Router) {
    use crate::routes::v1::items::{item_list_columns, ITEMS_SORT_FIELDS};

    let columns = item_list_columns("sources", None);
    for &(field, expression) in ITEMS_SORT_FIELDS {
        let expression = match field {
            "quest" => "(SELECT MIN(quest_id) FROM source_places WHERE item_id = i.id)",
            _ => expression,
        };
        for (prefix, direction) in [("", "ASC"), ("-", "DESC")] {
            let path = format!("/v1/items?include_legacy=true&limit=10000&sort={prefix}{field}");
            let page = crate::request_paths::json_response(router, &path).await.unwrap();
            let actual = crate::db::row_ids(page["items"].as_array().unwrap());
            let expected = fixture
                .db
                .prepare(&format!(
                    "SELECT {columns} FROM items i JOIN equipment_slots es ON es.id = i.slot_id
                     ORDER BY {expression} {direction} NULLS LAST, i.id"
                ))
                .unwrap()
                .query_map([], |row| row.get::<_, i64>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            assert_eq!(actual, expected, "{path}");
        }
    }
}

async fn request_steps(fixture: &ServedFixture, path: &str) -> i64 {
    static STEPS: Mutex<i64> = Mutex::new(0);
    steps_to_serve(fixture, path, &STEPS, |event| {
        if let TraceEvent::Profile(statement, _) = event {
            *STEPS.lock().unwrap() += i64::from(statement.get_status(StatementStatus::VmStep).cast_unsigned());
        }
    })
    .await
}

#[tokio::test]
async fn source_queries_stay_within_twice_the_work_before_vendor_places() {
    use crate::routes::v1::items::ITEMS_SORT_FIELDS;
    let fixture = ServedFixture::from_data(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"));
    let filters = [
        ("pack", "Magic of Myth Drannor", 1_974_197),
        ("quest", "book-burning", 7_280),
        ("raid", "true", 286_088),
        ("rare", "true", 280_177),
        ("raid", "false", 88_270),
        ("rare", "false", 88_270),
    ];
    let queries = filters.into_iter().map(|(key, value, steps)| (item_list_path(&[(key, value)]), steps));
    let sorts = ITEMS_SORT_FIELDS.iter().flat_map(|&(field, _)| {
        let baseline = match field {
            "pack" => 2_959_211,
            "quest" => 1_046_140,
            "bonus" => 865_109,
            "crafting_system" => 797_340,
            "socket" => 582_600,
            "raid" | "is_raid" => 486_850,
            "quest_chain" => 452_512,
            "saga" => 435_310,
            "set" => 424_549,
            "rare" | "is_rare" => 411_355,
            "material" => 342_160,
            "attack_ability" | "damage_ability" => 321_058,
            _ => 199_466,
        };
        ["", "-"].map(|direction| (item_list_path(&[("sort", &format!("{direction}{field}"))]), baseline))
    });
    let place_requests = [
        ("/v1/quests/a-relic-of-a-sovereign-past", 1_601),
        ("/v1/quests/book-burning", 2_421),
        ("/v1/items/nightforge-aegis", 636_677),
        ("/v1/augments/perfect-silence", 134_099),
        ("/v1/events", 29_590),
        ("/v1/events/anniversary-party", 104_803),
        ("/v1/events/treasure-of-crystal-cove", 108_516),
        ("/v1/vendors/morten-edgewright", 133_808),
    ];
    let mut excessive = Vec::new();
    for (path, baseline) in queries.chain(sorts).chain(place_requests.map(|(path, steps)| (path.to_owned(), steps))) {
        let steps = request_steps(&fixture, &path).await;
        assert!(steps > 0, "{path}");
        if steps > 2 * baseline {
            excessive.push(format!("{path}: {steps} steps, baseline {baseline}"));
        }
    }
    assert!(excessive.is_empty(), "{}", excessive.join("\n"));
}

async fn page_steps(fixture: &ServedFixture, path: &str) -> i64 {
    static STEPS: Mutex<Vec<i64>> = Mutex::new(Vec::new());
    let measured = steps_to_serve(fixture, path, &STEPS, |event| {
        if let TraceEvent::Profile(statement, _) = event {
            if statement.sql().contains(" OFFSET ") {
                STEPS.lock().unwrap().push(i64::from(statement.get_status(StatementStatus::VmStep)));
            }
        }
    })
    .await;
    let [steps] = measured.as_slice() else { panic!("{path}: expected one page statement, got {measured:?}") };
    assert!(*steps > 0, "{path}");
    *steps
}

#[tokio::test]
async fn item_page_reads_packs_without_scanning_series_membership() {
    static SCANS: Mutex<Vec<i32>> = Mutex::new(Vec::new());
    let fixture = ServedFixture::build();
    let scans = steps_to_serve(&fixture, "/v1/items?include_legacy=true&limit=10000", &SCANS, |event| {
        if let TraceEvent::Profile(statement, _) = event {
            if statement.sql().contains("loot_adventure_packs") {
                SCANS.lock().unwrap().push(statement.get_status(StatementStatus::FullscanStep));
            }
        }
    })
    .await;
    assert_eq!(scans, [0]);
}

#[tokio::test]
async fn list_pages_skip_rows_cheaply_and_preserve_item_ties() {
    const LIMIT: i64 = 5;
    const MAXIMUM_STEPS_PER_SKIPPED_ROW: i64 = 120;
    let fixture = ServedFixture::build();
    let router = fixture.router();
    assert_ascending_ids_for_tied_items(&fixture, &router).await;
    let transaction = fixture.db.unchecked_transaction().unwrap();
    copy_every_item(&transaction, 8);
    transaction.commit().unwrap();

    let document = crate::request_paths::json_response(&router, "/v1/openapi.json").await.unwrap();
    let mut single_page_routes = BTreeSet::new();
    let mut largest_offset = 0;
    let mut excessive_costs = Vec::new();
    for (route, operations) in document["paths"].as_object().unwrap() {
        let Some(parameters) = operations["get"]["parameters"].as_array() else { continue };
        let parameter = |name: &str| parameters.iter().find(|p| p["in"] == "query" && p["name"] == name);
        if parameter("limit").is_none() || parameter("offset").is_none() {
            continue;
        }
        let paths = nested_collection_paths(&router, route).await.unwrap_or_else(|| vec![route.clone()]);
        let mut lists = Vec::new();
        for path in paths {
            let first = crate::request_paths::json_response(&router, &format!("{path}?limit=1")).await.unwrap();
            let total = first["total"].as_i64().unwrap();
            if total > LIMIT {
                lists.push((total, path));
            }
        }
        let Some((total, path)) = lists.into_iter().max_by_key(|(total, _)| *total) else {
            single_page_routes.insert(route.as_str());
            continue;
        };
        let last_offset = (total - 1) / LIMIT * LIMIT;
        let description = parameter("sort").unwrap()["description"].as_str().unwrap();
        let (fields, _) = description.split_once("Allowed fields: ").unwrap().1.split_once('.').unwrap();
        for field in fields.split(", ") {
            let page = format!("{path}?sort={field}&limit={LIMIT}");
            let start = page_steps(&fixture, &format!("{page}&offset=0")).await;
            let end = page_steps(&fixture, &format!("{page}&offset={last_offset}")).await;
            if end - start > last_offset * MAXIMUM_STEPS_PER_SKIPPED_ROW {
                excessive_costs.push(format!("{page}: {start} to {end} steps skipping {last_offset} rows"));
            }
            largest_offset = largest_offset.max(last_offset);
        }
    }
    assert_eq!(
        single_page_routes,
        BTreeSet::from([
            "/v1/classes",
            "/v1/clickies",
            "/v1/crafting-systems/{slug}/augments",
            "/v1/enhancement-trees",
            "/v1/events",
            "/v1/filigrees",
            "/v1/guild-buffs",
            "/v1/optional-buffs",
            "/v1/quest-chains",
            "/v1/races",
            "/v1/sagas",
            "/v1/sentient-gems",
            "/v1/stances",
            "/v1/vendors",
        ])
    );
    assert!(largest_offset >= 400, "measured at most {largest_offset} skipped rows");
    assert!(excessive_costs.is_empty(), "{}", excessive_costs.join("\n"));
}

#[tokio::test]
async fn matching_a_bonus_or_words_does_work_in_proportion_to_the_items() {
    static STEPS: Mutex<BTreeMap<String, i64>> = Mutex::new(BTreeMap::new());
    const GROWTH: i64 = 8;
    let (fixture, grown_fixture) = (ServedFixture::build(), ServedFixture::build());
    copy_every_item(&grown_fixture.db, GROWTH);
    for served in [&fixture, &grown_fixture] {
        let owners = |kind: &str| {
            served.db.query_row(&format!("SELECT COUNT(*) FROM {kind}"), [], |row| row.get::<_, i64>(0)).unwrap()
        };
        let items = owners("items");
        let choices = owners("augments") + owners("socket_options") + owners("set_bonuses");
        for typed in typed_texts() {
            let search: crate::db::SearchText = serde_json::from_value(serde_json::json!(typed)).unwrap();
            let _order = crate::db::WhereClause::default().add_item_search(&served.db, &search, false).unwrap();
            assert_eq!(search.texts_scanned(), (items, choices));
        }
    }
    let most_carried_effect: String = fixture
        .db
        .query_row(
            "SELECT effect.name FROM item_effects line JOIN effects effect ON effect.id=line.effect_id
             WHERE NOT effect.is_stat AND NOT effect.is_group
             GROUP BY effect.id ORDER BY COUNT(*) DESC,effect.name LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut paths = Vec::new();
    for bonus in [most_carried_effect.as_str(), "Healing Amplification"] {
        paths.extend(
            every_switch_combination()
                .map(|switches| item_list_path(&[&[("bonus", bonus), ("limit", "1")], &switches[..]].concat())),
        );
    }
    let mut searches = Vec::new();
    for typed in typed_texts() {
        for sort in [&[][..], &[("sort", "-minimum_level")]] {
            searches.push(item_list_path(&[&[("q", typed.as_str()), ("limit", "1")], sort].concat()));
        }
    }
    let mut disproportionate = Vec::new();
    for statistics in ["", "ANALYZE"] {
        for served in [&fixture, &grown_fixture] {
            served.db.execute_batch(statistics).unwrap();
        }
        for path in paths.iter().chain(&searches) {
            let measure = |served| {
                steps_to_serve(served, path, &STEPS, |event| {
                    if let TraceEvent::Profile(statement, _) = event {
                        let steps = i64::from(statement.get_status(StatementStatus::VmStep));
                        *STEPS.lock().unwrap().entry(statement.sql().into_owned()).or_default() += steps;
                    }
                })
            };
            let base = measure(&fixture).await;
            let grown = measure(&grown_fixture).await;
            for (served, queries) in [(&fixture, &base), (&grown_fixture, &grown)] {
                let projections = queries.keys().filter(|sql| sql.contains("search_sources")).collect::<Vec<_>>();
                let [projection] = projections.as_slice() else { panic!("{path}: {projections:?}") };
                let plan = QueryPlan::of(&served.db, projection, ["{}"]);
                assert!(
                    plan.steps.values().any(|step| step.detail.starts_with("SEARCH ")
                        && step.detail.contains("owner_kind=? AND owner_id=?")),
                    "{projection}"
                );
            }
            let mut check = |statement: &str, before: i64, after: i64| {
                if after > before * GROWTH {
                    let shown_path = path.chars().take(100).collect::<String>();
                    disproportionate
                        .push(format!("{statistics} {shown_path}: {before} steps became {after} for {statement}"));
                }
            };
            check("all statements", base.values().sum(), grown.values().sum());
            if searches.contains(path) {
                for (sql, after) in grown {
                    check(&sql, base.get(&sql).copied().unwrap_or_default(), after);
                }
            }
        }
    }
    assert!(disproportionate.is_empty(), "{}", disproportionate.join("\n"));
}
