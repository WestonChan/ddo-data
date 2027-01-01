use crate::enums::{
    AbilityOwner, ArmorType, CorrectionKind, CostLineKind, CraftingTier, EnhancementTreeKind, FeatSource, Handedness,
    ItemCategory, ItemFact, LootType, ModifierSource, Provenance, RequirementGroupKind, RequirementOwner, SagaTier,
    SaveProgression,
};
use std::sync::LazyLock;

pub const SCHEMA_VERSION: i64 = 57;

pub const CRAFTING_INGREDIENT_USES: &str = "SELECT cost.ingredient_id,recipe.system_id FROM crafting_recipe_ingredients cost JOIN crafting_recipes recipe ON recipe.id=cost.recipe_id WHERE cost.ingredient_id IS NOT NULL
            UNION SELECT cost.ingredient_id,recipe_group.system_id FROM crafting_recipe_group_costs cost JOIN crafting_recipe_groups recipe_group ON recipe_group.id=cost.recipe_group_id WHERE cost.ingredient_id IS NOT NULL
            UNION SELECT yields_ingredient_id,system_id FROM crafting_recipes WHERE yields_ingredient_id IS NOT NULL
            UNION SELECT gate.crafting_ingredient_id,COALESCE(gate.system_id,recipe.system_id,station.system_id) FROM crafting_unlocks gate LEFT JOIN crafting_recipes recipe ON recipe.id=gate.recipe_id LEFT JOIN crafting_system_stations station ON station.station_id=gate.station_id WHERE gate.crafting_ingredient_id IS NOT NULL AND COALESCE(gate.system_id,recipe.system_id,station.system_id) IS NOT NULL";

pub static COST_LINE_REFERENCE_COLUMNS: LazyLock<String> = LazyLock::new(|| {
    let kinds = CostLineKind::ALL
        .iter()
        .map(|kind| format!("WHEN cost.{} IS NOT NULL THEN '{}'", kind.column(), kind.as_str()))
        .collect::<Vec<_>>()
        .join(" ");
    let references = ["name", "id", "slug"]
        .into_iter()
        .map(|field| {
            let values = CostLineKind::ALL
                .iter()
                .map(|kind| format!("accepted_{}.{field}", kind.as_str()))
                .collect::<Vec<_>>()
                .join(",");
            format!("COALESCE({values}) AS {field}")
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("CASE {kinds} END AS kind,{references}")
});

pub static COST_LINE_REFERENCE_JOINS: LazyLock<String> = LazyLock::new(|| {
    CostLineKind::ALL
        .iter()
        .map(|kind| {
            format!(
                "LEFT JOIN {} accepted_{label} ON accepted_{label}.id=cost.{}",
                kind.table_name(),
                kind.column(),
                label = kind.as_str()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
});

fn sql_in_clause<'a>(allowed_values: impl Iterator<Item = &'a str>) -> String {
    let quoted_values: Vec<String> = allowed_values.map(|value| format!("'{value}'")).collect();
    format!("IN ({})", quoted_values.join(", "))
}

fn cost_reference_schema(kinds: impl Iterator<Item = CostLineKind>) -> String {
    let kinds = kinds.collect::<Vec<_>>();
    let columns = kinds
        .iter()
        .map(|kind| format!("{} INTEGER REFERENCES {}(id) ON DELETE CASCADE", kind.column(), kind.table_name()))
        .collect::<Vec<_>>()
        .join(",\n    ");
    let present = kinds.iter().map(|kind| format!("({} IS NOT NULL)", kind.column())).collect::<Vec<_>>().join(" + ");
    format!("{columns},\n    CHECK ({present} = 1)")
}

static DDL: LazyLock<String> = LazyLock::new(|| {
    let searched_kind = sql_in_clause(crate::enums::SearchedKind::ALL.iter().map(|kind| kind.table_name()));
    let entity_kind = sql_in_clause(crate::enums::EntityKind::ALL.iter().map(|kind| kind.as_str()));
    let item_category = sql_in_clause(ItemCategory::ALL.iter().map(|c| c.as_str()));
    let item_fact = sql_in_clause(ItemFact::ALL.iter().map(|fact| fact.as_str()));
    let item_fact_matches = ItemFact::ALL
        .iter()
        .map(|fact| format!("(condition.fact = '{}' AND ({}))", fact.as_str(), fact.predicate_sql()))
        .collect::<Vec<_>>()
        .join(" OR ");
    let provenance = sql_in_clause(Provenance::ALL.iter().map(|s| s.as_str()));
    let handedness = sql_in_clause(Handedness::ALL.iter().map(|h| h.as_str()));
    let armor_type = sql_in_clause(ArmorType::ALL.iter().map(|a| a.as_str()));
    let loot_type = sql_in_clause(LootType::ALL.iter().map(|l| l.as_str()));
    let modifier_source = sql_in_clause(ModifierSource::ALL.iter().map(|s| s.as_str()));
    let requirement_owner = sql_in_clause(RequirementOwner::ALL.iter().map(|o| o.as_str()));
    let feat_source = sql_in_clause(FeatSource::ALL.iter().map(|f| f.as_str()));
    let ability_owner = sql_in_clause(AbilityOwner::ALL.iter().map(|o| o.as_str()));
    let save_progression = sql_in_clause(SaveProgression::ALL.iter().map(|s| s.as_str()));
    let tree_kind = sql_in_clause(EnhancementTreeKind::ALL.iter().map(|k| k.as_str()));
    let requirement_group = sql_in_clause(RequirementGroupKind::ALL.iter().map(|g| g.as_str()));
    let crafting_unlock_kind = sql_in_clause(crate::enums::CraftingUnlockKind::ALL.iter().map(|kind| kind.as_str()));
    let station_kind = sql_in_clause(crate::enums::StationKind::ALL.iter().map(|kind| kind.as_str()));
    let crafting_slot_order = sql_in_clause(crate::enums::CraftingSlotOrder::ALL.iter().map(|order| order.as_str()));
    let crafting_tier = sql_in_clause(CraftingTier::ALL.iter().map(|t| t.as_str()));
    let crafting_cost_references = cost_reference_schema(CostLineKind::crafting_kinds());
    let vendor_cost_references = cost_reference_schema(CostLineKind::ALL.iter().copied());
    let vendor_cost_uniqueness = CostLineKind::ALL
        .iter()
        .map(|kind| format!("UNIQUE (offer_id, {})", kind.column()))
        .collect::<Vec<_>>()
        .join(",\n    ");
    let crafting_cost_columns = CostLineKind::crafting_kinds().map(CostLineKind::column).collect::<Vec<_>>().join(", ");
    let crafting_cost_projection =
        CostLineKind::crafting_kinds().map(|kind| format!("cost.{}", kind.column())).collect::<Vec<_>>().join(", ");
    let item_input_cost = CostLineKind::crafting_kinds()
        .filter(|kind| kind.is_item_input())
        .map(|kind| format!("cost.{} IS NOT NULL", kind.column()))
        .collect::<Vec<_>>()
        .join(" OR ");
    let item_rule_column = CostLineKind::ItemRule.column();
    let upgraded_items = "SELECT recipe_group.system_id, socket.item_id FROM crafting_recipe_groups recipe_group JOIN item_augment_slots socket ON socket.slot_id = recipe_group.slot_id";
    let correction_kind = sql_in_clause(CorrectionKind::ALL.iter().map(|k| k.as_str()));
    let saga_tier = sql_in_clause(SagaTier::ALL.iter().map(|t| t.as_str()));
    let quest_series_columns = format!(
        "name     TEXT    NOT NULL UNIQUE,
    pack_id  INTEGER REFERENCES adventure_packs(id),
    provenance TEXT  NOT NULL CHECK (provenance {provenance}),
    wiki_url TEXT    NOT NULL"
    );
    let quest_series_quest_columns = "quest_id   INTEGER NOT NULL REFERENCES quests(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,";
    let source_owner = |prefix: &str, kind: &str| {
        format!("CAST(CASE {prefix}owner_kind WHEN '{kind}' THEN {prefix}owner_id END AS INTEGER)")
    };
    let source_owner_indexes = crate::enums::SourceKind::ALL
        .iter()
        .flat_map(|kind| {
            ["item", "augment"].map(|owner| {
                let table = kind.table_name();
                let expression = source_owner("", owner);
                format!("CREATE INDEX IF NOT EXISTS idx_{table}_{owner} ON {table}({expression});")
            })
        })
        .collect::<Vec<_>>()
        .join("\n");
    let quest_source_id = "owned.id * 9 + 0";
    let vendor_source_id = "owned.id * 9 + 6";
    let event_source_id = "owned.id * 9 + 7";
    let source_item = source_owner("owned.", "item");
    let source_augment = source_owner("owned.", "augment");
    let source_owner_deletions = [("items", "item"), ("augments", "augment")].map(|(owner_table, owner_kind)| {
        let deletions = crate::enums::SourceKind::ALL.iter()
            .map(|kind| format!("DELETE FROM {} WHERE owner_kind = '{owner_kind}' AND owner_id = OLD.id;", kind.table_name()))
            .collect::<Vec<_>>().join("\n");
        format!("CREATE TRIGGER IF NOT EXISTS {owner_table}_delete_sources AFTER DELETE ON {owner_table} BEGIN {deletions} END;")
    }).join("\n");
    let owner_links = crate::enums::EffectOwner::ALL.iter().map(|owner| {
        let kind = owner.as_str();
        let (table, owner_column) = owner.table();
        format!("SELECT '{kind}' AS owner_kind, {owner_column} AS owner_id, effect_id, bonus_type_id, value, value2, sort_order AS effect_link_order FROM {table}")
    })
    .collect::<Vec<_>>()
    .join(" UNION ALL ");
    let amount_expression = "CASE eb.amount_from WHEN 0 THEN eb.constant WHEN 1 THEN COALESCE(j.value, e.default_value) ELSE COALESCE(j.value2, e.default_value2) END";
    let rounded_amount = crate::effect_amount::rounded_amount_sql(amount_expression, "eb.scale", "eb.rounding");
    let owner_bonuses_sql = format!(
        "CREATE VIEW IF NOT EXISTS owner_bonuses AS
         WITH links AS ({owner_links})
         SELECT j.owner_kind, j.owner_id, e.id AS stat_id, j.bonus_type_id,
                COALESCE(j.value, e.default_value) AS amount, NULL AS via_effect_id,
                CASE WHEN j.value IS NOT NULL THEN 'owner' ELSE 'default' END AS amount_source,
                1.0 AS scale, j.effect_link_order, NULL AS group_effect_id,
                0 AS effect_bonus_order, 0 AS group_member_order
           FROM links j JOIN effects e ON e.id = j.effect_id
          WHERE e.is_stat = 1 AND COALESCE(j.value, e.default_value) IS NOT NULL
            AND COALESCE(j.value, e.default_value) <> 0
         UNION ALL
         SELECT j.owner_kind, j.owner_id, COALESCE(member.target_effect_id, eb.target_effect_id),
                COALESCE(eb.bonus_type_id, j.bonus_type_id),
                {rounded_amount} AS amount, e.id AS via_effect_id,
                CASE WHEN eb.amount_from = 0 THEN 'constant'
                     WHEN eb.amount_from = 1 AND j.value IS NULL THEN 'default'
                     WHEN eb.amount_from = 2 AND j.value2 IS NULL THEN 'default'
                     ELSE 'owner' END AS amount_source,
                eb.scale, j.effect_link_order,
                CASE WHEN e.is_group = 1 THEN e.id WHEN target.is_group = 1 THEN target.id END AS group_effect_id,
                eb.sort_order AS effect_bonus_order, COALESCE(member.sort_order, 0) AS group_member_order
           FROM links j JOIN effects e ON e.id = j.effect_id
           JOIN effect_bonuses eb ON eb.effect_id = e.id
           JOIN effects target ON target.id = eb.target_effect_id
           LEFT JOIN effect_bonuses member ON member.effect_id = target.id AND target.is_group = 1
          WHERE e.is_stat = 0 AND (target.is_stat = 1 OR member.target_effect_id IS NOT NULL)
            AND ({amount_expression}) IS NOT NULL AND {rounded_amount} <> 0;"
    );
    format!(
        r#"
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS schema_version (
    version    INTEGER NOT NULL,
    applied_at TEXT    NOT NULL DEFAULT (datetime('now'))
);

-- Which upstream commit the game data was parsed from, and when.
CREATE TABLE IF NOT EXISTS dataset_version (
    upstream_sha TEXT NOT NULL,
    built_at     TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS citations (
    owner_kind TEXT NOT NULL,
    owner_id INTEGER NOT NULL,
    field TEXT NOT NULL,
    url TEXT,
    in_game INTEGER NOT NULL DEFAULT 0 CHECK (in_game IN (0, 1)),
    read TEXT NOT NULL,
    note TEXT,
    CHECK ((url IS NOT NULL AND in_game = 0) OR (url IS NULL AND in_game = 1)),
    PRIMARY KEY (owner_kind, owner_id, field, url)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_citations_in_game ON citations(owner_kind, owner_id, field) WHERE in_game = 1;

CREATE TABLE IF NOT EXISTS game_bug_corrections (
    id INTEGER PRIMARY KEY,
    owner_kind TEXT NOT NULL,
    owner_id INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind {correction_kind}),
    field TEXT NOT NULL,
    qualifier TEXT NOT NULL DEFAULT '',
    intended_value TEXT NOT NULL,
    skip_description_check INTEGER NOT NULL DEFAULT 0 CHECK (skip_description_check IN (0, 1)),
    reason TEXT NOT NULL,
    url TEXT,
    in_game INTEGER NOT NULL DEFAULT 0 CHECK (in_game IN (0, 1)),
    read TEXT NOT NULL,
    CHECK ((url IS NOT NULL AND in_game = 0) OR (url IS NULL AND in_game = 1)),
    UNIQUE (owner_kind, owner_id, kind, qualifier, field)
);

CREATE TABLE IF NOT EXISTS verification_requests (
    id INTEGER PRIMARY KEY,
    owner_kind TEXT NOT NULL,
    owner_id INTEGER NOT NULL,
    kind TEXT CHECK (kind {correction_kind}),
    field TEXT NOT NULL DEFAULT '',
    qualifier TEXT NOT NULL DEFAULT '',
    question TEXT NOT NULL CHECK (trim(question) <> ''),
    assumed_value TEXT NOT NULL,
    raised TEXT NOT NULL,
    CHECK ((kind IS NULL AND field = '' AND qualifier = '') OR (kind IS NOT NULL AND field <> '')),
    UNIQUE (owner_kind, owner_id, kind, field, qualifier)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_verification_requests_whole_entity
    ON verification_requests(owner_kind, owner_id) WHERE kind IS NULL;

CREATE TABLE IF NOT EXISTS verification_request_sources (
    request_id INTEGER NOT NULL REFERENCES verification_requests(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    says TEXT NOT NULL CHECK (trim(says) <> ''),
    url TEXT,
    in_game INTEGER NOT NULL DEFAULT 0 CHECK (in_game IN (0, 1)),
    read TEXT NOT NULL,
    CHECK ((url IS NOT NULL AND in_game = 0) OR (url IS NULL AND in_game = 1)),
    PRIMARY KEY (request_id, sort_order)
);

CREATE TABLE IF NOT EXISTS note_lines (
    note_kind TEXT NOT NULL CHECK (note_kind IN ('game_bug', 'unverified')),
    note_id INTEGER NOT NULL,
    owner_kind TEXT NOT NULL,
    owner_id INTEGER NOT NULL,
    link_sort_order INTEGER NOT NULL,
    PRIMARY KEY (note_kind, note_id, owner_kind, owner_id, link_sort_order)
);

CREATE TABLE IF NOT EXISTS removed_entities (
    owner_kind TEXT NOT NULL,
    owner_id INTEGER NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    reason TEXT NOT NULL,
    url TEXT NOT NULL,
    read TEXT NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, kind, name)
);

CREATE TABLE IF NOT EXISTS pack_exceptions (
    pack_name TEXT NOT NULL,
    rule TEXT NOT NULL,
    row_index INTEGER NOT NULL,
    entity_kind TEXT NOT NULL,
    entity_name TEXT NOT NULL,
    reason TEXT,
    url TEXT NOT NULL,
    read TEXT,
    PRIMARY KEY (pack_name, rule, entity_kind, entity_name)
);

CREATE TABLE IF NOT EXISTS source_aliases (
    kind TEXT NOT NULL,
    row_index INTEGER NOT NULL,
    text TEXT NOT NULL,
    target_name TEXT NOT NULL,
    contains TEXT,
    min_minimum_level INTEGER,
    max_minimum_level INTEGER,
    placement_only INTEGER NOT NULL DEFAULT 0 CHECK (placement_only IN (0, 1)),
    reason TEXT NOT NULL,
    url TEXT,
    read TEXT,
    PRIMARY KEY (kind, text, target_name)
);

CREATE TABLE IF NOT EXISTS entity_identity (
    kind TEXT NOT NULL,
    entity_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    slug TEXT NOT NULL,
    PRIMARY KEY (kind, entity_id),
    UNIQUE (kind, slug)
);
CREATE INDEX IF NOT EXISTS idx_entity_identity_row ON entity_identity(entity_id, name);

CREATE TABLE IF NOT EXISTS redirects (
    kind TEXT NOT NULL CHECK (kind {entity_kind}),
    from_slug TEXT NOT NULL CHECK (length(from_slug) > 0),
    to_slug TEXT NOT NULL CHECK (length(to_slug) > 0 AND from_slug <> to_slug),
    since TEXT NOT NULL CHECK (since GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]' AND date(since, '+0 days') IS since),
    PRIMARY KEY (kind, from_slug)
);

CREATE VIEW IF NOT EXISTS served_redirects AS
SELECT kind, from_slug, to_slug, since FROM redirects
UNION ALL
SELECT 'enhancement-selections', r.from_slug || substr(child.slug, length(owner.slug) + 1), child.slug, r.since
FROM redirects r JOIN enhancements owner ON r.kind = 'enhancements' AND owner.slug = r.to_slug
JOIN enhancement_selections child ON child.enhancement_id = owner.id;

-- Seed tables ----------------------------------------------------------------

CREATE TABLE IF NOT EXISTS bonus_types (
    id               INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name             TEXT    NOT NULL UNIQUE,
    stacks_with_self INTEGER NOT NULL DEFAULT 0 CHECK (stacks_with_self IN (0, 1))
);

CREATE TABLE IF NOT EXISTS bonus_type_aliases (
    name          TEXT PRIMARY KEY,
    bonus_type_id INTEGER NOT NULL REFERENCES bonus_types(id)
);

CREATE TABLE IF NOT EXISTS equipment_slots (
    id         INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name       TEXT    NOT NULL UNIQUE,
    sort_order INTEGER NOT NULL,
    category   TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS weapon_proficiencies (
    id   INTEGER PRIMARY KEY,
    name TEXT    NOT NULL UNIQUE,
    sort_order INTEGER NOT NULL DEFAULT 0 CHECK (sort_order >= 0)
);

CREATE TABLE IF NOT EXISTS weapon_types (
    id             INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name           TEXT    NOT NULL UNIQUE,
    proficiency_id INTEGER REFERENCES weapon_proficiencies(id),
    is_shield      INTEGER NOT NULL DEFAULT 0 CHECK (is_shield IN (0, 1))
);

CREATE TABLE IF NOT EXISTS damage_types (
    id       INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name     TEXT    NOT NULL UNIQUE,
    category TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS triggers (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL UNIQUE CHECK (TRIM(name) <> ''),
    description TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0 CHECK (sort_order >= 0)
);

-- Vocabularies filled from the data ------------------------------------------

CREATE TABLE IF NOT EXISTS item_materials (
    id   INTEGER PRIMARY KEY,
    name TEXT    NOT NULL UNIQUE,
    sort_order INTEGER NOT NULL DEFAULT 0 CHECK (sort_order >= 0)
);

-- A socket an item can carry: a gem colour, or one crafting family's slot. `label` is what the
-- UI shows; family/variant/qualifier are its decomposition so nothing parses a label.
CREATE TABLE IF NOT EXISTS augment_slot_types (
    id        INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    label     TEXT NOT NULL UNIQUE,                   -- computed from <ItemAugment><Type>
    family    TEXT NOT NULL,                          -- 'standard', 'dino', 'lamordia', 'slavers', 'upgrade', 'crafting'
    variant   TEXT NOT NULL,                          -- the colour, tier, or family parameter
    not_crafting_reason TEXT,
    is_rolled_on_drop INTEGER NOT NULL DEFAULT 0 CHECK (is_rolled_on_drop IN (0, 1)),
    qualifier TEXT                                    -- 'weapon' / 'armor' / 'accessory' / 'legendary'
);

CREATE TABLE IF NOT EXISTS adventure_packs (
    id              INTEGER PRIMARY KEY,
    "update" TEXT,
    released TEXT CHECK (released IS NULL OR (released GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]' AND date(released, '+0 days') IS released)),
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name            TEXT    NOT NULL UNIQUE,          -- <Quest><AdventurePack>
    is_free_to_play INTEGER NOT NULL DEFAULT 0 CHECK (is_free_to_play IN (0, 1))
);

CREATE TABLE IF NOT EXISTS patrons (
    id   INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name TEXT    NOT NULL UNIQUE                      -- <Patron><Name>
);

CREATE TABLE IF NOT EXISTS quests (
    id         INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name       TEXT    NOT NULL UNIQUE,               -- <Quest><Name>
    pack_id    INTEGER REFERENCES adventure_packs(id),
    patron_id  INTEGER REFERENCES patrons(id),
    level      INTEGER,                               -- first <Levels> entry (heroic)
    epic_level INTEGER,                               -- second <Levels> entry, if any
    favor      INTEGER,                               -- <Favor>
    is_raid    INTEGER NOT NULL DEFAULT 0 CHECK (is_raid IN (0, 1)),  -- <IsRaid/> present
    epic_name  TEXT,                                  -- <EpicName>: the epic version's name, when it differs
    difficulties TEXT  NOT NULL DEFAULT '[]',         -- JSON array of the <Casual/> … <Solo/> flags present
    is_challenge INTEGER NOT NULL DEFAULT 0 CHECK (is_challenge IN (0, 1)),  -- from Challenges.xml, not Quests.xml
    max_level  INTEGER,                               -- a challenge's <LevelRange> high end; level is the low end
    is_free_to_play INTEGER NOT NULL DEFAULT 0 CHECK (is_free_to_play IN (0, 1)),  -- quest file `is_free_to_play`
    legendary_level INTEGER,                          -- quest file `legendary_level`
    zone       TEXT,                                  -- quest file `zone`: the page's "Takes place in"
    bestowed_by TEXT,                                 -- quest file `bestowed_by`
    flagging   TEXT,                                  -- quest file `flagging`, free text
    provenance TEXT    NOT NULL DEFAULT 'maetrim' CHECK (provenance {provenance}),  -- 'wiki' for a quest file flagged `is_wiki_only`
    CHECK (is_challenge = 1 OR pack_id IS NOT NULL)
);

-- Items --------------------------------------------------------------------------

-- Upstream items the ETL saw and deliberately left out, so a consumer (and the coverage diff) can
-- tell "not in the data" from "excluded on purpose".
CREATE TABLE IF NOT EXISTS excluded_items (
    name   TEXT NOT NULL PRIMARY KEY,                 -- <Name>
    reason TEXT NOT NULL                              -- e.g. 'cosmetic-only slots'
);

CREATE TABLE IF NOT EXISTS known_hand_ins (
    owner TEXT NOT NULL CHECK (owner IN ('item','augment')),
    kind TEXT CHECK (kind IS NULL OR kind IN ('quest','event','challenge','adventure_pack','vendor')),
    name TEXT NOT NULL CHECK (trim(name) <> ''),
    count INTEGER NOT NULL CHECK (count > 0),
    issue INTEGER NOT NULL CHECK (issue > 0)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_known_hand_ins ON known_hand_ins(owner,COALESCE(kind,''),name);

CREATE TABLE IF NOT EXISTS items (
    id                INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name              TEXT    NOT NULL UNIQUE CHECK (TRIM(name) <> ''),  -- <Name>
    slot_id           INTEGER NOT NULL REFERENCES equipment_slots(id),  -- computed from <EquipmentSlot>
    item_category     TEXT    NOT NULL CHECK (item_category {item_category}),  -- computed
    item_type         TEXT,                           -- <Weapon> or <Armor> subtype ('Longsword', 'Docent')
    minimum_level     INTEGER,                        -- <MinLevel>
    enhancement_bonus INTEGER,                        -- <Buff> WeaponEnchantment / ArmorEnchantment / ShieldEnchantment Value1
    material_id       INTEGER REFERENCES item_materials(id),
    race_required     TEXT,                           -- <Requirements><Requirement><Type>Race*</Type>
    icon              TEXT,                           -- <Icon>, a key into ItemImages/
    description       TEXT,                           -- <Description>
    drop_location     TEXT,                           -- <DropLocation>, free text
    set_bonus         TEXT,                           -- <SetBonus>, name only until the set tables land
    accepts_sentience INTEGER NOT NULL DEFAULT 0 CHECK (accepts_sentience IN (0, 1)),  -- <IsAcceptsSentience/>
    is_minor_artifact INTEGER NOT NULL DEFAULT 0 CHECK (is_minor_artifact IN (0, 1)),  -- <MinorArtifact/>
    is_legacy         INTEGER NOT NULL DEFAULT 0 CHECK (is_legacy IN (0, 1)),  -- a '(legacy)' or '(historic)' name, every <DropLocation> segment a data/legacy_drop_sources.toml text, or an is_legacy correction
    wiki_url          TEXT    NOT NULL CHECK (wiki_url GLOB 'https://ddowiki.com/page/?*'),  -- computed from name, or the item file's wiki page
    provenance        TEXT    NOT NULL DEFAULT 'maetrim' CHECK (provenance {provenance})  -- 'wiki' for an item file flagged `is_wiki_only`
);
CREATE INDEX IF NOT EXISTS idx_items_slot ON items(slot_id);
CREATE INDEX IF NOT EXISTS idx_items_minimum_level ON items(minimum_level);
CREATE INDEX IF NOT EXISTS idx_items_category ON items(item_category);

CREATE TABLE IF NOT EXISTS search_texts (
    owner_kind TEXT NOT NULL CHECK (owner_kind {searched_kind}),
    owner_id INTEGER NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (owner_kind,owner_id)
);

CREATE TABLE IF NOT EXISTS search_sources (
    owner_kind TEXT NOT NULL CHECK (owner_kind {searched_kind}),
    owner_id INTEGER NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (owner_kind,owner_id)
);

CREATE TABLE IF NOT EXISTS item_weapon_stats (
    item_id               INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    weapon_type_id        INTEGER NOT NULL REFERENCES weapon_types(id),  -- <Weapon>
    base_dice_count       INTEGER,                    -- <BaseDice><Number>
    base_dice_sides       INTEGER,                    -- <BaseDice><Sides>
    base_dice_bonus       INTEGER,                    -- <BaseDice><Bonus>
    damage_multiplier     REAL,                       -- <WeaponDamage>, the [W] multiplier
    critical_threat_range INTEGER,                    -- <CriticalThreatRange>, count of threatening faces
    critical_multiplier   INTEGER,                    -- <CriticalMultiplier>
    attack_modifier       TEXT,                       -- <AttackModifier> ability, comma-joined if several
    damage_modifier       TEXT,                       -- <DamageModifier>
    handedness            TEXT CHECK (handedness {handedness}),  -- computed from <EquipmentSlot> and weapon type
    damage                TEXT,                       -- computed display string, e.g. '3.60[1d10] + 7 Good, Magic, Pierce, Slash'
    critical              TEXT                        -- computed display string, e.g. '16-20 / x2'
);

CREATE VIEW IF NOT EXISTS item_weapon_abilities AS
SELECT w.item_id, 'attack' AS role, ability.key AS sort_order, TRIM(ability.value) AS ability
FROM item_weapon_stats w, json_each('[' || REPLACE(json_quote(w.attack_modifier), ', ', '","') || ']') ability
WHERE w.attack_modifier IS NOT NULL
UNION ALL
SELECT w.item_id, 'damage' AS role, ability.key AS sort_order, TRIM(ability.value) AS ability
FROM item_weapon_stats w, json_each('[' || REPLACE(json_quote(w.damage_modifier), ', ', '","') || ']') ability
WHERE w.damage_modifier IS NOT NULL;

CREATE TABLE IF NOT EXISTS item_dr_bypass (
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    bypass  TEXT    NOT NULL,                         -- <DRBypass>: a damage type or a material
    PRIMARY KEY (item_id, bypass)
);

CREATE TABLE IF NOT EXISTS item_armor_stats (
    item_id             INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    armor_type          TEXT NOT NULL CHECK (armor_type {armor_type}),  -- <Armor>, or 'Shield'
    armor_bonus         INTEGER,                      -- <ArmorBonus>
    max_dex_bonus       INTEGER,                      -- <MaximumDexterityBonus>
    arcane_spell_failure INTEGER,                     -- <ArcaneSpellFailure>
    armor_check_penalty INTEGER,                      -- <ArmorCheckPenalty>
    shield_bonus        INTEGER,                      -- <ShieldBonus>
    damage_reduction    INTEGER,                      -- <DamageReduction>
    mithral_body        INTEGER,                      -- <MithralBody>, docents only
    adamantine_body     INTEGER                       -- <AdamantineBody>, docents only
);

CREATE TABLE IF NOT EXISTS effect_tier_groups (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE CHECK (TRIM(name) <> '')
);

CREATE TABLE IF NOT EXISTS effects (
    id                   INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name                 TEXT NOT NULL UNIQUE CHECK (TRIM(name) <> ''),
    is_stat              INTEGER NOT NULL DEFAULT 0 CHECK (is_stat IN (0, 1)),
    is_group             INTEGER NOT NULL DEFAULT 0 CHECK (is_group IN (0, 1)),
    category             TEXT,
    verbose_name_template        TEXT,
    set_bonus_line_template TEXT,
    description_template TEXT,
    default_value        INTEGER,
    default_value2       INTEGER,
    home_bonus_type_id   INTEGER REFERENCES bonus_types(id),
    wiki_url             TEXT CHECK (wiki_url IS NULL OR wiki_url GLOB 'https://ddowiki.com/page/?*'),
    tier_group_id        INTEGER REFERENCES effect_tier_groups(id),
    tier                 INTEGER CHECK (tier IS NULL OR tier > 0),
    stat_set_verdict      TEXT CHECK (stat_set_verdict IN ('distinct', 'composes')),
    stat_set_reason       TEXT CHECK (stat_set_reason IS NULL OR TRIM(stat_set_reason) <> ''),
    omits_bonus_type      INTEGER NOT NULL DEFAULT 0 CHECK (omits_bonus_type IN (0, 1)),
    CHECK (omits_bonus_type = 0 OR (is_stat = 0 AND is_group = 0)),
    CHECK ((is_stat = 1) = (category IS NOT NULL)),
    CHECK (is_stat = 0 OR is_group = 0),
    CHECK (is_stat = 1 OR verbose_name_template IS NOT NULL),
    CHECK (verbose_name_template IS NOT NULL OR (description_template IS NULL AND default_value IS NULL AND default_value2 IS NULL)),
    CHECK (default_value IS NULL OR INSTR(COALESCE(verbose_name_template, '') || COALESCE(description_template, ''), '{{1}}') > 0),
    CHECK (default_value2 IS NULL OR INSTR(COALESCE(verbose_name_template, '') || COALESCE(description_template, ''), '{{2}}') > 0),
    CHECK ((tier_group_id IS NULL) = (tier IS NULL)),
    CHECK ((stat_set_verdict IS NULL) = (stat_set_reason IS NULL)),
    UNIQUE (tier_group_id, tier)
);

CREATE TABLE IF NOT EXISTS effect_aliases (
    effect_id INTEGER NOT NULL REFERENCES effects(id) ON DELETE CASCADE,
    name TEXT NOT NULL UNIQUE CHECK (TRIM(name) <> ''),
    slug TEXT UNIQUE CHECK (slug IS NULL OR TRIM(slug) <> ''),
    verbose_name_template TEXT CHECK (verbose_name_template IS NULL OR TRIM(verbose_name_template) <> ''),
    sort_order INTEGER NOT NULL,
    omits_bonus_type INTEGER NOT NULL DEFAULT 0 CHECK (omits_bonus_type IN (0, 1)),
    UNIQUE (effect_id, sort_order),
    UNIQUE (effect_id, name)
);

CREATE VIEW IF NOT EXISTS effect_names AS
    SELECT e.id AS effect_id, e.name, e.slug, NULL AS alias_name, 0 AS alias_order FROM effects e
    UNION ALL
    SELECT a.effect_id, a.name, a.slug, a.name, a.sort_order + 1 FROM effect_aliases a;

CREATE TABLE IF NOT EXISTS effect_bonuses (
    effect_id     INTEGER NOT NULL REFERENCES effects(id) ON DELETE CASCADE,
    target_effect_id INTEGER NOT NULL REFERENCES effects(id) CHECK (target_effect_id > 0),
    bonus_type_id  INTEGER REFERENCES bonus_types(id),
    amount_from    INTEGER NOT NULL CHECK (amount_from BETWEEN 0 AND 2),
    constant       INTEGER,
    scale          REAL NOT NULL DEFAULT 1,
    rounding       TEXT NOT NULL DEFAULT 'down' CHECK (rounding IN ('down', 'up', 'nearest')),
    trigger_id     INTEGER REFERENCES triggers(id),
    sort_order     INTEGER NOT NULL,
    CHECK ((amount_from = 0) = (constant IS NOT NULL)),
    CHECK (scale > 0),
    CHECK (amount_from <> 0 OR (scale = 1 AND rounding = 'down')),
    UNIQUE (effect_id, target_effect_id, bonus_type_id)
);
CREATE INDEX IF NOT EXISTS idx_effect_bonuses_target ON effect_bonuses(target_effect_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_effect_bonuses_identity
    ON effect_bonuses(effect_id, target_effect_id, COALESCE(bonus_type_id, -1));

CREATE TRIGGER IF NOT EXISTS effect_bonuses_stat_target_insert BEFORE INSERT ON effect_bonuses
BEGIN
    SELECT RAISE(ABORT, 'effect bonus target must be a stat or group')
      WHERE NOT EXISTS (SELECT 1 FROM effects WHERE id = NEW.target_effect_id AND (is_stat = 1 OR is_group = 1));
    SELECT RAISE(ABORT, 'stat effects carry bonuses directly')
      WHERE EXISTS (SELECT 1 FROM effects WHERE id = NEW.effect_id AND is_stat = 1);
    SELECT RAISE(ABORT, 'group bonuses must target stats and read slot one with link type')
      WHERE EXISTS (SELECT 1 FROM effects WHERE id = NEW.effect_id AND is_group = 1)
        AND (NOT EXISTS (SELECT 1 FROM effects WHERE id = NEW.target_effect_id AND is_stat = 1)
             OR NEW.amount_from <> 1 OR NEW.bonus_type_id IS NOT NULL OR NEW.scale <> 1
             OR NEW.rounding <> 'down' OR NEW.trigger_id IS NOT NULL);
END;
CREATE TRIGGER IF NOT EXISTS effect_bonuses_stat_target_update BEFORE UPDATE ON effect_bonuses
BEGIN
    SELECT RAISE(ABORT, 'effect bonus target must be a stat or group')
      WHERE NOT EXISTS (SELECT 1 FROM effects WHERE id = NEW.target_effect_id AND (is_stat = 1 OR is_group = 1));
    SELECT RAISE(ABORT, 'stat effects carry bonuses directly')
      WHERE EXISTS (SELECT 1 FROM effects WHERE id = NEW.effect_id AND is_stat = 1);
    SELECT RAISE(ABORT, 'group bonuses must target stats and read slot one with link type')
      WHERE EXISTS (SELECT 1 FROM effects WHERE id = NEW.effect_id AND is_group = 1)
        AND (NOT EXISTS (SELECT 1 FROM effects WHERE id = NEW.target_effect_id AND is_stat = 1)
             OR NEW.amount_from <> 1 OR NEW.bonus_type_id IS NOT NULL OR NEW.scale <> 1
             OR NEW.rounding <> 'down' OR NEW.trigger_id IS NOT NULL);
END;
CREATE TRIGGER IF NOT EXISTS effects_bonus_target_flags_update BEFORE UPDATE OF is_stat, is_group ON effects
BEGIN
    SELECT RAISE(ABORT, 'effect bonus target must remain a stat or group')
      WHERE NEW.is_stat = 0 AND NEW.is_group = 0
        AND EXISTS (SELECT 1 FROM effect_bonuses WHERE target_effect_id = NEW.id);
    SELECT RAISE(ABORT, 'group bonuses must target stats without nesting')
      WHERE NEW.is_group = 1 AND
        (EXISTS (SELECT 1 FROM effect_bonuses eb
                 JOIN effects target ON target.id = eb.target_effect_id
                WHERE eb.effect_id = NEW.id AND
                  (target.is_stat <> 1 OR eb.amount_from <> 1 OR eb.bonus_type_id IS NOT NULL
                   OR eb.scale <> 1 OR eb.rounding <> 'down' OR eb.trigger_id IS NOT NULL))
         OR EXISTS (SELECT 1 FROM effect_bonuses eb JOIN effects parent ON parent.id = eb.effect_id
                     WHERE eb.target_effect_id = NEW.id AND parent.is_group = 1));
END;

CREATE TABLE IF NOT EXISTS effect_damage (
    effect_id      INTEGER NOT NULL REFERENCES effects(id) ON DELETE CASCADE,
    trigger_id     INTEGER NOT NULL REFERENCES triggers(id),
    damage_type_id INTEGER NOT NULL REFERENCES damage_types(id),
    dice_number    INTEGER NOT NULL CHECK (dice_number > 0),
    dice_sides     INTEGER NOT NULL CHECK (dice_sides > 0),
    dice_bonus     INTEGER NOT NULL DEFAULT 0,
    amount_from    INTEGER NOT NULL DEFAULT 0 CHECK (amount_from BETWEEN 0 AND 2),
    scale          REAL NOT NULL DEFAULT 1 CHECK (scale > 0),
    sort_order     INTEGER NOT NULL,
    PRIMARY KEY (effect_id, sort_order)
);

CREATE TABLE IF NOT EXISTS effect_vocabulary_counts (
    kind          TEXT NOT NULL CHECK (kind IN ('effect', 'stat', 'group')),
    id            INTEGER NOT NULL,
    item_count    INTEGER NOT NULL,
    augment_count INTEGER NOT NULL,
    set_count     INTEGER NOT NULL,
    PRIMARY KEY (kind, id)
);

CREATE TABLE IF NOT EXISTS effect_vocabulary_bonus_types (
    kind          TEXT NOT NULL CHECK (kind IN ('effect', 'stat', 'group')),
    id            INTEGER NOT NULL,
    bonus_type_id INTEGER NOT NULL REFERENCES bonus_types(id),
    item_count    INTEGER NOT NULL,
    PRIMARY KEY (kind, id, bonus_type_id),
    FOREIGN KEY (kind, id) REFERENCES effect_vocabulary_counts(kind, id)
);

CREATE TABLE IF NOT EXISTS item_effects (
    item_id        INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    alias TEXT,
    effect_id     INTEGER NOT NULL REFERENCES effects(id),
    bonus_type_id  INTEGER REFERENCES bonus_types(id),
    value          INTEGER,
    value2         INTEGER,
    sort_order     INTEGER NOT NULL,
    CHECK ((value IS NULL) <= (value2 IS NULL)),
    PRIMARY KEY (item_id, sort_order)
);
CREATE INDEX IF NOT EXISTS idx_item_effects_effect ON item_effects(effect_id);

CREATE TABLE IF NOT EXISTS item_augment_slots (
    item_id    INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,                      -- <ItemAugment> position
    slot_id    INTEGER NOT NULL REFERENCES augment_slot_types(id),
    option_set_id INTEGER,
    PRIMARY KEY (item_id, sort_order),
    FOREIGN KEY (slot_id, option_set_id) REFERENCES socket_option_sets(slot_id, id)
);
CREATE INDEX IF NOT EXISTS idx_item_augment_slots_slot ON item_augment_slots(slot_id);
CREATE INDEX IF NOT EXISTS idx_item_augment_slots_option_set ON item_augment_slots(option_set_id, item_id);

CREATE TABLE IF NOT EXISTS socket_option_sets (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    slot_id INTEGER NOT NULL REFERENCES augment_slot_types(id),
    name TEXT NOT NULL,
    UNIQUE (slot_id, id)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_socket_option_sets_label_name_variant
    ON socket_option_sets(slot_id, name, COALESCE(variant, ''));

CREATE TABLE IF NOT EXISTS socket_options (
    id INTEGER PRIMARY KEY,
    set_id INTEGER NOT NULL REFERENCES socket_option_sets(id) ON DELETE CASCADE,
    option_order INTEGER NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    min_level INTEGER,
    icon TEXT,
    UNIQUE (set_id, option_order)
);

CREATE TABLE IF NOT EXISTS socket_option_effects (
    option_id INTEGER NOT NULL REFERENCES socket_options(id) ON DELETE CASCADE,
    alias TEXT,
    effect_id INTEGER NOT NULL REFERENCES effects(id),
    bonus_type_id INTEGER REFERENCES bonus_types(id),
    value INTEGER,
    value2 INTEGER,
    sort_order INTEGER NOT NULL,
    CHECK ((value IS NULL) <= (value2 IS NULL)),
    PRIMARY KEY (option_id, sort_order)
);
CREATE INDEX IF NOT EXISTS idx_socket_option_effects_effect ON socket_option_effects(effect_id);

CREATE TABLE IF NOT EXISTS socket_option_grants (
    option_id INTEGER NOT NULL REFERENCES socket_options(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    slot_id INTEGER NOT NULL REFERENCES augment_slot_types(id),
    PRIMARY KEY (option_id, sort_order)
);

CREATE TABLE IF NOT EXISTS socket_option_set_bonuses (
    option_id INTEGER NOT NULL REFERENCES socket_options(id) ON DELETE CASCADE,
    set_bonus_id INTEGER NOT NULL REFERENCES set_bonuses(id),
    PRIMARY KEY (option_id, set_bonus_id)
);

-- Quest chains and sagas (data files) ---------------------------
--
-- Both give an end reward from an NPC after several quests, not from any one quest: a quest chain is ddowiki's
-- "story arc", a saga the saga system's reward NPC. Maetrim's files have neither, so every row is a wiki row;
-- the name, quest link and reward columns are shared and only a saga reward carries a tier.
CREATE TABLE IF NOT EXISTS quest_chains (
    id       INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    {quest_series_columns}
);

CREATE TABLE IF NOT EXISTS quest_chain_quests (
    chain_id   INTEGER NOT NULL REFERENCES quest_chains(id) ON DELETE CASCADE,
    {quest_series_quest_columns}
    PRIMARY KEY (chain_id, quest_id)
);
CREATE INDEX IF NOT EXISTS idx_quest_chain_quests_quest ON quest_chain_quests(quest_id);

CREATE TABLE IF NOT EXISTS sagas (
    id       INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    {quest_series_columns}
);

CREATE TABLE IF NOT EXISTS saga_quests (
    saga_id    INTEGER NOT NULL REFERENCES sagas(id) ON DELETE CASCADE,
    {quest_series_quest_columns}
    PRIMARY KEY (saga_id, quest_id)
);
CREATE INDEX IF NOT EXISTS idx_saga_quests_quest ON saga_quests(quest_id);

-- An NPC or place that sells or trades items, from the data files; his files have none.
CREATE TABLE IF NOT EXISTS vendors (
    id         INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name       TEXT    NOT NULL UNIQUE,
    location   TEXT,                                   -- where the vendor stands, free text as the wiki writes it
    pack_id    INTEGER REFERENCES adventure_packs(id),
    quest_id   INTEGER REFERENCES quests(id),
    event_id   INTEGER REFERENCES events(id),
    provenance TEXT    NOT NULL CHECK (provenance {provenance}),
    wiki_url   TEXT    NOT NULL,
    CHECK (quest_id IS NULL OR (event_id IS NULL AND pack_id IS NULL))
);
CREATE INDEX IF NOT EXISTS idx_vendors_quest ON vendors(quest_id);
CREATE INDEX IF NOT EXISTS idx_vendors_event ON vendors(event_id);

-- A festival or limited-time event whose rewards are items, from the data files; his files have none.
CREATE TABLE IF NOT EXISTS events (
    id         INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name       TEXT    NOT NULL UNIQUE,
    provenance TEXT    NOT NULL CHECK (provenance {provenance}),
    wiki_url   TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS quest_drops (
    id INTEGER PRIMARY KEY,
    quest_id INTEGER NOT NULL REFERENCES quests(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    loot_type TEXT NOT NULL CHECK (loot_type {loot_type}),
    chest TEXT,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL)),
    CHECK (chest IS NULL OR loot_type IN ('chest', 'raid')),
    CHECK (chest IS NULL OR chest NOT LIKE '%reward%')
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_quest_drops_source_owner ON quest_drops(quest_id, owner_kind, owner_id, loot_type, COALESCE(chest, ''), is_rare);
CREATE INDEX IF NOT EXISTS idx_quest_drops_owner ON quest_drops(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS quest_chain_rewards (
    id INTEGER PRIMARY KEY,
    chain_id INTEGER NOT NULL REFERENCES quest_chains(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_quest_chain_rewards_source_owner ON quest_chain_rewards(chain_id, owner_kind, owner_id);
CREATE INDEX IF NOT EXISTS idx_quest_chain_rewards_owner ON quest_chain_rewards(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS saga_rewards (
    id INTEGER PRIMARY KEY,
    saga_id INTEGER NOT NULL REFERENCES sagas(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    tier TEXT NOT NULL DEFAULT 'any' CHECK (tier {saga_tier}),
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_saga_rewards_source_owner ON saga_rewards(saga_id, owner_kind, owner_id, tier);
CREATE INDEX IF NOT EXISTS idx_saga_rewards_owner ON saga_rewards(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS pack_drops (
    id INTEGER PRIMARY KEY,
    pack_id INTEGER NOT NULL REFERENCES adventure_packs(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    loot_type TEXT NOT NULL CHECK (loot_type {loot_type}),
    chest TEXT,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL)),
    CHECK (chest IS NULL OR loot_type IN ('chest', 'raid')),
    CHECK (chest IS NULL OR chest NOT LIKE '%reward%')
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_pack_drops_source_owner ON pack_drops(pack_id, owner_kind, owner_id, loot_type, COALESCE(chest, ''), is_rare);
CREATE INDEX IF NOT EXISTS idx_pack_drops_owner ON pack_drops(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS challenge_rewards (
    id INTEGER PRIMARY KEY,
    pack_id INTEGER NOT NULL REFERENCES adventure_packs(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_challenge_rewards_source_owner ON challenge_rewards(pack_id, owner_kind, owner_id);
CREATE INDEX IF NOT EXISTS idx_challenge_rewards_owner ON challenge_rewards(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS crafting_outputs (
    id INTEGER PRIMARY KEY,
    crafting_system_id INTEGER NOT NULL REFERENCES crafting_systems(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    no_recipe_reason TEXT CHECK (no_recipe_reason IS NULL OR (owner_kind = 'item' AND length(trim(no_recipe_reason)) > 0)),
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_crafting_outputs_source_owner ON crafting_outputs(crafting_system_id, owner_kind, owner_id);
CREATE INDEX IF NOT EXISTS idx_crafting_outputs_owner ON crafting_outputs(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS vendor_offers (
    id INTEGER PRIMARY KEY,
    unconfirmed_price_from TEXT,
    vendor_id INTEGER NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_vendor_offers_source_owner ON vendor_offers(vendor_id, owner_kind, owner_id);
CREATE INDEX IF NOT EXISTS idx_vendor_offers_owner ON vendor_offers(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS event_rewards (
    id INTEGER PRIMARY KEY,
    event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_event_rewards_source_owner ON event_rewards(event_id, owner_kind, owner_id);
CREATE INDEX IF NOT EXISTS idx_event_rewards_owner ON event_rewards(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS starter_gear (
    id INTEGER PRIMARY KEY,
    character_level INTEGER NOT NULL CHECK (character_level >= 1),
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('item', 'augment')),
    owner_id INTEGER NOT NULL,
    is_rare INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1)),
    drop_text_segment TEXT,
    source_match TEXT,
    CHECK ((drop_text_segment IS NULL) = (source_match IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_starter_gear_source_owner ON starter_gear(character_level, owner_kind, owner_id);
CREATE INDEX IF NOT EXISTS idx_starter_gear_owner ON starter_gear(owner_kind, owner_id);

CREATE TABLE IF NOT EXISTS vendor_currencies (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL UNIQUE,
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0)
);

CREATE TABLE IF NOT EXISTS vendor_offer_costs (
    offer_id INTEGER NOT NULL REFERENCES vendor_offers(id) ON DELETE CASCADE,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0),
    {vendor_cost_references},
    PRIMARY KEY (offer_id, sort_order),
    {vendor_cost_uniqueness}
);

-- The read-only source union exposes the one identifying column of its kind; other identifying columns are null.
-- Exactly one of item_id and augment_id is set. Only quest and pack drops have loot_type and chest.
CREATE VIEW IF NOT EXISTS sources AS
SELECT {quest_source_id} AS id,
       'quest' AS kind,
       owned.quest_id AS quest_id,
       NULL AS chain_id,
       NULL AS saga_id,
       NULL AS pack_id,
       NULL AS crafting_system_id,
       NULL AS vendor_id,
       NULL AS event_id,
       NULL AS character_level,
       {source_item} AS item_id,
       {source_augment} AS augment_id,
       owned.loot_type AS loot_type,
       owned.chest AS chest,
       owned.is_rare AS is_rare,
       NULL AS tier,
       owned.drop_text_segment AS drop_text_segment,
       owned.source_match AS source_match,
       NULL AS no_recipe_reason
FROM quest_drops owned
UNION ALL
SELECT owned.id * 9 + 1,
       'quest_chain',
       NULL,
       owned.chain_id,
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       {source_item},
       {source_augment},
       NULL,
       NULL,
       owned.is_rare,
       NULL,
       owned.drop_text_segment,
       owned.source_match,
       NULL
FROM quest_chain_rewards owned
UNION ALL
SELECT owned.id * 9 + 2,
       'saga',
       NULL,
       NULL,
       owned.saga_id,
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       {source_item},
       {source_augment},
       NULL,
       NULL,
       owned.is_rare,
       owned.tier,
       owned.drop_text_segment,
       owned.source_match,
       NULL
FROM saga_rewards owned
UNION ALL
SELECT owned.id * 9 + 3,
       'adventure_pack',
       NULL,
       NULL,
       NULL,
       owned.pack_id,
       NULL,
       NULL,
       NULL,
       NULL,
       {source_item},
       {source_augment},
       owned.loot_type,
       owned.chest,
       owned.is_rare,
       NULL,
       owned.drop_text_segment,
       owned.source_match,
       NULL
FROM pack_drops owned
UNION ALL
SELECT owned.id * 9 + 4,
       'challenge',
       NULL,
       NULL,
       NULL,
       owned.pack_id,
       NULL,
       NULL,
       NULL,
       NULL,
       {source_item},
       {source_augment},
       NULL,
       NULL,
       owned.is_rare,
       NULL,
       owned.drop_text_segment,
       owned.source_match,
       NULL
FROM challenge_rewards owned
UNION ALL
SELECT owned.id * 9 + 5,
       'crafting_system',
       NULL,
       NULL,
       NULL,
       NULL,
       owned.crafting_system_id,
       NULL,
       NULL,
       NULL,
       {source_item},
       {source_augment},
       NULL,
       NULL,
       owned.is_rare,
       NULL,
       owned.drop_text_segment,
       owned.source_match,
       owned.no_recipe_reason
FROM crafting_outputs owned
UNION ALL
SELECT {vendor_source_id},
       'vendor',
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       owned.vendor_id,
       NULL,
       NULL,
       {source_item},
       {source_augment},
       NULL,
       NULL,
       owned.is_rare,
       NULL,
       owned.drop_text_segment,
       owned.source_match,
       NULL
FROM vendor_offers owned
UNION ALL
SELECT {event_source_id},
       'event',
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       owned.event_id,
       NULL,
       {source_item},
       {source_augment},
       NULL,
       NULL,
       owned.is_rare,
       NULL,
       owned.drop_text_segment,
       owned.source_match,
       NULL
FROM event_rewards owned
UNION ALL
SELECT owned.id * 9 + 8,
       'starter',
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       NULL,
       owned.character_level,
       {source_item},
       {source_augment},
       NULL,
       NULL,
       owned.is_rare,
       NULL,
       owned.drop_text_segment,
       owned.source_match,
       NULL
FROM starter_gear owned;

-- Modifiers and requirements: the two grammars every family shares ---------------
--
-- A modifier is one upstream <Effect>, stored faithfully: the engine (Phases 6–8) reads these.
-- Effect bonus rows come from mapped effects; modifiers keep the upstream mechanics.
CREATE TABLE IF NOT EXISTS modifiers (
    id                   INTEGER PRIMARY KEY,
    effect_id            INTEGER REFERENCES effects(id),
    source_kind          TEXT    NOT NULL CHECK (source_kind {modifier_source}),
    source_id            INTEGER NOT NULL,
    sort_order           INTEGER NOT NULL,             -- <Effect> position within the source
    effect_type          TEXT    NOT NULL,             -- first <Type>
    extra_types          TEXT,                         -- JSON array: further <Type> elements
    bonus                TEXT,                         -- <Bonus> as written
    bonus_type_id        INTEGER REFERENCES bonus_types(id),  -- <Bonus> mapped onto bonus_types
    amount_type          TEXT,                         -- <AType>: Simple, Stacks, TotalLevel, …
    amounts              TEXT,                         -- JSON array of numbers: <Amount>
    targets              TEXT,                         -- JSON array: <Item> elements
    value                TEXT,                         -- <Value>, e.g. a DR material
    dice_number          TEXT,                         -- <Dice><Number>, a vector like amounts
    dice_sides           TEXT,                         -- <Dice><Sides>
    dice_bonus           TEXT,                         -- <Dice><Bonus>
    dice_damage          TEXT,                         -- <Dice><Damage>
    damage               TEXT,                         -- <Damage>
    percent              INTEGER NOT NULL DEFAULT 0 CHECK (percent IN (0, 1)),
    rank                 INTEGER,                      -- <Rank>
    cap                  TEXT,                         -- <Cap>
    stack_source         TEXT,                         -- <StackSource>
    display_name         TEXT,                         -- <DisplayName>
    apply_as_item_effect INTEGER NOT NULL DEFAULT 0 CHECK (apply_as_item_effect IN (0, 1)),
    is_item_specific     INTEGER NOT NULL DEFAULT 0 CHECK (is_item_specific IN (0, 1)),
    is_rare              INTEGER NOT NULL DEFAULT 0 CHECK (is_rare IN (0, 1))  -- filigree <Rare/>
);
CREATE INDEX IF NOT EXISTS idx_modifiers_source ON modifiers(source_kind, source_id);
CREATE INDEX IF NOT EXISTS idx_modifiers_type ON modifiers(effect_type);

CREATE TABLE IF NOT EXISTS requirements (
    id          INTEGER PRIMARY KEY,
    owner_kind  TEXT    NOT NULL CHECK (owner_kind {requirement_owner}),
    owner_id    INTEGER NOT NULL,
    group_kind  TEXT    NOT NULL CHECK (group_kind {requirement_group}),  -- Requirement / RequiresOneOf / RequiresNoneOf
    group_index INTEGER NOT NULL,                      -- which <RequiresOneOf>/<RequiresNoneOf> block
    sort_order  INTEGER NOT NULL,
    req_type    TEXT    NOT NULL,                      -- <Type>: Level, Feat, Race, Stance, …
    items       TEXT,                                  -- JSON array: <Item> elements
    value       TEXT                                   -- <Value>
);
CREATE INDEX IF NOT EXISTS idx_requirements_owner ON requirements(owner_kind, owner_id);

-- Feats, races, classes ------------------------------------------------------------

-- A feat from Feats.xml, or one defined inside a class or race file (source_kind/source_id).
-- The same name can exist in several sources; resolution prefers the caller's own source, then
-- the standard list.
CREATE TABLE IF NOT EXISTS feats (
    id                INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name              TEXT    NOT NULL,               -- <Name>
    source_kind       TEXT    NOT NULL CHECK (source_kind {feat_source}),
    source_id         INTEGER,                        -- classes.id or races.id
    description       TEXT,                           -- <Description>
    icon              TEXT,                           -- <Icon>
    acquire           TEXT,                           -- <Acquire>: Train, Automatic, Favor, EpicPastLife, …
    max_times_acquire INTEGER,                        -- <MaxTimesAcquire>
    sphere            TEXT,                           -- <Sphere>
    auto_acquire_ignores_requirements INTEGER NOT NULL DEFAULT 0 CHECK (auto_acquire_ignores_requirements IN (0, 1))
);
-- A class file can define the same feat name more than once (a later definition supersedes an
-- earlier one at a higher level), so the identity is the row; name lookups take the first.
CREATE INDEX IF NOT EXISTS idx_feats_name ON feats(name, source_kind, source_id);

CREATE TABLE IF NOT EXISTS feat_groups (
    feat_id    INTEGER NOT NULL REFERENCES feats(id) ON DELETE CASCADE,
    group_name TEXT    NOT NULL,                      -- <Group>: Standard, Epic Feat, Metamagics, …
    PRIMARY KEY (feat_id, group_name)
);

-- Groups a feat belongs to only when its requirements hold (<ConditionalGroup>).
CREATE TABLE IF NOT EXISTS feat_conditional_groups (
    id      INTEGER PRIMARY KEY,
    feat_id INTEGER NOT NULL REFERENCES feats(id) ON DELETE CASCADE,
    groups  TEXT    NOT NULL                          -- JSON array of group names
);

CREATE TABLE IF NOT EXISTS feat_sub_items (
    feat_id     INTEGER NOT NULL REFERENCES feats(id) ON DELETE CASCADE,
    sort_order  INTEGER NOT NULL,
    name        TEXT    NOT NULL,
    icon        TEXT,
    description TEXT,
    PRIMARY KEY (feat_id, sort_order)
);

CREATE TABLE IF NOT EXISTS feat_effects (
    feat_id        INTEGER NOT NULL REFERENCES feats(id) ON DELETE CASCADE,
    alias TEXT,
    effect_id     INTEGER NOT NULL REFERENCES effects(id),
    bonus_type_id  INTEGER REFERENCES bonus_types(id),
    value          INTEGER,
    value2         INTEGER,
    sort_order     INTEGER NOT NULL,
    CHECK ((value IS NULL) <= (value2 IS NULL)),
    PRIMARY KEY (feat_id, sort_order)
);

-- A toggled or automatic combat stance an ability provides, or one of Stances.xml's standalone stances.
CREATE TABLE IF NOT EXISTS stances (
    id              INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    owner_kind      TEXT    NOT NULL CHECK (owner_kind {ability_owner}),
    owner_id        INTEGER NOT NULL,                 -- 0 for 'standalone' (Stances.xml)
    sort_order      INTEGER NOT NULL,
    name            TEXT    NOT NULL,
    description     TEXT,
    icon            TEXT,
    group_name      TEXT,                             -- <Group>
    auto_controlled INTEGER NOT NULL DEFAULT 0 CHECK (auto_controlled IN (0, 1)),
    incompatible    TEXT                              -- JSON array: <IncompatibleStance>
);
CREATE INDEX IF NOT EXISTS idx_stances_owner ON stances(owner_kind, owner_id);

-- A saving-throw DC an ability imposes.
CREATE TABLE IF NOT EXISTS dcs (
    id               INTEGER PRIMARY KEY,
    owner_kind       TEXT    NOT NULL CHECK (owner_kind {ability_owner}),
    owner_id         INTEGER NOT NULL,
    sort_order       INTEGER NOT NULL,
    name             TEXT,
    description      TEXT,
    icon             TEXT,
    dc_type          TEXT,                            -- <DCType>
    dc_versus        TEXT,                            -- <DCVersus>
    mod_ability      TEXT,                            -- JSON array: <ModAbility>
    amount           TEXT,                            -- JSON array: <Amount>
    tactical         TEXT,
    other            TEXT,
    skill            TEXT,
    class_level      TEXT,                            -- <ClassLevel>
    base_class_level TEXT                             -- <BaseClassLevel>
);
CREATE INDEX IF NOT EXISTS idx_dcs_owner ON dcs(owner_kind, owner_id);

-- A special attack an ability grants (<Attack>); only its identity is kept.
CREATE TABLE IF NOT EXISTS attacks (
    id          INTEGER PRIMARY KEY,
    owner_kind  TEXT    NOT NULL CHECK (owner_kind {ability_owner}),
    owner_id    INTEGER NOT NULL,
    name        TEXT,
    description TEXT,
    icon        TEXT,
    cooldown_seconds INTEGER,                         -- <Cooldown>, first value
    duration_seconds INTEGER                          -- <FollowOn><Duration>, first value
);

CREATE TABLE IF NOT EXISTS races (
    id             INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name           TEXT    NOT NULL UNIQUE,           -- <Name>
    short_name     TEXT,                              -- <ShortName>
    description    TEXT,
    starting_world TEXT,                              -- Eberron / Forgotten Realms
    build_points   TEXT,                              -- JSON array: <BuildPoints>
    iconic_class   TEXT,                              -- <IconicClass>
    is_construct   INTEGER NOT NULL DEFAULT 0 CHECK (is_construct IN (0, 1)),
    no_past_life   INTEGER NOT NULL DEFAULT 0 CHECK (no_past_life IN (0, 1)),
    skill_points   INTEGER                            -- <SkillPoints>
);

CREATE TABLE IF NOT EXISTS race_ability_modifiers (
    race_id  INTEGER NOT NULL REFERENCES races(id) ON DELETE CASCADE,
    stat_id  INTEGER NOT NULL REFERENCES effects(id),   -- <Strength>+2 etc.
    modifier INTEGER NOT NULL,
    sort_order INTEGER NOT NULL,
    PRIMARY KEY (race_id, stat_id)
);

CREATE TRIGGER IF NOT EXISTS race_ability_stat_target_insert BEFORE INSERT ON race_ability_modifiers
BEGIN
    SELECT RAISE(ABORT, 'race ability target must be a stat')
      WHERE NOT EXISTS (SELECT 1 FROM effects WHERE id = NEW.stat_id AND is_stat = 1);
END;
CREATE TRIGGER IF NOT EXISTS race_ability_stat_target_update BEFORE UPDATE ON race_ability_modifiers
BEGIN
    SELECT RAISE(ABORT, 'race ability target must be a stat')
      WHERE NOT EXISTS (SELECT 1 FROM effects WHERE id = NEW.stat_id AND is_stat = 1);
END;

CREATE TABLE IF NOT EXISTS race_granted_feats (
    race_id    INTEGER NOT NULL REFERENCES races(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    feat_name  TEXT    NOT NULL,                      -- <GrantedFeat>
    feat_id    INTEGER REFERENCES feats(id),          -- resolved: the race's own feat, else standard
    PRIMARY KEY (race_id, sort_order)
);

CREATE TABLE IF NOT EXISTS race_feat_slots (
    race_id     INTEGER NOT NULL REFERENCES races(id) ON DELETE CASCADE,
    level       INTEGER NOT NULL,
    feat_type   TEXT    NOT NULL,
    update_list TEXT,                                 -- JSON array: <FeatUpdateList>
    PRIMARY KEY (race_id, level, feat_type)
);

CREATE TABLE IF NOT EXISTS race_auto_buy_skills (
    race_id INTEGER NOT NULL REFERENCES races(id) ON DELETE CASCADE,
    skill   TEXT    NOT NULL,
    PRIMARY KEY (race_id, skill)
);

CREATE TABLE IF NOT EXISTS classes (
    id                        INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name                      TEXT    NOT NULL UNIQUE,
    base_class                TEXT,                   -- <BaseClass>: archetypes name their parent
    base_class_id             INTEGER REFERENCES classes(id),
    not_heroic                INTEGER NOT NULL DEFAULT 0 CHECK (not_heroic IN (0, 1)),  -- Epic, Legendary
    description               TEXT,
    small_icon                TEXT,
    large_icon                TEXT,
    skill_points              INTEGER,
    hit_points                INTEGER,
    alignments                TEXT,                   -- JSON array: <Alignment>
    fortitude                 TEXT CHECK (fortitude {save_progression}),
    reflex                    TEXT CHECK (reflex {save_progression}),
    will                      TEXT CHECK (will {save_progression}),
    bab                       TEXT,                   -- JSON array indexed by class level
    spell_points_per_level    TEXT,                   -- JSON array indexed by class level
    casting_stats             TEXT,                   -- JSON array: <CastingStat>
    class_specific_feat_types TEXT                    -- JSON array: <ClassSpecificFeatType>
);

CREATE TABLE IF NOT EXISTS class_skills (
    class_id INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    skill    TEXT    NOT NULL,
    PRIMARY KEY (class_id, skill)
);

CREATE TABLE IF NOT EXISTS class_auto_buy_skills (
    class_id INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    skill    TEXT    NOT NULL,
    PRIMARY KEY (class_id, skill)
);

-- <LevelN> vectors: spell slots per spell level at each class level.
CREATE TABLE IF NOT EXISTS class_spell_slots (
    class_id    INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    class_level INTEGER NOT NULL,
    spell_level INTEGER NOT NULL,
    slots       INTEGER NOT NULL,
    PRIMARY KEY (class_id, class_level, spell_level)
);

CREATE TABLE IF NOT EXISTS class_spells (
    class_id         INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    spell_name       TEXT    NOT NULL,                -- <ClassSpell><Name>; spell_id resolves in the spells stage
    spell_level      INTEGER NOT NULL,
    cost             INTEGER,
    max_caster_level INTEGER,
    spell_id         INTEGER,
    PRIMARY KEY (class_id, spell_name, spell_level)
);

CREATE TABLE IF NOT EXISTS class_feat_slots (
    id            INTEGER PRIMARY KEY,
    class_id      INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    sort_order    INTEGER NOT NULL DEFAULT 0,
    level         INTEGER NOT NULL,
    feat_type     TEXT    NOT NULL,
    auto_populate INTEGER NOT NULL DEFAULT 0 CHECK (auto_populate IN (0, 1)),
    singular      INTEGER NOT NULL DEFAULT 0 CHECK (singular IN (0, 1)),
    update_list   TEXT                                -- JSON array: <FeatUpdateList>
);

CREATE TABLE IF NOT EXISTS class_auto_feats (
    class_id  INTEGER NOT NULL REFERENCES classes(id) ON DELETE CASCADE,
    level     INTEGER NOT NULL,
    feat_name TEXT    NOT NULL,                       -- <AutomaticFeats><Feats>
    feat_id   INTEGER REFERENCES feats(id),           -- resolved: the class's own feat, else standard
    PRIMARY KEY (class_id, level, feat_name)
);

-- Enhancement trees -----------------------------------------------------------------

CREATE TABLE IF NOT EXISTS enhancement_trees (
    id         INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name       TEXT    NOT NULL UNIQUE,               -- <Name>
    version    INTEGER,                               -- <Version>
    kind       TEXT    NOT NULL CHECK (kind {tree_kind}),  -- from <IsRacialTree/> etc.; default class
    is_legacy  INTEGER NOT NULL DEFAULT 0 CHECK (is_legacy IN (0, 1)),  -- <Legacy/>: a retired version
    icon       TEXT,
    background TEXT
);

CREATE TABLE IF NOT EXISTS enhancements (
    id            INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    tree_id       INTEGER NOT NULL REFERENCES enhancement_trees(id) ON DELETE CASCADE,
    internal_name TEXT    NOT NULL,                   -- <InternalName>; requirements reference these
    name          TEXT    NOT NULL,
    description   TEXT,
    icon          TEXT,
    x             INTEGER,                            -- <XPosition>: column
    y             INTEGER,                            -- <YPosition>: tier row (0 = core)
    cost_per_rank TEXT,                               -- JSON array: <CostPerRank>
    ranks         INTEGER,
    min_spent     INTEGER,                            -- <MinSpent>: AP in the tree before this unlocks
    is_tier5      INTEGER NOT NULL DEFAULT 0 CHECK (is_tier5 IN (0, 1)),
    is_clickie    INTEGER NOT NULL DEFAULT 0 CHECK (is_clickie IN (0, 1)),
    arrows        TEXT,                               -- JSON array: ArrowUp, ArrowRight, …
    cooldown_seconds INTEGER,                         -- <Attack><Cooldown>, first value
    duration_seconds INTEGER,                         -- <Attack><FollowOn><Duration>, first value
    UNIQUE (tree_id, internal_name)
);

-- One of the choices a selector enhancement offers.
CREATE TABLE IF NOT EXISTS enhancement_selections (
    id             INTEGER PRIMARY KEY,
    slug           TEXT NOT NULL UNIQUE,
    enhancement_id INTEGER NOT NULL REFERENCES enhancements(id) ON DELETE CASCADE,
    sort_order     INTEGER NOT NULL,
    name           TEXT    NOT NULL,
    description    TEXT,
    icon           TEXT,
    cost_per_rank  TEXT,
    ranks          INTEGER,
    min_spent      INTEGER,
    is_clickie     INTEGER NOT NULL DEFAULT 0 CHECK (is_clickie IN (0, 1)),
    cooldown_seconds INTEGER,                         -- <Attack><Cooldown>, first value
    duration_seconds INTEGER,                         -- <Attack><FollowOn><Duration>, first value
    UNIQUE (enhancement_id, sort_order)
);

-- Enhancements (by internal name) a selector excludes.
CREATE TABLE IF NOT EXISTS enhancement_selector_exclusions (
    enhancement_id INTEGER NOT NULL REFERENCES enhancements(id) ON DELETE CASCADE,
    internal_name  TEXT    NOT NULL,
    PRIMARY KEY (enhancement_id, internal_name)
);

-- Spells ------------------------------------------------------------------------------

CREATE TABLE IF NOT EXISTS spells (
    id               INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name             TEXT    NOT NULL UNIQUE,
    description      TEXT,
    icon             TEXT,
    schools          TEXT,                            -- JSON array: <School>
    max_caster_level INTEGER,
    cost             INTEGER,                         -- <Cost>, when fixed rather than per class
    metamagics       TEXT                             -- JSON array of the metamagic flags present
);

CREATE TABLE IF NOT EXISTS spell_damage (
    id                INTEGER PRIMARY KEY,
    spell_id          INTEGER NOT NULL REFERENCES spells(id) ON DELETE CASCADE,
    sort_order        INTEGER NOT NULL,
    base_dice_number  INTEGER,
    base_dice_sides   INTEGER,
    base_dice_bonus   INTEGER,
    per_caster_levels INTEGER,                        -- bonus dice every N caster levels
    bonus_dice_number INTEGER,
    bonus_dice_sides  INTEGER,
    bonus_dice_bonus  INTEGER,
    damage            TEXT,                           -- <Damage> type
    spell_power       TEXT                            -- <SpellPower> that scales it
);

CREATE TABLE IF NOT EXISTS spell_dcs (
    id               INTEGER PRIMARY KEY,
    spell_id         INTEGER NOT NULL REFERENCES spells(id) ON DELETE CASCADE,
    sort_order       INTEGER NOT NULL,
    dc_type          TEXT,
    dc_versus        TEXT,
    schools          TEXT,                            -- JSON array
    casting_stat_mod INTEGER NOT NULL DEFAULT 0 CHECK (casting_stat_mod IN (0, 1)),
    amount           TEXT,                            -- JSON array
    mod_abilities    TEXT                             -- JSON array
);

-- Augments ------------------------------------------------------------------------

CREATE TABLE IF NOT EXISTS augments (
    id                 INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name               TEXT    NOT NULL,               -- <Name>
    family             TEXT    NOT NULL,               -- source file stem: 'Ruby', 'Cannith and random item', …
    description        TEXT,                           -- <Description>
    effect_description TEXT,                           -- <EffectDescription>, joined
    min_level          INTEGER,                        -- <MinLevel>
    icon               TEXT,                           -- <Icon>
    choose_level       INTEGER NOT NULL DEFAULT 0 CHECK (choose_level IN (0, 1)),  -- <ChooseLevel/>
    levels             TEXT,                           -- JSON array: <Levels>
    level_values       TEXT,                           -- JSON array: <LevelValue>
    level_values2      TEXT,                           -- JSON array: <LevelValue2>
    dual_values        INTEGER NOT NULL DEFAULT 0 CHECK (dual_values IN (0, 1)),
    enter_value        INTEGER NOT NULL DEFAULT 0 CHECK (enter_value IN (0, 1)),
    suppress_set_bonus INTEGER NOT NULL DEFAULT 0 CHECK (suppress_set_bonus IN (0, 1)),
    set_bonus          TEXT,                           -- <SetBonus>
    adds_augment       TEXT,                           -- <AddAugment>: slot type this augment opens next
    grants_augment     TEXT,                           -- <GrantAugment>: colour slot this augment adds
    weapon_class       TEXT,                           -- <WeaponClass>
    provenance         TEXT    NOT NULL DEFAULT 'maetrim' CHECK (provenance {provenance})  -- 'wiki' for an augment file flagged `is_wiki_only`
);
-- Names repeat within a family (the same "Use Magic Device" exists for several slot sets), so
-- the identity is the row, not the name.
CREATE INDEX IF NOT EXISTS idx_augments_name ON augments(name);

CREATE TABLE IF NOT EXISTS augment_slots (
    augment_id INTEGER NOT NULL REFERENCES augments(id) ON DELETE CASCADE,
    slot_id    INTEGER NOT NULL REFERENCES augment_slot_types(id),  -- each <Type>
    PRIMARY KEY (augment_id, slot_id)
);
CREATE INDEX IF NOT EXISTS idx_augment_slots_slot ON augment_slots(slot_id);

CREATE TABLE IF NOT EXISTS augment_socket_grants (
    augment_id INTEGER NOT NULL REFERENCES augments(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    slot_id INTEGER NOT NULL REFERENCES augment_slot_types(id),
    PRIMARY KEY (augment_id, sort_order)
);

CREATE TABLE IF NOT EXISTS augment_effects (
    augment_id     INTEGER NOT NULL REFERENCES augments(id) ON DELETE CASCADE,
    alias TEXT,
    effect_id     INTEGER NOT NULL REFERENCES effects(id),
    bonus_type_id  INTEGER REFERENCES bonus_types(id),
    value          INTEGER,
    value2         INTEGER,
    sort_order     INTEGER NOT NULL,
    CHECK ((value IS NULL) <= (value2 IS NULL)),
    PRIMARY KEY (augment_id, sort_order)
);

-- Crafting (data files) --------------------------------------------------

-- A crafting system as one wiki page describes it. Its options are Maetrim's augments in `families`.
CREATE TABLE IF NOT EXISTS crafting_systems (
    id      INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name    TEXT    NOT NULL UNIQUE,
    page    TEXT    NOT NULL,
    slot_order TEXT CHECK (slot_order {crafting_slot_order}),
    has_item_input INTEGER CHECK (has_item_input IN (0, 1)),
    has_item_output INTEGER CHECK (has_item_output IN (0, 1)),
    can_apply_to_any_item INTEGER CHECK (can_apply_to_any_item IN (0, 1)),
    pack_id INTEGER REFERENCES adventure_packs(id)
);

CREATE TABLE IF NOT EXISTS crafting_system_families (
    system_id INTEGER NOT NULL REFERENCES crafting_systems(id) ON DELETE CASCADE,
    family    TEXT    NOT NULL,                        -- augments.family
    PRIMARY KEY (system_id, family)
);

CREATE TABLE IF NOT EXISTS crafting_stations (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind {station_kind}),
    place TEXT,
    quest_id INTEGER REFERENCES quests(id),
    sort_order INTEGER NOT NULL,
    CHECK (kind = 'interface' OR place IS NOT NULL)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_crafting_stations_name_variant
    ON crafting_stations(name, COALESCE(variant, ''));

CREATE TABLE IF NOT EXISTS crafting_system_stations (
    system_id INTEGER NOT NULL REFERENCES crafting_systems(id) ON DELETE CASCADE,
    station_id INTEGER NOT NULL REFERENCES crafting_stations(id),
    sort_order INTEGER NOT NULL,
    note TEXT,
    PRIMARY KEY (system_id, station_id)
);

CREATE TABLE IF NOT EXISTS crafting_recipe_groups (
    id INTEGER PRIMARY KEY,
    system_id INTEGER NOT NULL REFERENCES crafting_systems(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    name TEXT NOT NULL,
    slot_id INTEGER REFERENCES augment_slot_types(id),
    consumed_outputs INTEGER CHECK (consumed_outputs IS NULL OR consumed_outputs > 0),
    is_random INTEGER NOT NULL DEFAULT 0 CHECK (is_random IN (0, 1)),
    UNIQUE (system_id, name),
    UNIQUE (slot_id)
);

CREATE VIEW IF NOT EXISTS crafting_system_items (crafting_system_id, item_id) AS
SELECT crafting_system_id, owner_id FROM crafting_outputs WHERE owner_kind = 'item'
UNION
{upgraded_items};

CREATE VIEW IF NOT EXISTS crafting_system_item_facts AS
WITH cost_evidence AS (
    SELECT recipe.system_id,
        ({item_input_cost} OR ingredient.is_item_placeholder) AS has_item_input,
        cost.{item_rule_column} IS NOT NULL AS can_apply_to_any_item
    FROM crafting_recipe_ingredients cost
    JOIN crafting_recipes recipe ON recipe.id = cost.recipe_id
    LEFT JOIN crafting_ingredients ingredient ON ingredient.id = cost.ingredient_id
    UNION ALL
    SELECT recipe_group.system_id,
        ({item_input_cost} OR ingredient.is_item_placeholder),
        cost.{item_rule_column} IS NOT NULL
    FROM crafting_recipe_group_costs cost
    JOIN crafting_recipe_groups recipe_group ON recipe_group.id = cost.recipe_group_id
    LEFT JOIN crafting_ingredients ingredient ON ingredient.id = cost.ingredient_id
), evidence AS (
    SELECT id AS crafting_system_id,
        id IN (SELECT reach.crafting_system_id FROM crafting_system_items reach
               JOIN items item ON item.id = reach.item_id WHERE NOT item.is_legacy) AS has_items,
        id IN (SELECT crafting_system_id FROM crafting_system_items) AS modeled_has_item_output,
        id IN (SELECT system_id FROM ({upgraded_items})
               UNION SELECT system_id FROM cost_evidence WHERE has_item_input) AS modeled_has_item_input,
        id IN (SELECT system_id FROM cost_evidence WHERE can_apply_to_any_item) AS modeled_can_apply_to_any_item
    FROM crafting_systems
)
SELECT evidence.*,
    CASE WHEN evidence.has_items THEN evidence.modeled_has_item_input
         ELSE COALESCE(system.has_item_input, evidence.modeled_has_item_input) END AS has_item_input,
    CASE WHEN evidence.has_items THEN 1
         ELSE COALESCE(system.has_item_output, evidence.modeled_has_item_output) END AS has_item_output,
    CASE WHEN evidence.has_items THEN evidence.modeled_can_apply_to_any_item
         ELSE COALESCE(system.can_apply_to_any_item, 0) END AS can_apply_to_any_item
FROM evidence JOIN crafting_systems system ON system.id = evidence.crafting_system_id;

CREATE TABLE IF NOT EXISTS crafting_recipe_group_effects (
    recipe_group_id INTEGER NOT NULL REFERENCES crafting_recipe_groups(id) ON DELETE CASCADE,
    alias TEXT,
    effect_id INTEGER NOT NULL REFERENCES effects(id),
    bonus_type_id INTEGER REFERENCES bonus_types(id),
    value INTEGER,
    value2 INTEGER,
    sort_order INTEGER NOT NULL,
    equipment_slot_id INTEGER REFERENCES equipment_slots(id),
    CHECK ((value IS NULL) <= (value2 IS NULL)),
    PRIMARY KEY (recipe_group_id, sort_order)
);
CREATE INDEX IF NOT EXISTS idx_crafting_recipe_group_effects_effect ON crafting_recipe_group_effects(effect_id);

CREATE TABLE IF NOT EXISTS crafting_recipe_group_costs (
    recipe_group_id INTEGER NOT NULL REFERENCES crafting_recipe_groups(id) ON DELETE CASCADE,
    tier TEXT NOT NULL CHECK (tier {crafting_tier}),
    sort_order INTEGER NOT NULL,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    {crafting_cost_references},
    PRIMARY KEY (recipe_group_id, tier, sort_order)
);

CREATE TABLE IF NOT EXISTS item_lists (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL UNIQUE CHECK (trim(name) <> '')
);

CREATE TABLE IF NOT EXISTS item_list_members (
    list_id INTEGER NOT NULL REFERENCES item_lists(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items(id),
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0),
    PRIMARY KEY (list_id, sort_order),
    UNIQUE (list_id, item_id)
);

CREATE TABLE IF NOT EXISTS item_rules (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL UNIQUE CHECK (trim(name) <> ''),
    requirement TEXT CHECK (requirement IS NULL OR trim(requirement) <> '')
);

CREATE TABLE IF NOT EXISTS item_rule_alternatives (
    id INTEGER PRIMARY KEY,
    item_rule_id INTEGER NOT NULL REFERENCES item_rules(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0),
    UNIQUE (item_rule_id, sort_order)
);

CREATE TABLE IF NOT EXISTS item_rule_conditions (
    alternative_id INTEGER NOT NULL REFERENCES item_rule_alternatives(id) ON DELETE CASCADE,
    fact TEXT NOT NULL CHECK (fact {item_fact}),
    value TEXT NOT NULL CHECK (trim(value) <> ''),
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0),
    PRIMARY KEY (alternative_id, fact, value),
    CHECK (fact <> 'category' OR value {item_category})
);

CREATE VIEW IF NOT EXISTS item_rule_items (item_rule_id, item_id) AS
SELECT DISTINCT alternative.item_rule_id, item.id
FROM item_rule_alternatives alternative CROSS JOIN items item
WHERE NOT EXISTS (
    SELECT 1 FROM item_rule_conditions condition
    WHERE condition.alternative_id = alternative.id
    GROUP BY condition.fact
    HAVING NOT MAX(COALESCE({item_fact_matches}, 0))
);

CREATE VIEW IF NOT EXISTS accepted_items (item_list_id, item_rule_id, item_id) AS
SELECT list_id, NULL, item_id FROM item_list_members
UNION ALL
SELECT NULL, item_rule_id, item_id FROM item_rule_items;

CREATE TABLE IF NOT EXISTS crafting_ingredients (
    id        INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name      TEXT    NOT NULL,
    tier      TEXT    NOT NULL CHECK (tier {crafting_tier}),
    is_item_placeholder INTEGER NOT NULL DEFAULT 0 CHECK (is_item_placeholder IN (0, 1)),
    bind      TEXT,                                    -- as the wiki writes it
    source    TEXT                                     -- where it drops, free text
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_crafting_ingredients_name_variant
    ON crafting_ingredients(name, COALESCE(variant, ''));

-- One row of a wiki recipe table: what `option` costs and the augments or socket it yields.
CREATE TABLE IF NOT EXISTS crafting_recipes (
    id             INTEGER PRIMARY KEY,
    system_id      INTEGER NOT NULL REFERENCES crafting_systems(id) ON DELETE CASCADE,
    tier           TEXT    NOT NULL CHECK (tier {crafting_tier}),
    recipe_group_id INTEGER REFERENCES crafting_recipe_groups(id),
    yields_ingredient_id INTEGER REFERENCES crafting_ingredients(id),
    grants_slot_id INTEGER REFERENCES augment_slot_types(id),   -- the socket the row adds to the item
    option         TEXT    NOT NULL,                            -- the wiki's label for the row
    note           TEXT,
    focus_path     TEXT,
    sort_order     INTEGER NOT NULL                             -- position in the system's file entry
);
CREATE INDEX IF NOT EXISTS idx_crafting_recipes_system ON crafting_recipes(system_id, sort_order);

CREATE TABLE IF NOT EXISTS crafting_recipe_items (
    recipe_id INTEGER NOT NULL REFERENCES crafting_recipes(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (recipe_id, item_id)
);
CREATE INDEX IF NOT EXISTS idx_crafting_recipe_items_item ON crafting_recipe_items(item_id);

CREATE TABLE IF NOT EXISTS crafting_recipe_augments (
    recipe_id  INTEGER NOT NULL REFERENCES crafting_recipes(id) ON DELETE CASCADE,
    augment_id INTEGER NOT NULL REFERENCES augments(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (recipe_id, augment_id)
);
CREATE INDEX IF NOT EXISTS idx_crafting_recipe_augments_augment ON crafting_recipe_augments(augment_id);

CREATE TABLE IF NOT EXISTS crafting_recipe_ingredients (
    recipe_id     INTEGER NOT NULL REFERENCES crafting_recipes(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    quantity      INTEGER NOT NULL CHECK (quantity > 0),
    {crafting_cost_references},
    PRIMARY KEY (recipe_id, sort_order)
);

CREATE VIEW IF NOT EXISTS crafting_recipe_inherited_costs
    (recipe_id, sort_order, {crafting_cost_columns}, tier, quantity, cost_tier) AS
SELECT recipe.id, cost.sort_order, {crafting_cost_projection}, recipe.tier, cost.quantity, cost.tier
FROM crafting_recipes recipe
JOIN crafting_recipe_group_costs cost ON cost.recipe_group_id = recipe.recipe_group_id
    AND (cost.tier = recipe.tier OR (cost.tier = 'any' AND NOT EXISTS (
        SELECT 1 FROM crafting_recipe_group_costs exact
        WHERE exact.recipe_group_id = recipe.recipe_group_id AND exact.tier = recipe.tier
    )));

CREATE VIEW IF NOT EXISTS crafting_recipe_effective_costs
    (recipe_id, sort_order, {crafting_cost_columns}, tier, quantity, is_inherited) AS
SELECT cost.recipe_id, cost.sort_order, {crafting_cost_projection}, recipe.tier, cost.quantity, 0
FROM crafting_recipe_ingredients cost JOIN crafting_recipes recipe ON recipe.id = cost.recipe_id
UNION ALL
SELECT cost.recipe_id, cost.sort_order, {crafting_cost_projection}, cost.tier, cost.quantity, 1
FROM crafting_recipe_inherited_costs cost;

CREATE TABLE IF NOT EXISTS crafting_unlocks (
    id INTEGER PRIMARY KEY,
    system_id INTEGER REFERENCES crafting_systems(id) ON DELETE CASCADE,
    station_id INTEGER REFERENCES crafting_stations(id) ON DELETE CASCADE,
    recipe_id INTEGER REFERENCES crafting_recipes(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind {crafting_unlock_kind}),
    quest_id INTEGER REFERENCES quests(id),
    patron_id INTEGER REFERENCES patrons(id),
    pack_id INTEGER REFERENCES adventure_packs(id),
    item_id INTEGER REFERENCES items(id),
    crafting_ingredient_id INTEGER REFERENCES crafting_ingredients(id),
    feat_id INTEGER REFERENCES feats(id),
    value INTEGER,
    text TEXT NOT NULL,
    CHECK ((system_id IS NOT NULL) + (station_id IS NOT NULL) + (recipe_id IS NOT NULL) = 1),
    CHECK ((quest_id IS NOT NULL) = (kind IN ('quest', 'raid_flagging'))),
    CHECK ((patron_id IS NOT NULL) = (kind = 'favor')),
    CHECK ((pack_id IS NOT NULL) = (kind = 'pack')),
    CHECK ((feat_id IS NOT NULL) = (kind = 'feat')),
    CHECK ((item_id IS NOT NULL) + (crafting_ingredient_id IS NOT NULL) = (kind = 'kept_item')),
    CHECK ((value IS NOT NULL) = (kind IN ('favor', 'level', 'guild_amenity', 'crafting_level', 'reaper_experience')))
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_crafting_recipes_group_key ON crafting_recipes(id,recipe_group_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_crafting_recipe_groups_slot_key ON crafting_recipe_groups(id,slot_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_item_augment_slots_slot_key ON item_augment_slots(item_id,sort_order,slot_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_item_augment_slots_set_key ON item_augment_slots(item_id,sort_order,option_set_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_socket_options_set_key ON socket_options(set_id,id);

CREATE TABLE IF NOT EXISTS crafting_recipe_upgrades (
    recipe_id INTEGER NOT NULL REFERENCES crafting_recipes(id),
    recipe_group_id INTEGER NOT NULL,
    slot_id INTEGER NOT NULL REFERENCES augment_slot_types(id),
    item_id INTEGER NOT NULL REFERENCES items(id),
    sort_order INTEGER NOT NULL,
    PRIMARY KEY (recipe_id,item_id,sort_order),
    FOREIGN KEY (recipe_id,recipe_group_id) REFERENCES crafting_recipes(id,recipe_group_id),
    FOREIGN KEY (recipe_group_id,slot_id) REFERENCES crafting_recipe_groups(id,slot_id),
    FOREIGN KEY (item_id,sort_order,slot_id) REFERENCES item_augment_slots(item_id,sort_order,slot_id)
);

CREATE TABLE IF NOT EXISTS crafting_recipe_upgrade_options (
    recipe_id INTEGER NOT NULL REFERENCES crafting_recipes(id),
    item_id INTEGER NOT NULL REFERENCES items(id),
    sort_order INTEGER NOT NULL,
    option_set_id INTEGER NOT NULL REFERENCES socket_option_sets(id),
    option_id INTEGER NOT NULL,
    PRIMARY KEY (recipe_id,item_id,sort_order,option_id),
    FOREIGN KEY (recipe_id,item_id,sort_order) REFERENCES crafting_recipe_upgrades(recipe_id,item_id,sort_order),
    FOREIGN KEY (item_id,sort_order,option_set_id) REFERENCES item_augment_slots(item_id,sort_order,option_set_id),
    FOREIGN KEY (option_set_id,option_id) REFERENCES socket_options(set_id,id)
);
CREATE INDEX IF NOT EXISTS idx_crafting_recipe_upgrade_options_option ON crafting_recipe_upgrade_options(option_id);

CREATE TABLE IF NOT EXISTS item_option_no_recipe_reasons (
    item_id INTEGER NOT NULL REFERENCES items(id),
    sort_order INTEGER NOT NULL,
    option_set_id INTEGER NOT NULL REFERENCES socket_option_sets(id),
    option_id INTEGER NOT NULL,
    no_recipe_reason TEXT NOT NULL CHECK (TRIM(no_recipe_reason) <> ''),
    PRIMARY KEY (item_id,sort_order,option_id),
    FOREIGN KEY (item_id,sort_order,option_set_id) REFERENCES item_augment_slots(item_id,sort_order,option_set_id),
    FOREIGN KEY (option_set_id,option_id) REFERENCES socket_options(set_id,id)
);

CREATE VIEW IF NOT EXISTS crafting_lone_recipes (recipe_id) AS
SELECT MIN(id) FROM crafting_recipes WHERE recipe_group_id IS NOT NULL
GROUP BY recipe_group_id HAVING COUNT(*)=1;

CREATE VIEW IF NOT EXISTS crafting_recipe_item_upgrades (recipe_id,item_id,sort_order,option_id) AS
SELECT upgrade.recipe_id,upgrade.item_id,upgrade.sort_order,choice.option_id
FROM crafting_recipe_upgrades upgrade
LEFT JOIN crafting_recipe_upgrade_options choice USING(recipe_id,item_id,sort_order)
UNION
SELECT recipe.id,socket.item_id,socket.sort_order,choice.id
FROM crafting_recipes recipe
JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id
JOIN item_augment_slots socket ON socket.slot_id=recipe_group.slot_id
LEFT JOIN socket_options choice ON choice.set_id=socket.option_set_id
WHERE recipe.id IN (SELECT recipe_id FROM crafting_lone_recipes)
  AND NOT EXISTS (SELECT 1 FROM crafting_recipe_augments yielded WHERE yielded.recipe_id=recipe.id);

CREATE VIEW IF NOT EXISTS crafting_socket_mirrors (recipe_group_id, socket_id, mirror_id, labels) AS
SELECT DISTINCT recipe_group.id,recipe_group.slot_id,fits.slot_id,
    socket.label || ' / ' || mirror.label
FROM crafting_recipe_groups recipe_group JOIN augment_slot_types socket ON socket.id=recipe_group.slot_id
JOIN crafting_recipes recipe ON recipe.recipe_group_id=recipe_group.id
JOIN crafting_recipe_augments yielded ON yielded.recipe_id=recipe.id
JOIN augment_slots fits ON fits.augment_id=yielded.augment_id
JOIN augment_slot_types mirror ON mirror.id=fits.slot_id
WHERE mirror.not_crafting_reason IS NOT NULL AND mirror.id<>socket.id;

CREATE VIEW IF NOT EXISTS item_reachable_slot_types (item_id, slot_id) AS
WITH RECURSIVE group_slots(recipe_group_id, slot_id) AS (
    SELECT id,slot_id FROM crafting_recipe_groups WHERE slot_id IS NOT NULL
    UNION SELECT recipe_group_id,mirror_id FROM crafting_socket_mirrors
), grants(slot_id, option_set_id, item_id, granted_slot_id) AS (
    SELECT fits.slot_id,NULL,NULL,grant.slot_id
    FROM augment_slots fits JOIN augment_socket_grants grant USING(augment_id)
    JOIN slot_type_kinds kind ON kind.slot_id=fits.slot_id
    WHERE kind.kind IN ('augment_socket','crafting_slot')
    UNION
    SELECT pool.slot_id,pool.id,NULL,grant.slot_id FROM socket_option_sets pool
    JOIN socket_options choice ON choice.set_id=pool.id
    JOIN socket_option_grants grant ON grant.option_id=choice.id
    JOIN slot_type_kinds kind ON kind.slot_id=pool.slot_id
    WHERE kind.kind IN ('crafting_slot','random_effect')
    UNION
    SELECT recipe_group.slot_id,NULL,NULL,grant.slot_id FROM crafting_recipe_groups recipe_group
    JOIN crafting_recipes recipe ON recipe.recipe_group_id=recipe_group.id
    JOIN crafting_recipe_augments yielded ON yielded.recipe_id=recipe.id
    JOIN augment_socket_grants grant ON grant.augment_id=yielded.augment_id
    WHERE recipe_group.slot_id IS NOT NULL
    UNION
    SELECT recipe_group.slot_id,NULL,NULL,recipe.grants_slot_id FROM group_slots recipe_group
    JOIN crafting_recipes recipe ON recipe.recipe_group_id=recipe_group.recipe_group_id
    WHERE recipe.grants_slot_id IS NOT NULL AND recipe.id IN (
        SELECT recipe_id FROM crafting_lone_recipes UNION SELECT recipe_id FROM crafting_recipe_augments)
    UNION
    SELECT upgrade.slot_id,NULL,upgrade.item_id,recipe.grants_slot_id FROM crafting_recipe_upgrades upgrade
    JOIN crafting_recipes recipe ON recipe.id=upgrade.recipe_id
    WHERE recipe.grants_slot_id IS NOT NULL
), reachable(item_id, slot_id, option_set_id) AS (
    SELECT socket.item_id,socket.slot_id,socket.option_set_id
    FROM item_augment_slots socket JOIN items item ON item.id=socket.item_id WHERE NOT item.is_legacy
    UNION
    SELECT reachable.item_id,grant.granted_slot_id,NULL FROM reachable
    JOIN grants grant ON grant.slot_id=reachable.slot_id
      AND (grant.option_set_id IS NULL OR grant.option_set_id=reachable.option_set_id)
      AND (grant.item_id IS NULL OR grant.item_id=reachable.item_id)
)
SELECT DISTINCT item_id,slot_id FROM reachable;

CREATE VIEW IF NOT EXISTS slot_type_kinds (slot_id, kind, crafting_system_id) AS
WITH crafting_slots(slot_id, system_id) AS (
    SELECT slot_id,system_id FROM crafting_recipe_groups WHERE slot_id IS NOT NULL
    UNION
    SELECT mirror.mirror_id,recipe_group.system_id FROM crafting_socket_mirrors mirror
    JOIN crafting_recipe_groups recipe_group ON recipe_group.id=mirror.recipe_group_id
)
SELECT id,'augment_socket',NULL FROM augment_slot_types WHERE family='standard'
UNION ALL
SELECT slot_id,'crafting_slot',system_id FROM crafting_slots
UNION ALL
SELECT id,'random_effect',NULL FROM augment_slot_types WHERE is_rolled_on_drop
UNION ALL
SELECT slot.id,'crafting_slot',NULL FROM augment_slot_types slot
WHERE slot.not_crafting_reason IS NOT NULL AND slot.family<>'standard' AND NOT slot.is_rolled_on_drop
  AND slot.id NOT IN (SELECT slot_id FROM crafting_slots)
  AND slot.id IN (SELECT socket.slot_id FROM item_augment_slots socket
                  JOIN items item ON item.id=socket.item_id WHERE item.is_legacy)
  AND NOT EXISTS (SELECT 1 FROM item_augment_slots socket JOIN items item ON item.id=socket.item_id
                  WHERE socket.slot_id=slot.id AND NOT item.is_legacy);

CREATE VIEW IF NOT EXISTS item_slot_kinds (item_id, sort_order, kind, crafting_system_id) AS
SELECT socket.item_id,socket.sort_order,kind.kind,kind.crafting_system_id
FROM item_augment_slots socket JOIN slot_type_kinds kind ON kind.slot_id=socket.slot_id;

CREATE VIEW IF NOT EXISTS crafting_system_slot_orders (system_id, slot_order) AS
WITH system_groups AS (
    SELECT kind.crafting_system_id system_id,kind.slot_id,recipe_group.id recipe_group_id
    FROM slot_type_kinds kind JOIN crafting_recipe_groups recipe_group
      ON recipe_group.slot_id=kind.slot_id AND recipe_group.system_id=kind.crafting_system_id
    WHERE kind.kind='crafting_slot'
    UNION
    SELECT kind.crafting_system_id,kind.slot_id,mirror.recipe_group_id
    FROM slot_type_kinds kind JOIN crafting_socket_mirrors mirror ON mirror.mirror_id=kind.slot_id
    JOIN crafting_recipe_groups recipe_group ON recipe_group.id=mirror.recipe_group_id
      AND recipe_group.system_id=kind.crafting_system_id
    WHERE kind.kind='crafting_slot'
), items_with_multiple_groups AS (
    SELECT groups.system_id,reachable.item_id
    FROM item_reachable_slot_types reachable JOIN system_groups groups ON groups.slot_id=reachable.slot_id
    GROUP BY groups.system_id,reachable.item_id HAVING COUNT(DISTINCT groups.recipe_group_id)>1
)
SELECT system.id,COALESCE(system.slot_order,CASE WHEN multiple.system_id IS NULL THEN 'any' END)
FROM crafting_systems system
LEFT JOIN (SELECT DISTINCT system_id FROM items_with_multiple_groups) multiple ON multiple.system_id=system.id;

-- Corrections (data files) ------------------------------------------------

-- A known mistake in Maetrim's data and the value that replaced it. Values are JSON (318, "text", null).
CREATE TABLE IF NOT EXISTS corrections (
    id         INTEGER PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind {correction_kind}),
    name       TEXT NOT NULL,                          -- the row's name in Maetrim's files
    qualifier  TEXT NOT NULL DEFAULT '',               -- the part of the row it narrows to: a family, a bonus, a socket
    field      TEXT NOT NULL,
    from_value TEXT NOT NULL,                          -- his value, as JSON
    to_value   TEXT NOT NULL,                          -- the value written, as JSON
    answered_amounts TEXT NOT NULL DEFAULT '[]',
    reason     TEXT NOT NULL,
    source     TEXT,
    in_game    INTEGER NOT NULL DEFAULT 0 CHECK (in_game IN (0, 1)),
    read       TEXT NOT NULL,                          -- YYYY-MM-DD the source was read
    CHECK ((source IS NOT NULL AND in_game = 0) OR (source IS NULL AND in_game = 1)),
    UNIQUE (kind, name, qualifier, field)
);
CREATE INDEX IF NOT EXISTS idx_corrections_kind_name ON corrections(kind, name);

-- Sets and filigrees ------------------------------------------------------------

CREATE TABLE IF NOT EXISTS set_bonuses (
    id              INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name            TEXT    NOT NULL UNIQUE,           -- <SetBonus><Type>
    icon            TEXT,                              -- <Icon>
    is_filigree_set INTEGER NOT NULL DEFAULT 0 CHECK (is_filigree_set IN (0, 1))
);

CREATE TABLE IF NOT EXISTS set_bonus_tiers (
    id             INTEGER PRIMARY KEY,
    set_id         INTEGER NOT NULL REFERENCES set_bonuses(id) ON DELETE CASCADE,
    equipped_count INTEGER NOT NULL,                   -- <Buff><EquippedCount>
    UNIQUE (set_id, equipped_count)
);

CREATE TABLE IF NOT EXISTS set_bonus_tier_effects (
    tier_id        INTEGER NOT NULL REFERENCES set_bonus_tiers(id) ON DELETE CASCADE,
    alias TEXT,
    effect_id     INTEGER NOT NULL REFERENCES effects(id),
    bonus_type_id  INTEGER REFERENCES bonus_types(id),
    value          INTEGER,
    value2         INTEGER,
    sort_order     INTEGER NOT NULL,
    CHECK ((value IS NULL) <= (value2 IS NULL)),
    PRIMARY KEY (tier_id, sort_order)
);
CREATE INDEX IF NOT EXISTS idx_set_bonus_tier_effects_effect
    ON set_bonus_tier_effects(effect_id);

CREATE TABLE IF NOT EXISTS set_bonus_items (
    set_id  INTEGER NOT NULL REFERENCES set_bonuses(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    PRIMARY KEY (set_id, item_id)
);
CREATE INDEX IF NOT EXISTS idx_set_bonus_items_item ON set_bonus_items(item_id);

-- Augments whose <SetBonus> names the set: slotting one counts towards it (crafting systems, named augments).
CREATE TABLE IF NOT EXISTS set_bonus_augments (
    set_id     INTEGER NOT NULL REFERENCES set_bonuses(id) ON DELETE CASCADE,
    augment_id INTEGER NOT NULL REFERENCES augments(id) ON DELETE CASCADE,
    PRIMARY KEY (set_id, augment_id)
);
CREATE INDEX IF NOT EXISTS idx_set_bonus_augments_augment ON set_bonus_augments(augment_id);

CREATE TABLE IF NOT EXISTS filigrees (
    id          INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name        TEXT    NOT NULL UNIQUE,               -- <Filigree><Name>
    description TEXT,                                  -- <Description>
    icon        TEXT,                                  -- <Icon>
    menu        TEXT,                                  -- <Menu>
    set_id      INTEGER REFERENCES set_bonuses(id)     -- <SetBonus>
);

-- Buffs --------------------------------------------------------------------------

-- A guild airship amenity; its effects are modifiers with source_kind 'guild_buff', most with
-- amount_type 'TotalLevel' and one amount per character level.
CREATE TABLE IF NOT EXISTS guild_buffs (
    id          INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name        TEXT    NOT NULL UNIQUE,               -- GuildBuffs.xml <GuildBuff><Name>
    description TEXT,
    guild_level INTEGER                                -- <Level>: the guild level that unlocks it
);

-- A spell, potion, song or party buff a planner can toggle on (SelfAndPartyBuffs.xml); its effects
-- are modifiers with source_kind 'optional_buff'.
CREATE TABLE IF NOT EXISTS optional_buffs (
    id          INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name        TEXT    NOT NULL UNIQUE,               -- <OptionalBuff><Name>
    icon        TEXT,
    description TEXT
);

-- A sentient jewel: the personality a sentient weapon's filigrees slot into.
CREATE TABLE IF NOT EXISTS sentient_gems (
    id          INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name        TEXT    NOT NULL UNIQUE,               -- Sentient.gems.xml <Gem><Name>
    icon        TEXT,                                  -- SentientGemImages/<icon>.png
    description TEXT                                   -- <Description>: the voice actor credit
);

-- Clickies ------------------------------------------------------------------------

CREATE TABLE IF NOT EXISTS clickies (
    id          INTEGER PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    variant TEXT,
    name        TEXT    NOT NULL UNIQUE,               -- ItemClickies.xml <Spell><Name>
    description TEXT,
    icon        TEXT,
    school      TEXT
);

-- An item's clickable ability by name. Most names are ItemClickies.xml entries (`clickie_id`);
-- the rest are real spells and resolve to `spell_id` once the spells stage lands.
CREATE TABLE IF NOT EXISTS item_clickies (
    item_id    INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL,
    name       TEXT    NOT NULL,                      -- <Effect><Item> of the ItemClickie effect
    clickie_id INTEGER REFERENCES clickies(id),
    spell_id   INTEGER REFERENCES spells(id),         -- when the name is a real spell instead
    PRIMARY KEY (item_id, sort_order)
);

CREATE VIEW IF NOT EXISTS source_places (
    source_id, source_kind, item_id, augment_id, quest_id, event_id, vendor_id, is_rare, loot_type, chest
) AS
SELECT {quest_source_id}, 'quest', {source_item}, {source_augment}, owned.quest_id, NULL,
       NULL, owned.is_rare, owned.loot_type, owned.chest
FROM quest_drops owned
UNION ALL
SELECT {event_source_id}, 'event', {source_item}, {source_augment}, NULL, owned.event_id,
       NULL, owned.is_rare, NULL, NULL
FROM event_rewards owned
UNION ALL
SELECT {vendor_source_id}, 'vendor', {source_item}, {source_augment}, vendor.quest_id, vendor.event_id,
       owned.vendor_id, owned.is_rare, NULL, NULL
FROM vendors vendor CROSS JOIN vendor_offers owned ON vendor.id = owned.vendor_id
WHERE vendor.quest_id IS NOT NULL OR vendor.event_id IS NOT NULL;

CREATE VIEW IF NOT EXISTS loot_adventure_packs (item_id, augment_id, pack_id, source_kind, source_id) AS
SELECT DISTINCT loot.item_id, loot.augment_id, pack.id, loot.kind, loot.id
FROM sources loot
LEFT JOIN quest_chain_quests chain_quest ON chain_quest.chain_id = loot.chain_id
LEFT JOIN saga_quests saga_quest ON saga_quest.saga_id = loot.saga_id
LEFT JOIN vendors vendor ON vendor.id = loot.vendor_id
LEFT JOIN quests quest ON quest.id = COALESCE(loot.quest_id, vendor.quest_id, chain_quest.quest_id, saga_quest.quest_id)
LEFT JOIN crafting_systems crafting_system ON crafting_system.id = loot.crafting_system_id
JOIN adventure_packs pack ON pack.id = COALESCE(loot.pack_id, quest.pack_id, crafting_system.pack_id, vendor.pack_id)
WHERE NOT pack.is_free_to_play OR (
    (loot.chain_id IS NULL OR NOT EXISTS (
        SELECT 1 FROM quest_chain_quests member
        JOIN quests q ON q.id = member.quest_id
        LEFT JOIN adventure_packs p ON p.id = q.pack_id
        WHERE member.chain_id = loot.chain_id AND p.is_free_to_play IS NOT 1
    ))
    AND (loot.saga_id IS NULL OR NOT EXISTS (
        SELECT 1 FROM saga_quests member
        JOIN quests q ON q.id = member.quest_id
        LEFT JOIN adventure_packs p ON p.id = q.pack_id
        WHERE member.saga_id = loot.saga_id AND p.is_free_to_play IS NOT 1
    ))
);
{owner_bonuses_sql}
{source_owner_deletions}
{source_owner_indexes}
"#
    )
});

pub fn ddl() -> &'static str {
    &DDL
}
