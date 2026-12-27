use ddo_model::enums::{ItemCategory, LootType, SearchedKind, SourceKind};
use ddo_model::search_words::Section::{self, *};
use serde_json::Value;
use LeftOut::*;
use Rule::*;
use Shown::*;

type Entry = (&'static [&'static str], Rule);
type ExtendedFields = std::sync::LazyLock<Vec<Entry>>;
pub(super) type Fields = &'static [Entry];

#[derive(Clone, Copy)]
pub(super) enum LeftOut {
    Address,
    NotOnCard,
    Classification,
    Repeats,
    AboutAnotherThing,
    TwoStepsAway,
    CalculatorForm,
    CountOnly,
    RecordKeeping,
    MatchedThroughItsOwnText,
}

#[derive(Clone, Copy)]
pub(super) enum Shown {
    WithoutSources,
    UnnamedSlot,
    WeaponStats,
}

impl Shown {
    fn on_card(self, root: &Value, record: &Value) -> bool {
        match self {
            WithoutSources => root["sources"].as_array().is_none_or(Vec::is_empty),
            UnnamedSlot => record["name"].as_str().is_none_or(str::is_empty),
            WeaponStats => {
                root["armor"].is_null()
                    || (root["category"] != ItemCategory::Shield.as_str() && root["armor"]["shield_bonus"].is_null())
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Rule {
    Name,
    Text(Section),
    QuestLoot,
    Flag(Section, &'static str),
    Figure(&'static str),
    EffectNames,
    BonusType(Section),
    Template,
    When(Shown, &'static Rule),
    Children(Fields),
    Enchantment(Section, Fields),
    Omit(LeftOut),
    Member(LeftOut, Fields),
    OmitChildren(LeftOut, Fields),
}

impl Rule {
    pub(super) fn for_card(self, root: &Value, record: &Value) -> Self {
        match self {
            When(condition, rule) if condition.on_card(root, record) => *rule,
            When(..) => Omit(NotOnCard),
            _ => self,
        }
    }

    pub(super) fn omission(self) -> Option<LeftOut> {
        match self {
            Self::Member(reason, _) | Self::Omit(reason) | Self::OmitChildren(reason, _) => Some(reason),
            _ => None,
        }
    }
    pub(super) fn children(self) -> Option<Fields> {
        match self {
            Member(_, fields) | Children(fields) | Enchantment(_, fields) | OmitChildren(_, fields) => Some(fields),
            _ => None,
        }
    }
}

pub(super) fn fields(kind: SearchedKind) -> Fields {
    match kind {
        SearchedKind::Stance => &STANCE,
        SearchedKind::OptionalBuff => OPTIONAL_BUFF,
        SearchedKind::GuildBuff => GUILD_BUFF,
        SearchedKind::SentientGem => GEM,
        SearchedKind::Filigree => FILIGREE,
        SearchedKind::Clickie => CLICKIE,
        SearchedKind::EnhancementTree => &TREE,
        SearchedKind::Class => CLASS,
        SearchedKind::Race => RACE,
        SearchedKind::Spell => SPELL,
        SearchedKind::Feat => FEAT,
        SearchedKind::SocketOptionSet => OPTION_SET,
        SearchedKind::CraftingSystem => &SYSTEM,
        SearchedKind::Event => EVENT,
        SearchedKind::Vendor => VENDOR,
        SearchedKind::Saga => &SAGA,
        SearchedKind::QuestChain => &CHAIN,
        SearchedKind::AdventurePack => PACK_CARD,
        SearchedKind::Quest => QUEST_CARD,
        SearchedKind::Effect => EFFECT_CARD,
        SearchedKind::Item => ITEM,
        SearchedKind::Set => SET,
        SearchedKind::Augment => AUGMENT,
        SearchedKind::SocketOption => &OPTION,
    }
}

const NOTE: Fields = &[
    (&["text"], Text(Details)),
    (&["assumed", "intended", "field", "qualifier", "in_game", "kind", "recorded"], Omit(RecordKeeping)),
];

const MODIFIER: Fields = &[
    (
        &[
            "amount_type",
            "amounts",
            "apply_as_item_effect",
            "bonus",
            "bonus_type",
            "cap",
            "damage",
            "dice_bonus",
            "dice_damage",
            "dice_number",
            "dice_sides",
            "display_name",
            "effect_type",
            "extra_types",
            "is_item_specific",
            "is_rare",
            "percent",
            "rank",
            "sort_order",
            "stack_source",
            "targets",
            "value",
        ],
        Omit(CalculatorForm),
    ),
    (
        &["requirements"],
        Children(&[(&["group_index", "group_kind", "items", "req_type", "value"], Omit(CalculatorForm))]),
    ),
];

const REFERENCE: Fields = &[(&["id", "slug"], Omit(Address)), (&["name"], Text(Details))];
const GIVEN_SET: Fields = &[(&["id", "slug"], Omit(Address)), (&["name"], Text(Gives))];

const LINE_BONUS: Fields = &[
    (&["stat"], Text(Gives)),
    (&["bonus_type"], BonusType(Gives)),
    (&["group"], Children(GIVEN_SET)),
    (&["stat_category"], Omit(AboutAnotherThing)),
    (&["amount_source", "value", "scale"], Omit(CalculatorForm)),
];

const EFFECT: Fields = &[
    (&["effect_id"], EffectNames),
    (&["effect_slug"], Omit(Address)),
    (&["name", "verbose_name"], Text(Gives)),
    (&["bonus_type"], BonusType(Gives)),
    (&["notes"], Children(NOTE)),
    (&["description"], Omit(AboutAnotherThing)),
    (&["value", "value2"], Omit(CalculatorForm)),
    (&["tier"], Children(&[(&["group", "rank"], Omit(AboutAnotherThing))])),
    (&["bonuses"], Children(LINE_BONUS)),
    (
        &["damage"],
        Children(&[
            (&["damage_type", "trigger"], Text(Gives)),
            (&["dice_number", "dice_sides", "dice_bonus", "amount_from", "scale"], Omit(CalculatorForm)),
        ]),
    ),
];

const PRICE: Fields = &[
    (&["name"], Text(Details)),
    (&["id", "slug"], Omit(Address)),
    (&["quantity"], Omit(CountOnly)),
    (&["kind"], Omit(RecordKeeping)),
];
const fn cost_fields(section: Section) -> [Entry; 5] {
    [
        (&["name"], Text(section)),
        (&["id", "slug"], Omit(Address)),
        (&["quantity"], Omit(CountOnly)),
        (&["kind"], Omit(RecordKeeping)),
        (&["tier"], Omit(AboutAnotherThing)),
    ]
}
const COST: Fields = &cost_fields(Details);
const RECIPE: Fields = &[
    (&["system"], Text(Details)),
    (&["recipe_group", "option"], Omit(NotOnCard)),
    (&["cost"], Children(COST)),
    (&["consumed_outputs"], Omit(CountOnly)),
    (&["tier"], Omit(AboutAnotherThing)),
];
pub(super) fn quest_loot_label(source: &Value, loot: &str) -> Option<&'static str> {
    if source["kind"] != SourceKind::Quest.as_str() {
        return None;
    }
    [(LootType::Raid, "Raid"), (LootType::Reward, "End reward")]
        .into_iter()
        .find_map(|(kind, label)| (kind.as_str() == loot).then_some(label))
}

const SOURCE: Fields = &[
    (&["id", "slug", "wiki_url"], Omit(Address)),
    (&["name"], Text(Sought)),
    (&["loot_type"], QuestLoot),
    (&["is_rare"], Flag(Sought, "rare")),
    (&["chest", "tier"], Text(Details)),
    (&["character_level"], Omit(Repeats)),
    (&["kind", "no_recipe_reason"], Omit(RecordKeeping)),
    (&["price"], Children(PRICE)),
    (&["recipes"], Children(RECIPE)),
];
const QUEST: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name", "is_rare", "chest"], Omit(Repeats)),
    (&["loot_type"], Omit(NotOnCard)),
    (&["is_raid", "is_free_to_play", "level", "epic_level", "difficulties", "patron"], Omit(AboutAnotherThing)),
    (&["pack"], Text(Sought)),
];
const PACK: Fields = &[
    (&["id", "slug", "wiki_url"], Omit(Address)),
    (&["name", "is_rare", "chest"], Omit(Repeats)),
    (&["loot_type"], Omit(NotOnCard)),
];
const SOCKET: Fields = &[
    (&["label"], Text(Details)),
    (&["slot_type_id", "slot_type_slug"], Omit(Address)),
    (&["kind", "family", "qualifier", "variant"], Omit(AboutAnotherThing)),
    (&["crafting_system"], OmitChildren(TwoStepsAway, REFERENCE)),
];

const ITEM: Fields = &[
    (&["name"], Name),
    (&["id", "slug", "wiki_url", "icon"], Omit(Address)),
    (&["slot", "category", "item_type"], Text(Sought)),
    (&["effects"], Enchantment(Gives, EFFECT)),
    (&["sets"], Children(&[(&["id", "slug", "icon"], Omit(Address)), (&["name"], Text(Gives))])),
    (&["set"], OmitChildren(Repeats, &[(&["id", "slug", "icon"], Omit(Address)), (&["name"], Omit(Repeats))])),
    (&["set_name"], Omit(Repeats)),
    (&["description", "material", "race_required"], Text(Details)),
    (&["is_minor_artifact"], Flag(Details, "minor artifact")),
    (&["is_legacy"], Flag(Details, "legacy")),
    (&["minimum_level"], Figure("minimum level")),
    (&["enhancement_bonus"], Figure("enhancement bonus")),
    (&["accepts_sentience"], Omit(NotOnCard)),
    (&["notes"], Children(NOTE)),
    (&["modifiers"], Children(MODIFIER)),
    (
        &["weapon"],
        Children(&[
            (&["weapon_type", "proficiency"], Text(Sought)),
            (&["handedness"], When(WeaponStats, &Text(Sought))),
            (&["attack_abilities", "damage_abilities"], When(WeaponStats, &Text(Details))),
            (&["dr_bypass"], Text(Details)),
            (&["damage"], When(WeaponStats, &Figure("damage"))),
            (&["critical"], When(WeaponStats, &Figure("critical"))),
            (
                &[
                    "base_dice_bonus",
                    "base_dice_count",
                    "base_dice_sides",
                    "critical_multiplier",
                    "critical_threat_range",
                    "damage_multiplier",
                ],
                Omit(CalculatorForm),
            ),
        ]),
    ),
    (
        &["armor"],
        Children(&[
            (&["armor_type"], Text(Details)),
            (&["armor_bonus"], Figure("armor bonus")),
            (&["shield_bonus"], Figure("shield bonus")),
            (&["adamantine_body"], Figure("adamantine body")),
            (&["mithral_body"], Figure("mithral body")),
            (&["max_dex_bonus"], Figure("max dex bonus")),
            (&["damage_reduction"], Figure("damage reduction")),
            (&["armor_check_penalty"], Figure("armor check penalty")),
            (&["arcane_spell_failure"], Figure("arcane spell failure")),
        ]),
    ),
    (
        &["clickies"],
        Children(&[
            (&["name", "description"], Text(Details)),
            (&["clickie_id", "clickie_slug", "spell_id", "spell_slug", "icon"], Omit(Address)),
        ]),
    ),
    (
        &["augment_sockets"],
        Children(&[(&["label"], Text(Details)), (&["sort_order", "slot_type_slug"], Omit(Address))]),
    ),
    (
        &["crafting_slots"],
        Children(&[
            (&["name"], Text(Details)),
            (&["label"], When(UnnamedSlot, &Text(Details))),
            (&["crafting_system"], Children(REFERENCE)),
            (&["sort_order", "slot_type_slug", "option_set_slug"], Omit(Address)),
            (&["not_crafting_reason"], Omit(RecordKeeping)),
            (&["options"], OmitChildren(MatchedThroughItsOwnText, SOCKET_OPTION)),
        ]),
    ),
    (
        &["random_effects"],
        Children(&[
            (&["label"], Text(Details)),
            (&["sort_order", "slot_type_slug", "option_set_slug"], Omit(Address)),
            (&["not_crafting_reason"], Omit(RecordKeeping)),
            (&["options"], OmitChildren(MatchedThroughItsOwnText, SOCKET_OPTION)),
        ]),
    ),
    (&["drop_location"], When(WithoutSources, &Text(Details))),
    (&["sources"], Children(SOURCE)),
    (&["quests"], Children(QUEST)),
    (&["adventure_packs"], Children(PACK)),
    (
        &["challenge_packs", "crafting_systems", "events", "quest_chains"],
        Children(&[(&["id", "slug", "wiki_url"], Omit(Address)), (&["name", "is_rare"], Omit(Repeats))]),
    ),
    (&["starter_rewards"], Children(&[(&["character_level"], Omit(Repeats))])),
    (
        &["sagas"],
        Children(&[(&["id", "slug", "wiki_url"], Omit(Address)), (&["name", "is_rare", "tier"], Omit(Repeats))]),
    ),
    (
        &["vendors"],
        Children(&[
            (&["id", "slug", "wiki_url"], Omit(Address)),
            (&["name", "is_rare"], Omit(Repeats)),
            (&["location"], Omit(AboutAnotherThing)),
            (&["price"], OmitChildren(Repeats, PRICE)),
        ]),
    ),
];

const AUGMENT: Fields = &[
    (&["name"], Name),
    (&["id", "slug", "icon"], Omit(Address)),
    (&["effects"], Enchantment(Gives, EFFECT)),
    (&["effect_description"], Text(Gives)),
    (&["sets"], Children(GIVEN_SET)),
    (&["slots"], Text(Sought)),
    (&["description", "family", "weapon_class"], Text(Details)),
    (&["min_level"], Figure("minimum level")),
    (&["notes"], Children(NOTE)),
    (&["modifiers"], Children(MODIFIER)),
    (&["grants_sockets"], Children(SOCKET)),
    (&["crafting"], Children(RECIPE)),
    (&["sources"], Children(SOURCE)),
    (&["quests"], Children(QUEST)),
    (&["adventure_packs"], Children(PACK)),
    (&["adds_augment", "grants_augment"], Omit(Repeats)),
    (
        &[
            "choose_level",
            "dual_values",
            "enter_value",
            "level_values",
            "level_values2",
            "levels",
            "suppress_set_bonus",
        ],
        Omit(CalculatorForm),
    ),
];

const SET: Fields = &[
    (&["name"], Name),
    (&["id", "slug", "icon"], Omit(Address)),
    (&["notes"], Children(NOTE)),
    (&["is_filigree_set"], Omit(NotOnCard)),
    (
        &["tiers"],
        Children(&[
            (&["equipped_count"], Figure("equipped count")),
            (&["effects"], Enchantment(Gives, EFFECT)),
            (&["modifiers"], Children(MODIFIER)),
        ]),
    ),
    (
        &["items"],
        Children(&[
            (&["id", "slug"], Omit(Address)),
            (&["name"], Text(Members)),
            (&["minimum_level", "slot"], Omit(AboutAnotherThing)),
        ]),
    ),
    (
        &["augments"],
        Children(&[
            (&["id", "slug"], Omit(Address)),
            (&["name"], Text(Members)),
            (&["min_level"], Omit(AboutAnotherThing)),
        ]),
    ),
    (
        &["filigrees"],
        Children(&[
            (&["id", "slug", "icon", "set_id", "set_slug"], Omit(Address)),
            (&["name"], Text(Members)),
            (&["description", "menu"], Omit(AboutAnotherThing)),
            (&["set_name"], Omit(Repeats)),
            (&["modifiers"], Children(MODIFIER)),
        ]),
    ),
];

const SOCKET_OPTION: Fields = &[
    (&["name"], Name),
    (&["icon"], Omit(Address)),
    (&["description"], Text(Gives)),
    (&["effects"], Enchantment(Gives, EFFECT)),
    (&["sets"], Children(GIVEN_SET)),
    (&["min_level"], Figure("minimum level")),
    (&["modifiers"], Children(MODIFIER)),
    (&["grants_sockets"], Children(SOCKET)),
    (
        &["crafting"],
        Children(&[
            (&["cost"], Children(COST)),
            (&["system"], Text(Details)),
            (&["option", "recipe_group", "tier"], Omit(AboutAnotherThing)),
            (&["consumed_outputs"], Omit(CountOnly)),
            (&["upgrades_items"], Children(MEMBER)),
        ]),
    ),
    (
        &["no_recipe_reasons"],
        Children(&[
            (&["item"], OmitChildren(AboutAnotherThing, REFERENCE)),
            (&["no_recipe_reason"], Omit(RecordKeeping)),
        ]),
    ),
];

const OPTION_CONTEXT: Fields = &[
    (&["slot"], Text(Details)),
    (&["position"], Omit(Address)),
    (&["option_set"], Children(&[(&["name"], Text(Details)), (&["slug"], Omit(Address))])),
    (
        &["matched"],
        OmitChildren(
            RecordKeeping,
            &[
                (&["effects"], Omit(RecordKeeping)),
                (&["sets"], Children(REFERENCE)),
                (&["set_tiers"], Children(&[(&["effects", "set_slug", "tier"], Omit(RecordKeeping))])),
            ],
        ),
    ),
];
static OPTION: ExtendedFields = std::sync::LazyLock::new(|| [SOCKET_OPTION, OPTION_CONTEXT].concat());

const CARRIER_LINE: [Entry; 3] = [
    (
        &["amount_source", "bonus_type", "effect", "effect_id", "effect_slug", "scale", "value", "value2"],
        Omit(CountOnly),
    ),
    (&["bonuses"], Children(LINE_BONUS)),
    (&["line"], Children(EFFECT)),
];
const fn carrier(extra: &'static [&'static str]) -> [Entry; 6] {
    let [values, bonuses, line] = CARRIER_LINE;
    [
        values,
        bonuses,
        line,
        (&["name"], Omit(CountOnly)),
        (&["lines"], Children(&CARRIER_LINE)),
        (extra, Omit(CountOnly)),
    ]
}
const PIECE: Fields = &carrier(&["id", "slug"]);
const TIER: Fields = &carrier(&["set_id", "set_name", "set_slug", "equipped_count"]);
const EFFECT_CARD: Fields = &[
    (&["name"], Name),
    (&["id"], EffectNames),
    (&["slug", "wiki_url"], Omit(Address)),
    (&["kind"], Omit(Classification)),
    (&["category"], Text(Details)),
    (&["description_template", "verbose_name_template"], Template),
    (&["default_value", "default_value2"], Omit(CalculatorForm)),
    (&["notes"], Children(NOTE)),
    (
        &["aliases"],
        Children(&[(&["name"], Omit(Repeats)), (&["slug"], Omit(Address)), (&["verbose_name_template"], Template)]),
    ),
    (
        &["bonuses"],
        Children(&[
            (&["target"], Omit(Repeats)),
            (&["bonus_type"], BonusType(Details)),
            (&["target_kind", "constant", "amount_from", "rounding", "scale"], Omit(CalculatorForm)),
        ]),
    ),
    (
        &["damage"],
        Children(&[
            (&["damage_type", "trigger"], Text(Details)),
            (&["dice_number", "dice_sides", "dice_bonus", "amount_from", "scale"], Omit(CalculatorForm)),
        ]),
    ),
    (
        &["tier"],
        Children(&[
            (&["group"], Text(Sought)),
            (&["rank"], Figure("tier")),
            (
                &["steps"],
                Children(&[
                    (&["name"], Text(Members)),
                    (&["id", "slug"], Omit(Address)),
                    (&["rank"], Omit(AboutAnotherThing)),
                ]),
            ),
        ]),
    ),
    (
        &["items"],
        OmitChildren(CountOnly, &[(&["limit", "offset", "total"], Omit(CountOnly)), (&["items"], Children(PIECE))]),
    ),
    (
        &["augments"],
        OmitChildren(CountOnly, &[(&["limit", "offset", "total"], Omit(CountOnly)), (&["augments"], Children(PIECE))]),
    ),
    (
        &["set_tiers"],
        OmitChildren(CountOnly, &[(&["limit", "offset", "total"], Omit(CountOnly)), (&["set_tiers"], Children(TIER))]),
    ),
];

const MEMBER: Fields = &[(&["id", "slug"], Omit(Address)), (&["name"], Text(Members))];
const LOOT_ITEM: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Text(Members)),
    (&["chest", "is_rare", "loot_type", "minimum_level", "slot"], Omit(AboutAnotherThing)),
];
const LOOT_AUGMENT: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Text(Members)),
    (&["chest", "is_rare", "loot_type", "min_level", "family"], Omit(AboutAnotherThing)),
];
const PACK_CARD: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Name),
    (&["is_free_to_play"], Flag(Details, "free to play")),
    (&["update"], Text(Details)),
    (&["released"], Figure("released")),
    (&["items"], Children(LOOT_ITEM)),
    (&["augments"], Children(LOOT_AUGMENT)),
];
const QUEST_CARD: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Name),
    (&["epic_name", "pack"], Text(Sought)),
    (&["quest_chains", "sagas"], Children(&[(&["id", "slug", "wiki_url"], Omit(Address)), (&["name"], Text(Sought))])),
    (&["is_raid"], Flag(Sought, "raid")),
    (&["is_challenge"], Flag(Sought, "challenge")),
    (&["is_free_to_play"], Flag(Details, "free to play")),
    (&["bestowed_by", "difficulties", "flagging", "patron", "zone"], Text(Details)),
    (&["level"], Figure("level")),
    (&["max_level"], Figure("maximum level")),
    (&["epic_level"], Figure("epic level")),
    (&["legendary_level"], Figure("legendary level")),
    (&["favor"], Figure("favor")),
    (&["items"], Children(LOOT_ITEM)),
    (&["augments"], Children(LOOT_AUGMENT)),
];
const REWARD: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Text(Members)),
    (&["is_rare", "minimum_level", "slot"], Omit(AboutAnotherThing)),
];
const SERIES: Fields = &[
    (&["id", "slug", "wiki_url"], Omit(Address)),
    (&["name"], Name),
    (&["pack"], Text(Sought)),
    (&["quest_count", "reward_count"], Omit(CountOnly)),
    (
        &["quests"],
        Children(&[
            (&["id", "slug"], Omit(Address)),
            (&["name"], Text(Members)),
            (&["level"], Omit(AboutAnotherThing)),
        ]),
    ),
];
static CHAIN: ExtendedFields = std::sync::LazyLock::new(|| [SERIES, &[(&["rewards"], Children(REWARD))]].concat());
static SAGA_REWARD: ExtendedFields =
    std::sync::LazyLock::new(|| [REWARD, &[(&["tier"], Omit(AboutAnotherThing))]].concat());
static SAGA: ExtendedFields = std::sync::LazyLock::new(|| [SERIES, &[(&["rewards"], Children(&SAGA_REWARD))]].concat());
const EVENT: Fields = &[
    (&["id", "slug", "wiki_url"], Omit(Address)),
    (&["name"], Name),
    (&["item_count"], Omit(CountOnly)),
    (&["items"], Children(REWARD)),
];
const ITEM_LIST: Fields =
    &[(&["id", "slug"], Omit(Address)), (&["name"], Text(Members)), (&["items"], OmitChildren(TwoStepsAway, MEMBER))];
const ITEM_RULE: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name", "requirement"], Text(Members)),
    (&["item_count"], Omit(CountOnly)),
    (
        &["alternatives"],
        OmitChildren(CalculatorForm, &[(&["conditions"], Children(&[(&["fact", "values"], Omit(CalculatorForm))]))]),
    ),
];
const VENDOR: Fields = &[
    (&["id", "slug", "wiki_url"], Omit(Address)),
    (&["name"], Name),
    (&["location", "pack"], Text(Sought)),
    (&["item_count"], Omit(CountOnly)),
    (
        &["items"],
        Children(&[
            (&["id", "slug"], Omit(Address)),
            (&["name"], Text(Members)),
            (&["minimum_level", "is_rare", "slot"], Omit(AboutAnotherThing)),
            (&["price"], OmitChildren(TwoStepsAway, PRICE)),
        ]),
    ),
    (&["item_lists"], OmitChildren(TwoStepsAway, ITEM_LIST)),
    (&["item_rules"], OmitChildren(TwoStepsAway, ITEM_RULE)),
];
const UNLOCK: Fields = &[
    (
        &[
            "crafting_ingredient_id",
            "crafting_ingredient_slug",
            "feat_id",
            "feat_slug",
            "item_id",
            "item_slug",
            "pack_id",
            "pack_slug",
            "patron_id",
            "patron_slug",
            "quest_id",
            "quest_slug",
        ],
        Omit(Address),
    ),
    (&["text", "crafting_ingredient", "feat", "item", "pack", "patron", "quest"], Text(Details)),
    (&["kind", "value"], Omit(CalculatorForm)),
];
const STATION: Fields = &[
    (&["id", "slug", "quest_id", "quest_slug"], Omit(Address)),
    (&["name", "place", "quest"], Text(Sought)),
    (&["note", "variant", "kind"], Text(Details)),
    (&["unlocks"], Children(UNLOCK)),
];
const SYSTEM_RECIPE: Fields = &[
    (&["yields_ingredient_id", "yields_ingredient_slug"], Omit(Address)),
    (&["option", "yields_ingredient", "slot", "grants_slot"], Text(Members)),
    (&["recipe_group"], Omit(Repeats)),
    (&["note", "tier"], Text(Details)),
    (&["cost"], Children(&cost_fields(Members))),
    (&["consumed_outputs"], Omit(CountOnly)),
    (&["unlocks"], Children(UNLOCK)),
    (&["items", "upgrades_items"], Children(MEMBER)),
    (
        &["augments"],
        Children(&[
            (&["id", "slug"], Omit(Address)),
            (&["name"], Text(Members)),
            (&["min_level"], Omit(AboutAnotherThing)),
        ]),
    ),
    (&["set_options"], Children(&[(&["name"], Text(Members)), (&["set"], Children(MEMBER))])),
    (&["grants_sockets"], Children(SOCKET)),
];
static GROUP_EFFECT: ExtendedFields =
    std::sync::LazyLock::new(|| [EFFECT, &[(&["equipment_slot"], Omit(AboutAnotherThing))]].concat());
static RECIPE_GROUP: ExtendedFields = std::sync::LazyLock::new(|| {
    vec![
        (&["name"], Text(Details)),
        (&["is_random"], Flag(Details, "random")),
        (&["consumed_outputs"], Omit(CountOnly)),
        (&["modifiers"], Children(MODIFIER)),
        (&["effects"], Enchantment(Members, &GROUP_EFFECT)),
        (&["socket"], Children(SOCKET)),
    ]
});
static SYSTEM: ExtendedFields = std::sync::LazyLock::new(|| {
    vec![
        (&["id", "slug", "page"], Omit(Address)),
        (&["name"], Name),
        (&["pack"], Text(Sought)),
        (&["npc"], Omit(Repeats)),
        (&["can_apply_to_any_item"], Flag(Details, "any item")),
        (&["has_items", "has_item_input", "has_item_output"], Omit(NotOnCard)),
        (&["ingredient_count", "item_count", "recipe_count"], Omit(CountOnly)),
        (&["slot_order"], Text(Details)),
        (&["families"], Text(Details)),
        (&["unlocks"], Children(UNLOCK)),
        (&["stations"], Children(STATION)),
        (
            &["ingredients"],
            Children(&[
                (&["name"], Text(Members)),
                (&["id", "slug"], Omit(Address)),
                (&["bind", "source", "tier"], Omit(AboutAnotherThing)),
            ]),
        ),
        (&["item_lists"], OmitChildren(TwoStepsAway, ITEM_LIST)),
        (&["item_rules"], OmitChildren(TwoStepsAway, ITEM_RULE)),
        (&["recipes"], Children(SYSTEM_RECIPE)),
        (&["recipe_groups"], Children(&RECIPE_GROUP)),
    ]
});
const OPTION_SET: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Name),
    (&["label", "variant"], Text(Sought)),
    (
        &["items"],
        Children(&[
            (&["id", "slug"], Omit(Address)),
            (&["name"], Text(Members)),
            (&["minimum_level"], Omit(AboutAnotherThing)),
        ]),
    ),
    (&["options"], Member(TwoStepsAway, SOCKET_OPTION)),
];

const REQUIREMENT: Fields =
    &[(&["items"], Text(Details)), (&["req_type", "value", "group_index", "group_kind"], Omit(CalculatorForm))];

const fn stance_fields(name: Rule, group: Section, section: Section) -> [Entry; 7] {
    [
        (&["name"], name),
        (&["description", "incompatible"], Text(section)),
        (&["group_name"], Text(group)),
        (&["icon"], Omit(Address)),
        (&["auto_controlled"], Omit(NotOnCard)),
        (&["requirements"], Children(REQUIREMENT)),
        (&["modifiers"], Children(MODIFIER)),
    ]
}
const OWN_STANCE: Fields = &stance_fields(Name, Sought, Sought);
static STANCE: ExtendedFields = std::sync::LazyLock::new(|| [OWN_STANCE, &[(&["id", "slug"], Omit(Address))]].concat());
const ABILITY_STANCE: Fields = &stance_fields(Text(Details), Details, Details);
const fn dc_fields(section: Section) -> [Entry; 3] {
    [
        (
            &[
                "name",
                "description",
                "dc_type",
                "dc_versus",
                "base_class_level",
                "class_level",
                "mod_ability",
                "other",
                "skill",
                "tactical",
            ],
            Text(section),
        ),
        (&["icon"], Omit(Address)),
        (&["amount"], Omit(CalculatorForm)),
    ]
}
const fn attack_fields(section: Section) -> [Entry; 4] {
    let (cooldown, duration) = match section {
        Members => (Omit(AboutAnotherThing), Omit(AboutAnotherThing)),
        _ => (Figure("cooldown seconds"), Figure("duration seconds")),
    };
    [
        (&["name", "description"], Text(section)),
        (&["icon"], Omit(Address)),
        (&["cooldown_seconds"], cooldown),
        (&["duration_seconds"], duration),
    ]
}
const FEAT: Fields = &[
    (&["id", "slug", "icon", "source_id", "source_slug"], Omit(Address)),
    (&["name"], Name),
    (&["description", "source_name", "groups"], Text(Sought)),
    (&["acquire", "sphere", "source_kind"], Text(Details)),
    (&["notes"], Children(NOTE)),
    (&["attack"], Children(&attack_fields(Details))),
    (&["stances"], Children(ABILITY_STANCE)),
    (&["dcs"], Children(&dc_fields(Details))),
    (&["max_times_acquire"], Figure("maximum times acquired")),
    (&["auto_acquire_ignores_requirements"], Omit(CalculatorForm)),
    (&["requirements", "auto_acquire_requirements"], Children(REQUIREMENT)),
    (&["conditional_groups"], Children(&[(&["groups"], Text(Sought)), (&["requirements"], Children(REQUIREMENT))])),
    (&["sub_items"], Children(&[(&["name", "description"], Text(Details)), (&["icon"], Omit(Address))])),
    (
        &["bonuses"],
        Children(&[
            (&["id", "slug"], Omit(Address)),
            (&["name", "stat"], Text(Sought)),
            (&["bonus_type"], BonusType(Sought)),
            (&["notes"], Children(NOTE)),
            (&["value", "value2"], Figure("bonus")),
            (&["description", "stat_category"], Omit(AboutAnotherThing)),
        ]),
    ),
    (&["modifiers", "follow_on_modifiers", "this_attack_modifiers"], Children(MODIFIER)),
];
const SPELL: Fields = &[
    (&["id", "slug", "icon"], Omit(Address)),
    (&["name"], Name),
    (&["description", "schools"], Text(Sought)),
    (&["metamagics"], Text(Details)),
    (&["cost"], Figure("cost")),
    (&["max_caster_level"], Figure("maximum caster level")),
    (&["stances"], Children(ABILITY_STANCE)),
    (&["modifiers"], Children(MODIFIER)),
    (
        &["classes"],
        Children(&[
            (&["class"], Text(Sought)),
            (&["class_id", "class_slug"], Omit(Address)),
            (&["cost"], Figure("cost")),
            (&["spell_level"], Figure("spell level")),
            (&["max_caster_level"], Figure("maximum caster level")),
        ]),
    ),
    (
        &["damage"],
        Children(&[
            (&["damage", "spell_power"], Text(Details)),
            (
                &[
                    "base_dice_bonus",
                    "base_dice_number",
                    "base_dice_sides",
                    "bonus_dice_bonus",
                    "bonus_dice_number",
                    "bonus_dice_sides",
                    "per_caster_levels",
                ],
                Omit(CalculatorForm),
            ),
        ]),
    ),
    (
        &["dcs"],
        Children(&[
            (&["dc_type", "dc_versus", "mod_abilities", "schools"], Text(Details)),
            (&["casting_stat_mod", "amount"], Omit(CalculatorForm)),
        ]),
    ),
];
const FEAT_MEMBER: Fields = &[
    (&["id", "slug", "icon"], Omit(Address)),
    (&["name"], Text(Members)),
    (&["description", "acquire", "max_times_acquire"], Omit(AboutAnotherThing)),
];
const RACE: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Name),
    (&["description", "iconic_class", "short_name"], Text(Sought)),
    (&["starting_world", "auto_buy_skills"], Text(Details)),
    (&["is_construct"], Flag(Details, "construct")),
    (&["no_past_life"], Flag(Details, "no past life")),
    (&["build_points"], Figure("build points")),
    (&["skill_points"], Figure("skill points")),
    (&["ability_modifiers"], Children(&[(&["stat"], Text(Details)), (&["modifier"], Figure("ability modifier"))])),
    (&["feat_slots"], Children(&[(&["feat_type", "update_list"], Text(Details)), (&["level"], Figure("feat level"))])),
    (&["feats"], Children(FEAT_MEMBER)),
    (&["granted_feats"], Children(&[(&["name"], Text(Members)), (&["feat_id", "feat_slug"], Omit(Address))])),
];
const CLASS: Fields = &[
    (&["id", "slug", "large_icon", "small_icon", "base_class_id", "base_class_slug"], Omit(Address)),
    (&["name"], Name),
    (&["description", "base_class"], Text(Sought)),
    (&["alignments", "auto_buy_skills", "casting_stats", "class_skills", "class_specific_feat_types"], Text(Details)),
    (&["hit_points"], Figure("hit points")),
    (&["skill_points"], Figure("skill points")),
    (
        &["bab", "spell_points_per_level", "spell_slots", "fortitude", "reflex", "will", "not_heroic"],
        Omit(CalculatorForm),
    ),
    (&["feats"], Children(FEAT_MEMBER)),
    (
        &["automatic_feats"],
        Children(&[
            (&["name"], Text(Members)),
            (&["feat_id", "feat_slug"], Omit(Address)),
            (&["level"], Omit(AboutAnotherThing)),
        ]),
    ),
    (
        &["feat_slots"],
        Children(&[
            (&["feat_type", "update_list"], Text(Details)),
            (&["level"], Figure("feat level")),
            (&["auto_populate", "singular"], Omit(CalculatorForm)),
        ]),
    ),
    (
        &["spells"],
        Children(&[
            (&["name"], Text(Members)),
            (&["spell_id", "spell_slug"], Omit(Address)),
            (&["cost", "max_caster_level", "spell_level"], Omit(AboutAnotherThing)),
        ]),
    ),
];
const SELECTION: Fields = &[
    (&["id", "slug", "icon"], Omit(Address)),
    (&["name", "description"], Text(Members)),
    (&["is_clickie"], Flag(Members, "clickie")),
    (&["attack"], Children(&attack_fields(Members))),
    (&["stances"], Children(&stance_fields(Text(Members), Members, Members))),
    (&["dcs"], Children(&dc_fields(Members))),
    (&["modifiers", "follow_on_modifiers", "this_attack_modifiers"], Children(MODIFIER)),
    (&["requirements"], OmitChildren(TwoStepsAway, REQUIREMENT)),
    (&["cost_per_rank", "ranks", "min_spent", "cooldown_seconds", "duration_seconds"], Omit(AboutAnotherThing)),
];
static ENHANCEMENT: ExtendedFields = std::sync::LazyLock::new(|| {
    [
        SELECTION,
        &[
            (&["x", "y", "arrows", "internal_name", "exclusions"], Omit(CalculatorForm)),
            (&["is_tier5"], Flag(Members, "tier 5")),
            (&["selections"], Children(SELECTION)),
        ],
    ]
    .concat()
});
static TREE: ExtendedFields = std::sync::LazyLock::new(|| {
    vec![
        (&["id", "slug", "icon", "background"], Omit(Address)),
        (&["name"], Name),
        (&["kind"], Text(Sought)),
        (&["version"], Figure("version")),
        (&["is_legacy"], Flag(Details, "legacy")),
        (&["enhancement_count"], Omit(CountOnly)),
        (
            &["requirements"],
            Children(&[
                (&["items"], Text(Sought)),
                (&["req_type", "value", "group_kind", "group_index"], Omit(CalculatorForm)),
            ]),
        ),
        (&["enhancements"], Children(&ENHANCEMENT)),
    ]
});
const GEM: Fields = &[(&["id", "slug", "icon"], Omit(Address)), (&["name"], Name), (&["description"], Text(Sought))];
const OPTIONAL_BUFF: Fields = &[
    (&["id", "slug", "icon"], Omit(Address)),
    (&["name"], Name),
    (&["description"], Text(Sought)),
    (&["modifiers"], Children(MODIFIER)),
];
const GUILD_BUFF: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name"], Name),
    (&["description"], Text(Sought)),
    (&["guild_level"], Figure("guild level")),
    (&["modifiers"], Children(MODIFIER)),
];
const CLICKIE: Fields = &[
    (&["id", "slug", "icon"], Omit(Address)),
    (&["name"], Name),
    (&["description", "school"], Text(Sought)),
    (&["modifiers"], Children(MODIFIER)),
];
const FILIGREE: Fields = &[
    (&["id", "slug", "icon", "set_id", "set_slug"], Omit(Address)),
    (&["name"], Name),
    (&["description", "set_name"], Text(Sought)),
    (&["menu"], Text(Details)),
    (&["modifiers"], Children(MODIFIER)),
];
