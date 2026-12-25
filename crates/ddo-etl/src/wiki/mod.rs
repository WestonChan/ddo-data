mod adventure_packs;
mod augments;
mod bonuses;
mod crafting;
mod database;
mod events;
mod items;
mod quest_loot;
mod quest_series;
mod quests;
mod vendors;

pub use crate::vendor_prices::VendorPrice;
pub use adventure_packs::WikiAdventurePack;
pub use augments::WikiAugment;
pub use bonuses::{WikiBonus, WikiNamedEffect};
pub use crafting::{
    CraftingIngredient, CraftingRecipe, CraftingSourceReason, CraftingStation, CraftingSystem, CraftingSystemStation,
    CraftingUnlock, IngredientCost,
};
pub use crafting::{CraftingRecipeGroup, CraftingRecipeGroupCost, CraftingRecipeGroupEffect};
pub use events::WikiEvent;
pub use items::{WikiArmorStats, WikiItem, WikiWeaponStats};
pub use quest_loot::{DescribedListedDrop, ListedDrop, QuestLoot, RareDrop, RareDropInChest};
pub use quest_series::{
    DescribedQuestChainReward, DescribedSagaReward, QuestChainReward, QuestSeriesReward, SagaReward, WikiQuestChain,
    WikiQuestSeries, WikiSaga,
};
pub use quests::WikiQuest;
pub use vendors::{VendorItem, WikiVendor};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct WikiOverrides {
    pub socket_option_sets: crate::build::ExistingSocketOptionSets,
    pub per_item_slot_types: Vec<PerItemSlotType>,
    pub retired_socket_labels: std::collections::BTreeSet<String>,
    pub quest_loot: Vec<QuestLoot>,
    pub adventure_packs: Vec<WikiAdventurePack>,
    pub quests: Vec<WikiQuest>,
    pub crafting_systems: Vec<CraftingSystem>,
    pub crafting_source_reasons: Vec<CraftingSourceReason>,
    pub crafting_ingredients: Vec<CraftingIngredient>,
    pub crafting_stations: Vec<CraftingStation>,
    pub items: Vec<WikiItem>,
    pub item_lists: Vec<WikiItemList>,
    pub item_rules: Vec<WikiItemRule>,
    pub augments: Vec<WikiAugment>,
    pub quest_chains: Vec<WikiQuestChain>,
    pub sagas: Vec<WikiSaga>,
    pub vendors: Vec<WikiVendor>,
    pub events: Vec<WikiEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiItemList {
    pub name: String,
    pub items: Vec<crate::tree::ItemListMember>,
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiItemRule {
    pub name: String,
    pub requirement: Option<String>,
    pub alternatives: Vec<crate::tree::ItemRuleAlternative>,
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PerItemSlotType {
    pub slug: String,
    pub slot_type: crate::map::augment_slot::AugmentSlotType,
}
