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
            json!({"source":{"kind":"field","path":"/slot"},"text":"Ring","matching_names":[],"words":["ring"],"filters":[]})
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

#[tokio::test]
async fn reasons_name_hidden_stats_in_their_original_spelling() {
    let router = authored_router();
    for (slug, query, text, names) in [
        ("breakers-bauble", "q=attac", "Accuracy +5", json!(["Attack Bonus"])),
        ("breakers-bauble", "q=attack+bonus", "Accuracy +5", json!(["Attack Bonus"])),
        ("bittersnow", "include_set_bonuses=true&bonus=Wisdom", "set Seasons of the Feywild", json!(["Wisdom"])),
        (
            "a-garbage-can-lid",
            "include_color_augments=true&bonus=Constitution",
            "can take Globe of Imperial Blood",
            json!(["Constitution"]),
        ),
        ("epic-ring-of-baphomet", "q=ring+wis", "Curse of Foolishness", json!(["Wisdom"])),
        ("epic-ring-of-baphomet", "bonus=Wisdom", "Curse of Foolishness", json!(["Wisdom"])),
        ("epic-ring-of-baphomet", "q=wis&bonus=Wisdom", "Curse of Foolishness", json!(["Wisdom"])),
        ("epic-ring-of-baphomet", "q=foolish", "Curse of Foolishness", json!([])),
        ("bittersnow", "q=wisdom+fortification", "set Seasons of the Feywild", json!(["Wisdom"])),
        ("a-garbage-can-lid", "q=const", "can take +2 Festive Constitution", json!([])),
        (
            "a-garbage-can-lid",
            "q=wis+const+dom",
            "can take Essence of the Epic Litany of the Dead",
            json!(["Wisdom", "Constitution"]),
        ),
    ] {
        let path = format!("/v1/items?slug={slug}&{query}");
        let (status, _, page) = get_from_router(&router, &path).await;
        assert_eq!(status, StatusCode::OK, "{path} {page}");
        let reasons = &page["items"][0]["matched"]["reasons"];
        let reason = reasons
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["text"] == text)
            .unwrap_or_else(|| panic!("{path} {reasons}"));
        assert_eq!(reason["matching_names"], names, "{path} {reason}");
    }
}

#[tokio::test]
async fn potency_names_only_the_spell_powers_needed_by_the_search() {
    let router = authored_router();
    for (query, expected) in [
        ("cold+spell+power", json!(["Cold Spell Power"])),
        ("spell+power+cold", json!(["Cold Spell Power"])),
        ("acid+spell+power", json!(["Acid Spell Power"])),
        ("electric+spell+power", json!(["Electric Spell Power"])),
        ("cold+fire", json!(["Cold Spell Power", "Fire Spell Power"])),
        ("fire+cold", json!(["Fire Spell Power", "Cold Spell Power"])),
    ] {
        let path = format!("/v1/items?slug=1-starter-quarterstaff&q={query}");
        let (status, _, page) = get_from_router(&router, &path).await;
        assert_eq!(status, StatusCode::OK);
        let matched = &page["items"][0]["matched"];
        let reason = &matched["reasons"][0];
        assert_eq!(reason["text"], "Potency +20", "{path}");
        assert_eq!(reason["matching_names"], expected, "{path}");
        let row = matched["search"]["effect_names"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["kind"] == "effect" && row["position"] == reason["source"]["position"])
            .unwrap();
        assert_eq!(row["matching_names"], expected, "{path}");
    }
    let path = "/v1/items?slug=1-starter-quarterstaff&q=cold+spell+power&bonus=Fire+Spell+Power";
    let (status, _, page) = get_from_router(&router, path).await;
    assert_eq!(status, StatusCode::OK);
    let matched = &page["items"][0]["matched"];
    assert_eq!(matched["effect_names"][0]["matching_names"], json!(["Fire Spell Power"]));
    assert_eq!(matched["reasons"][0]["matching_names"], json!(["Cold Spell Power", "Fire Spell Power"]));
}

#[tokio::test]
async fn every_card_row_names_its_hidden_matches() {
    let router = authored_router();
    for (slug, query, position, name) in [
        ("absolute-judgement", "q=diplomacy&bonus=Diplomacy", 3, "Diplomacy"),
        ("absolute-judgement", "q=charisma&bonus=Charisma+Skills", 3, "Charisma Skills"),
        ("absolute-judgement", "q=command&bonus=Command", 3, ""),
        ("breakers-bauble", "q=attack+bonus&bonus=Attack+Bonus", 2, "Attack Bonus"),
    ] {
        let path = format!("/v1/items?slug={slug}&{query}");
        let (status, _, page) = get_from_router(&router, &path).await;
        assert_eq!(status, StatusCode::OK);
        let matched = &page["items"][0]["matched"];
        let expected = if name.is_empty() { json!([]) } else { json!([name]) };
        for evidence in [matched, &matched["search"]] {
            let row = evidence["effect_names"]
                .as_array()
                .unwrap_or_else(|| panic!("{path} {evidence}"))
                .iter()
                .find(|e| e["kind"] == "effect" && e["position"] == position)
                .unwrap();
            assert_eq!(row["matching_names"], expected, "{path}");
        }
    }
    let path = "/v1/items?slug=bittersnow&q=wis+dom&include_set_bonuses=true&bonus=Wisdom";
    let (status, _, page) = get_from_router(&router, path).await;
    assert_eq!(status, StatusCode::OK);
    let matched = &page["items"][0]["matched"];
    for evidence in [matched, &matched["search"]] {
        assert_eq!(
            evidence["effect_names"],
            json!([{"kind":"set_tier","set_slug":"seasons-of-the-feywild","tier":4,"position":0,"matching_names":["Wisdom"]}])
        );
    }
    for slot in matched["search"]["augment_sockets"].as_array().unwrap() {
        assert_eq!(slot["first"]["matching_names"], json!([]));
    }
    let (status, _, page) = get_from_router(&router, "/v1/items?slug=a-garbage-can-lid&q=wis+const+dom").await;
    assert_eq!(status, StatusCode::OK);
    let matched = &page["items"][0]["matched"];
    let slot = &matched["search"]["augment_sockets"][0];
    assert_eq!(slot["first"]["slug"], matched["reasons"][0]["source"]["choice"]["slug"]);
    assert_eq!(slot["first"]["matching_names"], json!(["Wisdom", "Constitution"]));
}

#[tokio::test]
async fn a_word_start_in_a_bonus_beats_an_interior_match_in_a_choice_name() {
    let router = authored_router();
    for q in ["ring+wisdom", "wisdom+ring"] {
        let (status, _, page) = get_from_router(&router, &format!("/v1/items?slug=chieftain&q={q}")).await;
        assert_eq!(status, StatusCode::OK);
        let slot = &page["items"][0]["matched"]["search"]["augment_sockets"][0];
        assert_eq!(slot["words"], json!(["wisdom"]));
        assert_eq!(slot["count"], 9);
        let (status, _, choices) = get_from_router(&router, "/v1/augments?slot=blue&q=wisdom").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(slot["count"], choices["total"]);
        assert_eq!(slot["first"]["slug"], choices["augments"][0]["slug"]);
        assert_eq!(slot["first"]["matching_names"], json!([]));
    }
}

#[tokio::test]
async fn equally_strong_words_share_the_fewest_sources_in_either_order() {
    let router = authored_router();
    let db = Connection::open(authored_db_path()).unwrap();
    let mut names = ddo_api::SearchNames::new(&db).unwrap();
    for (typed, expected_count) in [("insightful wisdom", 1), ("wisdom insightful", 1), ("wisdom", 1), ("wisdom m", 2)]
    {
        let query = serde_urlencoded::to_string([("q", typed)]).unwrap();
        let path = format!("/v1/items?view=full&slug=blood-of-blossoms&slug=circlet-of-shar&{query}");
        let (status, _, mut page) = get_from_router(&router, &path).await;
        assert_eq!(status, StatusCode::OK);
        let items = page["items"].as_array_mut().unwrap();
        assert_eq!(items.len(), 2);
        for item in items {
            let matched = item.as_object_mut().unwrap().remove("matched").unwrap();
            let (card, lines) =
                names.text_with_sources(SearchedKind::Item, item["id"].as_i64().unwrap(), item).unwrap();
            let reasons = matched["reasons"].as_array().unwrap();
            assert_eq!(reasons.len(), expected_count, "{typed} {} {reasons:?}", item["slug"]);
            let words = TypedSearch::from_text(typed).unwrap();
            assert_eq!(
                reasons
                    .iter()
                    .flat_map(|reason| reason["words"].as_array().unwrap())
                    .map(|word| word.as_str().unwrap())
                    .collect::<Vec<_>>(),
                words.distinct_words()
            );
            let section = ddo_model::search_words::Section::Gives;
            for reason in reasons {
                if reason["source"]["path"] == "/name" {
                    for word in reason["words"].as_array().unwrap() {
                        assert!(card.ranked_word(word.as_str().unwrap()).unwrap().line().is_none());
                    }
                    continue;
                }
                let position = reason["source"]["position"].as_u64().unwrap() as usize;
                assert_eq!(reason["text"], item["effects"][position]["verbose_name"]);
                let index = lines
                    .iter()
                    .filter(|line| line.section == section)
                    .position(|line| line.path == format!("/effects/{position}"))
                    .unwrap();
                let mut single = SearchableText::of_name("");
                single.add_line(section, card.lines(section).nth(index).unwrap());
                for word in reason["words"].as_array().unwrap() {
                    let word = word.as_str().unwrap();
                    let strongest = card.ranked_word(word).unwrap();
                    assert_eq!(single.ranked_word(word).unwrap().strength, strongest.strength);
                    if words.distinct_words().len() == 1 {
                        assert_eq!(strongest.line(), Some((section, index)));
                    }
                }
            }
        }
    }
    let path = "/v1/items?slug=legendary-maenyas-iron-fists&q=wrath+dexterity";
    let (status, _, page) = get_from_router(&router, path).await;
    assert_eq!(status, StatusCode::OK);
    let reasons = page["items"][0]["matched"]["reasons"].as_array().unwrap();
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0]["words"], json!(["wrath", "dexterity"]));
    assert_eq!(reasons[0]["source"]["slug"], "legendary-perfected-wrath");
}

pub(super) fn assert_names_needed<'a>(text: &str, words: impl Iterator<Item = &'a str>, names: &Value) {
    let shown = SearchableText::of_name(text);
    let missing = words.filter(|word| shown.ranked_word(word).is_none()).collect::<Vec<_>>();
    let mut counts = vec![0; missing.len()];
    let mut coverage = Vec::new();
    for name in names.as_array().unwrap() {
        let searchable = SearchableText::of_name(name.as_str().unwrap());
        let mut held = Vec::new();
        for (i, word) in missing.iter().enumerate() {
            if searchable.ranked_word(word).is_some() {
                counts[i] += 1;
                held.push(i);
            }
        }
        coverage.push(held);
    }
    assert!(!counts.contains(&0), "unanswered word on {text}: {missing:?} {names}");
    for held in &coverage {
        assert!(held.iter().any(|&i| counts[i] == 1), "redundant name on {text}: {missing:?} {names}");
    }
    assert!(
        coverage.iter().map(|held| (std::cmp::Reverse(held.len()), held[0])).is_sorted(),
        "{text}: {missing:?} {names}"
    );
}

#[tokio::test]
async fn timed_searches_explain_their_words_against_the_served_cards() {
    let router = authored_router();
    let db = Connection::open(authored_db_path()).unwrap();
    let mut names = ddo_api::SearchNames::new(&db).unwrap();
    let mut sets = BTreeMap::new();
    for typed in [
        "constitution",
        "ring wisdom",
        "fortification",
        "29",
        "e",
        "temple of elemental evil",
        "a b c d e f g h i j k l m n o p q r s t",
        "zzz",
        "wisdom fortification",
        "attack bonus",
        "end reward",
        "cold spell power",
        "acid spell power",
        "electric spell power",
        "cold fire",
    ] {
        let query = serde_urlencoded::to_string([("q", typed)]).unwrap();
        let (status, _, page) = get_from_router(&router, &format!("/v1/items?{query}&limit=200")).await;
        assert_eq!(status, StatusCode::OK, "{typed}: {page}");
        let search = TypedSearch::from_text(typed).unwrap();
        for chunk in page["items"].as_array().unwrap().chunks(50) {
            let requested =
                chunk.iter().map(|item| format!("&slug={}", item["slug"].as_str().unwrap())).collect::<String>();
            let (status, _, full) =
                get_from_router(&router, &format!("/v1/items?view=full&sort=-name&{query}{requested}")).await;
            assert_eq!(status, StatusCode::OK, "{typed}: {full}");
            let mut records = full["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| (item["id"].as_i64().unwrap(), item.clone()))
                .collect::<BTreeMap<_, _>>();
            for summary in chunk {
                let id = summary["id"].as_i64().unwrap();
                let mut item = records.remove(&id).unwrap();
                let matched = item.as_object_mut().unwrap().remove("matched").unwrap();
                assert_eq!(matched, summary["matched"], "{typed}: {}", item["slug"]);
                let (card, lines) = names.text_with_sources(SearchedKind::Item, id, &item).unwrap();
                let words = search.distinct_words();
                let evidence = &matched["search"];
                assert_eq!(evidence["words"], json!(words));
                for collection in ["augment_sockets", "crafting_slots", "random_effects"] {
                    for slot in evidence[collection].as_array().unwrap() {
                        let first = &slot["first"];
                        assert_names_needed(
                            first["name"].as_str().unwrap(),
                            slot["words"].as_array().unwrap().iter().map(|word| word.as_str().unwrap()),
                            &first["matching_names"],
                        );
                    }
                }
                let mut rows = evidence["effect_names"].as_array().unwrap().iter();
                let mut check_row = |identity: Value, line: &str, text: &str, names: &[String]| {
                    let mut row = rows.next().unwrap().clone();
                    let served = row.as_object_mut().unwrap().remove("matching_names").unwrap();
                    assert_eq!(row, identity, "{typed} {}", item["slug"]);
                    for name in served.as_array().unwrap() {
                        assert!(names.iter().any(|original| name == original), "{row} {name}");
                    }
                    assert_names_needed(
                        text,
                        words.iter().map(String::as_str).filter(|word| line.contains(word)),
                        &served,
                    );
                };
                let mut own_names = BTreeMap::new();
                let mut positions = BTreeSet::new();
                let mut fields = BTreeSet::new();
                let mut reasons = BTreeMap::new();
                let mut last = None;
                for reason in matched["reasons"].as_array().unwrap() {
                    assert_eq!(reason["filters"], json!([]));
                    assert_names_needed(
                        reason["text"].as_str().unwrap(),
                        reason["words"].as_array().unwrap().iter().map(|word| word.as_str().unwrap()),
                        &reason["matching_names"],
                    );
                    let indices = reason["words"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|word| {
                            assert!(reasons.insert(word.as_str().unwrap(), reason).is_none());
                            words.iter().position(|typed| word == typed).unwrap()
                        })
                        .collect::<Vec<_>>();
                    assert!(indices.is_sorted());
                    assert!(last.is_none_or(|prior| prior < indices[0]));
                    last = Some(indices[0]);
                }
                assert_eq!(reasons.len(), words.len());
                for word in words {
                    let reason = reasons[word.as_str()];
                    let source = &reason["source"];
                    if let Some(hit) = card.ranked_word(word) {
                        if hit.line().is_some() {
                            let path = match source["kind"].as_str().unwrap() {
                                "effect" => format!("/effects/{}", source["position"]),
                                "set" => {
                                    let index = item["sets"]
                                        .as_array()
                                        .unwrap()
                                        .iter()
                                        .position(|set| set["slug"] == source["slug"])
                                        .unwrap();
                                    format!("/sets/{index}/name")
                                }
                                _ => source["path"].as_str().unwrap().to_owned(),
                            };
                            let line = lines
                                .iter()
                                .find(|line| line.path == path)
                                .unwrap_or_else(|| panic!("{typed} {path} {source}"));
                            let section = line.section;
                            let index = lines
                                .iter()
                                .filter(|line| line.section == section)
                                .position(|line| line.path == path)
                                .unwrap();
                            let mut single = SearchableText::of_name("");
                            single.add_line(section, card.lines(section).nth(index).unwrap());
                            assert_eq!(single.ranked_word(word).unwrap().strength, hit.strength);
                            if words.len() == 1 {
                                assert_eq!(hit.line(), Some((section, index)));
                            }
                            let owner = item.pointer(&line.path);
                            if let Some(effect) = owner.filter(|field| field.get("verbose_name").is_some()) {
                                assert_eq!(reason["text"], effect["verbose_name"]);
                                assert_eq!(line.path, format!("/effects/{}", source["position"]));
                            } else if let Some(set) = line.path.strip_prefix("/sets/") {
                                let set = &item["sets"][set.split('/').next().unwrap().parse::<usize>().unwrap()];
                                assert_eq!(source["slug"], set["slug"]);
                                assert_eq!(reason["text"], format!("set {}", set["name"].as_str().unwrap()));
                            } else {
                                assert_eq!(source["path"], line.path);
                                assert_eq!(reason["text"], line.text);
                            }
                        } else {
                            fields.insert("/name".to_owned());
                            assert_eq!(source["path"], "/name");
                            assert_eq!(reason["text"], item["name"]);
                        }
                    } else {
                        assert!(matches!(source["kind"].as_str(), Some("set" | "choice")));
                        if source["kind"] == "set" {
                            let set = item["sets"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .find(|set| set["slug"] == source["slug"])
                                .unwrap();
                            assert_eq!(reason["text"], format!("set {}", set["name"].as_str().unwrap()));
                            assert!(evidence["set_tiers"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|tier| tier["set_slug"] == source["slug"]));
                        } else {
                            assert_eq!(
                                reason["text"],
                                format!("can take {}", source["choice"]["name"].as_str().unwrap())
                            );
                        }
                    }
                }
                for section in ddo_model::search_words::Section::ALL {
                    for (text, line) in card.lines(section).zip(lines.iter().filter(|line| line.section == section)) {
                        if search.word_bits(text) == 0 {
                            continue;
                        }
                        if let Some(suffix) = line.path.strip_prefix("/effects/") {
                            let position = suffix.split('/').next().unwrap().parse::<usize>().unwrap();
                            positions.insert(position);
                            let entry = own_names.entry(position).or_insert(("", "", &[][..]));
                            if !suffix.contains('/') {
                                *entry = (text, line.text.as_str(), line.names.as_slice());
                                continue;
                            }
                        }
                        if !line.path.starts_with("/sets/") {
                            fields.insert(line.path.clone());
                        }
                    }
                }
                assert_eq!(evidence["effects"], json!(positions), "{typed}: {}", item["slug"]);
                assert_eq!(
                    fields,
                    evidence["fields"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|path| path.as_str().unwrap().to_owned())
                        .collect()
                );
                for (position, (line, text, names)) in own_names {
                    check_row(json!({"kind":"effect","position":position}), line, text, names);
                }
                let mut expected_tiers = Vec::new();
                let mut members = item["sets"].as_array().unwrap().iter().collect::<Vec<_>>();
                members.sort_by_key(|set| (set["name"].as_str(), set["slug"].as_str()));
                let mut expected_sets = Vec::new();
                for member in members {
                    let id = member["id"].as_i64().unwrap();
                    if let std::collections::btree_map::Entry::Vacant(entry) = sets.entry(id) {
                        let (status, _, set) =
                            get_from_router(&router, &format!("/v1/sets/{}", member["slug"].as_str().unwrap())).await;
                        assert_eq!(status, StatusCode::OK);
                        let (text, sources) = names.text_with_sources(SearchedKind::Set, id, &set).unwrap();
                        entry.insert((set, text, sources));
                    }
                    let (set, text, sources) = &sets[&id];
                    if search.given_word_bits(&text.as_stored()) == 0 {
                        continue;
                    }
                    expected_sets.push(json!({"id":id,"name":set["name"],"slug":set["slug"]}));
                    let mut tiers = BTreeMap::<i64, Vec<usize>>::new();
                    let gives = ddo_model::search_words::Section::Gives;
                    for (line, source) in text.lines(gives).zip(sources.iter().filter(|source| source.section == gives))
                    {
                        if search.word_bits(line) == 0 {
                            continue;
                        }
                        let path = source.path.split('/').collect::<Vec<_>>();
                        let tier = &set["tiers"][path[2].parse::<usize>().unwrap()];
                        check_row(
                            json!({"kind":"set_tier","set_slug":set["slug"],"tier":tier["equipped_count"],"position":path[4].parse::<usize>().unwrap()}),
                            line,
                            &source.text,
                            &source.names,
                        );
                        tiers
                            .entry(tier["equipped_count"].as_i64().unwrap())
                            .or_default()
                            .push(path[4].parse().unwrap());
                    }
                    for (tier, effects) in tiers {
                        expected_tiers.push(json!({"set_slug":set["slug"],"tier":tier,"effects":effects}));
                    }
                }
                assert_eq!(rows.next(), None, "{typed} {}", item["slug"]);
                assert_eq!(evidence["sets"], json!(expected_sets));
                assert_eq!(evidence["set_tiers"], json!(expected_tiers), "{typed}: {}", item["slug"]);
            }
        }
    }
}
