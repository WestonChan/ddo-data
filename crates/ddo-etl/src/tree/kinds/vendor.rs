use anyhow::{Context, Result};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct VendorFile in "vendors" {
        keys { id: i64, slug: &str, provenance: &str }
        fields { name: String => name,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            location: Option<String> => location,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            quest: Option<String> => quest_id [optional_reference "quests"],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            event: Option<String> => event_id [optional_reference "events"],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pack: Option<String> => pack_id [optional_reference "adventure_packs"],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            wiki_url: Option<String> => wiki_url [wiki "vendors"], }
        attached { citation: Vec<super::super::Citation>, }
    }
}

impl VendorFile {
    pub(in crate::tree) fn all_from_rows(
        db: &Connection,
        annotations: &super::super::annotations::EntityAnnotations,
    ) -> Result<BTreeMap<i64, Self>> {
        let mut files = BTreeMap::new();
        let mut select = db.prepare(&format!("SELECT {} FROM vendors ORDER BY id", Self::select_columns()))?;
        for row in select.query_map([], |row| Ok((row.get::<_, i64>("id")?, Self::from_row(row)?)))? {
            let (id, mut file) = row?;
            file.attach_annotations(annotations, id);
            files.insert(id, file);
        }
        Ok(files)
    }

    pub(in crate::tree) fn write_vendor(&self, db: &Connection, path: &Path, id: i64, identity: &str) -> Result<()> {
        anyhow::ensure!(
            self.location.as_deref().is_some_and(|place| !place.trim().is_empty())
                || self.quest.is_some()
                || self.event.is_some(),
            "{}: vendor {:?} needs a location, quest or event",
            path.display(),
            self.name
        );
        self.insert(db, id, identity, "wiki")
            .with_context(|| format!("{}: inserting vendor {:?}", path.display(), self.name))?;
        Ok(())
    }
}
