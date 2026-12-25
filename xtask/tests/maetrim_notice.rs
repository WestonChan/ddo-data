use serde_json::{json, Value};
use xtask::maetrim_notice::{notice_action, NoticeAction, PublishedFiles, ISSUE_BODY_LIMIT};

const CAPTURED_CHANGES: &str = include_str!("fixtures/maetrim-changes-dfd96c44-61ae5900.txt");
const IMPORTED_COMMIT: &str = "dfd96c44a44167655e46c278db1b7d3ed76b281b";
const PUBLISHED_COMMIT: &str = "61ae590068a4df2a311235ca1ec811751f99b3e6";
const LATER_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const BUILD_INFO: &[u8] = b"#define BUILDINFO_COPYRIGHT \"\xa9 Maetrim\"\r\n\
    #define BUILDINFO_VERSION_MAJOR 2\r\n\
    #define BUILDINFO_VERSION_MINOR 0\r\n\
    #define BUILDINFO_VERSION_MODIF 0\r\n\
    #define BUILDINFO_VERSION_BUILD 88\r\n\
    #define BUILDINFO_VERSION BLDSTR(BUILDINFO_VERSION_MAJOR)\r\n";

fn captured_files() -> PublishedFiles<'static> {
    PublishedFiles {
        imported_commit: IMPORTED_COMMIT,
        published_commit: PUBLISHED_COMMIT,
        published_on: "2026-12-10",
        build_info: BUILD_INFO,
        changed_file_listing: CAPTURED_CHANGES,
    }
}

fn no_issues() -> Value {
    json!([[]])
}

fn issue(number: u64, state: &str, login: &str, body: &str) -> Value {
    json!({ "number": number, "state": state, "user": { "login": login }, "body": body })
}

fn title_and_body(action: NoticeAction) -> (String, String) {
    match action {
        NoticeAction::Open { title, body } | NoticeAction::Revise { title, body, .. } => (title, body),
        other => panic!("expected a notice to write, got {other:?}"),
    }
}

fn written_body(files: &PublishedFiles) -> String {
    title_and_body(notice_action(files, &no_issues()).unwrap()).1
}

#[test]
fn unchanged_data_files_produce_nothing() {
    let files = PublishedFiles { changed_file_listing: "", ..captured_files() };
    assert_eq!(notice_action(&files, &no_issues()).unwrap(), NoticeAction::NothingNew);
}

#[test]
fn changed_data_files_open_an_issue_saying_what_changed() {
    let action = notice_action(&captured_files(), &no_issues()).unwrap();
    assert!(matches!(action, NoticeAction::Open { .. }), "{action:?}");
    let (title, body) = title_and_body(action);
    assert_eq!(title, "Maetrim published new data files: build 2.0.0.88 (61ae5900)");
    for expected in [
        PUBLISHED_COMMIT,
        IMPORTED_COMMIT,
        "2026-12-10",
        "build 2.0.0.88",
        "1281 data files changed: 47 added, 146 changed, 1088 removed.",
        "\nEnhancementImages/ ",
        "\nM Feats.xml\n",
        "\nM WeaponGroupings.xml\n",
        "docs/update-from-maetrim.md",
    ] {
        assert!(body.contains(expected), "{expected:?} is missing from:\n{body}");
    }
}

#[test]
fn images_are_counted_but_not_named() {
    let files = PublishedFiles {
        changed_file_listing:
            "A\tOutput/DataFiles/ItemImages/Sword.png\nM\tOutput/DataFiles/Items/Sword of Shadow.item\n",
        ..captured_files()
    };
    let body = written_body(&files);
    assert!(body.contains("\nItemImages/ "), "{body}");
    assert!(!body.contains("Sword.png"), "{body}");
    assert!(body.contains("\nM Items/Sword of Shadow.item\n"), "{body}");
}

#[test]
fn a_list_longer_than_an_issue_holds_says_how_many_names_it_left_out() {
    let many_added_items =
        (0..20_000).map(|index| format!("A\tOutput/DataFiles/Items/Légendary Item {index}.item\n")).collect::<String>();
    let files = PublishedFiles { changed_file_listing: &many_added_items, ..captured_files() };
    let body = written_body(&files);
    assert!(body.len() <= ISSUE_BODY_LIMIT, "{} bytes", body.len());
    let named = body.lines().filter(|line| line.starts_with("A Items/")).count();
    assert!(named > 1000, "{named} names");
    assert!(body.contains(&format!("\nand {} more\n", 20_000 - named)), "{body}");
}

#[test]
fn files_without_a_build_number_are_reported_without_one() {
    let files = PublishedFiles { build_info: b"", ..captured_files() };
    let (title, body) = title_and_body(notice_action(&files, &no_issues()).unwrap());
    assert_eq!(title, "Maetrim published new data files (61ae5900)");
    assert!(!body.contains("build 2"), "{body}");
}

#[test]
fn a_reported_commit_is_not_reported_again_even_after_its_issue_was_closed() {
    let body = written_body(&captured_files());
    for state in ["open", "closed"] {
        let issues = json!([[], [issue(200, state, "github-actions[bot]", &body)]]);
        assert_eq!(
            notice_action(&captured_files(), &issues).unwrap(),
            NoticeAction::AlreadyReported { issue: 200 },
            "{state}"
        );
    }
}

#[test]
fn a_newer_commit_revises_the_open_issue() {
    let body = written_body(&captured_files());
    let issues = json!([[issue(200, "open", "github-actions[bot]", &body)]]);
    let later_files = PublishedFiles { published_commit: LATER_COMMIT, ..captured_files() };
    let action = notice_action(&later_files, &issues).unwrap();
    assert!(matches!(action, NoticeAction::Revise { issue: 200, .. }), "{action:?}");
    let (title, body) = title_and_body(action);
    assert!(title.contains("01234567"), "{title}");
    assert!(body.contains(LATER_COMMIT) && !body.contains(PUBLISHED_COMMIT), "{body}");
}

#[test]
fn a_commit_that_arrived_during_an_import_is_reported_after_its_issue_closes() {
    let body = written_body(&PublishedFiles { published_commit: LATER_COMMIT, ..captured_files() });
    let issues = json!([[issue(200, "closed", "github-actions[bot]", &body)]]);
    let left_after_import =
        PublishedFiles { imported_commit: PUBLISHED_COMMIT, published_commit: LATER_COMMIT, ..captured_files() };
    let action = notice_action(&left_after_import, &issues).unwrap();
    assert!(matches!(action, NoticeAction::Open { .. }), "{action:?}");
}

#[test]
fn only_issues_the_check_wrote_count_as_its_notices() {
    let body = written_body(&captured_files());
    let mut pull_request = issue(203, "open", "github-actions[bot]", &body);
    pull_request["pull_request"] = json!({});
    let mut empty_issue = issue(204, "open", "github-actions[bot]", "");
    empty_issue["body"] = Value::Null;
    let issues = json!([[
        issue(201, "open", "someone-else", &body),
        issue(202, "open", "github-actions[bot]", "Written by another workflow"),
        pull_request,
        empty_issue,
    ]]);
    let action = notice_action(&captured_files(), &issues).unwrap();
    assert!(matches!(action, NoticeAction::Open { .. }), "{action:?}");
}

#[test]
fn input_that_cannot_be_read_is_an_error() {
    for files in [
        PublishedFiles { imported_commit: "", ..captured_files() },
        PublishedFiles { published_commit: "main", ..captured_files() },
        PublishedFiles { changed_file_listing: "Output/DataFiles/Feats.xml\n", ..captured_files() },
        PublishedFiles { changed_file_listing: "M\tBuildInfo.h\n", ..captured_files() },
        PublishedFiles { changed_file_listing: "R100\tOutput/DataFiles/Feats.xml\n", ..captured_files() },
    ] {
        assert!(notice_action(&files, &no_issues()).is_err());
    }
    assert!(notice_action(&captured_files(), &json!({ "message": "Not Found" })).is_err());
}
