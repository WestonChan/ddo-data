import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import http from 'node:http'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { test } from 'node:test'
import answers from './fixtures/github-answers.json' with { type: 'json' }
import { checkedDataset, isNewer } from './checked-dataset.mjs'

const run = { ...answers.runs.workflow_runs[0], path: '.github/workflows/build-dataset.yml' }
const artifact = { ...answers.artifacts.artifacts[0], name: 'dataset-20270102T003159Z' }
const exact = { commit: run.head_sha, builtAt: '2027-01-02T00:31:59Z' }

function githubWith(runs, artifacts = [artifact], comparison = answers.compare.later) {
  return async path => {
    if (path.startsWith('actions/workflows/build-dataset.yml/runs?')) {
      const event = new URLSearchParams(path.split('?')[1]).get('event')
      assert.ok(['push', 'workflow_dispatch'].includes(event))
      return { ...answers.runs, workflow_runs: runs.filter(item => item.event === event || item.event === 'pull_request') }
    }
    if (path.startsWith('compare/')) {
      assert.equal(path, `compare/${run.head_sha}...main`)
      return comparison
    }
    assert.match(path, /^actions\/runs\/\d+\/artifacts/)
    return { ...answers.artifacts, artifacts: artifacts.map(item => ({ ...item, id: Number(path.split('/')[2]) })) }
  }
}

for (const lookup of [{}, exact]) {
  test(`malformed dataset names stop ${lookup.commit ? 'the follower' : 'publishing'} before fallback`, async () => {
    for (const name of ['dataset-broken', 'dataset-20270230T003159Z', 'dataset-20270101T250000Z']) {
      const files = [{ ...artifact, name }, artifact]
      await assert.rejects(checkedDataset(lookup, githubWith([run], files)), error =>
        error.message.includes(name) && error.message.includes(String(run.id)))
      const otherBranch = githubWith([run], files, answers.compare.earlier)
      await assert.rejects(checkedDataset(lookup, otherBranch), /No successful main run/)
    }
  })

  test(`only successful main builds count for ${lookup.commit ? 'the follower' : 'publishing'}`, async () => {
    const fork = { ...run.head_repository, id: 123, fork: true }
    for (const changes of [
      { event: 'pull_request', head_repository: fork }, { head_repository: fork }, { head_repository: null },
      { head_branch: 'feature' }, { conclusion: 'failure' }, { conclusion: 'cancelled' },
    ]) {
      await assert.rejects(checkedDataset(lookup, githubWith([{ ...run, ...changes }])), /build-dataset.yml/)
    }
    await assert.rejects(checkedDataset(lookup, githubWith([run], [artifact], answers.compare.earlier)), /build-dataset.yml/)
    for (const files of [[], [{ ...artifact, expired: true }], answers.artifacts.artifacts]) {
      await assert.rejects(checkedDataset(lookup, githubWith([run], files)), /build-dataset.yml/)
    }
    const selected = await checkedDataset(lookup, githubWith([
      { ...run, run_attempt: 3 }, { ...run, run_number: 176, id: 2, event: 'workflow_dispatch' },
    ], [artifact], answers.compare.same))
    assert.deepEqual(selected, { ...exact, artifactId: 2 })
  })
}

test('the follower requires both commit and time', async () => {
  for (const changes of [{ commit: 'other' }, { builtAt: '2027-01-02T00:31:58Z' }]) {
    await assert.rejects(checkedDataset({ ...exact, ...changes }, githubWith([run])), /build-dataset.yml/)
  }
})

test('only a later commit or a later build of the same commit advances the pair', async () => {
  const live = { api_commit: 'live', dataset: { built_at: exact.builtAt } }
  const later = { ...exact, builtAt: '2027-01-03T00:00:00Z' }
  for (const [status, candidate, expected] of [
    ['ahead', exact, true], ['behind', later, false], ['identical', exact, false], ['identical', later, true],
  ]) {
    assert.equal(await isNewer(live, candidate, async path => {
      assert.equal(path, `compare/live...${candidate.commit}`)
      return Object.values(answers.compare).find(answer => answer.status === status)
    }), expected)
  }
  for (const status of ['diverged', 'unknown']) {
    await assert.rejects(isNewer(live, exact, async () => ({ status })), /compare/)
  }
  assert.equal(await isNewer(null, exact), true)
})

async function datasetCommand(t, answer) {
  const server = http.createServer((request, response) => {
    response.end(JSON.stringify(answer(request.url)))
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  t.after(() => server.close())
  const site = `http://127.0.0.1:${server.address().port}`
  const command = fileURLToPath(new URL('./checked-dataset.mjs', import.meta.url))
  const env = { GITHUB_API_URL: site, GITHUB_REPOSITORY: run.repository.full_name, GH_TOKEN: 'stand-in' }
  return (...args) => promisify(execFile)(process.execPath, [command, '--site', site, ...args], { env })
}

test('the comparison command writes the newest checked artifact and its publication state', async t => {
  const command = await datasetCommand(t, path => {
    return path === '/latest.json' ? { api_commit: run.head_sha, dataset: { built_at: exact.builtAt } }
      : path.includes('/compare/') ? answers.compare.same
      : path.includes('/artifacts') ? { ...answers.artifacts, artifacts: [artifact] }
      : answers.runs
  })
  const { stdout } = await command()
  assert.equal(stdout, `api_commit=${run.head_sha}\nartifact_id=${artifact.id}\nis_published=true\n`)
})

test('a changed description justifies skipping publication only if it has overtaken the build', async t => {
  let comparison = answers.compare.later
  const command = await datasetCommand(t, path => path === '/latest.json'
    ? { api_commit: 'live', dataset: { built_at: exact.builtAt } }
    : comparison)
  const check = () => command('--commit', exact.commit, '--built-at', exact.builtAt)
  await assert.rejects(check(), /still newer than the published pair/)
  comparison = answers.compare.earlier
  await check()
})

test('an empty successful build is safe only once its commit is published', async t => {
  const published = { ...run, id: run.id - 1, run_number: run.run_number - 1, head_sha: 'published' }
  const repaired = { ...run, id: run.id + 1, run_number: run.run_number + 1, event: 'workflow_dispatch' }
  const previous = { ...artifact, id: artifact.id - 1 }
  const fresh = { ...artifact, id: artifact.id + 1, name: 'dataset-20270103T003159Z' }
  const cases = [
    ['no artifact', []],
    ['expired', [{ ...artifact, expired: true }]],
    ['old name', answers.artifacts.artifacts],
    ['plural prefix', [{ ...artifact, name: 'datasets-20270102T003159Z' }]],
    ['underscore', [{ ...artifact, name: 'dataset_20270102T003159Z' }]],
    ['usable', [artifact]],
  ]
  let live
  let builds
  const command = await datasetCommand(t, path => {
    if (path === '/latest.json') return { api_commit: live, dataset: { built_at: exact.builtAt } }
    const url = new URL(path, 'http://localhost')
    if (url.pathname.endsWith('/runs')) {
      const workflow_runs = builds.map(([build]) => build).filter(build => build.event === url.searchParams.get('event'))
      return { total_count: workflow_runs.length, workflow_runs }
    }
    if (url.pathname.endsWith('/artifacts')) {
      const [, artifacts] = builds.find(([build]) => url.pathname.endsWith(`/runs/${build.id}/artifacts`))
      return { total_count: artifacts.length, artifacts }
    }
    const [base, head] = url.pathname.split('/compare/')[1].split('...')
    const history = [published.head_sha, run.head_sha, 'next', 'main']
    const order = history.indexOf(head) - history.indexOf(base)
    return order === 0 ? answers.compare.same : order > 0 ? answers.compare.later : answers.compare.earlier
  })
  for (const [name, artifacts] of cases) {
    for (const [state, current] of [['ahead', published.head_sha], ['same', run.head_sha], ['behind', 'next']]) {
      await t.test(`${state}, ${name}`, async () => {
        live = current
        builds = [[run, artifacts], [published, [previous]]]
        if (state === 'ahead' && name !== 'usable') {
          await assert.rejects(command(), error => error.stderr.includes(String(run.id)) && error.stderr.includes('force'))
        } else {
          assert.match((await command()).stdout, new RegExp(`is_published=${state !== 'ahead'}\\n`))
        }
      })
    }
  }
  live = published.head_sha
  for (const head_sha of [run.head_sha, 'next']) {
    await t.test(`a new good build of ${head_sha} unblocks publication`, async () => {
      builds = [[{ ...repaired, head_sha }, [fresh]], [run, []], [published, [previous]]]
      assert.equal((await command()).stdout, `api_commit=${head_sha}\nartifact_id=${fresh.id}\nis_published=false\n`)
    })
  }
  await t.test('a skipped build stays green after all artifacts expire', async () => {
    live = run.head_sha
    builds = [[run, []], [published, [{ ...previous, expired: true }]]]
    assert.match((await command()).stdout, /is_published=true/)
  })
})
