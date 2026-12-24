# Local API development and verification

Run these commands from the worktree being changed. Cargo must be on PATH; on the maintainer's Mac use `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`.

## Build and watch the API

```sh
cargo xtask dev
cargo xtask dev --port 8089
cargo xtask dev --data crates/ddo-etl/tests/fixtures/data
```

The command builds the authored TOML tree and icons, validates that the API can open the database, and serves it on loopback. By default the OS allocates an unused port; the ready message prints its URL, schema version and source directory. Set that URL as the frontend's `VITE_API_URL`, or pass it to `npm run dev:ready -- --api URL` in `ddo-tools`. A requested port must be free. Ctrl-C stops the API and removes the temporary generations.

The watcher checks file metadata once a second and waits for an unchanged snapshot before rebuilding. A successful rebuild uses a new database file, then replaces the running server. An invalid edit prints its build error while the previous API remains available; another save retries the build. Each generation has a distinct development API commit, and development responses use `Cache-Control: no-store`, so cached responses do not conceal an edit. These settings apply only to the local development command. Ctrl-C during a rebuild is retained and stops the watcher after that build finishes. Rust source edits require restarting the command.

## Verify a change

```sh
cargo xtask verify
cargo xtask verify --full-data --allow-empty-table crafting_recipe_group_effects
cargo xtask verify --full-data --baseline /path/to/before.db --allow-empty-table crafting_recipe_group_effects
```

The default checks are formatting, lint, all workspace tests and a release workspace build. They run sequentially to avoid competing heavy jobs. Each independent check runs even if another fails. Full-data mode adds a database build, integrity checks, every-response API validation and the authored round trip. A dependent check is blocked when its prerequisite fails. Empty-table allowances must be supplied explicitly, just as with `check-db`. An optional baseline adds `diff-db --by-slug`; an intentional difference still returns a failing comparison that must be inspected. This comparison has the same cross-schema limits as direct `diff-db`.

The report and per-check logs are written under `target/verification/` by default; `--out DIRECTORY` selects another directory. `report.json` records the Git revision, dirty file list, commands, durations and exit codes. It is written before and after every check. If the process is interrupted, a running entry is unfinished, never a pass. Rerun unfinished verification and preserve reports needed for review with separate output directories. Do not edit source during a run.

## Contract guard batches

`cargo lint` groups its declared contract and scale guards by Cargo package and test target. Each group runs once with multiple exact test names, sharing that test binary's cached fixtures. Every named guard must appear as passed in the test output; an ignored, renamed, missing or failed guard fails lint even when its siblings pass. Output includes each batch's elapsed time.

This keeps the standard Cargo test harness and the full workspace suite. `cargo-nextest` uses one process per test, which would rebuild process-local `OnceLock` fixtures, so changing runners needs a separate representative benchmark. The batch runner already removes repeated fixture setup without that change.

A local comparison of the same eight API guards on 2026-12-05 took 12.87 seconds in eight separate test processes and 3.46 seconds in one batch (73% less time). This measures fixture reuse in that sample, not the whole workspace suite; compile time and the selected guards affect the result.

## The browser build

`cargo xtask browser-api` compiles the API for a web browser, packs it with a trimmed database and compares every documented route with the server. What it publishes, what it needs and how to read a failure is in [`docs/browser-api.md`](browser-api.md).
