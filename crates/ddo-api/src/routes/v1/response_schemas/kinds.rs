use ddo_model::enums::{CostLineKind, CraftingUnlockKind, EntityKind, FeatSource, SourceKind};
use std::collections::HashMap;
use std::sync::LazyLock;

pub(crate) struct KindRule {
    pub tag: &'static str,
    pub target: Target,
}

pub(crate) enum Target {
    Row(Vec<(Option<&'static str>, Option<EntityKind>)>),
    Fields(&'static [&'static str], Vec<(&'static str, Option<EntityKind>)>),
    Classified(Option<&'static str>, EntityKind),
}

pub(super) fn row_kinds(name: &str) -> Vec<EntityKind> {
    let Target::Row(cases) = &KIND_RULES[name].target else { panic!("{name} has no row kind rule") };
    let mut kinds = Vec::new();
    for kind in cases.iter().filter_map(|(_, kind)| *kind) {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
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
        KindRule { tag: "target_kind", target: Classified(Some("target"), Effect) },
    );
    let mut kind = |name, target| {
        rules.insert(name, KindRule { tag: "kind", target });
    };
    kind(
        stringify!(ItemsDetailResponseClickiesEntry),
        Row(vec![(Some("clickie"), Some(Clickie)), (Some("spell"), Some(Spell)), (None, None)]),
    );
    kind(
        stringify!(CostLine),
        Row(CostLineKind::ALL
            .iter()
            .map(|key| (Some(key.as_str()), Some(EntityKind::from_table_name(key.table_name()).unwrap())))
            .collect()),
    );
    kind(
        stringify!(LootSource),
        Row(SourceKind::ALL
            .iter()
            .map(|key| {
                (Some(key.as_str()), key.entity_table().map(|table| EntityKind::from_table_name(table).unwrap()))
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
    for name in [stringify!(SearchChoice), stringify!(MatchedSlotChoice)] {
        kind(name, Row(vec![(Some("augment"), Some(Augment)), (Some("option"), None)]));
    }
    kind(
        stringify!(ItemReasonSource),
        Row(vec![(Some("set"), Some(Set)), (Some("choice"), None), (Some("effect"), None), (Some("field"), None)]),
    );
    for (name, entity) in [
        (stringify!(CraftingStationResponse), CraftingStation),
        (stringify!(SocketResponse), AugmentSlotType),
        (stringify!(AugmentSlotTypesPageResponseAugmentSlotTypesEntry), AugmentSlotType),
        (stringify!(EnhancementTreesDetailResponse), EnhancementTree),
        (stringify!(EnhancementTreesPageResponseEnhancementTreesEntry), EnhancementTree),
        (stringify!(EffectsDetailResponse), Effect),
        (stringify!(EffectsPageResponseEffectsEntry), Effect),
        ("EffectsPageResponse.effects", Effect),
    ] {
        kind(name, Classified(None, entity));
    }
    rules
});
