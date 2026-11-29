const COLOR_SOCKET_FAMILY: &str = "standard";

#[derive(Clone, Copy)]
pub(super) struct SocketCandidateScope {
    pub(super) includes_crafted_sockets: bool,
    pub(super) includes_color_sockets: bool,
}

impl SocketCandidateScope {
    pub(super) fn items_taking_an_augment_in(self, augment_ids: &str) -> Vec<String> {
        let fitting_in = |family_condition: String| {
            format!(
                "i.id IN (SELECT socket.item_id FROM item_augment_slots socket \
                 JOIN augment_slot_types socket_type ON socket_type.id = socket.slot_id \
                 JOIN augment_slots fits ON fits.slot_id = socket.slot_id \
                 WHERE {family_condition} AND fits.augment_id IN ({augment_ids}))"
            )
        };
        let mut conditions = Vec::new();
        if self.includes_crafted_sockets {
            conditions.push(fitting_in(format!("socket_type.family <> '{COLOR_SOCKET_FAMILY}'")));
            conditions.push(format!(
                "i.id IN (SELECT socket.item_id FROM item_augment_slots socket \
                 JOIN crafting_steps step ON step.slot_id = socket.slot_id \
                 JOIN crafting_recipes recipe ON recipe.step_id = step.id \
                 JOIN crafting_recipe_augments yielded ON yielded.recipe_id = recipe.id \
                 WHERE yielded.augment_id IN ({augment_ids}))"
            ));
        }
        if self.includes_color_sockets {
            conditions.push(fitting_in(format!("socket_type.family = '{COLOR_SOCKET_FAMILY}'")));
        }
        conditions
    }

    pub(super) fn items_taking_an_option_in(self, option_ids: &str) -> Vec<String> {
        if !self.includes_crafted_sockets {
            return Vec::new();
        }
        vec![
            format!(
                "i.id IN (SELECT socket.item_id FROM item_augment_slots socket \
                 JOIN socket_options choice ON choice.set_id = socket.option_set_id \
                 WHERE choice.id IN ({option_ids}))"
            ),
            format!(
                "i.id IN (SELECT socket.item_id FROM item_augment_slots socket \
                 JOIN crafting_steps step ON step.slot_id = socket.slot_id \
                 JOIN crafting_recipes recipe ON recipe.step_id = step.id \
                 JOIN crafting_recipe_set_options chosen ON chosen.recipe_id = recipe.id \
                 WHERE chosen.option_id IN ({option_ids}))"
            ),
        ]
    }

    pub(super) fn items_in_a_set_in(self, set_ids: &str) -> String {
        let mut conditions = vec![format!(
            "i.id IN (SELECT member.item_id FROM set_bonus_items member WHERE member.set_id IN ({set_ids}))"
        )];
        conditions.extend(self.items_taking_an_augment_in(&format!(
            "SELECT granted.augment_id FROM set_bonus_augments granted WHERE granted.set_id IN ({set_ids})"
        )));
        any_of(&conditions)
    }
}

pub(super) fn any_of(conditions: &[String]) -> String {
    format!("({})", conditions.join(" OR "))
}
