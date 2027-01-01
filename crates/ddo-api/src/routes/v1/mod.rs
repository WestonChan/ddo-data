pub(crate) mod augments;
pub(crate) mod bonuses;
pub(crate) mod buffs;
pub(crate) mod classes;
mod cost_lines;
pub(crate) mod crafting;
#[cfg(feature = "server")]
pub(crate) mod dump;
pub(crate) mod enhancement_trees;
pub(crate) mod feats;
pub(crate) mod items;
mod matching_filters;
pub(crate) mod quest_series;
pub(crate) mod quests;
pub(crate) mod races;
mod random_effects;
pub(crate) mod response_schemas;
pub(crate) mod sets;
pub(crate) mod socket_option_sets;
pub(crate) mod spells;
mod stances;
pub(crate) mod vendors_and_events;
mod version;
mod vocabularies;

use crate::docs::declare_response_examples;
use crate::state::AppState;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
pub(crate) use vocabularies::ValueVocabulary;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "DDO Tools data API",
        description = "Dungeons & Dragons Online game data, parsed from Maetrim's DDOBuilderV2 data files and served \
                       read-only. Items, augments, set bonuses, filigrees, sentient gems, feats, stances, guild \
                       and optional buffs, races, classes, enhancement trees, spells and clickies, plus the \
                       reference vocabularies they share, and the quest facts, quest chains, sagas, vendors, events and crafting recipes read from ddowiki.\n\n\
                       **Caching.** The dataset is rebuilt only when DDOBuilderV2 changes, so a response changes only \
                       with a new deployment. Each successful response carries a strong `ETag`, an \
                       `X-Dataset-Version` header naming the DDOBuilderV2 commit and \
                       `Cache-Control: public, max-age=0, must-revalidate`: revalidated on every use \
                       with `If-None-Match`, which answers 304 unless the dataset or the API build \
                       changed (the `ETag` hashes both). `Vercel-CDN-Cache-Control` and `Vercel-Cache-Tag` let \
                       Vercel's shared cache keep it for a day, then show it for up to seven more while it \
                       refreshes; every deploy clears that cache. \
                       `/v1/dump.sqlite` and the icons follow the same policy. \
                       Redirects carry the data cache policy and no `ETag`. `/v1/version` reports the current commit and carries `Cache-Control: no-cache`, so every use \
                       revalidates it. Error responses (every 4xx and 5xx, 429 included) carry \
                       `Cache-Control: no-store` and no `ETag`.\n\n\
                       **Shapes.** Entities are addressed by slugs unique within their kind. Effects, groups and stats share one slug space. Numeric ids remain accepted. Renamed slugs redirect with 308 for one year. Every list returns \
                       `{ total, limit, offset, <name>: [...] }`, and detail routes return an entity with its related collections. \
                       A row for an entity carries its own `slug` and `name`. A link to another entity is a reference `{ id, slug, name }` under its role, \
                       such as a quest's `pack`, or a list of references. A missing link is `null`. Where the kind varies, the row gives it beside the link. \
                       Socket names are the raw values accepted by filters. Item summaries and details list `packs` by name and `sets` with the main set first. \
                       Booleans are JSON booleans, absent values are `null`, and unknown slugs or ids return 404.\n\n\
                       **Query parameters.** Different filters are AND-ed. On `/v1/items`, repeat `slot`, `category`, \
                       `pack`, `set`, `quest`, `quest_chain`, `saga`, `bonus`, `attack_ability`, `damage_ability`, \
                       `material`, `socket` or `crafting_system` for any matching value; comma-separated lists are never used. \
                       `pack_match`, `set_match`, `quest_match`, `quest_chain_match`, `saga_match`, `bonus_match`, \
                       `attack_ability_match`, `damage_ability_match`, `socket_match` and `crafting_system_match` accept \
                       `any` (default) or `all`; `slot_match`, `category_match` and `material_match` return 400 \
                       because an item has one slot, category and material. Filter vocabulary counts exclude legacy items \
                       and are independent of active item filters. Ask `/v1/matching-filters` with `q` and an optional `list` path to find matching filter values. \
                       `q` searches card text and directly related names. Lists of equipment slots, \
                       weapon types, weapon abilities, item materials, damage types, augment slot types, bonus types and patrons search only names. \
                       Every typed word must match, in any order, even within a longer word. Search ignores case and punctuation. \
                       Figures contribute their values alone. Text without letters or digits applies no search. `q` takes at most 20 different words. More return 400. \
                       Without `sort`, the strongest matches come first. Exact names lead, followed by names starting with the text and other names containing every word. \
                       For other matches, the weakest word decides the rank. A word start in an enchantment, source or type ranks above \
                       a word start in other details, then figures, then member names. Matches only inside words come next. \
                       At equal strength, matches on one line come first, followed by the usual list order. \
                       On augment and option lists, including random effects, filtering to one `slot` or `option_set` puts choices matching every word in their name or what they give first. Both groups keep relevance order. \
                       Items matching their own card come before items that need a related bonus or name. All missing words must come from \
                       one set, one crafting or random choice, or one compatible augment, in that order. Choosing `sort` replaces relevance. \
                       `limit` defaults to 100 and clamps to 1–10000, or 50 for full item, effect and set views; `offset` defaults to zero \
                       and clamps to nonnegative values; `total` counts before paging. Repeat `sort` keys in priority \
                       order and prefix `-` for descending; nulls sort last in either direction. Each route lists its \
                       sort fields, and invalid or unknown query keys return 400 naming the bad key and accepted keys. \
                       A repeatable key takes at most 100 values, blank and repeated ones included; more return 400 naming the key and the count. \
                       Unknown vocabulary filter values return 400 listing every accepted value; `bonus` and `item` errors name the rejected value without that list. \
                       On `/v1/items`, `/v1/effects` and `/v1/sets`, repeat `slug` to match any current or redirected slug or numeric id; \
                       unknown slugs contribute no row, blank values apply no filter, and results follow list sort order. \
                       These lists accept `view=full` for detail records; `summary` is the default. Effect full rows accept the same \
                       carrier limits, offsets and `include_legacy` as effect detail, applied to every row; summary rows ignore them. \
                       Carrier limits default to 100 and clamp to 0–10000; zero keeps totals and returns no carrier rows.\n\n\
                       **Effects and bonuses.** An effect is one line of equipment text; its owner link carries values and \
                       sometimes a bonus type, while its bonus rows derive zero or more typed bonuses from those \
                       amounts. Stats are effects identified by `is_stat`; direct stat links carry a value and type. \
                       Groups expand one level into member stats, with the group named on each derived bonus. \
                       Item, augment and set details render effect templates in owner order. Each line has a concise \
                       `name`, a displayed `verbose_name`, and a separate prose `description`; effect detail carriers \
                       include the same line under `line`. `/v1/effects` lists \
                       effects, groups and stats in one id space; each row's `kind` and `detail_path` identify the detail route. \
                       Its `q` also finds effects through aliases and granted stat names, never stats through effect names, and \
                       returns each effect once. Item `bonus` filters accept an effect, group, tier group or stat name, or an alias name or slug, and \
                       `stat:bonus type` narrows a stat to that type. Family and stat detail page items, augments and \
                       set tiers independently with their own limit and offset parameters; each owner is one row \
                       holding every one of its lines, so a `total` matches the vocabulary row's count. \
                       Effect lists and details include `aliases`. A line may choose alias wording while keeping its canonical effect slug and description. \
                       Alias slugs redirect to the canonical effect; member-stat aliases only change display wording. \
                       Effect lines and item, augment, set, feat and effect details add `notes` for game bugs and \
                       open verification questions. Notes appear on every affected line, or at the top level when \
                       no line is affected; game-bug notes come first.\n\n\
                       **Match evidence.** Item rows, choice rows and first filter choices share filter evidence. \
                       `effects` lists positions of own effects matching `bonus`. `sets` lists granted or member sets named by `set`, \
                       as id, slug and name references. With `include_set_bonuses=true`, `set_tiers` lists sets whose tier effects match `bonus`, \
                       with each set slug, tier and effect positions. Sets and set tiers are ordered by set name, then slug and tier; \
                       each set and each set-tier pair appears once, and a set can answer both filters. Item rows also carry their three slot collections.\n\n\
                       **Item evidence.** Item list rows carry `matched` with own effect positions, member sets, matching set tiers \
                       and socket choice counts and first choices when `bonus` or `set` is present. An effective `q` adds `search` with all matching fields, effects, sets, tiers and compatible slots. \
                       Without either, `matched` is null. Otherwise `reasons` uses the fewest sources that preserve every word’s strongest match, then adds each matched filter value, grouping repeats. \
                       Each reason includes `matching_names` for words or filter names absent from its `text`. One set or choice supplies all words missing from the item. Search ignores filter inclusion switches. Join a search slot’s `words` with spaces for the picker’s `q`. \
                       Repeat `slug` on `/v1/items` to retrieve the same evidence independently of other filters or paging. \
                       `/v1/augments` lists fitting augment socket choices; `/v1/crafting-systems/{slug}/augments` and \
                       `/v1/crafting-systems/{slug}/options` list a system's crafting slot choices; `/v1/random-effects` lists rolled options. \
                       Use `slot` and, for options, `option_set` to address a slot. On choice routes without `bonus` or `set`, row evidence is null; \
                       with them each route returns only matching choices and their match evidence. \
                       Item evidence unions the contributors to each selected bonus and set; choice routes apply the request's \
                       match modes and require both filter groups. Query each selected bonus or set separately and union choice \
                       identities to reproduce an item's count and first choice. Use `sort=min_level` then `sort=name` for picker \
                       order, with nulls last and identity ties. Granted slots are not traversed for filter evidence.\n\n\
                       **Bulk.** Download `/v1/dump.sqlite` once instead of paging. Icons are at \
                       `/icons/{kind}/{icon}.png`, where `kind` is `items`, `augments`, `feats`, `enhancements`, \
                       `spells`, `classes`, `filigrees`, `sets`, `sentient-gems` or `ui` and `icon` is the row's \
                       `icon` field.\n\n\
                       Requests are rate limited per IP (5 per second, bursts of 100); a limited request gets 429 with `Retry-After` in seconds. \
                       A 503 with `Retry-After` means the API is busy: send the request again after that many seconds. \
                       A 503 whose `error` says the query was stopped carries no `Retry-After`: ask for less in one request. CORS allows any origin for GET, on error responses too, and exposes `Retry-After`.",
        license(name = "MIT")
    ),
    components(schemas(
        version::VersionDatasetResponse,
        response_schemas::MatchingFiltersResponse,
        response_schemas::MatchingFilter,
        response_schemas::FirstFilterValue,
        response_schemas::Note,
        response_schemas::NoteKind,
        response_schemas::EffectStatBonus,
        response_schemas::EffectTierPosition,
        response_schemas::EffectLine,
        response_schemas::EffectTierDetail,
        response_schemas::EffectTierStep,
        response_schemas::EffectDamage,
        response_schemas::EffectCarrierLine,
        response_schemas::EffectSetTierCarrier,
        response_schemas::AdventurePacksPageResponseAdventurePacksEntry,
        response_schemas::AdventurePacksPageResponse,
        response_schemas::AdventurePacksDetailResponseItemsEntry,
        response_schemas::AdventurePacksDetailResponse,
        response_schemas::AugmentSlotTypesPageResponseAugmentSlotTypesEntry,
        response_schemas::AugmentSlotTypesPageResponse,
        response_schemas::AugmentsPageResponseAugmentsEntry,
        response_schemas::AugmentsPageResponse,
        response_schemas::MatchEvidence,
        response_schemas::AugmentsDetailResponseAdventurePacksEntry,
        response_schemas::CraftingCost,
        response_schemas::EntityReference,
        response_schemas::ItemListDefinition,
        response_schemas::ItemRuleCondition,
        response_schemas::ItemRuleAlternative,
        response_schemas::ItemRuleDefinition,
        response_schemas::CraftingRecipe,
        response_schemas::AugmentsDetailResponseModifiersEntryRequirementsEntry,
        response_schemas::AugmentsDetailResponseModifiersEntry,
        response_schemas::AugmentsDetailResponseQuestsEntry,
        response_schemas::LootSource,
        response_schemas::AugmentsDetailResponse,
        response_schemas::BonusTypesPageResponseBonusTypesEntry,
        response_schemas::BonusTypesPageResponse,
        response_schemas::ClassesPageResponseClassesEntry,
        response_schemas::ClassesPageResponse,
        response_schemas::ClassesDetailResponseAutomaticFeatsEntry,
        response_schemas::ClassesDetailResponseFeatSlotsEntry,
        response_schemas::ClassesDetailResponseFeatsEntry,
        response_schemas::ClassesDetailResponseSpellsEntry,
        response_schemas::ClassesDetailResponse,
        response_schemas::ClickiesPageResponseClickiesEntry,
        response_schemas::ClickiesPageResponse,
        response_schemas::CraftingSystemsPageResponseCraftingSystemsEntry,
        response_schemas::CraftingSystemsPageResponse,
        response_schemas::CraftingSystemsDetailResponseIngredientsEntry,
        response_schemas::CraftingSystemsDetailResponseRecipesEntryAugmentsEntry,
        response_schemas::CraftingSystemsDetailResponseRecipesEntry,
        response_schemas::CraftingSystemsDetailResponse,
        response_schemas::DamageTypesPageResponseDamageTypesEntry,
        response_schemas::DamageTypesPageResponse,
        response_schemas::EffectsPageResponseEffectsEntryBonusTypesEntry,
        response_schemas::EffectsPageResponseEffectsEntry,
        response_schemas::EffectsPageResponse,
        response_schemas::EffectsDetailResponseAugmentsAugmentsEntry,
        response_schemas::EffectsDetailResponseAugments,
        response_schemas::EffectsDetailResponseItemsItemsEntry,
        response_schemas::EffectsDetailResponseItems,
        response_schemas::EffectsDetailResponseSetTiers,
        response_schemas::EffectsDetailResponseBonusesEntry,
        response_schemas::EffectsDetailResponse,
        response_schemas::EnhancementTreesPageResponseEnhancementTreesEntryRequirementsEntry,
        response_schemas::EnhancementTreesPageResponseEnhancementTreesEntry,
        response_schemas::EnhancementTreesPageResponse,
        response_schemas::EnhancementTreesDetailResponseEnhancementsEntryDcsEntry,
        response_schemas::EnhancementTreesDetailResponseEnhancementsEntryModifiersEntry,
        response_schemas::EnhancementTreesDetailResponseEnhancementsEntryRequirementsEntry,
        response_schemas::EnhancementTreesDetailResponseEnhancementsEntry,
        response_schemas::EnhancementTreesDetailResponseRequirementsEntry,
        response_schemas::EnhancementTreesDetailResponse,
        response_schemas::EquipmentSlotsPageResponseEquipmentSlotsEntry,
        response_schemas::EquipmentSlotsPageResponse,
        response_schemas::EventsPageResponseEventsEntry,
        response_schemas::EventsPageResponse,
        response_schemas::EventsDetailResponseItemsEntry,
        response_schemas::EventsDetailResponse,
        response_schemas::FeatsPageResponseFeatsEntry,
        response_schemas::FeatsPageResponse,
        response_schemas::FeatsDetailResponseAttack,
        response_schemas::FeatsDetailResponseAutoAcquireRequirementsEntry,
        response_schemas::FeatsDetailResponseBonusesEntry,
        response_schemas::FeatsDetailResponseConditionalGroupsEntryRequirementsEntry,
        response_schemas::FeatsDetailResponseConditionalGroupsEntry,
        response_schemas::FeatsDetailResponseDcsEntry,
        response_schemas::FeatsDetailResponseFollowOnModifiersEntry,
        response_schemas::FeatsDetailResponseModifiersEntryRequirementsEntry,
        response_schemas::FeatsDetailResponseModifiersEntry,
        response_schemas::FeatsDetailResponseRequirementsEntry,
        response_schemas::FeatsDetailResponseStancesEntry,
        response_schemas::FeatsDetailResponseSubItemsEntry,
        response_schemas::FeatsDetailResponseThisAttackModifiersEntry,
        response_schemas::FeatsDetailResponse,
        response_schemas::FiligreesPageResponseFiligreesEntryModifiersEntry,
        response_schemas::FiligreesPageResponseFiligreesEntry,
        response_schemas::FiligreesPageResponse,
        response_schemas::GuildBuffsPageResponseGuildBuffsEntryModifiersEntry,
        response_schemas::GuildBuffsPageResponseGuildBuffsEntry,
        response_schemas::GuildBuffsPageResponse,
        response_schemas::ItemMaterialsPageResponseItemMaterialsEntry,
        response_schemas::ItemMaterialsPageResponse,
        response_schemas::ItemsPageResponseItemsEntry,
        response_schemas::ItemsPageResponse,
        response_schemas::ItemsDetailResponseAdventurePacksEntry,
        response_schemas::ItemsDetailResponseArmor,
        response_schemas::SocketOptionModifier,
        response_schemas::SocketOption,
        response_schemas::ItemAugmentSocket,
        response_schemas::ItemCraftingSlot,
        response_schemas::ItemRandomEffect,
        response_schemas::ItemsDetailResponseChallengePacksEntry,
        response_schemas::ItemsDetailResponseClickiesEntry,
        response_schemas::ItemsDetailResponseCraftingSystemsEntry,
        response_schemas::ItemsDetailResponseEventsEntry,
        response_schemas::ItemsDetailResponseModifiersEntry,
        response_schemas::ItemsDetailResponseQuestChainsEntry,
        response_schemas::ItemsDetailResponseQuestsEntry,
        response_schemas::ItemsDetailResponseSagasEntry,
        response_schemas::ItemsDetailResponseSet,
        response_schemas::ItemsDetailResponseStarterRewardsEntry,
        response_schemas::ItemsDetailResponseVendorsEntry,
        response_schemas::ItemsDetailResponseWeapon,
        response_schemas::ItemsDetailResponse,
        response_schemas::ItemsFullPageEntry,
        response_schemas::ItemMatch,
        response_schemas::ItemReason,
        response_schemas::ItemReasonSource,
        response_schemas::ItemReasonFilter,
        response_schemas::ItemSlotKind,
        response_schemas::ItemSearchEvidence,
        response_schemas::SearchChoice,
        response_schemas::SearchSlot,
        response_schemas::OptionalBuffsPageResponseOptionalBuffsEntryModifiersEntryRequirementsEntry,
        response_schemas::OptionalBuffsPageResponseOptionalBuffsEntryModifiersEntry,
        response_schemas::OptionalBuffsPageResponseOptionalBuffsEntry,
        response_schemas::OptionalBuffsPageResponse,
        response_schemas::PatronsPageResponsePatronsEntry,
        response_schemas::PatronsPageResponse,
        response_schemas::QuestChainsPageResponseQuestChainsEntry,
        response_schemas::QuestChainsPageResponse,
        response_schemas::QuestChainsDetailResponseQuestsEntry,
        response_schemas::QuestChainsDetailResponseRewardsEntry,
        response_schemas::QuestChainsDetailResponse,
        response_schemas::QuestsPageResponseQuestsEntry,
        response_schemas::QuestsPageResponse,
        response_schemas::QuestsDetailResponseQuestChainsEntry,
        response_schemas::QuestsDetailResponseSagasEntry,
        response_schemas::QuestsDetailResponse,
        response_schemas::RacesPageResponseRacesEntry,
        response_schemas::RacesPageResponse,
        response_schemas::RacesDetailResponseAbilityModifiersEntry,
        response_schemas::RacesDetailResponseFeatSlotsEntry,
        response_schemas::RacesDetailResponseFeatsEntry,
        response_schemas::RacesDetailResponseGrantedFeatsEntry,
        response_schemas::RacesDetailResponse,
        response_schemas::SagasPageResponseSagasEntry,
        response_schemas::SagasPageResponse,
        response_schemas::SagasDetailResponseQuestsEntry,
        response_schemas::SagasDetailResponseRewardsEntry,
        response_schemas::SagasDetailResponse,
        response_schemas::SentientGemsPageResponseSentientGemsEntry,
        response_schemas::SentientGemsPageResponse,
        response_schemas::SetsPageResponseSetsEntry,
        response_schemas::SetsPageResponse,
        response_schemas::SetsDetailResponseAugmentsEntry,
        response_schemas::SetsDetailResponseFiligreesEntryModifiersEntry,
        response_schemas::SetsDetailResponseFiligreesEntry,
        response_schemas::SetsDetailResponseItemsEntry,
        response_schemas::SetsDetailResponseTiersEntryModifiersEntry,
        response_schemas::SetsDetailResponseTiersEntry,
        response_schemas::SetsDetailResponse,
        response_schemas::SpellsPageResponseSpellsEntry,
        response_schemas::SpellsPageResponse,
        response_schemas::SpellsDetailResponseClassesEntry,
        response_schemas::SpellsDetailResponseDamageEntry,
        response_schemas::SpellsDetailResponseDcsEntry,
        response_schemas::SpellsDetailResponse,
        response_schemas::StancesPageResponseStancesEntryRequirementsEntry,
        response_schemas::StancesPageResponseStancesEntry,
        response_schemas::StancesPageResponse,
        response_schemas::VendorsPageResponseVendorsEntry,
        response_schemas::VendorsPageResponse,
        response_schemas::VendorsDetailResponseItemsEntry,
        response_schemas::VendorsDetailResponse,
        response_schemas::WeaponAbilitiesPageResponseWeaponAbilitiesEntry,
        response_schemas::WeaponAbilitiesPageResponse,
        response_schemas::WeaponTypesPageResponseWeaponTypesEntry,
        response_schemas::WeaponTypesPageResponse,
    )),
    tags(
        (name = "meta", description = "Dataset version, schema version and row counts"),
        (name = "search", description = "Filter menus matching typed words"),
        (name = "items", description = "Equipment, its effects, sockets, vocabularies and sources"),
        (name = "augments", description = "Augments, compatible sockets, effects and crafting recipes"),
        (name = "bonuses", description = "Effect families, stats, bonus types and carrier backlinks"),
        (name = "sets", description = "Gear and filigree sets, tiers, filigrees and sentient gems"),
        (name = "crafting", description = "Crafting systems, ingredients and recipes"),
        (name = "quests", description = "Quests, challenges, packs, patrons, chains and sagas"),
        (name = "sources", description = "Vendors and events that offer equipment"),
        (name = "spells", description = "Spells and item clickies"),
        (name = "feats", description = "Feats and their requirements, attacks and modifiers"),
        (name = "enhancements", description = "Enhancement, epic destiny and reaper trees"),
        (name = "classes", description = "Class progression, feats and spell lists"),
        (name = "races", description = "Playable races, traits and granted feats"),
        (name = "stances", description = "Standalone toggleable combat stances"),
        (name = "buffs", description = "Guild buffs and optional planner buffs"),
        (name = "bulk", description = "Complete SQLite dataset download")
    )
)]
struct ApiDoc;

declare_response_examples! { "v1":
    ("/v1/version", "version"),
    ("/v1/matching-filters","matching-filters"),
    ("/v1/bonus-types", "bonus-types"),
    ("/v1/effects", "effects", "summary"),
    ("/v1/effects", "effects_full", "full"),
    ("/v1/effects/{slug}", "effects_slug"),
    ("/v1/equipment-slots", "equipment-slots"),
    ("/v1/weapon-types", "weapon-types"),
    ("/v1/weapon-abilities", "weapon-abilities"),
    ("/v1/item-materials", "item-materials"),
    ("/v1/damage-types", "damage-types"),
    ("/v1/augment-slot-types", "augment-slot-types"),
    ("/v1/augment-slot-types/{slug}", "augment-slot-types_slug"),
    ("/v1/socket-option-sets", "socket-option-sets"),
    ("/v1/random-effects", "random-effects"),
    ("/v1/socket-option-sets/{slug}", "socket-option-sets_slug"),
    ("/v1/adventure-packs", "adventure-packs"),
    ("/v1/adventure-packs/{slug}", "adventure-packs_slug"),
    ("/v1/patrons", "patrons"),
    ("/v1/quests", "quests"),
    ("/v1/quests/{slug}", "quests_slug", "chain"),
    ("/v1/quests/{slug}", "quests_offer_slug", "offer"),
    ("/v1/quest-chains", "quest-chains"),
    ("/v1/quest-chains/{slug}", "quest-chains_slug"),
    ("/v1/sagas", "sagas"),
    ("/v1/sagas/{slug}", "sagas_slug"),
    ("/v1/vendors", "vendors"),
    ("/v1/vendors/{slug}", "vendors_slug"),
    ("/v1/events", "events"),
    ("/v1/events/{slug}", "events_slug"),
    ("/v1/items", "items", "summary"),
    ("/v1/items", "items_full", "full"),
    ("/v1/items/{slug}", "items_slug", "jewelry"),
    ("/v1/items/{slug}", "items_weapon_slug", "weapon"),
    ("/v1/augments", "augments"),
    ("/v1/augments/{slug}", "augments_slug"),
    ("/v1/crafting-systems", "crafting-systems"),
    ("/v1/crafting-systems/{slug}", "crafting-systems_slug"),
    ("/v1/crafting-systems/{slug}/options", "crafting-system-options"),
    ("/v1/crafting-systems/{slug}/augments", "crafting-system-augments"),
    ("/v1/sets", "sets", "summary"),
    ("/v1/sets", "sets_full", "full"),
    ("/v1/sets/{slug}", "sets_slug"),
    ("/v1/filigrees", "filigrees"),
    ("/v1/sentient-gems", "sentient-gems"),
    ("/v1/feats", "feats"),
    ("/v1/feats/{slug}", "feats_slug"),
    ("/v1/stances", "stances"),
    ("/v1/guild-buffs", "guild-buffs"),
    ("/v1/optional-buffs", "optional-buffs"),
    ("/v1/races", "races"),
    ("/v1/races/{slug}", "races_slug"),
    ("/v1/classes", "classes"),
    ("/v1/classes/{slug}", "classes_slug"),
    ("/v1/enhancement-trees", "enhancement-trees"),
    ("/v1/enhancement-trees/{slug}", "enhancement-trees_slug"),
    ("/v1/spells", "spells"),
    ("/v1/spells/{slug}", "spells_slug"),
    ("/v1/clickies", "clickies"),
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut document = ApiDoc::openapi();
    document
        .extensions
        .get_or_insert_default()
        .insert("x-search-word-cases".to_owned(), serde_json::json!(ddo_model::search_words::WORD_CASES));
    document
}

pub(crate) fn router() -> OpenApiRouter<AppState> {
    list_routes().merge(matching_filters::router())
}

fn list_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .merge(version::router())
        .merge(items::router())
        .merge(augments::router())
        .merge(crafting::router())
        .merge(socket_option_sets::router())
        .merge(random_effects::router())
        .merge(sets::router())
        .merge(feats::router())
        .merge(stances::router())
        .merge(buffs::router())
        .merge(races::router())
        .merge(classes::router())
        .merge(enhancement_trees::router())
        .merge(spells::router())
        .merge(bonuses::router())
        .merge(quests::router())
        .merge(quest_series::router())
        .merge(vendors_and_events::router())
}
