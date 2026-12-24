import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const PUBLISHING_RIGHTS = ['pages: write', 'id-token: write']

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

test('a deploy shares neither a queue nor a step with publishing', () => {
  const deploy = workflow('deploy')
  assert.ok(queueName(deploy))
  assert.ok(queueName(workflow('publish-browser-api')))
  assert.notEqual(queueName(deploy), queueName(workflow('publish-browser-api')))
  assert.deepEqual([...jobsByName(deploy).keys()], ['build-and-deploy', 'clear-shared-cache'])
  for (const publishingText of ['github.io', 'published.mjs', 'browser-api --', ...PUBLISHING_RIGHTS]) {
    assert.ok(!deploy.includes(publishingText), `deploy.yml holds ${publishingText}`)
  }
})

test('only the job that runs no code of ours may publish', () => {
  const text = workflow('publish-browser-api')
  assert.match(text, /^permissions: \{\}$/m)
  const jobs = jobsByName(text)
  assert.deepEqual([...jobs.keys()], ['compare', 'build', 'publish', 'check'])
  for (const [name, body] of jobs) {
    const heldRights = PUBLISHING_RIGHTS.filter((right) => body.includes(right))
    assert.deepEqual(heldRights, name === 'publish' ? PUBLISHING_RIGHTS : [], name)
  }
  assert.doesNotMatch(jobs.get('publish'), /checkout|cargo|node /)
})
