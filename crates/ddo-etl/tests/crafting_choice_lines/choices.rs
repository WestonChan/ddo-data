use crate::fixture::authored_database::read_only_authored_database;
use ddo_model::effect_line::{
    effect_line_tables_sql, EffectLine, EffectLineAmounts, EFFECT_LINE_AMOUNTS_AND_TYPES_SQL, EFFECT_LINE_NAMES_SQL,
};
use rusqlite::{Connection, Params, Row};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct GrantedBonus {
    pub(crate) stat_id: i64,
    pub(crate) stat: String,
    pub(crate) bonus_type: String,
    pub(crate) amount: i64,
}

pub(crate) struct ServedLine {
    pub(crate) effect_id: i64,
    pub(crate) effect_name: String,
    pub(crate) name: String,
    pub(crate) printed_line: String,
    pub(crate) is_enchantment: bool,
    pub(crate) bonus_type: Option<String>,
    pub(crate) value: Option<i64>,
    pub(crate) bonuses: Vec<GrantedBonus>,
}

pub(crate) struct RawAmount {
    pub(crate) effect_type: String,
    pub(crate) amount: i64,
}

pub(crate) struct Choice {
    pub(crate) owner_kind: String,
    pub(crate) id: i64,
    pub(crate) label: String,
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) text: String,
    pub(crate) crafting_systems: BTreeSet<String>,
    pub(crate) grants_socket: bool,
    pub(crate) has_verification_request: bool,
    pub(crate) lines: Vec<ServedLine>,
    pub(crate) sets: Vec<String>,
    pub(crate) raw_amounts: Vec<RawAmount>,
}

impl Choice {
    pub(crate) fn is_made_by_crafting(&self) -> bool {
        !self.crafting_systems.is_empty()
    }

    pub(crate) fn is_settled(&self, socket_colors: &BTreeSet<String>) -> bool {
        const SENTENCE_WORDS: &[&str] = &["adds", "a", "an", "and"];
        let names_only_sockets = || {
            words_without_sockets(&self.name, socket_colors).iter().all(|word| SENTENCE_WORDS.contains(&word.as_str()))
        };
        !self.lines.is_empty() || !self.sets.is_empty() || (self.grants_socket && names_only_sockets())
    }

    pub(crate) fn printed_lines(&self) -> Vec<(&str, Option<&str>, Option<i64>)> {
        self.lines.iter().map(|line| (line.name.as_str(), line.bonus_type.as_deref(), line.value)).collect()
    }

    pub(crate) fn bonuses(&self) -> impl Iterator<Item = &GrantedBonus> {
        self.lines.iter().flat_map(|line| &line.bonuses)
    }
}

pub(crate) fn rows<T>(
    db: &Connection,
    sql: &str,
    params: impl Params,
    read: impl Fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    db.prepare(sql).unwrap().query_map(params, read).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

type OwnerKey = (String, i64);

fn owner_key(row: &Row<'_>) -> rusqlite::Result<OwnerKey> {
    Ok((row.get("owner_kind")?, row.get("owner_id")?))
}

fn served_line(row: &Row<'_>) -> rusqlite::Result<ServedLine> {
    let name: String = row.get("name")?;
    let printed_line = EffectLine {
        name: &name,
        verbose_name_template: &row.get::<_, String>("verbose_name_template")?,
        omits_bonus_type: row.get::<_, Option<bool>>("omits_bonus_type")?.unwrap_or_default(),
        amounts: EffectLineAmounts { first: row.get("template_value")?, second: row.get("template_value2")? },
        bonus_type: &row.get::<_, Option<String>>("bonus_type")?.unwrap_or_default(),
        home_bonus_type: row.get::<_, Option<String>>("home_bonus_type")?.as_deref(),
    }
    .verbose_name();
    Ok(ServedLine {
        effect_id: row.get("effect_id")?,
        effect_name: row.get("effect_name")?,
        name,
        printed_line,
        is_enchantment: row.get("is_enchantment")?,
        bonus_type: row.get("link_bonus_type")?,
        value: row.get("value")?,
        bonuses: Vec::new(),
    })
}

pub(crate) fn choices(db: &Connection) -> Vec<Choice> {
    let mut choice_by_owner = rows(
        db,
        "SELECT 'augment' AS owner_kind, id AS owner_id, 'augment ' || slug AS label, slug, name,
                COALESCE(description, '') || char(10) || COALESCE(effect_description, '') AS text,
                EXISTS (SELECT 1 FROM augment_socket_grants WHERE augment_id = augments.id) AS grants_socket,
                EXISTS (SELECT 1 FROM verification_requests WHERE owner_kind = 'augments' AND owner_id = augments.id)
                  AS has_verification_request
           FROM augments
         UNION ALL
         SELECT 'socket_option', option.id, 'socket option ' || options.slug || ' / ' || option.name, options.slug,
                option.name, COALESCE(option.description, ''),
                EXISTS (SELECT 1 FROM socket_option_grants WHERE option_id = option.id),
                EXISTS (SELECT 1 FROM verification_requests WHERE owner_kind = 'socket_option_sets'
                           AND owner_id = options.id AND kind IS NULL)
                  AND (SELECT COUNT(*) FROM socket_options WHERE set_id = options.id) = 1
           FROM socket_options option JOIN socket_option_sets options ON options.id = option.set_id",
        [],
        |row| {
            let choice = Choice {
                owner_kind: row.get("owner_kind")?,
                id: row.get("owner_id")?,
                label: row.get("label")?,
                slug: row.get("slug")?,
                name: row.get("name")?,
                text: row.get("text")?,
                crafting_systems: BTreeSet::new(),
                grants_socket: row.get("grants_socket")?,
                has_verification_request: row.get("has_verification_request")?,
                lines: Vec::new(),
                sets: Vec::new(),
                raw_amounts: Vec::new(),
            };
            Ok((owner_key(row)?, choice))
        },
    )
    .into_iter()
    .collect::<BTreeMap<_, _>>();

    for (owner, system) in rows(
        db,
        "WITH crafting_slots AS (
             SELECT DISTINCT crafting_system_id AS system_id, slot_id FROM slot_type_kinds
              WHERE crafting_system_id IS NOT NULL
         ), made AS (
             SELECT crafting.system_id, 'augment' AS owner_kind, fits.augment_id AS owner_id
               FROM crafting_slots crafting JOIN augment_slots fits ON fits.slot_id = crafting.slot_id
             UNION
             SELECT belongs.system_id, 'augment', augment.id
               FROM crafting_system_families belongs JOIN augments augment ON augment.family = belongs.family
             UNION
             SELECT crafting.system_id, 'socket_option', option.id
               FROM crafting_slots crafting JOIN socket_option_sets options ON options.slot_id = crafting.slot_id
               JOIN socket_options option ON option.set_id = options.id
         )
         SELECT made.owner_kind, made.owner_id, system.slug FROM made JOIN crafting_systems system ON system.id = made.system_id",
        [], |row| Ok((owner_key(row)?, row.get("slug")?)),
    ) {
        choice_by_owner.get_mut(&owner).unwrap().crafting_systems.insert(system);
    }

    let mut bonuses_by_line = BTreeMap::<(OwnerKey, i64), Vec<GrantedBonus>>::new();
    for (line, bonus) in rows(
        db,
        "SELECT granted.owner_kind, granted.owner_id, granted.effect_link_order, stat.id AS stat_id, stat.name AS stat,
                bonus_type.name AS bonus_type, granted.amount
           FROM owner_bonuses granted JOIN effects stat ON stat.id = granted.stat_id
           JOIN bonus_types bonus_type ON bonus_type.id = granted.bonus_type_id
          WHERE granted.owner_kind IN ('augment', 'socket_option')",
        [],
        |row| {
            let bonus = GrantedBonus {
                stat_id: row.get("stat_id")?,
                stat: row.get("stat")?,
                bonus_type: row.get("bonus_type")?,
                amount: row.get("amount")?,
            };
            Ok(((owner_key(row)?, row.get("effect_link_order")?), bonus))
        },
    ) {
        bonuses_by_line.entry(line).or_default().push(bonus);
    }

    for (owner_kind, link_table, owner_column) in
        [("augment", "augment_effects", "augment_id"), ("socket_option", "socket_option_effects", "option_id")]
    {
        let link_tables = effect_line_tables_sql(link_table);
        for (owner, order, mut line) in rows(
            db,
            &format!(
                "SELECT '{owner_kind}' AS owner_kind, j.{owner_column} AS owner_id, j.sort_order, e.id AS effect_id,
                        e.name AS effect_name, NOT (e.is_stat OR e.is_group) AS is_enchantment,
                        link_type.name AS link_bonus_type, j.value, {EFFECT_LINE_NAMES_SQL}, {EFFECT_LINE_AMOUNTS_AND_TYPES_SQL}
                   FROM {link_tables} ORDER BY j.{owner_column}, j.sort_order"
            ),
            [],
            |row| Ok((owner_key(row)?, row.get::<_, i64>("sort_order")?, served_line(row)?)),
        ) {
            line.bonuses = bonuses_by_line.remove(&(owner.clone(), order)).unwrap_or_default();
            choice_by_owner.get_mut(&owner).unwrap().lines.push(line);
        }
    }

    for (owner, set) in rows(
        db,
        "WITH granted AS (
             SELECT 'augment' AS owner_kind, augment_id AS owner_id, set_id FROM set_bonus_augments
             UNION ALL
             SELECT 'socket_option', option_id, set_bonus_id FROM socket_option_set_bonuses
         )
         SELECT granted.owner_kind, granted.owner_id, set_bonus.name
           FROM granted JOIN set_bonuses set_bonus ON set_bonus.id = granted.set_id ORDER BY set_bonus.name",
        [],
        |row| Ok((owner_key(row)?, row.get("name")?)),
    ) {
        choice_by_owner.get_mut(&owner).unwrap().sets.push(set);
    }

    for (owner, raw_amount) in rows(
        db,
        "SELECT source_kind AS owner_kind, source_id AS owner_id, effect_type, amounts ->> '$[0]' AS amount
           FROM modifiers WHERE source_kind IN ('augment', 'socket_option') AND json_array_length(amounts) = 1
            AND typeof(amounts ->> '$[0]') = 'integer'",
        [],
        |row| Ok((owner_key(row)?, RawAmount { effect_type: row.get("effect_type")?, amount: row.get("amount")? })),
    ) {
        choice_by_owner.get_mut(&owner).unwrap().raw_amounts.push(raw_amount);
    }
    choice_by_owner.into_values().collect()
}

pub(crate) fn choice<'a>(choices: &'a [Choice], slug: &str) -> &'a Choice {
    let mut named = choices.iter().filter(|choice| choice.slug == slug);
    let choice = named.next().unwrap_or_else(|| panic!("no choice {slug}"));
    assert!(named.next().is_none(), "{slug} has several choices");
    choice
}

pub(crate) fn socket_colors(db: &Connection) -> BTreeSet<String> {
    rows(
        db,
        "SELECT slot.label FROM slot_type_kinds slot_kind JOIN augment_slot_types slot ON slot.id = slot_kind.slot_id
          WHERE slot_kind.kind = 'augment_socket'",
        [],
        |row| row.get(0),
    )
    .into_iter()
    .collect()
}

pub(crate) fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\'', "")
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn words_without_sockets(choice_name: &str, socket_colors: &BTreeSet<String>) -> Vec<String> {
    let words = words_of(choice_name);
    let socket_end = |start: usize| {
        let is_joined = |position: &usize| *position > start && ["a", "and"].contains(&words[*position].as_str());
        let end = (start..words.len())
            .find(|position| !socket_colors.contains(&words[*position]) && !is_joined(position))
            .filter(|end| *end > start)?;
        let names_a_socket = words[end] == "augment" && words.get(end + 1).is_some_and(|word| word.starts_with("slot"));
        names_a_socket.then_some(end + 2)
    };
    let mut kept = Vec::new();
    let mut position = 0;
    while position < words.len() {
        if let Some(end) = socket_end(position) {
            position = end;
        } else {
            kept.push(words[position].clone());
            position += 1;
        }
    }
    kept
}

pub(crate) fn writable_authored_database() -> (tempfile::TempDir, Connection) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("authored-copy.db");
    read_only_authored_database().execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
    let db = Connection::open(path).unwrap();
    (folder, db)
}

pub(crate) fn authored_choices() -> Vec<Choice> {
    choices(&read_only_authored_database())
}
