use super::*;
use serde_json::json;

#[tokio::test]
async fn item_reasons_keep_word_order_and_merge_filter_contributors() {
    let router = app(ranked_items_state("ordered-reasons"));
    for view in ["summary", "full"] {
        let path =
            format!("/v1/items?slug=istria-loop&q=ring+cold+spell+cold&bonus=Cold+Spell+Power&view={view}&sort=-name");
        let (status, _, page) = get_from_router(&router, &path).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let matched = &page["items"][0]["matched"];
        assert_eq!(matched["search"]["words"], json!(["ring", "cold", "spell"]), "{matched}");
        assert_eq!(matched["search"]["effects"], json!([0]));
        assert_eq!(matched["effects"], json!([0]));
        assert_eq!(
            matched["reasons"][0],
            json!({"source":{"kind":"field","path":"/slot"},"text":"Ring","words":["ring"],"filters":[]})
        );
        let effect = &matched["reasons"][1];
        assert_eq!(effect["source"], json!({"kind":"effect","position":0}));
        assert_eq!(effect["words"], json!(["cold", "spell"]));
        assert_eq!(effect["filters"], json!([{"filter":"bonus","value":"Cold Spell Power"}]));
        assert_eq!(matched["reasons"].as_array().unwrap().len(), 2);
        if view == "full" {
            assert_eq!(effect["text"], page["items"][0]["effects"][0]["verbose_name"]);
        }
    }
}

#[tokio::test]
async fn search_and_filter_evidence_have_independent_presence() {
    let router = app(ranked_items_state("independent-reasons"));
    for (query, search, bonus) in [
        ("q=...", false, false),
        ("q=cold", true, false),
        ("bonus=Cold+Spell+Power", false, true),
        ("q=...&bonus=Cold+Spell+Power", false, true),
    ] {
        let (_, _, page) = get_from_router(&router, &format!("/v1/items?slug=istria-loop&{query}")).await;
        assert_eq!(page["total"], 1, "{page}");
        let matched = &page["items"][0]["matched"];
        assert_eq!(matched.is_object(), search || bonus, "{query}");
        if search || bonus {
            assert_eq!(matched["search"].is_object(), search);
            assert_eq!(matched["effects"], if bonus { json!([0]) } else { json!([]) });
            assert_eq!(matched["reasons"][0]["filters"].as_array().unwrap().len(), usize::from(bonus));
        }
    }
}

#[tokio::test]
async fn openapi_carries_word_cases_and_utf16_marks() {
    let (_, _, document) = get_from_router(&app(fixture_state()), "/v1/openapi.json").await;
    let cases = document["x-search-word-cases"].as_array().expect("word cases");
    assert!(!cases.is_empty());
    for case in cases {
        let text = case["text"].as_str().unwrap();
        let typed = TypedSearch::from_text(text);
        assert_eq!(case["words"], json!(typed.as_ref().map_or(&[][..], TypedSearch::distinct_words)));
        let units = text.encode_utf16().collect::<Vec<_>>();
        let mut end = 0;
        for range in case["ranges"].as_array().unwrap() {
            let start = range[0].as_u64().unwrap() as usize;
            assert!(start >= end);
            end = range[1].as_u64().unwrap() as usize;
            let marked = String::from_utf16(&units[start..end]).unwrap();
            assert_eq!(marked, marked.trim());
            let query = TypedSearch::from_text(case["query"].as_str().unwrap()).unwrap();
            assert!(
                query.distinct_words().iter().any(|word| SearchableText::of_name(&marked).ranked_word(word).is_some()),
                "{case}"
            );
        }
    }
}
