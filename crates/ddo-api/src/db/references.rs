use ddo_model::enums::EntityKind;

const KEYS: [&str; 3] = ["id", "slug", "name"];

fn reference_fields(kind: EntityKind, table: &str, project: impl Fn(&str, &str) -> String) -> String {
    KEYS.map(|key| {
        let column = if key == "name" { kind.name_column() } else { key };
        project(key, &format!("{table}.{column}"))
    })
    .join(", ")
}

pub(crate) fn coalesced_reference_columns(
    first: (EntityKind, &str),
    second: (EntityKind, &str),
    field: &str,
) -> String {
    reference_fields(first.0, first.1, |key, column| {
        let other = if key == "name" { second.0.name_column() } else { key };
        format!(r#"COALESCE({column}, {}.{other}) AS "{field}.{key}""#, second.1)
    })
}

pub(crate) fn reference_columns(kind: EntityKind, table: &str, field: &str) -> String {
    reference_fields(kind, table, |key, column| format!(r#"{column} AS "{field}.{key}""#))
}

pub(crate) fn reference_row_columns(kind: EntityKind, table: &str) -> String {
    reference_fields(kind, table, |key, column| format!("{column} AS {key}"))
}

#[cfg(test)]
pub(crate) fn reference_object(kind: EntityKind, table: &str) -> String {
    let fields = reference_fields(kind, table, |key, column| format!("'{key}', {column}"));
    format!("json_object({fields})")
}

#[cfg(test)]
mod tests {
    use crate::db::json_rows;
    use crate::query_plans::ServedFixture;
    use ddo_model::enums::EntityKind;
    use serde_json::json;

    #[test]
    fn listed_references_are_nested_or_null() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let columns = super::reference_columns(EntityKind::AdventurePack, "p", "pack");
        let rows = json_rows(
            &db,
            &format!(
                r#"SELECT * FROM (SELECT {columns} FROM (SELECT 1 AS id UNION ALL SELECT 2) keys
               LEFT JOIN (SELECT 1 AS id,'free' AS slug,'Free' AS name) p USING (id)) listed
               ORDER BY listed."pack.name" NULLS LAST"#
            ),
            [],
        )
        .unwrap();
        assert_eq!(rows, [json!({"pack":{"id":1,"slug":"free","name":"Free"}}), json!({"pack":null})]);
    }

    #[test]
    fn socket_references_use_the_label_as_name() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let columns = super::reference_columns(EntityKind::AugmentSlotType, "t", "slot");
        let object = super::reference_object(EntityKind::AugmentSlotType, "t");
        let rows = json_rows(
            &db,
            &format!(
                "SELECT {columns}, json_array({object}) AS slots FROM (SELECT 2 AS id,'red' AS slug,'Red' AS label) t"
            ),
            [],
        )
        .unwrap();
        let slot = json!({"id":2,"slug":"red","name":"Red"});
        assert_eq!(rows, [json!({"slot":slot,"slots":[slot]})]);
    }

    #[test]
    fn every_entity_name_column_agrees_with_identity() {
        let fixture = ServedFixture::build();
        for kind in EntityKind::ALL {
            let table = kind.table_name();
            let column = kind.name_column();
            let mismatched: i64 = fixture
                .db
                .query_row(
                    &format!(
                        "SELECT count(*) FROM {table} t LEFT JOIN entity_identity e ON e.entity_id=t.id AND e.kind=?1
                 WHERE t.{column} IS NOT e.name OR t.slug IS NOT e.slug"
                    ),
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(mismatched, 0, "{table}");
        }
    }
}
