use crate::tree::{schemas, slug};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(super) const PARAMETERIZED_ENTITY_KINDS: &[(&str, &str)] = &[
    ("QuestChain", "quest_chains"),
    ("Saga", "sagas"),
    ("ItemMaterials", "item_materials"),
    ("Triggers", "triggers"),
    ("WeaponProficiencies", "weapon_proficiencies"),
];

struct NamedEntity {
    table: String,
    name: String,
    slug: String,
    path: PathBuf,
}

struct Reference {
    table: String,
    name: String,
    path: PathBuf,
    location: String,
    cost_owner: Option<(String, String)>,
    socket: Option<ReferringSocket<String>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::tree) struct ReferringSocket<Text> {
    pub(in crate::tree) label: Text,
    pub(in crate::tree) set_variant: Option<Text>,
}

struct DocumentContext<'a> {
    path: &'a Path,
    image_kind: Option<&'static str>,
    schema: &'a serde_json::Value,
    fallback: Option<&'a str>,
    cost_owner: Option<(&'a str, &'a str)>,
    socket: Option<ReferringSocket<&'a str>>,
}

impl DocumentContext<'_> {
    fn reference(&self, table: &str, name: &str, location: String) -> Reference {
        Reference {
            table: table.into(),
            name: name.into(),
            path: self.path.into(),
            location,
            cost_owner: self.cost_owner.map(|(table, name)| (table.into(), name.into())),
            socket: self.socket.map(|socket| ReferringSocket {
                label: socket.label.into(),
                set_variant: socket.set_variant.map(Into::into),
            }),
        }
    }
}

#[derive(Default)]
pub(in crate::tree) struct Catalog {
    image_records: Option<crate::tree::ImageRecords>,
    record_stack: Vec<String>,
    requested: Option<String>,
    record: Option<Option<toml::Value>>,
    entities: Vec<NamedEntity>,
    references: Vec<Reference>,
    errors: Vec<String>,
    unread_files: BTreeSet<PathBuf>,
}

fn singular_kind(table: &str) -> String {
    match table {
        "adventure_packs" => "pack".into(),
        "set_bonuses" => "set".into(),
        "bonus_types" => "bonus type".into(),
        "crafting_systems" => "crafting system".into(),
        "quest_chains" => "chain".into(),
        "classes" => "class".into(),
        "vendor_currencies" => "vendor currency".into(),
        "weapon_proficiencies" => "weapon proficiency".into(),
        _ => table.trim_end_matches('s').replace('_', " "),
    }
}

pub(in crate::tree) fn nearest_names<'a>(query: &str, names: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let query = query.to_lowercase();
    let mut names = names.into_iter().collect::<Vec<_>>();
    names.sort_by_cached_key(|name| (edit_distance(&query, &name.to_lowercase()), *name));
    names.truncate(5);
    names
}

fn edit_distance(left: &str, right: &str) -> usize {
    let right = right.chars().collect::<Vec<_>>();
    let mut previous = (0..=right.len()).collect::<Vec<_>>();
    for (row, left_character) in left.chars().enumerate() {
        let mut current = vec![row + 1; right.len() + 1];
        for (column, right_character) in right.iter().enumerate() {
            current[column + 1] = (current[column] + 1)
                .min(previous[column + 1] + 1)
                .min(previous[column] + usize::from(left_character != *right_character));
        }
        previous = current;
    }
    previous[right.len()]
}

fn definition<'a>(schema: &'a serde_json::Value, node: &'a serde_json::Value) -> &'a serde_json::Value {
    node["$ref"]
        .as_str()
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        .map_or(node, |name| &schema["$defs"][name])
}

impl Catalog {
    pub(crate) fn image_records(path: &Path, contents: &str) -> Result<crate::tree::ImageRecords> {
        let mut catalog = Self { image_records: Some(BTreeMap::new()), ..Self::default() };
        catalog.add_contents(path, schemas::file_kind(Path::new(""), path)?, contents)?;
        Ok(catalog.image_records.unwrap())
    }

    pub(crate) fn record(path: &Path, contents: &str, choice: &str) -> Result<String> {
        let mut catalog = Self { requested: Some(choice.to_owned()), ..Self::default() };
        catalog.add_contents(path, schemas::file_kind(Path::new(""), path)?, contents)?;
        match catalog.record.with_context(|| format!("no record for {choice} in {}", path.display()))? {
            Some(table) => Ok(toml::to_string_pretty(&table)?),
            None => Ok(contents.to_owned()),
        }
    }

    pub(in crate::tree) fn files(self) -> BTreeMap<String, PathBuf> {
        self.entities.into_iter().map(|entity| (format!("{}/{}", entity.table, entity.slug), entity.path)).collect()
    }
    pub(in crate::tree) fn extend(&mut self, other: Self) {
        self.entities.extend(other.entities);
        self.references.extend(other.references);
        self.errors.extend(other.errors);
        self.unread_files.extend(other.unread_files);
    }

    pub(in crate::tree) fn add_contents(&mut self, path: &Path, kind: &str, contents: &str) -> Result<()> {
        let document = toml::from_str(contents).with_context(|| format!("parsing {}", path.display()))?;
        let schema = schemas::file_schema(kind);
        let fallback =
            PARAMETERIZED_ENTITY_KINDS.iter().find_map(|(file_kind, table)| (*file_kind == kind).then_some(*table));
        let image_kind =
            self.image_records.as_ref().and_then(|_| crate::icons::icon_kind_for_data_path(path).map(|(_, kind)| kind));
        self.visit(
            &DocumentContext { path, schema, fallback, cost_owner: None, socket: None, image_kind },
            schema,
            &document,
            "",
            "",
        );
        Ok(())
    }

    fn visit(
        &mut self,
        context: &DocumentContext<'_>,
        node: &serde_json::Value,
        value: &toml::Value,
        location: &str,
        owner_slug: &str,
    ) {
        let DocumentContext { path, schema, fallback, cost_owner, .. } = *context;
        let node = definition(schema, node);
        if let Some(table) = node["x-reference-kind"].as_str() {
            if let Some(name) = value.as_str().filter(|name| Some(*name) != node["x-null-reference"].as_str()) {
                self.references.push(context.reference(table, name, location.into()));
            } else if let Some(names) = value.as_array() {
                for (index, name) in names.iter().enumerate() {
                    if let Some(name) = name.as_str() {
                        self.references.push(context.reference(table, name, format!("{location} {}", index + 1)));
                    }
                }
            }
        }
        if let Some(fields) = value.as_table() {
            if node["x-source-reference"].as_bool() == Some(true) {
                if let (Some(kind), Some(name)) =
                    (fields.get("kind").and_then(toml::Value::as_str), fields.get("name").and_then(toml::Value::as_str))
                {
                    if let Some(kind) =
                        ddo_model::enums::SourceKind::ALL.iter().copied().find(|candidate| candidate.as_str() == kind)
                    {
                        if let Some(table) = kind.entity_table() {
                            self.references.push(context.reference(table, name, location.into()));
                        }
                    } else {
                        self.errors.push(format!("{}: {location}: unknown source kind {kind:?}", path.display()));
                    }
                }
            }
            let table = node["x-table"].as_str().or(fallback);
            let cost_owner = if node["x-source-reference"].as_bool() == Some(true)
                && fields.get("kind").and_then(toml::Value::as_str) == Some("vendor")
            {
                fields.get("name").and_then(toml::Value::as_str).map(|name| ("vendors", name))
            } else if let Some(table) = table.filter(|table| matches!(*table, "crafting_systems" | "vendors")) {
                fields.get("name").and_then(toml::Value::as_str).map(|name| (table, name))
            } else {
                cost_owner
            };
            let field_text = |field: &str| fields.get(field).and_then(toml::Value::as_str);
            let socket = if table == Some("item_augment_slots") {
                field_text("slot").map(|label| ReferringSocket { label, set_variant: field_text("set_variant") })
            } else {
                context.socket
            };
            let depth = self.record_stack.len();
            let mut child_owner = owner_slug.to_string();
            if let Some(table) = table.filter(|table| {
                crate::tree::NAMED_ENTITY_TABLES.contains(table)
                    || matches!(*table, "effect_tier_groups" | "item_materials" | "triggers" | "weapon_proficiencies")
            }) {
                if let Some(name) = fields.get("name").or_else(|| fields.get("label")).and_then(toml::Value::as_str) {
                    let variant = fields.get("variant").and_then(toml::Value::as_str);
                    let identity = match table {
                        "enhancements" => crate::tree::qualified_slug(
                            fields.get("internal_name").and_then(toml::Value::as_str).unwrap_or(name),
                            variant,
                        ),
                        "enhancement_selections" | "stances" => ddo_model::identity::nested_slug(owner_slug, name),
                        "augment_slot_types" => slug(name),
                        "socket_option_sets" => crate::tree::socket_option_set_slug(
                            fields.get("label").and_then(toml::Value::as_str).unwrap_or_default(),
                            name,
                            variant,
                        ),
                        "augments" => {
                            let base = crate::tree::augment_name_slug(name);
                            variant.map_or(base.clone(), |variant| format!("{base}-{}", slug(variant)))
                        }
                        _ => crate::tree::qualified_slug(name, variant),
                    };
                    if let Some(requested) = &self.requested {
                        if requested == &format!("{table}/{identity}") {
                            self.record = Some((!location.is_empty()).then(|| value.clone()));
                        }
                    }
                    if self.image_records.is_some() {
                        self.record_stack.push(format!("{table}/{identity}"));
                    }
                    child_owner.clone_from(&identity);
                    self.entities.push(NamedEntity {
                        table: table.into(),
                        name: name.into(),
                        slug: identity,
                        path: path.into(),
                    });
                }
            }
            for (field, child) in fields {
                if let Some(property) = node["properties"].get(field) {
                    let child_location = if child.as_array().is_some_and(|rows| rows.iter().any(toml::Value::is_table))
                    {
                        if location.is_empty() {
                            format!("[[{field}]]")
                        } else {
                            format!("{location}: [[{field}]]")
                        }
                    } else if child.is_array() || location.is_empty() {
                        field.to_string()
                    } else {
                        location.to_string()
                    };
                    let image_kind = match (field.as_str(), context.image_kind) {
                        ("stance", _) => Some("stances"),
                        ("option", Some("items")) => Some("augments"),
                        _ => context.image_kind,
                    };
                    if let Some(images) = &mut self.image_records {
                        if let (Some(kind), Some(icon)) = (property["x-image-kind"].as_str(), child.as_str()) {
                            let kind = if kind.is_empty() { image_kind.unwrap_or_default() } else { kind };
                            images
                                .entry((kind.into(), icon.into()))
                                .or_default()
                                .extend(self.record_stack.iter().cloned());
                        }
                    }
                    let child_context = DocumentContext { cost_owner, socket, image_kind, ..*context };
                    self.visit(&child_context, property, child, &child_location, &child_owner);
                }
            }
            self.record_stack.truncate(depth);
        } else if let Some(rows) = value.as_array() {
            for (index, row) in rows.iter().enumerate() {
                if row.is_table() {
                    self.visit(context, &node["items"], row, &format!("{location} {}", index + 1), owner_slug);
                }
            }
        }
    }

    fn nearest<'a>(&'a self, query: &str, table: Option<&str>) -> Vec<&'a NamedEntity> {
        let query = query.to_lowercase();
        let mut ranked = self
            .entities
            .iter()
            .filter(|entity| table.is_none_or(|table| table.split('|').any(|kind| kind == entity.table)))
            .map(|entity| (edit_distance(&query, &entity.name.to_lowercase()), entity))
            .collect::<Vec<_>>();
        ranked.sort_by(|(first_distance, first), (second_distance, second)| {
            (first_distance, &first.name, &first.table, &first.path, &first.slug).cmp(&(
                second_distance,
                &second.name,
                &second.table,
                &second.path,
                &second.slug,
            ))
        });
        ranked.into_iter().map(|(_, entity)| entity).collect()
    }

    pub(in crate::tree) fn mark_unread(&mut self, path: &Path) {
        self.unread_files.insert(path.into());
    }

    fn repeated_entities(&self) -> impl Iterator<Item = (&NamedEntity, &NamedEntity)> {
        let mut first_by_slug = BTreeMap::new();
        self.entities
            .iter()
            .filter(|entity| crate::tree::NAMED_ENTITY_TABLES.contains(&entity.table.as_str()))
            .filter_map(move |entity| {
                let first = *first_by_slug.entry((&entity.table, &entity.slug)).or_insert(entity);
                (!std::ptr::eq(first, entity)).then_some((first, entity))
            })
    }

    pub(in crate::tree) fn duplicate_errors(&self) -> Vec<String> {
        self.repeated_entities()
            .map(|(first, repeated)| {
                let NamedEntity { table, slug, path, .. } = repeated;
                let other =
                    if first.path == *path { String::new() } else { format!(" (also in {})", first.path.display()) };
                format!("{}: duplicate {table} slug {slug:?}{other}", path.display())
            })
            .collect()
    }

    pub(in crate::tree) fn unsettled_names_and_slugs<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a str)> {
        let unread = self.entities.iter().filter(|entity| self.unread_files.contains(&entity.path));
        let repeated = self.repeated_entities().flat_map(|(first, repeated)| [first, repeated]);
        let unsettled = unread.chain(repeated).filter(move |entity| entity.table == table);
        unsettled.map(|entity| (entity.name.as_str(), entity.slug.as_str()))
    }

    pub(in crate::tree) fn reference_errors(&self) -> Result<Vec<String>> {
        let names =
            self.entities.iter().map(|entity| (entity.table.as_str(), entity.name.as_str())).collect::<BTreeSet<_>>();
        let mut errors = self.errors.clone();
        for reference in &self.references {
            if reference.table.split('|').any(|table| names.contains(&(table, reference.name.as_str()))) {
                continue;
            }
            let mut seen = BTreeSet::new();
            let nearest = self
                .nearest(&reference.name, Some(&reference.table))
                .into_iter()
                .filter(|entity| seen.insert(entity.name.as_str()))
                .take(3)
                .map(|entity| format!("{} ({})", entity.name, entity.path.display()))
                .collect::<Vec<_>>();
            let usages =
                self.references.iter().filter(|usage| usage.table == reference.table && usage.name == reference.name);
            let owner_paths = if reference.socket.is_some() {
                usages.filter(|usage| usage.socket == reference.socket).map(|usage| usage.path.clone()).collect()
            } else {
                usages
                    .filter_map(|usage| usage.cost_owner.as_ref())
                    .filter_map(|(table, name)| {
                        self.entities.iter().find(|entity| entity.table == *table && entity.name == *name)
                    })
                    .map(|entity| entity.path.clone())
                    .collect()
            };
            let expected = reference
                .table
                .split('|')
                .map(|table| {
                    crate::tree::layout::expected_reference_path(
                        table,
                        &reference.name,
                        &reference.path,
                        &owner_paths,
                        reference.socket.as_ref(),
                    )
                    .map(|path| path.display().to_string())
                })
                .collect::<Result<Vec<_>>>()?
                .join("\n  expected ");
            errors.push(format!(
                "{}: {}: unknown {} {:?}, expected {}; nearest: {}",
                reference.path.display(),
                reference.location,
                reference.table.split('|').map(singular_kind).collect::<Vec<_>>().join(" or "),
                reference.name,
                expected,
                nearest.join(", ")
            ));
        }
        Ok(errors)
    }
}

pub fn find(root: &Path, query: &str) -> Result<String> {
    let mut catalog = Catalog::default();
    for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
        let entry = entry?;
        if !entry.file_type().is_file()
            || entry.path().extension().is_none_or(|extension| extension != "toml")
            || schemas::in_generated_folder(entry.path().strip_prefix(root)?)
        {
            continue;
        }
        let contents = std::fs::read_to_string(entry.path())?;
        catalog.add_contents(entry.path().strip_prefix(root)?, schemas::file_kind(root, entry.path())?, &contents)?;
    }
    let query_lower = query.to_lowercase();
    let mut matches = catalog
        .entities
        .iter()
        .filter(|entity| entity.name.to_lowercase().contains(&query_lower) || entity.slug.contains(&query_lower))
        .collect::<Vec<_>>();
    if matches.is_empty() {
        matches = catalog.nearest(query, None).into_iter().take(5).collect();
    } else {
        matches.sort_by_key(|entity| (&entity.table, &entity.name, &entity.path, &entity.slug));
    }
    Ok(matches
        .into_iter()
        .map(|entity| format!("{}  {}  {}\n", singular_kind(&entity.table), entity.name, entity.path.display()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_name_of_every_reference_kind_has_an_expected_path() {
        fn collect_reference_kinds(node: &serde_json::Value, kinds: &mut BTreeSet<String>) {
            if let Some(tables) = node["x-reference-kind"].as_str() {
                kinds.extend(tables.split('|').map(String::from));
            }
            match node {
                serde_json::Value::Object(fields) => {
                    fields.values().for_each(|child| collect_reference_kinds(child, kinds))
                }
                serde_json::Value::Array(rows) => rows.iter().for_each(|child| collect_reference_kinds(child, kinds)),
                _ => {}
            }
        }
        let source_kinds = ddo_model::enums::SourceKind::ALL.iter().filter_map(|kind| kind.entity_table());
        let mut kinds = source_kinds.map(String::from).collect::<BTreeSet<_>>();
        for (kind, _) in schemas::FILE_KINDS {
            collect_reference_kinds(schemas::file_schema(kind), &mut kinds);
        }
        assert!(kinds.contains("socket_option_sets") && kinds.contains("items"), "{kinds:?}");
        let path = PathBuf::from("packs/test-pack/gear/test-item.toml");
        let socket = ReferringSocket { label: "Test label".to_string(), set_variant: Some("2".to_string()) };
        let missing = kinds
            .iter()
            .flat_map(|table| [(table, None), (table, Some(&socket))])
            .filter_map(|(table, socket)| {
                let owners = BTreeSet::from([path.clone()]);
                crate::tree::layout::expected_reference_path(table, "Test Name", &path, &owners, socket).err()
            })
            .map(|error| error.to_string())
            .collect::<Vec<_>>();
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    #[test]
    fn catalog_names_and_slugs_match_the_real_export() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(&fixtures.join("data"), &mut db).unwrap();
        let root = std::env::temp_dir().join(format!("ddo-catalog-test-{}", std::process::id()));
        crate::tree::export_database(&db, &root).unwrap();
        let mut catalog = Catalog::default();
        for entry in walkdir::WalkDir::new(&root).into_iter().map(Result::unwrap) {
            if entry.file_type().is_file()
                && entry.path().extension().is_some_and(|extension| extension == "toml")
                && !schemas::in_generated_folder(entry.path().strip_prefix(&root).unwrap())
            {
                catalog
                    .add_contents(
                        entry.path().strip_prefix(&root).unwrap(),
                        schemas::file_kind(&root, entry.path()).unwrap(),
                        &std::fs::read_to_string(entry.path()).unwrap(),
                    )
                    .unwrap();
            }
        }
        for table in crate::tree::NAMED_ENTITY_TABLES {
            let name = if *table == "augment_slot_types" { "label" } else { "name" };
            let mut select = db.prepare(&format!("SELECT {name}, slug FROM {table} WHERE slug IS NOT NULL")).unwrap();
            let expected = select
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<BTreeSet<_>>>()
                .unwrap();
            let actual = catalog
                .entities
                .iter()
                .filter(|entity| entity.table == *table)
                .map(|entity| (entity.name.clone(), entity.slug.clone()))
                .collect::<BTreeSet<_>>();
            assert_eq!(actual, expected, "{table}");
        }
        assert!(catalog.reference_errors().unwrap().is_empty());
        let mut broken = Catalog::default();
        for entry in walkdir::WalkDir::new(&root).into_iter().map(Result::unwrap) {
            if !entry.file_type().is_file()
                || entry.path().extension().is_none_or(|extension| extension != "toml")
                || schemas::in_generated_folder(entry.path().strip_prefix(&root).unwrap())
            {
                continue;
            }
            let relative = entry.path().strip_prefix(&root).unwrap();
            let mut contents = std::fs::read_to_string(entry.path()).unwrap();
            if relative == Path::new("characters/classes/dark-apostate.toml") {
                contents = contents.replace("feat = \"Heavy Armor Proficiency\"", "feat = \"Heavy Armor Proficienc\"");
            }
            if relative == Path::new("characters/classes/paladin.toml") {
                contents = contents.replace("spell = \"Resistance\"", "spell = \"Resistanc\"");
            }
            if relative.ends_with("gear/ethereal-great-crossbow.toml") {
                contents = contents.replace("ingredient = \"Ethereal Ingot\"", "ingredient = \"Ethereal Ingo\"");
            }
            broken.add_contents(relative, schemas::file_kind(&root, entry.path()).unwrap(), &contents).unwrap();
        }
        let errors = broken.reference_errors().unwrap().join("\n");
        for expected in [
            "unknown feat \"Heavy Armor Proficienc\", expected characters/feats/<category>.toml",
            "unknown spell \"Resistanc\", expected characters/spells/<class>.toml",
            "expected packs/shared/vendors/currencies.toml\n  expected packs/free-to-play/crafting/<system>/crafting.toml",
            "nearest: Resistance (characters/spells/paladin.toml)",
            "Ethereal Ingot (packs/shared/vendors/currencies.toml)",
        ] {
            assert!(errors.contains(expected), "{expected}: {errors}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
