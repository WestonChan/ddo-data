use super::drop_text::DropTextLinker;
use crate::map::drop_location::{drop_text_in_description, segment_ranges};
use crate::map::hand_in::{has_small_chance, names_hand_in, HandIn};
use crate::map::legacy_drop_source::LegacyDropSources;
use crate::map::source_alias::SourceAliases;
use crate::vendor_prices::{insert_prices, prices_by_offer, VendorPrice};
use anyhow::{Context, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

pub struct Reading {
    vendor: Option<(i64, String)>,
    price: Vec<VendorPrice>,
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

    fn continues_price(&self, segment: &str, level: Option<i64>) -> bool {
        let first = segment.split_whitespace().next().unwrap_or_default();
        first.eq_ignore_ascii_case("and")
            || first.eq_ignore_ascii_case("plus")
            || segment.starts_with(|c: char| c == '+' || c.is_ascii_digit())
            || !self.linker.unlinked_segments(segment, level).is_empty()
    }

    pub fn reading(&self, text: &str, segment: &str, level: Option<i64>) -> Result<Reading, String> {
        if !names_hand_in(segment) {
            return Err("no hand-in text".into());
        }
        let vendor = self.linker.hand_in_vendor(segment, level);
        let mut parts = segments(text);
        let price = if parts.any(|part| part == segment) && parts.any(|part| self.continues_price(part, level)) {
            Err("hand-in continues in another segment".into())
        } else {
            self.price(segment)
        };
        match (vendor, price) {
            (Ok(vendor), Ok(price)) => Ok(Reading { vendor: Some(vendor), price }),
            (Err("no vendor"), Ok(price)) => Ok(Reading { vendor: None, price }),
            (Err(vendor), Err(reason)) if vendor != reason => Err(format!("{vendor}, {reason}")),
            (Err(reason), _) => Err(reason.into()),
            (_, Err(reason)) => Err(reason),
        }
    }

    fn price(&self, segment: &str) -> Result<Vec<VendorPrice>, String> {
        HandIn::read(segment)?
            .things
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
                let quantity =
                    quantity.or(price.item.as_ref().map(|_| 1)).ok_or_else(|| format!("no quantity for {name:?}"))?;
                Ok(VendorPrice { quantity, ..price.clone() })
            })
            .collect()
    }
}

fn segments(text: &str) -> impl Iterator<Item = &str> {
    segment_ranges(text).into_iter().map(|range| text[range].trim()).filter(|s| !s.is_empty())
}

pub struct OfferPrice {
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
    let mut select=db.prepare("SELECT o.id,COALESCE(i.name,a.name),v.name,i.drop_location,a.description,o.drop_text_segment,COALESCE(i.minimum_level,a.min_level)
        FROM vendor_offers o JOIN vendors v ON v.id=o.vendor_id
        LEFT JOIN items i ON o.owner_kind='item' AND i.id=o.owner_id
        LEFT JOIN augments a ON o.owner_kind='augment' AND a.id=o.owner_id ORDER BY o.id")?;
    let mut rows = select.query([])?;
    let mut offers = Vec::new();
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let description: Option<String> = row.get(4)?;
        let drop_location: Option<String> = row.get(3)?;
        let text = drop_location
            .as_deref()
            .or_else(|| description.as_deref().and_then(drop_text_in_description))
            .unwrap_or_default();
        let recorded: Option<String> = row.get(5)?;
        let segment = recorded.as_deref().unwrap_or(text).trim();
        let read = reader.reading(text, segment, row.get(6)?).map(|reading| reading.price);
        offers.push(OfferPrice {
            id,
            owner: row.get(1)?,
            vendor: row.get(2)?,
            text: segment.into(),
            stored: prices.remove(&id).unwrap_or_default(),
            read,
        });
    }
    Ok(offers)
}

pub(super) fn write_prices(db: &Connection, authored: BTreeMap<i64, &crate::wiki::VendorItem>) -> Result<()> {
    let mut problems = Vec::new();
    for offer in offer_prices(db)? {
        let result = match (offer.read, authored.get(&offer.id)) {
            (Ok(lines), _) => insert_prices(db, offer.id, &lines),
            (Err(_), Some(item)) => insert_prices(db, offer.id, &item.price).context(item.file_name.clone()),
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
            let recorded = |i: usize| links[i].drop_text_segment.as_deref().unwrap_or(text).trim();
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
            for (i, link) in links.iter().enumerate() {
                if link.kind == "vendor" && link.price.is_empty() {
                    let segment = recorded(i);
                    let reason = reader.reading(text, segment, level).err().unwrap_or_else(|| "price missing".into());
                    add(Some("vendor"), &link.name, segment, reason)?;
                }
            }
            for segment in segments(text).filter(|part| names_hand_in(part)).collect::<std::collections::BTreeSet<_>>()
            {
                let matching = links
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| recorded(*i) == segment)
                    .map(|(_, link)| link)
                    .collect::<Vec<_>>();
                if matching.iter().any(|s| matches!(s.kind.as_str(), "vendor" | "crafting_system")) {
                    continue;
                }
                let keeps_chest = super::drop_text::chest_before_hand_in(segment);
                let reason = match reader.reading(text, segment, level) {
                    Ok(Reading { vendor: Some(_), .. })
                        if !keeps_chest
                            && links.iter().any(|link| link.drop_text_segment.is_none())
                            && (links.len() != 1 || text.trim() != segment) =>
                    {
                        "uncertain source without a recorded segment".into()
                    }
                    Ok(Reading { vendor: Some((vendor, source_match)), price }) => {
                        let removes = matching
                            .iter()
                            .filter(|_| !keeps_chest)
                            .map(|link| (link.kind.clone(), link.drop_text_segment.clone()))
                            .collect();
                        moves.push(Move {
                            owner,
                            id,
                            name: row.get(1)?,
                            vendor,
                            source_match,
                            text: segment.into(),
                            price,
                            removes,
                        });
                        "missing vendor offer".to_owned()
                    }
                    Ok(_) => "no vendor".into(),
                    Err(reason) => reason,
                };
                if matching.is_empty() {
                    add(None, crate::map::drop_location::segment_head(segment), segment, reason)?;
                } else {
                    for source in matching {
                        add(Some(&source.kind), &source.name, segment, reason.clone())?;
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
            no_recipe_reason: None,
            is_rare: crate::map::drop_location::marks_rare_loot(&entry.text) || has_small_chance(&entry.text),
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
        if let Ok(read) = offer.read {
            if !offer.stored.is_empty() && offer.stored != read {
                differences.push(Finding {
                    category: "PRICE DIFFERS FROM TEXT",
                    name: offer.owner,
                    detail: format!("{}: {}. Stored {:?}, read {:?}", offer.vendor, offer.text, offer.stored, read),
                });
            }
        }
    }
    Ok(differences)
}

pub(crate) fn entries(db: &Connection) -> Result<Vec<crate::import_ddobuilder::ImportReportEntry>> {
    Ok(findings(db)?
        .into_iter()
        .chain(price_differences(db)?)
        .map(|finding| crate::import_ddobuilder::ImportReportEntry {
            path: "upstream/known-hand-ins.toml".into(),
            category: finding.category,
            detail: format!("{}: {}", finding.name, finding.detail),
        })
        .collect())
}
