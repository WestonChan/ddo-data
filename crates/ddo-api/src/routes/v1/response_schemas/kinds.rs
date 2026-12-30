use super::super::bonuses::EFFECT_KINDS;
use ddo_model::enums::{
    CostLineKind, CraftingUnlockKind, EnhancementTreeKind, EntityKind, FeatSource, SlotTypeKind, SourceKind,
    StationKind,
};
use std::collections::HashMap;
use std::sync::LazyLock;
use utoipa::openapi::schema::{ObjectBuilder, SchemaType, Type};
use utoipa::ToSchema;

pub(crate) struct KindRule {
    pub tag: &'static str,
    pub target: Target,
}

pub(crate) enum Target {
    Row(Vec<(Option<String>, Option<EntityKind>)>),
    Fields(&'static [&'static str], Vec<(&'static str, Option<EntityKind>)>),
    Classified(Option<&'static str>, EntityKind, Vec<&'static str>),
}

fn distinct<T: PartialEq>(cases: impl Iterator<Item = T>) -> Vec<T> {
    let mut values = Vec::new();
    for value in cases {
        if !values.contains(&value) {
            values.push(value);
        }
    }
    values
}

impl KindRule {
    pub(crate) fn values(&self) -> Vec<Option<&str>> {
        match &self.target {
            Target::Row(cases) => distinct(cases.iter().map(|(value, _)| value.as_deref())),
            Target::Fields(_, cases) => distinct(cases.iter().map(|(value, _)| Some(*value))),
            Target::Classified(_, _, values) => values.iter().copied().map(Some).collect(),
        }
    }
}

pub(super) fn tag<T: ToSchema>() -> ObjectBuilder {
    let values = KIND_RULES[T::name().as_ref()].values();
    let ty =
        if values.contains(&None) { SchemaType::from_iter([Type::String, Type::Null]) } else { Type::String.into() };
    ObjectBuilder::new().schema_type(ty).enum_values(Some(values))
}

pub(super) fn row_kinds<T: ToSchema>() -> Vec<EntityKind> {
    match &KIND_RULES[T::name().as_ref()].target {
        Target::Row(cases) => distinct(cases.iter().filter_map(|(_, kind)| *kind)),
        Target::Classified(None, kind, _) => vec![*kind],
        _ => panic!("{} has no row kind rule", T::name()),
    }
}

fn tagged_row<T: ToSchema>() -> Target {
    let schema = serde_json::to_value(T::schema()).unwrap();
    let variants = schema["oneOf"].as_array().expect("tagged row variants");
    Target::Row(
        variants
            .iter()
            .map(|variant| {
                let fields = &variant["properties"];
                let tag = fields["kind"]["enum"][0].as_str().expect("variant kind");
                let kind = fields.get("slug").map(|slug| {
                    let [kind]: [EntityKind; 1] =
                        serde_json::from_value(slug["x-entity-kinds"].clone()).expect("one kind per variant");
                    kind
                });
                (Some(tag.to_owned()), kind)
            })
            .collect(),
    )
}

pub(crate) const FEAT_SOURCES: &[(&str, Option<EntityKind>)] = &[
    (FeatSource::Class.as_str(), Some(EntityKind::Class)),
    (FeatSource::Race.as_str(), Some(EntityKind::Race)),
    (FeatSource::Standard.as_str(), None),
];

pub(crate) static KIND_RULES: LazyLock<HashMap<&str, KindRule>> = LazyLock::new(|| {
    use EntityKind::*;
    use Target::*;
    let mut rules = HashMap::new();
    for name in [stringify!(FeatsPageResponseFeatsEntry), stringify!(FeatsDetailResponse)] {
        rules.insert(name, KindRule { tag: "source_kind", target: Fields(&["source"], FEAT_SOURCES.to_vec()) });
    }
    rules.insert(
        stringify!(EffectsDetailResponseBonusesEntry),
        KindRule {
            tag: "target_kind",
            target: Classified(
                Some("target"),
                Effect,
                EFFECT_KINDS.into_iter().filter(|kind| *kind != "effect").collect(),
            ),
        },
    );
    let mut kind = |name, target| {
        rules.insert(name, KindRule { tag: "kind", target });
    };
    kind(
        stringify!(ItemsDetailResponseClickiesEntry),
        Row(vec![(Some("clickie".into()), Some(Clickie)), (Some("spell".into()), Some(Spell)), (None, None)]),
    );
    kind(
        stringify!(CostLine),
        Row(CostLineKind::ALL
            .iter()
            .map(|key| (Some(key.as_str().into()), Some(EntityKind::from_table_name(key.table_name()).unwrap())))
            .collect()),
    );
    kind(
        stringify!(LootSource),
        Row(SourceKind::ALL
            .iter()
            .map(|key| {
                (Some(key.as_str().into()), key.entity_table().map(|table| EntityKind::from_table_name(table).unwrap()))
            })
            .collect()),
    );
    kind(
        stringify!(CraftingUnlockResponse),
        Fields(
            &["quest", "pack", "patron", "item", "crafting_ingredient", "feat"],
            CraftingUnlockKind::ALL
                .into_iter()
                .flat_map(|key| {
                    use CraftingUnlockKind as Unlock;
                    let targets: &[Option<EntityKind>] = match key {
                        Unlock::Quest | Unlock::RaidFlagging => &[Some(Quest)],
                        Unlock::Pack => &[Some(AdventurePack)],
                        Unlock::Favor => &[Some(Patron)],
                        Unlock::KeptItem => &[Some(Item), Some(CraftingIngredient)],
                        Unlock::Feat => &[Some(Feat)],
                        Unlock::Level
                        | Unlock::GuildAmenity
                        | Unlock::CraftingLevel
                        | Unlock::ReaperExperience
                        | Unlock::Other => &[None],
                    };
                    targets.iter().map(move |&target| (key.as_str(), target))
                })
                .collect(),
        ),
    );
    kind(stringify!(SearchChoice), tagged_row::<super::SearchChoice>());
    kind(stringify!(MatchedSlotChoice), tagged_row::<super::MatchedSlotChoice>());
    kind(stringify!(ItemReasonSource), tagged_row::<super::ItemReasonSource>());
    let mut classified = |names: &[&'static str], entity, values: Vec<&'static str>| {
        for &name in names {
            kind(name, Classified(None, entity, values.clone()));
        }
    };
    classified(&[stringify!(CraftingStationResponse)], CraftingStation, StationKind::ALL.map(|k| k.as_str()).to_vec());
    classified(
        &[stringify!(SocketResponse), stringify!(AugmentSlotTypesPageResponseAugmentSlotTypesEntry)],
        AugmentSlotType,
        SlotTypeKind::ALL.map(|k| k.as_str()).to_vec(),
    );
    classified(
        &[stringify!(EnhancementTreesDetailResponse), stringify!(EnhancementTreesPageResponseEnhancementTreesEntry)],
        EnhancementTree,
        EnhancementTreeKind::ALL.iter().map(|k| k.as_str()).collect(),
    );
    classified(
        &[
            stringify!(EffectsDetailResponse),
            stringify!(EffectsPageResponseEffectsEntry),
            "EffectsPageResponse.effects",
        ],
        Effect,
        EFFECT_KINDS.to_vec(),
    );
    rules
});
