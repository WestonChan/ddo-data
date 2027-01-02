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

## Try a change to an ETL command

`cargo run --profile incremental-release -p ddo-etl -- COMMAND` compiles only what changed in `ddo-etl` and keeps SQLite and the other dependencies fully optimized. Use it while working on a command that reads all of `data/` or Maetrim's files; `release` compiles the whole crate again for every changed line. For the import, add `--only` ([Try a change to the import](update-from-maetrim.md#try-a-change-to-the-import)).

## Check a change before it is pushed

```sh
git fetch origin
cargo xtask verify --changed          # Choose the checks and run them
cargo xtask verify --changed --list   # Only print the choice
```

The command compares the branch with `origin/main` (`--base` names another one). It prints what changed, each check it runs and why, each check it skips, and what only CI or the deploy can run. `choice.txt` beside the report holds the same with every changed path. It exits nonzero when a check fails, and before running anything when:

- a file is not committed, or a crate's folder or `data/` holds an ignored one, since a push would leave it out of what was checked;
- the base has commits the branch lacks, since what lands is the rebased branch;
- nothing differs from the base.

It also fails at the end when a commit or an edit was made during the checks. `--list` prints the choice in the first two cases as well, and counts files not yet committed.

| What changed | What runs besides `repository-rules`, the tests of the agent instructions and of the choice itself, which read the whole repository and always run |
|---|---|
| Documentation: a Markdown file at the root or in `docs/`, a crate's `AGENTS.md`, `LICENSE` | Nothing |
| `data/` | Format, lint, the checks of the built data, and the tests of every crate that reads `data/` or depends on one that does: all but `ddo-model` |
| A crate | Format, lint, and the tests of that crate and of every crate that depends on it; the checks of the built data too, unless it is `ddo-browser`, which they do not use |
| Anything else: any `Cargo.toml`, `Cargo.lock`, `.cargo/`, `.github/`, `fly.toml`, a new folder | Everything |

A file one crate reads from another also runs the reader's tests, and those of the crates that depend on the reader unless only its tests read the file.

**Where the choice comes from.** Nobody keeps a list of which test covers what:

- `cargo metadata` says which crate depends on which.
- The source says which files a crate reads outside its own folder (`paths_named_outside` in `xtask/src/changed_checks.rs`): every path written in it that leads out of the crate, and every path written in a file that starts from the repository's root. A read whose path no source file writes out would be missed.
- Whole crates are chosen, not single tests. Tests that read `data/` take 94% of the test time and share their programs with the other tests, so a finer choice would save little and could miss one.

**What keeps it and CI together.** The checks are one list, `xtask/src/repository_checks.rs`. `xtask/tests/ci_runs_the_same_checks.rs` reads `.github/workflows/ci.yml` and fails when CI runs a check the list lacks, or the reverse, and on any line it does not know. It also fails when the deploy starts a program that the list and `LEFT_TO_THE_DEPLOY` lack, or when a workflow is added. One difference stays: CI compiles `ddo-api` and `ddo-etl` alone, and the command compiles the chosen crates together, so code that builds only because another crate turns a feature on passes here and fails in CI.

**What makes it quicker than its parts:**

- `cargo xtask test -p CRATE [-p CRATE]` runs the tests, here and by itself. It compiles the crates once, together, with the optimization CI's test jobs use and without incremental compilation, which made the same compile take 584 seconds instead of 314 (one after the other on a busy Mac, 2026-12-25). Then it runs four `cargo test` commands side by side, each with one test program, all libraries or their doc tests, because most of a program's time goes to a few long tests that leave the other cores idle.
- The tests run first, and `cargo lint` reads their log (`--tests-log`): a contract or scale guard that the log shows as passed in its own test program is not run again, and neither is one of a crate whose tests the choice left out (`--unaffected`). Any other guard runs as usual, so a renamed or ignored one still fails.

**How long it takes.** Measured end to end on the maintainer's 10-core Mac on 2026-12-25, one run each, while other sessions also worked on it. So take these as rough; the load is the one-minute average at the start and the end. "Compiled before" means the folder had already run the command once:

| Change | Compiled before | New worktree | Load |
|---|---|---|---|
| Documentation | 42 s | | 7 to 9 |
| `crates/ddo-browser` | 3 min | | 23 to 31 |
| `data/` | 11 min | | 9 to 53 |
| `data/` | | 20 min | 7 to 27 |
| `crates/ddo-model`, which every crate uses | 19 min | | 7 to 45 |
| For comparison: `cargo xtask verify`, which runs every test and no check of the built data | | 40 min | about 11 to 26, once 133 |

A data change is quicker because of how the tests run, not because of what is left out: the crates whose tests read `data/` hold nearly all the tests. CI takes 8 to 12 minutes for everything, side by side on its own machines.

## Verify everything

```sh
cargo xtask verify
cargo xtask verify --full-data
cargo xtask verify --full-data --baseline /path/to/before.db
```

The default checks are formatting, lint, all workspace tests and a release workspace build. They run sequentially to avoid competing heavy jobs. Each independent check runs even if another fails. Full-data mode adds a database build, integrity checks, every-response API validation and the authored round trip. A dependent check is blocked when its prerequisite fails. Empty-table allowances must be supplied explicitly, just as with `check-db`. An optional baseline adds `diff-db --by-slug`; an intentional difference still returns a failing comparison that must be inspected. This comparison has the same cross-schema limits as direct `diff-db`.

The report and per-check logs are written under `target/verification/` by default; `--out DIRECTORY` selects another directory. `report.json` records the Git revision, dirty file list, commands, durations and exit codes. It is written before and after every check. If the process is interrupted, a running entry is unfinished, never a pass. Rerun unfinished verification and preserve reports needed for review with separate output directories. Do not edit source during a run.

## Contract guard batches

`cargo lint` groups its declared contract and scale guards by Cargo package and test target. Each group runs once with multiple exact test names, sharing that test binary's cached fixtures. Every named guard must appear as passed in the test output; an ignored, renamed, missing or failed guard fails lint even when its siblings pass. Output includes each batch's elapsed time.

This keeps the standard Cargo test harness and the full workspace suite. `cargo-nextest` uses one process per test, which would rebuild process-local `OnceLock` fixtures, so changing runners needs a separate representative benchmark. The batch runner already removes repeated fixture setup without that change.

A local comparison of the same eight API guards on 2026-12-05 took 12.87 seconds in eight separate test processes and 3.46 seconds in one batch (73% less time). This measures fixture reuse in that sample, not the whole workspace suite; compile time and the selected guards affect the result.

## The browser build

`cargo xtask browser-api` compiles the API for a web browser, packs it with a trimmed database and compares every documented route with the server. What it publishes, what it needs and how to read a failure is in [`docs/browser-api.md`](browser-api.md).
