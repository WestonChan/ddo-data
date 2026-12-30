use ddo_model::enums::EntityKind;
use serde_json::Value;

macro_rules! entity_reference {
    ($($key:ident: $ty:ty),+) => {
        #[derive(Clone, serde::Serialize, utoipa::ToSchema)]
        #[schema(description = "An entity’s identity and display name.")]
        pub(crate) struct EntityReference {
            $(pub(crate) $key: $ty),+
        }

        impl EntityReference {
            pub(super) const KEYS: &'static [&'static str] = &[$(stringify!($key)),+];

            pub(crate) fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
                Ok(Self { $($key: row.get(stringify!($key))?),+ })
            }

            pub(crate) fn from_field(row: &rusqlite::Row<'_>, field: &str) -> rusqlite::Result<Self> {
                Ok(Self { $($key: row.get(format!("{field}.{}", stringify!($key)).as_str())?),+ })
            }

            pub(crate) fn project(record: &Value) -> Value {
                serde_json::json!({$(stringify!($key): record[stringify!($key)]),+})
            }
        }
    };
}

entity_reference!(id: i64, slug: String, name: String);

fn reference_fields(
    kind: EntityKind,
    table: &str,
    required: &[&str],
    project: impl Fn(&str, &str) -> String,
) -> String {
    let keys = EntityReference::KEYS;
    keys.iter()
        .chain(required.iter().filter(|key| !keys.contains(key)))
        .map(|&key| {
            let column = if key == "name" { kind.name_column() } else { key };
            project(key, &format!("{table}.{column}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn coalesced_reference_columns(
    first: (EntityKind, &str),
    second: (EntityKind, &str),
    field: &str,
) -> String {
    reference_fields(first.0, first.1, &[], |key, column| {
        let other = if key == "name" { second.0.name_column() } else { key };
        format!(r#"COALESCE({column}, {}.{other}) AS "{field}.{key}""#, second.1)
    })
}

pub(crate) fn reference_columns(kind: EntityKind, table: &str, field: &str) -> String {
    reference_fields(kind, table, &["id"], |key, column| format!(r#"{column} AS "{field}.{key}""#))
}

pub(crate) fn reference_row_columns(kind: EntityKind, table: &str) -> String {
    reference_fields(kind, table, &[], |key, column| format!("{column} AS {key}"))
}

pub(crate) fn reference_object(kind: EntityKind, table: &str, required: &[&str]) -> String {
    let fields = reference_fields(kind, table, required, |key, column| format!("'{key}', {column}"));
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
        let object = super::reference_object(EntityKind::AugmentSlotType, "t", &[]);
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
