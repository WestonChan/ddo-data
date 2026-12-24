use rusqlite::hooks::{AuthContext, Authorization};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Connection, Params};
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

fn reads_view(db: &Connection, sql: &str, view: &'static str) -> bool {
    let is_read = Arc::new(Mutex::new(false));
    let seen = is_read.clone();
    db.authorizer(Some(move |context: AuthContext<'_>| {
        if context.accessor == Some(view) {
            *seen.lock().unwrap() = true;
        }
        Authorization::Allow
    }))
    .unwrap();
    db.prepare(sql).unwrap();
    db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>).unwrap();
    let is_read = *is_read.lock().unwrap();
    is_read
}

pub(crate) struct ServedFixture {
    pub(crate) db: Connection,
    pub(crate) state: crate::AppState,
    _files: tempfile::TempDir,
}

impl ServedFixture {
    pub(crate) fn build() -> Self {
        let files = tempfile::tempdir().unwrap();
        let path = files.path().join("fixture.db");
        let mut db = Connection::open(&path).unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
        ddo_etl::tree::build_from_data(&fixtures, &mut db).unwrap();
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

async fn every_json_request_path(router: &axum::Router) -> Vec<String> {
    let document = crate::request_paths::json_response(router, "/v1/openapi.json").await.unwrap();
    let mut paths = Vec::new();
    for (route, operations) in document["paths"].as_object().unwrap() {
        if operations["get"]["responses"]["200"]["content"]["application/json"].is_null() {
            continue;
        }
        if let Some(collection) = crate::request_paths::NestedCollection::for_route(route).unwrap() {
            paths.extend(
                collection
                    .enumerate(|path| async move { crate::request_paths::json_response(router, &path).await })
                    .await
                    .unwrap(),
            );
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
    let readers = statements.iter().filter(|sql| reads_view(&fixture.db, sql, UPGRADE_VIEW)).collect::<Vec<_>>();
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
