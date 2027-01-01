use super::drop_text::{single_hand_in, DropTextLinker};
use crate::map::drop_location::{drop_text_in_description, marks_rare_loot, segment_ranges};
use crate::map::hand_in::{place_name, HandIn};
use crate::map::legacy_drop_source::LegacyDropSources;
use crate::map::source_alias::SourceAliases;
use crate::vendor_prices::{insert_prices, prices_by_offer, VendorPrice};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

pub struct Reading {
    is_rare: bool,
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
            vendor: vendor.ok(),
            price,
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
        let text = drop_location
            .as_deref()
            .or_else(|| description.as_deref().and_then(drop_text_in_description))
            .unwrap_or_default();
        let key = OfferKey { vendor_id: row.get(5)?, owner_kind: row.get(7)?, owner_id: row.get(8)? };
        let level = row.get(6)?;
        let count = usize::try_from(row.get::<_, i64>(11)?)?;
        let trade = if row.get::<_, bool>(12)? { None } else { reader.reading(text, level, count).ok() };
        let supported = trade.is_some();
        let reading = trade.flatten();
        offers.push(OfferPrice {
            id,
            key,
            supported,
            unconfirmed_price_from: row.get(9)?,
            is_rare: row.get(10)?,
            read_rare: reading.as_ref().map(|r| r.is_rare),
            read_vendor: reading.as_ref().and_then(|r| r.vendor.as_ref().map(|v| v.0)),
            owner: row.get(1)?,
            vendor: row.get(2)?,
            text: reading.as_ref().map_or_else(|| text.into(), |r| r.text.clone()),
            stored: prices.remove(&id).unwrap_or_default(),
            read: reading.map_or_else(|| Err("no hand-in text".to_owned()), |r| r.price),
        });
    }
    Ok(offers)
}

pub(crate) fn copy_offers(
    ours: &Connection,
    previous: &Connection,
    new: &Connection,
) -> Result<BTreeMap<OfferKey, OfferPrice>> {
    let offers = offer_prices(ours)?;
    for (db, omit_missing) in [(previous, true), (new, false)] {
        let tx = db.unchecked_transaction()?;
        let mut owners = BTreeSet::new();
        let present = tx
            .prepare("SELECT 'item',id FROM items UNION ALL SELECT 'augment',id FROM augments")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<BTreeSet<_>>>()?;
        for offer in &offers {
            let key = &offer.key;
            let owner = (key.owner_kind.clone(), key.owner_id);
            if !present.contains(&owner) {
                continue;
            }
            if owners.insert(owner) {
                tx.execute(
                    "DELETE FROM vendor_offers WHERE owner_kind=?1 AND owner_id=?2",
                    rusqlite::params![key.owner_kind, key.owner_id],
                )?;
            }
            let mut source = key.source(offer.is_rare);
            source.unconfirmed_price_from = offer.unconfirmed_price_from.as_deref();
            let id = source.insert(&tx)?;
            if !omit_missing {
                insert_prices(&tx, id, &offer.stored)?;
                continue;
            }
            let mut price = offer.stored.clone();
            price.retain(|line| {
                crate::tree::cost_reference(
                    &tx,
                    crate::tree::CostLineNames {
                        ingredient: line.ingredient.as_deref(),
                        item: line.item.as_deref(),
                        item_list: line.item_list.as_deref(),
                        item_rule: line.item_rule.as_deref(),
                        variant: line.variant.as_deref(),
                    },
                    true,
                )
                .is_ok()
            });
            insert_prices(&tx, id, &price)?;
        }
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
        if let Some(previous) = old {
            if !offer.other_trader() && previous.read_rare == Some(previous.is_rare) {
                rare = offer.read_rare.unwrap_or(rare);
            }
        }
        if let (Ok(price), false) = (&offer.read, offer.other_trader()) {
            let automatic = old.is_none_or(|p| {
                p.stored.is_empty()
                    || p.supported
                        && (p.unconfirmed_price_from.is_some() || !p.other_trader() && p.read.as_ref() == Ok(&p.stored))
            });
            if automatic && *price != offer.stored {
                db.execute("DELETE FROM vendor_offer_costs WHERE offer_id=?1", [offer.id])?;
                insert_prices(db, offer.id, price)?;
            }
        } else if let Some(previous) = old.filter(|p| !p.stored.is_empty()) {
            mark = previous.unconfirmed_price_from.as_deref();
            if mark.is_none()
                && (offer.other_trader()
                    || !previous.supported
                    || previous.read.is_ok()
                    || previous.hand_in_text() != offer.hand_in_text())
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
