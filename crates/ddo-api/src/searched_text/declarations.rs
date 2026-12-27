use ddo_model::enums::SearchedKind;
use ddo_model::search_words::Section::{self, *};
use LeftOut::*;
use Rule::*;

pub(super) type Fields = &'static [(&'static [&'static str], Rule)];

#[derive(Clone, Copy)]
pub(super) enum LeftOut {
    Address,
    Repeats,
    AboutAnotherThing,
    TwoStepsAway,
    CalculatorForm,
    CountOnly,
    RecordKeeping,
    MatchedThroughItsOwnText,
}

#[derive(Clone, Copy)]
pub(super) enum Rule {
    Name,
    Text(Section),
    Flag(Section, &'static str),
    Figure(&'static str),
    EffectNames,
    BonusType(Section),
    Template,
    DropWithoutSources,
    Children(Fields),
    Enchantment(Fields),
    Omit(LeftOut),
    OmitChildren(LeftOut, Fields),
}

impl Rule {
    pub(super) fn omission(self) -> Option<LeftOut> {
        match self {
            Self::Omit(reason) | Self::OmitChildren(reason, _) => Some(reason),
            _ => None,
        }
    }
    pub(super) fn children(self) -> Option<Fields> {
        match self {
            Children(fields) | Enchantment(fields) | OmitChildren(_, fields) => Some(fields),
            _ => None,
        }
    }
}

pub(super) fn fields(kind: SearchedKind) -> Fields {
    match kind {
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
const COST: Fields = &[
    (&["name"], Text(Details)),
    (&["id", "slug"], Omit(Address)),
    (&["quantity"], Omit(CountOnly)),
    (&["kind", "tier"], Omit(RecordKeeping)),
];
const RECIPE: Fields = &[
    (&["system", "recipe_group", "option"], Text(Details)),
    (&["cost"], Children(COST)),
    (&["consumed_outputs"], Omit(CountOnly)),
    (&["tier"], Omit(RecordKeeping)),
];
const SOURCE: Fields = &[
    (&["id", "slug", "wiki_url"], Omit(Address)),
    (&["name", "loot_type"], Text(Sought)),
    (&["is_rare"], Flag(Sought, "rare")),
    (&["chest", "tier"], Text(Details)),
    (&["character_level"], Omit(Repeats)),
    (&["kind", "no_recipe_reason"], Omit(RecordKeeping)),
    (&["price"], Children(PRICE)),
    (&["recipes"], Children(RECIPE)),
];
const QUEST: Fields = &[
    (&["id", "slug"], Omit(Address)),
    (&["name", "is_rare", "loot_type", "chest"], Omit(Repeats)),
    (&["is_raid", "is_free_to_play", "level", "epic_level", "difficulties", "patron"], Omit(AboutAnotherThing)),
    (&["pack"], Text(Sought)),
];
const PACK: Fields =
    &[(&["id", "slug", "wiki_url"], Omit(Address)), (&["name", "is_rare", "chest", "loot_type"], Omit(Repeats))];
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
    (&["effects"], Enchantment(EFFECT)),
    (&["sets"], Children(&[(&["id", "slug", "icon"], Omit(Address)), (&["name"], Text(Gives))])),
    (&["set"], OmitChildren(Repeats, &[(&["id", "slug", "name", "icon"], Omit(Repeats))])),
    (&["set_name"], Omit(Repeats)),
    (&["description", "material", "race_required"], Text(Details)),
    (&["is_minor_artifact"], Flag(Details, "minor artifact")),
    (&["is_legacy"], Flag(Details, "legacy")),
    (&["minimum_level"], Figure("minimum level")),
    (&["enhancement_bonus"], Figure("enhancement bonus")),
    (&["accepts_sentience"], Omit(CalculatorForm)),
    (&["notes"], Children(NOTE)),
    (&["modifiers"], Children(MODIFIER)),
    (
        &["weapon"],
        Children(&[
            (&["weapon_type", "proficiency", "handedness"], Text(Sought)),
            (&["attack_abilities", "damage_abilities", "dr_bypass"], Text(Details)),
            (&["damage"], Figure("damage")),
            (&["critical"], Figure("critical")),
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
            (&["label", "name"], Text(Details)),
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
    (&["drop_location"], DropWithoutSources),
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
    (&["effects"], Enchantment(EFFECT)),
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
    (&["is_filigree_set"], Omit(CalculatorForm)),
    (
        &["tiers"],
        Children(&[
            (&["equipped_count"], Figure("equipped count")),
            (&["effects"], Enchantment(EFFECT)),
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
    (&["effects"], Enchantment(EFFECT)),
    (&["sets"], Children(GIVEN_SET)),
    (&["min_level"], Figure("minimum level")),
    (&["modifiers"], Children(MODIFIER)),
    (&["grants_sockets"], Children(SOCKET)),
    (
        &["crafting"],
        Children(&[
            (&["cost"], Children(COST)),
            (&["system", "option", "recipe_group", "tier"], Omit(AboutAnotherThing)),
            (&["consumed_outputs"], Omit(CountOnly)),
            (&["upgrades_items"], OmitChildren(Repeats, REFERENCE)),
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
static OPTION: std::sync::LazyLock<Vec<(&'static [&'static str], Rule)>> =
    std::sync::LazyLock::new(|| [SOCKET_OPTION, OPTION_CONTEXT].concat());

const CARRIER_LINE: [(&[&str], Rule); 3] = [
    (
        &["amount_source", "bonus_type", "effect", "effect_id", "effect_slug", "scale", "value", "value2"],
        Omit(CountOnly),
    ),
    (&["bonuses"], Children(LINE_BONUS)),
    (&["line"], Children(EFFECT)),
];
const fn carrier(extra: &'static [&'static str]) -> [(&'static [&'static str], Rule); 6] {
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
    (&["kind", "category"], Text(Details)),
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
