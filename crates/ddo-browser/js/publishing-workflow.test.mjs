import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

import { execFile } from 'node:child_process'
import { mkdtemp, readFile, rm } from 'node:fs/promises'
import http from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { promisify } from 'node:util'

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
  assert.match(jobs.get('publish'), /if: needs.build.outputs.is_newer == 'true'/)
  assert.match(jobs.get('publish'), /if: steps.guard.outputs.deploy == 'true'\n +uses: actions\/deploy-pages/)
  assert.match(jobs.get('check'), /^    if: needs.build.outputs.is_newer == 'true'$/m)
  assert.match(jobs.get('check'), /if: needs.publish.outputs.is_current == 'true'\n +run: \|[\s\S]*published.mjs check/)
  assert.match(jobs.get('check'), /if: needs.publish.outputs.is_current == 'false'\n +run: \|[\s\S]*checked-dataset.mjs/)
  const dataset = workflow(build)
  assert.ok(dataset.indexOf('check-redirects') > dataset.indexOf('wiki-tooltips'))
  assert.ok(dataset.indexOf('actions/upload-artifact') > dataset.indexOf('check-redirects'))
  assert.match(dataset, /published.mjs database .*--out deployed.sqlite/)
})

async function step(t, name, id, pair, variables) {
  const script = workflow(name).split(`        id: ${id}\n`)[1].split('        run: |\n')[1].match(/^(?:          .*\n)+/)[0]
  const directory = await mkdtemp(join(tmpdir(), 'workflow-'))
  t.after(() => rm(directory, { recursive: true }))
  const server = http.createServer((request, response) => {
    if (request.url !== '/latest.json' || !pair) return response.writeHead(404).end()
    const [api_commit, built_at] = pair.split(' ')
    response.end(JSON.stringify({ api_commit, dataset: { built_at, upstream_sha: 'abc' } }))
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  t.after(() => server.close())
  const env = {
    PATH: process.env.PATH, LIVE_API: 'http://127.0.0.1:1', GITHUB_OUTPUT: join(directory, 'outputs'),
    BROWSER_API: `http://127.0.0.1:${server.address().port}`, ...variables,
  }
  await promisify(execFile)('bash', ['-eo', 'pipefail', '-c', script.replace(/^          /gm, '')], { env, cwd: directory })
  return Object.fromEntries((await readFile(env.GITHUB_OUTPUT, 'utf8')).trim().split('\n').map(line => line.split('=')))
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
