# The browser's copy of the API

The same routes build the server and the browser API. The site answers from the database downloaded with the browser API. Building, checking and publishing this pair need no connection to the live server.

## What is published

Under `https://westonchan.github.io/ddo-data/browser-api/`:

| File | Contents |
|---|---|
| `latest.json` | The description of the current pair |
| `api-<hash>.bin` | The compiled API and its JavaScript as one module, in gzip |
| `database-<hash>.bin` | The trimmed database, in Brotli |

The hash in a name is the start of the file's SHA-256, so a changed file has a new address and a name never means two things. GitHub Pages replaces the whole site at each publish. `published.mjs keep` carries forward the files named below.

`latest.json` holds, for `api` and `database`, the `file`, `sha256`, `bytes` and `unpacked_bytes`, and beside them:

- `format`: changes when the kinds of file or `openGameDataApi` change.
- `api_commit`, `schema_version` and `dataset` (`upstream_sha`, `built_at`): what `/v1/version` answers. The commit and the build time are kept out of the two files, so a publish that changes neither data nor API code changes neither file.
- `answer_shapes`: a SHA-256 over the documented parameters and response schemas, without prose and examples. A site that recorded the value of the API it was written for can refuse other pairs before downloading them. It does not notice a removed `sort` field, which is named only in a description.
- `earlier_pairs` lists the last pair of each of the five most recent other combinations of `format` and `answer_shapes`, newest first. Each entry is its old description without either list, plus `replaced_at`. A missing list means none. Readers can take the first compatible pair starting at the top level, even across a format change. Older readers ignore the added field.
- `kept_files` lists files no named pair uses, with `replaced_at` set when the last reference went away. Keep them for an hour for downloads in progress and always keep the last files replaced.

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

**The top pair in `latest.json` moves forward along `main` only to a checked dataset.** The three workflows have separate queues. Each starts when the previous run ends, even on failure or cancellation. A completion is just a signal to look again. All three can also be run by hand on `main`.

1. **Build the dataset** (`build-dataset.yml`) runs on pushes to `main` except changes confined to Markdown and LICENSE. It builds the database and icons, checks the row counts, integrity, responses, wiki tooltips and redirects, then uploads `ddo.db` for 90 days. The artifact name is `dataset-` followed by the UTC build time without hyphens or colons. The redirect baseline is the published database, verified by SHA-256 and unpacked with Brotli. To fetch it locally, run
   ```sh
   node crates/ddo-browser/js/published.mjs database --site https://westonchan.github.io/ddo-data/browser-api --out deployed.sqlite
   cargo xtask check-redirects --db ddo.db --deployed deployed.sqlite
   ```
2. **Publish the browser API** (`publish-browser-api.yml`) examines successful builds in descending run number order. If the newest eligible build has no usable dataset and its commit is ahead of the published one, publication fails and names the run. Run **Build the dataset** with `force` to recover. For a commit already published or overtaken, an empty run is a legitimate skip. The search continues for a usable dataset, including a later build of the same commit. `checked-dataset.mjs` queries successful pushes and manual runs separately. The head repository ID must match this repository, the branch must be `main` and the commit must be on its history. A rerun keeps its number. The build checks out that commit, compares the browser pair with the local server build and merges the files to keep. Only the publish job can write to Pages. It runs no repository code. The final check reads the current pair and description back, verifies their hashes where supplied, checks the first-visit byte count and checks status and cross-site access for earlier files with HEAD.
3. **Deploy** (`deploy.yml`) reads the published commit and dataset. When the server differs in commit or upstream SHA, it finds the exact checked build by commit and time, builds the server and icons, deploys and verifies them. Nothing waits for Deploy.

The initial comparison saves a build. The decision that counts happens in `published.mjs keep`, against the description being merged. GitHub must say the candidate is ahead, or identical with a later `built_at`. A commit behind is skipped. Divergence or an unknown comparison fails. Just before writing, the publish job compares the published commit and build time again with the pair that was merged. The queue keeps another publication from starting between that check and the write.

CI and the local repository rules check tracked text for the server host suffix. The only allowance is the follower. This checks spelling. The workflow tests run two publications against local stand-ins, from naming the dataset through the final check and follower lookup. The live server can be unreachable throughout.

For #175, `filesToKeep` in `published.mjs` owns carry-over. The current pair, `earlier_pairs` and `kept_files` account for every published binary by hashed name. Several versions of one shape are not guaranteed. For A → B → A the latest B stays named and any unreferenced files of the first A start their hour when A returns.

## When publishing fails

| Event | Result and action |
|---|---|
| A dataset check fails or the build is cancelled | That run supplies no eligible dataset. A previous checked build may still be published. |
| Several pushes arrive together | Each queue runs one and keeps one waiting. A third replaces the waiting run. Two quick renames can both be checked against the same baseline. Check the intermediate slug's redirect too. |
| A push leaves both files unchanged | The description advances and the file names stay the same. Deploy follows the new commit. |
| A manual build names the published commit | It skips the build. With `force` a later build time advances the description. The server skips an unchanged commit and dataset SHA. |
| Publish is cancelled | The next publish picks up the checked dataset, or start Publish by hand. |
| The pair build fails | Re-run failed jobs. The merge reads Pages again and skips publication and checking if the candidate is no newer. |
| Writing Pages fails | Re-run failed jobs. The guard publishes only over the merged pair. A 404 fails unless the merge started with an empty site. If this build is already current, the check reads it back. If another pair is current, the check confirms that the skipped build is no newer. If it is still newer, start a fresh Publish run to merge again. After one day start Publish afresh because the Pages artifact expires. |
| Only the final check fails | The pair may already be up. Re-run failed jobs to repeat just the check. |
| Deploy fails or is cancelled | Pages stays published. Re-run failed jobs or start Deploy by hand. |

If a needed dataset has expired, run **Build the dataset** with `force`. A missing description stops normal builds and publication. Only for a genuinely empty site, run **Build the dataset** manually with `first_publish`, then run **Publish the browser API** manually with its own `first_publish`. The automatic follow-up does not inherit the input. A false 404 must never erase the baseline or the earlier pairs.

### Going back

Push a revert to `main` and allow about 15 minutes for publication. A Fly rollback alone changes nothing on Pages. If the redirect check refuses the revert, add a row from the withdrawn slug to the restored one. Reverting a shape change also needs a site revert. Until then a release that reads the withdrawn shape can still select its last pair.

**A manual Fly rollback lasts only while Deploy is disabled.** Even a failed dataset check can start Publish, whose completion starts Deploy. The follower puts back whatever Pages names, including a withdrawn version.

1. Before rolling back, run `gh workflow disable deploy.yml` in this repository. In GitHub Actions, open Deploy and wait for active runs to finish or cancel them, including queued runs.
2. Roll back on Fly. Leave Deploy disabled until the intended version is published and checked. Verify its `api_commit` in `latest.json`.
3. Run `gh workflow enable deploy.yml`, then `gh workflow run deploy.yml --ref main` to catch up. Wait for Deploy to pass.

## Before switching off the server

**The real-phone trial has not happened.** Until the server is gone, undoing the site's half brings the backup back. Afterwards nothing does, so the trial comes first. On one real iPhone and on one real Android phone:

1. Open the item list on a first visit and let the download finish.
2. Search, and open a few items.
3. Use another app for ten minutes, then return to the page.
4. Open the site again the next day.

Each time **Report a bug** has to say that the game data came from the copy in this browser. Keep the server until both phones pass, or until the maintainer decides to go without the trial.

Once the site no longer depends on the server and the trial has passed, make these changes together.

- Delete `.github/workflows/deploy.yml`, `fly.toml`, `Dockerfile` and `.dockerignore`. The follower invokes Fly, whose configuration selects the Dockerfile. The image build uses the ignore file.
- In `crates/ddo-api/tests/query_time_limit.rs`, keep the local server tests. Give them the local `/health` path and an explicit test log filter that preserves their log assertions. Remove the Fly configuration reader and the deployment-only memory pool assertion. Run `cargo test -p ddo-api --test query_time_limit` with the files gone.
- Remove the follower's exact commit and time lookup from `checked-dataset.mjs` and its tests. Keep the comparison of a skipped build with the published pair. Remove the follower's allowance in `live_api_mentions.rs`, its `WORKFLOWS` entry in `ci_runs_the_same_checks.rs`, and its steps and assertions in `publishing-workflow.test.mjs`. Keep the two-publication test through the Pages check.
- `ci_job_time_limits.rs` discovers the remaining workflows automatically. The paths in `xtask/tests/changed_checks.rs` and the recorded run in `fixtures/github-answers.json` are examples. Neither opens the deleted files.

Confirm building and publishing still pass. Stop the server and delete the `FLY_API_TOKEN` secret.

## Bringing the backup back while the server still runs

A manual Fly rollback lasts only while Deploy is disabled. Follow [Going back](#going-back) to disable it with `gh workflow disable deploy.yml` before a rollback and drain existing runs. Even a failed push can trigger redeployment. If Deploy is disabled, keep it disabled until the intended version is on Pages.

1. If deleted, recreate the Vercel token for the site project and store it as `VERCEL_CACHE_TOKEN`.
2. Find **Stop storing server answers at Vercel and clearing them on deploy** on the current `main` with
   ```sh
   git fetch origin
   git log origin/main --format='%H %s' --grep='^Stop storing server answers at Vercel and clearing them on deploy$'
   ```
   Revert the matching commit with `git revert <commit>`. Give the restoration its own entry in `docs/served-changes.md` and push both changes. The address check stays green because only the already allowed follower needs the address.
3. If Deploy was disabled, wait for the restored version to reach Pages, then run `gh workflow enable deploy.yml` and `gh workflow run deploy.yml --ref main`. Wait for the new Deploy run to pass. The server must send both shared-cache headers again and the clearing job must work.
4. Only then revert the site's half as described in `ddo-tools/docs/browser-copy.md`. Reversing the order would restore server traffic before shared caching was ready.
