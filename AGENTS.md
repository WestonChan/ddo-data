# ddo-data

Rust workspace that turns Maetrim's DDOBuilderV2 data files into SQLite and serves it as a read-only HTTP API. This file is the instruction set for every coding agent working here (Claude Code, Codex, and others that read `AGENTS.md`). Rules that apply to one folder live in an `AGENTS.md` inside it:

- [`data/AGENTS.md`](data/AGENTS.md) — the data files: what a file holds, changing one file or a group, wiki facts and corrections.
- [`crates/ddo-etl/AGENTS.md`](crates/ddo-etl/AGENTS.md) — the ETL: file kinds, record registration, typed mapping, and the import of Maetrim's XML.
- [`crates/ddo-api/AGENTS.md`](crates/ddo-api/AGENTS.md) — the API: where the surface is, item slot classification, route documentation, list parameters, value vocabularies, examples and versions.
- [`xtask/AGENTS.md`](xtask/AGENTS.md) — repo tooling: the integrity checks behind `check-db`.

Before editing a file, read every `AGENTS.md` between the repo root and that file's folder. Claude Code loads them by itself when it reads a file in that folder; Codex loads only those from the root down to its working folder, so read the rest yourself. There is no `CLAUDE.md`: with one present, Claude Code stops reading `AGENTS.md`. `xtask/tests/agent_instructions.rs` fails on a `CLAUDE.md` anywhere, or a nested `AGENTS.md` missing from the list above.

## Quick Reference

```bash
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"   # cargo is keg-only on the maintainer's Mac
cargo test --workspace
cargo xtask dev --port 8089          # Build and watch authored data; retain the last good API on failed rebuilds
cargo xtask verify                  # Format, lint, workspace tests and release build with logs and a JSON report
cargo lint                          # retired mapper identifiers, clippy -D warnings, the data-file checks (citation fields, column coverage, field names, stat homes, redirect expiry against today's date, unpopulated columns, then schema and template drift), the API contract and scale guards (list-parameter docs, pack query count, the vocabulary-filter contract), then the no-comments check; what CI runs
cargo fmt --all --check
cargo xtask no-comments --fix       # strip every comment and doc comment
cargo xtask refresh-examples        # rebuild crates/ddo-api/docs/examples/v1 from a build of data/ (or --db PATH)
cargo run --release -p ddo-etl -- import-ddobuilder --previous DIR --source DIR --data data   # merge Maetrim's new DataFiles into the data files (docs/update-from-maetrim.md); the only command that reads his XML
cargo xtask check-db ddo.db         # run the integrity checks on a built database; fails on any HARD check
cargo xtask validate-api --db ddo.db --all-details  # validate every served response against its schema (the deploy runs it)
cargo xtask wiki-tooltips --db ddo.db               # compare served lines with the wiki golden set in xtask/data/tooltip_golden.json; fails on an unrecorded mismatch (the deploy runs it and fails on a mismatch; an upstream text change arrives through import-ddobuilder, where it is reviewed first)
cargo xtask check-redirects --db ddo.db --deployed deployed.sqlite   # fail on a redirect row older than one year or dated in the future (--today overrides the date), and (with --deployed, a downloaded live /v1/dump.sqlite) on an entity that kept its name but changed its served slug without a row in data/redirects.toml; names not unique in their kind, renames and deletions pass; the deploy runs it
cargo run -p ddo-etl -- prune-redirects --data data   # delete redirect rows older than one year
cargo run -p ddo-etl -- build --data data --out ddo.db   # the database from the data files; the only build there is
DDO_DB_PATH=ddo.db ICONS_DIR=icons cargo run -p ddo-api
```

## Orientation

The [development guide](docs/development.md) covers these commands, optional full-data verification and the frontend connection.

This is the data half of a two-repo project. The site is `ddo-tools`, a sibling directory under `~/Documents/Personal Projects/` (GitHub `WestonChan/ddo-tools`, live at https://ddo-tools.com, its own `AGENTS.md`). This API is live at https://ddo-data.fly.dev (Fly app `ddo-data`, region `ord`, suspends to zero between requests; `/v1/docs` is the OpenAPI UI and `/docs` redirects to the latest version, `/v1/version` reports the dataset SHA and row counts).

**Data flow.** `data/` (the TOML data files, one per entity) → `ddo-etl build --data data` → `ddo.db` (~14 MB SQLite, schema from `ddo-model`) → `ddo-api` serves it read-only with strong ETags → `ddo-tools` reads it over HTTP through `src/lib/api/`. Maetrim's DDOBuilderV2 `Output/DataFiles` enters only through `ddo-etl import-ddobuilder` (`docs/update-from-maetrim.md`), which merges his changes into the data files. Every response is immutable for a deployment. Successful responses are cacheable for five minutes (`public, max-age=300, stale-while-revalidate=3600`, the same for `/v1/dump.sqlite` and `/icons/`, whose URLs carry no version) and then revalidate against the ETag, which hashes the dataset SHA, the API commit, the path and the query, so a deploy is visible within minutes; `/v1/version` is `no-cache` (always revalidated) and every 4xx and 5xx is `no-store`, all set in `crates/ddo-api/src/cache_policy.rs`. `/health`, which Fly's health check reads, sets its own `no-store`, sits outside the ETag layer so it never answers 304, and never reads the database.

**Deploying.** Only through `.github/workflows/deploy.yml` (every push to `main` except Markdown-only ones, or `workflow_dispatch` with `force`): it reads the dataset commit from `data/upstream/commit.toml`, skips if the live `/v1/version` already reports both this commit (`api_commit`, baked in at build time from `DDO_API_COMMIT`) and that dataset commit, builds `ddo.db` and the icons from `data/`, checks row-count floors (crafting: 45 systems, 3,000 recipes, 350 ingredients), runs `check-db` (a HARD failure stops the deploy; only `vendors`, `events` and `crafting_recipe_group_effects` may be empty), `validate-api` and `wiki-tooltips`, downloads the live `/v1/dump.sqlite` and runs `check-redirects` against it (an entity that kept its name but is served under a new slug with no row in `data/redirects.toml` stops the deploy; a rename or a deletion does not), and runs `flyctl deploy --remote-only` with the `FLY_API_TOKEN` secret. Nothing in the deploy or CI reads Maetrim's repository. The `Dockerfile` copies prebuilt artifacts, so `fly deploy` from a laptop does not work; `fly status -a ddo-data` is fine for inspection.

**Local API for the frontend.** `DDO_DB_PATH=ddo.db ICONS_DIR=icons PORT=8089 cargo run --release -p ddo-api`, then `VITE_API_URL=http://localhost:8089` in `ddo-tools/.env`. Icons come from `cargo run -p ddo-etl -- icons --out icons`.

**Try limits and read in bulk against a local API, never the live one.** How many values a filter takes, the largest page, an unusual combination: run these against the local API above, since the live one is a single small machine and one slow request makes it slow for everyone. Hanging up does not help, because the query runs on without its caller. The server stops a database read after 10 seconds (`QUERY_TIME_LIMIT` in `crates/ddo-api/src/main.rs`), answers 503 and logs the request; it also answers 429 past five requests a second. `cargo xtask dev`, the tests and the other `xtask` commands set neither limit. The same goes for reading a whole list page by page or many details in a row: ask those questions of a local build. Against the live API, send only a few ordinary requests, such as checking a deploy. If an answer from it slows down while you work, stop and tell the maintainer.

**Where upstream is.** Only `ddo-etl import-ddobuilder` reads Maetrim's XML, through its `--previous` and `--source` directories. `build`, `icons`, `export`, `refresh-examples`, `check-db`, the deploy and CI all read `data/`. `upstream/` is a gitignored checkout of his repository, kept for preparing an import (see `docs/update-from-maetrim.md`). A `git worktree` of this repo has none, so point the import at a checkout of each commit, for example `~/.cache/ddo-data/upstream-<sha>/Output/DataFiles`.

**Planning.** What is planned, in progress and done, for both repos, is the [DDO Tools project](https://github.com/users/WestonChan/projects/2): one epic per phase (a parent issue labelled `epic`), each chunk a sub-issue in the repo it touches, board order as priority order, and the next work in **Ready**. Read it with `gh project item-list 2 --owner WestonChan --format json`, the data-side epics with `gh issue list -R WestonChan/ddo-data --label epic`, and one with `gh issue view <number> -R WestonChan/ddo-data`. `ddo-tools/docs/architecture.md` is the design record and spec for the V-series (how the data files, the import and the API came to be), not a tracker.
- **Write to it** when work is agreed: `gh issue create -R WestonChan/ddo-data`, as a sub-issue of its epic, added to the project. No scratch TODO files or TODO comments for work that belongs on the board.
- **Place every new issue in order; never leave it appended** (`gh project item-add` puts it at the bottom). The sibling checkout's `scripts/project-place.sh <repo> <issue> <repo> <issue to follow>` does it. A fix or minor task spawned by the current work goes right after the current task. Anything bigger needs the maintainer's choice of priority: ask, showing where similarly sized tasks sit on the board. The full rule is in `ddo-tools/AGENTS.md` under Planning.
- **Give every new issue its real status: Ready whenever it can be, Backlog only for a stated reason**, never the project's default. Ready means an agent could start it today (goal and done stated, no open blocked-by link, no pending maintainer decision, nothing it builds on still in progress, no in-progress item rewriting the same files); anything else is Backlog with the reason as a blocked-by link. An epic is In progress or Ready when any chunk is, unless it has an open blocked-by link, which keeps it and its chunks in Backlog. When an issue closes, move the chunks it was blocking to Ready if nothing else blocks them. The full rule is in `ddo-tools/AGENTS.md` under Planning.
- **Move the status as the work moves** (Backlog, Ready, In progress, Done): the sibling checkout's `scripts/project-status.sh <ddo-tools|ddo-data> <issue number> <status>` does it, and closing the issue sets Done. The orchestrator runs it and puts the issue's text in a sandboxed implementer's brief, since Codex's sandbox cannot reach the private project.
- **Close the issue in the same commit that ships the work**, with `Closes #N` (or `Closes WestonChan/ddo-tools#N`) in the message; close the epic with its last sub-issue.

## Board

The facts the `wstack:board-manager` skill reads from this repo. The skill holds the method. One board covers both repos and its project name is `ddo-tools`; where the board is, its commands and rules, and which quick fixes go first are in `ddo-tools/AGENTS.md`, under Planning and Board.

- **Lane `schema`:** `SCHEMA_VERSION` (`crates/ddo-model/src/schema.rs`) and the response examples under `crates/ddo-api/docs/examples/v1`. Bumping the number or changing the shape of a served response takes it; a data change that only moves values or counts in an example does not. No check notices that two branches took the same number, or that an example's values are stale (an API test catches only a changed shape).
- **Shared lists, which no item reserves:** `data/redirects.toml` and `docs/served-changes.md`. The second to land exports the redirects again, or rebases its entry in the log. The build and `check-redirects` reject a malformed or expired row, but not a renamed entity's missing one, so compare the file with `main`'s after exporting. Nothing checks the log. An item that renames or removes entities in bulk names `data/redirects.toml` in its footprint.
- **Counts a change can move:** the row-count floors in `.github/workflows/deploy.yml` (a count below its floor stops the deploy) and counts quoted in docs.
- **How data changes group** (the rule and its commands are in [`data/AGENTS.md`](data/AGENTS.md), under "Changing data"):
  - `files`: one entity, a hand edit to its file.
  - `groups`: the folders, crafting systems or vocabularies a change rewrites through a built database and `ddo-etl export`.
  - `tree: data/`: a vocabulary every file refers to, a removal by rule, or an import of Maetrim's files. It runs alone among data changes.
- **Deriving a data change again** when `main` moved under it: `ddo-etl build` on the new `main`, the change, then `ddo-etl export --db`. `git diff --stat -- data/` and `cargo xtask diff-db --by-slug` show what a stale database wrote back.
- **Heavy suite, lock `suite-ddo-data-full`:** `cargo test --workspace` and the full-data round trip (`cargo xtask round-trip --data data`), and so `cargo xtask verify`, which runs the first and, with `--full-data`, both. With `CARGO_PROFILE_DEV_OPT_LEVEL=2` set, as CI's test jobs set it, the two took 41 minutes of a busy machine: 23 for the tests, 6 of them compiling, and 19 for the round trip. Everyday builds leave it unset, because optimizing makes each rebuild slower. A really small change leaves it to CI (see [Testing](#testing)).
- **A push to `main`** (lock `landing-ddo-data`) that changes more than Markdown deploys the API through GitHub Actions (see Deploying, above), without waiting for CI. Confirm it at `https://ddo-data.fly.dev/v1/version`, where `api_commit` is the pushed commit. A Markdown-only push runs CI and leaves `api_commit` as it was. CI runs its checks as parallel jobs in 14 to 16 minutes, and `ci-passed` is the one that says whether all of them passed.

## Structure

- `crates/ddo-model` — the schema as Rust: enums, seeds, DDL, `SCHEMA_VERSION`. Based on ddo-tools' schema, not on DDOBuilderV2's XML; the ETL is the adapter.
- `crates/ddo-etl` — parses `Output/DataFiles` with quick-xml and writes SQLite: items, augments, sets and filigrees, sentient gems, feats, stances, races, classes, enhancement trees, spells, clickies, guild and optional buffs, quests, challenges and patrons. Only `AttackRates.xml`, `BonusTypes.xml`, `IgnoredList.xml` and `WeaponGroupings.xml` are unread. Mapping vocabularies are data in `data/*.toml`, listed in `crates/ddo-etl/data/README.md` with the items the build leaves out or flags legacy; an unmapped value fails the build on purpose. A stat is what a number lands on, a bonus is a typed amount to a stat, and an effect is the named line that grants bonuses plus its prose, as the game words them. `effects` holds both stats (`is_stat`, `category`; seed ids kept) and named effects in one table, so every name has one meaning: a stat row is also the plain line for that stat ("Constitution"), a named effect ("Firestorm Lore", "Hallowed", "Riposte") grants bonuses through `effect_bonuses` (stat, bonus type where the definition fixes it, `amount_from` 1 or 2 reading a link value or 0 a `constant`, `scale` and `rounding`, a nullable `trigger_id`). Each effect carries its display-text title as name, a `verbose_name_template` (the full line as DDO writes it) and a description template (their placeholders are the amount count), a home bonus type that its lines leave unsaid, defaults, and an optional tier group (`effect_tier_groups`: Deception, Improved Deception). The owner links (`item_effects`, `augment_effects`, `set_bonus_tier_effects`, `feat_effects`, `socket_option_effects`) carry `value`, `value2`, `bonus_type_id` and the order; a link to a stat row is that stat at the link's value and type, with no bonus row, so the writer copies a fixed type onto it and the build fails on a stat link with no type. The view `owner_bonuses` is the single read path for what an owner grants (stat, type, amount, `via_effect_id`, `amount_source` of `owner`, `default` or `constant`, `scale`); the API and the stats engine read it. `effect_damage` (dice, damage type, `triggers` row, value scaling) takes damage lines as they are found; the raw dice in `modifiers` are the backfill list. One cached writer (`EffectCache` in `build/effects.rs`) writes all of it; `effect_map.toml` is the single vocabulary (buff and effect types, qualifiers, companion words, energy artifacts, tier groups, names). The resolution rules are in `crates/ddo-etl/data/README.md`; the check-db WARN lists (`effect_types_not_classified`, `effects_named_like_identifiers`, `effects_text_only_with_item_values`, `effect_links_missing_first_amount`, `effects_with_dice_but_no_damage_rows`, `effects_with_tied_home_bonus_types`, `effect_templates_disagree_with_names`, `owner_bonuses_repeated_across_links` (a link whose resolved stats and types another link of the same owner already covers), `effect_descriptions_with_fewer_critical_dice_than_hit_dice`) are the standing work lists; `owner_stat_links_repeat_effect_links` (a direct stat link beside an effect link granting the same stat, type and amount) is HARD.
- `crates/ddo-api` — axum read API over the ETL output. OpenAPI at `/v1/docs`, strong ETags, `X-Dataset-Version`, rate limiting, `/v1/dump.sqlite`, icons at `/icons/`.
- `xtask` — repo tooling behind `cargo xtask`. Not published.
- `upstream/` — gitignored sparse checkout of DDOBuilderV2, used to prepare the import's `--previous`/`--source` directories. The deploy never reads it.
- Planning lives in the DDO Tools project (see Planning), not here.

## Worktrees

Any change goes in a git worktree, never in a checkout someone else may be using:

```bash
git worktree add -b <branch> /tmp/ddo-data-<branch> main
```

The worktree compiles from scratch into its own `target/` (a few minutes the first time). When done: commit on the branch, fast-forward `main` from the main checkout, push, `git worktree remove` the directory and delete the branch. Never run a bare `git stash`; the stash is shared across worktrees.

## Code Quality

- **No comments, no doc comments.** Code carries its meaning in names, types, and tests. Do not write `//`, `/* */`, `///`, or `//!`. If something needs a comment to be understood, rename, split, or restructure it until it doesn't. Reasoning that cannot live in code goes in `ddo-tools/docs/architecture.md`, a `docs/` file here, or the issue. `cargo lint` fails on any comment; `cargo xtask no-comments --fix` strips them.
- **Turn findings into checks that can enforce them.** A finding becomes a lint only when a source scan can decide the rule: comments, a naming pattern, or a forbidden import or call. A rule a scan cannot decide, such as which code reads or joins a relation through constructed SQL, gets no partial lint. Enforce it through compiler-checked structure (visibility, a private module or one owning type) or a behavioural test of the invariant over its full input domain, and document where the concern lives. Say what the check rejects, show it failing on the violation, and run it in `cargo lint` when appropriate. Add it when it is cheap and needs no new dependency; a new crate needs the maintainer's approval first.
- **Names carry the meaning comments would have.** Follow the naming rules below.
- **Keep code clean and refactor freely.** Improve adjacent code you touch; don't leave a file worse than you found it.
- **`cargo lint` also enforces** `unreachable_pub` (so a crate-internal item is `pub(crate)` and dead code stays visible) and the naming lints in `[workspace.lints]` and `clippy.toml`: `disallowed_names` (`data`, `info`, `tmp`, `val` and similar), `many_single_char_names` (three or more single-letter bindings in one scope) and `similar_names`. Every crate opts in with `[lints] workspace = true`.
- `rustfmt.toml` sets a 120-column width. Run `cargo fmt --all` before committing.

### Naming

Names replace comments, so each name must answer the question a reader would otherwise ask. **Before naming or renaming anything, read `ddo-tools/docs/naming.md`** (the sibling checkout, or [on GitHub](https://github.com/WestonChan/ddo-tools/blob/main/docs/naming.md)). It covers how to choose a name, with examples and sources, and applies to both repos. Its examples use TypeScript casing; here the same words go in `snake_case` and `UpperCamelCase`. Existing code predates it and is not a model to copy; rename what you touch. The rules in short:

- **Choose, don't guess.** List the concepts the name must carry, pick one word per concept (the player's word, the same word the frontend and API use), put them in English order (`maximum_message_length`, `total_strength`, `cooldown_ms`), then read the call site on its own.
- **Code that changes data** is an imperative verb phrase naming what it changes, or why: `insert_quests`, `reject_unmapped_slot`. Never `update`, `process` or `handle`. A name that needs "and" means the function should be split.
- **Code that only reads, and every binding,** is a noun phrase naming what it is or what it's for, often through the process that made it: `sorted_items`, `rows_to_insert`. Reads have no side effects. Follow the Rust API Guidelines: no `get_` on getters; `as_`/`to_`/`into_` for conversions; `new`/`from_x` for constructors; `is_`/`has_`/`can_` for predicates.
- **Types are nouns**: the domain word if one exists (`Race`, `Augment`, `EquipmentSlot`), otherwise the role the thing plays. No `Manager`, `Helper`, `Info` or `Data`. Enum variants read as values (`Difficulty::Elite`).
- **A name means only one thing.** Qualify generic words (`slot`, `candidate`, `entry`, `child`, `kind`) until only one reading is left. Add words that remove ambiguity and drop words that repeat the type or the owner.
- **Name length follows scope**: short names only for values that live 10 lines or fewer. `ddo-model` and shared helpers get capability names, not a name from their first caller's point of view.

## Testing

Write the failing test first, confirm it fails for the right reason, then the minimum code to pass, then the full suite. Parser tests use fixtures under `crates/ddo-etl/tests/fixtures`; API tests build an in-memory database. `cargo lint` and `cargo fmt --all --check` must pass before every commit, and `cargo test --workspace` once at the branch's tip before it lands, with one exception.

**A really small change leaves the full suite to CI:** a test file, a message, one function with its test, or a data fix to one entity. It still passes format, lint, build and the tests of the crate it touched; a data fix passes the data build, `check-db`, `diff-db --by-slug` and the tests that read `data/`. Shared code many tests exercise, a schema or served-shape change, and a group or whole-tree data change are not small.

**Test input files.** Tests select existing data files through the private `crates/ddo-etl/tests/fixture/input_paths.rs` module, included by the test targets that need it. `input_file(root, relative_path)` joins the exact relative path and fails at selection if it is missing or is not a file; it offers no basename lookup. Folder role names such as `crafting.toml` can repeat, so the full path is the identity. Its tests cover every file in the fixture trees and authored data, a pair of different crafting systems with that basename, and invalid or missing paths. Creating test outputs and copying whole trees are separate operations. Raw filesystem scans remain outside this API; no text lint claims to prevent them.

## Dependencies

- `xtask` uses `ra-ap-rustc_lexer`, which asserts at compile time that `unicode-ident` and `unicode-properties` share a Unicode version. `Cargo.lock` pins `unicode-ident` to 1.0.24 until `unicode-properties` catches up; a bare `cargo update` reintroduces the mismatch. Bump both together.
- `.cargo/config.toml` compiles the bundled SQLite without two defaults that make every connection wait on one lock: `SQLITE_ENABLE_MEMORY_MANAGEMENT` (one page pool for all connections, which `libsqlite3-sys` turns on) and the memory counters (`SQLITE_DEFAULT_MEMSTATUS`). Nothing here uses either. On CI, `validate-api --all-details` took 523 s with both, 317 s without the first and 153 s without either. A test in `crates/ddo-api/src/state.rs` fails if one comes back. An `LIBSQLITE3_FLAGS` already set in the environment overrides the file.
- Docker is not installed on the maintainer's Mac; the image is only built by the deploy workflow.

## Commits

Plain imperative subjects, no prefixes. One logical change per commit, passing `cargo lint` and the tests [Testing](#testing) asks of it, with `Closes #N` in the message of the commit that finishes an issue.

**Never ignore lint or build output.** Before every commit, fix every error **and every warning** from `cargo lint`, `cargo build`, `cargo test` (as far as [Testing](#testing) asks) and `cargo fmt --all --check`, including ones that were already there before your change. The one exception is a warning a board issue already plans to fix: `check-db`'s WARN work lists are tracked by #17, and some are tied to #56. Name that issue in your report. If no issue covers a warning, fix it now, or file one and place it on the board (see Planning) before you commit. Push to `main` directly; CI runs on every push, and the deploy workflow runs on every push that changes more than Markdown and on dispatch.

`.github/dependabot.yml` opens weekly PRs (Mondays, after a 7-day cooldown) for Cargo and GitHub Actions, minor and patch bumps grouped into one PR per ecosystem, majors separate, `unicode-ident` with `unicode-properties` always together (see the pin above), and `utoipa` with `utoipa-axum` and `utoipa-scalar` always together because they share one `utoipa` type. The `utoipa` and `unicode` groups come before `cargo-minor-and-patch` in the file because a dependency joins the first group it matches. Merging one deploys, so merge only once CI passes, then pull `main`.
