use super::crafting::{matching_option_set, OfferedOption};
use super::kinds::crafting_system::CraftingSystemFile;
use super::kinds::item::{ItemFile, Socket};
use super::kinds::socket_option_set::SocketOptionSetFile;
use super::schemas::{Catalog, SourceFile};
use super::{socket_option_set_slug, ItemSocketChoices};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(super) fn upgrade_location(recipe_position: usize, position: usize, recipe: &str) -> String {
    format!("[[recipe]] {}: [[upgrade]] {}: recipe {recipe:?}", recipe_position + 1, position + 1)
}

pub(super) fn reason_location(socket_position: usize, position: usize) -> String {
    format!("[[socket]] {}: [[option_without_recipe]] {}", socket_position + 1, position + 1)
}

pub(super) fn misplaced_link_errors(
    root: &Path,
    files: &[(PathBuf, SourceFile)],
    catalog: &Catalog,
) -> Result<Vec<String>> {
    let mut sockets = AuthoredSockets::from_files(files, catalog);
    let mut problems_by_file = Vec::new();
    for (path, file) in files {
        if let SourceFile::Item(item) = file {
            problems_by_file.push((path, sockets.add_sockets(item)));
        }
    }
    for (path, file) in files {
        problems_by_file.push((
            path,
            match file {
                SourceFile::CraftingSystem(system) => sockets.upgrade_problems(system),
                SourceFile::Item(item) => sockets.reason_problems(item),
                _ => continue,
            },
        ));
    }
    let mut errors = Vec::new();
    for (path, problems) in problems_by_file {
        let path = path.strip_prefix(root)?.display();
        errors.extend(problems.into_iter().map(|problem| format!("{path}: {problem}")));
    }
    Ok(errors)
}

struct AuthoredSockets<'a> {
    unsettled_sets: BTreeSet<(&'a str, &'a str)>,
    labels: BTreeSet<&'a str>,
    sets_by_name: BTreeMap<&'a str, Vec<&'a SocketOptionSetFile>>,
    choices: ItemSocketChoices<()>,
    unsettled_items: BTreeSet<&'a str>,
    unsettled_sockets: BTreeSet<(&'a str, &'a str)>,
}

impl<'a> AuthoredSockets<'a> {
    fn from_files(files: &'a [(PathBuf, SourceFile)], catalog: &'a Catalog) -> Self {
        let mut labels = BTreeSet::new();
        let mut sets_by_name = BTreeMap::<_, Vec<_>>::new();
        for (_, file) in files {
            match file {
                SourceFile::AugmentSlotTypes(file) => labels.extend(file.row.iter().map(|row| row.label.as_str())),
                SourceFile::SocketOptionSet(set) => sets_by_name.entry(set.name.as_str()).or_default().push(set),
                _ => {}
            }
        }
        Self {
            unsettled_sets: catalog.unsettled_names_and_slugs("socket_option_sets").collect(),
            labels,
            sets_by_name,
            choices: ItemSocketChoices::default(),
            unsettled_items: catalog.unsettled_names_and_slugs("items").map(|(name, _)| name).collect(),
            unsettled_sockets: BTreeSet::new(),
        }
    }

    fn add_sockets(&mut self, item: &'a ItemFile) -> Vec<String> {
        self.choices.add_item(&item.name);
        let mut problems = Vec::new();
        for (position, socket) in item.socket.iter().enumerate() {
            if !self.labels.contains(socket.slot.as_str()) {
                self.unsettled_items.insert(&item.name);
                continue;
            }
            match self.offered_names(socket) {
                Ok(names) => {
                    for name in names {
                        let has_set = socket.option_set.is_some();
                        let offered = OfferedOption { position: position as i64, has_set, name, ids: () };
                        self.choices.add_option(&item.name, &socket.slot, offered);
                    }
                }
                Err(problem) => {
                    self.unsettled_sockets.insert((&item.name, &socket.slot));
                    problems.extend(problem.map(|problem| format!("[[socket]] {}: {problem}", position + 1)));
                }
            }
        }
        problems
    }

    fn offered_names(&self, socket: &Socket) -> std::result::Result<Vec<Option<String>>, Option<String>> {
        let Some(name) = socket.named_set().map_err(Some)? else { return Ok(vec![None]) };
        let slug = socket_option_set_slug(&socket.slot, name, None);
        if self.unsettled_sets.iter().any(|(set, set_slug)| *set == name && set_slug.starts_with(&slug)) {
            return Err(None);
        }
        let sets_with_name = self.sets_by_name.get(name).ok_or(None)?;
        if sets_with_name.iter().any(|set| !self.labels.contains(set.label.as_str())) {
            return Err(None);
        }
        let on_label =
            sets_with_name.iter().filter(|set| set.label == socket.slot).map(|set| (set.variant.clone(), *set));
        let set = matching_option_set(&socket.slot, name, socket.set_variant.as_deref(), on_label).map_err(Some)?;
        let option_names = set.option.iter().map(|option| Some(option.name.clone())).collect::<Vec<_>>();
        Ok(if option_names.is_empty() { vec![None] } else { option_names })
    }

    fn is_settled(&self, item: &str, label: &str) -> bool {
        self.choices.has_item(item)
            && self.labels.contains(label)
            && !self.unsettled_items.contains(item)
            && !self.unsettled_sockets.contains(&(item, label))
    }

    fn upgrade_problems(&self, system: &CraftingSystemFile) -> Vec<String> {
        let mut problems = Vec::new();
        let mut group_positions = BTreeMap::new();
        let mut repeated_groups = BTreeSet::new();
        for (position, recipe_group) in system.recipe_group.iter().enumerate() {
            let first_position = *group_positions.entry(recipe_group.name.as_str()).or_insert(position);
            if first_position != position {
                repeated_groups.insert(recipe_group.name.as_str());
                let (row, first_row) = (position + 1, first_position + 1);
                problems.push(format!(
                    "[[recipe_group]] {row}: recipe group {:?} repeats [[recipe_group]] {first_row}",
                    recipe_group.name
                ));
            }
        }
        for (recipe_position, recipe) in system.recipe.iter().enumerate() {
            let recipe_group = match recipe.recipe_group.as_deref() {
                Some(name) if repeated_groups.contains(name) => continue,
                Some(name) => match group_positions.get(name) {
                    Some(&position) => Some(&system.recipe_group[position]),
                    None => {
                        let problem = system.missing_recipe_group(name);
                        problems.push(format!("[[recipe]] {}: {problem}", recipe_position + 1));
                        continue;
                    }
                },
                None => None,
            };
            let label = recipe_group.and_then(|recipe_group| recipe_group.slot.as_deref());
            let mut first_positions = BTreeMap::new();
            for (position, upgrade) in recipe.upgrade.iter().enumerate() {
                let option = upgrade.option.as_deref();
                let first_position = *first_positions.entry((&upgrade.item, option)).or_insert(position);
                let placement = match label {
                    _ if first_position != position => Err(format!("repeats [[upgrade]] {}", first_position + 1)),
                    None => Err("the recipe has no socketed recipe group".into()),
                    Some(label) if !self.is_settled(&upgrade.item, label) => continue,
                    Some(label) => self.choices.choice(&upgrade.item, label, option),
                };
                if let Err(problem) = placement {
                    let location = upgrade_location(recipe_position, position, &recipe.option);
                    problems.push(format!("{location}: {problem}"));
                }
            }
        }
        problems
    }

    fn reason_problems(&self, item: &ItemFile) -> Vec<String> {
        let mut problems = Vec::new();
        for (socket_position, socket) in item.socket.iter().enumerate() {
            let mut first_positions = BTreeMap::new();
            for (position, reason) in socket.option_without_recipe.iter().enumerate() {
                let first_position = *first_positions.entry(&reason.option).or_insert(position);
                let placement = if first_position != position {
                    Err(format!("repeats [[option_without_recipe]] {}", first_position + 1))
                } else if !self.is_settled(&item.name, &socket.slot) {
                    continue;
                } else {
                    self.choices.choice_on_socket(&item.name, &socket.slot, &reason.option, socket_position as i64)
                };
                if let Err(problem) = placement {
                    problems.push(format!("{}: {problem}", reason_location(socket_position, position)));
                }
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn the_writer_refuses_a_reason_written_under_another_socket() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
        let mut db = Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(&root, &mut db).unwrap();
        db.execute_batch(
            "DELETE FROM item_option_no_recipe_reasons;
             INSERT INTO item_augment_slots(item_id,sort_order,slot_id,option_set_id)
             SELECT item.id,2,choices.slot_id,choices.id FROM items item,socket_option_sets choices
             WHERE item.name='Celestial Emerald Ring' AND choices.name='Fabricator''s Gauntlets';",
        )
        .unwrap();
        let choices = ItemSocketChoices::from_database(&db).unwrap();
        let ring = |first_reason: &str, last_reason: &str| -> ItemFile {
            let reason = |option| {
                format!("[[socket.option_without_recipe]]\noption=\"{option}\"\nno_recipe_reason='Not known'\n")
            };
            let path = crate::input_paths::input_file(&root, "packs/unsourced/gear/celestial-emerald-ring.toml");
            let contents = std::fs::read_to_string(path).unwrap();
            let other_fields = contents.split("[[socket]]").next().unwrap();
            toml::from_str(&format!(
                "{other_fields}[[socket]]\nslot='crafting: nearly finished'\nset='Celestial Emerald Ring'\n{}
                 [[socket]]\nslot='blue'\n
                 [[socket]]\nslot='crafting: nearly finished'\nset=\"Fabricator's Gauntlets\"\n{}",
                reason(first_reason),
                reason(last_reason)
            ))
            .unwrap()
        };
        let stored_positions = || {
            let mut query = db.prepare("SELECT sort_order FROM item_option_no_recipe_reasons ORDER BY 1").unwrap();
            let positions = query.query_map([], |row| row.get::<_, i64>(0)).unwrap();
            positions.collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        let swapped = ring("Fabricator's Ingenuity", "+8 Wisdom");
        let error = format!("{:#}", swapped.insert_option_no_recipe_reasons(&db, &choices).unwrap_err());
        assert_eq!(
            error,
            "[[socket]] 1: [[option_without_recipe]] 1: \
             option \"Fabricator's Ingenuity\" belongs to a different socket, [[socket]] 3"
        );
        assert!(stored_positions().is_empty());
        ring("+8 Wisdom", "Fabricator's Ingenuity").insert_option_no_recipe_reasons(&db, &choices).unwrap();
        assert_eq!(stored_positions(), [0, 2]);
    }
}
