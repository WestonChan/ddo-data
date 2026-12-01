use crate::db::sql_integer_list;
use crate::error::ApiError;
use rusqlite::Connection;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChoiceKind {
    Augment,
    Option,
}

impl ChoiceKind {
    fn ids_in_sets(self, db: &Connection, set_ids: &[i64]) -> Result<Vec<i64>, ApiError> {
        let (table, column, set_column) = match self {
            Self::Augment => ("set_bonus_augments", "augment_id", "set_id"),
            Self::Option => ("socket_option_set_bonuses", "option_id", "set_bonus_id"),
        };
        Ok(db
            .prepare(&format!(
                "SELECT DISTINCT {column} FROM {table} WHERE {set_column} IN ({})",
                sql_integer_list(set_ids)
            ))?
            .query_map([], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?)
    }
}

struct SocketChoicePath {
    kind: ChoiceKind,
    joins: &'static str,
    id_column: &'static str,
    is_fitting_augment: bool,
}

const SOCKET_CHOICE_PATHS: [SocketChoicePath; 4] = [
    SocketChoicePath {
        kind: ChoiceKind::Augment,
        joins: "JOIN augment_slot_types socket_type ON socket_type.id = socket.slot_id \
                JOIN augment_slots fits ON fits.slot_id = socket.slot_id",
        id_column: "fits.augment_id",
        is_fitting_augment: true,
    },
    SocketChoicePath {
        kind: ChoiceKind::Augment,
        joins: "JOIN crafting_steps step ON step.slot_id = socket.slot_id \
                JOIN crafting_recipes recipe ON recipe.step_id = step.id \
                JOIN crafting_recipe_augments yielded ON yielded.recipe_id = recipe.id",
        id_column: "yielded.augment_id",
        is_fitting_augment: false,
    },
    SocketChoicePath {
        kind: ChoiceKind::Option,
        joins: "JOIN socket_options choice ON choice.set_id = socket.option_set_id",
        id_column: "choice.id",
        is_fitting_augment: false,
    },
    SocketChoicePath {
        kind: ChoiceKind::Option,
        joins: "JOIN crafting_steps step ON step.slot_id = socket.slot_id \
                JOIN crafting_recipes recipe ON recipe.step_id = step.id \
                JOIN crafting_recipe_set_options yielded ON yielded.recipe_id = recipe.id",
        id_column: "yielded.option_id",
        is_fitting_augment: false,
    },
];

#[derive(Clone, Copy)]
pub(super) struct SocketChoiceScope {
    pub(super) includes_crafted_sockets: bool,
    pub(super) includes_color_sockets: bool,
}

impl SocketChoiceScope {
    fn family_condition(self, path: &SocketChoicePath) -> Option<&'static str> {
        if path.is_fitting_augment {
            match (self.includes_crafted_sockets, self.includes_color_sockets) {
                (true, true) => Some("1"),
                (true, false) => Some("socket_type.family <> 'standard'"),
                (false, true) => Some("socket_type.family = 'standard'"),
                (false, false) => None,
            }
        } else {
            self.includes_crafted_sockets.then_some("1")
        }
    }

    pub(super) fn items_whose_sockets_take(self, augment_ids: &[i64], option_ids: &[i64]) -> Vec<String> {
        SOCKET_CHOICE_PATHS
            .iter()
            .filter_map(|path| {
                let family = self.family_condition(path)?;
                let ids = match path.kind {
                    ChoiceKind::Augment => augment_ids,
                    ChoiceKind::Option => option_ids,
                };
                if ids.is_empty() {
                    return None;
                }
                Some(format!(
                    "i.id IN (SELECT socket.item_id FROM item_augment_slots socket {} WHERE {family} AND {} IN ({}))",
                    path.joins,
                    path.id_column,
                    sql_integer_list(ids)
                ))
            })
            .collect()
    }

    pub(super) fn items_in_sets(self, db: &Connection, set_ids: &[i64]) -> Result<String, ApiError> {
        let mut conditions = vec![format!(
            "i.id IN (SELECT member.item_id FROM set_bonus_items member WHERE member.set_id IN ({}))",
            sql_integer_list(set_ids)
        )];
        if self.includes_crafted_sockets || self.includes_color_sockets {
            let augments = ChoiceKind::Augment.ids_in_sets(db, set_ids)?;
            let options =
                if self.includes_crafted_sockets { ChoiceKind::Option.ids_in_sets(db, set_ids)? } else { Vec::new() };
            conditions.extend(self.items_whose_sockets_take(&augments, &options));
        }
        Ok(any_of(&conditions))
    }
}

pub(super) fn any_of(conditions: &[String]) -> String {
    format!("({})", conditions.join(" OR "))
}
