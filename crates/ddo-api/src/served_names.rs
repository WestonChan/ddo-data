use crate::routes::v1::response_schemas::kinds::{KindRule, Target, KIND_RULES};
use ddo_model::enums::EntityKind;
use serde_json::{Map, Value};
use std::collections::HashMap;

struct Identity {
    kind: EntityKind,
    id: i64,
    name: String,
}

pub struct EntityIdentities {
    by_slug: HashMap<String, Vec<Identity>>,
    classifications: HashMap<(EntityKind, i64), String>,
}

fn is_reference(schema: &Value) -> bool {
    matches!(schema["allOf"].as_array().map(Vec::as_slice), Some([part]) if schema_name(part) == Some("EntityReference"))
}

fn allows_null(schema: &Value) -> bool {
    schema["type"].as_array().is_some_and(|types| types.iter().any(|ty| ty == "null"))
}

fn declared_kinds(schema: &Value, path: &str) -> Result<Vec<EntityKind>, String> {
    let kinds = serde_json::from_value::<Vec<EntityKind>>(schema["x-entity-kinds"].clone())
        .map_err(|error| format!("{path}: missing or invalid x-entity-kinds: {error}"))?;
    if kinds.is_empty() {
        return Err(format!("{path}: empty x-entity-kinds"));
    }
    Ok(kinds)
}

impl EntityIdentities {
    pub fn from_db(db: &rusqlite::Connection) -> anyhow::Result<Self> {
        let mut by_slug = HashMap::<String, Vec<Identity>>::new();
        let mut statement = db.prepare("SELECT kind, entity_id, slug, name FROM entity_identity")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let table: String = row.get(0)?;
            let kind =
                EntityKind::from_table_name(&table).ok_or_else(|| anyhow::anyhow!("unknown identity table {table}"))?;
            by_slug.entry(row.get(2)?).or_default().push(Identity { kind, id: row.get(1)?, name: row.get(3)? });
        }
        let mut classifications = HashMap::new();
        for (kind, sql) in [
            (
                EntityKind::Effect,
                "SELECT id, CASE WHEN is_stat THEN 'stat' WHEN is_group THEN 'group' ELSE 'effect' END FROM effects",
            ),
            (EntityKind::AugmentSlotType, "SELECT slot_id, kind FROM slot_type_kinds"),
            (EntityKind::CraftingStation, "SELECT id, kind FROM crafting_stations"),
            (EntityKind::EnhancementTree, "SELECT id, kind FROM enhancement_trees"),
        ] {
            let mut query = db.prepare(sql)?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                classifications.insert((kind, row.get(0)?), row.get(1)?);
            }
        }
        Ok(Self { by_slug, classifications })
    }

    pub fn check_response(
        &self,
        response: &Value,
        schema: &Value,
        schemas: &Map<String, Value>,
        path: &str,
    ) -> Result<(), String> {
        let owner = if schema_name(schema).is_none() {
            KIND_RULES.keys().find(|name| schemas.get(**name) == Some(schema)).copied()
        } else {
            None
        };
        self.visit(response, schema, schemas, owner.unwrap_or(path), &mut |_, _, _| {})
            .map_err(|e| format!("{path}: {e}"))
    }

    fn visit(
        &self,
        row: &Value,
        schema: &Value,
        schemas: &Map<String, Value>,
        path: &str,
        linked: &mut impl FnMut(&str, EntityKind, &Value),
    ) -> Result<(), String> {
        if !row.is_object() && !row.is_array() {
            return Ok(());
        }
        if let Some(name) = schema_name(schema) {
            if name == "EffectAlias" {
                return Ok(());
            }
            return self.visit(row, &schemas[name], schemas, name, linked).map_err(|error| format!("{path}: {error}"));
        }
        if let Some(variants) = schema["anyOf"].as_array().or_else(|| schema["oneOf"].as_array()) {
            let mut choices = variants.iter().filter(|choice| choice["type"] != "null");
            let first = choices.next().ok_or_else(|| format!("{path}: missing non-null schema"))?;
            let selected = if choices.next().is_none() {
                first
            } else {
                variants
                    .iter()
                    .find(|part| crate::schema_validation::response_matches_schema(row, part, schemas, path).is_ok())
                    .ok_or_else(|| format!("{path}: no matching schema"))?
            };
            return self.visit(row, selected, schemas, path, linked);
        }
        if let Some(rows) = row.as_array() {
            for (index, entry) in rows.iter().enumerate() {
                self.visit(entry, &schema["items"], schemas, path, linked)
                    .map_err(|error| format!("[{index}] {error}"))?;
            }
            return Ok(());
        }
        if is_reference(schema) {
            if row.get("name").is_none() {
                return Err(format!("{path}: missing name"));
            }
            let identity = self.identity(row, path, &declared_kinds(schema, path)?)?;
            linked(path, identity.kind, row);
            return Ok(());
        }
        for part in schema["allOf"].as_array().into_iter().flatten() {
            self.visit(row, part, schemas, path, linked)?;
        }
        if let Some(additional) = schema.get("additionalProperties").filter(|child| child.is_object()) {
            for (key, child) in row.as_object().into_iter().flatten() {
                if schema["properties"].get(key).is_none() {
                    self.visit(child, additional, schemas, path, linked).map_err(|error| format!("{key}: {error}"))?;
                }
            }
        }
        if let Some(properties) = schema["properties"].as_object() {
            for (key, field) in properties {
                let child = &row[key];
                if key == "id" || key.ends_with("_id") {
                    let partner = key.strip_suffix("id").unwrap().to_owned() + "slug";
                    let slug = row.get(&partner).ok_or_else(|| format!("{path}.{key}: missing {partner}"))?;
                    if !row.as_object().unwrap().contains_key(key)
                        || child.is_null() != slug.is_null()
                        || (!slug.is_null() && slug.as_str().is_none_or(str::is_empty))
                    {
                        return Err(format!("{path}.{key}: invalid {partner}"));
                    }
                }
                if child.is_object() || child.is_array() {
                    self.visit(child, field, schemas, &format!("{path}.{key}"), linked)?;
                }
            }
            let identity = self.row_identity(row, properties, path)?;
            if let Some(rule) = KIND_RULES.get(path) {
                if !schema["properties"][rule.tag]["enum"]
                    .as_array()
                    .is_some_and(|values| values.contains(&row[rule.tag]))
                {
                    return Err(format!("{path}.{}: undocumented kind {}", rule.tag, row[rule.tag]));
                }
                self.check_kind(row, path, rule, identity)?;
                if let (Target::Row(_), Some(entity)) = (&rule.target, identity) {
                    linked(path, entity.kind, row);
                }
            }
        }
        Ok(())
    }

    fn row_identity(&self, row: &Value, fields: &Map<String, Value>, path: &str) -> Result<Option<&Identity>, String> {
        let Some(slug) = fields.get("slug") else { return Ok(None) };
        let kinds = declared_kinds(slug, &format!("{path}.slug"))?;
        let value = row.get("slug").ok_or_else(|| format!("{path}: missing slug"))?;
        if value.is_null() {
            if !allows_null(slug) {
                return Err(format!("{path}: unexpected null slug"));
            }
            return Ok(None);
        }
        if fields.contains_key("name") && row.get("name").is_none() {
            return Err(format!("{path}: missing name"));
        }
        self.identity(row, path, &kinds).map(Some)
    }

    fn check_kind(&self, row: &Value, path: &str, rule: &KindRule, identity: Option<&Identity>) -> Result<(), String> {
        let mismatch = || format!("{path}.{}: {} disagrees with its link", rule.tag, row[rule.tag]);
        let tag = row.get(rule.tag).ok_or_else(mismatch)?;
        let classification =
            |entity: &Identity| self.classifications.get(&(entity.kind, entity.id)).is_some_and(|value| tag == value);
        let valid = match &rule.target {
            Target::Row(cases) => {
                let (_, kind) = cases
                    .iter()
                    .find(|(key, _)| match key {
                        Some(text) => tag == text.as_str(),
                        None => tag.is_null(),
                    })
                    .ok_or_else(mismatch)?;
                identity.map(|entity| entity.kind) == *kind
                    && (kind.is_some() || (row["slug"].is_null() && row["id"].is_null()))
            }
            Target::Fields(fields, cases) => {
                let mut present = fields.iter().filter_map(|key| row.get(*key).filter(|link| !link.is_null()));
                let reference = present.next();
                present.next().is_none()
                    && cases.iter().any(|(key, kind)| {
                        tag == *key
                            && match (kind, reference) {
                                (Some(kind), Some(link)) => self.identity(link, path, &[*kind]).is_ok(),
                                (None, None) => true,
                                _ => false,
                            }
                    })
            }
            Target::Classified(field, kind, values) => {
                values.iter().any(|value| tag == *value)
                    && match field {
                        Some(key) => classification(self.identity(&row[key], path, &[*kind])?),
                        None => identity.is_some_and(|entity| entity.kind == *kind && classification(entity)),
                    }
            }
        };
        if valid {
            Ok(())
        } else {
            Err(mismatch())
        }
    }

    fn identity(&self, row: &Value, path: &str, kinds: &[EntityKind]) -> Result<&Identity, String> {
        let slug = row["slug"].as_str().ok_or_else(|| format!("{path}: missing slug"))?;
        self.by_slug
            .get(slug)
            .into_iter()
            .flatten()
            .find(|entity| {
                row.get("id").is_none_or(|id| id == entity.id)
                    && kinds.contains(&entity.kind)
                    && row.get("name").is_none_or(|name| name == entity.name.as_str())
            })
            .ok_or_else(|| format!("{path}: unknown {kinds:?} identity ({}, {slug}, {})", row["id"], row["name"]))
    }
}

#[cfg(test)]
mod declarations;

#[cfg(test)]
fn walk_document(spec: &Value, mut visit: impl FnMut(&Value, &str, bool)) {
    fn walk(schema: &Value, path: &str, root: bool, visit: &mut impl FnMut(&Value, &str, bool)) {
        visit(schema, path, root);
        for (key, field) in schema["properties"].as_object().into_iter().flatten() {
            walk(field, &format!("{path}.{key}"), false, visit);
        }
        for key in ["items", "additionalProperties"] {
            if let Some(child) = schema.get(key) {
                walk(child, path, false, visit);
            }
        }
        for union in ["oneOf", "anyOf", "allOf"] {
            for part in schema[union].as_array().into_iter().flatten() {
                if union == "allOf" && is_reference(schema) {
                    continue;
                }
                walk(part, path, false, visit);
            }
        }
    }
    for (name, schema) in spec["components"]["schemas"].as_object().unwrap() {
        walk(schema, name, false, &mut visit);
    }
    for (path, route) in spec["paths"].as_object().unwrap() {
        for operation in route.as_object().unwrap().values() {
            for (status, response) in operation["responses"].as_object().into_iter().flatten() {
                for (media, body) in response["content"].as_object().into_iter().flatten() {
                    if media == "application/json" || body.get("schema").is_some() {
                        walk(&body["schema"], &format!("{path}.{status}"), true, &mut visit);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
fn declares_rule_values(schema: &Value, rule: &KindRule) -> bool {
    let rows = schema["oneOf"].as_array().map_or(std::slice::from_ref(schema), Vec::as_slice);
    let mut values = Vec::new();
    for row in rows {
        let field = &row["properties"][rule.tag];
        let Some(cases) = field["enum"].as_array() else { return false };
        if cases.is_empty() || cases.contains(&Value::Null) != allows_null(field) {
            return false;
        }
        values.extend_from_slice(cases);
    }
    let expected = rule.values();
    values.len() == expected.len() && expected.iter().all(|value| values.contains(&serde_json::json!(value)))
}

#[cfg(test)]
fn check(spec: &serde_json::Value) -> Result<(), String> {
    use declarations::{FORMATS, MATCH_KEYS, PLAIN, TEXT_ONLY};
    use serde_json::Value;
    use std::collections::BTreeSet;

    fn contains(schema: &Value, schemas: &Value, matches: fn(&Value) -> bool) -> bool {
        if matches(schema) {
            return true;
        }
        if let Some(name) = schema_name(schema) {
            return contains(&schemas[name], schemas, matches);
        }
        ["items", "additionalProperties"]
            .iter()
            .any(|key| schema.get(key).is_some_and(|child| contains(child, schemas, matches)))
            || ["oneOf", "anyOf", "allOf"].iter().any(|key| {
                schema[*key].as_array().is_some_and(|parts| parts.iter().any(|part| contains(part, schemas, matches)))
            })
    }

    fn is_text(schema: &Value) -> bool {
        let can_hold_text = |kind: &Value| {
            kind == "string"
                || (kind == "array" && schema.get("items").is_none())
                || (kind == "object"
                    && schema.get("properties").is_none()
                    && schema.get("additionalProperties").is_none())
        };
        match &schema["type"] {
            Value::Array(types) => types.is_empty() || types.iter().any(can_hold_text),
            kind @ Value::String(_) => can_hold_text(kind),
            _ => {
                schema != false
                    && schema_name(schema).is_none()
                    && !["oneOf", "anyOf", "allOf"]
                        .iter()
                        .any(|key| schema[key].as_array().is_some_and(|parts| !parts.is_empty()))
            }
        }
    }

    let schemas = &spec["components"]["schemas"];
    let mut fields = BTreeSet::new();
    walk_document(spec, |schema, owner, root| {
        let rule = KIND_RULES.get(owner);
        if let Some(rule) = rule {
            let definition = if schemas[owner].get("oneOf").is_some() { &schemas[owner] } else { schema };
            if (definition.get("properties").is_some() || definition.get("oneOf").is_some())
                && !declares_rule_values(definition, rule)
            {
                fields.insert(format!("{owner}.{} differs from kind rule", rule.tag));
            }
        }
        if schema_name(schema) == Some("EntityReference") {
            fields.insert(format!("{owner} missing reference kind"));
        }
        let address = if is_reference(schema) {
            let discriminated = owner.rsplit_once('.').is_some_and(|(name, key)| {
                matches!(KIND_RULES.get(name).map(|rule| &rule.target), Some(Target::Fields(fields, _)) if fields.contains(&key))
            });
            Some((schema, owner.to_owned(), discriminated))
        } else {
            schema["properties"]
                .get("slug")
                .filter(|_| !matches!(owner, "EntityReference" | "EffectAlias"))
                .map(|slug| (slug, format!("{owner}.slug"), matches!(rule.map(|r| &r.target), Some(Target::Row(_)))))
        };
        if let Some((field, path, discriminated)) = address {
            match declared_kinds(field, &path) {
                Err(error) => {
                    fields.insert(error);
                }
                Ok(kinds) if kinds.len() > 1 && !discriminated => {
                    fields.insert(format!("{path} missing discriminator"));
                }
                _ => {}
            }
        }
        if schema["properties"].get("slug").is_some() && schema["properties"].get("kind").is_some() && rule.is_none() {
            fields.insert(format!("{owner} missing kind rule"));
        }
        if root && contains(schema, schemas, is_text) {
            fields.insert(owner.to_owned());
        }
        if let Some(properties) = schema["properties"].as_object() {
            for (field, child) in properties {
                let path = format!("{owner}.{field}");
                if FORMATS.iter().any(|(_, names)| names.contains(&field.as_str()))
                    && contains(child, schemas, |value| value.get("x-entity-kinds").is_some())
                {
                    fields.insert(format!("{path} is also a reference"));
                }
                let identity = matches!(field.as_str(), "name" | "slug")
                    && properties.contains_key("name")
                    && properties.contains_key("slug");
                if field.ends_with("_id")
                    || field.ends_with("_slug")
                    || (!identity && contains(child, schemas, is_text))
                {
                    fields.insert(path.clone());
                }
            }
        }
    });
    let mut errors = Vec::new();
    assert_eq!(TEXT_ONLY.len(), 37);
    assert_eq!(MATCH_KEYS.len(), 4);
    for path in TEXT_ONLY.iter().chain(MATCH_KEYS) {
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
    fn inline_and_named_pack_rows_need_an_identity_kind() {
        let mut accepted = Vec::new();
        for named in [false, true] {
            for nullable in [false, true] {
                let mut spec = document();
                let schemas = &mut spec["components"]["schemas"];
                let mut pack = schemas["EntityReference"].clone();
                if nullable {
                    for key in ["id", "slug"] {
                        let field = &mut pack["properties"][key];
                        field["type"] = json!([field["type"], "null"]);
                    }
                }
                let field = if named {
                    schemas["PackRow"] = pack;
                    json!({"$ref":"#/components/schemas/PackRow"})
                } else {
                    pack
                };
                schemas["VendorsDetailResponse"]["properties"]["pack"] = field;
                let path = if named { "PackRow.slug" } else { "VendorsDetailResponse.pack.slug" };
                if !check(&spec).is_err_and(|error| error.contains(path)) {
                    accepted.push((path, nullable));
                }
            }
        }
        assert!(accepted.is_empty(), "accepted (slug, nullable): {accepted:?}");
    }

    #[tokio::test]
    async fn entity_rows_require_the_declared_kind_and_nullability() {
        let fixture = crate::query_plans::ServedFixture::build();
        let identities = super::EntityIdentities::from_db(&fixture.db).unwrap();
        let page = crate::request_paths::json_response(&fixture.router(), "/v1/classes?limit=1").await.unwrap();
        let class = &page["classes"][0];
        let spec = document();
        let schemas = spec["components"]["schemas"].as_object().unwrap();
        let name = "ClassesPageResponseClassesEntry";
        let schema = &schemas[name];
        let validate = |row, schema| identities.check_response(row, schema, schemas, name);
        validate(class, schema).unwrap();
        let mut wrong = schema.clone();
        wrong["properties"]["slug"]["x-entity-kinds"] = json!(["adventure-packs"]);
        let mut unlinked = class.clone();
        unlinked["id"] = Value::Null;
        unlinked["slug"] = Value::Null;
        let mut accepted = Vec::new();
        for (case, row, shape) in [("wrong row kind", class, &wrong), ("null link", &unlinked, schema)] {
            if validate(row, shape).is_ok() {
                accepted.push(case);
            }
        }
        assert!(accepted.is_empty(), "accepted {accepted:?}");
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
    fn inline_response_maps_and_reference_names_cannot_bypass_the_check() {
        let mut spec = document();
        let reference = spec["components"]["schemas"]["AugmentFields"]["properties"]["sets"]["items"].clone();
        spec["paths"]["/v1/new"] = json!({"get":{"responses":{"200":{"content":{"application/json":{
            "schema":{"type":"object","properties":{
                "bag":{"type":"object","additionalProperties":{"type":"object","properties":{"pack":{"type":"string"}}}},
                "labels":{"type":"object","additionalProperties":{"type":"string"}},
                "slot":{"type":"string"},
                "names":{"type":"array","items":{"type":"string"}},
                "description":reference
            }}
        }}}}}});
        let error = check(&spec).unwrap_err();
        for field in
            ["/v1/new.200.bag.pack", "/v1/new.200.labels", "/v1/new.200.slot", "/v1/new.200.names", "description"]
        {
            assert!(error.contains(field), "{error}");
        }
    }

    fn rejects_text_body(schema: Value, value: Value, field: &str) {
        let mut spec = document();
        let schemas = spec["components"]["schemas"].as_object().unwrap();
        crate::schema_validation::response_matches_schema(&value, &schema, schemas, "/v1/new").unwrap();
        spec["paths"]["/v1/new"] =
            json!({"get":{"responses":{"200":{"content":{"application/json":{"schema":schema}}}}}});
        let error = check(&spec).unwrap_err();
        assert!(error.contains(&format!("undeclared /v1/new.200{field}")), "{error}");
    }

    #[test]
    fn untyped_property_needs_a_declaration() {
        rejects_text_body(json!({"type":"object","properties":{"pack":{}}}), json!({"pack":"Free to Play"}), ".pack");
    }

    #[test]
    fn untyped_body_needs_a_declaration() {
        rejects_text_body(json!({}), json!("Free to Play"), "");
    }

    #[test]
    fn text_array_body_needs_a_declaration() {
        rejects_text_body(json!({"type":"array","items":{"type":"string"}}), json!(["Free to Play"]), "");
    }

    #[test]
    fn text_map_body_needs_a_declaration() {
        rejects_text_body(
            json!({"type":"object","additionalProperties":{"type":"string"}}),
            json!({"pack":"Free to Play"}),
            "",
        );
    }

    #[test]
    fn open_object_needs_a_declaration() {
        rejects_text_body(json!({"type":"object","additionalProperties":true}), json!({"pack":"Free to Play"}), "");
    }

    #[test]
    fn kind_declarations_cannot_drop_or_add_a_case() {
        let mut accepted = Vec::new();
        for values in [json!(["clickie", null]), json!(["clickie", "spell"]), json!(["clickie", "spell", "item", null])]
        {
            let mut spec = document();
            let name = "ItemsDetailResponseClickiesEntry";
            spec["components"]["schemas"][name]["properties"]["kind"]["enum"] = values.clone();
            if !check(&spec).is_err_and(|error| error.contains("ItemsDetailResponseClickiesEntry.kind")) {
                accepted.push(values);
            }
        }
        assert!(accepted.is_empty(), "accepted clicky kinds {accepted:?}");
    }

    #[test]
    fn kind_declarations_cover_every_tagged_variant() {
        let mut spec = document();
        let schema = &mut spec["components"]["schemas"]["MatchedSlotChoice"];
        schema["oneOf"].as_array_mut().unwrap().pop().unwrap();
        assert!(check(&spec).unwrap_err().contains("MatchedSlotChoice.kind"));
    }

    #[test]
    fn a_new_polymorphic_reference_needs_a_discriminator() {
        let mut spec = document();
        let schemas = &mut spec["components"]["schemas"];
        schemas["QuestsDetailResponse"]["properties"]["pack"] =
            schemas["FeatsDetailResponse"]["properties"]["source"].clone();
        assert!(check(&spec).unwrap_err().contains("QuestsDetailResponse.pack"));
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

    #[tokio::test]
    async fn every_served_reference_opens_its_entity() {
        use crate::request_paths::json_response;
        use ddo_model::enums::EntityKind;
        let path = crate::test_support::fixture_db_path_with_data_edits("reference-coverage", |root| {
            crate::test_support::add_spell_clickie(root);
            crate::test_support::add_vendor_places(root);
            let class = "characters/classes/cleric.toml";
            let cleric = std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data").join(class),
            )
            .unwrap();
            std::fs::write(root.join(class), cleric.split_once("\n[[").unwrap().0).unwrap();
        });
        let db = rusqlite::Connection::open(&path).unwrap();
        let router = crate::app(crate::AppState::open(&path).unwrap());
        let identities = super::EntityIdentities::from_db(&db).unwrap();
        let spec = document();
        let paths = &spec["paths"];
        let schemas = spec["components"]["schemas"].as_object().unwrap();
        let schema = |path: &str| &paths[path]["get"]["responses"]["200"]["content"]["application/json"]["schema"];
        let mut samples = std::collections::HashMap::new();
        let mut collect = |path: &str, kind: EntityKind, row: &Value| {
            samples.entry((path.to_owned(), kind)).or_insert_with(|| row.clone());
        };
        let mut no_route = Vec::new();
        let mut lists = std::collections::HashMap::new();
        for &kind in EntityKind::ALL {
            let path = format!("/v1/{}", kind.as_str());
            if paths.get(&path).is_none() {
                no_route.push(kind.as_str());
                continue;
            }
            let page = json_response(&router, &format!("{path}?limit=10000")).await.unwrap();
            identities.visit(&page, schema(&path), schemas, &path, &mut collect).unwrap();
            let key = kind.as_str().replace('-', "_");
            let rows = page[&key].as_array().unwrap_or_else(|| panic!("{path}"));
            let detail = format!("{path}/{{slug}}");
            if paths.get(&detail).is_some() {
                for row in rows {
                    let url = format!("{path}/{}", row["slug"].as_str().unwrap());
                    let response = json_response(&router, &url).await.unwrap();
                    identities.visit(&response, schema(&detail), schemas, &detail, &mut collect).unwrap();
                }
            } else {
                lists.insert(kind, rows.clone());
            }
        }
        assert_eq!(
            no_route,
            [
                "crafting-ingredients",
                "crafting-stations",
                "enhancements",
                "enhancement-selections",
                "item-lists",
                "item-rules",
                "vendor-currencies"
            ]
        );
        for path in paths.as_object().unwrap().keys() {
            if let Some(nested) = crate::request_paths::NestedCollection::for_route(path).unwrap() {
                let app = &router;
                let requests = nested.enumerate(|url| async move { json_response(app, &url).await }).await.unwrap();
                for url in requests {
                    let page = json_response(&router, &format!("{url}?limit=10000")).await.unwrap();
                    identities.visit(&page, schema(path), schemas, path, &mut collect).unwrap();
                }
            }
        }
        for query in
            ["view=full&limit=50", "set=Cooking%20By%20the%20Book", "set=Perfect%20Silence&include_color_augments=true"]
        {
            let page = json_response(&router, &format!("/v1/items?{query}")).await.unwrap();
            identities.visit(&page, schema("/v1/items"), schemas, "/v1/items", &mut collect).unwrap();
        }
        let mut declared = Vec::new();
        for (&name, rule) in super::KIND_RULES.iter() {
            if let super::Target::Row(cases) = &rule.target {
                declared.extend(cases.iter().filter_map(|(_, kind)| kind.map(|kind| (name.to_owned(), kind))));
            }
        }
        let mut inline = Vec::new();
        super::walk_document(&spec, |schema, path, _| {
            if super::is_reference(schema) {
                declared.extend(
                    super::declared_kinds(schema, path).unwrap().into_iter().map(|kind| (path.to_owned(), kind)),
                );
            }
            if schema.get("properties").is_some() && path.contains('.') {
                for (name, component) in schemas {
                    if schema == component {
                        inline.push((format!("{path}."), name));
                    }
                }
            }
        });
        for (prefix, name) in inline {
            for (path, kind) in &declared {
                if let Some(field) = path.strip_prefix(&prefix) {
                    if let Some(reference) = samples.get(&(path.clone(), *kind)).cloned() {
                        samples.entry((format!("{name}.{field}"), *kind)).or_insert(reference);
                    }
                }
            }
        }
        let missing = declared.iter().filter(|pair| !samples.contains_key(pair)).collect::<Vec<_>>();
        assert!(missing.is_empty(), "unopened references: {missing:?}");
        for ((path, kind), reference) in samples {
            if no_route.contains(&kind.as_str()) {
                continue;
            }
            let target = if let Some(rows) = lists.get(&kind) {
                rows.iter().find(|row| row["slug"] == reference["slug"]).unwrap().clone()
            } else {
                let url = format!("/v1/{}/{}", kind.as_str(), reference["slug"].as_str().unwrap());
                json_response(&router, &url).await.unwrap()
            };
            for key in ["id", "slug", "name"] {
                if let Some(value) = reference.get(key) {
                    assert_eq!(&target[key], value, "{path} {key}");
                }
            }
        }
    }
}
