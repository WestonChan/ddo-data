use super::*;

#[derive(serde::Deserialize)]
pub(super) struct XmlIdentityCatalog {
    pub(super) entity: Vec<XmlIdentity>,
}

#[derive(serde::Deserialize)]
pub(super) struct XmlIdentity {
    pub(super) table: String,
    pub(super) upstream_id: i64,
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

pub(super) struct XmlEntityName<'a> {
    pub(super) upstream_id: Option<i64>,
    pub(super) name: &'a str,
    pub(super) description: Option<&'a str>,
}

pub(super) fn matching_xml_identity<'a, T>(
    candidates: impl IntoIterator<Item = (T, &'a XmlIdentity, XmlEntityName<'a>)>,
) -> Option<T> {
    let mut best_match = None;
    let mut best_rank = 0;
    let mut match_count = 0;
    for (candidate, identity, entity) in candidates {
        if identity.name != entity.name {
            continue;
        }
        let rank = if Some(identity.upstream_id) == entity.upstream_id {
            2
        } else if identity.description.as_deref().is_none_or(|description| Some(description) == entity.description) {
            1
        } else {
            continue;
        };
        if rank > best_rank {
            best_match = Some(candidate);
            best_rank = rank;
            match_count = 1;
        } else if rank == best_rank {
            match_count += 1;
        }
    }
    if match_count == 1 {
        best_match
    } else {
        None
    }
}

pub(crate) fn xml_entity_slug(table: &str, upstream_id: Option<i64>, name: &str, description: Option<&str>) -> String {
    let identity = matching_xml_identity(
        xml_identities()
            .entity
            .iter()
            .filter(|identity| identity.table == table)
            .map(|identity| (identity, identity, XmlEntityName { upstream_id, name, description })),
    );
    let base = if table == "augments" { augment_name_slug(name) } else { slug(name) };
    identity
        .and_then(|identity| identity.variant.as_ref())
        .map_or(base.clone(), |variant| format!("{base}-{}", slug(variant)))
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

pub(crate) fn store_xml_annotations(db: &Connection) -> Result<()> {
    let metadata = annotations::EntityAnnotations::from_xml_inputs(db)?;
    metadata.store(db)?;
    annotations::store_xml_pack_exceptions(db)
}

pub(crate) fn assign_xml_entity_slugs(db: &Connection) -> Result<()> {
    let metadata = annotations::EntityAnnotations::from_xml_inputs(db)?;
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
        let base = if table == "augments" { augment_name_slug(&name) } else { slug(&name) };
        let identity = annotation.variant.as_ref().map_or(base.clone(), |variant| format!("{base}-{}", slug(variant)));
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
    use super::{matching_xml_identity, xml_identities, XmlEntityName};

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
        let identity = xml_identities().entity.iter().find(|identity| identity.name == "Dhovras' Armlet").unwrap();
        let candidates = [90001, 90002];
        let matching = |ids: &[i64]| {
            matching_xml_identity(ids.iter().map(|id| {
                (*id, identity, XmlEntityName { upstream_id: Some(*id), name: &identity.name, description: None })
            }))
        };
        assert_eq!(matching(&candidates), None);
        assert_eq!(matching(&[]), None);
        assert_eq!(matching(&candidates[..1]), Some(90001));
        assert_eq!(matching(&[90001, identity.upstream_id]), Some(identity.upstream_id));
    }

    #[test]
    fn shifted_identity_honors_description_and_case() {
        let identity = xml_identities().entity.iter().find(|identity| identity.description.is_some()).unwrap();
        for description in [None, Some("another description")] {
            assert!(matching_xml_identity([(
                1,
                identity,
                XmlEntityName { upstream_id: None, name: &identity.name, description }
            )])
            .is_none());
        }
        assert_eq!(
            matching_xml_identity([(
                1,
                identity,
                XmlEntityName { upstream_id: None, name: &identity.name, description: identity.description.as_deref() }
            )]),
            Some(1)
        );
        let identity = xml_identities().entity.iter().find(|identity| identity.name == "Feat: Elusive Target").unwrap();
        assert!(matching_xml_identity([(
            1,
            identity,
            XmlEntityName { upstream_id: Some(identity.upstream_id), name: "Feat: Elusive target", description: None }
        )])
        .is_none());
        assert_eq!(
            super::xml_entity_slug("effects", Some(90001), "Feat: Elusive Target", None),
            "feat-elusive-target-2"
        );
    }

    #[test]
    fn overlay_identity_uses_catalog_slugs_including_variants() {
        for identity in &xml_identities().entity {
            let slug = super::xml_entity_slug(
                &identity.table,
                Some(identity.upstream_id),
                &identity.name,
                identity.description.as_deref(),
            );
            let id = super::xml_overlay_id(&identity.table, &slug).unwrap();
            assert_eq!(id, super::super::ids::stable_hash(&[&identity.table, &slug]), "{slug}");
            assert!(id >= super::FIRST_WIKI_ONLY_ROW_ID, "{slug}: {id}");
        }
    }
}
