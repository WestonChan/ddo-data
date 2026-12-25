# The browser's copy of the API

The game-data API is built twice from the same routes: for the server, and for a web browser, where it answers from a downloaded copy of the database. The server build is the live API. The browser build is published after each deploy that changed the live API, for the site to load (WestonChan/ddo-tools#92).

## What is published

Under `https://westonchan.github.io/ddo-data/browser-api/`:

| File | Contents |
|---|---|
| `latest.json` | The description of the current pair |
| `api-<hash>.bin` | The compiled API and its JavaScript as one module, in gzip |
| `database-<hash>.bin` | The trimmed database, in Brotli |

The hash in a name is the start of the file's SHA-256, so a changed file has a new address and a name never means two things. GitHub Pages replaces the whole site at every publish, so `published.mjs keep` carries over the pair just replaced and any file replaced within the last hour. Pages clears its own cache at every publish, and both `keep` and `check` rely on that to read the current `latest.json`. Pages lets a browser reuse `latest.json` for ten minutes. **A reader that gets a 404 for a file must fetch `latest.json` again.** Pages also wraps every file in gzip on its way (`Content-Encoding: gzip`), packed ones included. `fetch` removes that wrapper, so a reader gets the described bytes, but `Content-Length` counts the wrapped ones: measure a download against `bytes` in the description.

`latest.json` holds, for `api` and `database`, the `file`, `sha256`, `bytes` and `unpacked_bytes`, and beside them:

- `format`: changes when the kinds of file or `openGameDataApi` change.
- `api_commit`, `schema_version` and `dataset` (`upstream_sha`, `built_at`): what `/v1/version` answers. The commit and the build time are kept out of the two files, so a deploy that changes neither data nor API code changes neither file.
- `answer_shapes`: a SHA-256 over the documented parameters and response schemas, without prose and examples. A site that recorded the value of the API it was written for can refuse other pairs before downloading them. It does not notice a removed `sort` field, which is named only in a description.
- `kept_files`: earlier files still served, with the time each was replaced.

## Loading it

Unpack the API file with `DecompressionStream('gzip')`, import it as a module, and call `openGameDataApi(description, databaseFile)`. It returns `answer(pathAndQuery)`, which gives `status`, `location` and `body`, and `memoryByteCount()`.

- It answers one request at a time and holds the calling thread meanwhile, so run it in a worker.
- An old slug answers 308 with a `location`, as on the server; follow it by asking again.
- There is no time limit, rate limit, `ETag` or cache header.
- After a panic the module has stopped and every call throws. Open the pair again.

## Why a pair cannot be mixed

- Only `latest.json` names the files, and one program writes it, after comparing the two builds. When an answer differs, nothing is written.
- `openGameDataApi` refuses a database whose SHA-256 is not the described one.
- The API refuses a database of another schema version and names both.

## What is left out

- **Routes:** only those in `server_only_routes()` (`crates/ddo-api/src/server.rs`), which is the database download. A route left out any other way is still documented, so the comparison asks for it and fails.
- **Tables:** only those in `TABLES_NOT_SERVED` (`xtask/src/browser_api/trimmed_database.rs`). A new table is kept unless someone names it there. Naming one that a route reads fails the comparison, or `validate-api` on the trimmed database, which CI runs over every entity.

## Commands

```sh
cargo xtask browser-api --db ddo.db --api-commit "$(git rev-parse HEAD)" --out target/browser-api
cargo xtask trim-db --db ddo.db --out trimmed.db
node --test 'crates/ddo-browser/js/*.test.mjs'
```

The first trims, builds, packs, compares every documented route with the server, and writes `latest.json` last. When the pinned Emscripten is missing it installs it into `~/.cache/ddo-data` (a download of about 260 MB, 1.7 GB unpacked), with Rust's `wasm32-unknown-emscripten` target. It needs Node 24 and Python 3.10 or newer, which it finds through `python3` or `uv`. Publish only through the publishing workflow: a build made on a developer's computer carries that computer's folder names.

To move to another Emscripten, change the version and commit in `crates/ddo-browser/with-emscripten.sh`. The link settings in `crates/ddo-browser/build.rs` turn every linker warning into an error, except the notice about a setting that `rustc` itself passes.

`crates/ddo-browser` restates the workspace's lints because the five functions a browser calls need `#[no_mangle]`, which `unsafe_code = "forbid"` rejects. `src/main.rs` alone allows it, no `unsafe` block can pass there, and `tests/lint_table.rs` fails when the two lint tables differ in anything else.

## How it is published

`.github/workflows/publish-browser-api.yml` runs whenever a Deploy run ends, however it ended, and by hand. One rule decides what it does: **the published copy is the copy of what the live API serves now.**

1. `compare` asks the live API and `latest.json` for their commit, build time and dataset. When they agree the run ends there, which is what happens after a Deploy that found nothing to do.
2. `build` checks out the live API's commit and takes the `ddo.db` of the Deploy run that put it there, recognised by its build time, so `/v1/version` agrees on both sides. It builds and compares the pair and gathers the files to keep. It cannot publish.
3. `publish` asks the live API again. When a newer one has gone live it publishes nothing, ends green, and leaves the copy to the run that follows that deploy. Only this job may write to Pages, and it runs none of this repository's code.
4. `check` reads the three files back as a browser would, and counts the bytes that were sent.

The workflow has a queue of its own, so publishes never run over each other and a deploy never waits for one. When several wait, GitHub keeps only the latest, which publishes the live API as the others would have.

## When publishing fails

The live API and the Deploy run are not affected; only the publishing run is red. Until `publish` has switched Pages, the earlier copy stays. When only `check` failed, the new copy is already up and did not pass the check of what Pages serves.

Use "Re-run failed jobs", or run the workflow by hand on `main`: neither deploys anything, and neither can put back an older copy. The day after, run it by hand, because the packed files of a run are kept for one day. Also run it by hand after a rollback on Fly, after cancelling a publish, or when Fly switched to a new API only after its Deploy run had ended. The dataset of a Deploy run is kept for 90 days; when it is gone, run Deploy with `force`.
