use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatCategory {
    Ability,
    Defensive,
    Martial,
    Magical,
    Skill,
    Other,
}

impl StatCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ability => "ability",
            Self::Defensive => "defensive",
            Self::Martial => "martial",
            Self::Magical => "magical",
            Self::Skill => "skill",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BonusType {
    Enhancement,
    Competence,
    Insight,
    Sacred,
    Profane,
    Luck,
    Morale,
    Alchemical,
    Dodge,
    Armor,
    NaturalArmor,
    Deflection,
    Shield,
    Size,
    Racial,
    Resistance,
    Festive,
    Exceptional,
    Quality,
    Artifact,
    Inherent,
    Stacking,
    Rage,
    Primal,
    Determination,
    Implement,
    Music,
    Equipment,
    Orb,
    Vitality,
    FalseLife,
    Legendary,
    Penalty,
    ActionBoost,
    ArmorEnhancement,
    Base,
    Centered,
    Circumstance,
    Class,
    CombatStyle,
    Destiny,
    Divine,
    Enchantment,
    ElementalEnergy,
    ElementalSpellPower,
    EternalFaith,
    Epic,
    Feat,
    Fortune,
    GreaterElementalEnergy,
    GreaterElementalSpellPower,
    Guild,
    ImprovedElementalEnergy,
    ImprovedElementalSpellPower,
    Inspiration,
    Keen,
    LegendaryElementalEnergy,
    LegendaryElementalSpellPower,
    LevelUp,
    Mythic,
    Pirate,
    Psionic,
    Reaper,
    ShieldEnhancement,
    SilverFlame,
    Special,
    Spooky,
    Temporary,
    Unique,
    Universal,
    Untyped,
    WeaponDr,
    WeaponEnchantment,
}

impl BonusType {
    pub const ALL: &'static [BonusType] = &[
        Self::Enhancement,
        Self::Competence,
        Self::Insight,
        Self::Sacred,
        Self::Profane,
        Self::Luck,
        Self::Morale,
        Self::Alchemical,
        Self::Dodge,
        Self::Armor,
        Self::NaturalArmor,
        Self::Deflection,
        Self::Shield,
        Self::Size,
        Self::Racial,
        Self::Resistance,
        Self::Festive,
        Self::Exceptional,
        Self::Quality,
        Self::Artifact,
        Self::Inherent,
        Self::Stacking,
        Self::Rage,
        Self::Primal,
        Self::Determination,
        Self::Implement,
        Self::Music,
        Self::Equipment,
        Self::Orb,
        Self::Vitality,
        Self::FalseLife,
        Self::Legendary,
        Self::Penalty,
        Self::ActionBoost,
        Self::ArmorEnhancement,
        Self::Base,
        Self::Centered,
        Self::Circumstance,
        Self::Class,
        Self::CombatStyle,
        Self::Destiny,
        Self::Divine,
        Self::Enchantment,
        Self::ElementalEnergy,
        Self::ElementalSpellPower,
        Self::EternalFaith,
        Self::Epic,
        Self::Feat,
        Self::Fortune,
        Self::GreaterElementalEnergy,
        Self::GreaterElementalSpellPower,
        Self::Guild,
        Self::ImprovedElementalEnergy,
        Self::ImprovedElementalSpellPower,
        Self::Inspiration,
        Self::Keen,
        Self::LegendaryElementalEnergy,
        Self::LegendaryElementalSpellPower,
        Self::LevelUp,
        Self::Mythic,
        Self::Pirate,
        Self::Psionic,
        Self::Reaper,
        Self::ShieldEnhancement,
        Self::SilverFlame,
        Self::Special,
        Self::Spooky,
        Self::Temporary,
        Self::Unique,
        Self::Universal,
        Self::Untyped,
        Self::WeaponDr,
        Self::WeaponEnchantment,
    ];

    pub const fn id(self) -> i64 {
        match self {
            Self::Enhancement => 1,
            Self::Competence => 2,
            Self::Insight => 3,
            Self::Sacred => 4,
            Self::Profane => 5,
            Self::Luck => 6,
            Self::Morale => 7,
            Self::Alchemical => 8,
            Self::Dodge => 9,
            Self::Armor => 10,
            Self::NaturalArmor => 11,
            Self::Deflection => 12,
            Self::Shield => 13,
            Self::Size => 14,
            Self::Racial => 15,
            Self::Resistance => 16,
            Self::Festive => 17,
            Self::Exceptional => 18,
            Self::Quality => 19,
            Self::Artifact => 20,
            Self::Inherent => 21,
            Self::Stacking => 22,
            Self::Rage => 23,
            Self::Primal => 24,
            Self::Determination => 25,
            Self::Implement => 26,
            Self::Music => 27,
            Self::Equipment => 28,
            Self::Orb => 29,
            Self::Vitality => 30,
            Self::FalseLife => 31,
            Self::Legendary => 32,
            Self::Penalty => 33,
            Self::ActionBoost => 34,
            Self::ArmorEnhancement => 35,
            Self::Base => 36,
            Self::Centered => 37,
            Self::Circumstance => 38,
            Self::Class => 39,
            Self::CombatStyle => 40,
            Self::Destiny => 41,
            Self::Divine => 42,
            Self::Enchantment => 43,
            Self::ElementalEnergy => 44,
            Self::ElementalSpellPower => 45,
            Self::EternalFaith => 46,
            Self::Epic => 47,
            Self::Feat => 48,
            Self::Fortune => 49,
            Self::GreaterElementalEnergy => 50,
            Self::GreaterElementalSpellPower => 51,
            Self::Guild => 52,
            Self::ImprovedElementalEnergy => 53,
            Self::ImprovedElementalSpellPower => 54,
            Self::Inspiration => 55,
            Self::Keen => 56,
            Self::LegendaryElementalEnergy => 57,
            Self::LegendaryElementalSpellPower => 58,
            Self::LevelUp => 59,
            Self::Mythic => 60,
            Self::Pirate => 61,
            Self::Psionic => 62,
            Self::Reaper => 63,
            Self::ShieldEnhancement => 64,
            Self::SilverFlame => 65,
            Self::Special => 66,
            Self::Spooky => 67,
            Self::Temporary => 68,
            Self::Unique => 69,
            Self::Universal => 70,
            Self::Untyped => 71,
            Self::WeaponDr => 72,
            Self::WeaponEnchantment => 73,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Enhancement => "Enhancement",
            Self::Competence => "Competence",
            Self::Insight => "Insight",
            Self::Sacred => "Sacred",
            Self::Profane => "Profane",
            Self::Luck => "Luck",
            Self::Morale => "Morale",
            Self::Alchemical => "Alchemical",
            Self::Dodge => "Dodge",
            Self::Armor => "Armor",
            Self::NaturalArmor => "Natural Armor",
            Self::Deflection => "Deflection",
            Self::Shield => "Shield",
            Self::Size => "Size",
            Self::Racial => "Racial",
            Self::Resistance => "Resistance",
            Self::Festive => "Festive",
            Self::Exceptional => "Exceptional",
            Self::Quality => "Quality",
            Self::Artifact => "Artifact",
            Self::Inherent => "Inherent",
            Self::Stacking => "Stacking",
            Self::Rage => "Rage",
            Self::Primal => "Primal",
            Self::Determination => "Determination",
            Self::Implement => "Implement",
            Self::Music => "Music",
            Self::Equipment => "Equipment",
            Self::Orb => "Orb",
            Self::Vitality => "Vitality",
            Self::FalseLife => "False Life",
            Self::Legendary => "Legendary",
            Self::Penalty => "Penalty",
            Self::ActionBoost => "Action Boost",
            Self::ArmorEnhancement => "Armor Enhancement",
            Self::Base => "Base",
            Self::Centered => "Centered",
            Self::Circumstance => "Circumstance",
            Self::Class => "Class",
            Self::CombatStyle => "Combat Style",
            Self::Destiny => "Destiny",
            Self::Divine => "Divine",
            Self::Enchantment => "Enchantment",
            Self::ElementalEnergy => "Elemental Energy",
            Self::ElementalSpellPower => "Elemental Spell Power",
            Self::EternalFaith => "Eternal Faith",
            Self::Epic => "Epic",
            Self::Feat => "Feat",
            Self::Fortune => "Fortune",
            Self::GreaterElementalEnergy => "Greater Elemental Energy",
            Self::GreaterElementalSpellPower => "Greater Elemental Spell Power",
            Self::Guild => "Guild",
            Self::ImprovedElementalEnergy => "Improved Elemental Energy",
            Self::ImprovedElementalSpellPower => "Improved Elemental Spell Power",
            Self::Inspiration => "Inspiration",
            Self::Keen => "Keen",
            Self::LegendaryElementalEnergy => "Legendary Elemental Energy",
            Self::LegendaryElementalSpellPower => "Legendary Elemental Spell Power",
            Self::LevelUp => "Level Up",
            Self::Mythic => "Mythic",
            Self::Pirate => "Pirate",
            Self::Psionic => "Psionic",
            Self::Reaper => "Reaper",
            Self::ShieldEnhancement => "Shield Enhancement",
            Self::SilverFlame => "Silver Flame",
            Self::Special => "Special",
            Self::Spooky => "Spooky",
            Self::Temporary => "Temporary",
            Self::Unique => "Unique",
            Self::Universal => "Universal",
            Self::Untyped => "Untyped",
            Self::WeaponDr => "Weapon DR",
            Self::WeaponEnchantment => "Weapon Enchantment",
        }
    }

    pub const fn stacks_with_self(self) -> bool {
        matches!(
            self,
            Self::Dodge
                | Self::Stacking
                | Self::Penalty
                | Self::ArmorEnhancement
                | Self::Destiny
                | Self::Mythic
                | Self::Reaper
                | Self::ShieldEnhancement
                | Self::Temporary
                | Self::Unique
                | Self::Untyped
                | Self::WeaponDr
        )
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|b| b.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EquipmentSlotCategory {
    Weapon,
    Armor,
    Accessory,
}

impl EquipmentSlotCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Armor => "armor",
            Self::Accessory => "accessory",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EquipmentSlot {
    MainHand,
    OffHand,
    Ranged,
    Quiver,
    Head,
    Neck,
    Trinket,
    Back,
    Wrists,
    Hands,
    Body,
    Waist,
    Feet,
    Goggles,
    Ring,
    Runearm,
}

impl EquipmentSlot {
    pub const ALL: &'static [EquipmentSlot] = &[
        Self::MainHand,
        Self::OffHand,
        Self::Ranged,
        Self::Quiver,
        Self::Head,
        Self::Neck,
        Self::Trinket,
        Self::Back,
        Self::Wrists,
        Self::Hands,
        Self::Body,
        Self::Waist,
        Self::Feet,
        Self::Goggles,
        Self::Ring,
        Self::Runearm,
    ];

    pub const fn id(self) -> i64 {
        match self {
            Self::MainHand => 1,
            Self::OffHand => 2,
            Self::Ranged => 3,
            Self::Quiver => 4,
            Self::Head => 5,
            Self::Neck => 6,
            Self::Trinket => 7,
            Self::Back => 8,
            Self::Wrists => 9,
            Self::Hands => 10,
            Self::Body => 11,
            Self::Waist => 12,
            Self::Feet => 13,
            Self::Goggles => 14,
            Self::Ring => 15,
            Self::Runearm => 16,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::MainHand => "Main Hand",
            Self::OffHand => "Off Hand",
            Self::Ranged => "Ranged",
            Self::Quiver => "Quiver",
            Self::Head => "Head",
            Self::Neck => "Neck",
            Self::Trinket => "Trinket",
            Self::Back => "Back",
            Self::Wrists => "Wrists",
            Self::Hands => "Hands",
            Self::Body => "Body",
            Self::Waist => "Waist",
            Self::Feet => "Feet",
            Self::Goggles => "Goggles",
            Self::Ring => "Ring",
            Self::Runearm => "Runearm",
        }
    }

    pub const fn category(self) -> EquipmentSlotCategory {
        match self {
            Self::MainHand | Self::OffHand | Self::Ranged | Self::Quiver | Self::Runearm => {
                EquipmentSlotCategory::Weapon
            }
            Self::Head | Self::Back | Self::Wrists | Self::Hands | Self::Body | Self::Waist | Self::Feet => {
                EquipmentSlotCategory::Armor
            }
            Self::Neck | Self::Trinket | Self::Goggles | Self::Ring => EquipmentSlotCategory::Accessory,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemCategory {
    Armor,
    Shield,
    Weapon,
    Jewelry,
    Clothing,
}

impl ItemCategory {
    pub const ALL: &'static [ItemCategory] = &[Self::Armor, Self::Shield, Self::Weapon, Self::Jewelry, Self::Clothing];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Armor => "Armor",
            Self::Shield => "Shield",
            Self::Weapon => "Weapon",
            Self::Jewelry => "Jewelry",
            Self::Clothing => "Clothing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CostLineKind {
    Ingredient,
    Item,
    ItemList,
    ItemRule,
    VendorCurrency,
}

impl CostLineKind {
    pub const ALL: &[Self] = &[Self::Ingredient, Self::Item, Self::ItemList, Self::ItemRule, Self::VendorCurrency];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ingredient => "ingredient",
            Self::Item => "item",
            Self::ItemList => "item_list",
            Self::ItemRule => "item_rule",
            Self::VendorCurrency => "vendor_currency",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.as_str() == name)
    }

    pub fn crafting_kinds() -> impl Iterator<Item = Self> {
        Self::ALL.iter().copied().filter(|kind| *kind != Self::VendorCurrency)
    }

    pub const fn column(self) -> &'static str {
        match self {
            Self::Ingredient => "ingredient_id",
            Self::Item => "item_id",
            Self::ItemList => "item_list_id",
            Self::ItemRule => "item_rule_id",
            Self::VendorCurrency => "currency_id",
        }
    }

    pub const fn table_name(self) -> &'static str {
        match self {
            Self::Ingredient => "crafting_ingredients",
            Self::Item => "items",
            Self::ItemList => "item_lists",
            Self::ItemRule => "item_rules",
            Self::VendorCurrency => "vendor_currencies",
        }
    }

    pub const fn file_key(self) -> &'static str {
        match self {
            Self::Ingredient | Self::VendorCurrency => "ingredient",
            Self::Item => "item",
            Self::ItemList => "item_list",
            Self::ItemRule => "item_rule",
        }
    }

    pub const fn is_item_input(self) -> bool {
        match self {
            Self::Ingredient | Self::VendorCurrency => false,
            Self::Item | Self::ItemList | Self::ItemRule => true,
        }
    }

    pub const fn is_cost_definition(self) -> bool {
        match self {
            Self::Ingredient | Self::Item | Self::VendorCurrency => false,
            Self::ItemList | Self::ItemRule => true,
        }
    }

    pub fn definition_kinds() -> impl Iterator<Item = Self> {
        Self::ALL.iter().copied().filter(|kind| kind.is_cost_definition())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum ItemFact {
    Category,
    EquipmentSlot,
    ItemType,
}

impl ItemFact {
    pub const ALL: &[Self] = &[Self::Category, Self::EquipmentSlot, Self::ItemType];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Category => "category",
            Self::EquipmentSlot => "equipment_slot",
            Self::ItemType => "item_type",
        }
    }

    pub const fn predicate_sql(self) -> &'static str {
        match self {
            Self::Category => "item.item_category = condition.value",
            Self::EquipmentSlot => "item.slot_id IN (SELECT id FROM equipment_slots WHERE name = condition.value)",
            Self::ItemType => "item.item_type = condition.value",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|fact| fact.as_str() == text)
    }
}

impl From<ItemFact> for String {
    fn from(fact: ItemFact) -> Self {
        fact.as_str().to_string()
    }
}

impl TryFrom<String> for ItemFact {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or_else(|| format!("unknown item fact {text:?}"))
    }
}

impl schemars::JsonSchema for ItemFact {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ItemFact".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"type": "string", "enum": Self::ALL.iter().map(|fact| fact.as_str()).collect::<Vec<_>>()})
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Provenance {
    Maetrim,
    Wiki,
}

impl Provenance {
    pub const ALL: &'static [Provenance] = &[Self::Maetrim, Self::Wiki];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Maetrim => "maetrim",
            Self::Wiki => "wiki",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Handedness {
    OneHanded,
    TwoHanded,
    OffHand,
    Thrown,
}

impl Handedness {
    pub const ALL: &'static [Handedness] = &[Self::OneHanded, Self::TwoHanded, Self::OffHand, Self::Thrown];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneHanded => "One-handed",
            Self::TwoHanded => "Two-handed",
            Self::OffHand => "Off-hand",
            Self::Thrown => "Thrown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeaponProficiency {
    Simple,
    Martial,
    Exotic,
}

impl WeaponProficiency {
    pub const ALL: &'static [WeaponProficiency] = &[Self::Simple, Self::Martial, Self::Exotic];

    pub const fn id(self) -> i64 {
        match self {
            Self::Simple => 1,
            Self::Martial => 2,
            Self::Exotic => 3,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Simple => "Simple",
            Self::Martial => "Martial",
            Self::Exotic => "Exotic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArmorType {
    Cloth,
    Light,
    Medium,
    Heavy,
    Docent,
    Shield,
}

impl ArmorType {
    pub const ALL: &'static [ArmorType] =
        &[Self::Cloth, Self::Light, Self::Medium, Self::Heavy, Self::Docent, Self::Shield];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cloth => "Cloth",
            Self::Light => "Light",
            Self::Medium => "Medium",
            Self::Heavy => "Heavy",
            Self::Docent => "Docent",
            Self::Shield => "Shield",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|a| a.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LootType {
    Chest,
    Reward,
    Raid,
}

impl LootType {
    pub const ALL: &'static [LootType] = &[Self::Chest, Self::Reward, Self::Raid];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chest => "chest",
            Self::Reward => "reward",
            Self::Raid => "raid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum EntityKind {
    AdventurePack,
    Augment,
    AugmentSlotType,
    BonusType,
    Class,
    Clickie,
    CraftingSystem,
    CraftingIngredient,
    CraftingStation,
    DamageType,
    Effect,
    EnhancementTree,
    Enhancement,
    EnhancementSelection,
    EquipmentSlot,
    Event,
    Feat,
    Filigree,
    GuildBuff,
    Item,
    ItemList,
    ItemRule,
    OptionalBuff,
    Patron,
    QuestChain,
    Quest,
    Race,
    Saga,
    SentientGem,
    SocketOptionSet,
    Set,
    Spell,
    Stance,
    Vendor,
    VendorCurrency,
    WeaponType,
}

impl From<EntityKind> for String {
    fn from(kind: EntityKind) -> Self {
        kind.as_str().to_string()
    }
}

impl TryFrom<String> for EntityKind {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or_else(|| format!("unknown entity kind {text:?}"))
    }
}

impl schemars::JsonSchema for EntityKind {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "EntityKind".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"type": "string", "enum": Self::ALL.iter().map(|kind| kind.as_str()).collect::<Vec<_>>()})
    }
}

impl EntityKind {
    pub const ALL: &[Self] = &[
        Self::AdventurePack,
        Self::Augment,
        Self::AugmentSlotType,
        Self::BonusType,
        Self::Class,
        Self::Clickie,
        Self::CraftingSystem,
        Self::CraftingIngredient,
        Self::CraftingStation,
        Self::DamageType,
        Self::Effect,
        Self::EnhancementTree,
        Self::Enhancement,
        Self::EnhancementSelection,
        Self::EquipmentSlot,
        Self::Event,
        Self::Feat,
        Self::Filigree,
        Self::GuildBuff,
        Self::Item,
        Self::ItemList,
        Self::ItemRule,
        Self::OptionalBuff,
        Self::Patron,
        Self::QuestChain,
        Self::Quest,
        Self::Race,
        Self::Saga,
        Self::SentientGem,
        Self::SocketOptionSet,
        Self::Set,
        Self::Spell,
        Self::Stance,
        Self::Vendor,
        Self::VendorCurrency,
        Self::WeaponType,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AdventurePack => "adventure-packs",
            Self::Augment => "augments",
            Self::AugmentSlotType => "augment-slot-types",
            Self::BonusType => "bonus-types",
            Self::Class => "classes",
            Self::Clickie => "clickies",
            Self::CraftingSystem => "crafting-systems",
            Self::CraftingIngredient => "crafting-ingredients",
            Self::CraftingStation => "crafting-stations",
            Self::DamageType => "damage-types",
            Self::Effect => "effects",
            Self::EnhancementTree => "enhancement-trees",
            Self::Enhancement => "enhancements",
            Self::EnhancementSelection => "enhancement-selections",
            Self::EquipmentSlot => "equipment-slots",
            Self::Event => "events",
            Self::Feat => "feats",
            Self::Filigree => "filigrees",
            Self::GuildBuff => "guild-buffs",
            Self::Item => "items",
            Self::ItemList => "item-lists",
            Self::ItemRule => "item-rules",
            Self::OptionalBuff => "optional-buffs",
            Self::Patron => "patrons",
            Self::QuestChain => "quest-chains",
            Self::Quest => "quests",
            Self::Race => "races",
            Self::Saga => "sagas",
            Self::SentientGem => "sentient-gems",
            Self::SocketOptionSet => "socket-option-sets",
            Self::Set => "sets",
            Self::Spell => "spells",
            Self::Stance => "stances",
            Self::Vendor => "vendors",
            Self::VendorCurrency => "vendor-currencies",
            Self::WeaponType => "weapon-types",
        }
    }
    pub const fn table_name(self) -> &'static str {
        match self {
            Self::AdventurePack => "adventure_packs",
            Self::Augment => "augments",
            Self::AugmentSlotType => "augment_slot_types",
            Self::BonusType => "bonus_types",
            Self::Class => "classes",
            Self::Clickie => "clickies",
            Self::CraftingSystem => "crafting_systems",
            Self::CraftingIngredient => "crafting_ingredients",
            Self::CraftingStation => "crafting_stations",
            Self::DamageType => "damage_types",
            Self::Effect => "effects",
            Self::EnhancementTree => "enhancement_trees",
            Self::Enhancement => "enhancements",
            Self::EnhancementSelection => "enhancement_selections",
            Self::EquipmentSlot => "equipment_slots",
            Self::Event => "events",
            Self::Feat => "feats",
            Self::Filigree => "filigrees",
            Self::GuildBuff => "guild_buffs",
            Self::Item => "items",
            Self::ItemList => "item_lists",
            Self::ItemRule => "item_rules",
            Self::OptionalBuff => "optional_buffs",
            Self::Patron => "patrons",
            Self::QuestChain => "quest_chains",
            Self::Quest => "quests",
            Self::Race => "races",
            Self::Saga => "sagas",
            Self::SentientGem => "sentient_gems",
            Self::SocketOptionSet => "socket_option_sets",
            Self::Set => "set_bonuses",
            Self::Spell => "spells",
            Self::Stance => "stances",
            Self::Vendor => "vendors",
            Self::VendorCurrency => "vendor_currencies",
            Self::WeaponType => "weapon_types",
        }
    }
    pub const fn name_column(self) -> &'static str {
        match self {
            Self::AugmentSlotType => "label",
            _ => "name",
        }
    }

    pub fn from_table_name(table: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.table_name() == table)
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Quest,
    QuestChain,
    Saga,
    AdventurePack,
    Challenge,
    CraftingSystem,
    Vendor,
    Event,
    Starter,
}

impl SourceKind {
    pub const ALL: &'static [SourceKind] = &[
        Self::Quest,
        Self::QuestChain,
        Self::Saga,
        Self::AdventurePack,
        Self::Challenge,
        Self::CraftingSystem,
        Self::Vendor,
        Self::Event,
        Self::Starter,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quest => "quest",
            Self::QuestChain => "quest_chain",
            Self::Saga => "saga",
            Self::AdventurePack => "adventure_pack",
            Self::Challenge => "challenge",
            Self::CraftingSystem => "crafting_system",
            Self::Vendor => "vendor",
            Self::Event => "event",
            Self::Starter => "starter",
        }
    }

    pub const fn table_name(self) -> &'static str {
        match self {
            Self::Quest => "quest_drops",
            Self::QuestChain => "quest_chain_rewards",
            Self::Saga => "saga_rewards",
            Self::AdventurePack => "pack_drops",
            Self::Challenge => "challenge_rewards",
            Self::CraftingSystem => "crafting_outputs",
            Self::Vendor => "vendor_offers",
            Self::Event => "event_rewards",
            Self::Starter => "starter_gear",
        }
    }

    pub const fn entity_table(self) -> Option<&'static str> {
        Some(match self {
            Self::Quest => "quests",
            Self::AdventurePack | Self::Challenge => "adventure_packs",
            Self::QuestChain => "quest_chains",
            Self::Saga => "sagas",
            Self::CraftingSystem => "crafting_systems",
            Self::Vendor => "vendors",
            Self::Event => "events",
            Self::Starter => return None,
        })
    }

    pub const fn identifying_column(self) -> &'static str {
        match self {
            Self::Quest => "quest_id",
            Self::QuestChain => "chain_id",
            Self::Saga => "saga_id",
            Self::AdventurePack | Self::Challenge => "pack_id",
            Self::CraftingSystem => "crafting_system_id",
            Self::Vendor => "vendor_id",
            Self::Event => "event_id",
            Self::Starter => "character_level",
        }
    }

    pub fn identifying_columns() -> Vec<&'static str> {
        let mut columns: Vec<&'static str> = Vec::new();
        for kind in Self::ALL {
            if !columns.contains(&kind.identifying_column()) {
                columns.push(kind.identifying_column());
            }
        }
        columns
    }

    pub const fn has_loot_type(self) -> bool {
        matches!(self, Self::Quest | Self::AdventurePack)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SagaTier {
    Heroic,
    Epic,
    Legendary,
    Any,
}

impl SagaTier {
    pub const ALL: &'static [SagaTier] = &[Self::Heroic, Self::Epic, Self::Legendary, Self::Any];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Heroic => "heroic",
            Self::Epic => "epic",
            Self::Legendary => "legendary",
            Self::Any => "any",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotTypeKind {
    AugmentSocket,
    CraftingSlot,
    RandomEffect,
}

impl SlotTypeKind {
    pub const ALL: [Self; 3] = [Self::AugmentSocket, Self::CraftingSlot, Self::RandomEffect];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AugmentSocket => "augment_socket",
            Self::CraftingSlot => "crafting_slot",
            Self::RandomEffect => "random_effect",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CraftingSlotOrder {
    Sequential,
    Any,
}

impl CraftingSlotOrder {
    pub const ALL: [Self; 2] = [Self::Sequential, Self::Any];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sequential => "sequential",
            Self::Any => "any",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|order| order.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CraftingTier {
    Heroic,
    Epic,
    Legendary,
    Any,
}

impl CraftingTier {
    pub const ALL: &'static [CraftingTier] = &[Self::Heroic, Self::Epic, Self::Legendary, Self::Any];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Heroic => "heroic",
            Self::Epic => "epic",
            Self::Legendary => "legendary",
            Self::Any => "any",
        }
    }

    pub fn sort_key(stored: &str) -> usize {
        Self::parse(stored).expect("crafting tier constrained by schema").sort_order()
    }

    fn sort_order(self) -> usize {
        Self::ALL.iter().position(|tier| *tier == self).expect("every crafting tier has an order")
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|t| t.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StationKind {
    Device,
    Npc,
    Interface,
}

impl StationKind {
    pub const ALL: [Self; 3] = [Self::Device, Self::Npc, Self::Interface];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Npc => "npc",
            Self::Interface => "interface",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CraftingUnlockKind {
    Quest,
    RaidFlagging,
    Favor,
    Level,
    Feat,
    Pack,
    KeptItem,
    GuildAmenity,
    CraftingLevel,
    ReaperExperience,
    Other,
}

impl CraftingUnlockKind {
    pub const ALL: [Self; 11] = [
        Self::Quest,
        Self::RaidFlagging,
        Self::Favor,
        Self::Level,
        Self::Feat,
        Self::Pack,
        Self::KeptItem,
        Self::GuildAmenity,
        Self::CraftingLevel,
        Self::ReaperExperience,
        Self::Other,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quest => "quest",
            Self::RaidFlagging => "raid_flagging",
            Self::Favor => "favor",
            Self::Level => "level",
            Self::Feat => "feat",
            Self::Pack => "pack",
            Self::KeptItem => "kept_item",
            Self::GuildAmenity => "guild_amenity",
            Self::CraftingLevel => "crafting_level",
            Self::ReaperExperience => "reaper_experience",
            Self::Other => "other",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DamageCategory {
    Physical,
    Elemental,
    Alignment,
    Energy,
    Untyped,
}

impl DamageCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Physical => "physical",
            Self::Elemental => "elemental",
            Self::Alignment => "alignment",
            Self::Energy => "energy",
            Self::Untyped => "untyped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierSource {
    Item,
    CraftingRecipeGroup,
    SocketOption,
    Augment,
    SetBonusTier,
    Filigree,
    Clickie,
    Feat,
    FeatFollowOn,
    FeatThisAttack,
    Enhancement,
    EnhancementFollowOn,
    EnhancementThisAttack,
    EnhancementSelection,
    EnhancementSelectionFollowOn,
    EnhancementSelectionThisAttack,
    Spell,
    Stance,
    GuildBuff,
    OptionalBuff,
}

impl ModifierSource {
    pub const ALL: &'static [ModifierSource] = &[
        Self::Item,
        Self::CraftingRecipeGroup,
        Self::SocketOption,
        Self::Augment,
        Self::SetBonusTier,
        Self::Filigree,
        Self::Clickie,
        Self::Feat,
        Self::FeatFollowOn,
        Self::FeatThisAttack,
        Self::Enhancement,
        Self::EnhancementFollowOn,
        Self::EnhancementThisAttack,
        Self::EnhancementSelection,
        Self::EnhancementSelectionFollowOn,
        Self::EnhancementSelectionThisAttack,
        Self::Spell,
        Self::Stance,
        Self::GuildBuff,
        Self::OptionalBuff,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::CraftingRecipeGroup => "crafting_recipe_group",
            Self::SocketOption => "socket_option",
            Self::Augment => "augment",
            Self::SetBonusTier => "set_bonus_tier",
            Self::Filigree => "filigree",
            Self::Clickie => "clickie",
            Self::Feat => "feat",
            Self::FeatFollowOn => "feat_follow_on",
            Self::FeatThisAttack => "feat_this_attack",
            Self::Enhancement => "enhancement",
            Self::EnhancementFollowOn => "enhancement_follow_on",
            Self::EnhancementThisAttack => "enhancement_this_attack",
            Self::EnhancementSelection => "enhancement_selection",
            Self::EnhancementSelectionFollowOn => "enhancement_selection_follow_on",
            Self::EnhancementSelectionThisAttack => "enhancement_selection_this_attack",
            Self::Spell => "spell",
            Self::Stance => "stance",
            Self::GuildBuff => "guild_buff",
            Self::OptionalBuff => "optional_buff",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectOwner {
    Item,
    Augment,
    SetBonusTier,
    Feat,
    CraftingRecipeGroup,
    SocketOption,
}

impl EffectOwner {
    pub const ALL: [Self; 6] =
        [Self::Item, Self::Augment, Self::SetBonusTier, Self::Feat, Self::CraftingRecipeGroup, Self::SocketOption];

    pub fn from_table(table: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|owner| owner.table().0 == table)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::Augment => "augment",
            Self::SetBonusTier => "set_bonus_tier",
            Self::Feat => "feat",
            Self::CraftingRecipeGroup => "crafting_recipe_group",
            Self::SocketOption => "socket_option",
        }
    }

    pub const fn table(self) -> (&'static str, &'static str) {
        match self {
            Self::Item => ("item_effects", "item_id"),
            Self::Augment => ("augment_effects", "augment_id"),
            Self::SetBonusTier => ("set_bonus_tier_effects", "tier_id"),
            Self::Feat => ("feat_effects", "feat_id"),
            Self::CraftingRecipeGroup => ("crafting_recipe_group_effects", "recipe_group_id"),
            Self::SocketOption => ("socket_option_effects", "option_id"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequirementOwner {
    Modifier,
    Feat,
    FeatConditionalGroup,
    FeatAutoAcquire,
    Stance,
    EnhancementTree,
    Enhancement,
    EnhancementSelection,
}

impl RequirementOwner {
    pub const ALL: &'static [RequirementOwner] = &[
        Self::Modifier,
        Self::Feat,
        Self::FeatConditionalGroup,
        Self::FeatAutoAcquire,
        Self::Stance,
        Self::EnhancementTree,
        Self::Enhancement,
        Self::EnhancementSelection,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Modifier => "modifier",
            Self::Feat => "feat",
            Self::FeatConditionalGroup => "feat_conditional_group",
            Self::FeatAutoAcquire => "feat_auto_acquire",
            Self::Stance => "stance",
            Self::EnhancementTree => "enhancement_tree",
            Self::Enhancement => "enhancement",
            Self::EnhancementSelection => "enhancement_selection",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FeatSource {
    Standard,
    Class,
    Race,
}

impl FeatSource {
    pub const ALL: &'static [FeatSource] = &[Self::Standard, Self::Class, Self::Race];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Class => "class",
            Self::Race => "race",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AbilityOwner {
    Feat,
    Enhancement,
    EnhancementSelection,
    Spell,
    Standalone,
}

impl AbilityOwner {
    pub const ALL: &'static [AbilityOwner] =
        &[Self::Feat, Self::Enhancement, Self::EnhancementSelection, Self::Spell, Self::Standalone];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Feat => "feat",
            Self::Enhancement => "enhancement",
            Self::EnhancementSelection => "enhancement_selection",
            Self::Spell => "spell",
            Self::Standalone => "standalone",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SaveProgression {
    Good,
    Poor,
    None,
}

impl SaveProgression {
    pub const ALL: &'static [SaveProgression] = &[Self::Good, Self::Poor, Self::None];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Poor => "poor",
            Self::None => "none",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        match code.trim() {
            "Type2" => Some(Self::Good),
            "Type1" => Some(Self::Poor),
            "None" => Some(Self::None),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequirementGroupKind {
    All,
    OneOf,
    NoneOf,
}

impl RequirementGroupKind {
    pub const ALL: &'static [RequirementGroupKind] = &[Self::All, Self::OneOf, Self::NoneOf];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::OneOf => "one_of",
            Self::NoneOf => "none_of",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EnhancementTreeKind {
    Class,
    Racial,
    Universal,
    Reaper,
    Destiny,
}

impl EnhancementTreeKind {
    pub const ALL: &'static [EnhancementTreeKind] =
        &[Self::Class, Self::Racial, Self::Universal, Self::Reaper, Self::Destiny];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Racial => "racial",
            Self::Universal => "universal",
            Self::Reaper => "reaper",
            Self::Destiny => "destiny",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionKind {
    Item,
    Effect,
    Augment,
    Quest,
    Feat,
    Enhancement,
    EnhancementTree,
    Clickie,
    OptionalBuff,
    Filigree,
    Race,
    Class,
    AdventurePack,
    Patron,
    SetBonus,
    SetTier,
    SetTierBonus,
    Spell,
    AugmentBonus,
    FeatBonus,
    SocketOptionBonus,
    SocketOption,
    ItemBonus,
    ItemEffect,
    EffectDamage,
    ItemSocket,
    SocketLabel,
}

impl std::fmt::Display for CorrectionKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl CorrectionKind {
    pub const ALL: &'static [CorrectionKind] = &[
        Self::Item,
        Self::Effect,
        Self::Augment,
        Self::Quest,
        Self::Feat,
        Self::Enhancement,
        Self::EnhancementTree,
        Self::Clickie,
        Self::OptionalBuff,
        Self::Filigree,
        Self::Race,
        Self::Class,
        Self::AdventurePack,
        Self::Patron,
        Self::SetBonus,
        Self::SetTier,
        Self::SetTierBonus,
        Self::Spell,
        Self::AugmentBonus,
        Self::FeatBonus,
        Self::SocketOptionBonus,
        Self::SocketOption,
        Self::ItemBonus,
        Self::ItemEffect,
        Self::EffectDamage,
        Self::ItemSocket,
        Self::SocketLabel,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Item => "item",
            Self::Effect => "effect",
            Self::Augment => "augment",
            Self::Quest => "quest",
            Self::Feat => "feat",
            Self::Enhancement => "enhancement",
            Self::EnhancementTree => "enhancement_tree",
            Self::Clickie => "clickie",
            Self::OptionalBuff => "optional_buff",
            Self::Filigree => "filigree",
            Self::Race => "race",
            Self::Class => "class",
            Self::AdventurePack => "adventure_pack",
            Self::Patron => "patron",
            Self::SetBonus => "set_bonus",
            Self::SetTier => "set_tier",
            Self::SetTierBonus => "set_tier_bonus",
            Self::Spell => "spell",
            Self::AugmentBonus => "augment_bonus",
            Self::FeatBonus => "feat_bonus",
            Self::SocketOptionBonus => "socket_option_bonus",
            Self::SocketOption => "socket_option",
            Self::ItemBonus => "item_bonus",
            Self::ItemEffect => "item_effect",
            Self::EffectDamage => "effect_damage",
            Self::ItemSocket => "item_socket",
            Self::SocketLabel => "socket_label",
        }
    }

    pub const fn table_name(self) -> &'static str {
        match self {
            Self::Item => "items",
            Self::Effect => "effects",
            Self::Augment => "augments",
            Self::Quest => "quests",
            Self::Feat | Self::FeatBonus => "feats",
            Self::Enhancement => "enhancements",
            Self::EnhancementTree => "enhancement_trees",
            Self::Clickie => "clickies",
            Self::OptionalBuff => "optional_buffs",
            Self::Filigree => "filigrees",
            Self::Race => "races",
            Self::Class => "classes",
            Self::AdventurePack => "adventure_packs",
            Self::Patron => "patrons",
            Self::SetBonus => "set_bonuses",
            Self::SetTier | Self::SetTierBonus => "set_bonus_tiers",
            Self::Spell => "spells",
            Self::AugmentBonus => "augments",
            Self::ItemBonus | Self::ItemEffect | Self::ItemSocket => "items",
            Self::EffectDamage => "effects",
            Self::SocketLabel => "augment_slot_types",
            Self::SocketOption | Self::SocketOptionBonus => "socket_option_sets",
        }
    }

    pub const fn corrects_a_bonus(self) -> bool {
        matches!(
            self,
            Self::AugmentBonus | Self::FeatBonus | Self::ItemBonus | Self::SetTierBonus | Self::SocketOptionBonus
        )
    }

    pub const fn name_column(self) -> &'static str {
        match self {
            Self::SocketLabel => "label",
            Self::SocketOption | Self::SocketOptionBonus => "slug",
            _ => "name",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SearchedKind {
    Item,
    Set,
    Augment,
    SocketOption,
    Effect,
    Quest,
    AdventurePack,
    QuestChain,
    Saga,
    Vendor,
    Event,
    CraftingSystem,
    SocketOptionSet,
    Feat,
    Spell,
    Race,
    Class,
    EnhancementTree,
    Clickie,
    Filigree,
    SentientGem,
    GuildBuff,
    OptionalBuff,
    Stance,
}

impl SearchedKind {
    pub const ALL: [Self; 24] = [
        Self::Item,
        Self::Set,
        Self::Augment,
        Self::SocketOption,
        Self::Effect,
        Self::Quest,
        Self::AdventurePack,
        Self::QuestChain,
        Self::Saga,
        Self::Vendor,
        Self::Event,
        Self::CraftingSystem,
        Self::SocketOptionSet,
        Self::Feat,
        Self::Spell,
        Self::Race,
        Self::Class,
        Self::EnhancementTree,
        Self::Clickie,
        Self::Filigree,
        Self::SentientGem,
        Self::GuildBuff,
        Self::OptionalBuff,
        Self::Stance,
    ];

    pub const fn table_name(self) -> &'static str {
        match self {
            Self::Item => EntityKind::Item.table_name(),
            Self::Set => EntityKind::Set.table_name(),
            Self::Augment => EntityKind::Augment.table_name(),
            Self::SocketOption => "socket_options",
            Self::Effect => EntityKind::Effect.table_name(),
            Self::Quest => EntityKind::Quest.table_name(),
            Self::AdventurePack => EntityKind::AdventurePack.table_name(),
            Self::QuestChain => EntityKind::QuestChain.table_name(),
            Self::Saga => EntityKind::Saga.table_name(),
            Self::Vendor => EntityKind::Vendor.table_name(),
            Self::Event => EntityKind::Event.table_name(),
            Self::CraftingSystem => EntityKind::CraftingSystem.table_name(),
            Self::SocketOptionSet => EntityKind::SocketOptionSet.table_name(),
            Self::Feat => EntityKind::Feat.table_name(),
            Self::Spell => EntityKind::Spell.table_name(),
            Self::Race => EntityKind::Race.table_name(),
            Self::Class => EntityKind::Class.table_name(),
            Self::EnhancementTree => EntityKind::EnhancementTree.table_name(),
            Self::Clickie => EntityKind::Clickie.table_name(),
            Self::Filigree => EntityKind::Filigree.table_name(),
            Self::SentientGem => EntityKind::SentientGem.table_name(),
            Self::GuildBuff => EntityKind::GuildBuff.table_name(),
            Self::OptionalBuff => EntityKind::OptionalBuff.table_name(),
            Self::Stance => EntityKind::Stance.table_name(),
        }
    }
}

#[cfg(test)]
mod entity_kind_tests {
    use super::EntityKind;
    use std::collections::BTreeSet;

    #[test]
    fn entity_kinds_have_unique_public_words_and_slug_tables() {
        let mut words = BTreeSet::new();
        let mut tables = BTreeSet::new();
        for kind in EntityKind::ALL {
            assert!(words.insert(kind.as_str()));
            assert!(tables.insert(kind.table_name()));
            assert_eq!(EntityKind::parse(kind.as_str()), Some(*kind));
            assert_eq!(EntityKind::from_table_name(kind.table_name()), Some(*kind));
            let declaration = crate::ddl()
                .split_once(&format!("CREATE TABLE IF NOT EXISTS {} (", kind.table_name()))
                .unwrap()
                .1
                .split_once("\n);")
                .unwrap()
                .0;
            assert!(
                declaration.split_whitespace().collect::<Vec<_>>().join(" ").contains("slug TEXT NOT NULL UNIQUE"),
                "{}",
                kind.table_name()
            );
        }
        assert_eq!(words.len(), 36);
        assert_eq!(EntityKind::from_table_name("unknown"), None);
        assert_eq!(EntityKind::from_table_name(""), None);
        assert_eq!(EntityKind::from_table_name("sets"), None);
        assert_eq!(EntityKind::parse("unknown"), None);
        assert_eq!(EntityKind::parse(""), None);
    }
}
