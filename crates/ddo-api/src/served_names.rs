#[cfg(test)]
mod declarations;

#[cfg(test)]
fn check(spec: &serde_json::Value) -> Result<(), String> {
    use declarations::{FORMATS, MATCH_KEYS, PENDING, PLAIN, TEXT_ONLY};
    use serde_json::Value;
    use std::collections::BTreeSet;

    fn collect(schema: &Value, owner: &str, schemas: &Value, fields: &mut BTreeSet<String>) {
        if let Some(properties) = schema["properties"].as_object() {
            for (field, child) in properties {
                let path = format!("{owner}.{field}");
                let identity = matches!(field.as_str(), "name" | "slug")
                    && properties.contains_key("name")
                    && properties.contains_key("slug");
                if field.ends_with("_id") || field.ends_with("_slug") || (!identity && is_text(child, schemas)) {
                    fields.insert(path.clone());
                }
                collect(child, &path, schemas, fields);
            }
        }
        if let Some(items) = schema.get("items") {
            collect(items, owner, schemas, fields);
        }
        for union in ["oneOf", "anyOf", "allOf"] {
            for part in schema[union].as_array().into_iter().flatten() {
                collect(part, owner, schemas, fields);
            }
        }
    }

    fn is_text(schema: &Value, schemas: &Value) -> bool {
        if let Some(name) = schema_name(schema) {
            return is_text(&schemas[name], schemas);
        }
        schema["type"] == "string"
            || schema["type"].as_array().is_some_and(|types| types.iter().any(|ty| ty == "string"))
            || schema.get("items").is_some_and(|items| is_text(items, schemas))
            || ["oneOf", "anyOf", "allOf"]
                .iter()
                .any(|key| schema[*key].as_array().is_some_and(|parts| parts.iter().any(|part| is_text(part, schemas))))
    }

    let schemas = &spec["components"]["schemas"];
    let mut fields = BTreeSet::new();
    for (name, schema) in schemas.as_object().unwrap() {
        collect(schema, name, schemas, &mut fields);
    }
    for (path, route) in spec["paths"].as_object().unwrap() {
        for operation in route.as_object().unwrap().values() {
            for (status, response) in operation["responses"].as_object().into_iter().flatten() {
                for body in response["content"].as_object().into_iter().flat_map(|types| types.values()) {
                    collect(&body["schema"], &format!("{path}.{status}"), schemas, &mut fields);
                }
            }
        }
    }
    let mut errors = Vec::new();
    assert_eq!(TEXT_ONLY.len(), 37);
    assert_eq!(MATCH_KEYS.len(), 4);
    for path in TEXT_ONLY.iter().chain(MATCH_KEYS).chain(PENDING) {
        if !fields.remove(*path) {
            errors.push(format!("stale declaration {path}"));
        }
    }
    for (reason, paths) in PLAIN {
        assert!(!reason.trim().is_empty());
        for path in *paths {
            assert!(!path.ends_with("_id") && !path.ends_with("_slug"));
            if !fields.remove(*path) {
                errors.push(format!("stale declaration {path}"));
            }
        }
    }
    for (reason, names) in FORMATS {
        assert!(!reason.trim().is_empty());
        for name in *names {
            assert!(!name.ends_with("_id") && !name.ends_with("_slug"));
            let count = fields.len();
            fields.retain(|path| !path.ends_with(&format!(".{name}")));
            if count == fields.len() {
                errors.push(format!("stale format {name}"));
            }
        }
    }
    errors.extend(fields.into_iter().map(|field| format!("undeclared {field}")));
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[cfg(test)]
fn schema_name(schema: &serde_json::Value) -> Option<&str> {
    schema["$ref"].as_str()?.strip_prefix("#/components/schemas/")
}

#[cfg(test)]
mod tests {
    use super::check;
    use serde_json::{json, Value};

    fn document() -> Value {
        let (_, document) = crate::documented_v1_routes().split_for_parts();
        serde_json::to_value(document).unwrap()
    }

    #[test]
    fn every_documented_response_accounts_for_its_text() {
        check(&document()).unwrap();
    }

    #[test]
    fn a_bare_pack_on_a_vendor_item_fails() {
        let mut spec = document();
        let fields = &mut spec["components"]["schemas"]["VendorsDetailResponseItemsEntry"]["properties"];
        assert!(fields.get("pack").is_none());
        fields["pack"] = json!({"type":"string"});
        let error = check(&spec).unwrap_err();
        assert!(error.contains("VendorsDetailResponseItemsEntry.pack"), "{error}");
    }

    #[test]
    fn a_new_route_checks_inline_objects_and_reference_keys() {
        let mut spec = document();
        spec["paths"]["/v1/new"] = json!({"get":{"responses":{"200":{"content":{"application/json":{
            "schema":{"$ref":"#/components/schemas/NewPage"}
        }}}}}});
        spec["components"]["schemas"]["NewPage"] = json!({"type":"object","properties":{
            "members":{"type":"array","items":{"type":"object","properties":{
                "pack":{"type":["string","null"]}, "other_id":{"type":"integer"}, "other_slug":{"type":"string"}
            }}}
        }});
        let error = check(&spec).unwrap_err();
        for key in ["pack", "other_id", "other_slug"] {
            assert!(error.contains(&format!("NewPage.members.{key}")), "{error}");
        }
    }

    #[test]
    fn a_stale_text_declaration_fails() {
        let mut spec = document();
        spec["components"]["schemas"]["CraftingStationResponse"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("place")
            .unwrap();
        let error = check(&spec).unwrap_err();
        assert!(error.contains("stale") && error.contains("CraftingStationResponse.place"), "{error}");
    }
}
