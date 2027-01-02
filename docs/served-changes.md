# V9 data files served changes

## Browser revalidation for server answers (2027-01-02)

The server no longer sends `Vercel-CDN-Cache-Control` or `Vercel-Cache-Tag`. Deploy no longer clears stored answers at Vercel. Browser cache rules, ETags and response shapes are unchanged.

## Curse of the Winding Dirge saves against Fear (2027-01-01)

**Curse of the Winding Dirge** now lists the +1 Fortune **Fear Save** that its description promises, after its three song lines. It can be found among the Fear Save effect’s augments.

## The penalty for evil wielders appears once (2027-01-01)

18 weapons, such as **Templar's Justice** and **Legendary Selune's Favor**, no longer have a separate **Evil Characters** line. The penalty is part of the effect that causes it, as the in-game tooltip prints it. The effect `Evil Characters` is gone from `/v1/effects`.

**Good Blast 3, 4 and 6** now say that evil characters wielding the weapon suffer one negative level. This also changes the **Immortal Sun Flask**, which carries Good Blast 6.

## Vendor offers in quests and events (2026-12-31)

Before this change, A Relic of a Sovereign Past listed Nightforge Aegis as a chest drop. Now the same quest lists the shield with Galrias the Smith and a price of 15 Adamantine Ore. The shield still appears when you search by quest or by its Free to Play pack. Its vendor source tells you to look in the back halls.

Quest and event pages list both `items` and `augments`. Each offer has a `vendor` link with `id`, `slug` and `name`, plus an ordered `price` list. A direct reward has `vendor: null` and `price: []`. On a quest, an offer has no chest and its `loot_type` is null. An item can appear twice if it is both a drop and an offer. It counts once.

Item and augment sources now show a vendor’s `location`, `quest`, `event` and `price`. The `loot_label` of a vendor source is now `Vendor` instead of `Sold by`. A location can be null. A quest or event link also appears among the product’s places. The raid and rare drop filters still look only at drops.

Vendor pages list their items and augments and link to the quest or event where you can trade. On both vendors and events, `item_count` counts distinct items and `augment_count` counts distinct augments. The Night Revels now shows 149 items and 3 augments in place of 152 combined. Snowpeaks Festival shows 5 items and 2 augments in place of 7 combined.

The 108 offers at the Timeline Fragment Exchange each cost 50 Timeline Fragments. Find them at `/v1/vendors/timeline-fragment-exchange` or among the 223 items at `/v1/events/anniversary-party`. The old event address `/v1/events/timeline-fragment-exchange` returns 404.

In schema 57 of `/v1/dump.sqlite`, `vendors` gains `quest_id` and `event_id`, and `vendor_offers` replaces `item_id` with `owner_kind` and `owner_id` and adds `unconfirmed_price_from`. The `source_places` view links rewards to quests and events, and `known_hand_ins` records how many hand-ins still need work at each place.

## List the amounts each correction answers (2026-12-31)

In schema 56 of `/v1/dump.sqlite`, the new `corrections.answered_amounts` column holds a JSON array of the original amounts the correction answers. Its default is an empty array. The API routes are unchanged.

## Show bonuses to all skills (2026-12-29)

Six augments and Dream Edge’s Good Luck +2 crafting choice now list **All Skills** alongside their existing effects. For example, Sapphire of Heroism grants a +2 Morale bonus to All Skills, Accuracy and Saving Throws. Items and crafting choices keep the **Good Luck** name and now grant the same Luck bonus to all 21 skills as to Saving Throws. The five **Heroism** enchantments, from Lesser through Superior, grant +1 through +5 Morale to Accuracy, Saving Throws and All Skills under their existing names. Eight feats also grant **All Skills**. As with All Ability Scores, feat details list each affected stat separately in `bonuses`. The 21 skills share the `all-skills` slug.

## Correct alignment damage, negative levels and the level 16 Roadwatch Bow (2026-12-30)

**Anarchic** now says it deals an extra 2 to 12 damage against lawful targets and no longer lists a negative level for the wielder. **Holy** now says it deals an extra 2 to 12 damage against evil targets. **Holy VI** no longer repeats its name in the description.

**Axiomatic II–V**, **Axiomatic Blast 2, 3, 4 and 6** and **Axiomatic Burst 2, 4 and 6** now list one negative level for chaotic wielders. Ranks 2, 4, 6 and 7 of **Holy Burst** list the same penalty for evil wielders.

On a critical hit, **Axiomatic Burst 2** now shows 6d6 damage, **Axiomatic Burst 6** and **Anarchic Burst 6** show 14d6, and **Holy Burst 7** shows 15d6. **Anarchic Burst 3 and 7** no longer say the damage applies only to lawful enemies or that lawful wielders suffer a negative level.

The level 16 **Roadwatch Bow** now shows a +4 enhancement bonus instead of +5.

## Links on cards and all the packs for an item (2026-12-30)

When a card names another thing you can look up, the name now comes with its address. For example, a quest's `pack` is a reference with `id`, `slug` and `name`. Use the slug to open the pack and the name to print the link. A single reference is `null` when absent. A list with no entries is `[]`.

Here is the pack part of the row at `/v1/items?slug=sigil-of-regalport` before the change.

```json
{"name":"Sigil of Regalport","pack":"Free to Play"}
```

The same row now lists every pack the item can come from, in name order.

```json
{
  "name": "Sigil of Regalport",
  "packs": [
    {"id": 7518388610357835, "slug": "masterminds-of-sharn", "name": "Masterminds of Sharn"}
  ]
}
```

### Which packs count

The item list, detail, full view and `pack` filter all count the packs of the item's sources. A saga or quest chain contributes its quests' packs. It contributes **Free to Play** only if every quest belongs to a free pack. The `pack` on the saga or chain itself is the one its page states.

Ten **Masterminds of Sharn** rewards lose Free to Play because some quests in the saga need the expansion. Neither `/v1/items?pack=Free%20to%20Play` nor `/v1/items?q=free%20to%20play` finds them now.

- Band of Diani ir'Wynarn
- Brand of Kalok Shash
- Gauntlet of the Iron Council
- Ir'Kesslan's Most Prescient Lens
- Key of Rhukaan Draal
- Radiant Ring of Taer Valaestas
- Sigil of Regalport
- Sigil of the Triumvirate
- Stolen Signet of ir'Wynarn
- The Zarash'ak Ward

### Reading the changed fields

If a row is the thing itself, read `id`, `slug` and `name` on the row. A printed feat or clicky without a link keeps its name with null `id` and `slug`. In the table, a reference replaces the plain name and any separate id and slug for that field.

| Where | Before | Now |
| --- | --- | --- |
| Item summaries | `pack`, `set`, `sets` as names | `packs` and `sets` as references, main set first |
| Item detail and full rows | `set_name` and `set` alongside `sets` | Read `sets` and the new `packs` list |
| Quests, including those on items and augments | `pack`, `patron` | Both are references |
| Crafting systems, quest chains, sagas and vendors | `pack` | Reference |
| Recipes in `crafting` and `sources[].recipes` | `system` | Reference |
| Crafting stations | `quest` | Reference |
| Unlocks | `quest`, `patron`, `pack`, `item`, `crafting_ingredient`, `feat` | Each is a reference when present |
| Recipes on crafting systems and socket types | `yields_ingredient`, `slot`, `grants_slot` | References |
| Classes | `base_class` | Reference |
| Class `automatic_feats`, race `granted_feats` and class `spells` | `feat_id` and `feat_slug`, or `spell_id` and `spell_slug` | `id`, `slug`, `name` on the row |
| Spell `classes` | `class_id`, `class_slug`, `class` | `id`, `slug`, `name` on the row |
| Feats | `source_name`, `source_id`, `source_slug` | `source` reference, with `source_kind` beside it |
| Filigrees, including those on sets | `set_name`, `set_id`, `set_slug` | `set` reference |
| Effect lines | `effect_id`, `effect_slug` | `effect` reference with the canonical name. The line keeps its own `name` and `verbose_name` |
| Line and carrier bonuses, race ability modifiers | `stat` | Reference |
| Feat bonuses | `id`, `slug`, `stat` | `effect` and `stat` references. The bonus keeps its `name` |
| Effect bonus rules | `target` | Reference, with `target_kind` beside it |
| Effect carriers and their `lines` | `effect`, `effect_id`, `effect_slug` | `effect` reference |
| Effect set tiers | `set_id`, `set_slug`, `set_name` | `set` reference. The tier keeps its `name` |
| Item `clickies` | Separate clickie and spell ids and slugs | `id`, `slug`, `name` and `kind` (`clickie`, `spell` or null) |
| Socket type list and detail, `grants_sockets` and recipe group `socket` | `label` and, on nested and detail rows, `slot_type_id` and `slot_type_slug` | `id`, `slug`, `name` on the row. The name is the old label |
| Item `augment_sockets`, `crafting_slots` and `random_effects` | `label`, `slot_type_slug` | `slot_type` reference |
| Item `crafting_slots` and `random_effects` | `option_set_slug` | `option_set` reference |
| Augments | `slots` as names | `slots` as references in name order |
| Crafting options and random effects | `slot` as text, `option_set` with a slug and name | `slot` and `option_set` references |
| Socket option sets, including `option_sets` on a socket | `label` | `slot` reference |

An equipment `slot` stays text. Match evidence keeps `set_slug` with its tier and `option_set_slug` with its position.

For example, at `/v1/items?slug=a-garbage-can-lid&q=sharn`, `matched.search.fields` now cites the item's `/packs/0/name` first, where it cited `/quests/0/pack`. Read `/packs/N/name` for an item pack and `/quests/N/pack/name` for a quest's pack. Other paths into references also end in `/name`, including `/sources/N/recipes/N/system/name` and `/crafting_slots/N/slot_type/name`.

In `/v1/openapi.json`, `x-entity-kinds` lists the kinds of things a reference or a row's `slug` can point to.

For six filters, `x-vocabulary.value_key`, `x-filter-menu.name_key` and `x-filter-menu.value_key` changed from `label` to `name`. The accepted values stay the same.

- `socket` on `/v1/items`
- `slot` on `/v1/augments`, `/v1/crafting-systems/{slug}/augments`, `/v1/crafting-systems/{slug}/options`, `/v1/random-effects` and `/v1/socket-option-sets`

You can now use `/v1/augment-slot-types?sort=crafting_system` and `/v1/filigrees?sort=set`. The existing sort keys still work. On items, `sort=pack` uses the first pack and `sort=set` the main set, with missing values last.

The database schema version stays at 55. The OpenAPI response shapes changed, so the browser copy's `answer_shapes` fingerprint changes too.

## Where to find the 26 Vecna Unleashed book augments (2026-12-29)

The 13 level 18 books and their 13 level 32 versions can drop from the end chest of any quest in **Vecna Unleashed**.

Each book now lists Vecna Unleashed in `sources` and `adventure_packs` on `/v1/augments/{slug}`. The pack's `augments` list on `/v1/adventure-packs/vecna-unleashed` now includes all 26 books. All three lists show `loot_type: "chest"` and `chest: "any end chest"` for these drops.

You can also find the pack by searching for a book. For example, `/v1/adventure-packs?q=draconic%20interference` now returns Vecna Unleashed.

## Correct Axiomatic damage against chaotic targets (2026-12-29)

On Twinblade, Divine Vengeance and the level 16 and 17 Roadwatch Bows, **Axiomatic** now says it deals an extra 2 to 12 damage against chaotic targets. It no longer says it deals 1d6 law damage on every hit or gives a chaotic wielder a negative level.

The Axiomatic option on Rahl's Might now links to the same effect. `GET /v1/effects/axiomatic-2-to-12` redirects to `/v1/effects/axiomatic` for a year. In saved `bonus` filters, replace `Axiomatic (2 to 12)` or `axiomatic-2-to-12` with `Axiomatic` or `axiomatic`. The old values now return HTTP 400. The removed effect's numeric address, `/v1/effects/8559830722837979`, now answers 404, so refresh any saved copy of it.

The database schema version stays at 55.

## Chest labels on 536 items and two augments (2026-12-29)

We corrected 543 chest labels and cleared two across 79 quests and one adventure pack. All 545 sources keep their loot type and rarity.

- `althea 's chest` became `althea's chest` and `dinks ' chest` became `dinks' chest`. Opening quotes keep their space in labels like `end chest, 'granny' optional chest`.
- Slaver's Hand Crossbow now lists `end chest` in place of `<sup>1</sup>end chest`.
- Rough Plate and Serrated Arrowhead now show `proud kobold chieftain's chest` without the broken characters. Serrated Arrowhead still lists the end chest too.
- In Gianthold Tor, `blue dragon` and `blue dragon chest` now read `blue dragon's chest`. In Overgrowth, `wood woad chest` and `wood woads chest` still name two different chests.
- In Litany of the Dead, Axe of the Unseen Blow lists all four bosses’ chests as they appear individually, from `cholthulzz's chest` to `cinnis' chest`.
- In Terminal Delirium, `second bonus dance chest` became `second dance bonus chest`. In Plane of Night and The Titan Awakes, `warded raid chest` became `raid warded chest`.
- In The Master Artificer, Alchemical Great Crossbow and Alchemical Hand Axe now list `either end chest`. In A Raven at the Door, Legendary Memory of Hiding in Darkness now identifies the Yesper rescue chest as optional.
- Sapphire of Riposte and Legendary Sapphire of Riposte now list `any rare encounter chest` where a line break left only `rare`. The encounter is rare. Neither augment is marked as rare loot.
- Sphere of Silver Flame Essence and Lightning Rod now have `chest: null`. The Silver Flame spirit gives the sphere in conversation. The rod is handed over on quest completion.

Item and augment searches use the corrected labels. The original `drop_location` text and augment descriptions are unchanged.

## List raids separately from other quests (2026-12-28)

`GET /v1/quests?is_raid=true` lists only raids. Use `is_raid=false` for all other quests. Omit `is_raid` to list every quest as before. Each quest still has the same fields.

The OpenAPI document fingerprint changes. The database schema version stays at 55.

## Find matching filter values while typing (2026-12-28)

`GET /v1/matching-filters?list=/v1/items&q=ring%20wisdom` returns the distinct words and the matching filters. Each filter gives the words it answers, how many values match and the first value with its display name and any names explaining the match. Picking Ring answers `ring` and leaves `wisdom`. Omit `list` for all lists with menus.

The new `x-filter-menu` parameter extension names the menu vocabulary and any restrictions on its rows. When a route lists those values it also names the route, array, value and label keys. On items the quest menu shows raids and the socket menu shows standard, dino, lamordia and upgrade sockets. Accepted filter values are unchanged.

The OpenAPI document fingerprint changes. The database schema version stays at 55.

## Level 16 Mournlode armor now lists the right special qualities (2026-12-28)

At level 16, the Mournlode Chain and Docent now list **Weaken Undead** and the Mournlode Fullplate lists **Healers Bounty**. Those three no longer list the **Negative Energy Absorption** clickie. Only the Breastplate has it at this level.

The two effects now list these armors, and item searches find them by their new effects. The clickie itself is unchanged.

We checked the in-game tooltips for Resplendence, Epic Resplendence, Kaelth's Touch, Righteous Bracers, Signet of the Silver Flame, Ann Velsing's Belt and Ward of Undeath. All seven keep unranked **Undead Guard** (3 to 24 Good damage).

## Chest labels on 343 items lose extra text (2026-12-28)

This closes WestonChan/ddo-data#162.

A drop's `chest` now gives only the location or `null`. This affects `sources[].chest`, `quests[].chest` and `adventure_packs[].chest` on items, and `items[].chest` on quests and adventure packs. The full sentence stays in the item's `drop_location`.

Of 346 drops, 312 have shorter labels and 34 now have `null`.

- 45 Relentless weapons and shields say "staff quarters chests". 84 Fables of the Feywild items and 100 Vecna Unleashed items say "any chest".
- 67 labels no longer include "or Legendary version of ..." and 10 from The Grotto no longer list classes.
- We removed the turn-in from Fleetfoot Necklace's label, the trade from +5 Engraved Cormyrian Leather Armor's and the spawn rates from all four Xachosian Eardweller drops.
- The 34 cleared labels held part of a list of places on 12 Night Revels items and only a turn-in or another note on 22 other items.

On `/v1/items`, `q` searches chest labels. Words that appeared only in the removed text no longer find the item. In item search text, the phrase "adamantine ore" went from 13 items to none and "legendary version" from 67 to none. `q` can still match the words separately. "steps obliss" still finds 101 items and "cauldron of cadence" 84 because both are sources of their own.

The schema and response shapes are unchanged.

## Corrected crafting slots, imbues and materials on 24 rune arms (2026-12-28)

In `/v1/items/{slug}`, 21 rune arms with a minimum level of 10 or lower, including both versions of Thought Spike, no longer list **Cannith Rune Arm Extra** in `crafting_slots`. They keep their prefix and suffix slots. The Extra slot's `item_count` on `/v1/augment-slot-types` falls from 37 to 16.

Three rune arms from The Chill of Ravenloft now match their in-game tooltips.

- **Frozen Contraption** and **Unbridled Power** now list **Melancholic (Weapon)** and **Dolorous (Weapon)** in place of the two Accessory slots. Frozen Contraption now lists **Cold II** and Unbridled Power lists **Electrical II**. Both used to list rank IV.
- **Legendary Frozen Contraption** now lists **Melancholic (Armor)** in place of Miserable (Weapon) in its third slot. Both versions of Frozen Contraption have that Armor slot and now list **Gem** in place of Wood.

The four imbues' item lists and the counts on `/v1/effects`, `/v1/item-materials` and `/v1/augment-slot-types` reflect these changes. The schema and response shapes are unchanged.

## Undead Guard on 20 Mournlode armors now matches the in-game tooltip (2026-12-28)

The base Breastplate, Chain, Docent and Fullplate now list **Undead Guard +2** (2d8 Good damage) at levels 4 and 8, **+3** (3d8) at level 12 and **+4** (4d8) at level 16 and on the Epic versions. All 20 used to list unranked Undead Guard (3d8).

`/v1/effects/undead-guard-2` is new. Seven other items keep unranked Undead Guard. The schema and response shapes are unchanged.

## 74 items no longer list random Mythic boosts (2026-12-27)

A Mythic boost is a rare extra that rolls by gear slot. Only some drops have it. We removed three lines from the items and from `/v1/effects`.

- **Mythic Weapon Boost +2 or +4** on 65 Duergarcraft weapons, including Legendary versions.
- **Mythic Weapon Boost +2 or +4 and/or Mythic Shield Boost +2 or +4** on the three legacy tiers of Glass Cannon, Resplendence and both Garbage Can Lids (six items).
- **Mythic Trinket Boost +1 or +3** on three trinkets, both versions of Pair of Mind Flayer Nickels and Legendary Gem of Many Facets. The Gem now has an empty `effects` list.

All three effect addresses now return 404 (`not found`).

- `/v1/effects/mythic-weapon-boost-2-or-4`
- `/v1/effects/mythic-weapon-boost-2-or-4-and-or-mythic-shield-boost-2-or-4`
- `/v1/effects/mythic-trinket-boost-1-or-3`

On `/v1/items`, a `bonus` filter using any of the three names or slugs now returns 400 (`unknown bonus`). The schema and response shapes are unchanged.

## Every list finds a thing by what its card says (2026-12-27)

This closes WestonChan/ddo-data#164 and WestonChan/ddo-data#200.

**What a consumer has to handle:**

- **`q` searches the card's text on 26 lists,** not only the name: items, augments, socket options and their sets, random effects, sets, effects, quests, chains, sagas, packs, vendors, events, crafting systems, feats, spells, races, classes, enhancement trees, clickies, filigrees, sentient gems, buffs and stances. "two-handed" went from no item to 1,246, and the quest "killing time" from none to the 19 items it drops. Eight lists that are only names stay so: `equipment-slots`, `weapon-types`, `weapon-abilities`, `item-materials`, `damage-types`, `augment-slot-types`, `bonus-types` and `patrons`.
- **One step, no further.** A thing is found by its own text and by the names of what it is tied to: its sources, set, packs, ingredients and prices, or the things it holds. A fact about one of those is not its text: a quest's patron or level does not find the quest's items.
- **An item is also found through what it can hold.** The words it lacks may come from one of its sets, one choice of its crafting or random slots, or one augment that fits a socket. "constitution" went from 325 to 6,434 items, those that have it themselves first.
- **Order without `sort`:** an exact name, names starting with the text, then by the weakest typed word: in the name; in enchantments, sets, sources, slot and type; in the rest of the text; in figures; in the names of the many things it holds; only inside a word. On items, matches through a set, a choice and an augment follow, in that order. A `sort` still wins.
- **Figures are searched by their value alone:** "29" and "1d12", ranked after words. The label a card prints beside a number is not searched. The words of yes/no fields are: raid, rare, minor artifact.

**Every item says why it was found.** `matched` on `/v1/items` is no longer null for a typed text:

- **`matched` is null only without `q`, `bonus` and `set`.** The six filter collections keep their meaning and are empty for a text alone.
- **`reasons`** lists, in typed order and then by filter, what admitted the item: `text` as the card prints it ("Wisdom +6", "set Seasons of the Feywild", "can take Globe of Imperial Blood"), the `source` (a field path, an effect's position, a set, a slot's choice), the `words` and `filters` it answers, and `matching_names`: the names that hold a word `text` lacks, in the record's spelling ("Command +5" with "Diplomacy"). Equally strong words share one source where one holds them.
- **`search`** is null without `q`. Otherwise it holds every match on the item: effects, set tiers, field paths, and the slots with a matching choice. A slot has `words`, the typed words its choices answer together, and `count` and `first`, which are the number of rows and the first row of the slot's choice list asked with those words.
- **`effect_names`** beside `effects` and `set_tiers` names the words an effect's printed line lacks. A filter's slot `first` has `matching_names` too, in the filter's spelling.
- **Sources serve `loot_label`,** the words a card prints for how a thing drops ("End reward", "Chain end reward", "Raid"), null where it prints none. A client prints it instead of words of its own, and a search reads it. `loot_type` stays for filters.
- **Starter gear is named "Starter gear at level 15"** in `sources`, as a card prints it, instead of "Advance to level 15".
- **A search finds only what a card prints.** Loot types, recipe groups, the label of a named crafting slot and the weapon abilities of a shield are not searched.
- **A choice list asked for one slot** puts choices that hold every word in their name or in what they give first. Other lists keep their order.
- **The document carries `x-search-word-cases`,** the word rule by example, with the ranges to mark in UTF-16 offsets. A client that marks words tests itself against them.

`schema_version` goes from 54 to 55: in `/v1/dump.sqlite` the tables `search_texts` (`owner_kind`, `owner_id`, `text`) and `search_sources` (where each line of an item, set, augment or option comes from) replace `item_search_lines`, and `set_bonus_items` gains an index on `item_id`. No parameter changes. The document's fingerprint changes, so the site has to be released with this. The browser's copy grows by about 1.6 MB.

## Ring of Baphomet is raid loot from Zawabi's Revenge (2026-12-26)

**Ring of Baphomet** drops from the raid chest of Zawabi's Revenge, as [its wiki page](https://ddowiki.com/page/Item:Ring_of_Baphomet) says. It serves `is_raid` true, and that source's `loot_type` is `raid` where it said `chest`, on the item and on the quest.

No schema or response shape change.

## Augments link to their sets (2026-12-26)

On `/v1/augments`, `/v1/augments/{slug}`, `/v1/crafting-systems/{slug}/augments` and `/v1/augment-slot-types/{slug}`, each augment's `sets` replaces the `set_bonus` text. It lists the sets the augment counts toward, each with `id`, `slug` and `name`, ordered by name. Of the 140 augments that count toward a set, 81 count toward two. Augments without a set serve `[]`.

Both lists now answer 400 for `sort=set_bonus`. Use `sort=set` to order by the first set name. `suppress_set_bonus` stays.

The response shape changes. The database schema stays the same.

## Crafting lines follow the wiki's pictures (2026-12-26)

WestonChan/ddo-data#176. The response shape and schema version are unchanged. Consumers that cache effect IDs or group bonuses by type should refresh their data.

- **Crippling (Worn)** is the effect on both Chain Shirt of Crippling and Sovereign Rune of Crippling. The line still reads "Crippling". The old effect slug `crippling-dragontouched-armor` redirects to `crippling-worn`. Saved `bonus` filters using `Crippling (Dragontouched Armor)` or `crippling-dragontouched-armor` now return HTTP 400 (unknown bonus). Use `Crippling (Worn)` or `crippling-worn` instead. The weapon effect remains valid as `Crippling` or `crippling`.
- **Relentless Fury** describes an Enhancement damage bonus. **Tendon Slice** drops the plus sign in `verbose_name` on items and crafting choices. The Slave Lords option names and Insightful Tendon Slice are unchanged.
- **Iridiscent Fang** now gives a +7 Equipment bonus to all Spell DCs. Its description explains the Quarterstaff benefits. MeltScale becomes Meltscale at the same slug.
- **Green Steel** keeps Inherent in the four +10 resistance names. The bonuses to Acid, Cold, Fire and Electric Resistance are now Insight. The +5 bonuses remain Exceptional pending verification. Legendary Green Steel gains Deathblock alongside +25 Enhancement to Negative Resistance and Blindness Immunity alongside +4 Insight to Disease Save.
- **Dragontouched Armor** describes the older Smiting effect on the Sovereign Rune and drops the unverified DC from the Eldritch Rune of Fear.
- **Curse of Intangibility** loses the +2 Fortune bonus to Magical Resistance Rating Cap. It keeps +2% Dodge Cap and +2 Max Dex Bonus (Armor).
- **Three new stats** appear under Other. Song Attack and Song Damage are separate lines on Curse of the Winding Dirge (+1 Fortune each), Bardic Ballad and Soothing Song (+1 Music each), and Improved Inspire Courage (+2 Music each). The descriptions explain when the song applies. Curse of the Mechanical Marvel grants a signed `value` of -3 for Rune Arm Cooldown Rate, displayed as “Fortune Rune Arm Cooldown Rate -3%”.

## Every crafting choice serves what it gives (2026-12-26)

WestonChan/ddo-data#165, the last part of what WestonChan/ddo-data#70 began: Vaults of the Artificers, Crystal Cove, Nearly Finished, Mikrom Sum, Stormreaver Monument, Fountain of Necrotic Might, Suppressed Power, Dragonscale, Zhentarim Attuned, the Ritual Table and Augmentation Altar, the Soulforge and Cauldron of Cadence, and Essence Crafting.

**What a consumer has to handle:**

- **126 choices that served no effect and no set now serve one:** 85 upgrade options and 41 augments. 36 more gain a line beside the ones they had. 20 effects are new, among them Absolute Chaos, Undead Guard +3 to +5, Dragon Bane 5, Completed Weapon and The Reaver's Quest and Fate. Two are a version of a name we already had: `eidolon-summons-zhentarim-attuned` and `legendary-ooze-sealed-in-fire`, whose `verbose_name` is what the game prints. `insightful-tendon-slice` has no `description`, because no source gives its sentence.
- **"+N Enhancement Bonus" is one line on weapons, shields and armor:** the effect `enhancement-bonus`, with N in `value` and `bonus_type` Enhancement. 64 upgrade options serve it, and both Cannith armor and shield enhancements. Its description now names both halves: attack and damage for weapons and shields, Armor Class for armor and shields. It adds to no stat, as an item's own `enhancement_bonus` does not.
- **Thirteen choices leave the Armor Class filter,** because of that: ten Cavalry Plate and Duelist's Leathers upgrades, Epic Mournlode Breastplate tier 2, Cannith Armor Enhancement and Cannith Shield Enhancement. The four Frozen Tunic upgrades of tier 2 stay in it, as an Armor bonus where they said Enhancement.
- **An upgrade serves the enchantment it prints, not the stat behind it.** 101 options change: "Fire Spell Power +116" is "Combustion +116", as on the cloak it upgrades. The others are Glaciation, Corrosion, Magnetism, Resonance, Reconstruction, Devotion, the lores of each, Wizardry, Incite, Stunning, Armor-Piercing, Striding, Good Luck, Riposte, Ghostly, Deception and Improved Deception, Sneak Attack Bonus, the ranks of False Life, Vitality, Greater Light and Superior Lightning Resistance, Greater Nimbleness, Spell Penetration III and Spell Lore III, VI, VIII and IX. Apart from the corrected amounts and types below, the bonuses are the same, with two exceptions: the four Spell Lore ranks now count to Spell Lore, as on items, where they counted to Universal Spell Lore, and Greater Nimbleness counts +4 to Armor Check Penalty, as on items, where it said -4. The Dragontouched runes of Greater and Improved False Life print their rank alike.
- **Cannith Orb Enhancement serves one line, "+13 Orb Bonus",** where it served Saving Throws +13 and five resistances +13. It grants the same six bonuses.
- **`sneak-attack-bonus` grants Sneak Attack Hit from `value` and Sneak Attack Damage from `value2`,** as Deception does. It granted a stat of its own, Sneak Attack, from `value` alone. That stat is gone: `bonus=Sneak Attack` is unknown, and its address leads to the enchantment. 19 lines on 15 items count toward the two stats now. Slaver's Hand Crossbow gains `value2` 5, and Epic Dice says 9 where it said 6.
- **Planar Conflux and Magewright's Expertise are sets.** The Planar Conflux upgrade serves the three Planar Focus sets in `sets`, and the upgrade of Magewright's Cloak serves Magewright's Expertise and no longer Spell DCs +1. All four sets begin at two pieces.
- **Amounts and types that change:** Cold Resistance on Elemental Greataxe of Fire (level 12), 24 to 26 at tier 2 and 22 to 29 at tier 3; Acid Resistance on Elemental Longbow of Earth (level 12), 24 to 26; Incite on Epic Brigand's Cutlass (level 24) (pre-U39), 20 to 30; Use Magic Device on Epic Treasure Hunter's Spyglass (legacy) (level 24), 3 to 4; Deception on Epic Ring of the Stalker, 12 and 12 to 8 and 13. Stunning on Epic Ratkiller (legacy) (level 20), Fire Absorption on Epic Cloak of Flames, Wizardry on Epic Ring of Master Artifice and Light Resistance on Shroud of the Abbot are Enhancement bonuses, not Equipment. Five upgrades gain a line or an amount they left out: Epic Ring of the Buccaneer (legacy) (level 24), +8 Dexterity; Cloak of Flames (level 15) tier 2, Fire Lore +15%; Rock Boots (level 11), Immunity to Slippery Surfaces; and Epic Brawling Gloves (legacy) (level 24) and Wretched Twilight, +8 damage on sneak attacks.
- **Seventeen options have another name.** Nine said a wrong amount or enchantment ("+4 Enhancement Bonus and Fire Resistance 20" gives 26, "Undead Guard 5" on a weapon is Undead Bane 5), seven listed one the item already has, and one left out Dexterity +8. An option has no slug, so no address changes.
- **Fifteen choices have another text.** Ten of them are renamed above. The other five: Flawless Black Dragonhide Armor tier 1 gives its +8 to Armor Class, where it said attack and damage; Terror says "Deception +3", the older Deception; Cloak of Flames (level 11) tier 2 says Fire Absorption +22%, as its name and bonus do; Epic Ring of the Stalker tier 3 says +13 to damage; and Shield Bash says a Secondary Shield Bash.
- **One item gains a line:** Cloak of Flames (level 15) has Fire Shield (Hot), which its tier 2 upgrade listed as new.
- **Two stat lines:** Negative Absorption prints its percent sign, and Repair Spell Lore says "Repair Spell Lore" and "Your Repair and Rust spells", where it said "Spell Lore" and "All of your spells". The second also shows on Epic Flamekeep Docent and Epic Ring of Master Artifice.
- **30 of these choices still serve none.** The four "Sealed in" markers name a slot (WestonChan/ddo-data#181), three hat choices are placeholders (WestonChan/ddo-data#119), two give uses of an ability (WestonChan/ddo-data#166), one takes a line off (WestonChan/ddo-data#178), Shield Base Weapon Damage is a base property (WestonChan/ddo-data#72), and "No change to item" changes nothing. For the other 18, ten guards of 7d8, five "+0.5[W]" upgrades of Mikrom Sum, Crystallized Unicorn Tear, Golem's Heart and Storm's Bulwark, no source prints a name, and each has a verification request.

## Sapphire of Negative Amplification (2026-12-26)

The augment now uses its in-game name, **Sapphire of Negative Amplification**, and the slug `sapphire-of-negative-amplification`. The old slug `sapphire-of-negative-healing-amplification` redirects for a year.

No schema or response shape change.

## Nine items follow what they drop with (2026-12-25)

WestonChan/ddo-data#179. 80 wiki pages of items that can be upgraded were compared with what we serve.

**What a consumer has to handle:**

- **Rahl's Might** gains a `crafting: variant` slot with the five enchantments it can drop with (Axiomatic, Bleed, Force, Impact, Shock), and the effect Hidden Effect All Threat. Its Axiomatic is a new effect, `axiomatic-2-to-12`: the line reads "Axiomatic", and it deals 2 to 12 to chaotic targets where `axiomatic` deals 1d6.
- **Celestia, Brightest Star of Day** serves Radiance Attack, whose line reads "Radiance", where it served Radiance Guard.
- **The Prince of Demons** has Legendary Conditioning 10, not 5, and a Blue augment slot where it had a Colorless one.
- **Recoyle** serves the new effect `anathema`, where it served `hidden-effect`. The ring Anathema keeps `hidden-effect`, because the game hides the line there.
- **Rocard, Champion's Cuffs:** Improved Deception +22 is a Competence bonus, not Enhancement.
- **Demise, the Beginning of the Fall** no longer lists Vulnerable, which its Fetters of Unreality inflicts.
- **Three items lose crafting slots they never had:** Kormor's Belt and Connor's Pendant the Incredible Potential slot, which only Tower of Despair rings have, and Epic Coronach its three Cannith rune arm slots.
- **`not_crafting_reason` no longer names an issue:** the 14 random-roll slot types end at "not a crafting choice."

No schema or response shape change.

## Maetrim's Build 2.0.0.88 and its wiki review (2026-12-25)

This imports DDOBuilderV2 `61ae5900` (Build 2.0.0.88) and settles it against the wiki (WestonChan/ddo-data#169). The schema does not change. Against the previous dataset there are 1311 table differences and 387 response differences. Detail responses: 16,420 paired, 14 removed, 44 added, none failed.

**What a consumer has to handle:**

- **Fourteen slugs redirect for a year.** The names follow the game's screenshots, and `wiki_url` follows the wiki's page titles, which for the two sashes still say Drysvayla:
  - `incandescent-band` → `incandescent-bead`
  - `legendary-alchemical-battleaxe` → `legendary-alchemical-battle-axe`
  - `toxic-sash-of-drysvayla` → `toxic-sash-of-drysvalya`, and the Legendary one alike. The axe keeps its spelling, Drysvayla's Axe: the game prints both.
  - `spectral-greataxe-level-4`, `-8`, `-12`, `-16`, `-20`, `-24` and `-28` → `spectral-great-axe-level-…`
  - `dhampir-dark-bargainers-armor` and `dhampir-dark-bargainers-pactscroll` → `dark-bargainers-armor` and `dark-bargainers-pactscroll`. Each was served twice, once under each name; now there is one of each.
  - `topaz-of-underwater-action` (an augment) → `topaz-of-water-breathing`. It serves the effect Underwater Action.
- **13 new items, all from The Night Revels.** At level 32: Spectral Great Axe, Great Crossbow, Longbow and Warhammer. At level 36: those four, Crystallized Eternity, Pick of Endless Light, Spectral Dagger, Spectral Throwing Dagger and Star of Endless Night. The screenshots correct his Pick (Coruscating 7), his level 36 Great Axe (Ghostbane 7, Evil Outsider Bane 7, Crushing 16) and his level 36 Longbow (minimum level 36).
- **20 new augments:** the 12 level 18 books of Vecna Unleashed, Globe of Imperial Blood, Ruby of Bludgeoning Blows, of Piercing Precision, of Slashing Strikes and of the Quori, Solar Gem of Arcana (Heroic) and (Legendary), and Topaz of Water Breathing, which takes the place of Topaz of Underwater Action.
- **Item values:**
  - **Legendary Null Blade** has a +16 enhancement bonus, not +5.
  - **15 Legendary Duergarcraft weapons** that came from the wiki alone now come from Maetrim's rows and gain an icon and attack and damage abilities. Scimitar, Shuriken, Sickle and Throwing Axe spell Gauntlygrym right in their description. They and Necronomicannon lose their Mythic Weapon Boost line, because Mythic boosts are random and belong to no item. The other 74 item lines that still carry one, 25 of them on this family, go with WestonChan/ddo-data#76.
  - **Dark Bargainer's Armor** serves `armor_bonus` 5, the bonus without its +4 enhancement, where it said 9. **Dark Bargainer's Pactscroll** serves Vitality +20 where it said Hit Points +20: the same stat under the name the game prints.
  - **Legendary Planar Lariat** is Steel, not Leather.
  - **Quiver of Alacrity:** the Black Abbot upgrade's Striding 30% is an Enhancement bonus, not Equipment.
- **Augment values:** Sapphire of Negative Healing Amplification is a Profane bonus, not Competence. Topaz of Wizardry ends at 327, not 337. Topaz of Proof Against Poison and Disease start at +3, not +2. Sapphire of Armored Agility gains its +1 at level 12.
- **Sets:** Divinity's three-piece Fortification Bypass is Stacking, not Enhancement.
- **Characters:**
  - **Weapon Finesse** gives its +2 Accuracy and 10% Fortification Bypass with every weapon, and serves both as effects.
  - **Master of Alignment, Decay, Fire and Light, Force and the Storm** cannot be taken with Magical Ambush. Each gains a `requirements` row with `group_kind` `none_of`.
  - **Rejuvenation of Dawn** (Morninglord) costs 1 point, not 2. **Vicious Shield II** (Vanguard) changes one bonus type from Competence to Enhancement, which the wiki does not settle.
  - **Ki texts:** the Henshin Mystic's Ki Bolt and Incinerating Wave scale with 150% Melee Power (they said 3x), and Cauldron of Flame and the Sacred Fist's Incinerating Wave and Ki Explosion with 25% Spell Power (they said 100%).
  - **Death Ward:** the spell's 50% negative energy absorption is Untyped, not Enhancement, and the optional buff now gives it too and says so.
  - **Two Handed Fighting** (stance) says it also covers Hand and a Half weapons.
  - **Bard: Improved Inspire Excellence** is a new optional buff.
- **Counts in `/v1/version`:** `items` goes from 8738 to 8749, `augments` from 2251 to 2270 and `wiki_items` from 154 to 137.
- **Text and icons:** Banishing 117 gains a missing space, which 40 Legendary Duergarcraft weapons show. Null Blade, Khopesh of the Oozing Hunger, their Legendary versions, Legendary Martial Arts, Cantrip: Ray of Frost and two Deep Gnome abilities gain the icon they lacked. Maetrim renamed or merged about a thousand images, so an icon's file name is not a stable key.

No schema or response shape change.

## Level 30 Jidz-Tet'ka serve their own stances (2026-12-25)

WestonChan/ddo-data#177.

**What a consumer has to handle:**

- **Legendary and Perfected Jidz-Tet'ka link four new effects:** `kos-zik-the-air-change-legendary`, `riik-zik-the-fire-change-legendary`, `thok-zik-the-earth-change-legendary` and `sed-zik-the-water-change-legendary`. Their `name` ends in "(Legendary)"; their `verbose_name` stays the line the wiki's tooltips print, such as "Kos-zik, The Air-Change". The import had given these two bracers the weaker heroic stances.
- **The four existing stance effects do not change,** and now belong to the heroic and Epic bracers alone.

No schema or response shape change.

## The last eight crafting systems serve what their choices give (2026-12-24)

Part of WestonChan/ddo-data#70.

**What a consumer has to handle:**

- **107 choices that served no effect now serve one or two:** Green Steel, Dinosaur Bone, Dragontouched, Deck of Many Curses, Trace of Madness, Incredible Potential, Esoteric Table and Slave Lords. Most are named procs and guards, so `value` and `bonus_type` are null. The two Prowess curses serve Attack and Damage, the two breath curses Breath Weapon Spell Focus, Seeker +5 serves Seeker and both Tendon Slices their amount.
- **Six choices gain a line beside the ones they had:** the Fear and Blindness Immunity picks of Green Steel, Bronzescale (Deathblock), Curse of the Depths (Water Breathing), Curse of the Visionary (True Seeing) and Curse of Divine Fortune (Favored Weapon).
- **Unleash the Resistance serves one effect, Unleashed Resistance,** where it served Fire and Electric Resistance and Fire and Electric Absorption. It still grants the same four bonuses.
- **Nine raid weapons of Fire Over Morgrave gain Planar Searing,** the line they drop with, as Marro, the Bone of Demons already had. `/v1/items?q=planar searing` now finds all ten. The Esoteric Table takes the line off, but only the recipe's `note` says so yet, as text: the weapon keeps it whichever upgrade is picked.
- **39 new effects.** Minor, Lesser and Greater guards are 18 of them, one per printed name. Three are a version of a name we already had: their `name` ends in "(Dinosaur Bone)" or "(Dragontouched Armor)", and their `verbose_name` is what the game prints.
- **Two effects have a second name:** Immunity to Fear is also "Fear Immunity", and Underwater Action is also "Water Breathing". The choices print the second one, and `/v1/items?q=water breathing` now also finds the 33 listed items that carry Underwater Action, 35 in all with the Ring and the Brooch of Waterbreathing.
- **Twelve choices change their text or level:** the five Lesser guards whose text repeated the Minor one, Greater Regeneration (its text named Improved Regeneration), Icehorn (its text named Freezing Ice), Legendary Alchemical's "Fire I: Seeker + Legendary Magma Surge Guard" (its text left out "Legendary"), both Tendon Slices (6% chance, for as many seconds as the number), and Dismagicka and Feareater, which are also minimum level 28 and no longer 30.
- **32 choices still serve no effect.** The 18 "Aspect of X" picks of Green Steel are abilities with uses (WestonChan/ddo-data#166), and its four "NYI" picks stand for weapon choices the data does not hold (WestonChan/ddo-data#68). Shadowfang, Shadowhorn, four curses and the two Damage Guards have no enchantment name in any source. "No Augment" clears the pick, and "No Upgrade" leaves the weapon as it drops.

No schema or response shape change.

## Fifteen stat templates write their percent sign (2026-12-24)

**What a consumer has to handle:** Dodge, Universal Spell Lore, Sacred Ground Lore and the Acid, Chaos, Cold, Electric, Evil, Fire, Force, Good, Law, Light, Poison and Sonic Absorption stats say `+{1}%` in `description_template` where they said `{1}`. The descriptions served on items, augments and sets already had the sign and do not change.

No schema or response shape change.

## Storm's Harness and eight lore templates follow their screenshots (2026-12-24)

**What a consumer has to handle:**

- **Storm's Harness changes three lines.** "Shock" (1d6) is now "Shocking" (`shocking-legendary-green-steel`, 12d6). "Shocking Burst" is now `shocking-burst-legendary-green-steel`, whose damage grows with the critical multiplier. Quality Stunning goes from +5 to +3.
- **Eight effects write their percent sign in `description_template`:** Sonic, Creeping Dust, Frozen Depths, Silver Flame, Purifying Flame, Blighted and Thunderstorm Lore, and Spell Lore (weapon) say `+{1}%` where they said `{1}`. The descriptions served on items, augments and sets already had the sign and do not change.

No schema or response shape change.

## Thunder-Forged options and tiers serve what they give (2026-12-24)

Part of WestonChan/ddo-data#70.

**What a consumer has to handle:**

- **The recipe groups Tier 1, 2 and 3 now serve `effects`,** the first groups that do. They are what every option of the tier gives: Enhancement Bonus 10, 11 and 12 on weapons, Orb Bonus 10, 11 and 12 on the orb, and a bane of dragons at Tiers 1 and 2. Each line's equipment slot says which of the two it applies to; the banes apply to both, so each is listed twice. A finished weapon has all three tiers, and lines of one name and type do not add up: only the highest counts.
- **Blinding Fear serves its own enchantment** and no longer the Orb Bonus, which was the tier's.
- **18 options that served no effect now serve one,** and Dragon's Blessing and Dragon's Edge gain their procs beside their bonus. Twenty effects are new, two of them the banes.
- **Thunder-Forged Orb gains Orb Bonus 9.**
- **The six Shadowscale upgrades go from minimum level 26 to 28.**
- **Six options still serve no effect:** Acid, Fire, Ice and Lightning Storm are abilities with uses per rest, and the Green and Purple Augment Slot options add a socket.

No schema or response shape change.

## Legendary Green Steel choices serve the enchantments they give (2026-12-24)

Part of WestonChan/ddo-data#70.

**What a consumer has to handle:**

- **38 choices that served no effect now serve one line each:** the 18 weapon damage choices and the 20 aspects ("Legendary Ash"). `value` and `bonus_type` are null.
- **27 new effects.** Seventeen are a stronger version of a name we already had. Their `name` ends in "(Legendary Green Steel)" and their `verbose_name` is what the game prints: `flaming-legendary-green-steel` is "Flaming (Legendary Green Steel)", its line reads "Flaming", and it deals 12d6 where `flaming` deals 1d6. The other ten are aspects.
- **The vorpal choices' lines say 12d120, as the screenshots do.** The choices' own descriptions and raw `modifiers` still say 11d120 (WestonChan/ddo-data#68).
- **Ten of the names follow the pattern of the pictured ones,** and those effects carry a verification request.

No schema or response shape change.

## Legendary Alchemical amounts follow the wiki (2026-12-24)

Part of WestonChan/ddo-data#70.

**What a consumer has to handle:**

- **20 Legendary Alchemical choices change amounts:** spell power goes from 152 to 148, spell lore from 21 to 22, Fortification from 152 to 148, Physical and Magical Resistance Rating from 33 to 35, Spell Resistance from 38 to 40, Doubleshot from 13 to 8, Doublestrike from 13 to 15, and the six school focuses from 5 to 6. Their texts change with them. "Fire I: Devotion" also gains Positive Spell Lore 22. The wiki's numbers are typed, with no screenshot.
- **18 Legendary Alchemical choices no longer have an `effect_description`** (null). It said "No effects" or "???" beside the effects they serve. "Cold I: Fire Shield (Cold) + Ice Shards Guard" now says its Fire Shield is always on.
- **Unconsciousness Range is positive on all seven augments that grant it,** for example 128 and no longer -128.
- **Smaller corrections:** Clearwater Diamond goes from minimum level 4 to 1. The texts of heroic Freezing Gale (Will save), the heroic Cold Iron material, Woeful Salt and Woeful Strength of Purpose follow their sources.

## Enchanted Chocolates by Fabiano & Zelda loses its HTML entity (2026-12-24)

**What a consumer has to handle:**

- **One item is renamed.** Its name held `&amp;` letter for letter and now reads "Enchanted Chocolates by Fabiano & Zelda", as in the game. Its slug goes from `enchanted-chocolates-by-fabiano-amp-zelda` to `enchanted-chocolates-by-fabiano-zelda`, and the old address redirects. Its `wiki_url` changes with the name.

No schema or response shape change.

## Searches match words in any order, and items by the stats they give (2026-12-24)

This closes WestonChan/ddo-data#152.

**What a consumer has to handle:**

- **`q` is words, not a phrase, on every list.** A row matches when every typed word is somewhere in its text, in any order and also inside a longer word: "lore fire" finds what "fire lore" does. Case, punctuation and apostrophes are ignored ("titans grip" finds Titan's Grip), and a `+` before a digit stays with the number. A text with no letter or digit, such as "%", applies no search; it used to find nothing.
- **`/v1/items?q=` searches the words of the item's page:** its name, slot, category, type, material, sets and packs, and its enchantments with their numbers, their other names and the stats they give. "fire spell power" went from no item to 463. Stats that only a set's tiers or a slot's choices give are not searched; the `bonus` filter has switches for them. Slot, category and pack names no longer have to be typed whole.
- **`/v1/effects?q=`** also finds an effect whose words are split between its name, its aliases and the stats it grants. `matched_alias` is the first alias that holds every typed word, and null when the effect's own name does or no single alias does.
- **Order without `sort`:** an exact name, then names starting with the text, then the list's usual order. This now holds on every list, the choice lists of an item's slots included. On items and effects, those with every word in the name follow, then those where every word starts a word, then those with all the words on one line, then the rest. A `sort` still wins.
- **More than 20 different words is a 400,** `too many q words: 21; a search takes at most 20`.

`schema_version` goes from 53 to 54: `/v1/dump.sqlite` gains the table `item_search_lines`, one row per item with the words it is searched by. No response shape changes.

## Alchemical and Viktranium crafting choices serve the enchantments they give (2026-12-24)

Part of WestonChan/ddo-data#70.

**What a consumer has to handle:**

- **90 choices that served no effect now serve their lines, and 9 that missed some serve them all.** One upgrade option, "Adds Transform Kinetic Energy2" on Toven's Hammer, gains its line too. They appear wherever a choice is served: augment lists and details, crafting systems, and choices inside a slot.
- **Most of these lines are a name and a description.** `value` and `bonus_type` are null, as on items ("Fiery Detonation", "Undead Bane 7"). Until now no augment line had a null `value`.
- **23 new effects,** among them `enhancement-bonus`. Its line is "+6 Enhancement Bonus", with `value` 6 and type Enhancement, and it adds to no stat.
- **Flaming Blast VI and Shocking Blast VI** have an alias in the wiki's other spelling ("Flaming Blast 6"), which the choice's line prints.
- **Filters and carriers:** the linked effects list these choices as carriers, and `bonus` filters that look into crafting choices match more items.
- **Eight choices still serve no effect,** because no source prints an enchantment name for them: the Legendary Alchemical Byeshk, Cold Iron, Flametouched Iron and Mithral, Citrene of Greater Dragonmarks, Clearwater Diamond, Dolorous Shadows and Woeful Shadows. Each carries a verification request.

No schema or response shape change.

## A repeated parameter takes at most 100 values, and two 503s are documented (2026-12-23)

This closes WestonChan/ddo-data#142.

**What a consumer has to handle:**

- **More than 100 values for one repeatable parameter is a 400,** `too many {parameter} values: {count}; a repeated parameter takes at most 100`. Blank and repeated values count, each parameter is counted by itself, and `sort` is included. The document states the limit as `maxItems` on every repeatable parameter.
- **A 503 has two meanings, and `Retry-After` tells them apart.** Both have been live since 2026-12-23 and are now in the Introduction.
  - Without it, the query ran past its time limit and was stopped, as `error` says. Ask for less in one request; sending the same one again is likely to end the same way.
  - With it, the API was busy with other requests. The same request can succeed after that many seconds.

No schema or response shape change.

## Six current Crystal Cove items follow their own screenshots (2026-12-23)

This closes WestonChan/ddo-data#135. These items held their "(legacy)" twins' stats and upgrades.

**What a consumer has to handle:**

- **Epic Brawling Gloves (level 20) and (level 24):** Strength goes from 6 to 9 and from 7 to 11. Sneak Attack Bonus becomes Deception, 7 to hit and 11 damage at level 20, 9 and 13 at level 24. Both gain a green augment slot.
- **Epic Ornamented Dagger (level 20) and (level 24):** the enhancement bonus goes from 5 to 6 and from 6 to 7, Spellcasting Implement from 15 to 20 and from 18 to 24, Concentration from 15 to 17 and from 17 to 18, and Potency from 48 to 73 and from 72 to 84. Both lose Efficient Metamagic - Maximize II and gain an orange augment slot. Level 20 gains Spell Lore +8%; at level 24, Spell Lore +10% replaces Spell Lore VII.
- **Epic Cutthroat's Smallblade (level 24):** the enhancement bonus goes from 6 to 7, Doublestrike from 6 to 12, and Hide and Move Silently from 17 to 18. Bleeding 5 replaces Slicing and Bleed. It gains a red augment slot.
- **Epic Duelist's Leathers (level 24):** the enhancement bonus goes from 6 to 7, the armor bonus from 9 to 8, Balance from 15 to 18, Dodge from 8 to 11, and Accuracy from 3 to 17, now under its own name instead of Attack Bonus. It loses Epic Nimbleness, gains a blue augment slot, and its material is Spiritcraft Leather.
- **None of the six has a tier 2 or tier 3 upgrade any more.** Dusty Old Treasure of Crystal Cove goes from 244 to 232 recipes and from 30 to 24 items, and the six no longer match its item filter. Nine option sets that only these items used are gone, and their addresses answer 404.

The legacy versions keep their stats, upgrades and recipes. No schema or response shape change.

## Way of the Sun Soul, Repair Systems and Radiant Glory follow the wiki (2026-12-23)

This closes WestonChan/ddo-data#133.

**What a consumer has to handle:**

- **Way of the Sun Soul:** the three-piece attack and damage bonus while centered is an Artifact bonus, not Stacking. The modifier's `bonus_type` changes, and the "Centered Attack and Damage" description names the type. That line's own `bonus_type` and `value` stay null: an effect line cannot say that its bonus holds only while centered.
- **Repair Systems:** a new effect, `repair-systems`. The upgrade options of Gloves of Titan's Grip and Epic Ring of Master Artifice link it.
- **Radiant Glory:** now two effects, ranks 1 and 2 of the tier group "Radiant Glory". The existing one is renamed "Radiant Glory 2" (2 to 12 Light damage), on Brightgaze and Lantern Ring. Its search alias keeps `/v1/effects/radiant-glory` redirecting to it. `bonus=Radiant Glory` matches both effects through the group; `bonus=radiant-glory` matches only this one. "Radiant Glory 3" (3 to 18) is new, on the Lantern Ring's upgrade option. `verbose_name` is "Radiant Glory" on both, as the tooltips print it.

No schema or response shape change.

## A crafting choice serves its own item's recipe, or a reason (2026-12-23)

This is the data part of WestonChan/ddo-data#112. The schema goes from 52 to 53.

Items often share one set of choices, and a recipe used to link to the set. A choice therefore listed the recipes of every item sharing the set, or none. A recipe now links to one item's own choice.

**What a consumer has to handle:**

- **An option's `crafting[]` holds one item's recipes.** Item detail serves the recipes for that item only. Of the 591 choices that current items have in recipe groups with several recipes, 564 serve exactly one recipe and 27 serve a reason.
  - 300 choices that listed no recipe now list theirs: Nearly Finished 167, Mikrom Sum 69, Stormreaver Monument 36, Fountain of Necrotic Might 13, Suppressed Power 9, Zhentarim Attuned 6.
  - 128 Vaults of the Artificers choices drop from four or six recipes to their own, and 3 Crystal Cove choices from two to one.
- **New `no_recipe_reasons[]` on every option,** as `{ item: { id, slug, name }, no_recipe_reason }`. It is empty where a recipe is known, and an item's choice never has both. The 27 are the choices of the eight Legendary Artificer items and Titan Control Matrix.
- **New `upgrades_items[]` on recipes,** as `{ id, slug, name }`: on an option, the items this recipe makes the choice on; on the `recipes[]` of a crafting system or an augment slot type, every item the recipe upgrades.
- **A recipe's `set_options[]` lists the choices it makes.** 303 recipes that listed none now do.
- **New repeatable `item` filter** on `/v1/crafting-systems/{slug}/options`, `/v1/random-effects` and `/v1/socket-option-sets/{slug}`.
  - With `item`, options serve the same recipes and reasons as that item's detail. The first two routes list only the options that item carries; a set's page still lists every option of the set.
  - Without it, they serve every carrier's, each naming its items, so `crafting[]` is not one item's cost.
  - An unknown value is a 400, `unknown item "{value}"`, with no list of accepted values.
- **An option no longer serves `grants_slot`,** and `sort=grants_slot` on options is a 400. `grants_sockets` lists every slot an option adds. Recipes keep `grants_slot`.
- **A recipe group's only recipe,** when it makes no augment, still applies to every choice on every item with the group's socket.

**Items and recipes that change:**

- **Nearly Finished** goes from 179 to 183 recipes. The four heroic Artificer set recipes become eight, one per item, each costing the item, three plain ingots and 1 Lesser Cannith Power Cell.
- **The Eclipse Itself** offers one Nearly Finished upgrade that adds a purple and an orange slot, eight Almost There choices and seven Finishing Touch choices, each with its recipe and effects. It had one choice in each step.
- **Litany of the Dead** (heroic) carries Taint of Evil as its own effect. It is no longer a choice of the upgrade.

**In `/v1/dump.sqlite`:**

- `crafting_recipe_set_options` is gone. `crafting_recipe_upgrades`, `crafting_recipe_upgrade_options` and `item_option_no_recipe_reasons` replace it, and the view `crafting_lone_recipes` lists each recipe group's only recipe.
- `item_reachable_slot_types` counts a recipe's slot only for the items that recipe upgrades, 13,596 rows to 13,494. It drops 103 slots that items could not gain, and gains The Eclipse Itself's orange one.

## Lore, focus and rune arm lines on eleven items follow their screenshots (2026-12-23)

**What a consumer has to handle:**

- **Crystalline Scepter:** Fire Lore at level 14 goes from 13 to 14. Levels 23 and 24 gain Evocation Focus, a +2 Equipment bonus.
- **Shadowmail (Level 24):** Spell Lore goes from 4 to 6.
- **Echo of The Tome of Strahd:** Spell Lore V is an Insight bonus, not Equipment.
- **Garstone's Lenses:** Insightful Rune Arm Focus goes from 52 to 2.
- **Malleable Sceptre of Reconstruction:** Repair Lore goes from 2122 to 12.
- **Rune Arm of the Great Decay and Rune Arm of Nature's Wrath:** Acid Lore and Kinetic Lore go from 15 to 13, and Insightful Corrosion and Insightful Impulse from 52 to 43.
- **Legendary Rune Arm of the Great Decay and Legendary Rune Arm of Nature's Wrath:** Acid Lore and Kinetic Lore go from 22 to 23, Insightful Corrosion and Insightful Impulse from 76 to 78, and Rune Arm Focus from 6 to 11.
- **All four of those rune arms:** Rune Arm Charge Rate is an Enhancement bonus, not Equipment, and each gains its Rune Arm Imbue line (Acid IV, Force IV, Acid VI, Force VI). No item serves Rune Arm Charge Rate or Spell Lore V as an Equipment bonus any more.
- **Legendary Rune Arm of Nature's Wrath:** gains a yellow augment slot.

No schema or response shape change.

## Spell Focus II on four Wizard's Wards and two descriptions are corrected (2026-12-23)

**What a consumer has to handle:**

- Wizard's Ward (Level 18), (Level 23), (Level 24) and (Level 25) now serve Spell Focus II with an Equipment bonus of 2 instead of 50, matching their in-game tooltips.
- Wizard's Ward (Level 18)'s description now says "exquisite" instead of "incomparable", as its in-game screenshot does. The three epic Wards' screenshots say "incomparable", so theirs stay.
- Regalia of the Phoenix's description now says "all of his subsequent attempts at art" instead of "all his subsequent attempts at art", as its in-game screenshot does.

No schema or response shape change.

## Five values follow the items' screenshots (2026-12-23)

This closes WestonChan/ddo-data#132. The schema and the response shapes do not change.

- **Regalia of the Phoenix:** Fire Lore goes from 3 to 13.
- **Gloves of Titan's Grip:** the Titan's Grip clickie recharges 1 charge per day, not 3. Its `modifiers[]` amounts go from `[18, 3, 3]` to `[18, 3, 1]`.
- **Stormreaver's Napkin:** Spell Focus I goes from 25 to 1.
- **Stygian Wrath and Legendary Stygian Wrath:** the lore line reads "Insightful Negative Lore", not "Insightful Void Lore". The effect is still Void Lore, at 9% and 13%.
- **Sinister Chill:** the description says a Negative, Poison, or Cold spell, not a Negative or Cold spell. Four items carry it: both versions of Stygian Wrath and of Cuffs of the Forbidden.

## Spell Focus I on four items and two descriptions are corrected (2026-12-23)

**What a consumer has to handle:**

- Wizard's Ward (Level 16) and Wizard's Ward (Level 17) now serve Spell Focus I with an Equipment bonus of 1 instead of 25, matching their in-game tooltips.
- Both Wards' descriptions now say "exquisite" instead of "incomparable", as their in-game screenshots do.
- Magewright's Cloak and Magewright's Spectacles no longer serve Spell Focus I as an item effect. Their base tooltips have no Spell Focus line. In the game the +1 to all spell DCs comes from the two-piece Magewright's Expertise set that Nearly Finished adds; the data serves it as +1 Equipment Spell DCs on that slot's option.

No schema or response shape change.

## A bonus filter accepts names containing a colon (2026-12-22)

This closes WestonChan/ddo-data#131.

**What a consumer has to handle:**

- A `bonus` value is tried as a whole effect name, slug, alias or tier-group name before it is read as `Stat:Type`. The 11 effect names containing a colon and the alias `Reaper Enchantment: Power` now return 200 instead of 400, including `bonus=Feat: Mobility`.
- This applies to `/v1/items`, `/v1/augments`, `/v1/random-effects`, `/v1/crafting-systems/{slug}/options` and `/v1/crafting-systems/{slug}/augments`.
- Typed values such as `Strength:Enhancement` and `Constitution:Insightful` are unchanged when the whole value matches no name. Rejections still return 400 with `unknown bonus "<whole trimmed value>"` and nothing after the closing quote.

No schema or data change.

## Eleven items offer their crafting upgrade (2026-12-22)

This closes WestonChan/ddo-data#128. These items had a crafting slot with no options, or a slot of the wrong kind. The schema and the response shapes do not change.

- **Nine items' upgrade slots now serve one option each**, from nine new option sets:
  - **Suppressed Power:** Gloves of Titan's Grip (Reconstruction +84, Repair Lore V, Repair Systems) and Regalia of the Phoenix (Evocation Focus II, Fire Lore V).
  - **Armor upgrade (Mikrom Sum):** Embrace of the Spider Queen (Knight's Loyalty), Hide of the Goristro (Woodsman's Guile), Spider-spun Caparison (Way of the Sun Soul) and Spidersilk Robes (Battle Arcanist). Each armor joins only that set.
  - **Upgradeable Item (Stormreaver Monument):** Stormreaver's Napkin (Spell Penetration II).
  - **Zhentarim Attuned:** Lantern Ring (Radiance Lore VIII, Radiant Glory at 3 to 18, a Green slot) and Libram of Silver Magic (+11 Orb Bonus, Insightful Spell Lore II, Intelligence and Charisma +11, an Orange slot).
- **Resplendant Fury and Stygian Wrath (level 15) carry `crafting: nearly finished`, not `crafting: variant ability`.** Their Insightful Charisma, Intelligence and Wisdom +3 move from the item's `random_effects[]` to its `crafting_slots[]`, since the player chooses one.
- **One option set slug redirects for a year:** `crafting-variant-ability-resplendant-fury` to `crafting-nearly-finished-resplendant-fury`.
- **Two effects are described and not linked:** Repair Systems, which has no effect entry and no stated amount, and the upgraded Radiant Glory, whose effect entry holds the 2 to 12 of the base ring.
- **The five new options with effects serve `modifiers: []`.** Modifiers hold Maetrim's own rows and he has none for these upgrades, so read their stats from `effects[]`.
- **The options serve no cost yet.** Their recipes are linked by WestonChan/ddo-data#112.
- **Rahl's Might still offers no option.** The effect it rolled when it dropped decides its upgrade, which an option cannot express; that is left to WestonChan/ddo-data#72.

## A rejected bonus type echoes the whole bonus value (2026-12-22)

This closes WestonChan/ddo-data#95.

**What a consumer has to handle:**

- A `bonus=Strength:Nope` request still returns 400, but its error text changes from `unknown bonus type "Nope"` to `unknown bonus "Strength:Nope"`. The quoted value is trimmed, and nothing follows the closing quote.
- This applies to `/v1/items`, `/v1/augments`, `/v1/random-effects`, `/v1/crafting-systems/{slug}/options` and `/v1/crafting-systems/{slug}/augments`.

No schema or data change.

## A cost line says which items it accepts, and an item's slots come in three kinds (schema 52, 2026-12-06)

This closes WestonChan/ddo-data#105. A recipe cost and a vendor price are one kind of line, and a line can accept an ingredient, one named item, any of a named list of items, or any item matching a rule; a vendor price can also accept a currency. A crafting system's steps are recipe groups, each recipe serves its whole cost, and a crafted item names its making recipes or its own reason for having none. An item's slots are served by kind (augment sockets, crafting slots, random effects), each kind's choices come from a list route, and a slot offers only its own choices. Compared with `main` at `452925f69`, including its DDOBuilder import and Stormreaver corrections.

**What a consumer has to handle (v1 changed in place; the site has no users yet and moves in the same landing):**

### Cost lines and recipes

- **One cost line shape.** Every line of a crafting recipe's `cost` and an offer's `price` is `{ kind, name, id, slug, quantity }`.
  - `kind` is `ingredient`, `item`, `item_list`, `item_rule` or `vendor_currency`, and `id` and `slug` belong to that kind.
  - A crafting line adds `tier`.
  - Gone from crafting lines: `ingredient`, `ingredient_id`, `ingredient_slug`, `item`, `item_id`, `item_slug` and `from_step`. Gone from price lines: `ingredient`.
  - A label is `quantity` and `name` for every kind; a link is `kind` with `slug`. This holds wherever a recipe is served: the crafting system detail, an augment's `crafting[]`, and an option's `crafting[]`.
- **Steps are recipe groups, and a recipe serves its whole cost.**
  - On the crafting system detail, `steps[]` becomes `recipe_groups[]`, keeping `name`, `socket`, `consumed_outputs`, `is_random`, `effects` and `modifiers`. Its `costs` are gone.
  - A recipe's `step` becomes `recipe_group`, wherever a recipe is served.
  - `cost_from_step` is gone from every recipe. Each recipe's `cost` is its whole cost: its own lines first, then its group's lines for its tier, in the order served before.
  - On `/v1/augment-slot-types/{slug}`, `crafting_steps[]` becomes `recipe_groups[]`, with no costs. Its flat `system`, `system_id` and `system_slug` become one `crafting_system: { id, slug, name }`. A recipe's `set_options[]` likewise nest their set as `set: { id, slug, name }` in place of `set`, `set_id` and `set_slug`.
  - `/v1/version`'s `counts.crafting_steps` becomes `counts.crafting_recipe_groups` (240).
- **The vendor `cost` string is gone** from every source row on an item or augment, from an item's `vendors[]`, and from a vendor detail's items. `price` holds the lines: "1 Epic Ethereal Ingot" is `[{ "kind": "vendor_currency", "name": "Epic Ethereal Ingot", "quantity": 1, … }]`.
- **An option offers only its own recipes.**
  - An option's `crafting[]` used to list every recipe of its recipe group.
  - It now lists only the recipes linked to that option. With no link, it inherits the group's unlinked recipes only when exactly one exists.
  - 223 options serve no recipes now: 16,411 of 16,426 unlinked option–recipe pairs are removed, and 15 Fountain of Necrotic Might options keep their single price.
  - Linking each item's option to the one recipe that makes it is WestonChan/ddo-data#112.
- **`can_apply_to_any_item` is calculated for a system with items.** It is true exactly when one of the system's recipe or recipe-group cost lines accepts items by rule. Stone of Change now serves true, so six systems do: the five that state it, and Stone of Change. `has_item_input` and `has_item_output` are unchanged for all 53 systems.
- **17 ingredients are deleted,** with the redirects that led to them (809 redirect rows to 792), so their slugs and their older slugs answer 404:
  - `any-attuned-armor`, `any-attuned-item`, `any-attuned-jewelry`, `any-attuned-shield-or-orb`, `any-attuned-weapon`, `any-equipable-item`;
  - `dampened-item`;
  - `epic-demon-scale-armor-legendary-demon-scale-armor`, `epic-torc-of-prince-raiyum-de-ii-legendary-torc-of-prince-raiyum-de-ii`;
  - `legendary-weapon-of-the-golden-age`, `pre-update-12-ascension-chamber-item`;
  - `sealed-in-fire-weapon`, `sealed-in-gloom-item`, `sealed-in-mist-item`, `sealed-in-undeath-item`;
  - `trace-of-madness-item`, `update-23-epic-necropolis-item`.

  Ingredients go from 434 to 417. Three placeholders stay until WestonChan/ddo-data#83 names their items: Heroic base item, Epic item and Legendary base item (448 cost rows).
- **What replaced the 46 cost rows that named them** (each from a wiki read, cited on the system's file):
  - **27 are dropped.**
    - 26 named the item a slot's group upgrades in place, which the group's slot already says (Augmentation Altar 7, Fountain of Necrotic Might 2, Ritual Table 7, Trace of Madness 10).
    - The 27th is the Fountain of Necrotic Might's conversion recipe, which now grants the Black Abbot upgradeable-item slot instead.
  - **11 point at six item rules** on Stone of Change: Equipable Items, Attuned Items, Attuned Weapons, Attuned Armor, Attuned Shields or Orbs, Attuned Jewelry.
  - **Two Catalyst Crafting rows point at a two-item list each:** the Epic or Legendary Torc of Prince Raiyum-de II, and the Epic or Legendary Demon Scale Armor.
  - **Five Dampened rows** name their item.
  - **The Ritual Table's one recipe** for "any Weapon of the Undying Age" becomes 50 recipes, each naming its Legendary Golden Age item.
- **Recipes go from 3,694 to 3,759:**
  - the Ritual Table's 50 above;
  - 10 Dusty Old Treasure of Crystal Cove purchases (each starting item's initial buy, from its wiki page);
  - 6 Stone of Change combines (a Battered shield plus its plain shield makes the Enhanced shield).
- **Dampened's `item_count` goes from 4 to 5,** and `/v1/items?crafting_system=dampened` returns five items: Cacophonic Verge is new. Every other system's count, and every `has_items`, is unchanged.
- **The three Battered shields split by shape.** `battered-guardian-shield`, `battered-marketplace-shield` and `battered-phiarlan-shield` answer 404, with no redirect, since no single item replaces each. Six wiki items take their place: `battered-{guardian,marketplace,phiarlan}-shield-{round,angular}`. They keep their armor stats, damage reduction included.
- **Item counts:** `/v1/items?include_legacy=true` goes from 8,733 items to 8,738; the default non-legacy catalogue goes from 8,047 to 8,052 (the two wands and the shield split). Other existing items retain their data, apart from the response-shape and option-description changes described here.

### An item's slots

- **The item detail and `view=full` rows replace `augment_slots[]` with three arrays,** each keeping the item's `sort_order`. Gone from every slot: `family`, `variant`, `qualifier`, `slot_type_id`, `option_set_id` and `option_set_name`.
  - **`augment_sockets[]`:** the standard colours, Sun and Moon, as `{ sort_order, label, slot_type_slug }`.
  - **`crafting_slots[]`:** what a player modifies through a crafting system, as `{ sort_order, name, label, slot_type_slug, crafting_system: { id, slug, name } | null, option_set_slug | null, options[], not_crafting_reason }`.
    - `name` is the recipe group's name ("Tier 2"). It is null for a slot that mirrors another (Dinosaur Bone's artifact accessory slots) and for a legacy slot.
    - `crafting_system` is null, and `not_crafting_reason` set, only on legacy items' slots (the ToEE upgrades).
  - **`random_effects[]`:** effects rolled when the item drops, as `{ sort_order, label, slot_type_slug, option_set_slug, options[], not_crafting_reason }`. The reason says why the slot is no crafting choice (a roll on drop).
  - Across all 8,738 item details, 4,356 slots move to `crafting_slots` (3,184 on non-legacy items and 1,172 on legacy items), and 145 move to `random_effects`.
- **Every served slot type carries its kind.** Each `SocketResponse` gains `kind` (`augment_socket`, `crafting_slot` or `random_effect`) and `crafting_system: { id, slug, name } | null`. That covers:
  - `grants_sockets` on augments, options and recipes;
  - a recipe group's `socket`;
  - `/v1/augment-slot-types` rows and detail.

  `/v1/augment-slot-types` gains the sort key `kind`. Every one of its 265 types has a kind: 9 augment sockets, 202 crafting slots and 54 random effects.
- **A crafting slot offers only its own choices.**
  - Before, a slot also offered every option any recipe in its group could price. For example, Epic Blasting Chime's Vaults Tier 3 option reached 111 other items' slots.
  - The item list's filters follow the same rule. With crafting and random effects included, a Sonic Spell Lore search changes from 356 on main to 249: 108 items lose matches through foreign options, and the newly modelled Cacophonic Verge adds one.
  - Removing the foreign-option path itself adds no matches and has no effect with crafting off.
- **The per-item choices route,** `/v1/items/{slug}/sockets/{sort_order}/choices`, existed only on this branch and is not served. A slot's choices come from its kind's list route (below).

### Item list (`/v1/items`)

- **`matched` on every row:** null without `bonus` or `set`. Otherwise it is `{ effects, sets, set_tiers, augment_sockets, crafting_slots, random_effects }`, saying where the row matches.
  - Each slot entry is `{ sort_order, count, first }`.
  - `first` names the first matching choice in the picker's order, `{ kind: "augment", slug, name, matched }` or `{ kind: "option", option_set_slug, position, name, matched }`, where `matched` is that choice's evidence (below).
  - A slot's evidence is every choice that contributes to any requested bonus or set, even when `bonus_match=all`.
- **New `include_random_effects`** (default false). `include_crafting=true` no longer matches through random-effect slots:

  | Bonus | Crafting only | With random effects |
  |---|---:|---:|
  | Accuracy | 400 | 437 |
  | Strength | 865 | 879 |
  | Constitution | 981 | 995 |
  | Seeker | 414 | 420 |
- **Sets granted by a crafting option now match.** With crafting and random effects included, these Set searches grow from main to this build: Amaunator's Blessing 3 → 6, Battle Arcanist 3 → 5, Divine Blessing 2 → 5, Draconic Prophecy 4 → 7, Windlasher's Ferocity 8 → 11, Woodsman's Guile 3 → 5. Matching tier effects from such sets also count for Bonus when `include_set_bonuses=true`.

### Crafting systems

- **New `slot_order`** (`sequential` | `any`) on detail and list rows, and as a sort key. It says whether an item's slots from this system must be filled in the recipe groups' listed order: 10 `sequential` (Vaults of the Artificers' Tier 2 before Tier 3) and 43 `any`.
  - With no stated value, a system none of whose non-legacy items carries or can gain two of its slot-filling groups derives `any`. A stated value always wins.
  - The 18 others are stated from a wiki read, or from the maintainer's in-game answer where the wiki is silent.
- **Green Steel items:** "Tier 2 aspect (accessory)" moves to directly after "Tier 2 (accessory)", the game's order.
- **New `recipes[].items[]`:** the items each recipe makes, as `{ id, slug, name }`. A recipe's `augments[]` keeps its existing `{ id, slug, name, min_level }` fields. Recipe item outputs and the nested `crafting_system` and recipe-output `set` references share `EntityReference`, `{ id, slug, name }`; augment outputs extend it with `min_level`. The picker row's `option_set` remains `{ slug, name }`.

### Sources

- **An item's or augment's sources gain `recipes[]` and `no_recipe_reason`.**
  - A `crafting_system` source lists the recipes that make the item, each with its whole cost; other sources serve `[]`.
  - The build requires each non-legacy crafted item to have making recipes or its own recorded reason, never both. In this build all 1,855 crafted items are covered: 1,843 items with 1,849 links, and 12 reasons.
  - The reason is the item's own, `no_recipe_reason` on its `crafting_system` source, and it is null whenever `recipes[]` is not empty. A recipe and a reason never both apply.

### Data text

- **Three Vaults of the Artificers Tier 3 option descriptions** change from "Purple" to "Green", matching their grant and the loot page: Epic Blasting Chime, Epic Cloak of Flames, and the Epic Mournlode Breastplate set (4 items).

**What is added:**

- **`item_lists` and `item_rules`** on the crafting system detail and the vendor detail: the definitions its lines point at, each once.
  - A list is `{ id, slug, name, items: [{ id, slug, name }] }`.
  - A rule is `{ id, slug, name, requirement, alternatives: [{ conditions: [{ fact, values }] }], item_count }`.
    - An item matches when it meets every condition of any one alternative, and an alternative with no condition matches every item.
    - `fact` is `category`, `equipment_slot` or `item_type`.
    - `requirement` is a state the data cannot check ("Attuned").
    - `item_count` leaves out legacy items.
  - Lists and rules have no route of their own.
- **One list route per kind of slot,** each answering "what can go in this slot".
  - **What they share.**
    - Each takes the match filters: `bonus` (repeatable), `bonus_match`, `set` (repeatable), `set_match`, `include_set_bonuses`.
    - With a filter, a route returns only matching rows, each with `matched`; without one, `matched` is null.
    - Request the picker order with `sort=min_level&sort=name`; default list ordering remains the route's documented default.
  - **`/v1/augments`** gains bonus matching and `matched` on its rows. `slot` is repeatable (a union of fitting augments); a single `slot` keeps its membership. `sort=set` now uses linked served set names rather than raw set-bonus text, and `sort=slug` uses the slug. The existing set filter and the new bonus filter share the choice matcher.
  - **`GET /v1/crafting-systems/{slug}/options`** lists the options of the system's crafting slots.
    - Parameters: `slot` (repeatable), `option_set` (repeatable; slug, redirected slug or id), the match filters, and `q`, `limit`, `offset`, `sort`.
    - Rows: the option fields plus `option_set {slug, name}`, `slot`, `position` and `matched`, in `{options, total, limit, offset}`.
    - A picker reads one slot's options with `slot` and `option_set`. For example, Epic Blasting Chime's Vaults Tier 2 is `/v1/crafting-systems/vaults-of-the-artificers/options?slot=upgrade%3A%20tier%202%20(vaults%20of%20the%20artificers)&option_set=upgrade-tier-2-vaults-of-the-artificers-epic-blasting-chime`, which returns its one option.
  - **`GET /v1/crafting-systems/{slug}/augments`** lists the augments its slots take, mirror labels included. For example, Dinosaur Bone's artifact claw (accessory) takes 17. Rows use the same builder and match-evidence shape as `/v1/augments`.
  - **The two crafting routes' errors:**
    - 404 for an unknown system;
    - 308 for an id or old slug, keeping the nested path and query;
    - an empty page for a slot the system does not fill, or an option set it does not own;
    - 400 for an unknown key or value.
  - **`GET /v1/random-effects`** lists the options of rolled slots: 603 options in 75 populated option sets. Prismatic Cloak Blue (Level 26)'s set has 14. A set of another kind gives an empty page.
- **One match-evidence shape** on item rows, choice rows and an item slot's `first`: `{ effects, sets, set_tiers }`.
  - `effects` holds the positions of the choice's or item's own effects that meet `bonus`.
  - `sets` holds the item's member sets, or the choice's granted sets, that the `set` filter names.
  - `set_tiers` holds, with `include_set_bonuses`, the member or granted set tiers whose effects meet `bonus`.
  - `sets` contains `{ id, slug, name }` references, once per set, sorted by set name then slug. `set_tiers` contains `{ set_slug, tier, effects }`, once per set and tier, sorted by set name, slug and tier. A set answering both filters appears in both lists.
  - OpenAPI declares this once as `MatchEvidence`. `ItemMatch` extends it with the three slot arrays; choice rows and `first.matched` use it directly. The intermediate `matched.set` and `first.set_slug`/`set_name` are not served.
- **How an item's evidence relates to the routes.** An item's `matched.<kind>[].count` and `first` are the union of the choices that meet each requested bonus or set alone. The routes apply `bonus_match`/`set_match` and require both groups. For example, A Garbage Can Lid's blue socket shows 11 for Strength and Constitution under `all`: 7 per bonus alone, with the union being 11. The route with both under `all` lists 3. The API introduction states this.
- **Steps Obliss' 100 weapon offers have a price.** It is 2 of the Heroic Shining Reliquary Weapons and 10 Esoteric Relic, or 3 of the Legendary Shining Reliquary Weapons and 30 Legendary Esoteric Relic. The vendor's page says 20 and the Shining Reliquary Weaponry page 30; the later page is followed, and the vendor's file records the conflict. Steps' Lenses of Seein' Hidden Hand Secrets is free and has no price. Price rows go from 447 to 647.
- **Two wands, the first in the data:** Dampened Cacophonic Verge (The Claw of Vulkoor) and Cacophonic Verge (Dampened). A wand is a Weapon in the main hand with weapon type Wand and no dice, and its spell is a clicky. `/v1/weapon-types` lists Wand. Wiki-only items go from 146 on main to 154 (the two wands and six shaped Battered shields).
- **OpenAPI components.** `CostLine`, `ItemListDefinition` and `ItemRuleDefinition` describe the new cost references and definitions. `CraftingRecipe`, `CraftingRecipeGroupResponse` and `SocketCraftingRecipeGroup` replace the old step and augment-specific recipe shapes. The three item-slot components, `ItemMatch`, `MatchEvidence`, `MatchedSlot` and `MatchedSlotChoice` describe classification and evidence; `EntityReference` is shared by the named references above. `VendorPriceEntry`, `CraftingStepCost`, `CraftingStepEffect`, `CraftingStepResponse`, `SocketCraftingStep`, `AugmentsDetailResponseCraftingEntry` and the old `ItemsDetailResponseAugmentSlotsEntry*` components are removed. Cost-line `quantity` has a minimum of 1.

**Model ownership.** `slot_type_kinds` is the sole slot classification; `item_slot_kinds` applies it to item positions. Private choice paths in `items/slot_choices.rs`, route/choice agreement tests, fixture and authored-data reach tests, and HARD integrity checks keep readers in agreement. There is no slot-reader source-text lint: it could not enforce the ownership rule and was removed. Recipe-group-made augments remain choices; recipes do not add options from another item's set.

**What the comparisons showed.** Against a build of `main` at `452925f69`, `diff-db --by-slug` cannot serve the old schema through the new code, so the comparison used `--against-api` with main's own release binary and database. It compared 115 shared tables and 16,353 response addresses, reporting 31,146 table differences and 7,873 changed responses among the responses it could pair. Detail coverage was 13,510 paired, three removed, eight added and 2,798 pairing failures. Most table diagnostics come from the table/column renames changing nested recipe identities and from adding typed cost references; the remaining classes are the cited data changes, making-recipe links, slot-order statements and roll flags described above, plus their derived identities and counts.

The 2,798 failed details and three augment-list pages were checked directly. The baseline's cost and price lines have no `kind` (2,696 affected addresses); 105 enhancement-tree details contain repeated enhancement names that the name-based baseline index cannot distinguish. Direct comparison covered all of them, plus nine other enhancement-tree details: 2,810 routes in total. After explicit transforms for the documented response shapes, option-price narrowing, three cited descriptions and Green Steel's group order, 1,954 were equal and 856 contained the remaining intended data changes: placeholder replacements, recipe output links, purchases and combines, slot orders and their derived counts. No failed pairing was counted as equality, and no unexplained difference remained. The new choice routes, absent from main, were checked by schema validation and the route/choice agreement tests.

The landing rebase was also compared with the pre-rebase build at `007c7d120`, using `diff-db --by-slug` on the same schema: 124 tables and 16,453 responses, with 527 table differences and 178 changed responses; 16,301 details paired, four removed, 15 added and none failed. Every difference comes from main's DDOBuilder import, its wiki corrections, Rebellion's Tier 2 recipe and the two Stormreaver option-description fixes, including their derived counts and pagination changes. The landing preparation adds no other data or served change.

## Maetrim's Build 2.0.0.87 and its wiki review (2026-12-02)

This imports DDOBuilderV2 `dfd96c44` (Build 2.0.0.87) and settles it against the wiki (WestonChan/ddo-data#88). The schema does not change. Against the previous dataset there are 504 table differences and 168 response differences. Detail responses: 16,296 paired, 4 removed, 15 added, none failed.

**What a consumer has to handle:**
- **Three item slugs redirect.** `robe-of-shadow-level-32`, `cloak-of-night-level-32` and `wraps-of-endless-light-level-32` were Maetrim's older rows for three items. ddowiki now titles them Legendary Robe of Shadow (level 32), Legendary Cloak of Night (level 32) and Epic Wraps of Endless Light (level 32), and each plain title redirects to the prefixed page. His files now hold both rows, so the plain rows are dropped, as the Docent's was. Their slugs redirect for a year to `legendary-robe-of-shadow-level-32`, `legendary-cloak-of-night-level-32` and `epic-wraps-of-endless-light-level-32`.
- **One effect answers 404:** `insightful-shield-bashing-11`. Its only carrier, Legendary Buckler of the Oozing Hunger, now serves the Shield Bashing stat with an Insight bonus of 11, the line its screenshot shows.
- **Four wiki-only items now come from Maetrim's rows:** Legendary Cloak of Night (level 32), Legendary Robe of Shadow (level 32), and the Legendary Buckler and Legendary Great Crossbow of the Oozing Hunger. `/v1/version` `wiki_items` goes from 150 to 146.
  - Their icons, wiki URLs, provenance, weapon and armor stats and effect order follow his rows.
  - The wiki's screenshots correct his rows in four places:
    - the Robe's and the Cloaks' descriptions ("its wearer's", "This cloak");
    - the Robe's Nightshield line, at 5/5 charges recharging 5 a day;
    - the Buckler's shield bonus, 36;
    - the Buckler's damage, 6[1d6+6].
- **Item values:**
  - **Level-32 Night Revels weapons:**
    - base dice bonus +4 on Crystallized Eternity and +2 on Star of Endless Night;
    - Strength and Dexterity for attack and damage on Pick of Endless Light, Spectral Dagger and Spectral Throwing Dagger. Pick and Spectral Dagger add Dexterity to both `attack_abilities` and `damage_abilities`; Spectral Throwing Dagger adds Strength to its attack and Dexterity to its damage.
  - **Night Revels drop texts** read `The Night Revels, Turn in <item> and <ingredients> at Joe Candymaker`, from each page's Location row. That covers Crystallized Eternity, Pick of Endless Light, Spectral Dagger, Spectral Throwing Dagger and Star of Endless Night (level 32), and Legendary Cloak of Night, Docent of Shadow and Robe of Shadow (level 32).
  - **Legendary Docent of Shadow (level 32)** is a Night Revels event reward only. Its chest drop in The Snitch is gone: it came from reading "The Snitch and the Lich" in an ingredient's text.
  - **Black Satin Waist** loses its fixed +1 Quality Wisdom and Charisma. They remain options of its Nearly Finished socket.
  - **Blood-Stained Doctor's Gloves:** the description's spelling.
- **Characters:**
  - **Artificer:** Adamantine, Byeshk, Cold Iron and Silver Weapons leave its spell list, and Morphic Weapons (level 2) and Transmuted Weapons (level 3) join it (Update 81.4). The four old spells are still served, under no class.
  - **Blightcaster and Druid** gain Morphic Fangs (3) and Transmuted Fangs (4).
  - **Costs 2 → 1:** Kensei: Reed In The Wind, and Radiant Servant: Divine Cleansing on both the Cleric and the Paladin tree.
  - **Season's Herald:** Creeping Cold, Call Lightning, Salt Ray and Word of Balance no longer require the enhancement before them. Produce Flame, Creeping Cold, Call Lightning and Salt Ray lose their `arrows`.
  - **Renegade Mastermaker Core 5** adds Curative Admixture: Heal to the Artificer spell list (`SpellListAddition`, amounts 6/50/20) instead of granting it (`GrantSpell`, 6/30/-1).
  - **Requirements:** the Human and Purple Dragon Knight sniper fighting-style selections require the stance "Ranged Combat" (was "Ranged"). Two Handed Specialty's Hand and a Half requirement is `GroupMember` (was `WeaponGroup`).
  - **Enhanced Living Shadow's** description: 15% uncapped Dodge.
  - **Tsunami's** bludgeoning damage row reads `spell_power` Force (was Bludgeon).
- **Sets and augments:**
  - **Arcane Barrier's** three-piece +30 Magical Resistance Rating Cap is an Artifact bonus, not Stacking. The augment's description says so too.
  - **26 sets' raw `tiers[].modifiers`** change `effect_type`, with `targets` going from null to `["All"]`:
    - `UniversalSpellPower` → `SpellPower`
    - `UniversalSpellLore` → `SpellLore`
    - `UniversalSpellCriticalDamage` → `SpellCriticalDamage`

    Their tier effects, lines and bonuses do not change. The sets:
    - Adherent of the Mists Set (Heroic and Legendary)
    - Beacon of Magic Set (Heroic and Legendary)
    - Cooking By the Book and Legendary Cooking By the Book
    - Deacon of the Auricular Sacrarium
    - Defender of Tanaroa
    - Delight of the Devourer and its Legendary
    - Elder's Knowledge, with its Epic and Legendary
    - Eminence of Autumn
    - Esoteric Initiate and its Legendary
    - Feeds Off Madness
    - Profane Experiment and its Legendary
    - The Shadow's Emptiness and its Legendary
    - Touch of Power
    - Vol's Influence and its Legendary
    - Wrath of Sora Kell and its Legendary
  - **Ten Insightful spell-power augments** gain the `crafting: cannith ring extra` slot: Combustion, Corrosion, Devotion, Glaciation, Impulse, Magnetism, Nullification, Radiance, Reconstruction and Resonance.

**What is added:**
- **Seven Night Revels items:**
  - Legendary Cloak of Night, Legendary Docent of Shadow and Legendary Robe of Shadow (level 36);
  - Legendary Spectre Deflector (level 32 and 36);
  - Epic Wraps of Endless Light (level 32);
  - Legendary Wraps of Endless Light (level 36).

  All seven are event rewards, with the drop text above. The Robe and Docent carry the Nightshield line at caster level 14 with 5/5 charges. The Spectre Deflectors carry Protection from Evil +6 and +7, and Ghostbane 6 and 7.
- **Ruby of Impulse:** a red, orange or purple augment, Force Spell Power from 38 to 166. It serves 139, the level-28 value.
- **Three effects:** Ghostbane 7 and Undead Bane 7 (no home bonus type, like tier 6), and Protection from Evil +7.
- **Four spells:** Morphic Weapons, Morphic Fangs, Transmuted Weapons and Transmuted Fangs. They have descriptions and no modifiers.
- **Kensei: Weapon Variations**, with Blunted Edges, Precision Thrusts and Serrated Blades: Bludgeon, Pierce and Slash DR bypass.
- **Six icons** and **three redirect rows**.

**Held for later:**
- Twelve more Night Revels rows filed under The Snitch: WestonChan/ddo-data#115.
- The valueless Shield Bashing on the other seven Oozing Hunger shields, and the review's other follow-ups: WestonChan/ddo-data#114.
- The plain and Epic Wraps rows at levels 20 to 28, noted on WestonChan/ddo-data#80 (families).

## Batch detail lists (2026-11-30)

`/v1/items`, `/v1/effects` and `/v1/sets` accept repeated `slug` parameters matching any current slug, redirected slug or numeric id. Unknown values contribute no row; an all-unknown selection returns an empty page. Blank values apply no filter, other filters still intersect the selection, and rows retain the list's sort order.

All three lists accept `view=full`, returning the same records as their detail endpoints, with a default and maximum page size of 50. The default `view=summary` retains the existing compact response. Effects also accept `items_limit`, `items_offset`, `augments_limit`, `augments_offset`, `set_tiers_limit`, `set_tiers_offset` and `include_legacy`, with the same meaning on every full row as on detail; summary rows ignore them. Carrier limits default to 100 and clamp to 0–10000; offsets default to 0 and clamp to nonnegative values; `include_legacy` defaults to false.

Effect detail previously clamped a carrier limit of zero to one. Both detail and full lists now return no carrier rows for zero, preserving carrier totals for hover cards.

## The crafting system filter finds items a system makes or upgrades (schema 51, 2026-11-26)

This closes WestonChan/ddo-data#96. Item sources and packs do not change: an item a system upgrades gains no crafting source and no pack from it.

**What a consumer has to handle:**
- **`/v1/items?crafting_system=` matches more items.** It matched only what a system makes; it now also matches an item carrying a slot one of the system's steps fills (`nearly-finished` matched no item and now matches 63, the items whose Nearly Finished slot its steps fill). An ingredient the system consumes does not match. `crafting_system_match=all` combines the two, so an item one system makes and another upgrades matches both. The `crafting_system` sort key and every system's `item_count` read the same relation, so the count still equals the filter's total, legacy items left out. The systems with no item fall from 22 to 7.
- **Seven systems answer 400 as item-filter values:** `deck-of-many-curses`, `reaper-forge`, `trapmaking`, `thieves-tools-construction`, `soulforge`, `handwraps-to-collar-conversion` and `rune-arm-reset`, which reach no non-legacy item. The 400 lists the 46 accepted systems. A numeric id, a redirected slug or `include_legacy=true` does not admit them. `/v1/augments?crafting_system=` still accepts every system.
- **Five shared socket labels are split by crafting system.** Maetrim's data gives each of them to several systems; ours gives each system its own type, and a slot type is now filled by one crafting step only. `crafting: attuned by heroism: tier 1` and `tier 2` become one type each for Dragonscale, Mikrom Sum and Stormreaver; `upgrade: tier 2` one each for Crystal Cove, Vaults of the Artificers and ToEE; `upgrade: tier 3` one each for Crystal Cove and Vaults of the Artificers; `crafting: upgradeable item` sockets move to the existing Stormreaver, Black Abbot and ToEE types. That moves 974 sockets on 756 items, legacy items included. The five retired types' slugs (`crafting-attuned-by-heroism-tier-1`, `crafting-attuned-by-heroism-tier-2`, `crafting-upgradeable-item`, `upgrade-tier-2`, `upgrade-tier-3`) answer 404, as do the two redirects that led to the last two (`crafting-upgradeable-tier-2`, `crafting-upgradeable-tier-3`), since no single type replaces them; their labels are no longer accepted `socket` values. Stormreaver Monument and Fountain of Necrotic Might each fold their Upgradeable Item step into their named step, keeping its recipes and costs.
- **Option sets on those sockets are renamed.** The 307 sets on the split labels take their new type into their slug, and three that crossed systems split in two, so they become 310 (524 sets in all). Every old slug redirects, a split set's to the copy that keeps its name.

**What is added:**
- **`/v1/crafting-systems?has_items=true`** lists the 46 systems the item filter accepts, and is the `x-vocabulary` route of the item list's `crafting_system` parameter. The unfiltered route still lists all 53.
- **Four booleans on every crafting system row and detail,** each also a sort key: `has_items` (reaches a non-legacy item), `has_item_input` (takes an item in), `has_item_output` (makes or returns an item) and `can_apply_to_any_item` (works on any item of a kind rather than named ones). The last three are calculated from recipes and items for the 46 systems that have them, and stated in the data files for the seven that do not. `has_item_input` also counts an ingredient that stands for equipment handed in ("Heroic base item", "Any Attuned Weapon"), so Epic, Legendary and Nebula Fragment Crafting, Dampened and Stone of Change take an item in. `can_apply_to_any_item` is false on every system with items for now, Stone of Change included, until a cost line can say it accepts any item of a kind (WestonChan/ddo-data#105). The OpenAPI document describes all four.

## Every list filter rejects an unknown value (2026-11-16)

This closes WestonChan/ddo-data#92. No data file or schema changes, and no response for an accepted value changes unless the value is blank or padded.

**What a consumer has to handle:**
- **Nine filters answered 200 with an empty page for a value outside their vocabulary and now answer 400:** `/v1/items` `pack`; `/v1/augments` `crafting_system`, `slot` and `family`; `/v1/socket-option-sets` `slot`; `/v1/feats` `group` and `acquire`; `/v1/spells` `school` and `class`. A client that sent a stale or mistyped value and showed no results now receives an error.
- **`pack` takes the exact name** `/v1/adventure-packs` serves, capitals included, as it matched before; a name in other capitals was an empty page and is now a 400.
- **A blank value applies no filter, and surrounding whitespace is trimmed, on every vocabulary filter**, as the repeated `/v1/items` filters already did. `/v1/augments` `slot=` and `family=`, `/v1/socket-option-sets` `slot=`, `/v1/feats` `group=` and `acquire=`, and `/v1/spells` `school=` and `class=` answered an empty page and now answer the unfiltered one. `/v1/items` `view=`, `/v1/feats` `source=` and `/v1/effects` `kind=` answered 400 and now answer as if the parameter were absent. `/v1/augments?slot=%20red` answered an empty page and now answers what `slot=red` does.

**What is added:**
- **The 400 lists the accepted values** in one form on all 24 vocabulary filters: `unknown view "everything"; accepted values: full, summary`. Nine filters that already answered 400 gain the list: `/v1/items` `slot`, `category`, `set`, `quest`, `quest_chain`, `saga` and `view`; `/v1/feats` `source`; `/v1/effects` `kind`. Every message still begins `unknown {parameter} "{value}"`, and quotes the value as it was sent, trimmed: `/v1/items?socket=Made-Up` answered `unknown socket "made-up"` and now answers `unknown socket "Made-Up"`. `bonus` is unchanged: it resolves a name and answers `unknown bonus "{value}"` with no list.
- **`/v1/augments?crafting_system=`** takes a numeric id or a redirected slug as well as the current slug, as `/v1/items` does.
- **`x-vocabulary`** on each of those parameters in `/v1/openapi.json`: the vocabulary's `name`, and where a list route serves the values, its `route`, `rows_key` and `value_key`.

## Item list filters for abilities, material, sockets and crafting system (2026-11-15)

This closes WestonChan/ddo-data#86 and WestonChan/ddo-data#25. No data file changes; the database gains the `item_weapon_abilities` view over the stored modifier text.

**What a consumer has to handle:**
- **Item detail.** `weapon.attack_modifier` and `weapon.damage_modifier` (one comma-joined string each) are gone. `weapon.attack_abilities` and `weapon.damage_abilities` are lists in game order (Strength, Dexterity, Constitution, Intelligence, Wisdom, Charisma), never null and empty where the weapon states none (Rune Arm of the Great Decay serves `[]` for both): Legendary Rapier of the Oozing Hunger serves `["Strength", "Dexterity"]` for both. 3,631 current items state an attack ability and 3,386 a damage ability; 141 weapons state more than one attack ability.

**What is added:**
- **`/v1/items` parameters** `attack_ability`, `damage_ability`, `material`, `socket` and `crafting_system`, each repeatable. `attack_ability_match`, `damage_ability_match`, `socket_match` and `crafting_system_match` take `all`; `material_match` is a 400, since an item has one material. A value outside the parameter's vocabulary is a 400 that lists the accepted values. `socket` is case-insensitive, and `crafting_system` takes a slug, a redirected slug or a numeric id.
- **`/v1/weapon-abilities`** (the six abilities, each row with its `attack_item_count` and `damage_item_count`) and **`/v1/item-materials`** (42 materials, each row with its `item_count`).
- **`item_count`** on every `/v1/augment-slot-types` row (259) and on `/v1/crafting-systems` rows and detail (53). Counts are whole-catalogue and leave out legacy items, so a value used only by legacy items serves 0.

**Not in this change:** binding. Items hold none; WestonChan/ddo-data#89 reads it from the wiki and adds the filter.

## Redirects last one year (2026-11-15)

This closes WestonChan/ddo-data#65. A redirect row answers for one year, where it answered for 30 days; `check-redirects`, `prune-redirects` and the OpenAPI description follow the one definition. `data/redirects.toml` holds redirects only. Retirement records are gone: a deleted entity's slug answers 404 with no row, and the deploy's slug check now fails only when an entity kept its name but is served under a new slug with no redirect.

## Crafting systems, steps, shared ingredients and socket sets (2026-11-15)

This closes WestonChan/ddo-data#66. The schema goes from 48 to 50. The API serves 53 crafting systems (43 before), 3,693 recipes (2,956), 434 ingredients (731), 242 steps, 97 stations, 89 unlocks, 521 socket option sets and 1,854 crafted-item sources (1,074).

Against `main` before it, `diff-db` counts 39,450 table differences. Compared API to API, with main's binary serving main's build, 8,800 of 15,539 responses differ; 33 routes go (30 items that became legacy and leave the default list, 3 systems) and 13 arrive (the new systems). The tool could not pair 479 routes whose entity names repeat within a kind; those were compared directly, and their differences fall in the classes below. The 105 enhancement trees are unchanged.

**What a consumer has to handle:**
- **Ingredient slugs.** An ingredient is one shared entity with a slug from its name (`mechanical-trap-parts`), not one per system (`trapmaking-mechanical-trap-parts-any`). 455 old slugs redirect; 276 now answer 404.
- **Cost lines.** A line names an `ingredient` or an `item`, never both, so `ingredient` is null on the 678 lines that are items (a Catalyst Crafting recipe's The Blood Stone). Each line gains `from_step`, `ingredient_id`, `ingredient_slug`, `item`, `item_id` and `item_slug`. A recipe's served cost is its step's lines plus its own, the step's lines first.
- **A cost line's `tier` is the ingredient's tier**, not the recipe's grade: 347 lines on 329 recipes change, mostly to `any` (Desert Sand Crystal on 68 lines, Commendation of Valor on 84). The recipe's grade is the recipe's own `tier`.
- **A system's `npc`** is derived from its first station, as the station's name and place. It changes on 39 of the 40 systems that existed before: Incredible Potential reads "Altar of Subjugation, The Shroud raid, part 3: The Challenge of the Waxing Moons".
- **Socket labels.** 264 become 259. Four old slugs redirect (`crafting-primary-upgrade` to `crafting-upgradeable-primary-augment`, `crafting-secondary-upgrade`, and `crafting-upgradeable-tier-2` and `-tier-3` to `upgrade-tier-2` and `-tier-3`). `crafting-against-the-slave-lords-set-bonus` answers 404.

**Systems, recipes and costs:**
- **Systems.** Thirteen are added: Dusty Old Treasure of Crystal Cove, Essence Crafting, Eveningstar Challenge Crafting, Eveningstar Commendations, Handwraps to Collar Conversion, the three Restored armor systems (Dragoncraft, Elfcraft, Giantcraft), Rune Arm Reset, Thieves' Tools Construction, Treasure of Crystal Cove Hat Upgrades, Vaults of the Artificers and Weaponry of the Golden Age. Dragoncraft, Elfcraft and Giantcraft Armor are removed, and their 30 armors become legacy. Dragonscale Armor gains Ruins of Gianthold as its pack and Trace of Madness gains Reign of Madness; Epic and Legendary Crafting carry no pack.
- **System detail** gains `stations` (97 stations over 122 links), `steps` (242, with 331 step cost lines) and `unlocks` (89). An unlock states a requirement a source gives. Catalyst Crafting and Sealed Altar have no level unlock: the wiki's "Level 11+" is a navigation heading.
- **Recipes** gain `step`, `consumed_outputs`, `cost_from_step`, `grants_sockets`, `set_options`, `unlocks` and `yields_ingredient` with its id and slug; five recipes yield an ingredient. By system, option and tier, 758 recipes are new (Vaults of the Artificers 364, Dusty Old Treasure 234, Weaponry of the Golden Age 100, Eveningstar Challenge Crafting 27) and 21 are gone (the three removed systems 15, Dragonscale Armor 3, Dampened 2, Epic Crafting 1). Dampened keeps its six heroic recipes; its Epic and Legendary upgrades are Epic Crafting's and Legendary Crafting's.
- **Costs that changed.** Of the 2,781 recipes on both sides, 2,165 cost the same. 72 Green Steel Tier 3 recipes charge 2 Shavarath High Energy Cells where they charged 1, as Tier 1 and Tier 2 already did. Four Nearly Finished recipes gain a Lesser Cannith Power Cell. 412 lines name the item of the same name instead of an ingredient; 80 read "Magefire Cannon Core" for "Magefire Cannon Cores" and 67 "Thread of Fate" for "Threads of Fate", each now one ingredient. A recipe's lines can also change order, since its step's lines are served first.
- **Ingredients.** The Heroic and Legendary Abyssal and Deep Catalysts are told apart by `variant`. Mark of Rhesh Turakbar is one ingredient. Per-system ingredient lists and `ingredient_count` change on 39 systems, since a list now holds what the system's recipes and steps use (Catalyst Crafting lists 8, not 90). Stolen Jasper is not served until the Barter Box chunk under WestonChan/ddo-data#72.
- **Served text.** Unlock text (37 rows), station link notes (31), label reasons (9), station places (6) and ingredient sources (668) state what the game or wiki says; how each was read moved into citations, which the API does not serve.
- **Augments.** Every augment gains `grants_sockets`. The crafting entries of 1,466 augments gain the recipe and cost-line keys above.

**Items and sockets:**
- **Crafted-item sources.** 826 are added and 46 removed; the detail arrays change on 747 items. The 140 Vaults of the Artificers items move from challenge rewards (160 to 20) to their crafting system. Treasure of Crystal Cove's event rewards go from 245 to 158, as the items crafted there are sourced to its crafting systems. The 30 Dragonscale and 15 Restored armors gain Ruins of Gianthold in `/v1/items` and its pack filter. 478 crafted items still have no pack; that is WestonChan/ddo-data#83, and no per-item pack is stored.
- **Craft-only items lose drop sources.** 11 pack drops and 8 quest drops go: the five Epic Red armors lose Vault of Night and become Epic Crafting outputs, and the Dragontouched armors leave Stealer of Souls, which now has no recorded loot (its ingredient loot is WestonChan/ddo-data#83). Their drop-location corrections name the crafting system.
- **Legacy items.** 30 items become legacy, which lowers the carrier counts of 42 effects (acid spell power 329 to 324).
- **Socket option sets.** `/v1/socket-option-sets` and `/v1/socket-option-sets/{slug}` serve 521 sets. Every served socket gains `option_set_id`, `option_set_slug` and `option_set_name` (1,059 items carry a set), and socket options gain `crafting` and `grants_sockets` (453 items). An option's modifiers are stored once per set, so `modifiers` goes from 17,598 to 15,033.
- **Socket changes.** 25 items change sockets. The 21 Slave Lords named items use the crafted set-bonus socket for their grade, with the same choices and recipes as crafted items; Legendary Executioner's Docent, Helm and Platemail move to the Legendary set bonus. Circle of Malevolence's two sockets use `crafting: upgradeable - primary augment` and `- secondary augment`. 60 labels serve a `not_crafting_reason`; the four Dinosaur Bone artifact accessory labels say their ordinary accessory step supplies the same recipes.
- **`/v1/version`** counts gain `crafting_steps`, `crafting_stations`, `socket_option_sets` and `socket_option_effects` and lose `item_augment_slot_option_effects`. Redirects go from 42 to 501. The OpenAPI examples are refreshed.

The rest is in the dump only: 13 tables added and 5 removed (`retired_slugs` and the four `item_augment_slot_option*` tables); `crafting_ingredients.system_id` and `sort_order`, `crafting_recipes.slot_id` and `crafting_systems.npc` removed; `augment_slot_types.not_crafting_reason`, `crafting_recipe_ingredients.item_id`, `crafting_recipes.step_id` and `yields_ingredient_id`, and `item_augment_slots.option_set_id` added; 147 corrections added and 43 removed as socket-option corrections move to their sets; 2,487 citations added.

## Wiki-read corrections and review fixes (2026-11-02)

These follow the 2026-10-31 entry and close WestonChan/ddo-data#46. Against main before #46 there are 7,126 table differences and 13,865 response differences. Every detail response pairs: 11,099 paired, 4,431 added (the new grouping and alias addresses), none removed or failed. Effect links on items, augments, set tiers, feats and socket options gain an `alias` column, and effects gain `stat_set_verdict`, `stat_set_reason` and `omits_bonus_type`.

- **Repair Amplification** is Enhancement, the type its screenshots show, so its 34 lines lose the Competence word they never had in game, and the stat's home type is Enhancement.
- **Spellsight:** 42 Spellcraft lines whose screenshots read "Spellsight" select that alias. Four items whose screenshots read "Spellcraft" keep it.
- **Riposte and Parrying:** Legendary Sapphire of Riposte and the Parrying augment show one numeric line each (Riposte +6, Parrying +7), not separate armor-class and saving-throw lines.
- **Epic Duelist's Leathers** (level 20, current) matches its screenshot. The legacy version keeps its values, with a verification request about its Maximum Dexterity Bonus. Epic Inferno Bracers carry a verification request about the "Superior Fire Resistance" title on an old screenshot.
- **Vulkoor's Might** Epic and Legendary two-piece tiers split "Attack and Damage" into two Artifact +3 lines, as the base set already does. Their Seeker line stays one line until Seeker has its two stats. Draconic Ferocity's two-piece prose reads "Hit and Damage", as the wiki does.
- **Improved Deception** is Competence on Heroic, Epic and Legendary Collapsible Shortbow and Legendary Amethyst Loupe, per their screenshots.
- **Feat bonus titles** render through the line-word rule, so 504 titles on 307 feats lose a leading "Feat" or "Enhancement". Past Life: Ranger and Abyssal Resistance keep their selected wording, "Fire, Cold, Electric, Acid and Sonic Resistance +N", instead of "Elemental Resistance +N".
- **Descriptions** lose the space before a closing parenthesis: Healing Amplification (200 lines), Crown of Summer (power) (7), Blood, Rock Shattering, and Repair Amplification's template.
- **Insight lines:** Levik's Defender, Protector's Heart and Troubleshooter keep their separate Insight armor-class and saving-throw lines, with the type shown (maintainer, 2026-11-01).

The rest changes only the build and the import, not what is served:
- a socket removal correction;
- an alias correction to null, which restores the canonical name;
- one correction recording path for the writer and the post-pass;
- aliases written as their families are created;
- modifiers that keep their effect reference through member removals (Celerity, and Wild Shape: Fire and Water Elemental, in the upstream build);
- persistent conflicts for stale, ambiguous and held corrections, with all-or-none twins (see `docs/update-from-maetrim.md`);
- `upstream-parity`, which now compares aliases and modifiers;
- `diff-db`, which now compares across a schema change.

## Effect groupings and tooltip wording (2026-10-31)

A fully modelled multi-stat upstream Effect now uses one effect link on set tiers, augments, feats and socket options. Legendary Hruit's Influence's three-piece tier has four lines, including its four +30 Artifact spell powers; Anger of the Avalanche uses Power of the Frozen Thunderstorm. Individual-stat filters and resolved bonuses still expand every member. Wiki-backed `lines` corrections preserve separate tooltip lines or join separate upstream links. The old set-tier collapse and ambiguous-group fallback are removed; unresolved duplicate groupings now fail the build.

Verified wrapper merges retain their source titles through aliases. Tactics resolves to Combat Mastery; Potency, Radiance, Nullification, Void Lore and the skill groups are their canonical stat sets. Roman ladder steps stay distinct under #57. Alias routes preserve old effect addresses, effect-name filters resolve aliases consistently, and effect search reports `matched_alias`. Search-only aliases add vocabulary without changing a line. Descriptions come from the canonical effect.

Accuracy and Attack Bonus share the Accuracy stat, with the Attack Bonus source title retained as an alias. Elemental Resistance grants its five resistance stats; the three owners of the former five-element group keep their titles through its alias. Save stat names stay canonical while their line templates follow the tooltip. Verified armor, skill, amplification and rank wording is reflected in the effects and their aliases. Enhancement, Equipment and Feat are unnamed on ordinary lines; the typed stat rules control the additional unnamed types. Percentage lines retain their units, including Maximum Hit Points, and repeated type-prefix words are rejected by a HARD check.

The closing multi-slot change groups Dark Hunter's two +1 bonuses into Deception with slots 1/1, preserving both bonuses. Twelve confirmed uniform-type amplification tiers use Positive, Negative, and Repair Amplification; Lifeblood of the Undead Prince remains distinct with its three fixed types. The two pending +10 amplification prose tiers become typed group links. Eminence of Summer's six- and seven-piece lines stay unchanged through explicit cited merges. Both Melancholic Converter augments keep their three current lines while mixed-type splits wait for #72; live exceptions fail if an owner disappears or no longer needs the exception.

Relative to the multi-slot commit, closing the amplification pairs changes fourteen tier line arrays and no other owner's lines: 34,824 rendered lines become 34,800. All 31,311 existing resolved bonuses remain; Night Revels' Gifts and Snowpeak's Gifts each add their three previously prose-only +10 Stacking amplification bonuses, for 31,317 total. The retired prose slug redirects to the group. These fourteen tiers are not crafting-owned.

Game-bug and verification notes remain on the affected lines or at detail level, as described below. Reader questions and crafting mechanisms deferred to #72 remain visible in their records and the implementation handoff; no unresolved tooltip contradiction is covered by a new golden allowance.

## Game-bug and verification notes (schema 43, 2026-10-23)

Effect lines and item, augment, set, feat and effect details add `notes`, one shape for game-bug records and open verification requests. Each note carries `kind`, `field`, `qualifier`, `text`, `intended`, `assumed`, `in_game` and `recorded`. Game-bug notes precede unverified notes, then sort by field and qualifier.

A note appears on every affected line. Whole-entity questions, field notes without a line, and removed bonuses appear at the detail's top level. Plague Wolf's Charisma line explains its observed -4 penalty; its top-level note explains the absent Intelligence penalty. Source evidence remains internal. Existing values and response fields retain their meanings.

## Slug addressing (schema 38, 2026-10-18)

The first of three steps that make slugs the only public identifier (chunk 3 is [ddo-data#20](https://github.com/WestonChan/ddo-data/issues/20)). This step only adds; every existing field and numeric path still works.

- Every detail route takes the entity's slug: `/v1/items/legendary-bracers-of-the-demons-consort`, `/v1/effects/combat-mastery`, and so on for all 16 detail routes. A numeric id still resolves on the same path. Slugs are unique per kind; effects, stats and groups are one kind. No current slug is all digits, so a numeric path can never mean a slug.
- `/v1/items` filters `quest`, `quest_chain` and `saga` take slugs, ids still accepted. An unknown value is a 400 naming it, as `set` already was (previously an unknown id returned an empty list).
- A redirected slug answers `308` with `Location` set to the current slug's path and the original query string, the data `Cache-Control`, no `ETag` and an empty body; it also works as a filter value. Redirects come from `data/redirects.toml` and last 30 days. A renamed enhancement tree or crafting system redirects its selections' or ingredients' old slugs too. Reverting a rename within the hour can loop through a cached 308.
- Every `id` or `*_id` in a response has a `slug` or `*_slug` beside it, null exactly when the id is: `effect_slug`, `set_slug`, `base_class_slug`, `feat_slug`, `spell_slug`, `class_slug`, `source_slug`, `slot_type_slug`, `clickie_slug`. `detail_path` stays numeric in this step.
- Schema 38 adds the `redirects` and `retired_slugs` tables and the `served_redirects` view to the database and `/v1/dump.sqlite`; no existing table changes.
- The deploy downloads the live `/v1/dump.sqlite` and runs `cargo xtask check-redirects`, which fails when a slug the live API serves is missing without a redirect or retired row, and when a row is older than 30 days (`cargo run -p ddo-etl -- prune-redirects --data data` removes those).

Building from the data files changes numeric IDs for named entities once. Their IDs now derive from their name slugs, so moving a file leaves its ID unchanged. Named entity responses add `slug` beside `id`.

On 44 items in two or more sets, `set` now names the item's own set. Every item has a `sets` list, including an empty list where it belongs to none. `set` remains for one release and is deprecated in favor of `sets`.

Nested rows have no identity of their own. Their array position, or an existing position field, identifies the row within its owner. This does not remove references to named entities: an `id`, `slug`, `effect_id`, `set_id` or `slot_type_id` naming another entity remains a reference to that entity.

Item details, full item list entries and augment details keep `sources[].id` and add `sources[].slug`. These identify the referenced quest, quest chain, saga, adventure pack, crafting system, vendor or event, exactly as its own route does. A `challenge` source references its adventure pack, as on main. A `starter` source has no referenced entity: its `id` remains null and its `slug` is null. A source row's database ID is never served. Feat detail `bonuses[].id` also remains: it identifies the granting effect, including a direct stat effect, and `bonuses[].slug` is that effect's slug, not the rendered bonus label.

The removed row-identity keys are:

- `modifiers[].id` wherever modifiers are nested: item and augment details, item socket options, feats and their owned stances, enhancements and selections, spells, filigrees, guild buffs, optional buffs and set tiers. This includes the corresponding `this_attack_modifiers[].id` and `follow_on_modifiers[].id` collections.
- Item detail and full item list `augment_slots[].options[].id`: the slot option's own ID, not an augment ID. Main's slot options contain no augment reference; their set references (`sets[].id`) and effect references (`effects[].effect_id`) remain.
- Crafting system detail `recipes[].id`: the recipe's own ID. Its output `recipes[].augments[].id` remains the augment ID, with that augment's slug.
- Set detail `tiers[].id` and effect detail `set_tiers.set_tiers[].id`: the threshold row's ID. Its effect references (`effects[].effect_id` on set detail; `effect_id` and `line.effect_id` on effect carriers) and the carrier's `set_id` remain.
- Feat detail `conditional_groups[].id` and owned `stances[].id` on feats, enhancements, selections and spells. Owned stances are child rows, separate from the standalone named stances in `/v1/stances`, which retain `id` and `slug`.

Sockets, requirements and effect links do not gain row identities. Existing reference fields on these rows remain. The audit against main at `c2e9ef35` covered every disappeared `id` path in all committed response examples and the serving queries, including feat bonuses absent from the sampled feat example. Only source IDs and feat bonus effect IDs needed restoration; recipe output augment IDs, slot option set/effect IDs and set tier effect IDs were already retained.

Both builds omit 18 icons whose image files are absent from the ba7e18e upstream image folders. Three belong to the newly supplied Khopesh of the Oozing Hunger items and Cantrip: Ray of Frost. The data files record prices for 160 Raam Lukresh and Osah Lukresh offers that the XML inputs lack. These are authored `price` rows; removing a price leaves it absent on the next build and export.

The XML and data builds both remove duplicate effect links and modifiers and both make the item `set` correction above.

## Vendor prices and saga tiers

Item and augment `sources[]` add `price`, an ordered list of `{ ingredient, quantity }` entries; sources without a price return an empty list. Vendor detail `items[]` and item detail `vendors[]` carry the same price. Every one of these surfaces marks `cost` as deprecated in its schema description. The string remains for this release and is generated uniformly from those rows on both builds, joining quantities and ingredient names with commas. It disappears next release.

These are all wording changes to existing XML vendor costs. The quantities and ingredient names are the stored price values, without pluralization.

| Vendor | Previous cost | Generated cost | Offers |
| --- | --- | --- | ---: |
| Captain Xendros | 5 Legendary Quartermaster's Chits | 5 Legendary Quartermaster's Chit | 40 |
| Captain Xendros | 5 Quartermaster's Chits | 5 Quartermaster's Chit | 40 |
| Morten Edgewright | 1 Ethereal, 1 Arcane, and 1 Silver Ingot | 1 Ethereal Ingot, 1 Arcane Ingot, 1 Silver Ingot | 1 |
| Squire Rale | Dark Scarab Powder | 1 Dark Scarab Powder | 3 |
| Squire Rale | Eerie Scarab Powder | 1 Eerie Scarab Powder | 4 |
| Squire Rale | Scarlet Scarab Powder | 1 Scarlet Scarab Powder | 3 |
| Vagan Taneer | 10 Planar Shards | 10 Planar Shard | 3 |
| Vagan Taneer | 25 Planar Shards | 25 Planar Shard | 3 |
| Vagan Taneer | 50 Planar Shards | 50 Planar Shard | 2 |

Fourteen saga rewards whose tier was null now serve `"any"`, the same tier word used by crafting recipe costs. The data files state that tier explicitly.

A chest name is nullable when the source does not name one. On the ba7e18e dataset, 126 chest drops and 18 raid drops have no chest name; reward sources cannot carry a chest.

## Order and schema

Arrays now follow the order of their owner records: race ability modifiers, effect bonuses, feat bonuses, crafting recipe costs and outputs, and other nested rows. The database stores their positions and the API reads them in that order. Set tier modifiers gained consecutive served `sort_order` values after duplicate removal; the older API returned zero for each of many such rows. Equipment slot `sort_order` retains its existing one-based values.

Default list order for bonus types, weapon types and damage types is now by name, since an ID order would change between the XML and data databases. Augments and feats use their slug to break ties after their existing name fields, including same-name racial feats. Explicit `sort` parameters keep their requested order.

The schema on the old API was version 32. The data-file work first reserved 33 during development without landing a distinct schema at that number. Version 34 added ordering columns to class feat slots and crafting ingredients, recipe outputs and recipe costs, plus recipe `focus_path`. Version 35 added named-entity slugs and the `entity_identity` index. Version 36 adds `race_ability_modifiers.sort_order` so an ability list retains its source order without relying on stat IDs or row IDs. Version 37 replaces the dataset export blob with citation, removal, note, pack-exception and source-alias tables; `dataset_version` keeps only the upstream SHA and build time. It also adds `sort_order` to `item_materials`, `triggers`, `weapon_proficiencies` and `vendor_currencies`. Currency evidence moves from its `citation` and `read` columns into `citations`, like other named entities. Source records live in `quest_drops`, `pack_drops`, `quest_chain_rewards`, `saga_rewards`, `vendor_offers`, `event_rewards`, `starter_gear`, `crafting_outputs` and `challenge_rewards`, with a read-only `sources` union. Ordered `vendor_offer_costs` rows reference an ingredient kind and ID; currency names live in `vendor_currencies`. Named tables require a non-null slug. Source owners and price ingredients require kind/ID pairs, checked against their target tables; absent drop-text provenance stays paired null. Version 38 adds `redirects`, `retired_slugs` and the `served_redirects` view (slug addressing, above). Version 39 drops `entity_notes` and adds a nullable `note` to `citations`: the 22 pack release qualifications and the 4 case-variant reviews it held are now citation notes, and the data files' `[[ddobuilder_correction]]` rows live only in `corrections`, as before. No JSON route reads either table; only `/v1/dump.sqlite` shows the change. Version 40 gives `citations` and `corrections` exactly one source each: a nullable `url` and an `in_game` flag, with a CHECK that exactly one is set (one in-game citation per owner and field); it is served as `schema_version` on `/v1/version`.

The data files' icon layout adds `stances/` images, copies enhancement header images beside their trees or into `icons/enhancements/`, and copies 69 filigree images into `icons/sets/`. Icon names now use the PNG's exact case so the paths also work on a case-sensitive server. The data icon command serves each image kind in its own folder; enhancement artwork is flattened from tree-local folders into the served `enhancements/` folder. Against the 8,719 XML-served PNGs, the data files add 382 copies: 266 stances, 69 sets, 25 enhancements, 19 augments, and 3 feats. The 25 enhancement copies include 24 tree headers. These copies give references a file in their own kind; the original files remain available.
The inherited data PNG filenames are restored to upstream casing, with corresponding icon references corrected on both build paths; the complete spelling audit is in `data-icons.md`. No existing served PNG path is removed or renamed.
The Blight Caster spell Stormrage now serves `StormRage`, the exact name of its PNG, on both build paths; its data-file note and XML correction record Maetrim's `Stormrage` spelling.

## Pack release metadata

Adventure-pack list and detail responses add nullable `update` and `released` fields. `released` is an ISO date (`YYYY-MM-DD`); both fields are sortable on the list route. The data files record updates for all 67 packs and dates for 65. Delera's Tomb and Ruins of Threnal shipped in the public beta and retain null dates.

The XML input supplies pack names through quests, with no release metadata. Its two new columns therefore remain null. The XML-versus-data allow-list retains the 160 vendor-price rows and adds the authored release values, their 67 citations (22 of them carrying the research note), and the resulting pack responses. Release notes create no correction rows. Folder prefixes and the characters/mechanics/upstream reorganization change no IDs, slugs or other authored rows.

## Round 10 image and integrity checks

Optional-buff `icon` values now give a path relative to `/icons`, without `.png`, on both builds. The 131 available images use `spells/<name>`, `feats/<name>`, `enhancements/<name>` or `enhancements/<tree>/<name>` as appropriate. Single-kind owners retain their bare image names. Clients can fetch `/icons/<icon>.png` for an optional buff without guessing its image kind. Tree-local paths and the existing flat enhancement paths are hard links to the same generated image; no source PNG is duplicated or removed.

Seven optional-buff icons become null because the referenced artwork is absent: Shadowblade and Thieves Tools: Masterwork, +1, +2, +3, +4 and +5. Each has an icon note preserving Maetrim's reference. These join the 18 previously documented missing images. Every image field, including enhancement backgrounds and both class icons, is validated against its declaration with exact filename case.

`requirements.sort_order` again means the zero-based position within its group, as on main. An intermediate branch build assigned an interleaved rank across groups (Vorpal Strikes: `0, 3, 1, 4, 2`); both builds now retain `0, 1, 0, 1, 0`. Group indexes and served requirement arrays are unchanged.

`check-db` runs database checks without XML or data files and reads pack exceptions from `pack_exceptions`. The stored-modifier check `effect_types_not_classified` always runs. The two audits of how Maetrim's buff definitions map to our vocabulary (`buff_types_not_classified`, `effect_definitions_with_partially_mapped_targets`) moved into the import's report in V9 chunk 2, and `check-db` no longer takes `--source` or `--corrections`.

## Duplicate audit on the 31ef0201 dataset

The old API reported 1,065 feat effect links, 28,654 item effect links, 17,626 modifiers and 9,919 requirements. The shared XML and data pipelines remove 11, 41 and 5 duplicate rows respectively. Three requirements belonged to one of the removed modifiers. These counts describe the same 31ef0201 input; ba7e18e also adds and retires upstream records.

| Owner | Repeated effect link | Copies before cleanup |
| --- | --- | ---: |
| Greater Shield Mastery | Physical Resistance Rating +5 | 4 |
| Improved Critical: Piercing Weapons | Critical Threat Range (Dagger) | 2 |
| Improved Shield Mastery | Physical Resistance Rating +2 | 2 |
| Improved Shield Mastery | Physical Resistance Rating +5 | 2 |
| Knight's Training | Critical Threat Range (Battle Axe) | 2 |
| Scion of the Astral Plane | Doubleshot +4 | 2 |
| Scion of the Astral Plane | Doublestrike +4 | 2 |
| Shield Mastery | Physical Resistance Rating +3 | 2 |
| Shield Mastery Specialty | Physical Resistance Rating +10 | 2 |

Those nine feat groups account for eleven removed links. The item links removed are:

| Owner | Repeated effect link | Copies before cleanup |
| --- | --- | ---: |
| Barovian's Sickle | Silver, Alchemical | 2 |
| Breeze | Telekinetic | 2 |
| Circle of Hatred | Incite +20 | 2 |
| Dark Blue Ioun Stone | Listen +3 | 2 |
| Epic Cavalry Plate (level 24) | Greater False Life | 2 |
| Epic Mournlode Light Mace | Undead Bane 4 | 2 |
| Epic Mournlode Longsword | Undead Bane 4 | 2 |
| Epic Mournlode Maul | Undead Bane 4 | 2 |
| Epic Mournlode Shortsword | Undead Bane 4 | 2 |
| Epic Mournlode Warhammer | Undead Bane 4 | 2 |
| Epic Ring of the Buccaneer (legacy) (level 20) | Good Luck +1 | 2 |
| Epic Templar's Justice | Evil Characters | 2 |
| Epic Templar's Retribution | Evil Characters | 2 |
| Legendary Bow of the Elements (Air) | Shocking Blast VI | 2 |
| Legendary Templar's Justice | Evil Characters | 2 |
| Legendary Templar's Retribution | Evil Characters | 2 |
| Libram of Silver Magic | Charisma +10; Intelligence +10; Spell Lore I +1 | 2 of each |
| Lynnabel's Bug Killer (level 5) | Vermin Bane 2 | 4 |
| Lynnabel's Bug Killer (level 10) | Vermin Bane 3 | 4 |
| Lynnabel's Bug Killer (level 15) | Vermin Bane 4 | 4 |
| Lynnabel's Bug Killer (level 20) | Vermin Bane 4 | 4 |
| Lynnabel's Bug Killer (level 25) | Vermin Bane 5 | 4 |
| Lynnabel's Bug Killer (level 30) | Vermin Bane 6 | 4 |
| Radiant Arc | Everbright | 2 |
| Ring of Lies | Deception +3 | 2 |
| Templar's Justice | Evil Characters | 2 |
| Templar's Retribution | Evil Characters | 2 |

Those 29 item groups account for 41 removed links. The five repeated modifiers were Vile Chemist: Hidden Blades III (`WeaponCriticalMultiplierClass`, with three requirements), Swashbuckler: Swashbuckling (`Weapon_CriticalRange`), Grandmaster of Flowers: Disciple of Material (`PRR`), Grandmaster of Flowers: Disciple of Morality (`MRR`), and Martial: Flaming Burst, Flaming Blast, Seeker +10 (`WeaponOtherDamageBonusCritical`). Each had two copies.

Completionist had no identical feat effect link in the 31ef0201 database. Its observed `bonuses[]` change was order: effect bonuses had been sorted by stat name during rendering. The response now follows each effect's stored bonus position.

The four names `Base`, `Elemental Energy`, `Luck` and `Reaper` called out by the old-to-new API crawl are bonus types within `/v1/effects` entries, not effect names. All four bonus types and their effect-vocabulary associations occur on both database sides; their reported array positions shifted when the surrounding effect list moved. The crawl compared 31ef0201 with ba7e18e, so the array index alone cannot establish that one of these names was added or removed.

## Completed 31ef0201-to-ba7e18e crawl

The round 9 crawl used the old API's own `/v1/dump.sqlite` for response identities and compared the branch's ba7e18e XML and data databases as its table baseline. It completed 104 tables and 15,419 response comparisons: 160 table differences and 15,292 response differences. The table differences are exactly the authored Lukresh prices. Detail coverage was 15,201 paired, 32 removed, 21 added and 388 failed to pair.

All 388 failed details have an ambiguous baseline name with no `variant`, with the same number of rows of that name on both sides. They comprise 172 augment, 40 feat, 105 enhancement-tree, 39 effect, 29 crafting-system, two class and one race detail. Some failures arise from a nested reference rather than the detail's own name. The 121 ambiguous names occur in augments, feats, crafting ingredients, enhancements and enhancement selections; they include the Green Steel pairs, Twilight, Legendary Affirmation, Lay on Hands, Watchful Eye, repeated ingredients and repeated enhancement choices. There is no other failure cause. The log prints 572 ambiguity diagnostics because a nested failure can appear on both sides; eight of those diagnostics concern four list pages. Those details and list pages are not verified equivalent by this crawl.

The JSON differences cover 465 path shapes, counting the route, a path with numeric array positions replaced by `[]`, and whether a value, length or key differs. Of these, 190 contain only the documented changes above, 214 contain only upstream-version changes, and 61 contain both. No path shape remains unexplained. Among the 258,366 individual JSON diagnostics, 228,191 reflect documented changes and 30,171 reflect upstream changes. Four aggregate count diagnostics combine both causes: feat effect links, item effect links, modifiers and requirements. A response can contribute many diagnostics, so these are not counts of changed entities.

The upstream differences include these families:

- Fourteen feats are added and fifteen retired, including the nine new cantrips and the revised Master feats. Seven derived effect names are added and seventeen retired. The resulting list-position shifts also change the names, IDs, counts and bonus-type fields compared at each array index.
- Maetrim now supplies 108 previously wiki-supplied items and the quest Terror of the Demon Lords. Their descriptions, icons, weapon and armor stats, effect lines, sockets, clickies and wiki URLs follow those records. Twenty raid drops acquire `end chest` from their upstream drop text. The 106 newly filled item icons are distinct from the documented omission of the two Null Blade icons.
- Spell balance and class-list edits change damage, maximum caster level, costs, descriptions and class associations. Class automatic feat arrays change with the cantrips. Feat and enhancement edits change ranks, costs, prerequisites, DCs, modifiers and descriptions; these are not changes to requirement-group indexing.
- Lamordia augment target and amount edits change effect links and their carrier lists; Cannith augment levels gain a tier. Purity's rare Healing Amplification filigree changes PRR to MRR, Frozen Wanderer changes Cold Spell Critical Chance to Damage, and Champion of the Twins gains set membership. Derived effect templates and carrier values follow the changed upstream buffs and owners.

The comparison walks arrays by position. Recipe ingredient/output reordering and effect-bonus ordering are documented changes; an upstream addition or removal also shifts later array positions. The audit compares owner/link membership and resolved bonus values independently of those positions before attributing mixed paths. It does not treat every changed array element as a new balance change or every missing old effect name as lost data.

## Icons served from the data files (2026-10-17)

The deploy builds icons from the data files (`ddo-etl icons --data data`). Every path the XML build served (8,735) is served with identical bytes; 3,014 further paths are served that the XML build did not place, the tree-local enhancement images and the per-kind copies the data files hold. No path disappeared.

## V9 chunk 2 (2026-10-19)

Served differences from main b05248c26, by a full `diff-db` crawl of 15,547 responses:

- `/v1/version`: `wiki_items` 153 → 150, because the three Gem of Many Facets items are Maetrim's again. A citation with no `field` used to mark an item as wiki-only. The explicit `is_wiki_only` flag now does that, and a citation only means "checked".
- `/v1/version`: `schema_version` 38 → 40.
- `/v1/enhancement-trees/{slug}` (Grim Barricade): Reaper's Constitution I `cost_per_rank` 2 → 1. This is a `[[ddobuilder_correction]]` citing ddowiki's Reaper enhancements page, and the maintainer confirmed it in game. Reaper's Luck stays 1, with an in-game citation recording that the wiki's 2 is wrong.

The following changed in `/v1/dump.sqlite` only:
- `citations`: 1,087 rows collapse to 1,000, one whole-entity check per owner, source and read date.
- `corrections`: 12 rows are added for the SunAndMoon gems whose description is his "Drops in: ?" placeholder, and the four heroism socket-label rows become two, each listing both of his spellings.
- `entity_notes` is gone.
- `quest_drops`: seven rows gain the `drop_text_segment` and `source_match` that a `"sources"` citation used to suppress.
