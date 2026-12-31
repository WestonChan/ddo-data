use super::drop_text::{insert_source_link, DroppedLoot, LootSource, SourceLink};
use super::wiki::{OverlayReferences, UNFIT_WIKI_FACTS};
use super::BuildReport;
use crate::problems::{record_problem, reject_problems};
use crate::wiki::WikiOverrides;
use anyhow::{bail, Context, Result};
use ddo_model::enums::Provenance;
use rusqlite::{params, OptionalExtension, Transaction};

pub(super) fn write_wiki_vendors_and_events(
    transaction: &Transaction,
    wiki_overrides: &WikiOverrides,
    report: &mut BuildReport,
) -> Result<()> {
    for vendor in &wiki_overrides.vendors {
        transaction.execute(
            "INSERT INTO vendors (name, location, provenance, wiki_url, slug, id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                vendor.name,
                vendor.location,
                Provenance::Wiki.as_str(),
                vendor.wiki_url,
                crate::tree::xml_entity_slug("vendors", &vendor.name, None),
                crate::tree::xml_overlay_id("vendors", &crate::tree::xml_entity_slug("vendors", &vendor.name, None))?
            ],
        )?;
        report.wiki_vendor_count += 1;
    }
    for event in &wiki_overrides.events {
        transaction.execute(
            "INSERT INTO events (name, provenance, wiki_url, slug, id) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                event.name,
                Provenance::Wiki.as_str(),
                event.wiki_url,
                crate::tree::xml_entity_slug("events", &event.name, None),
                crate::tree::xml_overlay_id("events", &crate::tree::xml_entity_slug("events", &event.name, None))?
            ],
        )?;
        report.wiki_event_count += 1;
    }
    Ok(())
}

pub(super) fn write_wiki_vendor_and_event_items(
    transaction: &Transaction,
    references: &OverlayReferences,
    wiki_overrides: &WikiOverrides,
    report: &mut BuildReport,
) -> Result<()> {
    let mut problems = Vec::new();
    for vendor in &wiki_overrides.vendors {
        let citation = format!("wiki {} vendor {:?} ({})", vendor.file_name, vendor.name, vendor.wiki_url);
        let vendor_id = references
            .id(transaction, "vendors", &vendor.name)?
            .context("the vendor row is written before his items")?;
        if let Some(pack_name) = &vendor.pack {
            let pack_id = references.adventure_pack_id(transaction, pack_name).with_context(|| citation.clone());
            if let Some(pack_id) = record_problem(&mut problems, pack_id) {
                transaction.execute("UPDATE vendors SET pack_id = ?2 WHERE id = ?1", params![vendor_id, pack_id])?;
            }
        }
        for (table, column, place) in [("quests", "quest_id", &vendor.quest), ("events", "event_id", &vendor.event)] {
            if let Some(name) = place {
                let linked = references
                    .id(transaction, table, name)?
                    .with_context(|| format!("{citation}: unknown {table} reference {name:?}"));
                if let Some(id) = record_problem(&mut problems, linked) {
                    transaction
                        .execute(&format!("UPDATE vendors SET {column}=?2 WHERE id=?1"), params![vendor_id, id])?;
                }
            }
        }
        for vendor_item in &vendor.items {
            let item_citation = format!("{}, vendor {:?}", vendor_item.file_name, vendor.name);
            let listed_item = listed_item_id(transaction, references, &citation, &vendor_item.name);
            let Some(item_id) = record_problem(&mut problems, listed_item) else { continue };
            insert_listed_item(transaction, LootSource::Vendor(vendor_id), item_id)?;
            if !vendor_item.price.is_empty() {
                let offer_id: i64 = transaction.query_row(
                    "SELECT id FROM vendor_offers WHERE vendor_id = ?1 AND owner_kind='item' AND owner_id = ?2",
                    params![vendor_id, item_id],
                    |row| row.get(0),
                )?;
                let priced = crate::vendor_prices::insert_prices(transaction, offer_id, &vendor_item.price)
                    .with_context(|| format!("{item_citation}, item {:?}", vendor_item.name));
                record_problem(&mut problems, priced);
            }
            report.vendor_item_count += 1;
        }
    }
    for event in &wiki_overrides.events {
        let citation = format!("wiki {} event {:?} ({})", event.file_name, event.name, event.wiki_url);
        let event_id =
            references.id(transaction, "events", &event.name)?.context("the event row is written before his items")?;
        for item_name in &event.items {
            let listed_item = listed_item_id(transaction, references, &citation, item_name);
            let Some(item_id) = record_problem(&mut problems, listed_item) else { continue };
            insert_listed_item(transaction, LootSource::Event(event_id), item_id)?;
            report.event_item_count += 1;
        }
    }
    reject_problems(UNFIT_WIKI_FACTS, &problems)
}

fn listed_item_id(
    transaction: &Transaction,
    references: &OverlayReferences,
    citation: &str,
    item_name: &str,
) -> Result<i64> {
    if let Some(item_id) = references.id(transaction, "items", item_name)? {
        return Ok(item_id);
    }
    let exclusion_reason: Option<String> = transaction
        .query_row("SELECT reason FROM excluded_items WHERE name = ?1", params![item_name], |row| row.get(0))
        .optional()?;
    match exclusion_reason {
        Some(reason) => bail!(
            "{citation}: item {item_name:?} is left out of the items on purpose ({reason}); drop it from the list"
        ),
        None => {
            bail!("{citation}: item {item_name:?} is not in Maetrim's items or a wiki item; names must match exactly")
        }
    }
}

fn insert_listed_item(transaction: &Transaction, source: LootSource, item_id: i64) -> Result<usize> {
    insert_source_link(
        transaction,
        &SourceLink {
            source,
            loot: DroppedLoot::Item(item_id),
            loot_type: None,
            is_rare: false,
            chest: None,
            tier: None,
            drop_text_segment: None,
            source_match: None,
        },
    )
}
