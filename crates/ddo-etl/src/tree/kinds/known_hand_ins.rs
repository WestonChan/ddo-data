use anyhow::Result;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct KnownHandIn in "known_hand_ins" {
        keys {  }
        fields {
            owner: String => owner,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            kind: Option<String> => kind,
            name: String => name,
            count: i64 => count,
            issue: i64 => issue,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct KnownHandInsFile {
    pub(crate) row: Vec<KnownHandIn>,
}

impl KnownHandInsFile {
    pub(in crate::tree) fn write_known_hand_ins(&self, db: &Connection) -> Result<usize> {
        for row in &self.row {
            row.insert(db)?;
        }
        Ok(self.row.len())
    }

    pub(in crate::tree) fn from_rows(db: &Connection) -> Result<Self> {
        let mut select = db.prepare(&format!(
            "SELECT {} FROM known_hand_ins ORDER BY owner,kind,name",
            KnownHandIn::select_columns()
        ))?;
        let row = select.query_map([], KnownHandIn::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Self { row })
    }
}
