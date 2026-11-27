use super::*;

#[derive(serde::Deserialize)]
pub(super) struct XmlIdentityCatalog {
    pub(super) entity: Vec<XmlIdentity>,
}

#[derive(serde::Deserialize)]
pub(super) struct XmlIdentity {
    pub(super) table: String,
    upstream_id: i64,
    pub(super) name: String,
    pub(super) description: Option<String>,
    pub(super) variant: Option<String>,
    #[serde(default)]
    pub(super) removed: Vec<RemovedEntry>,
    #[serde(default)]
    pub(super) citation: Vec<Citation>,
}

pub(super) fn xml_identities() -> &'static XmlIdentityCatalog {
    static CATALOG: std::sync::LazyLock<XmlIdentityCatalog> = std::sync::LazyLock::new(|| {
        toml::from_str(include_str!("../../data/xml_identity.toml")).expect("embedded XML identities are valid")
    });
    &CATALOG
}

fn claiming_xml_identities<'a>(
    catalog: &'a XmlIdentityCatalog,
    table: &str,
    name: &str,
    description: Option<&str>,
) -> Vec<&'a XmlIdentity> {
    let named: Vec<_> = catalog.entity.iter().filter(|entry| entry.table == table && entry.name == name).collect();
    let has_description_match = named.iter().any(|entry| entry.description.as_deref() == description);
    let mut claiming: Vec<_> = named
        .into_iter()
        .filter(|entry| entry.description.as_deref() == if has_description_match { description } else { None })
        .collect();
    claiming.sort_by_key(|entry| entry.upstream_id);
    claiming
}

fn identity_slug(table: &str, name: &str, variant: Option<&str>) -> String {
    let base = if table == "augments" { augment_name_slug(name) } else { slug(name) };
    variant.map_or(base.clone(), |variant| format!("{base}-{}", slug(variant)))
}

pub(crate) fn xml_entity_slug(table: &str, name: &str, description: Option<&str>) -> String {
    identity_slug(
        table,
        name,
        claiming_xml_identities(xml_identities(), table, name, description)
            .first()
            .and_then(|entry| entry.variant.as_deref()),
    )
}

#[derive(Clone)]
pub(super) struct XmlIdentityInput {
    id: i64,
    name: String,
    description: Option<String>,
}

impl XmlIdentityInput {
    fn diagnostic(&self) -> String {
        format!("row {} (name {:?}, description {:?})", self.id, self.name, self.description)
    }
}

pub(crate) struct XmlIdentityRows {
    rows_by_table: BTreeMap<&'static str, BTreeMap<i64, XmlIdentityInput>>,
}

impl Default for XmlIdentityRows {
    fn default() -> Self {
        Self {
            rows_by_table: ["feats", "augments", "items"].into_iter().map(|table| (table, BTreeMap::new())).collect(),
        }
    }
}

impl XmlIdentityRows {
    pub(crate) fn record(&mut self, table: &str, id: i64, name: &str, description: Option<&str>) {
        self.rows_by_table
            .get_mut(table)
            .expect("XML identity table has a recording writer")
            .insert(id, XmlIdentityInput { id, name: name.into(), description: description.map(str::to_owned) });
    }

    pub(crate) fn next_slug(&self, table: &str, name: &str, description: Option<&str>) -> Result<String> {
        let catalog = xml_identities();
        let claiming = claiming_xml_identities(catalog, table, name, description);
        let preceding: Vec<_> = self
            .rows_by_table
            .get(table)
            .into_iter()
            .flat_map(|rows| rows.values())
            .filter(|row| row.name == name)
            .collect();
        if let Some(first) = claiming.first() {
            let same_claim: Vec<_> = preceding
                .iter()
                .filter(|row| {
                    claiming_xml_identities(catalog, table, name, row.description.as_deref())
                        .first()
                        .is_some_and(|entry| std::ptr::eq(*entry, *first))
                })
                .collect();
            if same_claim.len() >= claiming.len() {
                let mut rows: Vec<_> = same_claim.iter().map(|row| row.diagnostic()).collect();
                rows.push(format!("row being inserted (name {name:?}, description {description:?})"));
                let unclaimed: Vec<_> = preceding
                    .iter()
                    .filter(|row| claiming_xml_identities(catalog, table, name, row.description.as_deref()).is_empty())
                    .map(|row| row.diagnostic())
                    .collect();
                return Err(identity_count_error(table, name, &claiming, &rows, &unclaimed));
            }
            return Ok(identity_slug(table, name, claiming[same_claim.len()].variant.as_deref()));
        }
        let base = identity_slug(table, name, None);
        if table == "feats" && catalog.entity.iter().any(|entry| entry.table == table && entry.name == name) {
            let unclaimed_count = preceding
                .iter()
                .filter(|row| claiming_xml_identities(catalog, table, name, row.description.as_deref()).is_empty())
                .count();
            if unclaimed_count > 0 {
                return Ok(format!("{base}-{}", unclaimed_count + 1));
            }
        }
        Ok(base)
    }

    pub(super) fn table_rows(&self, db: &Connection, table: &str) -> Result<Vec<XmlIdentityInput>> {
        let description =
            if table_columns(db, table)?.iter().any(|column| column == "description") { "description" } else { "NULL" };
        let mut statement = db.prepare(&format!("SELECT id, name, {description} FROM {table} ORDER BY id"))?;
        let rows = statement
            .query_map([], |row| {
                let id = row.get(0)?;
                if let Some(recorded) = self.rows_by_table.get(table).and_then(|rows| rows.get(&id)) {
                    return Ok(recorded.clone());
                }
                Ok(XmlIdentityInput { id, name: row.get(1)?, description: row.get(2)? })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

const XML_IDENTITY_CATALOG_PATH: &str = "crates/ddo-etl/data/xml_identity.toml";

fn identity_entry_diagnostics(entries: &[&XmlIdentity]) -> String {
    entries
        .iter()
        .map(|entry| {
            format!(
                "upstream_id {} variant {:?} (description {:?})",
                entry.upstream_id, entry.variant, entry.description
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn identity_count_error(
    table: &str,
    name: &str,
    entries: &[&XmlIdentity],
    rows: &[String],
    unclaimed: &[String],
) -> anyhow::Error {
    let (row_noun, sharing_verb) = if rows.len() == 1 { ("row", "shares") } else { ("rows", "share") };
    let entry_noun = if entries.len() == 1 { "entry" } else { "entries" };
    let unclaimed_clause = if unclaimed.is_empty() {
        String::new()
    } else {
        format!(" Unclaimed rows of this name: [{}].", unclaimed.join(", "))
    };
    anyhow::anyhow!("{table}: {} {row_noun} named {name:?} {sharing_verb} description {:?} ({}) but {XML_IDENTITY_CATALOG_PATH} holds {} {entry_noun} for them ({}).{unclaimed_clause} See docs/update-from-maetrim.md for what to do.",
        rows.len(), entries[0].description, rows.join(", "), entries.len(), identity_entry_diagnostics(entries))
}

pub(super) fn xml_identity_pairs<'a>(
    catalog: &'a XmlIdentityCatalog,
    table: &str,
    rows: &[XmlIdentityInput],
) -> Result<Vec<(i64, &'a XmlIdentity)>> {
    let mut entries_by_name = BTreeMap::<&str, Vec<&XmlIdentity>>::new();
    for entry in catalog.entity.iter().filter(|entry| entry.table == table) {
        entries_by_name.entry(&entry.name).or_default().push(entry);
    }
    let mut pairs = Vec::new();
    for (name, entries) in entries_by_name {
        let mut rows_by_claim = BTreeMap::<Option<&str>, Vec<&XmlIdentityInput>>::new();
        let mut unclaimed = Vec::new();
        for row in rows.iter().filter(|row| row.name == name) {
            if let Some(entry) = claiming_xml_identities(catalog, table, name, row.description.as_deref()).first() {
                rows_by_claim.entry(entry.description.as_deref()).or_default().push(row);
            } else {
                unclaimed.push(row.diagnostic());
            }
        }
        let mut entries_by_claim = BTreeMap::<Option<&str>, Vec<&XmlIdentity>>::new();
        for entry in entries {
            entries_by_claim.entry(entry.description.as_deref()).or_default().push(entry);
        }
        let mut unused = Vec::new();
        for (description, mut claiming) in entries_by_claim {
            claiming.sort_by_key(|entry| entry.upstream_id);
            let mut claimed = rows_by_claim.remove(&description).unwrap_or_default();
            if claimed.is_empty() {
                unused.extend(claiming);
                continue;
            }
            if claimed.len() != claiming.len() {
                return Err(identity_count_error(
                    table,
                    name,
                    &claiming,
                    &claimed.iter().map(|row| row.diagnostic()).collect::<Vec<_>>(),
                    &unclaimed,
                ));
            }
            claimed.sort_by_key(|row| row.id);
            pairs.extend(claimed.into_iter().zip(claiming).map(|(row, entry)| (row.id, entry)));
        }
        ensure!(unused.is_empty() || unclaimed.is_empty(),
            "{table}: {name:?} in {XML_IDENTITY_CATALOG_PATH}: entries without rows [{}]; rows without entries [{}]. Add an entry for each unclaimed row and keep the old entry until this import has landed. If it is the same row with new text, give the new entry the old entry's variant, removed and citation rows. If he replaced the row with a different one, give it a new variant.",
            identity_entry_diagnostics(&unused), unclaimed.join(", "));
    }
    Ok(pairs)
}

pub(crate) fn xml_overlay_id(table: &str, identity_slug: &str) -> Result<i64> {
    let id = super::ids::stable_hash(&[table, identity_slug]);
    ensure!(
        id >= FIRST_WIKI_ONLY_ROW_ID,
        "{table} {identity_slug:?} hashes to {id}, below {FIRST_WIKI_ONLY_ROW_ID}; give the row a variant"
    );
    Ok(id)
}

const FIRST_WIKI_ONLY_ROW_ID: i64 = 1_000_000;

pub(crate) fn reject_row_ids_outside_their_provenance_range(db: &Connection) -> Result<()> {
    for table in NAMED_ENTITY_TABLES {
        if !table_columns(db, table)?.iter().any(|column| column == "provenance") {
            continue;
        }
        let mut statement = db.prepare(&format!(
            "SELECT id, name, provenance FROM {table}
             WHERE (provenance = 'wiki' AND id < ?1) OR (provenance = 'maetrim' AND id >= ?1)
             ORDER BY id"
        ))?;
        let mut rows = statement.query([FIRST_WIKI_ONLY_ROW_ID])?;
        if let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let name: String = row.get(1)?;
            let provenance: String = row.get(2)?;
            if provenance == "wiki" {
                bail!("{table}: wiki-only row {name:?} has id {id}, below {FIRST_WIKI_ONLY_ROW_ID}, where Maetrim's rows are numbered");
            }
            bail!("{table}: Maetrim's row {name:?} has id {id}, in the range kept for wiki-only rows (at or above {FIRST_WIKI_ONLY_ROW_ID})");
        }
    }
    Ok(())
}

pub(crate) fn augment_slug_candidates(
    name: &str,
    description: &str,
    level: Option<i64>,
    family: &str,
) -> Vec<(String, Option<String>)> {
    let base = augment_name_slug(name);
    let mut variants = vec![None];
    if let Some(variant) = augment_variant(description) {
        variants.push(Some(variant.split(':').next().unwrap_or_default().to_string()));
    }
    if let Some(level) = level {
        variants.push(Some(format!("ml-{level}")));
    }
    variants.push(Some(family.to_string()));
    variants
        .into_iter()
        .map(|variant| {
            let identity = variant.as_ref().map_or(base.clone(), |variant| format!("{base}-{}", slug(variant)));
            (identity, variant)
        })
        .collect()
}

pub(super) const NAMED_ENTITY_TABLES: &[&str] = &{
    let kinds = ddo_model::enums::EntityKind::ALL;
    let mut tables = [""; ddo_model::enums::EntityKind::ALL.len()];
    let mut index = 0;
    while index < kinds.len() {
        tables[index] = kinds[index].table_name();
        index += 1;
    }
    tables
};

pub(crate) fn insert_entity_identities(db: &Connection) -> Result<()> {
    for table in NAMED_ENTITY_TABLES {
        if !table_columns(db, table)?.iter().any(|column| column == "slug") {
            continue;
        }
        let name_column = if *table == "augment_slot_types" { "label" } else { "name" };
        let mut select = db.prepare(&format!("SELECT id, {name_column}, slug FROM {table} WHERE slug IS NOT NULL"))?;
        for row in select.query_map([], |row| {
            Ok(annotations::EntityIdentity {
                kind: table.to_string(),
                entity_id: row.get(0)?,
                name: row.get(1)?,
                slug: row.get(2)?,
            })
        })? {
            row?.insert(db)?;
        }
    }
    Ok(())
}

pub(crate) fn store_xml_annotations(db: &Connection, written: &XmlIdentityRows) -> Result<()> {
    let metadata = annotations::EntityAnnotations::from_xml_inputs(db, written)?;
    metadata.store(db)?;
    annotations::store_xml_pack_exceptions(db)
}

pub(crate) fn assign_xml_entity_slugs(db: &Connection, written: &XmlIdentityRows) -> Result<()> {
    let metadata = annotations::EntityAnnotations::from_xml_inputs(db, written)?;
    let qualified_rows: BTreeSet<_> = metadata
        .entities
        .iter()
        .filter(|(_, annotation)| annotation.variant.is_some())
        .map(|(key, _)| key.clone())
        .collect();
    for (key, annotation) in metadata.entities {
        if annotation.variant.is_none() {
            continue;
        }
        let (table, id) = key.split_once('/').context("XML identity annotation has no table and id")?;
        if !NAMED_ENTITY_TABLES.contains(&table) {
            continue;
        }
        let id = id.parse::<i64>()?;
        let name: String = db.query_row(&format!("SELECT name FROM {table} WHERE id = ?1"), [id], |row| row.get(0))?;
        let identity = identity_slug(table, &name, annotation.variant.as_deref());
        db.execute(&format!("UPDATE {table} SET slug = ?1 WHERE id = ?2"), rusqlite::params![identity, id])?;
    }
    for table in NAMED_ENTITY_TABLES {
        if matches!(
            *table,
            "enhancements"
                | "enhancement_selections"
                | "crafting_ingredients"
                | "crafting_stations"
                | "socket_option_sets"
        ) {
            continue;
        }
        if *table == "augments" {
            let mut statement = db.prepare("SELECT id, name, description, min_level, family, slug FROM augments")?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut counts_by_base = BTreeMap::<String, usize>::new();
            for (_, name, _, _, _, _) in &rows {
                *counts_by_base.entry(augment_name_slug(name)).or_default() += 1;
            }
            let mut occupied_slugs: BTreeSet<String> = rows.iter().map(|(_, _, _, _, _, slug)| slug.clone()).collect();
            for (id, name, description, level, family, previous_slug) in rows {
                if qualified_rows.contains(&format!("augments/{id}")) {
                    continue;
                }
                occupied_slugs.remove(&previous_slug);
                let base = augment_name_slug(&name);
                let (identity, variant) = augment_slug_candidates(&name, &description, level, &family)
                    .into_iter()
                    .filter(|(_, variant)| variant.is_some() || counts_by_base[&base] == 1)
                    .find(|(identity, _)| !occupied_slugs.contains(identity))
                    .with_context(|| format!("augment {name:?} has no unique name variant"))?;
                db.execute(
                    "UPDATE augments SET slug = ?1, variant = ?2 WHERE id = ?3",
                    rusqlite::params![identity, variant, id],
                )?;
                occupied_slugs.insert(identity);
            }
            continue;
        }
        let name_column = if *table == "augment_slot_types" { "label" } else { "name" };
        let mut statement = db.prepare(&format!("SELECT id, {name_column} FROM {table}"))?;
        let rows = statement
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, name) in rows {
            if qualified_rows.contains(&format!("{table}/{id}")) {
                continue;
            }
            if *table == "stances" {
                let owner_kind: String =
                    db.query_row("SELECT owner_kind FROM stances WHERE id = ?1", [id], |row| row.get(0))?;
                if owner_kind != "standalone" {
                    continue;
                }
            }
            let identity = slug(&name);
            let colliding_name: Option<String> = db
                .query_row(
                    &format!("SELECT {name_column} FROM {table} WHERE slug = ?1 AND id <> ?2 LIMIT 1"),
                    rusqlite::params![identity, id],
                    |row| row.get(0),
                )
                .optional()?;
            ensure!(
                colliding_name.is_none(),
                "{table} slug collision {identity:?}: {:?} and {name:?}",
                colliding_name.unwrap_or_default()
            );
            db.execute(&format!("UPDATE {table} SET slug = ?1 WHERE id = ?2"), rusqlite::params![identity, id])?;
        }
    }
    let mut enhancements = db.prepare(
        "SELECT e.id, e.internal_name, t.version,
                (SELECT COUNT(*) FROM enhancements other WHERE other.internal_name = e.internal_name)
           FROM enhancements e JOIN enhancement_trees t ON t.id = e.tree_id ORDER BY e.id",
    )?;
    let enhancement_rows = enhancements
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, internal_name, version, name_count) in enhancement_rows {
        let identity =
            if name_count > 1 { format!("{}-v{version}", slug(&internal_name)) } else { slug(&internal_name) };
        let variant = (name_count > 1).then(|| format!("v{version}"));
        db.execute(
            "UPDATE enhancements SET slug = ?1, variant = ?2 WHERE id = ?3",
            rusqlite::params![identity, variant, id],
        )?;
    }
    let mut selections = db.prepare(
        "SELECT s.id, e.slug, s.name FROM enhancement_selections s
         JOIN enhancements e ON e.id = s.enhancement_id ORDER BY s.id",
    )?;
    let selection_rows = selections
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, enhancement_slug, name) in selection_rows {
        let identity = format!("{enhancement_slug}-{}", slug(&name));
        db.execute("UPDATE enhancement_selections SET slug = ?1 WHERE id = ?2", rusqlite::params![identity, id])?;
    }
    for table in NAMED_ENTITY_TABLES {
        let missing: i64 =
            db.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE slug IS NULL"), [], |row| row.get(0))?;
        ensure!(missing == 0, "{table} has {missing} named rows without slugs");
    }
    insert_entity_identities(db)
}

#[cfg(test)]
mod overlay_identity_tests {
    use super::{claiming_xml_identities, xml_identities, xml_identity_pairs, XmlIdentityInput};

    #[test]
    fn overlay_identity_rejects_ids_outside_their_provenance_range() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::build::build_database(
            crate::groupings::fixture_groupings(),
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DataFiles"),
            &crate::wiki::WikiOverrides::default(),
            &crate::corrections::Corrections::default(),
            &mut db,
            &ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-11-26T00:00:00Z".into() },
        )
        .unwrap();
        super::reject_row_ids_outside_their_provenance_range(&db).unwrap();
        let last_maetrim_id: i64 = db.query_row("SELECT MAX(id) FROM augments", [], |row| row.get(0)).unwrap();
        for (provenance, id, follows_wiki) in [
            ("wiki", Some(last_maetrim_id + 1), false),
            ("wiki", None, false),
            ("wiki", Some(super::FIRST_WIKI_ONLY_ROW_ID - 1), false),
            ("maetrim", Some(super::FIRST_WIKI_ONLY_ROW_ID), false),
            ("maetrim", None, true),
        ] {
            let savepoint = db.savepoint().unwrap();
            if follows_wiki {
                savepoint
                    .execute(
                        "INSERT INTO augments (id, name, slug, family, provenance) VALUES (?1, 'Wiki predecessor', 'wiki-predecessor', 'Named', 'wiki')",
                        [super::xml_overlay_id("augments", "wiki-predecessor").unwrap()],
                    )
                    .unwrap();
            }
            savepoint
                .execute(
                    "INSERT INTO augments (id, name, slug, family, provenance) VALUES (?1, 'Range violation', 'range-violation', 'Named', ?2)",
                    rusqlite::params![id, provenance],
                )
                .unwrap();
            let issued_id = savepoint.last_insert_rowid();
            let error = super::reject_row_ids_outside_their_provenance_range(&savepoint).unwrap_err().to_string();
            assert!(error.contains("augments") && error.contains("Range violation"), "{error}");
            assert!(error.contains(&issued_id.to_string()), "{error}");
            assert!(error.contains(if provenance == "wiki" { "below" } else { "range kept for wiki-only" }), "{error}");
        }
        db.execute(
            "INSERT INTO augments (id, name, slug, family, provenance) VALUES (?1, 'Last Maetrim row', 'last-maetrim-row', 'Named', 'maetrim'), (?2, 'First wiki row', 'first-wiki-row', 'Named', 'wiki')",
            [super::FIRST_WIKI_ONLY_ROW_ID - 1, super::FIRST_WIKI_ONLY_ROW_ID],
        )
        .unwrap();
        super::reject_row_ids_outside_their_provenance_range(&db).unwrap();
    }

    #[test]
    fn shifted_identity_requires_one_matching_row() {
        let catalog = xml_identities();
        let entry = catalog.entity.iter().find(|entry| entry.name == "Dhovras' Armlet").unwrap();
        for ids in [vec![], vec![90001], vec![entry.upstream_id + 1]] {
            let rows: Vec<_> = ids
                .iter()
                .map(|id| XmlIdentityInput { id: *id, name: entry.name.clone(), description: None })
                .collect();
            let pairs = xml_identity_pairs(catalog, &entry.table, &rows).unwrap();
            assert_eq!(pairs.iter().map(|(id, _)| *id).collect::<Vec<_>>(), ids);
        }
        let rows: Vec<_> = [90001, entry.upstream_id]
            .into_iter()
            .map(|id| XmlIdentityInput { id, name: entry.name.clone(), description: None })
            .collect();
        assert!(xml_identity_pairs(catalog, &entry.table, &rows).err().unwrap().to_string().contains("2 rows"));
    }

    #[test]
    fn shifted_identity_honors_description_and_case() {
        let catalog = xml_identities();
        let entry = catalog.entity.iter().find(|entry| entry.description.is_some()).unwrap();
        for description in [None, Some("another description")] {
            assert!(claiming_xml_identities(catalog, &entry.table, &entry.name, description).is_empty());
        }
        assert!(std::ptr::eq(
            claiming_xml_identities(catalog, &entry.table, &entry.name, entry.description.as_deref())[0],
            entry
        ));
        assert!(claiming_xml_identities(catalog, "effects", "Feat: Elusive target", None).is_empty());
        assert_eq!(super::xml_entity_slug("effects", "Feat: Elusive Target", None), "feat-elusive-target-2");
    }

    #[test]
    fn overlay_identity_pairs_every_entry_independently_of_position() {
        let catalog = xml_identities();
        let tables: super::BTreeSet<_> = catalog.entity.iter().map(|entry| entry.table.as_str()).collect();
        for table in tables {
            assert!(xml_identity_pairs(catalog, table, &[]).unwrap().is_empty());
            let entries: Vec<_> = catalog.entity.iter().filter(|entry| entry.table == table).collect();
            for shift in [0, 1, 7, 1000] {
                let rows: Vec<_> = entries
                    .iter()
                    .rev()
                    .map(|entry| XmlIdentityInput {
                        id: entry.upstream_id + shift,
                        name: entry.name.clone(),
                        description: entry.description.clone(),
                    })
                    .collect();
                let pairs = xml_identity_pairs(catalog, table, &rows).unwrap();
                assert_eq!(pairs.len(), entries.len());
                for entry in &entries {
                    let matched = pairs.iter().find(|(id, _)| *id == entry.upstream_id + shift).unwrap().1;
                    assert!(std::ptr::eq(matched, *entry), "{table} {} shift {shift}", entry.name);
                }
            }
        }
    }

    #[test]
    fn overlay_identity_order_keys_are_distinct_within_each_claim() {
        let mut claims = super::BTreeSet::new();
        for entry in &xml_identities().entity {
            assert!(
                claims.insert((&entry.table, &entry.name, &entry.description, entry.upstream_id)),
                "{} {:?} {:?}: duplicate upstream_id {}",
                entry.table,
                entry.name,
                entry.description,
                entry.upstream_id
            );
        }
    }

    #[test]
    fn overlay_identity_described_entries_have_recording_writers() {
        let written = super::XmlIdentityRows::default();
        let unrecorded: Vec<_> = xml_identities()
            .entity
            .iter()
            .filter(|entry| entry.description.is_some() && !written.rows_by_table.contains_key(entry.table.as_str()))
            .map(|entry| format!("{} {:?}", entry.table, entry.name))
            .collect();
        assert!(unrecorded.is_empty(), "described entries without recording writers: {unrecorded:?}");
    }

    fn identity_rows(name: &str, descriptions: &[Option<&str>]) -> Vec<XmlIdentityInput> {
        descriptions
            .iter()
            .enumerate()
            .map(|(index, description)| XmlIdentityInput {
                id: 90001 + index as i64,
                name: name.into(),
                description: description.map(str::to_owned),
            })
            .collect()
    }

    fn assert_identity_pairs(
        catalog: &super::XmlIdentityCatalog,
        table: &str,
        rows: &[XmlIdentityInput],
        expected: &[(usize, &super::XmlIdentity)],
    ) {
        let pairs = xml_identity_pairs(catalog, table, rows).unwrap();
        assert_eq!(pairs.len(), expected.len(), "{table} {}", rows.first().map_or("", |row| row.name.as_str()));
        for (index, entry) in expected {
            let paired = pairs.iter().find(|(id, _)| *id == rows[*index].id).unwrap().1;
            assert!(std::ptr::eq(paired, *entry), "{table} {} row {}", entry.name, rows[*index].id);
        }
    }

    fn identity_pairing_error(
        catalog: &super::XmlIdentityCatalog,
        table: &str,
        rows: &[XmlIdentityInput],
        entries: &[&super::XmlIdentity],
        expected: &str,
    ) -> String {
        let error = xml_identity_pairs(catalog, table, rows).err().expect("identity must stop").to_string();
        assert!(error.contains(expected), "{error}");
        assert!(!error.contains("Unclaimed rows of this name: []"), "{error}");
        assert!(!error.contains(" 1 rows") && !error.contains(" 1 entries"), "{error}");
        assert!(
            error.contains(table) && error.contains(&rows[0].name) && error.contains(super::XML_IDENTITY_CATALOG_PATH),
            "{error}"
        );
        for entry in entries {
            assert!(error.contains(&format!("upstream_id {}", entry.upstream_id)), "{error}");
            assert!(error.contains(&format!("{:?}", entry.description)), "{error}");
            assert!(error.contains(&format!("{:?}", entry.variant)), "{error}");
        }
        for row in rows {
            assert!(error.contains(&row.diagnostic()), "{error}");
        }
        if expected != "entries without rows" {
            assert!(!error.contains("Add an entry"), "{error}");
            assert!(error.ends_with("See docs/update-from-maetrim.md for what to do."), "{error}");
        } else {
            assert!(error.contains("Add an entry") && error.contains("keep the old entry"), "{error}");
        }
        error
    }

    #[test]
    fn overlay_identity_pairing_obeys_each_catalogue_name_contract() {
        let catalog = xml_identities();
        let mut entries_by_name = super::BTreeMap::<_, Vec<_>>::new();
        for entry in &catalog.entity {
            entries_by_name.entry((entry.table.as_str(), entry.name.as_str())).or_default().push(entry);
        }
        for ((table, name), mut entries) in entries_by_name {
            entries.sort_by_key(|entry| entry.upstream_id);
            let first = entries[0];
            let original = first.description.as_deref();
            let revised = Some("Uncatalogued revised description");
            assert!(!entries.iter().any(|entry| entry.description.as_deref() == revised));
            assert_identity_pairs(catalog, table, &[], &[]);
            if entries.len() == 1 {
                assert_identity_pairs(catalog, table, &identity_rows(name, &[original]), &[(0, first)]);
                identity_pairing_error(catalog, table, &identity_rows(name, &[original, original]), &entries, "2 rows");
                if original.is_none() {
                    assert_identity_pairs(catalog, table, &identity_rows(name, &[revised]), &[(0, first)]);
                    identity_pairing_error(
                        catalog,
                        table,
                        &identity_rows(name, &[original, revised]),
                        &entries,
                        "2 rows",
                    );
                } else {
                    identity_pairing_error(
                        catalog,
                        table,
                        &identity_rows(name, &[revised]),
                        &entries,
                        "entries without rows",
                    );
                    assert_identity_pairs(catalog, table, &identity_rows(name, &[original, revised]), &[(0, first)]);
                }
                continue;
            }
            assert_eq!(entries.len(), 2, "extend the catalogue scenarios for {table} {name}");
            let second = entries[1];
            let other = second.description.as_deref();
            assert_identity_pairs(catalog, table, &identity_rows(name, &[original, other]), &[(0, first), (1, second)]);
            assert_identity_pairs(
                catalog,
                table,
                &identity_rows(name, &[original, other, revised]),
                &[(0, first), (1, second)],
            );
            if original == other {
                identity_pairing_error(catalog, table, &identity_rows(name, &[original]), &entries, "1 row named");
                identity_pairing_error(
                    catalog,
                    table,
                    &identity_rows(name, &[original, revised]),
                    &entries,
                    "1 row named",
                );
                identity_pairing_error(
                    catalog,
                    table,
                    &identity_rows(name, &[revised, revised]),
                    &entries,
                    "entries without rows",
                );
                identity_pairing_error(
                    catalog,
                    table,
                    &identity_rows(name, &[original, original, original]),
                    &entries,
                    "3 rows",
                );
            } else {
                assert_identity_pairs(
                    catalog,
                    table,
                    &identity_rows(name, &[other, original]),
                    &[(0, second), (1, first)],
                );
                assert_identity_pairs(catalog, table, &identity_rows(name, &[original]), &[(0, first)]);
                assert_identity_pairs(catalog, table, &identity_rows(name, &[other]), &[(0, second)]);
                let changed = identity_rows(name, &[revised, other]);
                let error = xml_identity_pairs(catalog, table, &changed).err().unwrap().to_string();
                assert!(
                    error.contains(&format!("upstream_id {}", first.upstream_id))
                        && error.contains(&changed[0].diagnostic()),
                    "{error}"
                );
                assert!(error.contains("Add an entry") && error.contains("keep the old entry"), "{error}");
                let surplus = identity_rows(name, &[original, original, other]);
                let error = xml_identity_pairs(catalog, table, &surplus).err().unwrap().to_string();
                assert!(
                    error.contains("2 rows")
                        && error.contains("1 entry for them")
                        && error.contains(&format!("upstream_id {}", first.upstream_id)),
                    "{error}"
                );
                assert!(
                    error.contains(&surplus[0].diagnostic()) && error.contains(&surplus[1].diagnostic()),
                    "{error}"
                );
                assert!(error.ends_with("See docs/update-from-maetrim.md for what to do."), "{error}");
            }
        }
    }

    #[test]
    fn overlay_identity_description_transition_serves_both_builds() {
        let mut catalog: super::XmlIdentityCatalog = toml::from_str(
            r#"
[[entity]]
table = "feats"
upstream_id = 1
name = "Transition"
description = "Old description"
variant = "standard"
[[entity]]
table = "feats"
upstream_id = 2
name = "Transition"
description = "New description"
variant = "standard"
"#,
        )
        .unwrap();
        for (index, description) in ["Old description", "New description"].into_iter().enumerate() {
            let rows = identity_rows("Transition", &[Some(description)]);
            assert_identity_pairs(&catalog, "feats", &rows, &[(0, &catalog.entity[index])]);
            assert_eq!(
                super::identity_slug("feats", "Transition", catalog.entity[index].variant.as_deref()),
                "transition-standard"
            );
        }
        catalog.entity.remove(0);
        identity_pairing_error(
            &catalog,
            "feats",
            &identity_rows("Transition", &[Some("Old description")]),
            &[&catalog.entity[0]],
            "entries without rows",
        );
    }

    #[test]
    fn overlay_identity_uses_catalog_slugs_including_variants() {
        for identity in &xml_identities().entity {
            let slug = super::identity_slug(&identity.table, &identity.name, identity.variant.as_deref());
            let id = super::xml_overlay_id(&identity.table, &slug).unwrap();
            assert_eq!(id, super::super::ids::stable_hash(&[&identity.table, &slug]), "{slug}");
            assert!(id >= super::FIRST_WIKI_ONLY_ROW_ID, "{slug}: {id}");
        }
    }
}
