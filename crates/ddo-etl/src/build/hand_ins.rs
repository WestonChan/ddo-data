use super::drop_text::DropTextLinker;
use crate::map::drop_location::{drop_text_in_description, marks_rare_loot, segment_ranges};
use crate::map::hand_in::{place_name, HandIn};
use crate::map::legacy_drop_source::LegacyDropSources;
use crate::map::source_alias::SourceAliases;
use crate::vendor_prices::{insert_prices, prices_by_offer, VendorPrice};
use anyhow::{Context, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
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

    pub fn hand_ins(&self, text: &str, level: Option<i64>) -> Vec<Reading> {
        let mut readings = Vec::<Reading>::new();
        let mut by_segment = BTreeMap::new();
        let mut previous: Option<usize> = None;
        let mut leading = Vec::new();
        for segment in segments(text) {
            let words = segment.split_whitespace().collect::<Vec<_>>().join(" ");
            if self.linker.is_place(place_name(&words)) {
                continue;
            }
            let trade = HandIn::read(&words);
            let known = trade.as_ref().is_some_and(|trade| {
                self.linker.is_place(trade.head) || self.linker.vendor_in_head(trade.head).is_some()
            });
            let Some(trade) = trade.filter(|_| known || previous.is_none()) else {
                if let Some(index) = previous {
                    let reading = &mut readings[index];
                    reading.text.push_str("; ");
                    reading.text.push_str(segment);
                    reading.price = Err("hand-in continues in another segment".into());
                } else {
                    leading.push(segment);
                }
                continue;
            };
            let key = segment_key(&words);
            if let Some(&index) = by_segment.get(&key) {
                previous = Some(index);
                continue;
            }
            let vendor = self.linker.hand_in_vendor(&trade, level);
            let mut price = trade.things.and_then(|things| self.price(things));
            if !known && price.is_ok() {
                price = Err(format!("unknown place {:?}", trade.head));
            }
            if let Err(reason) = vendor {
                price = match price {
                    Err(problem) => Err(format!("{reason}, {problem}")),
                    Ok(_) if reason != "no vendor" => Err(reason.into()),
                    complete => complete,
                };
            }
            if !leading.is_empty() {
                price = Err("hand-in continues in another segment".into());
            }
            leading.push(segment);
            previous = Some(readings.len());
            by_segment.insert(key, readings.len());
            readings.push(Reading {
                text: leading.join("; "),
                segment: segment.into(),
                head: trade.head.into(),
                vendor: vendor.ok(),
                price,
                has_chest: trade.has_chest,
                is_rare: marks_rare_loot(segment) || trade.is_small_chance,
            });
            leading.clear();
        }
        let mut traders = BTreeMap::new();
        for index in 0..readings.len() {
            let Some((vendor, _)) = &readings[index].vendor else { continue };
            if let Some(first) = traders.insert(*vendor, index) {
                for i in [first, index] {
                    readings[i].price = Err("two hand-ins to one trader".into());
                }
            }
        }
        readings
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

fn for_vendor(readings: &[Reading], vendor: i64, text: &str) -> Reading {
    let mut matching = readings.iter().filter(|trade| trade.vendor.as_ref().is_some_and(|(id, _)| *id == vendor));
    if let Some(first) = matching.next() {
        let mut selected = first.clone();
        for other in matching {
            selected.text.push_str("; ");
            selected.text.push_str(&other.text);
        }
        return selected;
    }
    if let [only] = readings {
        return only.clone();
    }
    let mut unknown = readings.iter().filter(|trade| trade.vendor.is_none());
    if let (Some(only), None) = (unknown.next(), unknown.next()) {
        return only.clone();
    }
    Reading {
        vendor: None,
        text: if readings.is_empty() { text.trim().into() } else { String::new() },
        price: Err("no hand-in text".into()),
        segment: String::new(),
        head: String::new(),
        has_chest: false,
        is_rare: false,
    }
}

fn segment_key(segment: &str) -> String {
    segment.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn segments(text: &str) -> impl Iterator<Item = &str> {
    segment_ranges(text).into_iter().map(|range| text[range].trim()).filter(|s| !s.is_empty())
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct OfferKey {
    owner_kind: String,
    owner_id: i64,
    vendor_id: i64,
}

pub struct OfferPrice {
    key: OfferKey,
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

pub fn offer_prices(db: &Connection) -> Result<Vec<OfferPrice>> {
    let reader = Reader::new(db)?;
    let mut prices = prices_by_offer(db)?;
    let mut select = db.prepare(
        "SELECT o.id,COALESCE(i.name,a.name),v.name,i.drop_location,a.description,
               o.vendor_id, COALESCE(i.minimum_level,a.min_level), o.owner_kind, o.owner_id, o.unconfirmed_price_from, o.is_rare
        FROM vendor_offers o JOIN vendors v ON v.id=o.vendor_id
        LEFT JOIN items i ON o.owner_kind='item' AND i.id=o.owner_id
        LEFT JOIN augments a ON o.owner_kind='augment' AND a.id=o.owner_id ORDER BY o.id",
    )?;
    let mut rows = select.query([])?;
    let mut offers = Vec::new();
    let mut by_owner = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let description: Option<String> = row.get(4)?;
        let drop_location: Option<String> = row.get(3)?;
        let text = drop_location
            .as_deref()
            .or_else(|| description.as_deref().and_then(drop_text_in_description))
            .unwrap_or_default();
        let key = OfferKey { vendor_id: row.get(5)?, owner_kind: row.get(7)?, owner_id: row.get(8)? };
        let level = row.get(6)?;
        let trades =
            by_owner.entry((key.owner_kind.clone(), key.owner_id)).or_insert_with(|| reader.hand_ins(text, level));
        let reading = for_vendor(trades, key.vendor_id, text);
        offers.push(OfferPrice {
            id,
            key,
            unconfirmed_price_from: row.get(9)?,
            is_rare: row.get(10)?,
            read_vendor: reading.vendor.map(|(id, _)| id),
            owner: row.get(1)?,
            vendor: row.get(2)?,
            text: reading.text,
            stored: prices.remove(&id).unwrap_or_default(),
            read: reading.price,
        });
    }
    Ok(offers)
}

pub(super) fn write_prices(db: &Connection, authored: BTreeMap<i64, &crate::wiki::VendorItem>) -> Result<()> {
    let mut problems = Vec::new();
    for offer in offer_prices(db)? {
        let result = match (offer.read, authored.get(&offer.id)) {
            (Ok(lines), _) => insert_prices(db, offer.id, &lines),
            (Err(_), Some(item)) => {
                if let Some(original) = &item.unconfirmed_price_from {
                    db.execute(
                        "UPDATE vendor_offers SET unconfirmed_price_from=?1 WHERE id=?2",
                        rusqlite::params![original, offer.id],
                    )?;
                }
                insert_prices(db, offer.id, &item.price).context(item.file_name.clone())
            }
            (Err(_), None) => continue,
        };
        crate::problems::record_problem(&mut problems, result);
    }
    crate::problems::reject_problems(super::wiki::UNFIT_WIKI_FACTS, &problems)
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Place {
    owner: String,
    kind: Option<String>,
    name: String,
}

pub struct Outstanding {
    place: Place,
    pub id: i64,
    pub name: String,
    pub text: String,
    pub reason: String,
}

struct Move {
    owner: &'static str,
    id: i64,
    name: String,
    vendor: i64,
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
            let text = if owner == "item" { &raw } else { drop_text_in_description(&raw).unwrap_or_default() };
            let level = row.get(3)?;
            let links = by_owner.get(&id).map(Vec::as_slice).unwrap_or_default();
            let trades = reader.hand_ins(text, level);
            let mut add = |kind: Option<&str>, place: &str, segment: &str, reason: String| -> Result<()> {
                result.push(Outstanding {
                    place: Place { owner: owner.into(), kind: kind.map(str::to_owned), name: place.into() },
                    id,
                    name: row.get(1)?,
                    text: segment.into(),
                    reason,
                });
                Ok(())
            };
            let mut settled = BTreeSet::new();
            for link in links {
                if let Some(vendor) = link.vendor_id {
                    let reading = for_vendor(&trades, vendor, text);
                    if link.price.is_empty() {
                        let reason = reading.price.err().unwrap_or_else(|| "price missing".into());
                        add(Some("vendor"), &link.name, &reading.text, reason)?;
                    }
                    for trade in &trades {
                        if trade.vendor.as_ref().is_some_and(|(id, _)| *id == vendor)
                            || trade.segment == reading.segment
                        {
                            settled.insert(&trade.segment);
                        }
                    }
                }
            }
            for reading in &trades {
                let segment = reading.segment.as_str();
                if settled.contains(&reading.segment) {
                    continue;
                }
                let uncertain = links
                    .iter()
                    .any(|link| link.drop_text_segment.is_none() && !reading.head.eq_ignore_ascii_case(&link.name));
                let matching = links
                    .iter()
                    .filter(|link| {
                        link.vendor_id.is_none()
                            && match &link.drop_text_segment {
                                Some(recorded) => segment_key(recorded) == segment_key(segment),
                                None => text.trim() == segment || reading.head.eq_ignore_ascii_case(&link.name),
                            }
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
                            owner,
                            id,
                            name: row.get(1)?,
                            vendor: *vendor,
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
    }
    Ok((result, moves))
}

pub fn move_hand_ins(db: &mut Connection) -> Result<Vec<String>> {
    use ddo_model::enums::SourceKind;
    let transaction = db.transaction()?;
    let mut moved = Vec::new();
    for entry in scan(&transaction)?.1 {
        let source = crate::loot_sources::LootSource {
            kind: SourceKind::Vendor,
            target_id: entry.vendor,
            owner_kind: entry.owner,
            owner_id: entry.id,
            loot_type: None,
            chest: None,
            tier: None,
            unconfirmed_price_from: None,
            no_recipe_reason: None,
            is_rare: entry.is_rare,
            source_match: Some(&entry.source_match),
            drop_text_segment: Some(&entry.text),
        };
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
                rusqlite::params![entry.owner, entry.id, segment],
            )?;
        }
        moved.push(format!("{} {:?}: {}", entry.owner, entry.name, entry.text));
    }
    transaction.commit()?;
    Ok(moved)
}

pub struct Finding {
    path: Option<std::path::PathBuf>,
    pub category: &'static str,
    pub name: String,
    pub detail: String,
}

pub fn findings(db: &Connection) -> Result<Vec<Finding>> {
    let mut groups = BTreeMap::<Place, Vec<Outstanding>>::new();
    for entry in outstanding(db)? {
        groups.entry(entry.place.clone()).or_default().push(entry);
    }
    let mut known = BTreeMap::new();
    let mut select = db.prepare("SELECT owner,kind,name,count,issue FROM known_hand_ins")?;
    let mut rows = select.query([])?;
    while let Some(row) = rows.next()? {
        let place = Place { owner: row.get(0)?, kind: row.get(1)?, name: row.get(2)? };
        groups.entry(place.clone()).or_default();
        known.insert(place, (row.get::<_, i64>(3)?, row.get::<_, i64>(4)?));
    }
    let mut findings = Vec::new();
    let mut summaries = BTreeMap::new();
    for (place, entries) in groups {
        let actual = i64::try_from(entries.len())?;
        let (expected, issue) = known.get(&place).copied().unwrap_or_default();
        if actual < expected {
            findings.push(Finding {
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
        let mismatch = if offer.read_vendor.is_some_and(|id| id != offer.key.vendor_id) {
            format!("stored vendor {} differs from the trader in {}", offer.vendor, offer.text)
        } else if let Ok(read) = offer.read {
            if offer.stored.is_empty() || offer.stored == read {
                continue;
            }
            format!("{}: {}. Stored {:?}, read {:?}", offer.vendor, offer.text, offer.stored, read)
        } else {
            continue;
        };
        differences.push(Finding {
            path: None,
            category: "PRICE DIFFERS FROM TEXT",
            name: offer.owner,
            detail: mismatch,
        });
    }
    Ok(differences)
}

pub(crate) fn priced_offers(db: &Connection) -> Result<BTreeMap<OfferKey, OfferPrice>> {
    Ok(offer_prices(db)?
        .into_iter()
        .filter(|offer| !offer.stored.is_empty())
        .map(|offer| (offer.key.clone(), offer))
        .collect())
}

impl OfferPrice {
    fn confirmation_text(&self, current: &str) -> Option<String> {
        if let Some(original) = &self.unconfirmed_price_from {
            Some(original.clone())
        } else if self.read.is_ok() || self.text != current {
            Some(if self.text.is_empty() { "no drop text".into() } else { self.text.clone() })
        } else {
            None
        }
    }
}

pub(crate) fn mark_unconfirmed_prices(mut before: BTreeMap<OfferKey, OfferPrice>, db: &Connection) -> Result<()> {
    let mut merged = offer_prices(db)?;
    let mut mark = db.prepare("UPDATE vendor_offers SET unconfirmed_price_from = ?1 WHERE id = ?2")?;
    let mut owners_to_restore = BTreeSet::new();
    for offer in &mut merged {
        let Some(previous) = before.remove(&offer.key) else { continue };
        let from = if offer.read.is_ok() {
            None
        } else {
            let from = previous.confirmation_text(&offer.text);
            if offer.stored.is_empty() {
                offer.stored = previous.stored;
                owners_to_restore.insert((offer.key.owner_kind.clone(), offer.key.owner_id));
            }
            from
        };
        if from.is_some() || offer.unconfirmed_price_from.is_some() {
            mark.execute(rusqlite::params![from, offer.id])?;
            offer.unconfirmed_price_from = from;
        }
    }
    for offer in missing_augment_offers(before, db)? {
        owners_to_restore.insert((offer.key.owner_kind.clone(), offer.key.owner_id));
        merged.push(offer);
    }
    if !owners_to_restore.is_empty() {
        let transaction = db.unchecked_transaction()?;
        for (kind, id) in &owners_to_restore {
            transaction.execute(
                "DELETE FROM vendor_offers WHERE owner_kind=?1 AND owner_id=?2",
                rusqlite::params![kind, id],
            )?;
        }
        merged.retain(|offer| owners_to_restore.contains(&(offer.key.owner_kind.clone(), offer.key.owner_id)));
        merged.sort_by(|a, b| a.vendor.cmp(&b.vendor));
        for offer in merged {
            let source = crate::loot_sources::LootSource {
                kind: ddo_model::enums::SourceKind::Vendor,
                target_id: offer.key.vendor_id,
                owner_kind: &offer.key.owner_kind,
                owner_id: offer.key.owner_id,
                is_rare: offer.is_rare,
                unconfirmed_price_from: offer.unconfirmed_price_from.as_deref(),
                loot_type: None,
                chest: None,
                tier: None,
                no_recipe_reason: None,
                source_match: None,
                drop_text_segment: None,
            };
            insert_prices(&transaction, source.insert(&transaction)?, &offer.stored)?;
        }
        transaction.commit()?;
    }
    Ok(())
}

fn missing_augment_offers(before: BTreeMap<OfferKey, OfferPrice>, db: &Connection) -> Result<Vec<OfferPrice>> {
    let mut missing = Vec::new();
    if !before.keys().any(|key| key.owner_kind == "augment") {
        return Ok(missing);
    }
    let reader = Reader::new(db)?;
    let mut select = db.prepare("SELECT id, COALESCE(description,''), min_level FROM augments")?;
    let augments = select
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, (row.get::<_, String>(1)?, row.get(2)?))))?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let mut by_owner = BTreeMap::new();
    for mut previous in before.into_values().filter(|offer| offer.key.owner_kind == "augment") {
        let key = &previous.key;
        let Some((description, level)) = augments.get(&key.owner_id) else { continue };
        let text = drop_text_in_description(description).unwrap_or_default();
        let trades = by_owner.entry(key.owner_id).or_insert_with(|| reader.hand_ins(text, *level));
        let reading = for_vendor(trades, key.vendor_id, text);
        if reading.price.is_err() {
            previous.unconfirmed_price_from = previous.confirmation_text(&reading.text);
            missing.push(previous);
        }
    }
    Ok(missing)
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
        let Some(original) = &offer.unconfirmed_price_from else { continue };
        let reason = offer.read.as_ref().err().map_or("the text now gives a complete price", String::as_str);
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
            path: Some(path),
            category: "UNCONFIRMED PRICE",
            name: format!("{vendor} ({count} {label} for {names})"),
            detail: format!("Kept the price from {original:?}. Current text {current:?} ({reason}). Check each price and delete unconfirmed_price_from to confirm."),
        });
    }
    Ok(findings)
}

pub(crate) fn entries(db: &Connection) -> Result<Vec<crate::import_ddobuilder::ImportReportEntry>> {
    Ok(findings(db)?
        .into_iter()
        .chain(price_differences(db)?)
        .chain(unconfirmed_prices(db)?)
        .map(|finding| crate::import_ddobuilder::ImportReportEntry {
            path: finding.path.unwrap_or_else(|| "upstream/known-hand-ins.toml".into()),
            category: finding.category,
            detail: format!("{}: {}", finding.name, finding.detail),
        })
        .collect())
}
