import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises'
import http from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { test } from 'node:test'
import { promisify } from 'node:util'

import answers from './fixtures/github-answers.json' with { type: 'json' }
import { packPair } from './pack.mjs'
import { sha256Hex } from './pair-files.mjs'

function workflow(name) {
  return readFileSync(new URL(`../../../.github/workflows/${name}.yml`, import.meta.url), 'utf8')
}

function queueName(text) {
  return /^concurrency:\n {2}group: (.+)$/m.exec(text)?.[1]
}

function jobsByName(text) {
  const [, ...namesAndBodies] = text.slice(text.indexOf('\njobs:\n')).split(/^ {2}([a-z-]+):\n/m)
  return new Map(namesAndBodies.flatMap((part, index) => (index % 2 === 0 ? [[part, namesAndBodies[index + 1]]] : [])))
}

const build = 'build-dataset'
const publish = 'publish-browser-api'
const deploy = 'deploy'

test('three independent queues follow the preceding workflow by name and only Deploy knows the server', () => {
  const chain = [build, publish, deploy].map(workflow)
  assert.equal(new Set(chain.map(queueName).filter(Boolean)).size, 3)
  for (const [index, text] of chain.entries()) {
    assert.match(text, /cancel-in-progress: false/)
    if (index < 2) assert.doesNotMatch(text, /LIVE_API|flyctl|FLY_API_TOKEN|fly\.dev/i)
    if (index === 0) {
      assert.doesNotMatch(text, /workflow_run/)
      assert.match(text, /push:\n    branches: \[main\]/)
    } else {
      const previous = /^name: (.+)$/m.exec(chain[index - 1])[1]
      assert.equal(/^    workflows: \[(.+)\]$/m.exec(text)[1], previous)
      assert.match(text, /types: \[completed\]/)
      assert.doesNotMatch(text, /github\.(event|head_ref)|^  push:/m)
    }
  }
})

test('only the job running no repository code can write Pages', () => {
  const read = ['contents: read']
  const download = [...read, 'actions: read']
  for (const [name, expected] of [
    [build, { build: read }],
    [publish, { compare: download, build: download, publish: ['pages: write', 'id-token: write'], check: read }],
    [deploy, { 'build-and-deploy': download }],
  ]) {
    const text = workflow(name)
    assert.match(text, /^permissions: \{\}$/m)
    const jobs = jobsByName(text)
    assert.deepEqual([...jobs.keys()], Object.keys(expected))
    for (const [job, body] of jobs) {
      const rights = body.match(/^    permissions:\n((?:      .+\n)+)/m)?.[1].trim()
      assert.deepEqual(rights?.split(/\n +/) ?? [], expected[job])
    }
    if (name === publish) {
      const writer = jobs.get('publish')
      assert.doesNotMatch(writer, /checkout|cargo|node |\.mjs/)
      assert.deepEqual([...writer.matchAll(/uses: (.+)/g)].map(match => match[1]), ['actions/deploy-pages@v5'])
    }
  }
})

test('a stale build cannot upload or publish and only the current pair is checked', () => {
  const jobs = jobsByName(workflow(publish))
  assert.match(jobs.get('build'), /is_newer: \$\{\{ steps.keep.outputs.is_newer \}\}/)
  assert.match(jobs.get('build'), /if: steps.keep.outputs.is_newer == 'true'\n +uses: actions\/upload-pages-artifact/)
  assert.match(jobs.get('publish'), /if: steps.guard.outputs.deploy == 'true'\n +uses: actions\/deploy-pages/)
  assert.match(jobs.get('check'), /if: needs.publish.outputs.is_current == 'true'\n +run: \|[\s\S]*published.mjs check/)
  assert.match(jobs.get('check'), /if: needs.publish.outputs.is_current == 'false'\n +run: \|[\s\S]*checked-dataset.mjs/)
  const dataset = workflow(build)
  assert.ok(dataset.indexOf('check-redirects') > dataset.indexOf('wiki-tooltips'))
  assert.ok(dataset.indexOf('actions/upload-artifact') > dataset.indexOf('check-redirects'))
  assert.match(dataset, /published.mjs database .*--out deployed.sqlite/)
})

test('job conditions and dependencies pass every new build on to publication', () => {
  const conditions = name => [...jobsByName(workflow(name))].map(([job, body]) =>
    [job, ...Array.from(body.matchAll(/^    (?:needs|if): (.+)$/gm), match => match[1])])
  assert.deepEqual(conditions(build), [['build', "github.ref == 'refs/heads/main'"]])
  assert.deepEqual(conditions(publish), [
    ['compare'],
    ['build', 'compare', "${{ needs.compare.outputs.is_published == 'false' }}"],
    ['publish', 'build', "needs.build.outputs.is_newer == 'true'"],
    ['check', '[compare, build, publish]', "needs.build.outputs.is_newer == 'true'"],
  ])
  assert.deepEqual(conditions(deploy).find(([job]) => job === 'build-and-deploy'), ['build-and-deploy'])
})

function workflowStep(job, selector) {
  const steps = job.split(/^      - /m).slice(1).filter(step => step.includes(selector))
  assert.equal(steps.length, 1, selector)
  return steps[0]
}

async function localSite(t, answer) {
  const server = http.createServer(answer)
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  t.after(() => server.close())
  return `http://127.0.0.1:${server.address().port}`
}

async function workspace(t) {
  const directory = await mkdtemp(join(tmpdir(), 'workflow-'))
  t.after(() => rm(directory, { recursive: true }))
  await symlink(new URL('../../', import.meta.url), join(directory, 'crates'))
  return directory
}

async function runStep(directory, step, variables) {
  const script = step.match(/^        run: (.+)$/m)[1]
  const bash = script === '|' ? step.split('        run: |\n')[1].match(/^(?:          .*\n)+/)[0] : script
  const env = {
    PATH: process.env.PATH, LIVE_API: 'http://127.0.0.1:1', ...variables,
    GITHUB_OUTPUT: join(directory, 'outputs'), GITHUB_ENV: join(directory, 'environment'),
  }
  if (step.includes('GH_TOKEN: ${{ github.token }}')) env.GH_TOKEN = 'stand-in'
  const sqlite = `sqlite3() { node -e 'const db = new (require("node:sqlite").DatabaseSync)(process.argv[1]); console.log(db.prepare(process.argv[2]).get().built_at)' "$@"; }`
  await Promise.all([env.GITHUB_OUTPUT, env.GITHUB_ENV].map(path => writeFile(path, '')))
  await promisify(execFile)('bash', ['-eo', 'pipefail', '-c', sqlite + '\n' + bash.replace(/^          /gm, '')], {
    env, cwd: directory, timeout: 20_000,
  })
  const lines = await Promise.all([env.GITHUB_OUTPUT, env.GITHUB_ENV].map(path => readFile(path, 'utf8')))
  return Object.fromEntries(lines.join('').trim().split('\n').filter(Boolean).map(line => line.split('=')))
}

async function step(t, name, id, pair, variables) {
  const job = jobsByName(workflow(name)).get(name === build ? 'build' : 'publish')
  const site = await localSite(t, (request, response) => {
    if (request.url !== '/latest.json' || !pair) return response.writeHead(404).end()
    const [api_commit, built_at] = pair.split(' ')
    response.end(JSON.stringify({ api_commit, dataset: { built_at, upstream_sha: 'abc' } }))
  })
  return runStep(await workspace(t), workflowStep(job, `id: ${id}`), { BROWSER_API: site, ...variables })
}

const first = 'first 2027-01-02T00:31:59Z'
const second = 'second 2027-01-03T00:31:59Z'

test('the build compares with Pages even with the server unreachable', async t => {
  const compare = (pair, flags) => step(t, build, 'compare', pair, { GITHUB_SHA: 'first', ...flags })
  assert.equal((await compare(first)).changed, 'false')
  assert.equal((await compare(first, { FORCE: 'true' })).changed, 'true')
  assert.equal((await compare(second)).changed, 'true')
  await assert.rejects(compare(null))
  assert.equal((await compare(null, { FIRST_PUBLISH: 'true' })).changed, 'true')
})

test('publish accepts only the merged pair or the already published build', async t => {
  const guard = (pair, replaced = first) => step(t, publish, 'guard', pair, { REPLACED: replaced, BUILT: second })
  assert.deepEqual(await guard(first), { deploy: 'true', is_current: 'true' })
  assert.deepEqual(await guard(second), { deploy: 'false', is_current: 'true' })
  assert.deepEqual(await guard('second 2027-01-04T00:31:59Z'), { deploy: 'false', is_current: 'false' })
  await assert.rejects(guard(null), /latest.json answered 404/)
  assert.deepEqual(await guard(null, 'none'), { deploy: 'true', is_current: 'true' })
})

function githubPage(url, field, entries) {
  const count = Number(url.searchParams.get('per_page'))
  const start = (Number(url.searchParams.get('page')) - 1) * count
  return { total_count: entries.length, [field]: entries.slice(start, start + count) }
}

function githubResponse(url, builds, published) {
  const path = url.pathname
  const current = builds.find(build => build.outputDirectory === published)
  if (path.endsWith('/build-dataset.yml/runs')) {
    const event = url.searchParams.get('event')
    const commit = url.searchParams.get('head_sha')
    const runs = builds.map(build => build.run).reverse()
    const skipped = current ? Array.from({ length: 100 }, (_, i) => ({
      ...current.run, id: current.run.id + 100 - i, run_number: current.run.run_number + 100 - i,
    })) : []
    return githubPage(url, 'workflow_runs', [...skipped, ...runs].filter(run =>
      run.event === event && (!commit || commit === run.head_sha)))
  }
  if (path.endsWith('/artifacts')) {
    const build = builds.find(build => path.endsWith(`/runs/${build.run.id}/artifacts`))
    const expired = Array.from({ length: 100 }, (_, i) => ({
      ...answers.artifacts.artifacts[0], id: i + 1, expired: true,
    }))
    return githubPage(url, 'artifacts', build ? [...expired, build.artifact] : [])
  }
  if (path.includes('/compare/')) {
    const [base, head] = path.split('/compare/')[1].split('...')
    const index = commit => builds.findIndex(build => build.run.head_sha === commit)
    const difference = (head === 'main' ? builds.length - 1 : index(head)) - index(base)
    return difference === 0 ? answers.compare.same : difference > 0 ? answers.compare.later : answers.compare.earlier
  }
}

function stepOutputs(job, id, outputs) {
  const declarations = job.matchAll(/^      (\w+): \$\{\{ steps\.(\w+)\.outputs\.(\w+) \}\}$/gm)
  return Object.fromEntries([...declarations].filter(([, , step]) => step === id)
    .map(([, name, , key]) => [name, outputs[key]]))
}

function buildInputs(step, outputs) {
  const bindings = step.matchAll(/^          (\w+): \$\{\{ needs\.build\.outputs\.(\w+) \}\}$/gm)
  return Object.fromEntries([...bindings].map(([, variable, key]) => [variable, outputs[key]]))
}

test('two checked datasets advance Pages and the follower selects each published artifact', async t => {
  const builder = jobsByName(workflow(build)).get('build')
  const jobs = jobsByName(workflow(publish))
  const follower = jobsByName(workflow(deploy)).get('build-and-deploy')
  const builds = []
  let published
  const site = await localSite(t, async (request, response) => {
    const url = new URL(request.url, 'http://localhost')
    if (url.pathname.startsWith('/repos/')) {
      if (request.headers.authorization !== 'Bearer stand-in') return response.writeHead(401).end()
      const answer = githubResponse(url, builds, published)
      if (answer) return response.end(JSON.stringify(answer))
    }
    response.setHeader('access-control-allow-origin', '*')
    const contents = published && await readFile(join(published, url.pathname)).catch(() => undefined)
    if (!contents) return response.writeHead(404).end()
    response.end(contents)
  })
  const recorded = answers.runs.workflow_runs[0]
  const env = { BROWSER_API: site, GITHUB_API_URL: site, GITHUB_REPOSITORY: recorded.repository.full_name }
  for (const built_at of ['2027-01-02T00:31:59Z', '2027-01-03T00:31:59Z']) {
    const directory = await workspace(t)
    const offset = builds.length * 101
    const commit = offset ? sha256Hex(built_at).slice(0, 40) : recorded.head_sha
    const run = {
      ...recorded, id: recorded.id + offset, run_number: recorded.run_number + offset,
      head_sha: commit, event: 'workflow_dispatch', path: '.github/workflows/build-dataset.yml',
    }
    const flags = { ...env, GITHUB_SHA: commit, FIRST_PUBLISH: String(!published) }
    const execute = (job, selector, inputs) => runStep(directory, workflowStep(job, selector), { ...flags, ...inputs })
    assert.equal((await execute(builder, 'id: compare')).changed, 'true')
    const db = new DatabaseSync(join(directory, 'ddo.db'))
    db.exec('CREATE TABLE dataset_version (built_at TEXT)')
    db.prepare('INSERT INTO dataset_version VALUES (?)').run(built_at)
    db.close()
    const named = await execute(builder, 'Name the checked dataset')
    const upload = workflowStep(builder, 'uses: actions/upload-artifact')
    assert.match(upload, /^        if: steps\.compare\.outputs\.changed == 'true'$/m)
    const name = named[upload.match(/name: \$\{\{ env\.(\w+) \}\}/)[1]]
    const artifact = { ...answers.artifacts.artifacts[0], id: answers.artifacts.artifacts[0].id + offset, name }
    const outputDirectory = join(directory, 'target/site/browser-api')
    builds.push({ run, artifact, directory, outputDirectory, built_at })

    const compare = jobs.get('compare')
    const selected = stepOutputs(compare, 'dataset', await execute(compare, 'id: dataset'))
    assert.deepEqual(selected, { api_commit: commit, artifact_id: String(artifact.id), is_published: 'false' })
    const chosen = builds.find(build => String(build.artifact.id) === selected.artifact_id)
    const database = await readFile(join(chosen.directory, 'ddo.db'))
    const packed = await packPair({ apiModule: Buffer.from('module'), database, outputDirectory })
    const description = {
      ...packed, api_commit: selected.api_commit, dataset: { built_at: chosen.built_at, upstream_sha: 'abc' },
      format: 1, answer_shapes: sha256Hex('shape'), schema_version: 58, earlier_pairs: [], kept_files: [],
    }
    await writeFile(join(outputDirectory, 'latest.json'), JSON.stringify(description))
    const merge = jobs.get('build')
    const keep = workflowStep(merge, 'id: keep')
    assert.match(keep, /^          GH_TOKEN: \$\{\{ github.token \}\}$/m)
    const outputs = stepOutputs(merge, 'keep', await execute(merge, 'id: keep'))
    assert.equal(outputs.is_newer, 'true')
    assert.equal(outputs.built, `${commit} ${built_at}`)
    const writer = jobs.get('publish')
    const fromBuild = (job, selector) => execute(job, selector, buildInputs(workflowStep(job, selector), outputs))
    const guard = await fromBuild(writer, 'id: guard')
    assert.equal(guard.deploy, 'true')
    assert.equal(stepOutputs(writer, 'guard', guard).is_current, 'true')
    published = outputDirectory
    const check = jobs.get('check')
    await fromBuild(check, 'Check the published copy')
    const current = await (await fetch(site + '/latest.json')).json()
    assert.equal(current.api_commit, commit)
    assert.equal(current.dataset.built_at, built_at)
    const afterSkips = stepOutputs(compare, 'dataset', await execute(compare, 'id: dataset'))
    assert.deepEqual(afterSkips, { ...selected, is_published: 'true' })
    const serving = await localSite(t, (request, response) => {
      if (request.url !== '/v1/version') return response.writeHead(404).end()
      response.end(JSON.stringify({ api_commit: current.api_commit, dataset: current.dataset }))
    })
    const equal = await execute(follower, 'id: compare', { LIVE_API: serving })
    assert.equal(equal.changed, 'false')
    const live = await execute(follower, 'id: compare')
    assert.equal(live.changed, 'true')
    assert.equal(live.commit, commit)
    assert.equal(live.DATA_SHA, current.dataset.upstream_sha)
    const lookup = await execute(follower, 'id: dataset', live)
    assert.equal(lookup.artifact_id, selected.artifact_id)
  }
})
