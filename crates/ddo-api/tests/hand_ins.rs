mod common;
use axum::body::Body;
use common::fixture_db_path_with_data_edits;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::Value;
use tower::ServiceExt;

async fn response(router: &axum::Router, path: &str) -> Value {
    let response = router
        .clone()
        .oneshot(axum::http::request::Builder::new().method("GET").uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(status.is_success(), "{path}: {}", String::from_utf8_lossy(&bytes));
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn vendor_places_list_both_kinds_of_loot_and_only_drops_name_chests() {
    let path = fixture_db_path_with_data_edits("hand-ins", common::add_vendor_places);
    let db = Connection::open(&path).unwrap();
    let router = app(AppState::open(&path).unwrap());
    for (table, column) in [("quests", "quest_id"), ("events", "event_id")] {
        let mut places = db.prepare(&format!("SELECT id,slug FROM {table}")).unwrap();
        let places = places
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        for (place, slug) in places {
            let detail = response(&router, &format!("/v1/{table}/{slug}")).await;
            for (list, owner) in [("items", "item_id"), ("augments", "augment_id")] {
                let mut expected=db.prepare(&format!("SELECT p.{owner},s.vendor_id FROM source_places p JOIN sources s ON s.id=p.source_id WHERE p.{column}=?1 AND p.{owner} IS NOT NULL ORDER BY 1,2")).unwrap();
                let expected = expected
                    .query_map([place], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)))
                    .unwrap()
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .unwrap();
                let mut actual = Vec::new();
                for row in detail[list].as_array().unwrap() {
                    let vendor = row["vendor"]["id"].as_i64();
                    actual.push((row["id"].as_i64().unwrap(), vendor));
                    if vendor.is_some() {
                        assert!(row["chest"].is_null() && row["loot_type"].is_null());
                        let product = response(&router, &format!("/v1/{list}/{}", row["slug"].as_str().unwrap())).await;
                        let source = product["sources"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|s| s["kind"] == "vendor" && s["id"] == row["vendor"]["id"])
                            .unwrap();
                        assert_eq!(source["price"], row["price"]);
                        assert_eq!(source[table.trim_end_matches('s')]["slug"], slug);
                        assert_eq!(source["slug"], row["vendor"]["slug"]);
                        if list == "augments" {
                            assert_eq!(source["price"][0]["quantity"], 4);
                        }
                        if table == "quests" {
                            assert_eq!(source["location"], "House Jorasco");
                            assert!(product["quests"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|q| q["slug"] == slug && q["chest"].is_null() && q["loot_type"].is_null()));
                        } else {
                            assert!(source["location"].is_null());
                        }
                    } else {
                        assert_eq!(row["vendor"], Value::Null);
                        assert_eq!(row["price"], serde_json::json!([]));
                    }
                }
                actual.sort();
                assert_eq!(actual, expected, "{slug}/{list}");
                if table == "events" {
                    assert_eq!(
                        detail[format!("{}_count", list.trim_end_matches('s'))],
                        expected.iter().map(|r| r.0).collect::<std::collections::BTreeSet<_>>().len()
                    );
                }
            }
        }
    }
    let vendor = response(&router, "/v1/vendors/morten-edgewright").await;
    assert_eq!(vendor["quest"]["slug"], "book-burning");
    assert_eq!(vendor["pack"]["slug"], "magic-of-myth-drannor");
    assert_eq!(vendor["augment_count"], 1);
    assert_eq!(vendor["augments"][0]["price"][0]["quantity"], 4);
    for direction in ["quest", "-quest"] {
        let page = response(&router, &format!("/v1/items?quest=book-burning&sort={direction}")).await;
        assert!(page["items"].as_array().unwrap().iter().any(|row| row["slug"] == "ethereal-great-crossbow"));
    }
    for (filter, found) in [
        ("quest=book-burning", true),
        ("pack=Magic%20of%20Myth%20Drannor", true),
        ("q=Book%20Burning", true),
        ("raid=true", false),
        ("rare=true", false),
    ] {
        let page = response(&router, &format!("/v1/items?{filter}&limit=100")).await;
        assert_eq!(
            page["items"].as_array().unwrap().iter().any(|item| item["slug"] == "ethereal-great-crossbow"),
            found,
            "{filter}"
        );
    }
}

#[tokio::test]
async fn product_places_are_distinct_while_each_way_of_getting_the_product_is_listed() {
    for rare in [false, true] {
        let database = fixture_db_path_with_data_edits(&format!("shared-places-{rare}"), |root| {
            common::add_vendor_places(root);
            let trader = root.join("packs/shared/vendors/book-trader");
            std::fs::create_dir_all(&trader).unwrap();
            let original = common::input_file(root, "packs/free-to-play/vendors/morten-edgewright/vendor.toml");
            std::fs::write(
                trader.join("vendor.toml"),
                std::fs::read_to_string(original).unwrap().replace("Morten Edgewright", "Book Trader"),
            )
            .unwrap();
            let rarity = if rare { "is_rare=true\n" } else { "" };
            for file in [
                "packs/free-to-play/vendors/morten-edgewright/gear/ethereal-great-crossbow.toml",
                "packs/shared/augments/named/perfect-silence.toml",
            ] {
                let path = common::input_file(root, file);
                let contents = std::fs::read_to_string(&path).unwrap().replace("is_rare=true\n", "");
                let sources = format!(
                    "{contents}\n[[source]]\nkind='quest'\nname='Book Burning'\nloot_type='chest'\nchest='end'\n\n\
                     [[source]]\nkind='vendor'\nname='Book Trader'\n{rarity}\
                     [[source.price]]\ningredient='Planar Shard'\nquantity=5\n"
                );
                std::fs::write(path, sources).unwrap();
            }
            let path = common::input_file(root, "packs/shared/events/treasure-of-crystal-cove/gear/bold-trinket.toml");
            let contents = std::fs::read_to_string(&path).unwrap().replace("is_rare=true\n", rarity);
            std::fs::write(path, contents).unwrap();
        });
        let router = app(AppState::open(&database).unwrap());
        let quest = response(&router, "/v1/quests/book-burning").await;
        for (list, slug) in [("items", "ethereal-great-crossbow"), ("augments", "perfect-silence")] {
            let product = response(&router, &format!("/v1/{list}/{slug}")).await;
            let places = product["quests"].as_array().unwrap();
            assert_eq!(places.len(), 2 + usize::from(rare), "{slug}: {places:?}");
            assert_eq!(places.iter().filter(|q| q["chest"] == "end").count(), 1);
            assert_eq!(places.iter().filter(|q| q["is_rare"] == true).count(), usize::from(rare));
            let rows = quest[list].as_array().unwrap().iter().filter(|row| row["slug"] == slug).collect::<Vec<_>>();
            assert_eq!(rows.len(), 3);
            assert_eq!(
                rows.iter()
                    .filter(|row| !row["vendor"].is_null() && !row["price"].as_array().unwrap().is_empty())
                    .count(),
                2
            );
        }
        let trinket = response(&router, "/v1/items/bold-trinket").await;
        let places = trinket["events"].as_array().unwrap();
        assert_eq!(places.len(), 1 + usize::from(rare));
        assert_eq!(places.iter().filter(|e| e["is_rare"] == true).count(), usize::from(rare));
        let event = response(&router, "/v1/events/treasure-of-crystal-cove").await;
        let items = event["items"].as_array().unwrap();
        assert_eq!(items.iter().filter(|item| item["slug"] == "bold-trinket").count(), 2);
        assert_eq!(event["item_count"], items.len() - 1);
    }
}
