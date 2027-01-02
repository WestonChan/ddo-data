# Updating from Maetrim's DDOBuilderV2

When Maetrim pushes to [DDOBuilderV2](https://github.com/Maetrim/DDOBuilderV2), his changes come into `data/` through `ddo-etl import-ddobuilder`, a three-way merge done in the database: his previous files (A), his new files (B) and our data files (C) are each built, his delta A→B is applied to C row by row, and the export writes C back as TOML. Nothing we changed is lost; every place both sides changed is a conflict for a person to settle. This page is the step list. The `maetrim-update` agent in ddo-tools follows it; a maintainer can follow it by hand.

## 0. The issue that says he published

`.github/workflows/maetrim-notice.yml` compares his repository with the commit in `data/upstream/commit.toml` every day. When his `Output/DataFiles` differ, it opens an issue here, "Maetrim published new data files", with his commit, the build number in his `BuildInfo.h`, and which files changed (images are counted, not named). It imports nothing and opens no pull request.

- **What to do with the issue:** place it on the board like any other, then follow this page from step 1. His commit in the issue is `NEW`. Put `Closes #<issue>` in the import's commit, which also records his commit, so the next check finds nothing new.
- **When he publishes again before the import,** the check rewrites the title and text of the open issue instead of opening a second one. Write notes in comments, which it leaves alone.
- **When you close the issue without importing,** the check stays quiet about that commit. It opens a new issue for his next one, and for anything of his that is still missing after an import of an earlier commit.
- **When his files match ours again while the issue is open** (he took a change back, or the import's commit had no `Closes`), the check writes nothing. Close the issue by hand.
- **Only issues the check wrote count.** An issue written by hand for the same commit does not stop it from opening its own.
- **To run it by hand,** choose "Run workflow" on the workflow's page. With `dry_run`, it shows the issue in the run's summary and writes nothing. When the check itself fails, its run is red and there is no issue. GitHub turns a schedule off after 60 days without activity in the repository.

`cargo xtask maetrim-notice` makes the decision, and `xtask/tests/maetrim_notice.rs` tests it on a captured list of his changes. The workflow lists the files from a clone without file contents, because GitHub's compare page and API stop at 300 files.

## 1. Check out his two commits

The previous commit is recorded in `data/upstream/commit.toml`. The new one is his `HEAD`, or whichever commit you are importing.

```bash
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
PREVIOUS=$(grep -o '[0-9a-f]\{40\}' data/upstream/commit.toml)
NEW=$(git ls-remote https://github.com/Maetrim/DDOBuilderV2 HEAD | cut -f1)
for sha in "$PREVIOUS" "$NEW"; do
  dir=~/.cache/ddo-data/upstream-${sha:0:8}
  [ -d "$dir" ] || {
    git clone --filter=blob:none --sparse https://github.com/Maetrim/DDOBuilderV2 "$dir"
    git -C "$dir" sparse-checkout set Output/DataFiles
    git -C "$dir" checkout --quiet "$sha"
  }
done
```

Keep the checkouts under `~/.cache/ddo-data/`, not `/tmp`: the import is proven against them, and `/tmp` is cleaned.

## 2. Work in a worktree and commit first

```bash
git worktree add -b import-<new sha prefix> /tmp/ddo-data-import-<new sha prefix> main
cd /tmp/ddo-data-import-<new sha prefix>
```

The import rewrites `data/` in place and git is the rollback, so start from a clean, committed tree.

Both upstream builds read C's grouping definitions, aliases and verified stat-set declarations. Each fully mapped multi-stat Effect uses its unique compatible grouping; missing stat sets get a group, and ambiguous sets stop the normalized build, naming every pair of effects. There is no set-tier collapse fallback. Resolve a new pair from source evidence before importing again. Separate upstream lines join only through a cited `lines` correction; an upstream stat-set change makes that correction stale.

The nine declared stat/type routes load their named definitions from C and run after finished corrections and explicit alias selection. They cover item, augment and socket-option links; the HARD `stat_links_at_routed_types` check uses the same eligibility rule. Set and feat links retain their separate scope. An annotation on an owner absent from A still follows the existing added-owner conflict policy; it is not silently accepted because the annotation is ours.

## 2.5. Look at what he changed first

Before building anything, his git history says what changed and whether an import is worth running:

```bash
git -C ~/.cache/ddo-data/upstream-${NEW:0:8} fetch --quiet origin "$PREVIOUS"
git -C ~/.cache/ddo-data/upstream-${NEW:0:8} diff --stat "$PREVIOUS..$NEW" -- Output/DataFiles
git -C ~/.cache/ddo-data/upstream-${NEW:0:8} diff "$PREVIOUS..$NEW" -- Output/DataFiles/Feats.xml
```

An empty stat means nothing to import. A non-empty one names the files whose entities the wiki review (step 6) should expect to see changed. The diff is his format, line by line; it says what happened, not where it lands in our files. The import (step 3) is what turns it into row and column changes in our schema, rebases the corrections and applies it, so the two are a pair: read the diff to decide and to scope, run the import to apply.

## 3. Run the import

```bash
set -o pipefail
cargo run --release -p ddo-etl -- import-ddobuilder \
  --previous ~/.cache/ddo-data/upstream-${PREVIOUS:0:8}/Output/DataFiles --previous-sha "$PREVIOUS" \
  --source   ~/.cache/ddo-data/upstream-${NEW:0:8}/Output/DataFiles      --sha "$NEW" \
  --data data | tee import-report.txt
```

This page describes the whole import. With `--only` the same command tries a few entries and writes nothing, for work on the import's own code; see [Try a change to the import](#try-a-change-to-the-import).

The command reads [known_amounts.toml](../crates/ddo-etl/data/known_amounts.toml) from the repository root. Pass `--known-amounts PATH` to use a different record. Save the report even when the import exits 2.

**An import never stops at the first problem.** It either finishes and lists every entry that needs a person (exit 2), or it stops with nothing written and lists every problem of the stage it stopped in (exit 1). It builds his previous files and his new files even when the first of the two fails, and reports both. When both fail with the same message, it is printed once, under `building the previous DataFiles and the new DataFiles`; when they differ in any line, each prints its own list. A line about our data names the entity and its data file, and a line about his names the entity, with his file where one entity has one: a line an effect grants and a row the merge cannot place name only the entity. Settle every line, then run it again. Work from the top, because a line can follow from an earlier one (a correction may address what the correction above it writes).

It stops only where it cannot go on. A stop never records the new commit, so the same command can be run again.

| Stop | Why it cannot go on |
|---|---|
| `--previous` is not the recorded commit | His delta would be measured from the wrong files. This is checked first, and alone. |
| `data/` does not build | There is nothing to merge into. |
| `corrections that do not fit`, `correction notes that do not fit` | The correction's upstream value cannot be replayed on his files, so his side cannot be compared with ours. Writing would also record the new commit, and the correction could never be tested against this change again. |
| `wiki facts that do not fit` (a fact naming something he removed, or a wiki-only item or a pack of ours his files now hold under another spelling) | The fact points at nothing in his new files. For the second spelling, one slug can name only one file: rename ours to his spelling. |
| `entries of his files that cannot be written`, `lines of his files that cannot be written` | Something in his XML has no place in our schema. That includes two items that bring both spellings of a retired socket label with no correction between them (`share slug … without a correction joining them`): the two labels would need one slug. |
| `effects sharing a stat set` | A line of his could mean either effect. |
| An identity catalogue problem | See "A row the identity catalogue cannot place", below. |
| `missing image files` (each with the data file that names it), or an image name that differs from his file's | The written files would name an image that does not exist. |
| `references the merge cannot resolve` | A row of his names something the data files no longer have, so it cannot be written. |
| `V1 export is not byte-stable`, `V2 export does not preserve merged authored rows` | The files would not rebuild to the merged database. Both checks are always reported. |

A later stage runs only once the one before it passes, so problems of two stages in one build can still take two runs: reading his files, writing his entries, our corrections, the wiki facts, the images, and the files built from it all are separate stages. Within a stage every entry is tried, but one entry can hold a second problem behind its first: two bad effects on one item of his take two runs.

It finishes the import, writes `data/` and prints the whole report before choosing its exit code. Exit 0 means nothing needs settlement. Exit 2 means at least one `BUFF TYPE DEFINED TWICE`, `CONFLICT`, `ICON CONFLICT`, `DECLINED REMOVAL`, `ICON DECLINED`, `NEEDS RESEARCH`, `NEEDS SLOT TYPE`, `UNREAD HAND-IN`, `KNOWN HAND-IN SETTLED`, `UNCONFIRMED PRICE`, `PRICE DIFFERS FROM TEXT`, `RECIPE LINK NOT PLACED`, `UNMAPPED AMOUNT`, `ANSWERED AMOUNT NOT FOUND` or `KNOWN AMOUNT SETTLED` entry. `data/upstream/commit.toml` records the new commit either way.

## 4. Read the report

The report is complete on its own: a header with both shas, a counts table (one row per table: added, removed, changed, conflicts, declined removals, resolved corrections), then one line per item that needs a person, each starting with the data-relative file:

- `CONFLICT`: he and we both changed the field (or the array, or the correction). Ours stays. The line shows his previous value, his new value and ours. Decide: keep ours (nothing to do), or take his (edit the file to his value and drop the `[[ddobuilder_correction]]` if one carried ours).
- `DECLINED REMOVAL` (exit 2): he removed a row we annotated, edited or still reference. The row stays and the line says why. An upgrade or reason keeps the item it names, so the item's socket remains a carrier of its set. A recipe link alone does not keep an option or set that his changes remove; its placement is reported separately. Other references, including socket-option corrections, can keep a set, and the HARD `socket_option_sets_have_a_carrier` check then requires restoring a carrier or removing or repointing those references before removing the set.
- `BUFF TYPE DEFINED TWICE` (exit 2): his `ItemBuffs.xml` defines one buff type more than once, the definitions differ, and the same definitions were not already in his previous files. The line names the type and shows every definition; our build uses the last, his program the first. Check which one the items that carry the type show in the game. When the last is right, there is nothing to do, and later imports stay quiet until he changes one of them. Three types stood that way when the line was added, at dfd96c44, and are not listed: PhysicalSheltering, Silent Moves and Silver Flame. When another is right, correct the effect in its data file with a `[[ddobuilder_correction]]`. Types whose names differ only by a space are two types, as they are in his program, and each item reads the one it spells. When both give an effect of the same name with different text, the import stops with `effect … has conflicting templates or amount counts` until `[names]` in `effect_map.toml` gives one of them its own name, as it does for the four stances of the level 30 Jidz-Tet'ka bracers.
- `UNREAD HAND-IN` (exit 2) gives the text and reason. Check the vendor, price and source links. More than one hand-in segment or vendor offer on an item or augment gives one error with both counts. If the text contains several hand-ins, the import leaves all the owner's sources alone. This also applies when a second drop label hides a hand-in in an augment description. Correct an inaccurate drop text or source. If both trades are real, deployment waits until the importer supports them. A complete offer can be moved with `cargo xtask move-hand-ins --db PATH` before export.
- `KNOWN HAND-IN` summarizes outstanding counts by issue and reason. These match the known list and need no action on this import.
- `KNOWN HAND-IN SETTLED` (exit 2) means fewer rows remain than recorded. Verify the change, then reduce or remove the entry in `data/upstream/known-hand-ins.toml`.
- `UNCONFIRMED PRICE` (exit 2) means the import kept a price it could no longer verify. The report gives the vendor, the text the price was written for, the current text and the reason. A later edit that is still unreadable leaves the original text in place. Each import reports the price and `vendor_prices_are_confirmed` blocks deployment until you confirm it or an import can read the price again.
  - For one offer, open the item or augment file named in the report. Check the vendor's `[[source.price]]` lines and `is_rare`, correct them if necessary, then delete the `unconfirmed_price_from` line. Editing the price alone leaves it open.
  - Offers with the same vendor, old text, current text and reason share one line. It names the vendor file, the number of offers and each item or augment. For a group, build the database with `ddo-etl build --data data --out offers.db`. Check every affected offer. Correct any prices in `vendor_offer_costs` and clear only the marks you have checked. For example, if you have checked **all** offers from Steps Obliss, run this statement in `offers.db`.

    ```sql
    UPDATE vendor_offers SET unconfirmed_price_from = NULL
    WHERE vendor_id = (SELECT id FROM vendors WHERE name = 'Steps Obliss');
    ```

    Export with `ddo-etl export --db offers.db --out data`, review the diff, rebuild and run `cargo xtask check-db offers.db`.
- `PRICE DIFFERS FROM TEXT` (exit 2) names the differences in vendor, price or rarity. Check `is_rare` even when the price cannot be read. The import changes price and rarity together only if no price was stored or both matched the previous text for this trader. For a marked offer, it uses the text in `unconfirmed_price_from` for that comparison. If either was changed by hand, the import keeps both. Correct the offer or the drop text. A change of trader also leaves the original price marked for confirmation.
- `RECIPE LINK NOT PLACED` (exit 2): an authored `[[recipe.upgrade]]` or `[[socket.option_without_recipe]]` no longer fits after his changes. The line names its file, recipe when present, item, option, current choices and refusal; a reason also includes its full text. Every refused row is reported in the same run. The import writes the other changes and omits the refused row. Restore or repoint the fact through the data pipeline, or confirm that it no longer applies. Keep the report until every line is settled: the omitted fact is no longer in the written files. A socket that gains a set also needs an option on its upgrade link; the import reports the old link instead of guessing one.
- `RESOLVED CORRECTION`: he moved to the value our `[[ddobuilder_correction]]` holds. The correction has done its job; delete it so the file no longer records a difference that is gone.
- `NEEDS RESEARCH` (exit 2) asks for one of two checks.
  - If several hand-ins have become one or none, the import kept the existing sources. Compare every source in the named item or augment file with the new text. This notice appears only on the import that ends the ambiguity.
  - An adventure pack he added has no `update` or `released`. It landed in a folder named only by its slug. Read [Modules and updates](https://ddowiki.com/page/Modules_and_updates), add `update`, `released` and a `[[citation]]` to its `pack.toml`, then rebuild through the database (`build --data data --out ddo.db`, `export --db ddo.db --out data`) so the folder gets its update tag.
- `NEEDS SLOT TYPE` (exit 2): an item he added carries a retired socket label: one that an `item_socket` correction of ours relabels or removes and that our data no longer declares as a slot type. Today those are his spellings of the five labels his data shares between crafting systems and ours splits by system (the two Attuned by Heroism tiers, Upgradeable Item, and Upgrade tiers 2 and 3). The item is written with its socket, its option set and his label, and the HARD `socket_labels_are_owned_or_declared_not_crafting` check fails until it is settled. Choose the system from the item's recipe or source, add an `item_socket` label correction like the other carriers of that label (`upstream` his label, `qualifier = 'option "…"'` naming the option as our data calls it), point the socket's `slot` at that system's type, and remove the retired type again. Settle it before the next import: once our data declares the label, a later import no longer treats it as retired. When he renames the option a split socket's correction names, the import keeps our socket array, option set and correction and reports a `CONFLICT` for the correction and for the array; re-address the qualifier to his new option.
- `ICON CONFLICT` / `ICON DECLINED` (exit 2): both sides changed an image's bytes, or he removed one we still reference. Ours stays.
- `WIKI-ONLY ROW REPLACED`: his new files hold an item, augment, quest or adventure pack that only our data had, under the same name. His row takes over and keeps our citations and the values he leaves blank. Its effects and sockets become his, so compare them with what our file held; an effect only that row carried shows as `REMOVED`.
- `CHANGED UPSTREAM, ABSENT IN OURS`: he changed an entity we deleted. Nothing was applied; the line is for the record.
- `BLANKED UPSTREAM, OURS KEPT`: he emptied a value he used to have. His blank never erases ours, so ours stays. Check whether the value is still right.
- `UNMAPPED AMOUNT` (exit 2) names a nonzero amount from his new files that our rebuilt data does not grant or correct. The line starts with the owner's data file where one exists, otherwise with `effect_map.toml`. The inline table identifies the row. The reason follows the dash. A conflict that keeps our number can also leave his number unmapped.
  - The report offers a block to paste for each eligible correction on the owner or one of its effects. Each block names the correction and every file that carries it. Paste the same entry in each of those files. If no correction qualifies or the entry would fail validation, for example because his effect type is empty, the amount appears alone. Check which change accounts for the difference before using a block.
  - “our correction does not record the change it made” means the recorded upstream or replacement value differs from the one the build used. Check his original value and the current game line, then update the correction’s `upstream` or the corrected line as appropriate.
- `ANSWERED AMOUNT NOT FOUND` (exit 2) names the correction's file and an entry that no longer fits. Check for a changed or missing amount, a field listed in `without` that now has a value, fewer copies than `count`, a match to several different rows or a stat the amount does not reach. Update or remove the entry. A new number can also appear as `UNMAPPED AMOUNT` even when the correction's `upstream` followed his change.
- `KNOWN AMOUNT` groups warnings by task and reason. Follow the link to the issue and look up its rows in the record. These warnings leave the exit code alone. Running an import never adds to the record.
- `KNOWN AMOUNT SETTLED` (exit 2) means the recorded row now has a grant or correction, changed, disappeared or occurs fewer times. Check the source and remove the entry or reduce its count. A changed row can also appear as a new unmapped amount.
- **Amounts left out for listed reasons** counts each effect type with a reason in `effect_map.toml`, including rows on skipped owners. This summary leaves the exit code alone.
- The mapping audits (`UNCLASSIFIED BUFF TYPE`, `PARTIALLY MAPPED EFFECT`): his XML uses a buff family or effect target that `crates/ddo-etl/data/effect_map.toml` does not map. They never change the exit code. Map them there when the effect matters.
- `UNMATCHED SET TIER PROSE BONUS`: an exact prose-vocabulary entry matched A but stopped matching B. Check the changed tier before accepting its replacement prose.
- `NEW EFFECT HOME`: a named effect new to his files took its home bonus type from its carriers. Check it against the tooltip, and declare the home in its file if the carriers chose wrongly.

### Settle an amount

Check the line on the identified owner against the game. Map the effect or add a cited line granting the same stat, number and bonus type where specified. A text effect must show the number in its slot or as a constant, with the same type where the line has one. An enhancement bonus must match the item's enhancement bonus. A definition is checked on each surviving item using it, with that definition's own type and value slots.

When the game differs, cite the correction and give it the value it replaces as `upstream`. Only corrections that change a granted number or bonus type, remove a grant line or replace one can list answers. These include changes to a default, constant, scale or rounding rule and the removal of a duplicate bonus. A rename, alias, level change, addition or regrouping of unchanged grants cannot answer an amount. List each amount the correction answers. Put the printed block inside the matching correction, after its fields and before the next correction. For example, a change of bonus type on an item can answer his first value like this.

```toml
[[ddobuilder_correction.answered_amount]]
effect = "Value1"
amount = "30"
buff = "RepairAmplification"
```

For a feat the header is `[[row.ddobuilder_correction.answered_amount]]`. Repeat the block for each distinct amount. In a sequence of changes put the answer on the step that starts with his number. The import checks that the correction acted and that the rebuilt database records both values the build used.

- Copy `effect` and the quoted `amount` from his row. Include `buff` for a buff value. Omitted fields are ignored. If the entry fits two different rows anywhere the correction applies, neither is settled. Add a distinguishing field such as `bonus`, `damage` or `rank` from the inline table.
- To require an absent or empty field, use `without`. For example, `without = ["rank"]` distinguishes an unranked amount from the same amount at rank 2. If he later adds a rank, the entry stops matching. Use only optional source fields, such as `bonus` or `items`, and leave their values out of the entry. Omit unused optional lists. An empty optional list, including `without = []`, fails the build. Lists inside `dice` are part of its identity and may be empty.
- Leave out `owner` to answer the same amount on every owner of the correction. If one owner loses it, the report names that owner. When the amounts differ between owners, keep the printed `owner` to answer just that owner's amount. A tier includes its equipped count and a shared choice is checked on each item. For a definition use its printed label, for example `owner = 'definition "Alpha" 1'`. On an effect's correction this covers every item still holding that effect. If he typed the numbers on the items, give the effect's correction one entry per item with its printed owner, for example `owner = "item ship-kickers"`.
- Use `count = 2` for two identical copies on the same owner. The default is one. Review extra copies before increasing the count.
- When one amount reaches several stats, list only the ones this change answers, for example `stats = ["Search", "Spot"]`. Each stat must have a grant or an answer. Check that the block lists the right stats before pasting it.

If an effect type should never produce a line, give the type a reason in the effect map.

The report keeps the original spelling of a number that cannot be stored exactly. Nonfinite values, whole numbers beyond ±2^53 and decimals that fail to round-trip leave the line without that number and the corresponding modifier amount list empty.

To defer a row to an open issue, copy the entire `{ … }` from the report into that task's `rows` array, add a comma and keep the lines sorted. Replace the old count when another identical copy appears. The [record format](../crates/ddo-etl/data/README.md#known_amountstoml) has an example. Recheck against the same input using a clean copy of the pre-import data. Clear the task's rows before closing the issue.

### Resolve corrections

A correction whose target he changed is a `CONFLICT` on the import that meets it and is unsettled until a person acts. When the target of a `lines`, `alias`, `effect`, socket `label`, socket `remove`, effect-stat `remove` or bonus `bonus_type` correction is gone, the import records `no such bonus` as the correction's `upstream`. Later imports pass it with no error and no report line; the HARD `corrections_have_a_target` check fails `check-db`, and with it CI and the deploy, for as long as one is recorded, until the correction is re-addressed or deleted. The stale value says why: `no such bonus` when the target is gone (including the option naming a socket relabel), both links when he added our replacement's destination beside its source, the hold (`held: …`) when a line split could not run, every match when the target became ambiguous. For a socket relabel, his socket and replacement option are kept; re-address the qualifier to his new option and restore `upstream` to his label, or delete the correction. Corrections on owners that share a name apply to all of them or to none: when his rows for those owners disagree, every owner stays at our value and the import reports one `CONFLICT`. Malformed data of ours (a qualifier that never addressed anything, a broken merge or split contract) stops the import, and so, until WestonChan/ddo-data#48 turns them into conflicts, do these upstream changes: deleting an owner we correct, giving same-named owners different values in a field that is not a bonus, creating a duplicate socket or option address, removing a bonus under a `value` or `remove` correction, removing an item effect under a `bonus_type` or `remove` correction, and re-adding a bonus or socket that an alias, bonus-type or socket-label correction recorded as missing. For a removed bonus or item effect, delete the correction and import again. For a restored target, delete the correction, import, then add it again if it is still wanted.

His colour tags (`{colour=#228B22}Verdanite{/colour}`, for his program's tooltips) are dropped as any of his files is read, and the words stay. How a word is coloured is for the site to decide, so his colours are never data. A tag in another form stops that build and is named; teach `text_without_colour_tags` in `crates/ddo-etl/src/xml/mod.rs` the new form.

His descriptions lose whitespace before a closing parenthesis as they are read, and the HARD `effect_descriptions_have_no_space_before_closing_parentheses` check keeps it out; no per-effect override is needed for it.

Stat wording rules come from the typed declaration in `ddo-model`; an import never changes them from carrier counts. New-stat and majority-type audit lines are information for a wording review. Named effects and groups keep their own nonredundant home types in their files.

How his values meet ours:
- **His blank never erases ours.** In both of his builds, a value he leaves empty (NULL or empty text, but not 0 or false) is taken from ours before the comparison. A value he adds where his file was blank is applied as his change.
- **Item upgrade links and option reasons are ours.** The three-way comparison leaves their tables out. Inside the merge transaction, their item, socket and option names are read before arrays change, then placed again through the same rule the data build uses. A reordered socket keeps its links and reasons. An item named by either is kept when he removes it, with `DECLINED REMOVAL` naming the reference. An option or set is not kept merely for one of these links: a missing or ambiguous destination becomes `RECIPE LINK NOT PLACED`.
- **A line of ours beside his silence stays.** A crafting choice can carry an effect link his file does not map. The import compares the choice's whole effect array: while his side has none, ours is kept without a report. If he adds the same lines, nothing is reported. If he adds different ones, it is a `CONFLICT` and ours stays until you settle it. If he removes the choice, it is a `DECLINED REMOVAL`. If he changes only the raw `modifier` amount under a typed line of ours, the modifier is updated and nothing is reported: `crates/ddo-etl/tests/crafting_choice_lines.rs` then fails, naming the line.
- **Five quest columns are always ours.** These are free-to-play, legendary level, zone, quest giver and flagging (`OURS_ONLY_COLUMNS`), because his files never carry them.
- **A merge of several of his spellings is one correction.** It is a single `[[ddobuilder_correction]]` whose `upstream` lists them all, for example the heroism socket labels. Two separate corrections with the same target fail the build.
- **The 12 SunAndMoon gems are corrections.** His descriptions for them end in "Drops in: ?", and each carries a description correction with the wiki's drops line. When he edits one of those descriptions, the correction goes stale and is reported as a `CONFLICT`. An edit of any other field of those gems applies cleanly.

Every edit after the import is an ordinary data-file edit: change the TOML, add the `[[ddobuilder_correction]]` or `[[citation]]` that records why, rebuild.

## 5. Prove it

The HARD `socket_option_sets_have_a_carrier` check must pass: restore a carrier or remove or repoint each carrier-less set's references, then remove the unused set.

An import changes the whole tree, so it runs the full suite once at the branch's tip and never leaves it to CI. Hold the lock `suite-ddo-data-full` around the first and last commands below ([`AGENTS.md`](../AGENTS.md), under Board).

```bash
cargo xtask round-trip --data data
cargo run --release -p ddo-etl -- build --data data --out ddo.db
cargo xtask check-db ddo.db
cargo xtask validate-api --db ddo.db --all-details
cargo xtask wiki-tooltips --db ddo.db
cargo xtask upstream-parity --source ~/.cache/ddo-data/upstream-<new sha prefix>/Output/DataFiles --data data
curl -sf https://ddo-data.fly.dev/v1/dump.sqlite -o deployed.sqlite
cargo xtask check-redirects --db ddo.db --deployed deployed.sqlite
cargo test --workspace && cargo lint && cargo fmt --all --check
```

`wiki-tooltips` or `check-db` may flag his new content itself (a tooltip line the golden set does not know, a quest without a pack). Those are findings about his data, handled by the same rules as any other build, not by the import.

`upstream-parity` uses the import's normalized upstream build and compares definitions, owner links, `effect_aliases` and `modifiers` with C. Review every new difference against the saved baseline. `effects_sharing_a_stat_set` is HARD and also enforced by the data build. `deferred_line_splits_are_live` checks the two issue-backed Melancholic Converter exceptions; their mixed-type split mechanism belongs to WestonChan/ddo-data#72. A missing owner or a resolved exception fails the check instead of silently retaining an allowance.

`check-redirects` names an entity that kept its name but is now served under a new slug with no redirect, and the deploy stops on it. It does not catch his renames or deletions: an entity whose name changed or vanished passes, and so does a name that is not unique within its kind. So act on the renames the import report lists: each is a `[[redirect]]` row in `data/redirects.toml` (`kind`, `from` the old slug, `to` the new one, `since` today), written before landing, and it lasts one year. A deletion (the report's `REMOVED`) needs no row; its slug answers 404, and a `[[retired]]` row fails the build. A renamed enhancement tree covers its selections. If the build instead fails because a redirect's `to` no longer exists (he deleted the target), retarget the row or delete it.

A crafting system's file holds no ingredients: each ingredient is its own file, shared by the systems that use it. A correction to a socket option lives on the socket option set's file, not on the item.

## 6. Review his changes against the wiki

`git diff --stat main -- data` and the report's counts say which entities changed. For each changed or added item, set, feat, spell, enhancement or class, a reader checks the ddowiki page and records what it finds in the entity's own file: a `[[citation]]` for a fact the page confirms or adds, a `[[ddobuilder_correction]]` (with `kind`, `field`, `upstream` holding his value, `reason`, `url`, `read`) where the page shows his value is wrong and ours should differ. In ddo-tools the `wiki-reader` agent reads item pages and `wiki-reader-tables` reads table-shaped pages; `maetrim-update` dispatches them from the report. Rebuild after their edits; the build names any file that does not validate.

## 7. Commit and land

Two commits: the import (`Import DDOBuilder <short sha> into the data files`, body: the report's counts and every line that needed a decision, with what was decided) and the wiki review (what was read, what was recorded). Then from the main checkout: `git merge --ff-only import-<sha>`, push, and the deploy workflow builds the API from `data/`. Remove the worktree and the branch.

## Try a change to the import

Whoever changes the import's code can try it on a few entries between whole runs:

```bash
cargo run --profile incremental-release -p ddo-etl -- import-ddobuilder \
  --previous "$PREVIOUS_FILES" --previous-sha "$PREVIOUS" \
  --source   "$NEW_FILES"      --sha "$NEW" \
  --data data --only items/ship-kickers --only set_bonuses/legacy-of-lorikk
```

`PREVIOUS_FILES` and `NEW_FILES` are `Output/DataFiles` folders as in step 3. When he has published nothing since the recorded commit, copy his recorded files, edit the copy and pass it as `--source`.

- **Naming an entry:** `<kind>/<slug>` as the report prints it, for every kind the import merges. The kind is the table's name. A wrong kind is refused at once with the list of kinds, a wrong slug after his files are built, with the nearest ones. `effect_tier_groups`, `item_materials`, `triggers` and `weapon_proficiencies` have no slug, so use the slug their name would have.
- **What it prints:** the lines the whole import prints for those entries, and the change to each entry's record in the data files. It runs the whole import up to the merged data and its export check, and the choice only filters what is shown, so it gives the import's own answer. An enhancement's line is also its tree's, and a correction's line is for every entry that carries it. A `RECIPE LINK NOT PLACED` line is for the crafting system whose file holds the recipe, not for the item it names.
- **What it leaves out:** it does not merge images, and it stops on a missing image only when a chosen entry's record names it. The closing lines count the report lines it did not show, say how many of them would need settling, and name the categories it did not look for. They also say when the export check failed for something you did not choose, or an entry you did not choose names a missing image, because the whole import would stop there.
- **Exit codes:** 0 when nothing shown needs settling, 2 when a shown line does, 1 on a stop. Any other problem that stops the whole import before the merged data is ready stops a trial too, whichever entry causes it.

It never writes to `data/` and never records a commit. A clean trial does not stand for a clean import: **run the whole import on his real files once before a change to the import lands.**

## When his build fails

His XML is built with the wiki facts and corrections the data files hold. In his new build (B), wiki facts naming something he removed stop the import at "building the new DataFiles", one line each with the data file holding the fact. Settle missing facts in their files: remove or repoint the fact, and run again. In the previous build (A), such a fact is left out with no report line, because Maetrim's previous files predate names the data files already use. A `[[ddobuilder_correction]]` whose owner only his new files have is left out of A the same way, so a row he adds can be corrected in the import that adds it: put the row and its correction in our file before the run. B still stops on an owner his new files do not have. A `missing image files` stop lists every image his XML names and his folders lack: add an icon-null correction like the ones `docs/data-icons.md` lists.

`[[recipe.upgrade]]` and `[[socket.option_without_recipe]]` rows are not wiki facts passed into either XML build. Their placement is checked after merging. A missing recipe, item, socket or option, an ambiguous socket, or a newly populated set on a link without an option is reported as `RECIPE LINK NOT PLACED` after the files are written, rather than stopping at the first row. The import preserves every link it can place and reports the others in the same run, including the original reason text. The retired `[[recipe.set_option]]` form fails the data build.

### A row the identity catalogue cannot place

`crates/ddo-etl/data/xml_identity.toml` gives his same-named rows their variants, and the rows that have them their removed entries and citations; the README beside it says how a row finds its entry. Where a row sits in his files plays no part, except the order of two rows that share a name and description (the swap below), so his adding, inserting or removing other rows changes no identity and needs no action. Three messages stop a build of his files, each naming the table, the rows and the catalogue entries.

A build finds every row the catalogue's entries cannot place, in every table, before it stops. One problem prints as its message alone; several print under a first line `N XML identity problems:`, one message per line. Settle every line, then run again. The import builds his previous files (A) and his new files (B) and reports both.

Before it writes any row, a build checks the catalogue itself and stops on three more messages, which name the entries and print the same way, alone or under that first line: `… described entry … has no variant. Give it a variant.` for a feat or augment entry with a `description` and no `variant`, or one with no ASCII letter or digit; `… entries […] share description … and slug …. Give each entry its own variant.` for entries of one table, name and description whose variants give the same slug (`Standard` and `standard` do); and `… entries […] share upstream_id N. Give each entry its own upstream_id, using the next number above this table's largest.` for entries of one table with the same `upstream_id` (when they share a name and description, the `upstream_id` bullet under `entries without rows …` below says which keeps the lower number). Each means an entry is written wrong, most likely one just added for a settlement below: correct it as the message says and run again.

A few stops are outside these messages and come one at a time. Two of them mean two feats share a name and no entry tells them apart: `UNIQUE constraint failed: feats.slug` when the catalogue holds no entry of that name, and `feats slug collision` when it holds some, each with its row, and two more rows of the name are claimed by none. Such feats are placed by entries with a `variant`, as `Eschew Materials` is. The others are the messages at the end of this section.

**`entries without rows […]; rows without entries […]`.** He changed the description of a catalogued row, or replaced the row. Add an `[[entity]]` for each row the message lists as without an entry, with his new text as its `description`, and run the import again:

- The same row with new text: give the new entry the old entry's `variant`, `removed` and `citation` rows. His change then arrives as a description change on one slug.
- A different row in its place: give the new entry a new variant. The import removes the old slug and adds the new one.
- Give each new entry the next number above the largest `upstream_id` of its table; the build stops on the third message above, naming both, when two entries of a table share one. It only orders entries that share a name and description. When two new entries share a description (he reworded both rows of an identical pair alike), the lower `upstream_id` goes to the entry taking the variant of the old entry with the lower one: that is his earlier row, the one with the lower row id in the message.
- Keep the old entry for every run of this import. His previous files (A) still hold the old text, and the previous build matches it with the old entry. Once the import has written `data/` it has recorded the new commit and refuses another run with the same `--previous`; if you roll `data/` back with git to run it again, put the old entry back first.
- `cargo test` checks every entry against a build of `data/` (`overlay_identity_catalog_matches_data_rows`, which `cargo lint` runs too), and that decides what happens to the old entry after the run whose output you commit:
  - The same row with new text: both entries resolve to one slug, so the old entry may stay. Delete it only if the suite stays green without it: a test fixture that still holds his old text needs it. A kept old entry has no row in his files. If they later hold a row with the old text again, beside the row with the new, the build stops on the third message below; when the rows that come back with the old text are not as many as the old entries with that text (one row of an identical pair, say), it stops on the count message instead, and that paragraph says how to fit the claim.
  - A different row in its place: the check fails on the new entry until the import has written its row, and then on the old entry, whose slug has left `data/`. Delete the old entry before the proofs of section 5. If a test fixture still holds the old row, trim that fixture again from his new files, or drop the row from it, in the same commit.
- When the row without an entry is a wiki-only row of ours (we changed the description in our own file), both builds read the same text, so edit the entry's `description` in place. `cargo test` and `cargo lint` fail on that difference before any import does (`overlay_identity_catalog_matches_data_rows`), so the file and its entry change in one commit.
- Five names the catalogue holds with a description have rows in the tests' inputs: `Eschew Materials`, `+5 Fortitude Save`, `+1 Exceptional Will Save` and `Lay on Hands` in fixture XML, and `Essence of The Masque` in rows the tests build themselves. If a test fails once you add an entry for one of them, that test is stating the catalogue's shape for the name: restate what it expects from the name's claims, as `identity_problems_include_surplus_feats_and_reworded_augments` does. The suite passed once with a settlement's entry added for each of the five, and nothing repeats that run.

**`N rows named … share description … but … holds M entries for them`** (for one, `1 row named … shares description …` and `holds 1 entry`). His files hold more or fewer rows of one name and description than the catalogue has entries for. He added a row with the name and description of a catalogued one, removed one row of a pair the catalogue holds as identical, or changed the description of one row of such a pair alone (the message then also lists that row, after `Unclaimed rows of this name:`). The identical pairs are nine feat names: `Eschew Materials`, the seven dark gifts with their alter forms, and `Watchful Eye`. When his previous files hold rows with that description too, no catalogue edit lets the import run: one catalogue serves both of the import's builds, the counts must agree in each, and nothing in an entry says which of two identical rows is which. Stop there and take it to the maintainer. What unblocks it is a field on the entry that tells such rows apart from his own data (the feat's `<Group>`), which is not built: WestonChan/ddo-data#108. When his previous files hold no row with the description the message names (a claim kept from an earlier description change whose text has come back), fit the claim to his new files instead: as many entries as the message lists rows, each with a variant whose slug no other entry of that name has.

**`entries with rows […] share slug …`.** Two entries of one name and variant both have rows. That is an old entry kept after a description change (above) whose text has come back: his files hold a row with the old text beside the row with the new. It happens in feats and augments only, because the other catalogued tables allow one row to a name. Do not delete the old entry: its row would be left with none. As the message says, the entry whose description his previous files hold keeps the variant, and each other entry it lists takes a variant whose slug no entry of that name has (a variant differing only in case gives the same slug), each entry of an identical pair its own. If his previous files hold neither description the message lists, the variant stays with the row `data/` already has under that slug: keep it on the entry you added in this import for a row he reworded, if there is one, and otherwise on the entry whose description our file under that slug holds. If our file corrects that description, compare the entries with it as it reads with each `[[ddobuilder_correction]]` on it undone, its `upstream` text put back. Then run the import again. The returning rows arrive as additions under the new variants, and the slug stays with the row that already has it. The check against `data/` is red on the re-addressed entries until the import has written their rows. A test fixture that still holds the old text then builds its rows under the new variants, so trim it again from his new files in the same commit. The rule across these messages: delete only an entry no row carries, and give an entry whose row has come back a new variant.

One change of his passes with no message. If he swaps the two rows of an identical pair, their identities swap, because only their order tells them apart. After an import that changes `Feats.xml`, `Races/DarkBargainer.race.xml` or `Classes/Epic.class.xml`, check that each of those feats still carries the `<Group>` its variant is named after (`eschew-materials-standard` has Standard, the `-dark-gift` rows have Dark Gift, `watchful-eye-epic-feat` has Epic Feat).

Three more messages mean a row was given an id from the wrong range, never something he did: `wiki-only row … has id …, below 1000000`, `Maetrim's row … has id …, in the range kept for wiki-only rows`, and `… hashes to …, below 1000000; give the row a variant`. His rows are numbered from 1 and a wiki-only row takes a hash at or above 1,000,000, so that no number of rows he adds can reach one of ours. The first two are a defect in the code that writes the row; the third is settled as it says. A fourth message is a defect in code too: `… row N retains provisional XML slug …; fix the code that writes the row`. While a build of his files writes feats and augments, a row the catalogue's entries cannot place takes a slug holding `:provisional:`, so that the build reaches the messages above and names the row. An augment the entries place holds one too when a `remove` correction of ours deleted a row written before it, one of its claim or one holding its entry's slug: that is not a defect, and the row builds under its entry's slug. Our corrections cannot remove a feat, so a feat the entries place holding one is always a defect. If one of those messages lets a feat, or an augment they cannot place, through, slug assignment stops on this one when it comes to replace the row's slug, and it ends with a scan of every table's slugs for a copy made while the row was written, such as a feat's stance slugs.
