use anyhow::{Context, Result};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ItemListFile in "item_lists" {
        keys { id: i64, slug: &str }
        fields { name: String => name }
        attached {
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            item: Vec<ItemListMember>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            citation: Vec<crate::tree::Citation>,
        }
    }
}

database_record! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct ItemListMember in "item_list_members" {
        context { item_id: i64 }
        keys { list_id: i64, sort_order: i64 }
        fields { name: String => item_id [resolved_reference "items" item_id] }
        projected {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            variant: Option<String> => "(SELECT variant FROM items WHERE id=item_list_members.item_id)",
        }
    }
}

impl ItemListFile {
    pub(in crate::tree) fn write_list(
        &self,
        db: &Connection,
        path: &Path,
        ids: &mut crate::tree::ids::StableIds,
    ) -> Result<i64> {
        let identity = crate::tree::slug(&self.name);
        let id = ids.issue("item_lists", &identity, path)?;
        self.insert(db, id, &identity)?;
        Ok(id)
    }

    pub(in crate::tree) fn all_from_rows(
        db: &Connection,
        annotations: &crate::tree::annotations::EntityAnnotations,
    ) -> Result<BTreeMap<i64, Self>> {
        let mut query = db.prepare(&format!("SELECT {} FROM item_lists ORDER BY id", Self::select_columns()))?;
        let mut lists = query
            .query_map([], |row| {
                let id = row.get::<_, i64>("id")?;
                let mut list = Self::from_row(row)?;
                list.attach_annotations(annotations, id);
                Ok((id, list))
            })?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        for (id, members) in ItemListMember::by_list(db)? {
            lists.get_mut(&id).context("item list member has no list")?.item = members;
        }
        Ok(lists)
    }
}

impl ItemListMember {
    pub(crate) fn insert_members(db: &Connection, list_id: i64, members: &[Self]) -> Result<()> {
        let mut problems = Vec::new();
        for (position, member) in members.iter().enumerate() {
            let inserted = crate::tree::qualified_reference_id(db, "items", &member.name, member.variant.as_deref())
                .and_then(|item_id| member.insert(db, item_id, list_id, position as i64));
            crate::problems::record_problem(&mut problems, inserted);
        }
        crate::problems::reject_problems("item list members that do not fit", &problems)
    }

    pub(crate) fn by_list(db: &Connection) -> Result<BTreeMap<i64, Vec<Self>>> {
        let mut query = db.prepare(&format!(
            "SELECT {} FROM item_list_members ORDER BY list_id,sort_order",
            Self::select_columns()
        ))?;
        let mut members = BTreeMap::<i64, Vec<Self>>::new();
        for row in query.query_map([], |row| Ok((row.get::<_, i64>("list_id")?, Self::from_row(row)?)))? {
            let (id, member) = row?;
            members.entry(id).or_default().push(member);
        }
        Ok(members)
    }
}
