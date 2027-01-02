use super::drop_text::{single_hand_in, DropTextLinker};
use crate::map::drop_location::{before_drop_text, drop_text_in_description, marks_rare_loot, segment_ranges};
use crate::map::hand_in::{names_hand_in, place_name, HandIn};
use crate::map::legacy_drop_source::LegacyDropSources;
use crate::map::source_alias::SourceAliases;
use crate::vendor_prices::{insert_prices, prices_by_offer, VendorPrice};
use anyhow::{Context, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

pub struct Reading {
    segment: String,
    head: String,
    is_rare: bool,
    has_chest: bool,
    vendor: Option<(i64, String)>,
    pub text: String,
    pub price: Result<Vec<VendorPrice>, String>,
}

pub struct Reader {
    retired_items: BTreeSet<String>,
    linker: DropTextLinker,
    things: BTreeMap<String, Vec<VendorPrice>>,
}

impl Reader {
    pub fn new(db: &Connection) -> Result<Self> {
        let linker =
            DropTextLinker::from_written_tables(db, &LegacyDropSources::embedded()?, &SourceAliases::embedded()?)?;
        let mut things = BTreeMap::<String, Vec<VendorPrice>>::new();
        let mut retired_items = BTreeSet::new();
        let mut select = db.prepare(
            "SELECT name, variant, 1, is_legacy FROM items
             UNION ALL SELECT name, variant, 0, 0 FROM crafting_ingredients
             UNION ALL SELECT name, NULL, 0, 0 FROM vendor_currencies",
        )?;
        let mut rows = select.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let key = name.to_lowercase();
            if row.get::<_, bool>(3)? {
                retired_items.insert(key);
                continue;
            }
            let mut price = VendorPrice { variant: row.get(1)?, ..Default::default() };
            if row.get::<_, bool>(2)? {
                price.item = Some(name);
            } else {
                price.ingredient = Some(name);
            }
            things.entry(key).or_default().push(price);
        }
        Ok(Self { linker, things, retired_items })
    }

    pub fn reading(&self, text: &str, level: Option<i64>, offers: usize) -> Result<Option<Reading>, String> {
        let Some(segment) = single_hand_in(text, offers)? else { return Ok(None) };
        let words = segment.split_whitespace().collect::<Vec<_>>().join(" ");
        let trade = HandIn::read(&words).expect("a hand-in segment has a phrase");
        let vendor = self.linker.hand_in_vendor(&trade, level);
        let mut price = trade.things.and_then(|things| self.price(things));
        if price.is_ok() && !self.linker.is_place(trade.head) && self.linker.vendor_in_head(trade.head).is_none() {
            price = Err(format!("unknown place {:?}", trade.head));
        }
        if let Err(reason) = vendor {
            price = match price {
                Err(problem) => Err(format!("{reason}, {problem}")),
                Ok(_) if reason != "no vendor" => Err(reason.into()),
                complete => complete,
            };
        }
        let parts = segment_ranges(text)
            .into_iter()
            .map(|range| text[range].trim())
            .filter(|part| {
                !part.is_empty()
                    && (*part == segment
                        || !self.linker.is_place(place_name(&part.split_whitespace().collect::<Vec<_>>().join(" "))))
            })
            .collect::<Vec<_>>();
        if parts.len() > 1 && price.is_ok() {
            price = Err("another part of the text is not understood (check whether the price continues)".into());
        }
        Ok(Some(Reading {
            text: parts.join("; "),
            segment: segment.into(),
            head: trade.head.into(),
            vendor: vendor.ok(),
            price,
            has_chest: trade.has_chest,
            is_rare: marks_rare_loot(segment) || trade.is_small_chance,
        }))
    }

    fn price(&self, things: Vec<(Option<i64>, &str)>) -> Result<Vec<VendorPrice>, String> {
        let mut seen = BTreeSet::new();
        things
            .into_iter()
            .map(|(quantity, name)| {
                let key = name.to_lowercase();
                let mut price = None;
                for spelling in std::iter::once(key.as_str()).chain(key.strip_suffix('s')) {
                    if self.retired_items.contains(spelling) {
                        return Err(format!("retired item {name:?}"));
                    }
                    if let Some(matches) = self.things.get(spelling) {
                        let [only] = matches.as_slice() else {
                            return Err(format!("ambiguous thing {name:?}"));
                        };
                        price = Some(only);
                        break;
                    }
                }
                let price = price.ok_or_else(|| format!("unknown thing {name:?}"))?;
                if !seen.insert((&price.item, &price.ingredient)) {
                    return Err(format!("repeated thing {name:?}"));
                }
                let quantity =
                    quantity.or(price.item.as_ref().map(|_| 1)).ok_or_else(|| format!("no quantity for {name:?}"))?;
                Ok(VendorPrice { quantity, ..price.clone() })
            })
            .collect()
    }
}

fn segment_key(segment: &str) -> String {
    segment.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct OfferKey {
    owner_kind: String,
    owner_id: i64,
    vendor_id: i64,
}

impl OfferKey {
    fn source(&self, is_rare: bool) -> crate::loot_sources::LootSource<'_> {
        crate::loot_sources::LootSource {
            kind: ddo_model::enums::SourceKind::Vendor,
            target_id: self.vendor_id,
            owner_kind: &self.owner_kind,
            owner_id: self.owner_id,
            is_rare,
            unconfirmed_price_from: None,
            loot_type: None,
            chest: None,
            tier: None,
            no_recipe_reason: None,
            source_match: None,
            drop_text_segment: None,
        }
    }
}

pub struct OfferPrice {
    key: OfferKey,
    supported: bool,
    from_text: bool,
    read_rare: Option<bool>,
    read_vendor: Option<i64>,
    is_rare: bool,
    unconfirmed_price_from: Option<String>,
    pub id: i64,
    pub owner: String,
    pub vendor: String,
    pub text: String,
    pub stored: Vec<VendorPrice>,
    pub read: Result<Vec<VendorPrice>, String>,
}

fn owner_drop_text<'a>(kind: &str, raw: &'a str) -> (&'a str, bool) {
    if kind == "item" {
        (raw, false)
    } else if names_hand_in(before_drop_text(raw)) {
        (raw, true)
    } else {
        (drop_text_in_description(raw).unwrap_or_default(), false)
    }
}

pub fn offer_prices(db: &Connection) -> Result<Vec<OfferPrice>> {
    let reader = Reader::new(db)?;
    let mut prices = prices_by_offer(db)?;
    let mut select = db.prepare(
        "SELECT o.id,COALESCE(i.name,a.name),v.name,i.drop_location,a.description,
               o.vendor_id, COALESCE(i.minimum_level,a.min_level), o.owner_kind, o.owner_id, o.unconfirmed_price_from, o.is_rare,
               COUNT(*) OVER (PARTITION BY o.owner_kind,o.owner_id),i.is_legacy IS TRUE
        FROM vendor_offers o JOIN vendors v ON v.id=o.vendor_id
        LEFT JOIN items i ON o.owner_kind='item' AND i.id=o.owner_id
        LEFT JOIN augments a ON o.owner_kind='augment' AND a.id=o.owner_id ORDER BY o.id",
    )?;
    let mut rows = select.query([])?;
    let mut offers = Vec::new();
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let description: Option<String> = row.get(4)?;
        let drop_location: Option<String> = row.get(3)?;
        let key = OfferKey { vendor_id: row.get(5)?, owner_kind: row.get(7)?, owner_id: row.get(8)? };
        let raw = drop_location.or(description).unwrap_or_default();
        let (text, lost) = owner_drop_text(&key.owner_kind, &raw);
        let level = row.get(6)?;
        let count = usize::try_from(row.get::<_, i64>(11)?)?;
        let trade = if lost || row.get::<_, bool>(12)? { None } else { reader.reading(text, level, count).ok() };
        let supported = trade.is_some();
        let reading = trade.flatten();
        let unconfirmed_price_from: Option<String> = row.get(9)?;
        let is_rare = row.get(10)?;
        let stored = prices.remove(&id).unwrap_or_default();
        let matches_offer = |trade: &Reading| {
            trade.vendor.as_ref().is_none_or(|(id, _)| *id == key.vendor_id)
                && trade.price.as_ref() == Ok(&stored)
                && trade.is_rare == is_rare
        };
        let from_text = match &unconfirmed_price_from {
            Some(original) => reader.reading(original, level, 1).ok().flatten().as_ref().is_some_and(matches_offer),
            None => reading.as_ref().is_some_and(matches_offer),
        };
        offers.push(OfferPrice {
            id,
            key,
            supported,
            from_text,
            unconfirmed_price_from,
            is_rare,
            read_rare: reading.as_ref().map(|r| r.is_rare),
            read_vendor: reading.as_ref().and_then(|r| r.vendor.as_ref().map(|v| v.0)),
            owner: row.get(1)?,
            vendor: row.get(2)?,
            text: reading.as_ref().map_or_else(|| text.into(), |r| r.text.clone()),
            stored,
            read: reading.map_or_else(|| Err("no hand-in text".to_owned()), |r| r.price),
        });
    }
    Ok(offers)
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Place {
    owner: String,
    kind: Option<String>,
    name: String,
}

pub struct Outstanding {
    owner: (String, i64),
    place: Option<Place>,
    pub name: String,
    pub text: String,
    pub reason: String,
}

struct Move {
    key: OfferKey,
    name: String,
    source_match: String,
    text: String,
    price: Vec<VendorPrice>,
    is_rare: bool,
    removes: BTreeSet<(String, Option<String>)>,
}

pub fn outstanding(db: &Connection) -> Result<Vec<Outstanding>> {
    Ok(scan(db)?.0)
}

fn scan(db: &Connection) -> Result<(Vec<Outstanding>, Vec<Move>)> {
    let mut moves = Vec::new();
    let reader = Reader::new(db)?;
    let sources = crate::tree::sources_by_owner(db)?;
    let mut result = Vec::new();
    for (owner, select, by_owner) in [
        ("item", "SELECT id,name,drop_location,minimum_level FROM items WHERE NOT is_legacy", &sources.items),
        ("augment", "SELECT id,name,description,min_level FROM augments", &sources.augments),
    ] {
        let mut statement = db.prepare(select)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let raw = row.get::<_, Option<String>>(2)?.unwrap_or_default();
            let (text, lost) = owner_drop_text(owner, &raw);
            let level = row.get(3)?;
            let links = by_owner.get(&id).map(Vec::as_slice).unwrap_or_default();
            let offers = links.iter().filter(|link| link.vendor_id.is_some()).collect::<Vec<_>>();
            let trade = if lost {
                Err("hand-in before a second drop label".to_owned())
            } else {
                reader.reading(text, level, offers.len())
            };
            let reading = match trade {
                Err(reason) => {
                    result.push(Outstanding {
                        owner: (format!("{owner}s"), id),
                        place: None,
                        name: row.get(1)?,
                        text: text.into(),
                        reason: format!("{owner}: {reason}"),
                    });
                    continue;
                }
                Ok(reading) => reading,
            };
            let mut add = |kind: Option<&str>, place: &str, segment: &str, reason: String| -> Result<()> {
                result.push(Outstanding {
                    owner: (format!("{owner}s"), id),
                    place: Some(Place { owner: owner.into(), kind: kind.map(str::to_owned), name: place.into() }),
                    name: row.get(1)?,
                    text: segment.into(),
                    reason,
                });
                Ok(())
            };
            if let [offer] = offers.as_slice() {
                if offer.price.is_empty() {
                    match reading {
                        Some(trade) => add(
                            Some("vendor"),
                            &offer.name,
                            &trade.text,
                            trade.price.err().unwrap_or_else(|| "price missing".into()),
                        )?,
                        None => add(Some("vendor"), &offer.name, text, "no hand-in text".into())?,
                    }
                }
                continue;
            }
            let Some(reading) = reading else { continue };
            let segment = reading.segment.as_str();
            let uncertain = links
                .iter()
                .any(|link| link.drop_text_segment.is_none() && !reading.head.eq_ignore_ascii_case(&link.name));
            let matching = links
                .iter()
                .filter(|link| match &link.drop_text_segment {
                    Some(recorded) => segment_key(recorded) == segment_key(segment),
                    None => text.trim() == segment || reading.head.eq_ignore_ascii_case(&link.name),
                })
                .collect::<Vec<_>>();
            if matching.iter().any(|s| s.kind == "crafting_system") {
                continue;
            }
            let reason = match (&reading.vendor, &reading.price) {
                (Some(_), Ok(_)) if !reading.has_chest && uncertain => {
                    "uncertain source without a recorded segment".into()
                }
                (Some((vendor, source_match)), Ok(price)) => {
                    let removes = matching
                        .iter()
                        .filter(|_| !reading.has_chest)
                        .map(|link| (link.kind.clone(), link.drop_text_segment.clone()))
                        .collect();
                    moves.push(Move {
                        key: OfferKey { owner_kind: owner.into(), owner_id: id, vendor_id: *vendor },
                        name: row.get(1)?,
                        source_match: source_match.clone(),
                        text: segment.into(),
                        price: price.clone(),
                        is_rare: reading.is_rare,
                        removes,
                    });
                    "missing vendor offer".to_owned()
                }
                (None, Ok(_)) => "no vendor".into(),
                (_, Err(reason)) => reason.clone(),
            };
            if matching.is_empty() {
                add(None, crate::map::drop_location::segment_head(segment), &reading.text, reason)?;
            } else {
                for source in matching {
                    add(Some(&source.kind), &source.name, &reading.text, reason.clone())?;
                }
            }
        }
    }
    Ok((result, moves))
}

pub fn move_hand_ins(db: &mut Connection) -> Result<Vec<String>> {
    use ddo_model::enums::SourceKind;
    let transaction = db.transaction()?;
    let mut moved = Vec::new();
    for entry in scan(&transaction)?.1 {
        let mut source = entry.key.source(entry.is_rare);
        source.source_match = Some(&entry.source_match);
        source.drop_text_segment = Some(&entry.text);
        let offer = source.insert(&transaction)?;
        insert_prices(&transaction, offer, &entry.price)?;
        for (kind, segment) in entry.removes {
            let table = SourceKind::ALL
                .iter()
                .find(|source| source.as_str() == kind)
                .context("unknown source kind in hand-in")?
                .table_name();
            transaction.execute(
                &format!("DELETE FROM {table} WHERE owner_kind=?1 AND owner_id=?2 AND drop_text_segment IS ?3"),
                rusqlite::params![entry.key.owner_kind, entry.key.owner_id, segment],
            )?;
        }
        moved.push(format!("{} {:?}: {}", entry.key.owner_kind, entry.name, entry.text));
    }
    transaction.commit()?;
    Ok(moved)
}

pub struct Finding {
    owners: Vec<(String, i64)>,
    path: Option<std::path::PathBuf>,
    pub category: &'static str,
    pub name: String,
    pub detail: String,
}

pub fn findings(db: &Connection) -> Result<Vec<Finding>> {
    let mut groups = BTreeMap::<Place, Vec<Outstanding>>::new();
    let mut findings = Vec::new();
    for entry in outstanding(db)? {
        if let Some(place) = entry.place.clone() {
            groups.entry(place).or_default().push(entry);
        } else {
            findings.push(Finding {
                owners: vec![entry.owner],
                path: None,
                category: "UNREAD HAND-IN",
                name: entry.name,
                detail: format!("{}: {}", entry.reason, entry.text),
            });
        }
    }
    let mut known = BTreeMap::new();
    let mut select = db.prepare("SELECT owner,kind,name,count,issue FROM known_hand_ins")?;
    let mut rows = select.query([])?;
    while let Some(row) = rows.next()? {
        let place = Place { owner: row.get(0)?, kind: row.get(1)?, name: row.get(2)? };
        groups.entry(place.clone()).or_default();
        known.insert(place, (row.get::<_, i64>(3)?, row.get::<_, i64>(4)?));
    }
    let mut summaries = BTreeMap::new();
    for (place, entries) in groups {
        let actual = i64::try_from(entries.len())?;
        let (expected, issue) = known.get(&place).copied().unwrap_or_default();
        if actual < expected {
            findings.push(Finding {
                owners: vec![],
                path: None,
                category: "KNOWN HAND-IN SETTLED",
                name: place.name,
                detail: format!(
                    "{} {}: expected {expected}, found {actual} (#{issue})",
                    place.owner,
                    place.kind.as_deref().unwrap_or("head")
                ),
            });
        } else if actual > expected {
            for entry in entries {
                findings.push(Finding {
                    owners: vec![entry.owner],
                    path: None,
                    category: "UNREAD HAND-IN",
                    name: entry.name,
                    detail: format!(
                        "{} {} {:?}: expected {expected}, found {actual}. {} ({})",
                        place.owner,
                        place.kind.as_deref().unwrap_or("head"),
                        place.name,
                        entry.text,
                        entry.reason
                    ),
                });
            }
        } else {
            for entry in entries {
                *summaries.entry((issue, entry.reason)).or_insert(0) += 1;
            }
        }
    }
    for ((issue, reason), count) in summaries {
        findings.push(Finding {
            owners: vec![],
            path: None,
            category: "KNOWN HAND-IN",
            name: format!("#{issue}"),
            detail: format!("{count} — {reason}"),
        });
    }
    Ok(findings)
}

pub fn price_differences(db: &Connection) -> Result<Vec<Finding>> {
    let mut differences = Vec::new();
    for offer in offer_prices(db)? {
        if !offer.supported {
            continue;
        }
        let mut mismatches = Vec::new();
        if offer.other_trader() {
            mismatches.push(format!("stored vendor {} differs from the named trader", offer.vendor));
        }
        if let Ok(read) = &offer.read {
            if !offer.stored.is_empty() && offer.stored != *read {
                mismatches.push(format!("stored price {:?}, read {:?}", offer.stored, read));
            }
        }
        if offer.read_rare.is_some_and(|rare| rare != offer.is_rare) {
            mismatches.push(format!("stored rarity is_rare = {}, text says {}", offer.is_rare, !offer.is_rare));
        }
        if mismatches.is_empty() {
            continue;
        }
        differences.push(Finding {
            owners: vec![(format!("{}s", offer.key.owner_kind), offer.key.owner_id)],
            path: None,
            category: "PRICE DIFFERS FROM TEXT",
            name: offer.owner,
            detail: format!("{}: {}. {}", offer.vendor, offer.text, mismatches.join(". ")),
        });
    }
    Ok(differences)
}

fn several_trades(db: &Connection) -> Result<BTreeMap<(String, i64), String>> {
    let mut select = db.prepare(
        "SELECT 'item',id,name,drop_location FROM items WHERE NOT is_legacy
        UNION ALL SELECT 'augment',id,name,description FROM augments",
    )?;
    let mut rows = select.query([])?;
    let mut several = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let raw = row.get::<_, Option<String>>(3)?.unwrap_or_default();
        let (text, lost) = owner_drop_text(&kind, &raw);
        if lost || single_hand_in(text, 0).is_err() {
            several.insert((kind, row.get(1)?), row.get(2)?);
        }
    }
    Ok(several)
}

fn present_entities(db: &Connection) -> Result<BTreeSet<(String, i64)>> {
    let mut select = db.prepare(
        "SELECT 'item',id FROM items UNION ALL SELECT 'augment',id FROM augments
         UNION ALL SELECT 'vendor',id FROM vendors",
    )?;
    let rows = select.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn copy_offers(
    ours: &Connection,
    previous: &Connection,
    new: &Connection,
) -> Result<BTreeMap<OfferKey, OfferPrice>> {
    let offers = offer_prices(ours)?;
    let mut held = several_trades(previous)?;
    held.extend(several_trades(new)?);
    held.extend(several_trades(ours)?);
    let current = present_entities(new)?;
    held.retain(|owner, _| current.contains(owner));
    for (db, omit_missing, present) in [(previous, true, present_entities(previous)?), (new, false, current)] {
        let tx = db.unchecked_transaction()?;
        let mut owners = BTreeSet::new();
        for kind in ddo_model::enums::SourceKind::ALL {
            let table = kind.table_name();
            let mut delete = tx.prepare(&format!("DELETE FROM {table} WHERE owner_kind=?1 AND owner_id=?2"))?;
            for (owner, id) in held.keys() {
                delete.execute(rusqlite::params![owner, id])?;
            }
        }
        let mut problems = Vec::new();
        for offer in &offers {
            let key = &offer.key;
            let owner = (key.owner_kind.clone(), key.owner_id);
            if held.contains_key(&owner) || !present.contains(&owner) {
                continue;
            }
            if owners.insert(owner) {
                tx.execute(
                    "DELETE FROM vendor_offers WHERE owner_kind=?1 AND owner_id=?2",
                    rusqlite::params![key.owner_kind, key.owner_id],
                )?;
            }
            if !present.contains(&("vendor".into(), key.vendor_id)) {
                if !omit_missing {
                    problems.push(format!("{} {:?}: missing vendor {:?}", key.owner_kind, offer.owner, offer.vendor));
                }
                continue;
            }
            let mut source = key.source(offer.is_rare);
            source.unconfirmed_price_from = offer.unconfirmed_price_from.as_deref();
            let id = source.insert(&tx)?;
            let cost = crate::vendor_prices::copy_prices(&tx, id, &offer.stored, omit_missing);
            crate::problems::record_problem(&mut problems, cost);
        }
        crate::problems::reject_problems("vendor offers that do not fit", &problems)?;
        tx.commit()?;
    }
    Ok(offers.into_iter().map(|offer| (offer.key.clone(), offer)).collect())
}

impl OfferPrice {
    fn other_trader(&self) -> bool {
        self.read_vendor.is_some_and(|id| id != self.key.vendor_id)
    }

    fn hand_in_text(&self) -> &str {
        if !self.supported || self.read_rare.is_some() {
            &self.text
        } else {
            ""
        }
    }
}

pub(crate) fn decide_prices(before: BTreeMap<OfferKey, OfferPrice>, db: &Connection) -> Result<()> {
    for offer in offer_prices(db)? {
        if !offer.supported {
            continue;
        }
        let old = before.get(&offer.key);
        let mut mark = None;
        let mut rare = offer.is_rare;
        if let (Ok(price), false) = (&offer.read, offer.other_trader()) {
            if old.is_none_or(|previous| previous.stored.is_empty() || previous.from_text) {
                rare = offer.read_rare.unwrap_or(rare);
                if *price != offer.stored {
                    db.execute("DELETE FROM vendor_offer_costs WHERE offer_id=?1", [offer.id])?;
                    insert_prices(db, offer.id, price)?;
                }
            }
        } else if let Some(previous) = old.filter(|p| !p.stored.is_empty()) {
            mark = previous.unconfirmed_price_from.as_deref();
            if mark.is_none()
                && (offer.other_trader() || previous.read.is_ok() || previous.hand_in_text() != offer.hand_in_text())
            {
                let original = previous.hand_in_text();
                mark = Some(if original.is_empty() { "no drop text" } else { original });
            }
        }
        if rare != offer.is_rare || mark != offer.unconfirmed_price_from.as_deref() {
            db.execute(
                "UPDATE vendor_offers SET unconfirmed_price_from=?1,is_rare=?2 WHERE id=?3",
                rusqlite::params![mark, rare, offer.id],
            )?;
        }
    }
    Ok(())
}

pub fn unconfirmed_prices(db: &Connection) -> Result<Vec<Finding>> {
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM vendor_offers WHERE unconfirmed_price_from IS NOT NULL)",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        return Ok(Vec::new());
    }
    let offers = offer_prices(db)?;
    let mut groups = BTreeMap::new();
    for offer in &offers {
        if !offer.supported {
            continue;
        }
        let Some(original) = &offer.unconfirmed_price_from else { continue };
        let reason = if offer.other_trader() {
            "the text names a different trader"
        } else {
            offer.read.as_ref().err().map_or("the text now gives a complete price", String::as_str)
        };
        groups.entry((offer.key.vendor_id, original, &offer.text, reason)).or_insert_with(Vec::new).push(offer);
    }
    let paths = crate::tree::DataFilePaths::from_database(db)?;
    let mut findings = Vec::new();
    for ((vendor_id, original, current, reason), mut offers) in groups {
        offers.sort_by_key(|offer| (&offer.owner, &offer.key));
        let vendor = &offers[0].vendor;
        let key = &offers[0].key;
        let count = offers.len();
        let (path, label) = if count == 1 {
            (paths.path(&format!("{}s", key.owner_kind), key.owner_id)?, "offer")
        } else {
            (paths.path("vendors", vendor_id)?, "offers")
        };
        let names = offers.iter().map(|offer| offer.owner.as_str()).collect::<Vec<_>>().join(", ");
        findings.push(Finding {
            owners: offers.iter().map(|offer| (format!("{}s", offer.key.owner_kind), offer.key.owner_id)).collect(),
            path: Some(path),
            category: "UNCONFIRMED PRICE",
            name: format!("{vendor} ({count} {label} for {names})"),
            detail: format!(
                "Kept the price from {original:?}. Current text {current:?} ({reason}). \
                 Check each price and delete unconfirmed_price_from to confirm."
            ),
        });
    }
    Ok(findings)
}

pub(crate) fn entries(
    db: &Connection,
    previous: &Connection,
    new: &Connection,
    paths: &crate::tree::DataFilePaths,
) -> Result<Vec<crate::import_ddobuilder::ImportReportEntry>> {
    let mut reports = findings(db)?;
    let mut returning = several_trades(previous)?;
    if !returning.is_empty() {
        let present = present_entities(new)?;
        let rebuilt = present_entities(db)?;
        let still_several = several_trades(new)?;
        returning.retain(|key, _| present.contains(key) && rebuilt.contains(key) && !still_several.contains_key(key));
        for ((kind, id), name) in returning {
            reports.push(Finding {
                owners: vec![(format!("{kind}s"), id)],
                path: Some(paths.path(&format!("{kind}s"), id)?),
                category: "NEEDS RESEARCH",
                name,
                detail: "The text has one trade or none again. Compare the unchanged sources with the text.".into(),
            });
        }
    }
    Ok(reports
        .into_iter()
        .chain(price_differences(db)?)
        .chain(unconfirmed_prices(db)?)
        .map(|finding| {
            crate::import_ddobuilder::ImportReportEntry::new(
                finding.path.unwrap_or_else(|| "upstream/known-hand-ins.toml".into()),
                finding.category,
                format!("{}: {}", finding.name, finding.detail),
                finding.owners.iter().flat_map(|(table, id)| paths.identities(table, *id)).collect(),
            )
        })
        .collect())
}
