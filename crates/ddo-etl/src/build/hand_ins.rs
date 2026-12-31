use super::drop_text::DropTextLinker;
use crate::map::drop_location::{drop_text_in_description, segment_ranges};
use crate::map::hand_in::{names_hand_in, HandIn};
use crate::map::legacy_drop_source::LegacyDropSources;
use crate::map::source_alias::SourceAliases;
use crate::vendor_prices::{insert_prices, prices_by_offer, VendorPrice};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::BTreeMap;

struct Reader {
    linker: DropTextLinker,
    things: BTreeMap<String, Vec<VendorPrice>>,
}

impl Reader {
    fn new(db: &Connection) -> Result<Self> {
        let linker =
            DropTextLinker::from_written_tables(db, &LegacyDropSources::embedded()?, &SourceAliases::embedded()?)?;
        let mut things = BTreeMap::<String, Vec<VendorPrice>>::new();
        let mut select=db.prepare("SELECT name,variant,1 FROM items UNION ALL SELECT name,variant,0 FROM crafting_ingredients UNION ALL SELECT name,NULL,0 FROM vendor_currencies")?;
        let mut rows = select.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let key = name.to_lowercase();
            let mut price = VendorPrice { variant: row.get(1)?, ..Default::default() };
            if row.get::<_, bool>(2)? {
                price.item = Some(name);
            } else {
                price.ingredient = Some(name);
            }
            things.entry(key).or_default().push(price);
        }
        Ok(Self { linker, things })
    }

    fn price(&self, text: &str, segment: &str, level: Option<i64>) -> Result<Vec<VendorPrice>, String> {
        let mut parts = segments(text).peekable();
        while let Some(part) = parts.next() {
            if part == segment
                && parts.peek().is_some_and(|next| !self.linker.unlinked_segments(next, level).is_empty())
            {
                return Err("hand-in continues in another segment".into());
            }
        }
        HandIn::read(segment)?
            .things
            .into_iter()
            .map(|(quantity, name)| {
                let key = name.to_lowercase();
                let matches = self
                    .things
                    .get(&key)
                    .or_else(|| key.strip_suffix('s').and_then(|single| self.things.get(single)))
                    .ok_or_else(|| format!("unknown thing {name:?}"))?;
                let [price] = matches.as_slice() else {
                    return Err(format!("ambiguous thing {name:?}"));
                };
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
        let read = if names_hand_in(segment) {
            reader.price(text, segment, row.get(6)?)
        } else {
            Err("no hand-in text".into())
        };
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

pub(super) fn write_prices(db: &Connection, mut authored: BTreeMap<i64, &[VendorPrice]>) -> Result<()> {
    let mut problems = Vec::new();
    for offer in offer_prices(db)? {
        let price = offer.read.as_deref().ok().or_else(|| authored.remove(&offer.id));
        if let Some(lines) = price {
            crate::problems::record_problem(&mut problems, insert_prices(db, offer.id, lines));
        }
    }
    crate::problems::reject_problems(super::wiki::UNFIT_WIKI_FACTS, &problems)
}
