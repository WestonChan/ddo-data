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

pub(crate) fn reject_invalid_xml_identity_catalog() -> Result<()> {
    let problems = xml_identity_catalog_problems(xml_identities());
    ensure!(problems.is_empty(), "{}", xml_identity_problem_message(&problems));
    Ok(())
}

fn xml_identity_catalog_problems(catalog: &XmlIdentityCatalog) -> Vec<String> {
    let mut entries_by_claim = BTreeMap::<_, Vec<_>>::new();
    let mut entries_by_table_and_upstream_id = BTreeMap::<_, Vec<_>>::new();
    for entry in &catalog.entity {
        entries_by_claim
            .entry((entry.table.as_str(), entry.name.as_str(), entry.description.as_deref()))
            .or_default()
            .push(entry);
        entries_by_table_and_upstream_id.entry((entry.table.as_str(), entry.upstream_id)).or_default().push(entry);
    }
    let mut problems = Vec::new();
    for ((table, name, description), mut entries) in entries_by_claim {
        entries.sort_by_key(|entry| entry.upstream_id);
        if matches!(table, "feats" | "augments") && description.is_some() {
            for entry in
                entries.iter().filter(|entry| entry.variant.as_deref().is_none_or(|variant| slug(variant).is_empty()))
            {
                problems.push(format!(
                    "{table}: {name:?} in {XML_IDENTITY_CATALOG_PATH}: described entry {} has no variant. Give it a variant.",
                    identity_entry_diagnostics(&[entry])
                ));
            }
        }
        let mut entries_by_slug = BTreeMap::<_, Vec<_>>::new();
        for entry in entries {
            entries_by_slug.entry(identity_slug(table, name, entry.variant.as_deref())).or_default().push(entry);
        }
        for (shared_slug, sharing) in entries_by_slug {
            if sharing.len() < 2 {
                continue;
            }
            problems.push(format!(
                "{table}: {name:?} in {XML_IDENTITY_CATALOG_PATH}: entries [{}] share description {description:?} and slug {shared_slug:?}. Give each entry its own variant.",
                identity_entry_diagnostics(&sharing)
            ));
        }
    }
    for ((table, upstream_id), entries) in entries_by_table_and_upstream_id {
        if entries.len() < 2 {
            continue;
        }
        let entries_sharing_table_and_upstream_id = entries
            .iter()
            .map(|entry| format!("name {:?} {}", entry.name, identity_entry_diagnostics(&[entry])))
            .collect::<Vec<_>>()
            .join(", ");
        problems.push(format!(
            "{table}: in {XML_IDENTITY_CATALOG_PATH}: entries [{entries_sharing_table_and_upstream_id}] share upstream_id {upstream_id}. Give each entry its own upstream_id, using the next number above this table's largest."
        ));
    }
    problems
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

const PROVISIONAL_XML_SLUG_MARKER: &str = ":provisional:";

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

    pub(crate) fn next_slug(&self, table: &str, name: &str, description: Option<&str>) -> String {
        self.next_slug_from_catalog(xml_identities(), table, name, description)
    }

    fn next_slug_from_catalog(
        &self,
        catalog: &XmlIdentityCatalog,
        table: &str,
        name: &str,
        description: Option<&str>,
    ) -> String {
        let claiming = claiming_xml_identities(catalog, table, name, description);
        let preceding: Vec<_> = self
            .rows_by_table
            .get(table)
            .into_iter()
            .flat_map(|rows| rows.values())
            .filter(|row| row.name == name)
            .collect();
        let base = identity_slug(table, name, None);
        let provisional = || format!("{base}{PROVISIONAL_XML_SLUG_MARKER}{}", preceding.len() + 1);
        let mut claim_counts = BTreeMap::new();
        let mut claimed_slugs = BTreeSet::new();
        let mut unclaimed_count = 0_usize;
        for row in &preceding {
            let entries = claiming_xml_identities(catalog, table, name, row.description.as_deref());
            if let Some(first) = entries.first() {
                let count = claim_counts.entry(first.description.as_deref()).or_insert(0);
                if let Some(entry) = entries.get(*count) {
                    claimed_slugs.insert(identity_slug(table, name, entry.variant.as_deref()));
                }
                *count += 1;
            } else {
                unclaimed_count += 1;
            }
        }
        if let Some(first) = claiming.first() {
            let claim_count = claim_counts.get(&first.description.as_deref()).copied().unwrap_or(0);
            return claiming
                .get(claim_count)
                .map(|entry| identity_slug(table, name, entry.variant.as_deref()))
                .filter(|identity| !claimed_slugs.contains(identity))
                .unwrap_or_else(provisional);
        }
        if table == "feats"
            && unclaimed_count > 0
            && catalog.entity.iter().any(|entry| entry.table == table && entry.name == name)
        {
            return provisional();
        }
        base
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

pub(super) fn xml_identity_problem_message(problems: &[String]) -> String {
    let messages = problems.join("\n");
    if problems.len() > 1 {
        format!("{} XML identity problems:\n{messages}", problems.len())
    } else {
        messages
    }
}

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

fn identity_count_message(
    table: &str,
    name: &str,
    entries: &[&XmlIdentity],
    rows: &[String],
    unclaimed: &[String],
) -> String {
    let (row_noun, sharing_verb) = if rows.len() == 1 { ("row", "shares") } else { ("rows", "share") };
    let entry_noun = if entries.len() == 1 { "entry" } else { "entries" };
    let unclaimed_clause = if unclaimed.is_empty() {
        String::new()
    } else {
        format!(" Unclaimed rows of this name: [{}].", unclaimed.join(", "))
    };
    format!("{table}: {} {row_noun} named {name:?} {sharing_verb} description {:?} ({}) but {XML_IDENTITY_CATALOG_PATH} holds {} {entry_noun} for them ({}).{unclaimed_clause} See docs/update-from-maetrim.md for what to do.",
        rows.len(), entries[0].description, rows.join(", "), entries.len(), identity_entry_diagnostics(entries))
}

pub(super) fn xml_identity_pairs<'a>(
    catalog: &'a XmlIdentityCatalog,
    table: &str,
    rows: &[XmlIdentityInput],
) -> Result<Vec<(i64, &'a XmlIdentity)>, Vec<String>> {
    let pairing = xml_identity_pairing(catalog, table, rows);
    if pairing.problems.is_empty() {
        Ok(pairing.pairs)
    } else {
        Err(pairing.problems)
    }
}

struct XmlIdentityPairing<'a> {
    pairs: Vec<(i64, &'a XmlIdentity)>,
    problems: Vec<String>,
}

fn xml_identity_pairing<'a>(
    catalog: &'a XmlIdentityCatalog,
    table: &str,
    rows: &[XmlIdentityInput],
) -> XmlIdentityPairing<'a> {
    let mut entries_by_name = BTreeMap::<&str, Vec<&XmlIdentity>>::new();
    for entry in catalog.entity.iter().filter(|entry| entry.table == table) {
        entries_by_name.entry(&entry.name).or_default().push(entry);
    }
    let mut pairs = Vec::new();
    let mut problems = Vec::new();
    for (name, entries) in entries_by_name {
        let mut named_pairs = Vec::new();
        let mut rows_by_claim = BTreeMap::<Option<&str>, Vec<&XmlIdentityInput>>::new();
        let mut unclaimed = Vec::new();
        let mut named_rows: Vec<_> = rows.iter().filter(|row| row.name == name).collect();
        named_rows.sort_by_key(|row| row.id);
        for row in named_rows {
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
            let claimed = rows_by_claim.remove(&description).unwrap_or_default();
            if claimed.is_empty() {
                unused.extend(claiming);
                continue;
            }
            if claimed.len() != claiming.len() {
                problems.push(identity_count_message(
                    table,
                    name,
                    &claiming,
                    &claimed.iter().map(|row| row.diagnostic()).collect::<Vec<_>>(),
                    &unclaimed,
                ));
                continue;
            }
            named_pairs.extend(claimed.into_iter().zip(claiming));
        }
        if !unused.is_empty() && !unclaimed.is_empty() {
            problems.push(format!(
            "{table}: {name:?} in {XML_IDENTITY_CATALOG_PATH}: entries without rows [{}]; rows without entries [{}]. Add an entry for each unclaimed row and keep the old entry for every run of this import. If it is the same row with new text, give the new entry the old entry's variant, removed and citation rows. If he replaced the row with a different one, give it a new variant. docs/update-from-maetrim.md says when the old entry is deleted.",
            identity_entry_diagnostics(&unused), unclaimed.join(", ")));
        }
        let mut pairs_by_slug = BTreeMap::<_, Vec<_>>::new();
        for &(row, entry) in &named_pairs {
            pairs_by_slug.entry(identity_slug(table, name, entry.variant.as_deref())).or_default().push((row, entry));
        }
        for (identity, mut sharing) in pairs_by_slug {
            if sharing.len() < 2 {
                continue;
            }
            sharing.sort_by_key(|(row, _)| row.id);
            let entries_with_rows = sharing
                .iter()
                .map(|&(row, entry)| format!("{} with {}", identity_entry_diagnostics(&[entry]), row.diagnostic()))
                .collect::<Vec<_>>()
                .join(", ");
            problems.push(format!(
                "{table}: {name:?} in {XML_IDENTITY_CATALOG_PATH}: entries with rows [{entries_with_rows}] share slug {identity:?}. Keep that variant on the entry whose description his previous files hold, and give each other entry listed a variant no entry of this name has; its row then arrives as an addition. See docs/update-from-maetrim.md for what to do."
            ));
        }
        pairs.extend(named_pairs.into_iter().map(|(row, entry)| (row.id, entry)));
    }
    XmlIdentityPairing { pairs, problems }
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

pub(crate) fn store_xml_annotations(db: &Connection, metadata: &annotations::EntityAnnotations) -> Result<()> {
    metadata.store(db)?;
    annotations::store_xml_pack_exceptions(db)
}

pub(crate) fn assign_xml_entity_slugs(db: &Connection, metadata: &annotations::EntityAnnotations) -> Result<()> {
    let qualified_rows: BTreeSet<_> = metadata
        .entities
        .iter()
        .filter(|(_, annotation)| annotation.variant.is_some())
        .map(|(key, _)| key.clone())
        .collect();
    for (key, annotation) in &metadata.entities {
        if annotation.variant.is_none() {
            continue;
        }
        let (table, id) = key.split_once('/').context("XML identity annotation has no table and id")?;
        if !NAMED_ENTITY_TABLES.contains(&table) {
            continue;
        }
        let id = id.parse::<i64>()?;
        let (name, previous_slug): (String, String) =
            db.query_row(&format!("SELECT name, slug FROM {table} WHERE id = ?1"), [id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        if !may_hold_provisional_xml_slug(table, id, metadata) {
            reject_provisional_xml_slug(table, id, &previous_slug)?;
        }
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
                if !may_hold_provisional_xml_slug("augments", id, metadata) {
                    reject_provisional_xml_slug("augments", id, &previous_slug)?;
                }
                db.execute(
                    "UPDATE augments SET slug = ?1, variant = ?2 WHERE id = ?3",
                    rusqlite::params![identity, variant, id],
                )?;
                occupied_slugs.insert(identity);
            }
            continue;
        }
        let name_column = if *table == "augment_slot_types" { "label" } else { "name" };
        let mut statement = db.prepare(&format!("SELECT id, {name_column}, slug FROM {table}"))?;
        let rows = statement
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, name, previous_slug) in rows {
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
            if !may_hold_provisional_xml_slug(table, id, metadata) {
                reject_provisional_xml_slug(table, id, &previous_slug)?;
            }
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
    reject_provisional_xml_slugs(db)?;
    insert_entity_identities(db)
}

fn may_hold_provisional_xml_slug(table: &str, id: i64, metadata: &annotations::EntityAnnotations) -> bool {
    table == "augments" && metadata.entity(table, id).is_some()
}

fn reject_provisional_xml_slug(table: &str, id: i64, slug: &str) -> Result<()> {
    ensure!(
        !slug.contains(PROVISIONAL_XML_SLUG_MARKER),
        "{table}: row {id} retains provisional XML slug {slug:?}; fix the code that writes the row"
    );
    Ok(())
}

fn reject_provisional_xml_slugs(db: &Connection) -> Result<()> {
    for table in table_names(db)? {
        if !table_columns(db, &table)?.iter().any(|column| column == "slug") {
            continue;
        }
        let provisional: Option<(i64, String)> = db
            .query_row(
                &format!("SELECT rowid, slug FROM \"{table}\" WHERE instr(slug, ?1) > 0 ORDER BY rowid LIMIT 1"),
                [PROVISIONAL_XML_SLUG_MARKER],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((id, identity)) = provisional {
            reject_provisional_xml_slug(&table, id, &identity)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod overlay_identity_tests {
    use super::{claiming_xml_identities, xml_identities, xml_identity_pairs, XmlIdentityInput};

    fn xml_fixture_database() -> rusqlite::Connection {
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
        db
    }

    #[test]
    fn overlay_identity_provisional_slug_checks_exempt_placed_augments() {
        let mut db = xml_fixture_database();
        let metadata =
            super::annotations::EntityAnnotations::from_xml_inputs(&db, &super::XmlIdentityRows::default()).unwrap();
        {
            let savepoint = db.savepoint().unwrap();
            savepoint.execute("DELETE FROM entity_identity", []).unwrap();
            super::assign_xml_entity_slugs(&savepoint, &metadata).expect("an unmarked rerun must pass");
        }
        let earth: (i64, String) = db.query_row(
            "SELECT id, slug FROM augments WHERE name = '+5 Fortitude Save' AND variant = 'Earth:Opposition:Ethereal'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).unwrap();
        let unplaced = |table: &str| {
            let without_stances = if table == "feats" {
                "WHERE NOT EXISTS (SELECT 1 FROM stances WHERE owner_kind = 'feat' AND owner_id = entity.id)"
            } else {
                ""
            };
            db.prepare(&format!("SELECT id, slug FROM {table} entity {without_stances} ORDER BY id"))
                .unwrap()
                .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
                .into_iter()
                .find(|(id, _)| !metadata.entities.contains_key(&format!("{table}/{id}")))
                .unwrap()
        };
        let augment = unplaced("augments");
        let feat = unplaced("feats");
        let qualified_feat: (i64, String) = db
            .query_row(
                "SELECT id, slug FROM feats WHERE variant IS NOT NULL AND NOT EXISTS \
                 (SELECT 1 FROM stances WHERE owner_kind = 'feat' AND owner_id = feats.id) ORDER BY id LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(metadata.entity("feats", qualified_feat.0).unwrap().variant.is_some());
        let cases = [
            ("qualified", "augments", earth, false, true),
            ("qualified feat", "feats", qualified_feat, false, false),
            ("unplaced augment", "augments", augment.clone(), false, false),
            ("unplaced feat", "feats", feat.clone(), false, false),
            ("variantless augment", "augments", augment, true, true),
            ("variantless feat", "feats", feat, true, false),
        ];
        let mut failures = Vec::new();
        for (case, table, (id, slug), add_variantless_entry, allows_provisional_slug) in cases {
            let mut metadata =
                super::annotations::EntityAnnotations::from_xml_inputs(&db, &super::XmlIdentityRows::default())
                    .unwrap();
            if add_variantless_entry {
                let row = db
                    .query_row(&format!("SELECT name, description FROM {table} WHERE id = ?1"), [id], |row| {
                        Ok(XmlIdentityInput { id, name: row.get(0)?, description: row.get(1)? })
                    })
                    .unwrap();
                let name = row.name.clone();
                let document = toml::toml! {
                    [[entity]]
                    table = table
                    upstream_id = 1
                    name = name
                };
                let catalog: super::XmlIdentityCatalog = toml::from_str(&toml::to_string(&document).unwrap()).unwrap();
                let rows = [row];
                let pairs = xml_identity_pairs(&catalog, table, &rows).unwrap();
                assert_eq!(pairs.len(), 1);
                for (id, entry) in pairs {
                    metadata.entities.insert(
                        format!("{table}/{id}"),
                        super::annotations::EntityAnnotation {
                            expected_name: Some(entry.name.clone()),
                            expected_description: entry.description.clone(),
                            citation: entry.citation.clone(),
                            removed: entry.removed.clone(),
                            variant: entry.variant.clone(),
                            ..Default::default()
                        },
                    );
                }
            }
            let expected_slug = {
                let savepoint = db.savepoint().unwrap();
                savepoint.execute("DELETE FROM entity_identity", []).unwrap();
                super::assign_xml_entity_slugs(&savepoint, &metadata).expect("an unmarked rerun must pass");
                savepoint
                    .query_row(&format!("SELECT slug FROM {table} WHERE id = ?1"), [id], |row| row.get::<_, String>(0))
                    .unwrap()
            };
            if case == "qualified" {
                assert_eq!(expected_slug, "5-fortitude-save-earth-opposition-ethereal");
            }
            let savepoint = db.savepoint().unwrap();
            savepoint.execute("DELETE FROM entity_identity", []).unwrap();
            let provisional = format!("{slug}{}1", super::PROVISIONAL_XML_SLUG_MARKER);
            savepoint
                .execute(&format!("UPDATE {table} SET slug = ?1 WHERE id = ?2"), rusqlite::params![provisional, id])
                .unwrap();
            let outcome = super::assign_xml_entity_slugs(&savepoint, &metadata);
            if allows_provisional_slug {
                match outcome {
                    Ok(()) => {
                        let actual: String = savepoint
                            .query_row(&format!("SELECT slug FROM {table} WHERE id = ?1"), [id], |row| row.get(0))
                            .unwrap();
                        assert_eq!(actual, expected_slug, "{case}");
                    }
                    Err(error) => failures.push(format!("{case}: expected replacement; {error}")),
                }
            } else {
                let expected = format!(
                    "{table}: row {id} retains provisional XML slug {provisional:?}; fix the code that writes the row"
                );
                if outcome.as_ref().err().map(ToString::to_string).as_deref() != Some(&expected) {
                    failures.push(format!("{case}: expected {expected}; got {outcome:?}"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn overlay_identity_rejects_provisional_stance_slugs() {
        let db = xml_fixture_database();
        super::reject_provisional_xml_slugs(&db).unwrap();
        let (id, slug): (i64, String) = db
            .query_row("SELECT id, slug FROM stances WHERE owner_kind = 'feat' ORDER BY id LIMIT 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        let provisional = format!("{slug}{}1", super::PROVISIONAL_XML_SLUG_MARKER);
        db.execute("UPDATE stances SET slug = ?1 WHERE id = ?2", rusqlite::params![provisional, id]).unwrap();
        let error = super::reject_provisional_xml_slugs(&db).unwrap_err().to_string();
        for expected in ["stances", &format!("row {id}"), provisional.as_str(), "provisional XML slug"] {
            assert!(error.contains(expected), "missing {expected:?}: {error}");
        }
    }

    #[test]
    fn overlay_identity_rejects_ids_outside_their_provenance_range() {
        let mut db = xml_fixture_database();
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
        assert!(super::xml_identity_problem_message(&xml_identity_pairs(catalog, &entry.table, &rows).err().unwrap())
            .contains("2 rows"));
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
        for_each_identity_catalog(|catalog| {
            let tables: super::BTreeSet<_> = catalog.entity.iter().map(|entry| entry.table.as_str()).collect();
            for table in tables {
                assert!(xml_identity_pairs(catalog, table, &[]).unwrap().is_empty());
                let mut entries: Vec<_> = catalog.entity.iter().filter(|entry| entry.table == table).collect();
                entries.sort_by_key(|entry| entry.upstream_id);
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
                    let expected: Vec<_> = entries.iter().rev().copied().enumerate().collect();
                    assert_identity_pairs(catalog, table, &rows, &expected);
                }
            }
        });
    }

    #[test]
    fn overlay_identity_catalog_shape_accepts_embedded_and_settlement_entries() {
        for_each_identity_catalog(|catalog| {
            let problems = super::xml_identity_catalog_problems(catalog);
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        });
        for table in ["feats", "augments"] {
            let mut catalog: super::XmlIdentityCatalog =
                toml::from_str(include_str!("../../data/xml_identity.toml")).unwrap();
            let entry = catalog.entity.iter_mut().find(|entry| entry.table == table).unwrap();
            entry.description = None;
            entry.variant = None;
            let problems = super::xml_identity_catalog_problems(&catalog);
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        }
    }

    fn assert_catalog_shape_problem(
        catalog: &super::XmlIdentityCatalog,
        entries: &[&super::XmlIdentity],
        reason: &str,
    ) {
        let problems = super::xml_identity_catalog_problems(catalog);
        assert_eq!(
            problems.len(),
            1,
            "{} {:?}: expected {reason}; got {problems:?}",
            entries[0].table,
            entries[0].name
        );
        let problem = &problems[0];
        for expected in [entries[0].table.as_str(), entries[0].name.as_str(), super::XML_IDENTITY_CATALOG_PATH, reason]
        {
            assert!(problem.contains(expected), "missing {expected:?}: {problem}");
        }
        for entry in entries {
            for expected in [
                entry.name.clone(),
                format!("upstream_id {}", entry.upstream_id),
                format!("description {:?}", entry.description),
                format!("variant {:?}", entry.variant),
            ] {
                assert!(problem.contains(&expected), "missing {expected:?}: {problem}");
            }
        }
    }

    fn assert_described_catalog_entry_requires_variant(table: &str) {
        let mut catalog: super::XmlIdentityCatalog =
            toml::from_str(include_str!("../../data/xml_identity.toml")).unwrap();
        let index =
            catalog.entity.iter().position(|entry| entry.table == table && entry.description.is_some()).unwrap();
        for variant in [None, Some(""), Some("--"), Some("'")] {
            catalog.entity[index].variant = variant.map(str::to_owned);
            assert_catalog_shape_problem(&catalog, &[&catalog.entity[index]], "Give it a variant.");
        }
    }

    #[test]
    fn overlay_identity_catalog_shape_requires_feat_variants() {
        assert_described_catalog_entry_requires_variant("feats");
    }

    #[test]
    fn overlay_identity_catalog_shape_requires_augment_variants() {
        assert_described_catalog_entry_requires_variant("augments");
    }

    fn assert_repeated_catalog_variant_is_rejected(table: &str, has_description: bool) {
        let mut document: toml::Value = toml::from_str(include_str!("../../data/xml_identity.toml")).unwrap();
        let entries = document["entity"].as_array_mut().unwrap();
        let index = entries
            .iter()
            .position(|entry| {
                entry["table"].as_str() == Some(table) && entry.get("description").is_some() == has_description
            })
            .unwrap();
        let next_key = entries
            .iter()
            .filter(|entry| entry["table"].as_str() == Some(table))
            .map(|entry| entry["upstream_id"].as_integer().unwrap())
            .max()
            .unwrap()
            + 1;
        let mut copy = entries[index].clone();
        copy["upstream_id"] = toml::Value::Integer(next_key);
        entries.push(copy);
        let catalog: super::XmlIdentityCatalog = toml::from_str(&toml::to_string(&document).unwrap()).unwrap();
        assert_catalog_shape_problem(
            &catalog,
            &[&catalog.entity[index], catalog.entity.last().unwrap()],
            "Give each entry its own variant.",
        );
        if let Some(variant) = catalog.entity[index].variant.as_deref() {
            let differently_cased =
                if variant.to_uppercase() == variant { variant.to_lowercase() } else { variant.to_uppercase() };
            assert_ne!(differently_cased, variant);
            document["entity"].as_array_mut().unwrap().last_mut().unwrap()["variant"] =
                toml::Value::String(differently_cased);
            let catalog: super::XmlIdentityCatalog = toml::from_str(&toml::to_string(&document).unwrap()).unwrap();
            assert_catalog_shape_problem(
                &catalog,
                &[&catalog.entity[index], catalog.entity.last().unwrap()],
                "Give each entry its own variant.",
            );
            let entry = &catalog.entity[index];
            let slug = super::identity_slug(&entry.table, &entry.name, entry.variant.as_deref());
            assert!(super::xml_identity_catalog_problems(&catalog)[0].contains(&format!("and slug {slug:?}")));
        }
    }

    #[test]
    fn overlay_identity_catalog_shape_rejects_duplicate_claim_variants() {
        assert_repeated_catalog_variant_is_rejected("feats", true);
    }

    #[test]
    fn overlay_identity_catalog_shape_rejects_duplicate_name_only_variants() {
        assert_repeated_catalog_variant_is_rejected("items", false);
    }

    fn assert_repeated_catalog_key_is_rejected(table: &str, name: Option<&str>) {
        let mut catalog: super::XmlIdentityCatalog =
            toml::from_str(include_str!("../../data/xml_identity.toml")).unwrap();
        let first = catalog
            .entity
            .iter()
            .position(|entry| entry.table == table && name.is_none_or(|name| entry.name == name))
            .unwrap();
        let second = catalog
            .entity
            .iter()
            .enumerate()
            .position(|(index, entry)| {
                index != first
                    && entry.table == table
                    && name.map_or(entry.name != catalog.entity[first].name, |name| entry.name == name)
            })
            .unwrap();
        catalog.entity[second].upstream_id = catalog.entity[first].upstream_id;
        assert_catalog_shape_problem(
            &catalog,
            &[&catalog.entity[first], &catalog.entity[second]],
            "Give each entry its own upstream_id, using the next number above this table's largest.",
        );
        let shared_key = catalog.entity[first].upstream_id;
        assert!(super::xml_identity_catalog_problems(&catalog)[0].contains(&format!("share upstream_id {shared_key}.")));
    }

    #[test]
    fn overlay_identity_catalog_shape_rejects_repeated_keys_across_names() {
        assert_repeated_catalog_key_is_rejected("augments", None);
    }

    #[test]
    fn overlay_identity_catalog_shape_rejects_repeated_keys_within_a_claim() {
        assert_repeated_catalog_key_is_rejected("feats", Some("Eschew Materials"));
    }

    #[test]
    fn overlay_identity_described_entries_have_recording_writers() {
        for_each_identity_catalog(|catalog| {
            let written = super::XmlIdentityRows::default();
            let unrecorded: Vec<_> = catalog
                .entity
                .iter()
                .filter(|entry| {
                    entry.description.is_some() && !written.rows_by_table.contains_key(entry.table.as_str())
                })
                .map(|entry| format!("{} {:?}", entry.table, entry.name))
                .collect();
            assert!(unrecorded.is_empty(), "described entries without recording writers: {unrecorded:?}");
        });
    }

    fn catalog_row_problems(db: &rusqlite::Connection, catalog: &super::XmlIdentityCatalog) -> Vec<String> {
        let mut entries_by_table = super::BTreeMap::<_, Vec<_>>::new();
        for entry in &catalog.entity {
            entries_by_table.entry(entry.table.as_str()).or_default().push(entry);
        }
        let mut problems = Vec::new();
        for (table, entries) in entries_by_table {
            let columns = super::table_columns(db, table).unwrap();
            let description = if columns.iter().any(|column| column == "description") { "description" } else { "NULL" };
            let provenance = if columns.iter().any(|column| column == "provenance") { "provenance" } else { "NULL" };
            let mut statement =
                db.prepare(&format!("SELECT slug, name, variant, {description}, {provenance} FROM {table}")).unwrap();
            let mut rows_by_slug = super::BTreeMap::<String, Vec<_>>::new();
            for row in statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                })
                .unwrap()
            {
                let (slug, name, variant, description, provenance) = row.unwrap();
                rows_by_slug.entry(slug).or_default().push((name, variant, description, provenance));
            }
            for entry in entries {
                let entry_slug = super::identity_slug(table, &entry.name, entry.variant.as_deref());
                let rows = rows_by_slug.get(&entry_slug).map_or(&[][..], Vec::as_slice);
                let entry_label = format!("{table} {:?} upstream_id {}", entry.name, entry.upstream_id);
                let [(name, variant, description, provenance)] = rows else {
                    problems.push(format!(
                        "{entry_label}: slug {entry_slug:?} resolves to {} rows; expected exactly one",
                        rows.len()
                    ));
                    continue;
                };
                if name != &entry.name {
                    problems.push(format!("{entry_label}: row name {name:?} differs from the entry's name"));
                }
                if variant != &entry.variant {
                    problems.push(format!(
                        "{entry_label}: row variant {variant:?} differs from the entry's variant {:?}",
                        entry.variant
                    ));
                }
                if provenance.as_deref() == Some("wiki") && description != &entry.description {
                    problems.push(format!(
                        "{entry_label}: entry description {:?} differs from our file's description {description:?}",
                        entry.description
                    ));
                }
            }
        }
        problems
    }

    #[test]
    fn overlay_identity_catalog_matches_data_rows() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(&root, &mut db).unwrap();
        for_each_identity_catalog(|catalog| {
            let problems = catalog_row_problems(&db, catalog);
            assert!(problems.is_empty(), "catalogue entries do not match data/:\n{}", problems.join("\n"));
        });
        let assert_problem = |catalog: &super::XmlIdentityCatalog, entry: &super::XmlIdentity, reason: &str| {
            let problems = catalog_row_problems(&db, catalog);
            assert_eq!(problems.len(), 1, "{problems:?}");
            for expected in
                [entry.table.as_str(), entry.name.as_str(), &format!("upstream_id {}", entry.upstream_id), reason]
            {
                assert!(problems[0].contains(expected), "missing {expected:?}: {problems:?}");
            }
        };
        for (field, replacement, reason) in [
            ("description", Some("Revised wiki description"), "differs from our file's description"),
            ("description", None, "differs from our file's description"),
            ("variant", Some("unresolved-test-variant"), "resolves to 0 rows"),
            ("variant", Some("NAMED"), "differs from the entry's variant"),
            ("name", Some("ESSENCE OF THE CHAMPION OF THE TWINS"), "differs from the entry's name"),
        ] {
            let mut catalog: super::XmlIdentityCatalog =
                toml::from_str(include_str!("../../data/xml_identity.toml")).unwrap();
            let index = catalog
                .entity
                .iter()
                .position(|entry| {
                    entry.table == "augments"
                        && entry.name == "Essence of the Champion of the Twins"
                        && entry.variant.as_deref() == Some("named")
                })
                .unwrap();
            let entry = &mut catalog.entity[index];
            match field {
                "description" => entry.description = replacement.map(str::to_owned),
                "variant" => entry.variant = replacement.map(str::to_owned),
                "name" => entry.name = replacement.unwrap().into(),
                _ => unreachable!(),
            }
            assert_problem(&catalog, &catalog.entity[index], reason);
        }
        let mut replacement = settlement_catalog(include_str!("../../data/xml_identity.toml"));
        let index = replacement
            .entity
            .iter()
            .position(|entry| {
                entry.table == "items"
                    && !xml_identities()
                        .entity
                        .iter()
                        .any(|existing| existing.table == entry.table && existing.upstream_id == entry.upstream_id)
            })
            .unwrap();
        replacement.entity[index].variant = Some("replacement-test-variant".into());
        assert_problem(&replacement, &replacement.entity[index], "resolves to 0 rows");
    }

    fn identity_claims<'a>(entries: &[&'a super::XmlIdentity]) -> Vec<Vec<&'a super::XmlIdentity>> {
        let mut claims = super::BTreeMap::<_, Vec<_>>::new();
        for entry in entries {
            claims.entry(entry.description.as_deref()).or_default().push(*entry);
        }
        claims
            .into_values()
            .map(|mut entries| {
                entries.sort_by_key(|entry| entry.upstream_id);
                entries
            })
            .collect()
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
        let pairing = super::xml_identity_pairing(catalog, table, rows);
        assert_paired_identities(table, rows, &pairing.pairs, expected);
        assert_shared_slug_problems(table, rows, expected, &pairing.problems);
    }

    fn assert_paired_identities(
        table: &str,
        rows: &[XmlIdentityInput],
        pairs: &[(i64, &super::XmlIdentity)],
        expected: &[(usize, &super::XmlIdentity)],
    ) {
        assert_eq!(pairs.len(), expected.len(), "{table} {}", rows.first().map_or("", |row| row.name.as_str()));
        for (index, entry) in expected {
            let paired = pairs.iter().find(|(id, _)| *id == rows[*index].id).unwrap().1;
            assert!(std::ptr::eq(paired, *entry), "{table} {} row {}", entry.name, rows[*index].id);
        }
    }

    fn assert_shared_slug_problems(
        table: &str,
        rows: &[XmlIdentityInput],
        pairs: &[(usize, &super::XmlIdentity)],
        problems: &[String],
    ) {
        let mut groups = super::BTreeMap::<_, Vec<_>>::new();
        for &(index, entry) in pairs {
            let identity = super::identity_slug(table, &entry.name, entry.variant.as_deref());
            groups.entry((entry.name.as_str(), identity)).or_default().push((index, entry));
        }
        let shared: Vec<_> = groups.into_iter().filter(|(_, pairs)| pairs.len() > 1).collect();
        assert_eq!(problems.len(), shared.len(), "{problems:?}");
        for (problem, ((name, identity), pairs)) in problems.iter().zip(shared) {
            assert!(problem.starts_with(&format!("{table}: {name:?}")), "{problem}");
            assert!(problem.contains(super::XML_IDENTITY_CATALOG_PATH), "{problem}");
            assert!(problem.contains(&format!("share slug {identity:?}")), "{problem}");
            assert_eq!(problem.lines().count(), 1, "{problem}");
            for (index, entry) in pairs {
                let paired = format!(
                    "upstream_id {} variant {:?} (description {:?}) with {}",
                    entry.upstream_id,
                    entry.variant,
                    entry.description,
                    rows[index].diagnostic()
                );
                assert!(problem.contains(&paired), "missing {paired:?}: {problem}");
            }
        }
    }

    fn identity_claim_problem(
        catalog: &super::XmlIdentityCatalog,
        table: &str,
        rows: &[XmlIdentityInput],
        entries: &[&super::XmlIdentity],
        problem_rows: &[usize],
        expected: &str,
        paired: &[(usize, &super::XmlIdentity)],
    ) -> String {
        let pairing = super::xml_identity_pairing(catalog, table, rows);
        assert_paired_identities(table, rows, &pairing.pairs, paired);
        let (error, shared) = pairing.problems.split_first().expect("identity must stop");
        assert_shared_slug_problems(table, rows, paired, shared);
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
        for index in problem_rows {
            assert!(error.contains(&rows[*index].diagnostic()), "{error}");
        }
        assert_eq!(error.lines().count(), 1, "{error}");
        if expected != "entries without rows" {
            let entry_noun = if entries.len() == 1 { "entry" } else { "entries" };
            assert!(error.contains(&format!("holds {} {entry_noun} for them", entries.len())), "{error}");
            assert!(!error.contains("Add an entry"), "{error}");
            assert!(error.ends_with("See docs/update-from-maetrim.md for what to do."), "{error}");
        } else {
            assert!(error.contains("Add an entry") && error.contains("keep the old entry"), "{error}");
        }
        error.clone()
    }

    fn revised_identity_description(entries: &[toml::Value], table: &str, name: &str) -> String {
        let mut description = format!("Revised upstream description for {name}");
        while entries.iter().any(|entry| {
            entry["table"].as_str() == Some(table)
                && entry["name"].as_str() == Some(name)
                && entry.get("description").and_then(toml::Value::as_str) == Some(description.as_str())
        }) {
            description.push_str(" again");
        }
        description
    }

    fn settlement_catalog(source: &str) -> super::XmlIdentityCatalog {
        let mut document: toml::Value = toml::from_str(source).unwrap();
        let entries = document["entity"].as_array_mut().unwrap();
        let selected_claims: Vec<_> = [
            ("augments", Some("Essence of The Masque"), Some("sapphire")),
            ("feats", Some("Eschew Materials"), None),
            ("items", None, None),
        ]
        .into_iter()
        .map(|(table, name, variant)| {
            entries
                .iter()
                .filter(|entry| {
                    entry["table"].as_str() == Some(table)
                        && entry.get("description").is_some()
                        && name.is_none_or(|name| entry["name"].as_str() == Some(name))
                        && variant
                            .is_none_or(|variant| entry.get("variant").and_then(toml::Value::as_str) == Some(variant))
                })
                .min_by_key(|entry| entry["upstream_id"].as_integer().unwrap())
                .unwrap()
                .clone()
        })
        .collect();
        let mut largest_keys = super::BTreeMap::<String, i64>::new();
        for entry in entries.iter() {
            let largest = largest_keys.entry(entry["table"].as_str().unwrap().into()).or_default();
            *largest = (*largest).max(entry["upstream_id"].as_integer().unwrap());
        }
        for selected in selected_claims {
            let mut additions: Vec<_> = entries
                .iter()
                .filter(|entry| {
                    entry["table"] == selected["table"]
                        && entry["name"] == selected["name"]
                        && entry.get("description") == selected.get("description")
                })
                .cloned()
                .collect();
            additions.sort_by_key(|entry| entry["upstream_id"].as_integer().unwrap());
            let description = revised_identity_description(
                entries,
                selected["table"].as_str().unwrap(),
                selected["name"].as_str().unwrap(),
            );
            for mut entry in additions {
                let key = largest_keys.get_mut(entry["table"].as_str().unwrap()).unwrap();
                *key += 1;
                entry["upstream_id"] = toml::Value::Integer(*key);
                entry["description"] = toml::Value::String(description.clone());
                entries.push(entry);
            }
        }
        toml::from_str(&toml::to_string(&document).unwrap()).unwrap()
    }

    fn for_each_identity_catalog(assertions: impl Fn(&super::XmlIdentityCatalog)) {
        assertions(xml_identities());
        assertions(&settlement_catalog(include_str!("../../data/xml_identity.toml")));
    }

    #[test]
    fn overlay_identity_settlement_can_follow_an_existing_transition() {
        let mut document: toml::Value = toml::from_str(include_str!("../../data/xml_identity.toml")).unwrap();
        let entries = document["entity"].as_array_mut().unwrap();
        let mut transition = entries
            .iter()
            .find(|entry| {
                entry["table"].as_str() == Some("augments")
                    && entry["name"].as_str() == Some("Essence of The Masque")
                    && entry["variant"].as_str() == Some("sapphire")
            })
            .unwrap()
            .clone();
        let largest_key = entries
            .iter()
            .filter(|entry| entry["table"].as_str() == Some("augments"))
            .map(|entry| entry["upstream_id"].as_integer().unwrap())
            .max()
            .unwrap();
        transition["upstream_id"] = toml::Value::Integer(largest_key + 1);
        transition["description"] =
            toml::Value::String(revised_identity_description(entries, "augments", "Essence of The Masque"));
        entries.push(transition);
        let previous_descriptions: super::BTreeSet<_> = entries
            .iter()
            .filter(|entry| {
                entry["table"].as_str() == Some("augments") && entry["name"].as_str() == Some("Essence of The Masque")
            })
            .map(|entry| entry["description"].as_str().unwrap().to_owned())
            .collect();
        let catalog = settlement_catalog(&toml::to_string(&document).unwrap());
        let descriptions: super::BTreeSet<_> = catalog
            .entity
            .iter()
            .filter(|entry| entry.table == "augments" && entry.name == "Essence of The Masque")
            .map(|entry| entry.description.as_deref().unwrap())
            .collect();
        assert_eq!(descriptions.len(), previous_descriptions.len() + 1);
        assert_catalog_name_contracts(&catalog);
    }

    #[test]
    fn overlay_identity_pairing_obeys_each_catalog_name_contract() {
        for_each_identity_catalog(assert_catalog_name_contracts);
    }

    fn assert_catalog_name_contracts(catalog: &super::XmlIdentityCatalog) {
        let mut entries_by_name = super::BTreeMap::<_, Vec<_>>::new();
        for entry in &catalog.entity {
            entries_by_name.entry((entry.table.as_str(), entry.name.as_str())).or_default().push(entry);
        }
        for ((table, name), entries) in entries_by_name {
            let claims = identity_claims(&entries);
            let revised = Some("Uncatalogued revised description");
            assert!(!entries.iter().any(|entry| entry.description.as_deref() == revised));
            assert_identity_pairs(catalog, table, &[], &[]);
            if entries.len() >= 2 {
                let mut key_order = entries.clone();
                key_order.sort_by_key(|entry| entry.upstream_id);
                let rows: Vec<_> = key_order
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| XmlIdentityInput {
                        id: key_order.get(index + 1).map_or(entry.upstream_id + 1, |next| next.upstream_id),
                        name: name.into(),
                        description: entry.description.clone(),
                    })
                    .collect();
                let expected_pairs: Vec<_> = key_order.iter().copied().enumerate().collect();
                assert_identity_pairs(catalog, table, &rows, &expected_pairs);
            }
            for are_claims_reversed in [false, true] {
                let mut ordered_claims = claims.clone();
                if are_claims_reversed {
                    ordered_claims.reverse();
                }
                let ordered_entries: Vec<_> = ordered_claims.into_iter().flatten().collect();
                let descriptions: Vec<_> = ordered_entries.iter().map(|entry| entry.description.as_deref()).collect();
                let expected_pairs: Vec<_> = ordered_entries.iter().copied().enumerate().collect();
                assert_identity_pairs(catalog, table, &identity_rows(name, &descriptions), &expected_pairs);
            }
            let all_entries: Vec<_> = claims.iter().flatten().copied().collect();
            let all_descriptions: Vec<_> = all_entries.iter().map(|entry| entry.description.as_deref()).collect();
            let has_name_only_claim = claims.iter().any(|claim| claim[0].description.is_none());
            if !has_name_only_claim {
                identity_claim_problem(
                    catalog,
                    table,
                    &identity_rows(name, &[revised]),
                    &entries,
                    &[0],
                    "entries without rows",
                    &[],
                );
                let mut descriptions = all_descriptions.clone();
                descriptions.push(revised);
                let expected_pairs: Vec<_> = all_entries.iter().copied().enumerate().collect();
                assert_identity_pairs(catalog, table, &identity_rows(name, &descriptions), &expected_pairs);
            }
            for claim in &claims {
                let description = claim[0].description.as_deref();
                let claim_count = claim.len();
                let expected_pairs: Vec<_> = claim.iter().copied().enumerate().collect();
                assert_identity_pairs(
                    catalog,
                    table,
                    &identity_rows(name, &vec![description; claim_count]),
                    &expected_pairs,
                );
                if claim_count >= 2 {
                    identity_claim_problem(
                        catalog,
                        table,
                        &identity_rows(name, &vec![description; claim_count - 1]),
                        claim,
                        &(0..claim_count - 1).collect::<Vec<_>>(),
                        &format!("{} row", claim_count - 1),
                        &[],
                    );
                }
                identity_claim_problem(
                    catalog,
                    table,
                    &identity_rows(name, &vec![description; claim_count + 1]),
                    claim,
                    &(0..claim_count + 1).collect::<Vec<_>>(),
                    &format!("{} rows", claim_count + 1),
                    &[],
                );
                if description.is_none() {
                    let mut mixed_descriptions = vec![description; claim_count + 1];
                    mixed_descriptions[claim_count] = revised;
                    identity_claim_problem(
                        catalog,
                        table,
                        &identity_rows(name, &mixed_descriptions),
                        claim,
                        &(0..claim_count + 1).collect::<Vec<_>>(),
                        &format!("{} rows", claim_count + 1),
                        &[],
                    );
                    assert_identity_pairs(
                        catalog,
                        table,
                        &identity_rows(name, &vec![revised; claim_count]),
                        &expected_pairs,
                    );
                }
                if has_name_only_claim {
                    continue;
                }
                let other_entries: Vec<_> =
                    all_entries.iter().filter(|entry| entry.description.as_deref() != description).copied().collect();
                let other_pairs: Vec<_> = other_entries.iter().copied().enumerate().collect();
                let other_descriptions: Vec<_> =
                    other_entries.iter().map(|entry| entry.description.as_deref()).collect();
                let mut revised_descriptions = other_descriptions.clone();
                revised_descriptions.extend(vec![revised; claim_count]);
                identity_claim_problem(
                    catalog,
                    table,
                    &identity_rows(name, &revised_descriptions),
                    claim,
                    &(other_descriptions.len()..revised_descriptions.len()).collect::<Vec<_>>(),
                    "entries without rows",
                    &other_pairs,
                );
                if claim_count >= 2 {
                    let mut short_claim_descriptions = other_descriptions.clone();
                    short_claim_descriptions.extend(vec![description; claim_count - 1]);
                    short_claim_descriptions.push(revised);
                    let error = identity_claim_problem(
                        catalog,
                        table,
                        &identity_rows(name, &short_claim_descriptions),
                        claim,
                        &(other_descriptions.len()..short_claim_descriptions.len()).collect::<Vec<_>>(),
                        &format!("{} row", claim_count - 1),
                        &other_pairs,
                    );
                    assert!(error.contains("Unclaimed rows of this name:"), "{error}");
                }
            }
        }
    }

    #[test]
    fn overlay_identity_reports_every_augment_problem() {
        assert_table_identity_problems("augments", ["+1 Exceptional Fortitude Save", "+5 Fortitude Save"]);
    }

    #[test]
    fn overlay_identity_reports_every_feat_problem() {
        assert_table_identity_problems("feats", ["Eschew Materials", "Lay on Hands"]);
    }

    fn assert_table_identity_problems(table: &str, names: [&str; 2]) {
        let catalog = xml_identities();
        let mut rows = Vec::new();
        let mut messages = Vec::new();
        for name in names {
            let entries: Vec<_> =
                catalog.entity.iter().filter(|entry| entry.table == table && entry.name == name).collect();
            let mut descriptions: Vec<_> = entries.iter().map(|entry| entry.description.as_deref()).collect();
            if name == "Eschew Materials" {
                descriptions.pop();
            } else {
                descriptions[0] = Some("Reworded upstream text");
            }
            let mut named_rows = identity_rows(name, &descriptions);
            for row in &mut named_rows {
                row.id += rows.len() as i64;
            }
            let message =
                super::xml_identity_problem_message(&xml_identity_pairs(catalog, table, &named_rows).err().unwrap());
            assert_eq!(message.lines().count(), 1, "{message}");
            messages.push(message);
            rows.extend(named_rows);
        }
        let error = super::xml_identity_problem_message(&xml_identity_pairs(catalog, table, &rows).err().unwrap());
        for message in &messages {
            assert!(error.contains(message), "missing {message:?}: {error}");
        }
        assert_eq!(error, format!("2 XML identity problems:\n{}", messages.join("\n")));
    }

    #[test]
    fn overlay_identity_reports_short_claim_before_unused_claims_of_the_same_name() {
        for_each_identity_catalog(|catalog| {
            let mut entries_by_name = super::BTreeMap::<_, Vec<_>>::new();
            for entry in &catalog.entity {
                entries_by_name.entry((entry.table.as_str(), entry.name.as_str())).or_default().push(entry);
            }
            for ((table, name), entries) in entries_by_name {
                let claims = identity_claims(&entries);
                if claims.len() < 2 || claims.iter().any(|claim| claim[0].description.is_none()) {
                    continue;
                }
                for claim in claims.iter().filter(|claim| claim.len() >= 2) {
                    let description = claim[0].description.as_deref();
                    let unused: Vec<_> =
                        entries.iter().copied().filter(|entry| entry.description.as_deref() != description).collect();
                    let mut descriptions = vec![description; claim.len() - 1];
                    descriptions.push(Some("Uncatalogued revised description"));
                    let rows = identity_rows(name, &descriptions);
                    let mut count_only = descriptions.clone();
                    count_only.extend(unused.iter().map(|entry| entry.description.as_deref()));
                    let count_message = identity_claim_problem(
                        catalog,
                        table,
                        &identity_rows(name, &count_only),
                        claim,
                        &(0..rows.len()).collect::<Vec<_>>(),
                        &format!("{} row", claim.len() - 1),
                        &unused
                            .iter()
                            .copied()
                            .enumerate()
                            .map(|(index, entry)| (rows.len() + index, entry))
                            .collect::<Vec<_>>(),
                    );
                    let mut unmatched_only = descriptions.clone();
                    unmatched_only.push(description);
                    let unmatched_message = identity_claim_problem(
                        catalog,
                        table,
                        &identity_rows(name, &unmatched_only),
                        &unused,
                        &[claim.len() - 1],
                        "entries without rows",
                        &claim
                            .iter()
                            .copied()
                            .enumerate()
                            .map(|(index, entry)| (if index == claim.len() - 1 { rows.len() } else { index }, entry))
                            .collect::<Vec<_>>(),
                    );
                    let error =
                        super::xml_identity_problem_message(&xml_identity_pairs(catalog, table, &rows).err().unwrap());
                    assert!(error.contains(&unmatched_message), "{error}");
                    assert_eq!(error, format!("2 XML identity problems:\n{count_message}\n{unmatched_message}"));
                }
            }
        });
    }

    #[test]
    fn overlay_identity_transition_slugs_reach_the_short_claim_problem() {
        let catalog = settlement_catalog(include_str!("../../data/xml_identity.toml"));
        let mut entries: Vec<_> =
            catalog.entity.iter().filter(|entry| entry.table == "feats" && entry.name == "Eschew Materials").collect();
        entries.sort_by_key(|entry| entry.upstream_id);
        let claims = identity_claims(&entries);
        let original = claims.iter().find(|claim| claim[0].description == entries[0].description).unwrap();
        let revised = claims.iter().find(|claim| claim[0].description == entries.last().unwrap().description).unwrap();
        for (full, short) in [(original, revised), (revised, original)] {
            let mut written = super::XmlIdentityRows::default();
            let mut slugs = super::BTreeSet::new();
            for (index, entry) in full.iter().chain(&short[..short.len() - 1]).enumerate() {
                let next = written.next_slug_from_catalog(&catalog, "feats", &entry.name, entry.description.as_deref());
                assert!(slugs.insert(next.clone()), "row {} repeats slug {next:?}", index + 1);
                written.record("feats", index as i64 + 1, &entry.name, entry.description.as_deref());
            }
            let rows: Vec<_> = written.rows_by_table["feats"].values().cloned().collect();
            identity_claim_problem(
                &catalog,
                "feats",
                &rows,
                short,
                &(full.len()..rows.len()).collect::<Vec<_>>(),
                &format!("{} row", short.len() - 1),
                &full.iter().copied().enumerate().collect::<Vec<_>>(),
            );
        }
    }

    #[test]
    fn overlay_identity_transition_rows_cannot_share_a_slug() {
        let catalog = settlement_catalog(include_str!("../../data/xml_identity.toml"));
        let mut entries: Vec<_> = catalog
            .entity
            .iter()
            .filter(|entry| {
                entry.table == "augments"
                    && entry.name == "Essence of The Masque"
                    && entry.variant.as_deref() == Some("sapphire")
            })
            .collect();
        entries.sort_by_key(|entry| entry.upstream_id);
        let endpoints = [entries[0], *entries.last().unwrap()];
        let rows = identity_rows(&endpoints[0].name, &endpoints.map(|entry| entry.description.as_deref()));
        let problems = xml_identity_pairs(&catalog, "augments", &rows).err().expect("shared slug must stop");
        assert_eq!(problems.len(), 1);
        let error = super::xml_identity_problem_message(&problems);
        for expected in [
            "augments",
            "Essence of The Masque",
            "essence-of-the-masque-sapphire",
            "share slug",
            "a variant no entry of this name has",
        ] {
            assert!(error.contains(expected), "missing {expected:?}: {error}");
        }
        for (entry, row) in endpoints.into_iter().zip(&rows) {
            let paired = format!(
                "upstream_id {} variant {:?} (description {:?}) with {}",
                entry.upstream_id,
                entry.variant,
                entry.description,
                row.diagnostic()
            );
            assert!(error.contains(&paired), "missing {paired:?}: {error}");
        }
        assert_eq!(error.lines().count(), 1);
    }

    #[test]
    fn overlay_identity_readdressing_returning_rows_serves_both_builds() {
        for (table, name, variant, returning_count) in [
            ("augments", "Essence of The Masque", Some("sapphire"), 1),
            ("feats", "Eschew Materials", None, 2),
            ("feats", "Eschew Materials", None, 1),
        ] {
            let mut catalog = settlement_catalog(include_str!("../../data/xml_identity.toml"));
            catalog.entity.retain(|entry| {
                entry.table == table
                    && entry.name == name
                    && variant.is_none_or(|variant| entry.variant.as_deref() == Some(variant))
            });
            catalog.entity.sort_by_key(|entry| entry.upstream_id);
            let old_description = catalog.entity.first().unwrap().description.clone();
            let new_description = catalog.entity.last().unwrap().description.clone();
            let returning_keys: super::BTreeSet<_> = catalog
                .entity
                .iter()
                .filter(|entry| entry.description == old_description)
                .take(returning_count)
                .map(|entry| entry.upstream_id)
                .collect();
            catalog
                .entity
                .retain(|entry| entry.description == new_description || returning_keys.contains(&entry.upstream_id));
            let previous_descriptions: Vec<_> = catalog
                .entity
                .iter()
                .filter(|entry| entry.description == new_description)
                .map(|entry| entry.description.clone())
                .collect();
            let mut both_descriptions = previous_descriptions.clone();
            both_descriptions.extend(vec![old_description.clone(); returning_count]);
            let mut variants: super::BTreeSet<_> = catalog.entity.iter().map(|entry| entry.variant.clone()).collect();
            for entry in catalog.entity.iter_mut().filter(|entry| entry.description == old_description) {
                let mut variant = format!("returning-{}", entry.upstream_id);
                while !variants.insert(Some(variant.clone())) {
                    variant.push_str("-returning");
                }
                entry.variant = Some(variant);
            }
            for descriptions in [previous_descriptions, both_descriptions] {
                for reversed in [false, true] {
                    let mut ordered = descriptions.clone();
                    if reversed {
                        ordered.reverse();
                    }
                    let rows = identity_rows(name, &ordered.iter().map(Option::as_deref).collect::<Vec<_>>());
                    let pairing = super::xml_identity_pairing(&catalog, table, &rows);
                    assert!(pairing.problems.is_empty(), "{:?}", pairing.problems);
                    assert_eq!(pairing.pairs.len(), rows.len(), "every row is paired: {table} {name:?}");
                    let mut written = super::XmlIdentityRows::default();
                    let mut slugs = super::BTreeSet::new();
                    for row in &rows {
                        let next = written.next_slug_from_catalog(&catalog, table, name, row.description.as_deref());
                        assert!(!next.contains(super::PROVISIONAL_XML_SLUG_MARKER), "{next}");
                        assert!(slugs.insert(next.clone()), "repeated slug {next:?}");
                        let entry = pairing.pairs.iter().find(|(id, _)| *id == row.id).unwrap().1;
                        assert_eq!(next, super::identity_slug(table, name, entry.variant.as_deref()));
                        written.record(table, row.id, name, row.description.as_deref());
                    }
                }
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
        identity_claim_problem(
            &catalog,
            "feats",
            &identity_rows("Transition", &[Some("Old description")]),
            &[&catalog.entity[0]],
            &[0],
            "entries without rows",
            &[],
        );
    }

    #[test]
    fn overlay_identity_uses_catalog_slugs_including_variants() {
        for_each_identity_catalog(|catalog| {
            for identity in &catalog.entity {
                let slug = super::identity_slug(&identity.table, &identity.name, identity.variant.as_deref());
                let id = super::xml_overlay_id(&identity.table, &slug).unwrap();
                assert_eq!(id, super::super::ids::stable_hash(&[&identity.table, &slug]), "{slug}");
                assert!(id >= super::FIRST_WIKI_ONLY_ROW_ID, "{slug}: {id}");
            }
        });
    }
}
