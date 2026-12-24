use anyhow::{Context, Result};
use serde_json::{json, Map, Value};

const PROSE_KEYS: [&str; 4] = ["description", "summary", "example", "examples"];

pub(super) fn answer_shapes(document: &Value) -> Result<Value> {
    let paths = document["paths"].as_object().context("the document has no paths")?;
    let operations: Map<String, Value> = paths
        .iter()
        .map(|(route, methods)| {
            let operation = &methods["get"];
            let shape = json!({ "parameters": operation["parameters"], "responses": operation["responses"] });
            (route.clone(), without_prose(&shape))
        })
        .collect();
    Ok(json!({ "paths": operations, "schemas": each_without_prose(&document["components"]["schemas"]) }))
}

fn without_prose(node: &Value) -> Value {
    match node {
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| !PROSE_KEYS.contains(&key.as_str()))
            .map(|(key, value)| {
                let shape = if key == "properties" { each_without_prose(value) } else { without_prose(value) };
                (key.clone(), shape)
            })
            .collect::<Map<_, _>>()
            .into(),
        Value::Array(entries) => entries.iter().map(without_prose).collect(),
        plain => plain.clone(),
    }
}

fn each_without_prose(named_nodes: &Value) -> Value {
    match named_nodes {
        Value::Object(nodes) => {
            nodes.iter().map(|(name, node)| (name.clone(), without_prose(node))).collect::<Map<_, _>>().into()
        }
        other => without_prose(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> Value {
        json!({
            "info": { "description": "Introduction" },
            "paths": { "/v1/items": { "get": {
                "summary": "List items",
                "description": "Returns items.",
                "parameters": [
                    { "name": "limit", "in": "query", "description": "Rows per page.", "schema": { "type": "integer" } }
                ],
                "responses": { "200": { "description": "A page", "content": { "application/json": {
                    "example": { "total": 1 },
                    "schema": { "$ref": "#/components/schemas/Page" }
                } } } }
            } } },
            "components": { "schemas": { "Page": { "type": "object", "properties": {
                "total": { "type": "integer", "description": "Rows in all." },
                "description": { "type": "string" }
            } } } }
        })
    }

    fn shapes_after_setting(pointer: &str, value: Value) -> Value {
        let mut document = document();
        *document.pointer_mut(pointer).unwrap() = value;
        answer_shapes(&document).unwrap()
    }

    #[test]
    fn prose_and_examples_do_not_move_the_shapes() {
        let shapes = answer_shapes(&document()).unwrap();
        for pointer in [
            "/info/description",
            "/paths/~1v1~1items/get/summary",
            "/paths/~1v1~1items/get/description",
            "/paths/~1v1~1items/get/parameters/0/description",
            "/paths/~1v1~1items/get/responses/200/description",
            "/paths/~1v1~1items/get/responses/200/content/application~1json/example",
            "/components/schemas/Page/properties/total/description",
        ] {
            assert_eq!(shapes_after_setting(pointer, json!("reworded")), shapes, "{pointer}");
        }
    }

    #[test]
    fn a_changed_type_parameter_or_field_moves_the_shapes() {
        let shapes = answer_shapes(&document()).unwrap();
        for (pointer, value) in [
            ("/components/schemas/Page/properties/total/type", json!("string")),
            ("/components/schemas/Page/properties/description/type", json!("integer")),
            ("/components/schemas/Page/properties", json!({ "total": { "type": "integer" } })),
            ("/paths/~1v1~1items/get/parameters/0/name", json!("rows")),
            ("/paths/~1v1~1items/get/parameters/0/schema/type", json!("string")),
        ] {
            assert_ne!(shapes_after_setting(pointer, value), shapes, "{pointer}");
        }
    }
}
