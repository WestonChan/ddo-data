mod declarations;
mod walker;
pub use walker::SearchNames;
#[cfg(test)]
mod tests {
    use super::*;
    use ddo_model::enums::SearchedKind;
    use declarations::Fields;
    use serde_json::{json, Value};
    use std::collections::BTreeSet;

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
    fn an_undeclared_nested_field_names_its_kind_and_path() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(ddo_model::ddl()).unwrap();
        let names = SearchNames::new(&db).unwrap();
        let item = json!({"name":"Ring","crafting_slots":[{"options":[{"new_field":null}]}]});
        let error = names.text(SearchedKind::Item, 1, &item).unwrap_err();
        assert!(error.to_string().contains("items.crafting_slots.options.new_field"), "{error}");
    }
}
