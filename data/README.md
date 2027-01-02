# Editable data files

A gear file lives under the one quest where it drops or a vendor offers it; with several quests, in the pack's `gear/`; with no quest, under the one vendor, crafting system or event that yields it. Chain and saga end rewards and challenge rewards live in the pack's `gear/`: they reward a group of quests, and the data ties challenge rewards to the pack. Everything resolves to a pack by the existing rule: authored `pack` first, otherwise unanimous derivation, never through a derived entity; otherwise `packs/shared/`. Starter gear, the store and world drops use `packs/general/`; gear with no known source uses `packs/unsourced/`. An item's `[[source]]` rows say where it is obtained.

Each TOML file states the facts for one named entity or an existing group. The build assigns numeric IDs from names and variants, independently of folders, and derives foreign keys, ordering columns and version counts. Run `ddo-etl build --data data --out ddo.db` without XML or wiki inputs.

## Editing a file, or rebuilding through the database

These files are for correcting and completing what already exists: a wrong bonus value, a missing source, a note citing the wiki, an icon spelled as its file is. Edit the file, run `ddo-etl build --data data --out ddo.db`, commit. Nothing else is needed, and the build's errors name the file, the row and the nearest existing names when a reference does not resolve.

A change that touches many entities at once is a database change, not a hand edit: a new pack with its quests, chains and gear; a new crafting system and the augments it makes; a stat or effect renamed everywhere it appears; Maetrim's update arriving. Build the database, make the change there (or import his files into it), and run `ddo-etl export --db ddo.db --out data` to write every file back in the layout the placement rule gives it. The export is the only writer that places hundreds of files consistently; editing them by hand invites the drift the round trip exists to catch.

The database path, step by step: build it, change it, write it back, prove it.

```bash
cargo run --release -p ddo-etl -- build --data data --out ddo.db
sqlite3 ddo.db "UPDATE items SET minimum_level = 32 WHERE slug = 'legendary-fang-of-the-wolf'"
cargo run --release -p ddo-etl -- export --db ddo.db --out data
cargo xtask round-trip --data data
```

The export rewrites every file in the layout the placement rule gives it, so a moved pack or a renamed entity lands where it now belongs, and files no entity owns any more are removed. Review `git diff --stat data` before committing: a change meant for one entity that touches hundreds of files means the SQL did more than intended. `ddo-etl import-ddobuilder` is this path automated for Maetrim's updates (`docs/update-from-maetrim.md`): it builds the database from the files, merges his delta into it, and exports. Nothing edits the TOML except the export and a person.

## Layout

Quests, crafting systems, vendors and events are folders holding their record and what they yield. Chains, sagas, sets, patrons, filigree sets and challenges are files in their kind folders. Quests never nest inside chains. The root has ten entries:

```
data/
  packs/
    <pack>/pack.toml  exceptions.toml
    <pack>/quests/<quest>/quest.toml + gear/<item>.toml
    <pack>/crafting/<system>/crafting.toml + gear/<item>.toml + augments/<augment>.toml + ingredients/<ingredient>.toml
    <pack>/crafting/<system>/item-lists/<list>.toml + item-rules/<rule>.toml
    <pack>/crafting/ingredients/<ingredient>.toml
    <pack>/sockets/<label>/<set>.toml
    <pack>/vendors/<vendor>/vendor.toml + gear/<item>.toml
    <pack>/vendors/<vendor>/item-lists/<list>.toml + item-rules/<rule>.toml
    <pack>/item-lists/<list>.toml + item-rules/<rule>.toml
    <pack>/events/<event>/event.toml + gear/<item>.toml
    <pack>/chains/<chain>.toml  sagas/<saga>.toml
    <pack>/sets/<set>.toml  patrons/<patron>.toml
    <pack>/filigrees/<set>.toml  challenges/<challenge>.toml
    <pack>/gear/<item>.toml  augments/<augment>.toml
    free-to-play/<patron>/…
    shared/…
    shared/augments/<family>/<augment>.toml
    shared/crafting/stations.toml
    shared/crafting/ingredients/<ingredient>.toml
    shared/item-lists/<list>.toml
    shared/item-rules/<rule>.toml
    shared/sockets/<label>/<set>.toml
    shared/sentient-gems/<gem>.toml
    general/gear/<item>.toml
    unsourced/gear/<item>.toml
  characters/
    classes/  races/  feats/  spells/
    enhancements/<tree>/tree.toml + icons/
    stances.toml  guild-buffs.toml  optional-buffs.toml
  effects/
    <effect>.toml  stats/  stat-groups/  tiers/
    bonus-types.toml  equipment-slots.toml  weapon-types.toml
    damage-types.toml  item-materials.toml  triggers.toml
    augment-slot-types.toml  weapon-proficiencies.toml  clickies.toml
  upstream/
    commit.toml  excluded-items.toml  known-hand-ins.toml  source-aliases.toml
  redirects.toml
  icons/<kind>/<Name>.png
  .schemas/
  .templates/
  README.md
  AGENTS.md
```

`gear/` and `augments/` on a source's line sit inside that source's folder. Free to Play and the pseudo-packs use the same shape. A Free to Play entity sits under a patron only when every relevant member resolves to that patron; otherwise it sits directly under `free-to-play/<kind>/`. Concrete source records include `packs/u043-the-soul-splitter/quests/members-only/quest.toml`, `packs/u032-against-the-slave-lords/crafting/slave-lords-crafting/crafting.toml`, `packs/m3-demon-sands/vendors/masei-mkembe/vendor.toml`, and `packs/free-to-play/the-coin-lords/events/invasion-tokens/event.toml`. Vendor currencies remain the shared vocabulary `packs/shared/vendors/currencies.toml`. Vocabularies and art stay flat: they are reached by name, not browsed.

`<pack>` is the folder derived from the pack record's `update`: `Update 39` gives `u039-<slug>`, `Module 1.4` gives `m1-<slug>`, and `Public Beta Test` gives `m0-<slug>`. Module patch numbers are dropped; update numbers use at least three digits. Free to Play and the three pseudo-packs keep their unprefixed folders. A pack's slug and ID still derive from its name. The filename-identity check rejects a folder that disagrees with its record and names the expected folder. XML exports lack release metadata and retain the name-only folder until it is authored.

Each pack records its `update` and, when known, `released` date as `YYYY-MM-DD`, with a `[[citation]]`. Delera's Tomb and Ruins of Threnal have `m0-` folders and no known release date. A research qualification of the release date is the `note` of that `[[citation]]`, never a correction row. A citation has no page-title field.

`shared`, `general` and `unsourced` are reserved pseudo-packs, without `pack.toml` or database pack rows. A real pack cannot take one of those slugs. `general` contains starter equipment, DDO Store items and world drops; `unsourced` contains items with no known source after the existing drop-text and version-family rules below.

Pack placement follows one rule: an authored `pack` wins; otherwise every related member must resolve to the same pack. Empty, unresolved or conflicting membership stays shared. Sets use their member items and augments; quest chains and sagas use their quests; crafting systems use their item and augment outputs, including recipe outputs; quest vendors use the quest's pack and patron, other vendors use their offered items and augments; events use their rewards; patrons use their quests. Challenges use their authored pack. Sets, patrons and challenges are files because they yield no individually linked rewards. Challenge reward sources identify a pack, so those rewards live in that pack's `gear/`.

Gear placement has this precedence:

1. Exactly one referenced quest, including a vendor's quest, wins, even beside other source kinds or packs: its `gear/` holds the item.
2. Several quests use the pack's `gear/` when their known authored source packs agree, otherwise `packs/shared/gear/`.
3. With no quest, one vendor, crafting system or event source owns the `gear/` folder. Repeated rows referencing that same source count as one. Other mixed sources and chain, saga and challenge rewards use the pack's `gear/`, or shared gear when there is no single pack.
4. Starter sources use `packs/general/gear/`. With no source rows, existing drop text identifies DDO Store, random world drops or a pack; otherwise the item uses `packs/unsourced/gear/`.

An item otherwise under `packs/unsourced/gear/` can use its version family: strip the existing Epic or Legendary prefix and `(level N)` suffix, then consider only siblings with sources. If every sourced sibling resolves to the same pack, the unsourced version lives under that pack's `gear/`. This changes only the file location; it does not recreate source rows.

Augments whose family belongs to exactly one crafting system follow that system's record into its `augments/` folder. Other augments keep their family grouping at `packs/shared/augments/<family>/<augment>.toml`. Here `family` means Maetrim's augment family, the API's `augments.family`. No crafting record is invented for a family. Every augment file states `family` explicitly, including all crafting outputs; the build never infers it from a folder.

A crafting ingredient and a socket option set each live in the narrowest folder that covers everything using them, chosen by one shared function. An ingredient used by one crafting system sits in that system's `ingredients/`. One used by several systems sits in `<pack>/crafting/ingredients/` when those systems share exactly one pack and that pack is not `unsourced`; otherwise in `packs/shared/crafting/ingredients/`. A socket option set sits in `<pack>/sockets/<label>/` by the items that carry it, under the same rule.

Filigree set files stay whole. Every member's `menu` must resolve to the same pack, using existing adventure-pack entries in `upstream/source-aliases.toml` before exact pack-name comparison. Otherwise the file stays in `packs/shared/filigrees/`. The current split is 26 pack files and 39 shared files; no new alias was added. Sentient gems have no pack and each has a file at `packs/shared/sentient-gems/<gem>.toml`.

`characters/` contains what a character trains or toggles. `effects/` contains stats, effects, stat groups, effect tiers and game vocabularies, including item clickies. `upstream/` contains the recorded commit, exclusions and source aliases used when reading Maetrim's files.

Member items and augments resolve through their sources' authored packs. For a vendor with a quest, that pack is the quest's. Derivation never follows another derived entity. When checking a vendor, crafting system or event's members, its own source link is excluded: an owner cannot establish its own derived pack. Known source packs must agree; a member with no known pack is unresolved. An authored pack that disagrees with a unanimous member pack produces a WARN while retaining the authored value.

The reserved record names `pack.toml`, `quest.toml`, `crafting.toml`, `vendor.toml` and `event.toml` take their identity from their containing folder, even when the entity itself is named Pack, Quest or another reserved word. Other entity filenames match the slug of the name and any stated variant. The build and export share `narrowest_folder`, one folder-selection function for all entity kinds: a WARN names a misplaced entity, its current path and the expected move. Changing sources or memberships changes placement without changing authored packs, sources or entity IDs. Moving a file alone preserves its ID; export returns it to the implied folder.

The nine vocabulary filenames shown under `effects/` are reserved; a named effect cannot take one of those names. References are display names as the game writes them; filenames are their slugs plus any stated variant. A build collects unresolved references across the dataset and prints the file, array and one-based index, missing kind and name, expected path, and up to three nearest names with their actual paths. When the containing group is unknown, the expected path uses a pattern such as `characters/feats/<category>.toml`; a price ingredient lists both the vendor-currency and crafting-ingredient patterns, one per line. TOML syntax errors stop reading immediately.

Run `ddo-etl find "<text>"` to search names and slugs case-insensitively, or add `--data <directory>` for another tree. It reads the files directly, so it works before a build succeeds. Each line is `<kind>  <name>  <path>`; no matches returns the five nearest names with their paths. For example, `ddo-etl find "Death House"` prints `quest  Death House  packs/u037-mists-of-ravenloft/quests/death-house/quest.toml`.

`ddo-etl export --db ddo.db --out <directory>` writes the TOML from database tables. It does not write PNGs, since image bytes are not in the database. Copy the data files' PNG files into the export directory before building it again. An icon reference uses the PNG's exact case and the matching `icons/<kind>/` folder. Enhancement icons used by one tree live beside that tree; shared enhancement images live in `icons/enhancements/`.

## Effect lines and groupings

Each link grants a stat or a named effect. A stat group lives under `effects/stat-groups/`, with one `[[bonus]]` per member stat. A link carries its amounts and bonus type; the group's description supplies consistent wording. One expanded stat set has one default grouping. The build rejects undeclared duplicates, naming both files. A source-verified distinct effect or composition carries `stat_set_verdict`, `stat_set_reason` and a citation. A declaration keeps that effect addressable by name while removing it from default grouping candidates.

An augment or upgrade option link to an effect whose text has no amount omits `value`: "Fiery Detonation" is a name and a description, with its dice in the description. The build fails on an augment link that omits it for a stat, or for a named effect that takes an amount and has no default.

A line we add where Maetrim's file maps none is a `[[citation]]` on the owner, not a `[[ddobuilder_correction]]`: it contradicts no value of his. A crafting choice serves only the lines it always gives. A line that depends on another pick stays out, and the citation's note names it (WestonChan/ddo-data#16). `crates/ddo-etl/tests/crafting_choice_lines.rs` checks every choice of every crafting system: it gives a line or a set, or a socket when its name says nothing else ("Adds a Blue augment slot"). The choices that give none are listed there, each with its reason.

A crafting choice links the enchantment its own name or text prints, as the item it upgrades does, and not the stat behind it: Combustion, not Fire Spell Power. "+N Enhancement Bonus" is a line of its own on weapons, shields and armor, with N as its value, and adds to no stat total. An enchantment that is a set line ("Planar Conflux") is a `[[option.set]]`.

An effect's `[[alias]]` can supply an alternate line template and searchable name. Links select it with `alias = "<name>"`; an alias without a template is search-only. An alias that repeats its own member stat's name has no route. Other alias slugs route to the canonical effect. Removing or renaming a selected alias requires updating its links in the same change.

A stat-wide line-template correction can keep the canonical stat name while displaying its tooltip wording: Reflex Save has lines such as "Reflex +10" and the search-only alias "Reflex". The tooltip check still compares the full line exactly; its label must match one of that stat's search-only aliases. Named effects and selected display aliases keep the exact label check. Accuracy and Negative Healing Amplification are the canonical stat names; their retired names remain aliases.

Nine `[stat_type_effects]` declarations in the import vocabulary route direct item, augment and socket-option stat links to their named effects after corrections and explicit alias selection. Set and feat links are outside that routing. The HARD `stat_links_at_routed_types` check shares the writer's eligibility rule.

Bonus corrections use `item_bonus`, `augment_bonus`, `set_tier_bonus`, `feat_bonus` or `socket_option_bonus`. A `lines` correction's `upstream` contains one stat-name array per upstream line. One array splits; several arrays merge. The owner file holds the result, and its qualifier names the upstream stat union in canonical order followed by ` / <bonus type>`. Set corrections add `equipped_count <n>, `. A socket-option correction lives on the socket option set's file and adds `option "<name>", `, which must identify exactly one option; an item file whose correction targets a socket option fails the build, naming the file. `item_socket` corrections (a socket added, removed or relabelled) stay on the item. The build validates our partitions, union, values and types; the import checks his original lines and reports missing members as `no such bonus`.

Default grouping and explicit merges share the slot contract: every target slot receives a value, members reading the same slot agree, and the complete stat sets match. Separate upstream Effects merge only through a cited correction. The two Melancholic Converter augments retain their current lines while mixed-type splits wait for WestonChan/ddo-data#72; check-db rejects an exception whose owner disappears or no longer needs it.

The database's `dataset_version` records the upstream SHA from `upstream/commit.toml` and the build time. The entity's annotations:
- **`[[ddobuilder_correction]]`** records where our value differs from Maetrim's: `kind`, `field`, `upstream` holding his value, `reason`, and a source.
  - A merge of several of his spellings into one name is one correction whose `upstream` lists them all.
  - Two separate corrections with one target fail the build.
- **`[[removed]]`** entries on the surviving entity record removed upstream rows.
- **`[[game_bug_correction]]`** records where the game differs from its intended behaviour: `kind`, `field` and `qualifier` address the target as a correction does, `intended` holds the intended value in the field's shape, with a `reason`, one source (`url` or `in_game = true`) and `read`. The file holds what the game does. It is independent of `[[ddobuilder_correction]]`, both may sit on one target, and the import never reads it. When the game is fixed, restore `intended` and delete the record.
- **`[[verification_request]]`** records an open question, today's `assumed` value, its `raised` date and one or more `[[verification_request.source]]` rows carrying `says`, a source and `read`. Optional `kind`, `field` and `qualifier` address the affected lines; without them the note belongs to the whole entity. A request about a choice sits on the file of its option set, for the whole entity, when the set has that one choice. Neither a request nor a game-bug record changes an upstream correction.
- **`[[citation]]`** records a check: someone compared the entity with a source and it agreed, apart from any correction beside it.
  - It sits on the whole entity by default (no `field`). `field` is for a partial check, and must name a field or nested array of the record it is on.
  - It carries an optional free-text `note`, for example what the page did not cover.
  - A reviewed case-variant entity his files carry twice cites his XML file on `name`, with the review as its note.
  - A citation only means "checked". It never marks where a value came from.

Every correction and citation has exactly one source: `url = "..."` for a page, or `in_game = true` for something seen in the game client. `read` is the date read or seen. The build and the database both reject neither or both.

Line notes are derived into `note_lines` on each build and never written in files. One annotation may address several lines; annotations without a line appear at detail level. A game-bug record may set `skip_description_check = true` only for an affected `value`, `bonus_type` or `lines` target. The description check reports a flag that no longer suppresses a real mismatch.

An item, augment or quest that only the wiki knows carries `is_wiki_only = true`. A crafting system's wiki page is its own `page` field. The export reconstructs annotations from their typed annotation tables.

To add a new entity, copy the file for its kind from `.templates/` (generated by export from the same declaration as `.schemas/`) to the place the placement rule above gives it, rename it, and fill it in.

Default-false booleans must be omitted when false; writing `is_legacy = false`, for example, fails the build. Derived weapon `damage` and `critical` strings also cannot be written. The build derives them from weapon fields.

`[[source]]` records where an item or augment comes from, using the API's source names. Vendor sources can carry ordered `[[source.price]]` cost lines. Every recipe, recipe group and vendor cost line names exactly one of `ingredient`, `item`, `item_list` or `item_rule`, with a positive `quantity`; a vendor's `ingredient` may also name a currency. The optional `variant` picks between records sharing a name; today only ingredients can share a name. Currencies, lists and rules take no variant. Lists and rules accept any `quantity` items from their members or matches.

## Hand-ins

When a player gives something to a trader for an item or augment, record a vendor offer. Keep a crafting output for systems with their own section on the wiki's Crafting page. A seasonal event listed there by name alone does not qualify. An earlier version of an item can be part of the price.

A `vendor.toml` needs a `location`, a `quest` or an `event`. Choose at most one of quest and event. Omit `pack` when naming a quest. Galrias the Smith lives under `packs/free-to-play/house-deneith/vendors/` because his quest belongs to that pack and patron. Nightforge Aegis stays in the quest’s `gear/` and records its offer like this.

```toml
[[source]]
kind = "vendor"
name = "Galrias the Smith"

[[source.price]]
ingredient = "Adamantine Ore"
quantity = 15
```

A complete hand-in names everything the trader takes. Each name must identify one current record and occur only once. Give each quantity unless the trader takes one item. A place after `from` applies to just that line. Only The Marketplace and The Subterrane are accepted there. Write the price yourself if it includes a retired item.

A semicolon or line break separates sources. A recognized place such as `Book Burning, end chest` stands on its own. Any other unexplained segment belongs to the hand-in, wherever it appears. The price then needs checking. For example, in `Morten Edgewright, Turn in 1 Ethereal Ingot; Book Burning; and 4 Planar Shards`, the shards belong to Morten. See the [hand-in grammar](../crates/ddo-etl/data/README.md#dataupstreamsource-aliasestoml) for the accepted wording.

A trader named after `to` or `at` must be known. An item or augment can have at most one hand-in and one vendor source. Even two identical hand-in segments count as two. If either version of the text has several hand-ins, the import keeps the existing sources and reports the problem. When the text returns to one hand-in or none, check those sources against the new text. The move skips that item or augment. Correct a mistaken source or drop text before deploying. Genuine multiple trades need support in the importer first.

If the import can no longer verify a price, it keeps every price line and adds `unconfirmed_price_from` to that vendor's `[[source]]`. The field shows the text the price was written for, or `no drop text` if there was none. Compare it with the current `drop_location` or the augment's description. Check the price and `is_rare`, correct them if needed, then **delete the line to confirm**. Never add this field by hand. It blocks publication while present. A later import clears it if the text gives a complete price for this vendor again. The price and rarity follow the new text together only if both matched the text saved in the mark. Once confirmed, a price with no hand-in stays confirmed when only a chest changes. See [the import report](../docs/update-from-maetrim.md#4-read-the-report) for confirming a group.

For existing data, build a database, run `cargo xtask move-hand-ins --db PATH`, then export it. The move takes only a single complete hand-in with no existing offer. It keeps chest sources when the hand-in also names a chest. Otherwise it removes a source only if its recorded segment matches the hand-in or, when no segment is recorded, its own name matches the hand-in's head. An uncertain source stops the move for that item or augment. Review the moves. Reduce the exact counts in `upstream/known-hand-ins.toml` and remove settled rows. Each row groups outstanding hand-ins by owner type, source kind and name, with an issue number. Omit the kind and use the text's head when no source reads that segment. Rebuild and run `cargo xtask check-db PATH`. A price that disagrees with complete text needs a corrected price or a documented drop-text correction.

## Crafting systems

A crafting system is a folder. Its `crafting.toml` states the system (`name`, `pack`, `page`), then its stations, unlocks, recipe groups and recipes; `gear/`, `augments/` and `ingredients/` beside it hold what it yields and uses. Every fact is stored once and pointed at by name: a station, an ingredient and a socket option set each have one file or row, however many systems, recipes or items use them.

- **Stations** are rows of `packs/shared/crafting/stations.toml`: `name`, an optional `variant`, `kind` (`device`, `npc` or `interface`) and `place`, required unless the kind is `interface`, with their own `[[row.unlock]]` and `[[row.citation]]`. A system links each station it uses with `[[station]]` (`name`, optional `variant`, optional `note`) and has at least one. The served `npc` is derived from the first: its name, then its place.
- **Unlocks** are `[[unlock]]` rows on a system, a station or a recipe: a `kind` (`quest`, `raid_flagging`, `favor`, `level`, `feat`, `pack`, `kept_item`, `guild_amenity`, `crafting_level`, `reaper_experience` or `other`), the entity that kind names (`quest`, `patron`, `pack`, `feat`), an optional `value`, and `text`. An unlock records a requirement a source states. A heading in a wiki navigation box is not one.
- **Slot order**: write `slot_order` (`sequential` when an item's slot-filling groups from this system must be done in their listed order, `any` when they need not) only when a source settles it. Cite that source: the wiki page read (`url`) or the game (`in_game = true`). Sequential systems use recipe group display order. Only that item's slot-filling groups count, so whole-item operations and other item tracks are outside the rule. When no value is stated and no non-legacy item carries or can gain two of the system's slot-filling groups, the API derives `any`. A stated value always wins, including on a structurally settled system. A system that needs a value and has none fails the HARD `crafting_systems_state_slot_order` check. The API serves it on system rows and details, and supports sorting by it.
- **Rolled slot types** state `is_rolled_on_drop = true` in `effects/augment-slot-types.toml`; omit it otherwise. A rolled slot's effect is chosen when the item drops. `slot_type_kinds` classifies slot types once as augment sockets, crafting slots (including mirrors) or random effects, and `item_slot_kinds` applies it to each item's own sockets. The HARD `slot_types_have_one_kind` check requires exactly one kind for every slot type; a crafting slot a non-legacy item carries or can gain needs one system, and a grant cannot add a random effect slot. Reach follows grants transitively through each slot's choices: fitting augments for augment sockets; fitting or recipe-group-made augments and the item's own options for crafting slots; only the item's own options for random effects. A recipe's own `grants_slot` reaches the items its upgrades name; a recipe group's only recipe, or one that makes an augment, reaches every item with the group's socket or its mirror. The authored-data agreement test holds this reach to the API's choice paths.
- **Recipe groups** are `[[recipe_group]]` rows with a `name` unique in the system and an optional `slot`, the socket label the group fills. `[[recipe_group.cost]]` lines carry `tier` (`heroic`, `epic`, `legendary` or `any`) beside the cost reference and quantity. A crafting socket label has a recipe group or, in `effects/augment-slot-types.toml`, a `not_crafting_reason`; never both.
- **Recipes** are `[[recipe]]` rows: `option`, `tier`, the `recipe_group` they belong to, an optional `note`, and `[[recipe.ingredient]]` cost lines. A recipe's cost is its recipe group's lines for its tier (the lines of that tier, or the `any` lines when the group has none for it) plus its own lines, so a recipe states only what its group does not. A recipe line that repeats one its group charges fails the build. Each served recipe lists its own cost lines first, then the applicable group lines. The HARD check `recipe_group_costs_reach_a_recipe` rejects a group cost line that no recipe inherits, including an `any` line shadowed by exact-tier lines for every recipe. Group costs are stored once and served only within recipes. `yields_ingredient` names an ingredient the recipe makes. A recipe that yields augments names a recipe group.
- **Upgrades** are `[[recipe.upgrade]]` rows naming `item` and `option`. The build locates that item's socket from the recipe group's slot and the option on its own set; one failed build lists every row whose socket or option is missing, ambiguous or repeated, each with its file, its row and the choices the item offers. Omit `option` only when the socket has no set. The database binds each link to that item, socket, set and option. A slotted group's only recipe, when it makes no augment, applies to every choice on every item carrying the socket without written upgrade rows. Recipes price choices; they never add choices to another item's socket. A recipe that costs an item carrying its group's socket upgrades exactly the items it costs. A recipe with `grants_slot` that shares its group and makes no augment names its items, and a choice it makes that adds a standard augment slot adds that same one. A choice that adds several slots states them all as `[[option.grant]]` rows and its recipe states none. The HARD checks `recipe_upgrades_fit_their_items`, `lone_recipes_state_no_upgrades`, `recipe_cost_items_match_their_upgrades`, `granting_recipes_name_their_items` and `recipe_grants_match_their_options` hold these rules.
- **Unknown upgrade recipes** are `[[socket.option_without_recipe]]` rows on the item's socket, with `option` and a nonblank `no_recipe_reason`. Every choice of a non-legacy item in a recipe group that has recipes has a recipe for that item or a reason, never both (HARD `item_crafting_options_have_a_recipe_or_a_reason`). Item detail and item-filtered option lists serve that item's recipes and reasons; item-less lists label every recipe and reason with the items it belongs to. Import re-places both forms by name, keeps referenced items, and reports every link it cannot place after writing the remaining changes.
- **Made items** are ordered `[[recipe.item]]` rows, each naming an item with `name`. The item must also have a crafting-system source for that system. Every non-legacy crafted item must have either a making recipe or its own `no_recipe_reason` on that source, never both; `crafted_items_have_a_making_recipe_or_a_reason` enforces this. Only an unlinked item's reason is served. Sources and recipe outputs are separate facts, and `recipe_items_are_sourced_to_their_system` keeps them in agreement. `crafted_items_come_from_one_system` rejects an item sourced to more than one crafting system.
- **Ingredients** are one file each: `name`, an optional `variant`, `tier`, `bind`, `drop_location`. The slug comes from the name and variant, and no two ingredients share both. A recipe's cost line takes no `tier`, since the ingredient states its own.
- **Item lists** are named records with `[[item]]` members, each naming an item. A list stores each member once, in the written order. Lists and rules sit in their only crafting system's or vendor's `item-lists/` or `item-rules/` folder; a vendor price's owner is the vendor even when the priced item lives under a quest. Shared definitions sit directly in the users' common pack folder, or `packs/shared/` when their packs differ. Names are unique within each kind.
- **Item rules** are named records with an optional `requirement` for an item state, such as `Attuned`, and `[[alternative]]` rows. Each alternative may name `category`, `equipment_slot` and `item_type`, each an array of accepted values. An item must match every condition of any one alternative. An empty alternative accepts every item; a rule with no alternatives accepts none. Category values follow the item category vocabulary, slots use equipment slot names, and types use item type names. Both lists and rules carry `[[citation]]` rows; reader commentary belongs in citation notes.
- **Socket option sets** are `<pack>/sockets/<label>/<set>.toml`: `label`, `name`, an optional `variant`, and `[[option]]` rows with `name`, `description`, `icon`, `min_level` and `[[option.effect]]`. A gear file's `[[socket]]` names the label as `slot` and the set as `set` (with `set_variant`). A label is filled by augments or by sets, never both, and every set is carried by at least one item.
- **Served text** (an unlock's `text`, a station link's `note`, a label's reason, a station's `place`, a recipe group's `name`, an ingredient's `drop_location`, an item rule's `requirement`, an item's or a choice's `no_recipe_reason`) holds what the game or the wiki states, or our reason. How it was read and what is still in doubt go in the `note` of a `[[citation]]`. The HARD check `crafting_text_has_no_reader_commentary` refuses the words that mark research notes in those fields. Recipe notes are outside it until WestonChan/ddo-data#81.

For example, a list file can contain:

```toml
name = "Example weapon choices"

[[item]]
name = "Dampened Shatterbow"

[[item]]
name = "Dampened Greatclub of the Scrag"
```

A rule file can contain:

```toml
name = "Example attuned weapons"
requirement = "Attuned"

[[alternative]]
category = ["Weapon"]
```

Add citations for the source actually read, then reference the definition by name on a cost line: `item_list = "Example weapon choices"` or `item_rule = "Example attuned weapons"`, with `quantity = 1`. The `requirement` is served item-state text; matching uses the alternative conditions. Multiple values within one condition mean any of those values; multiple conditions in an alternative must all match.

The build rejects a missing reference, a repeated list member, an unknown condition fact, an empty condition value array, a blank value, a repeated value within a condition, or a category outside the item category vocabulary. It also rejects a cost line with no accepted kind, several accepted kinds, or a non-positive quantity.

`check-db` then applies these HARD checks to every recipe, recipe group and vendor cost:

- `item_rules_match_enough_non_legacy_items`: a rule must match at least the largest quantity asked of it, counting non-legacy items only, and at least one item.
- `item_lists_hold_the_quantity_asked`: a list must have at least the largest quantity asked of it; explicit legacy members count.
- `item_rule_condition_values_match_an_item`: every individual condition value must match an item, even beside other valid values.
- `item_lists_and_rules_are_used`: every list and rule must be referenced by a cost line.
- `item_lists_and_rules_are_not_duplicated`: two names cannot have the same list members or the same rule alternatives and requirement. Member, alternative and value ordering does not make a different definition.

An empty alternative is valid and matches every item. A rule with no alternatives matches none and fails the capacity check. An empty list used by a positive-quantity cost also fails its capacity check.

The build rejects the forms these replaced, naming the file: `[[recipe.set_option]]`, `[[step]]` (including its nested arrays), `step` on a recipe, citation `field = "step"` on a crafting system, `[[ingredient]]` on a system, `slot` on a recipe, `npc` or `upgrades_items` on a system, `[[socket.option]]` on an item, a socket-option correction on an item file, `tier` on a recipe's cost line, and `[[retired]]` in `redirects.toml`.

## Redirects

The API addresses entities by slug, so renaming an entity (or changing its `variant`) changes the slug every link and saved build holds. `redirects.toml` keeps old slugs answering for one year. It names slugs, not display names, because the old name no longer exists anywhere else.

```toml
[[redirect]]
kind = "items"
from = "legendary-old-name"
to = "legendary-new-name"
since = "2026-10-20"
```

A `[[redirect]]` makes `/v1/<kind>/<from>` answer 308 to `<to>` and lets `from` stand in for `to` in filters. `kind` is the API's route word (`items`, `augments`, `sets`, `quest-chains`, …; kinds with no route use their kebab-case table name). A renamed enhancement tree redirects its selections' old slugs too, without rows of their own. An entity deleted for good needs no row: its slug answers 404. The file holds redirects only; a `[[retired]]` row fails the build. The `[[removed]]` array on an entity file is a different thing: it names an upstream duplicate merged into that survivor.

The build fails, naming both sides, when a `from` slug is still current, when a `to` is not current (retarget it: redirects never chain), when a slug appears twice, or when a slug is all digits. The dataset build compares itself with the published database and fails when an entity kept its name but is served under a new slug with no redirect here. It compares only names that are unique within their kind on both sides, and it passes an entity that was renamed or deleted, so a rename, by hand or through `import-ddobuilder`, still needs its row written here before it lands. Rows expire: `cargo lint` and the dataset build fail on a row older than one year or dated in the future, and `cargo run -p ddo-etl -- prune-redirects --data data` deletes the expired ones. Builds we store are rewritten in the change that renames the slug. A build saved in a browser (V8, Phase 5) applies the redirects issued since its recorded dataset version when it opens, so a redirect has to outlast the time a build sits unopened.

## Requirement groups

Plain `[[requirement]]` entries are shorthand for one `all` group. When there are several groups, write every group explicitly in order, including `all` groups between others:

```toml
[[requirement_group]]
kind = "one_of"
[[requirement_group.requirement]]
req_type = "ClassMinLevel"
items = ["Monk"]
value = 12
[[requirement_group.requirement]]
req_type = "ClassMinLevel"
items = ["Sacred Fist"]
value = 12

[[requirement_group]]
kind = "all"
[[requirement_group.requirement]]
req_type = "Level"
value = 21

[[requirement_group]]
kind = "none_of"
[[requirement_group.requirement]]
req_type = "Feat"
items = ["Insightful Fortitude"]
```

The build assigns group indexes by position and requirement order within each group. Do not mix plain requirements and explicit groups for the same owner and phase. A feat's automatic acquisition requirements use `phase = "auto_acquire"` on each requirement row; omitted phase means its ordinary prerequisites. All rows in a group must have the same phase. Nested owners use the same structure beneath their own table prefix.

## Image references

Image fields use exact PNG case without the `.png` extension. Single-kind owners use bare names and reject qualified paths. Optional buffs can use several image kinds, so they require paths from the icons root, such as `icon = "spells/Fireball"` or `icon = "enhancements/spellsinger/SSArcaneAid"`. The latter refers to `characters/enhancements/spellsinger/icons/SSArcaneAid.png` under `data/`. A missing image is omitted with a `[[ddobuilder_correction]]` on `icon` preserving the upstream reference; it is served as null. Export reports unowned PNGs it cannot remove and exits non-zero when it reports a HARD layout problem.
