mod declarations;
pub(crate) mod sources;
mod walker;
use crate::routes::v1::{
    augments, bonuses, buffs, classes, crafting, enhancement_trees, feats, items, quest_series, quests, races, sets,
    socket_option_sets, spells, vendors_and_events,
};
use anyhow::{Context, Result};
use ddo_model::enums::SearchedKind;
use rusqlite::Connection;
pub use walker::SearchNames;

fn records_for_search(
    db: &Connection,
    kind: SearchedKind,
    ids: &[i64],
) -> Result<crate::db::Records, crate::error::ApiError> {
    match kind {
        SearchedKind::Stance => crate::db::stance_records(db),
        SearchedKind::OptionalBuff => buffs::OPTIONAL_BUFFS.records(db),
        SearchedKind::GuildBuff => buffs::GUILD_BUFFS.records(db),
        SearchedKind::SentientGem => sets::GEMS.records(db),
        SearchedKind::Filigree => sets::FILIGREES.records(db),
        SearchedKind::Clickie => spells::CLICKIES.records(db),
        SearchedKind::EnhancementTree => enhancement_trees::enhancement_tree_records(db, ids),
        SearchedKind::Class => classes::class_records(db, ids),
        SearchedKind::Race => races::race_records(db, ids),
        SearchedKind::Spell => spells::spell_records(db, ids),
        SearchedKind::Feat => feats::feat_records(db, ids),
        SearchedKind::SocketOptionSet => socket_option_sets::socket_option_set_records(db, ids, &[]),
        SearchedKind::CraftingSystem => crafting::crafting_system_records(db, ids),
        SearchedKind::Event => vendors_and_events::event_records(db, ids),
        SearchedKind::Vendor => vendors_and_events::vendor_records(db, ids),
        SearchedKind::Saga => quest_series::quest_series_records(db, ids, quest_series::QuestSeriesTable::Sagas),
        SearchedKind::QuestChain => {
            quest_series::quest_series_records(db, ids, quest_series::QuestSeriesTable::QuestChains)
        }
        SearchedKind::AdventurePack => quests::adventure_pack_records(db, ids),
        SearchedKind::Quest => quests::quest_records(db, ids),
        SearchedKind::Effect => bonuses::effect_records(db, ids),
        SearchedKind::Item => items::records::item_records(db, ids),
        SearchedKind::Set => sets::set_records(db, ids),
        SearchedKind::Augment => augments::augment_records(db, ids),
        SearchedKind::SocketOption => socket_option_sets::option_records(db, ids, &[]),
    }
}

pub(crate) fn card_names(db: &Connection, kind: SearchedKind, id: i64) -> Result<Vec<String>, crate::error::ApiError> {
    let record = records_for_search(db, kind, &[id])?.remove(&id).context("missing record for menu value")?;
    let (_, mut sources) = SearchNames::for_kind(db, kind)?.text_with_sources(kind, id, &record)?;
    sources.sort_by_key(|source| source.section as usize);
    Ok(sources.into_iter().flat_map(|source| source.names.into_iter().chain([source.text])).collect())
}

pub fn write_search_texts(db: &Connection) -> Result<()> {
    let mut names = SearchNames::new(db)?;
    let mut projection = db.prepare("INSERT INTO search_sources(owner_kind,owner_id,text) VALUES (?1,?2,?3)")?;
    let mut insert = db.prepare("INSERT INTO search_texts(owner_kind,owner_id,text) VALUES (?1,?2,?3)")?;
    for kind in SearchedKind::ALL {
        let table = kind.table_name();
        let mut owners = db.prepare(&format!("SELECT id FROM {table} ORDER BY id"))?;
        let ids = owners.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
        let mut records = records_for_search(db, kind, &ids)
            .map_err(|error| anyhow::anyhow!("reading {table} for search: {error:?}"))?;
        for id in ids {
            let record = records.remove(&id).with_context(|| format!("missing {table} record {id}"))?;
            let text = if sources::projects(kind) {
                let (text, lines) = names.text_with_sources(kind, id, &record)?;
                projection.execute((table, id, sources::encode(kind, &record, &lines)?))?;
                text
            } else {
                names.text(kind, id, &record)?
            };
            insert.execute((table, id, text.as_stored()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddo_model::enums::SearchedKind;
    use declarations::Fields;
    use serde_json::{json, Value};
    use std::collections::BTreeSet;

    #[test]
    fn card_batches_use_the_same_queries_as_one_detail() {
        use rusqlite::trace::{TraceEvent, TraceEventCodes};
        use std::sync::atomic::{AtomicUsize, Ordering};

        static QUERIES: AtomicUsize = AtomicUsize::new(0);
        type Reader = fn(&Connection, &[i64]) -> Result<crate::db::Records, crate::error::ApiError>;
        let mut db = Connection::open_in_memory().unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
        ddo_etl::tree::build_from_data(&fixtures, &mut db).unwrap();
        db.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|event| {
                if matches!(event, TraceEvent::Stmt(_, _)) {
                    QUERIES.fetch_add(1, Ordering::Relaxed);
                }
            }),
        );
        let mut counts = Vec::new();
        for (kind, read) in [
            (SearchedKind::Feat, feats::feat_records as Reader),
            (SearchedKind::Spell, spells::spell_records),
            (SearchedKind::EnhancementTree, enhancement_trees::enhancement_tree_records),
            (SearchedKind::SocketOptionSet, |db, ids| socket_option_sets::socket_option_set_records(db, ids, &[])),
        ] {
            let ids = db
                .prepare(&format!("SELECT id FROM {}", kind.table_name()))
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<i64>>>()
                .unwrap();
            assert!(ids.len() > 1, "{kind:?}");
            let load = |ids: &[i64]| {
                QUERIES.store(0, Ordering::Relaxed);
                let records = read(&db, ids).unwrap();
                assert_eq!(records.len(), ids.len());
                (records, QUERIES.load(Ordering::Relaxed))
            };
            let (all, count) = load(&ids);
            let mut most = 0;
            for id in ids {
                let (one, queries) = load(&[id]);
                assert_eq!(all[&id], one[&id], "{kind:?} {id}");
                most = most.max(queries);
            }
            if count != most {
                counts.push((kind, count, most));
            }
            assert!(load(&[]).0.is_empty());
        }
        assert!(counts.is_empty(), "kind, batch and largest single detail: {counts:?}");
    }

    fn schema_paths(document: &Value, schema: &Value, path: &str, paths: &mut BTreeSet<String>) {
        if let Some(reference) = schema["$ref"].as_str() {
            schema_paths(document, document.pointer(reference.strip_prefix('#').unwrap()).unwrap(), path, paths);
        }
        if let Some(items) = schema.get("items") {
            schema_paths(document, items, path, paths);
        }
        for composition in ["allOf", "oneOf", "anyOf"] {
            for part in schema[composition].as_array().into_iter().flatten() {
                schema_paths(document, part, path, paths);
            }
        }
        for (name, child) in schema["properties"].as_object().into_iter().flatten() {
            let child_path = format!("{path}.{name}");
            paths.insert(child_path.clone());
            schema_paths(document, child, &child_path, paths);
        }
    }

    fn declared_paths(fields: Fields, path: &str, paths: &mut BTreeSet<String>) {
        for &(names, rule) in fields {
            for name in names {
                let child_path = format!("{path}.{name}");
                assert!(paths.insert(child_path.clone()), "duplicate declaration for {child_path}");
                if let Some(children) = rule.children() {
                    declared_paths(children, &child_path, paths);
                }
            }
        }
    }

    #[test]
    fn every_card_property_has_exactly_one_declaration() {
        let (_, api) = crate::documented_v1_routes().split_for_parts();
        let document = serde_json::to_value(api).unwrap();
        let mut served = BTreeSet::new();
        let mut declared = BTreeSet::new();
        for kind in SearchedKind::ALL {
            let name = match kind {
                SearchedKind::Stance => "StancesPageResponseStancesEntry",
                SearchedKind::OptionalBuff => "OptionalBuffsPageResponseOptionalBuffsEntry",
                SearchedKind::GuildBuff => "GuildBuffsPageResponseGuildBuffsEntry",
                SearchedKind::SentientGem => "SentientGemsPageResponseSentientGemsEntry",
                SearchedKind::Filigree => "FiligreesPageResponseFiligreesEntry",
                SearchedKind::Clickie => "ClickiesPageResponseClickiesEntry",
                SearchedKind::EnhancementTree => "EnhancementTreesDetailResponse",
                SearchedKind::Class => "ClassesDetailResponse",
                SearchedKind::Race => "RacesDetailResponse",
                SearchedKind::Spell => "SpellsDetailResponse",
                SearchedKind::Feat => "FeatsDetailResponse",
                SearchedKind::SocketOptionSet => "SocketOptionSetResponse",
                SearchedKind::CraftingSystem => "CraftingSystemsDetailResponse",
                SearchedKind::Event => "EventsDetailResponse",
                SearchedKind::Vendor => "VendorsDetailResponse",
                SearchedKind::Saga => "SagasDetailResponse",
                SearchedKind::QuestChain => "QuestChainsDetailResponse",
                SearchedKind::AdventurePack => "AdventurePacksDetailResponse",
                SearchedKind::Quest => "QuestsDetailResponse",
                SearchedKind::Effect => "EffectsDetailResponse",
                SearchedKind::Item => "ItemsDetailResponse",
                SearchedKind::Augment => "AugmentsDetailResponse",
                SearchedKind::Set => "SetsDetailResponse",
                SearchedKind::SocketOption => "MatchedOption",
            };
            let schema = &document["components"]["schemas"][name];
            assert!(schema.is_object(), "{name}");
            schema_paths(&document, schema, kind.table_name(), &mut served);
            declared_paths(declarations::fields(kind), kind.table_name(), &mut declared);
        }
        let differences = served.symmetric_difference(&declared).collect::<Vec<_>>();
        assert!(differences.is_empty(), "{differences:#?}");
    }

    #[test]
    fn unreadable_search_values_name_their_kind_and_path() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(ddo_model::ddl()).unwrap();
        let mut names = SearchNames::new(&db).unwrap();
        for (record, path) in [
            (json!({"name": 5}), "items.name"),
            (json!({"name": ["ring"]}), "items.name"),
            (json!({"weapon": {"handedness": 3}}), "items.weapon.handedness"),
            (json!({"is_legacy": "no"}), "items.is_legacy"),
            (json!({"minimum_level": true}), "items.minimum_level"),
            (json!({"drop_location": false}), "items.drop_location"),
            (json!({"effects":[{"bonus_type": 4}]}), "items.effects.bonus_type"),
        ] {
            let error = names.text(SearchedKind::Item, 1, &record).unwrap_err();
            assert!(error.to_string().contains(path), "{error}");
        }
        names.text(SearchedKind::Item, 1, &json!({"is_legacy":null,"weapon":{"handedness":null}})).unwrap();
    }

    #[test]
    fn an_undeclared_nested_field_names_its_kind_and_path() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(ddo_model::ddl()).unwrap();
        let mut names = SearchNames::new(&db).unwrap();
        let item = json!({"name":"Ring","crafting_slots":[{"options":[{"new_field":null}]}]});
        let error = names.text(SearchedKind::Item, 1, &item).unwrap_err();
        assert!(error.to_string().contains("items.crafting_slots.options.new_field"), "{error}");
    }
}
