# ddo-data

[![CI](https://github.com/WestonChan/ddo-data/actions/workflows/ci.yml/badge.svg)](https://github.com/WestonChan/ddo-data/actions/workflows/ci.yml)
[![Last commit](https://img.shields.io/github/last-commit/WestonChan/ddo-data)](https://github.com/WestonChan/ddo-data/commits/main)
[![License](https://img.shields.io/github/license/WestonChan/ddo-data)](LICENSE)

Game-data pipeline and public API for [DDO Tools](https://github.com/WestonChan/ddo-tools), a
build and gear planner for [Dungeons & Dragons Online](https://www.ddo.com/).

Game data is parsed from [Maetrim's DDOBuilderV2](https://github.com/Maetrim/DDOBuilderV2) data
files into a SQLite database, then served read-only by an [axum](https://github.com/tokio-rs/axum)
server on [Fly.io](https://fly.io/). The frontend at `ddo-tools` and any other consumer read the
same versioned API.

## Crates

This is a Cargo workspace with four crates.

| Crate | Role |
|---|---|
| `ddo-model` | The DDO Tools database schema as Rust types: row structs, closed-vocabulary enums, DDL, and the dataset version. No I/O. |
| `ddo-etl` | Parses DDOBuilderV2's XML data files into that schema and writes SQLite. Runs offline as a build step. |
| `ddo-api` | Axum server exposing the SQLite read-only as a versioned public API with an OpenAPI spec. |
| `ddo-browser` | The same API compiled for a web browser, answering from a downloaded database ([docs/browser-api.md](docs/browser-api.md)). |

Every bonus carries a bonus type, from the buff or effect, its ItemBuffs.xml definition, or a
correction: the ETL refuses to write an untyped one and the schema declares `bonuses.bonus_type_id`
NOT NULL, so a new untyped buff upstream stops the deploy until a correction or a mapping types it.

The ETL and the API share the schema and ship together in one Docker image, which is why they live
in one repository. Planning and phase status live in the [DDO Tools project](https://github.com/users/WestonChan/projects/2);
design decisions in `ddo-tools/docs/architecture.md`.

## Getting Started

Requires a stable Rust toolchain (`rustup`). `rust-toolchain.toml` pins the channel and components.

```bash
cargo test
```

The dataset is checked in under [`data/`](data/README.md), one TOML file per entity or existing rules group, and the deploy builds from it. Maetrim's DDOBuilderV2 files enter only through `ddo-etl import-ddobuilder` ([`docs/update-from-maetrim.md`](docs/update-from-maetrim.md)), which merges his changes into the data files; nothing else reads his XML. Build the data files:

```bash
cargo run -p ddo-etl -- build --data data --out ddo.db
cargo run -p ddo-etl -- icons --data data --out icons
cargo xtask round-trip --data data
```

`ddo-etl export --db ddo.db --out DIR` exports the data files from the database; PNGs are copied separately. See [data editing](data/README.md) and [image layout](docs/data-icons.md). Copy a file from `data/.templates/` to start a new entity of any kind.

### Available Commands

The [development guide](docs/development.md) covers a local API that rebuilds data after saves, verification reports and contract guard batching.

| Command | Description |
|---|---|
| `cargo xtask dev` | Build and serve the local data, rebuilding after saves and retaining the last working API on errors |
| `cargo xtask verify` | Run formatting, lint, workspace tests and release build with per-check logs and a JSON report |
| `cargo test --workspace` | Run every crate's tests |
| `cargo lint` | Clippy, the data-file checks and the no-comments check, as CI runs it |
| `cargo xtask no-comments --fix` | Strip every comment and doc comment from the crates |
| `cargo fmt --all --check` | Formatting check, as CI runs it |
| `cargo run -p ddo-etl -- build --data data --out ddo.db` | Build the game database from the data files |
| `cargo run --release -p ddo-etl -- import-ddobuilder --previous <DataFiles> --source <DataFiles> --data data` | Merge a new DDOBuilderV2 push into the data files |
| `cargo run -p ddo-etl -- diff --db ddo.db --legacy <old ddo.db>` | Compare item coverage against a previous database |
| `cargo run -p ddo-etl -- icons --data data --out icons` | Flatten the data files' image folders for the API to serve |
| `DDO_DB_PATH=ddo.db ICONS_DIR=icons cargo run -p ddo-api` | Serve the API on http://localhost:8080 (docs at `/v1/docs`, spec at `/v1/openapi.json`) |

## API

`ddo-api` serves the database read-only. Every successful data response carries a strong `ETag`,
`Cache-Control: public, max-age=0, must-revalidate`, and an `X-Dataset-Version` header naming the
DDOBuilderV2 commit, so a browser checks its copy with `If-None-Match` on every use and gets a 304
until a deploy changes the API or the data. Vercel's shared cache may keep the response for a day,
then show it for up to seven more while it refreshes, and every deploy clears it. Errors and
`/v1/version` are never stored there. Responses are gzip/brotli compressed, CORS allows any origin
for `GET`, and requests are limited to a burst of 100 followed by five per second per IP. For bulk access
download the whole database once from `/v1/dump.sqlite` rather than paging the list endpoints.
On every list route, a filter value outside its vocabulary is a 400 that lists the accepted
values, never an empty page.

| Path | What |
|---|---|
| `/v1/version` | Dataset and schema versions, table counts |
| `/v1/effects`, `/v1/effects/{id}` | The bonus vocabulary: stats and named effects in one list with `kind`; an effect's bonuses, tier group, damage and carriers (one row per owner, with every line it carries), or a stat's carriers |
| `/v1/items`, `/v1/items/{id}` | Equipment, filterable by name, slot, category, level, attack and damage ability, material, socket, pack, crafting system (one that makes the item or upgrades it in place), raid, bonus (a stat, a stat with a bonus type, or a named effect), set, repeated keys with `_match`; legacy items (old versions such as "(legacy)" and "(historic)" names, and items that no longer drop) are flagged `is_legacy` and listed only with `include_legacy=true` |
| `/v1/augments`, `/v1/augments/{id}` | Augments with the sockets they fit |
| `/v1/sets`, `/v1/sets/{id}`, `/v1/filigrees`, `/v1/sentient-gems` | Gear sets, filigree sets, filigrees, the sentient gems they slot into |
| `/v1/feats`, `/v1/feats/{id}` | Feats from the standard list, classes and races |
| `/v1/stances` | Standalone stances (weapon style, armor, alignment, auras) with their requirements |
| `/v1/guild-buffs` | Guild airship buffs with their unlock level and per-character-level effects |
| `/v1/optional-buffs` | Spell, song, potion and party buffs a planner can toggle on, with their effects |
| `/v1/races`, `/v1/classes` (+ `/{id}`) | Races and classes |
| `/v1/enhancement-trees`, `/v1/enhancement-trees/{id}` | Trees with every enhancement and selection |
| `/v1/spells`, `/v1/spells/{id}`, `/v1/clickies` | Spells and item clickies |
| `/v1/bonus-types` | The bonus types every `bonuses` array uses |
| `/v1/equipment-slots`, `/v1/weapon-types`, `/v1/damage-types`, `/v1/weapon-abilities`, `/v1/item-materials`, `/v1/augment-slot-types` | Item vocabularies, and the valid values for the item and augment filters; abilities, materials and slot types carry item counts |
| `/v1/quests`, `/v1/adventure-packs`, `/v1/patrons` | Quests and packs items and augments drop in (each item's `sources`); `/v1/quests` includes challenges (`is_challenge`, `max_level`) |
| `/v1/dump.sqlite` | The whole database |
| `/icons/{kind}/{Name}.png` | Icons; `kind` is the image category, such as `items`, `augments`, `feats`, `enhancements`, `stances`, or `sets`, and `Name` is the row's `icon` column |
| `/v1/docs`, `/v1/openapi.json` | Interactive documentation and the OpenAPI 3.1 spec for that version; `/docs` and `/openapi.json` redirect to the latest |

## Deployment

`.github/workflows/deploy.yml` runs on every push to `main` and on demand. It reads the dataset commit from
`data/upstream/commit.toml`, skips the run when the live API already serves both that data commit and this code commit, builds the ETL and the API, builds the database
and the icon tree, checks row-count floors, keeps the database as a workflow artifact, and runs
`flyctl deploy --remote-only` with the `Dockerfile` (a prebuilt binary, the database and the icons
copied into a slim Debian image; nothing compiles on Fly). The database is baked into the image, so
every deploy is an immutable dataset and Fly's release history doubles as the dataset history.
`fly.toml` suspends the machine between requests and resumes it on the next one. A second job then
runs whether the first one deployed, had nothing to deploy or failed, unless the run was cancelled.
When the live API answers, it deletes the answers Vercel's shared cache holds. When the API does not
answer, it keeps them, since they still serve the site. The run fails when the answers were kept or
Vercel did not accept the deletion.

Setup, once: create the Fly app named in `fly.toml`, then `fly tokens create deploy -x 999999h`
and store the result as the `FLY_API_TOKEN` repository secret. Create a Vercel access token limited
to the `ddo-tools` project and store it as the `VERCEL_CACHE_TOKEN` repository secret.

## Credits

- [Maetrim's DDOBuilderV2](https://github.com/Maetrim/DDOBuilderV2) -- the source of the game data
  (items, feats, enhancement trees, classes, races, quests, set bonuses, augments, spells, icons),
  used with the author's permission. The repository carries no license file; that permission is
  the basis for use.
- [DDO Wiki](https://ddowiki.com/) -- the source of the DDO Tools database this schema descends
  from, and the intended second source once its API is reachable again; wiki content is available
  under CC BY-SA.
- [DDO Tools](https://github.com/WestonChan/ddo-tools) -- the Python pipeline this project replaces,
  whose database is the correctness fixture the ETL is checked against.

## License

[MIT](LICENSE)

ddo-data is an unaffiliated fan project. Dungeons & Dragons Online is © Standing Stone Games; game
content, names, imagery, and data belong to their respective owners. The MIT license covers this
repository's code, not the game data it parses or serves.
