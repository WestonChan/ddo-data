use axum::body::Body;
use axum::http::{request, StatusCode};
use ddo_browser::BrowserSession;
use ddo_model::SCHEMA_VERSION;
use http_body_util::BodyExt;
use rusqlite::{Connection, MAIN_DB};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::OnceLock;
use tower::ServiceExt;

const API_COMMIT: &str = "0123456789abcdef";
const BUILT_AT: &str = "2026-12-24T12:00:00Z";
const REDIRECTED_ITEM: &str = "a-former-name";

struct Answer {
    status: u64,
    location: Value,
    body: Vec<u8>,
}

fn fixture_data_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../ddo-etl/tests/fixtures/data"))
}

fn fixture_database() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(fixture_data_dir(), &mut db).unwrap();
    db.execute(
        "INSERT INTO redirects (kind, from_slug, to_slug, since) VALUES ('items', ?1, ?2, '2026-12-24')",
        [REDIRECTED_ITEM, &first_item_slug(&db)],
    )
    .unwrap();
    db
}

fn first_item_slug(db: &Connection) -> String {
    db.query_row("SELECT slug FROM items ORDER BY slug LIMIT 1", [], |row| row.get(0)).unwrap()
}

fn database_bytes() -> &'static [u8] {
    static DATABASE_BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    DATABASE_BYTES.get_or_init(|| fixture_database().serialize(MAIN_DB).unwrap().to_vec())
}

fn compressed(database: &[u8]) -> Vec<u8> {
    let settings = brotli::enc::BrotliEncoderParams { quality: 5, lgwin: 24, ..Default::default() };
    let mut compressed_database = Vec::new();
    brotli::BrotliCompress(&mut &*database, &mut compressed_database, &settings).unwrap();
    compressed_database
}

fn compressed_fixture() -> &'static [u8] {
    static COMPRESSED_FIXTURE: OnceLock<Vec<u8>> = OnceLock::new();
    COMPRESSED_FIXTURE.get_or_init(|| compressed(database_bytes()))
}

fn send(session: &mut BrowserSession, message: &[u8]) {
    session.incoming_buffer(message.len()).copy_from_slice(message);
}

fn open(compressed_database: &[u8], unpacked_byte_count: usize) -> Result<BrowserSession, String> {
    let facts = json!({ "api_commit": API_COMMIT, "built_at": BUILT_AT, "unpacked_bytes": unpacked_byte_count });
    let mut session = BrowserSession::default();
    send(&mut session, &[format!("{facts}\n").as_bytes(), compressed_database].concat());
    if session.open_database() {
        Ok(session)
    } else {
        Err(String::from_utf8(session.outgoing_bytes().to_vec()).unwrap())
    }
}

fn open_fixture() -> BrowserSession {
    open(compressed_fixture(), database_bytes().len()).unwrap()
}

fn refusal(compressed_database: &[u8], unpacked_byte_count: usize) -> String {
    open(compressed_database, unpacked_byte_count).err().expect("the database is refused")
}

fn answer(session: &mut BrowserSession, path_and_query: &str) -> Answer {
    send(session, path_and_query.as_bytes());
    assert!(session.answer_request(), "{}", String::from_utf8_lossy(session.outgoing_bytes()));
    let outgoing_bytes = session.outgoing_bytes();
    let line_end = outgoing_bytes.iter().position(|byte| *byte == b'\n').unwrap();
    let head: Value = serde_json::from_slice(&outgoing_bytes[..line_end]).unwrap();
    Answer {
        status: head["status"].as_u64().unwrap(),
        location: head["location"].clone(),
        body: outgoing_bytes[line_end + 1..].to_vec(),
    }
}

#[tokio::test]
async fn a_list_is_the_servers_answer_byte_for_byte() {
    let path = "/v1/items?limit=5&sort=-name";
    let database_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(database_file.path(), database_bytes()).unwrap();
    let server = ddo_api::app(ddo_api::AppState::open(database_file.path()).unwrap());
    let request = request::Builder::new().uri(path).body(Body::empty()).unwrap();
    let expected = server.oneshot(request).await.unwrap();
    assert_eq!(expected.status(), StatusCode::OK);
    let expected_body = expected.into_body().collect().await.unwrap().to_bytes();

    let answered = answer(&mut open_fixture(), path);
    assert_eq!((answered.status, answered.location), (200, Value::Null));
    assert!(answered.body == expected_body, "the browser and the server answer {path} differently");
}

#[test]
fn one_session_answers_many_requests_with_the_facts_it_was_opened_with() {
    let mut session = open_fixture();
    for _ in 0..2 {
        let version: Value = serde_json::from_slice(&answer(&mut session, "/v1/version").body).unwrap();
        assert_eq!(version["api_commit"], API_COMMIT);
        assert_eq!(version["dataset"]["built_at"], BUILT_AT);
        assert_eq!(version["schema_version"], SCHEMA_VERSION);
    }
}

#[test]
fn an_unknown_item_answers_404_and_a_bad_filter_400() {
    let mut session = open_fixture();
    let missing = answer(&mut session, "/v1/items/no-such-item");
    assert_eq!((missing.status, missing.body.as_slice()), (404, br#"{"error":"not found"}"#.as_slice()));
    assert_eq!(answer(&mut session, "/v1/items?slot=no-such-slot").status, 400);
}

#[test]
fn a_former_slug_answers_308_with_its_new_address() {
    let redirect = answer(&mut open_fixture(), &format!("/v1/items/{REDIRECTED_ITEM}?limit=1"));
    let current_slug = first_item_slug(&fixture_database());
    assert_eq!(redirect.status, 308);
    assert_eq!(redirect.location, format!("/v1/items/{current_slug}?limit=1"));
    assert!(redirect.body.is_empty());
}

#[test]
fn another_schema_version_is_refused() {
    let db = fixture_database();
    db.execute("UPDATE schema_version SET version = version - 1", []).unwrap();
    let older_database = db.serialize(MAIN_DB).unwrap();
    let older_version = SCHEMA_VERSION - 1;
    assert_eq!(
        refusal(&compressed(&older_database), older_database.len()),
        format!("this API reads database schema {SCHEMA_VERSION}, and this database has schema {older_version}")
    );
}

#[test]
fn a_database_that_does_not_unpack_to_its_described_size_is_refused() {
    let described_byte_count = database_bytes().len();
    let cut_off = &compressed_fixture()[..compressed_fixture().len() / 2];
    assert!(refusal(cut_off, described_byte_count).starts_with("unpacking the database"));
    assert!(refusal(b"not brotli", described_byte_count).starts_with("unpacking the database"));
    assert!(refusal(compressed_fixture(), described_byte_count + 1).starts_with("unpacking the database"));
    assert!(refusal(compressed_fixture(), described_byte_count - 1).contains("does not end after"));
}

#[test]
fn a_database_followed_by_other_bytes_is_refused() {
    let with_trailing_byte = [compressed_fixture(), b"7"].concat();
    assert!(refusal(&with_trailing_byte, database_bytes().len()).contains("does not end after"));
}

#[test]
fn a_message_without_facts_is_refused() {
    for message in [b"".as_slice(), b"no line end", b"{}\n", b"\n"] {
        let mut session = BrowserSession::default();
        send(&mut session, message);
        assert!(!session.open_database());
        assert!(String::from_utf8_lossy(session.outgoing_bytes()).contains("to open with"));
    }
}

#[test]
fn a_session_without_a_database_answers_nothing() {
    let mut never_opened = BrowserSession::default();
    let mut refused_after_opening = open_fixture();
    send(&mut refused_after_opening, b"{}\n");
    assert!(!refused_after_opening.open_database());
    for session in [&mut never_opened, &mut refused_after_opening] {
        send(session, b"/v1/version");
        assert!(!session.answer_request());
        assert_eq!(session.outgoing_bytes(), b"no database is open");
    }
}

#[test]
fn an_address_that_is_not_one_fails_without_closing_the_session() {
    let mut session = open_fixture();
    send(&mut session, b"/v1/items?q=two words");
    assert!(!session.answer_request());
    assert_eq!(answer(&mut session, "/v1/items?q=two%20words").status, 200);
}
