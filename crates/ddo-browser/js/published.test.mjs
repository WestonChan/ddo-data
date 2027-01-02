import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { fileURLToPath } from 'node:url'
import { mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises'
import http from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { brotliCompressSync, gzipSync } from 'node:zlib'
import { DESCRIPTION_FILE, FIRST_VISIT_BYTE_LIMIT, pairFileName, sha256Hex } from './pair-files.mjs'
import { checkPublishedPair, keepReplacedFiles } from './published.mjs'

const githubAhead = async () => ({ status: 'ahead' })
const NOW = new Date('2026-12-24T12:00:00.000Z')
const minutesAgo = (minutes) => new Date(NOW.getTime() - minutes * 60_000)

function pairFile(kind, text) {
  const contents = Buffer.from(text)
  const sha256 = sha256Hex(contents)
  return { file: pairFileName(kind, sha256), sha256, bytes: contents.length, contents }
}

function pairOf(apiText, databaseText, apiCommit = 'new-commit') {
  const files = [pairFile('api', apiText), pairFile('database', databaseText)]
  const [api, database] = files.map(({ contents, ...described }) => described)
  return { description: { format: 1, answer_shapes: sha256Hex('A'), schema_version: 57, dataset: { built_at: NOW.toISOString(), upstream_sha: 'abc' }, api, database, api_commit: apiCommit, kept_files: [] }, files }
}

async function outputHolding(t, { description, files }) {
  const outputDirectory = await mkdtemp(join(tmpdir(), 'published-pair-'))
  t.after(() => rm(outputDirectory, { recursive: true }))
  await writeFile(join(outputDirectory, DESCRIPTION_FILE), JSON.stringify(description))
  await Promise.all(files.map(({ file, contents }) => writeFile(join(outputDirectory, file), contents)))
  return outputDirectory
}

async function siteServing(t, answer) {
  const server = http.createServer((request, response) => {
    const file = request.url.slice(1)
    const { status = 200, headers = {}, contents = '' } = answer(file, request.method) ?? { status: 404 }
    response.writeHead(status, { 'access-control-allow-origin': '*', ...headers }).end(contents)
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  t.after(() => server.close())
  return `http://127.0.0.1:${server.address().port}`
}

function answersFromDirectory(directory) {
  const contentsByFile = new Map()
  return {
    async load() {
      contentsByFile.clear()
      for (const file of await readdir(directory)) contentsByFile.set(file, await readFile(join(directory, file)))
    },
    answer: (file) => (contentsByFile.has(file) ? { contents: contentsByFile.get(file) } : undefined),
  }
}

async function publishedInOrder(t, publishes) {
  let live = { answer: () => undefined }
  const siteUrl = await siteServing(t, (file) => live.answer(file))
  let outputDirectory
  for (const { pair, at } of publishes) {
    outputDirectory = await outputHolding(t, pair)
    await keepReplacedFiles({ github: githubAhead, siteUrl, outputDirectory, now: at, firstPublish: true })
    live = answersFromDirectory(outputDirectory)
    await live.load()
  }
  const description = JSON.parse(await readFile(join(outputDirectory, DESCRIPTION_FILE), 'utf8'))
  return { description, files: (await readdir(outputDirectory)).sort() }
}

function fileNames(...pairs) {
  const names = pairs.flatMap(({ files }) => files.map(({ file }) => file))
  return [...new Set([...names, DESCRIPTION_FILE])].sort()
}

test('the first publish finds no description and keeps nothing', async (t) => {
  const pair = pairOf('api 1', 'database 1')
  const { description, files } = await publishedInOrder(t, [{ pair, at: NOW }])
  assert.deepEqual(description.kept_files, [])
  assert.deepEqual(files, fileNames(pair))
})

test('any answer but a missing description stops the publish', async (t) => {
  const siteUrl = await siteServing(t, () => ({ status: 503 }))
  const outputDirectory = await outputHolding(t, pairOf('api 1', 'database 1'))
  await assert.rejects(keepReplacedFiles({ github: githubAhead, siteUrl, outputDirectory, now: NOW }), /answered 503/)
})

test('the replaced pair is kept however long ago it was replaced', async (t) => {
  const first = pairOf('api 1', 'database 1')
  const second = pairOf('api 2', 'database 2')
  const { description, files } = await publishedInOrder(t, [
    { pair: first, at: minutesAgo(5000) },
    { pair: second, at: minutesAgo(4000) },
    { pair: second, at: NOW },
  ])
  assert.deepEqual(
    description.kept_files,
    first.files.map(({ file }) => ({ file, replaced_at: minutesAgo(4000).toISOString() })),
  )
  assert.deepEqual(files, fileNames(first, second))
})

test('a file replaced 59 minutes ago stays and one replaced 61 minutes ago goes', async (t) => {
  const pairs = ['1', '2', '3', '4'].map((release) => pairOf(`api ${release}`, `database ${release}`))
  const { files } = await publishedInOrder(t, [
    { pair: pairs[0], at: minutesAgo(90) },
    { pair: pairs[1], at: minutesAgo(61) },
    { pair: pairs[2], at: minutesAgo(59) },
    { pair: pairs[3], at: NOW },
  ])
  assert.deepEqual(files, fileNames(pairs[1], pairs[2], pairs[3]))
})

test('a file the new pair still uses is not listed as replaced', async (t) => {
  const first = pairOf('api 1', 'database 1')
  const second = pairOf('api 1', 'database 2')
  const { description, files } = await publishedInOrder(t, [
    { pair: first, at: minutesAgo(10) },
    { pair: second, at: NOW },
  ])
  assert.deepEqual(description.kept_files, [{ file: first.description.database.file, replaced_at: NOW.toISOString() }])
  assert.deepEqual(files, fileNames(first, second))
})

test('a pair published again after another one is no longer listed as replaced', async (t) => {
  const first = pairOf('api 1', 'database 1')
  const second = pairOf('api 2', 'database 2')
  const { description } = await publishedInOrder(t, [
    { pair: first, at: minutesAgo(20) },
    { pair: second, at: minutesAgo(10) },
    { pair: first, at: NOW },
  ])
  assert.deepEqual(
    description.kept_files.map(({ file }) => file),
    second.files.map(({ file }) => file),
  )
})

test('a kept file whose bytes do not match its name stops the publish', async (t) => {
  const live = pairOf('api 1', 'database 1')
  const siteUrl = await siteServing(t, (file) =>
    file === DESCRIPTION_FILE ? { contents: JSON.stringify(live.description) } : { contents: 'other bytes' },
  )
  const outputDirectory = await outputHolding(t, pairOf('api 2', 'database 2'))
  await assert.rejects(keepReplacedFiles({ github: githubAhead, siteUrl, outputDirectory, now: NOW }), /bytes its name promises/)
})

test('a live description cannot name a file outside the output directory', async (t) => {
  const live = pairOf('api 1', 'database 1')
  live.description.kept_files = [{ file: '../escaped.bin', replaced_at: NOW.toISOString() }]
  const siteUrl = await siteServing(t, (file) => ({
    contents: file === DESCRIPTION_FILE ? JSON.stringify(live.description) : 'api 1',
  }))
  const outputDirectory = await outputHolding(t, pairOf('api 2', 'database 2'))
  await assert.rejects(keepReplacedFiles({ github: githubAhead, siteUrl, outputDirectory, now: NOW }), /is not the name of/)
})

function siteHolding(t, { description, files }, changedAnswer = () => undefined) {
  const contentsByFile = new Map(files.map(({ file, contents }) => [file, contents]))
  contentsByFile.set(DESCRIPTION_FILE, Buffer.from(JSON.stringify(description)))
  return siteServing(t, (file) => changedAnswer(file, contentsByFile.get(file)) ?? { contents: contentsByFile.get(file) })
}

test('the check counts the bytes of all three files as they were sent', async (t) => {
  const pair = pairOf('api 1', 'database 1')
  const sentDescription = gzipSync(JSON.stringify(pair.description))
  const siteUrl = await siteHolding(t, pair, (file) =>
    file === DESCRIPTION_FILE ? { headers: { 'content-encoding': 'gzip' }, contents: sentDescription } : undefined,
  )
  const sentByteCount = await checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 })
  assert.equal(sentByteCount, sentDescription.length + 'api 1'.length + 'database 1'.length)
})

test('the check waits until the description names the commit', async (t) => {
  const pair = pairOf('api 1', 'database 1')
  let descriptionRequests = 0
  const siteUrl = await siteHolding(t, pair, (file) => {
    if (file !== DESCRIPTION_FILE) return undefined
    descriptionRequests += 1
    if (descriptionRequests === 1) return { status: 503 }
    if (descriptionRequests === 2) return { status: 404 }
    if (descriptionRequests < 12) return { contents: JSON.stringify({ ...pair.description, api_commit: 'old-commit' }) }
    return undefined
  })
  await checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 })
  assert.equal(descriptionRequests, 13)
})

test('the check gives up after twelve descriptions of another commit', async (t) => {
  let descriptionRequests = 0
  const siteUrl = await siteHolding(t, pairOf('api 1', 'database 1', 'old-commit'), () => {
    descriptionRequests += 1
  })
  const check = checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 })
  await assert.rejects(check, /names new-commit after 12 tries: it names old-commit/)
  assert.equal(descriptionRequests, 12)
})

const inGzip = (contents) => ({ headers: { 'content-encoding': 'gzip' }, contents: gzipSync(contents) })

test('the check accepts files the host wraps in gzip and counts them as sent', async (t) => {
  const pair = pairOf('api 1', 'database 1')
  const siteUrl = await siteHolding(t, pair, (file, contents) => inGzip(contents))
  const sentByteCount = await checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 })
  const everyFile = [JSON.stringify(pair.description), 'api 1', 'database 1']
  assert.equal(
    sentByteCount,
    everyFile.reduce((total, contents) => total + gzipSync(contents).length, 0),
  )
})

test('a file that holds other bytes fails the check, wrapped or not', async (t) => {
  for (const otherBytes of [{ contents: 'other bytes' }, inGzip('other bytes')]) {
    const siteUrl = await siteHolding(t, pairOf('api 1', 'database 1'), (file) =>
      file.startsWith('database-') ? otherBytes : undefined,
    )
    const check = checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 })
    await assert.rejects(check, /database-.* does not hold the bytes its description promises/)
  }
})

test('a replaced file the host wraps in gzip is kept as it was published', async (t) => {
  const live = pairOf('api 1', 'database 1')
  const siteUrl = await siteHolding(t, live, (file, contents) => inGzip(contents))
  const outputDirectory = await outputHolding(t, pairOf('api 2', 'database 2'))
  await keepReplacedFiles({ github: githubAhead, siteUrl, outputDirectory, now: NOW })
  for (const { file, contents } of live.files) {
    assert.deepEqual(await readFile(join(outputDirectory, file)), contents)
  }
})

test('a file other sites cannot read fails the check', async (t) => {
  const siteUrl = await siteHolding(t, pairOf('api 1', 'database 1'), (file, contents) =>
    file.startsWith('api-') ? { headers: { 'access-control-allow-origin': 'https://example.com' }, contents } : undefined,
  )
  const check = checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 })
  await assert.rejects(check, /api-.* cannot be read by another site/)
})

test('a missing file fails the check', async (t) => {
  const siteUrl = await siteHolding(t, pairOf('api 1', 'database 1'), (file) =>
    file.startsWith('api-') ? { status: 404 } : undefined,
  )
  await assert.rejects(checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 }), /api-.* answered 404/)
})

test('a pair at the limit passes only while its description fits too', async (t) => {
  const pair = pairOf('api 1', 'd'.repeat(FIRST_VISIT_BYTE_LIMIT - 'api 1'.length))
  const siteUrl = await siteHolding(t, pair)
  const check = checkPublishedPair({ siteUrl, apiCommit: 'new-commit', pauseMs: 0 })
  await assert.rejects(check, /over the limit of 10000000/)
})

test('database writes only verified, unpacked bytes and allows a missing first publish', async (t) => {
  const bytes = Buffer.from('SQLite format 3\0')
  const pair = pairOf('api', brotliCompressSync(bytes))
  const directory = await outputHolding(t, pair)
  const output = join(directory, 'deployed.sqlite')
  const database = (site, ...flags) => promisify(execFile)(process.execPath, [
    fileURLToPath(new URL('./published.mjs', import.meta.url)), 'database', '--site', site, '--out', output, ...flags,
  ])
  const missing = await siteServing(t, () => undefined)
  await assert.rejects(database(missing), /answered 404/)
  await database(missing, '--first-publish')
  const wrong = await siteHolding(t, pair, (file) =>
    file === pair.description.database.file ? { contents: brotliCompressSync('other') } : undefined,
  )
  await assert.rejects(database(wrong), /bytes its description promises/)
  await assert.rejects(readFile(output), { code: 'ENOENT' })
  await database(await siteHolding(t, pair))
  assert.deepEqual(await readFile(output), bytes)
})

function release(shape, commit = shape) {
  const pair = pairOf('api ' + commit, 'database ' + commit, commit)
  pair.description.answer_shapes = sha256Hex(shape)
  return pair
}

const sequence = (...pairs) => pairs.map((pair, index) => ({ pair, at: minutesAgo((pairs.length - index - 1) * 100) }))

test('keep requires explicit permission to start without a description', async (t) => {
  const siteUrl = await siteServing(t, () => undefined)
  const outputDirectory = await outputHolding(t, release('A'))
  await assert.rejects(keepReplacedFiles({ github: githubAhead, siteUrl, outputDirectory, now: NOW }), /answered 404/)
})

test('a description without earlier pairs becomes a complete earlier entry', async (t) => {
  const first = release('A')
  const second = release('B')
  const siteUrl = await siteHolding(t, first)
  const outputDirectory = await outputHolding(t, second)
  await keepReplacedFiles({ github: githubAhead, siteUrl, outputDirectory, now: NOW })
  const { kept_files, ...previous } = first.description
  assert.deepEqual(JSON.parse(await readFile(join(outputDirectory, DESCRIPTION_FILE))), {
    ...second.description, earlier_pairs: [{ ...previous, replaced_at: NOW.toISOString() }],
  })
})

test('returning to a shape retires its old files even when another pair shares one', async (t) => {
  const first = release('A')
  const second = release('B')
  second.files[0] = first.files[0]
  second.description.api = first.description.api
  const third = release('A', 'new')
  const { description, files } = await publishedInOrder(t, sequence(first, second, third))
  assert.deepEqual(description.earlier_pairs.map(pair => pair.api_commit), ['B'])
  assert.deepEqual(description.kept_files, [{ file: first.description.database.file, replaced_at: NOW.toISOString() }])
  assert.deepEqual(files, fileNames(first, second, third))
})

test('format distinguishes two pairs with identical answer shapes', async (t) => {
  const second = release('A', 'next')
  second.description.format = 2
  const { description } = await publishedInOrder(t, sequence(release('A'), second))
  assert.deepEqual(description.earlier_pairs.map(pair => pair.format), [1])
})

test('the last five other shapes stay newest first, then files get an hour from removal', async (t) => {
  const pairs = Array.from('ABCDEFGHI', shape => release(shape))
  for (const count of [3, 7, 8, 9]) {
    const publishes = sequence(...pairs.slice(0, count))
    if (count === 8) publishes[6].at = minutesAgo(59)
    const { description, files } = await publishedInOrder(t, publishes)
    const earlier = pairs.slice(Math.max(0, count - 6), count - 1).reverse()
    assert.deepEqual(description.earlier_pairs.map(pair => pair.api_commit), earlier.map(pair => pair.description.api_commit))
    assert.deepEqual(files, fileNames(...pairs.slice(count === 9 ? 2 : 0, count)))
  }
})

test('the check asks only for headers of earlier files and requires status and cross-site access', async (t) => {
  const { description } = await publishedInOrder(t, sequence(release('A'), release('B')))
  const requests = []
  const siteUrl = await siteServing(t, (file, method) => {
    if (file === DESCRIPTION_FILE) return { contents: JSON.stringify(description) }
    const current = release('B').files.find(part => part.file === file)
    if (current) return current
    requests.push(method)
    return file.startsWith('api') ? { status: 404 } : { headers: { 'access-control-allow-origin': 'private' } }
  })
  await assert.rejects(checkPublishedPair({ siteUrl, apiCommit: 'B' }), /api-.* answered 404\ndatabase-.* cannot be read/)
  assert.deepEqual(requests, ['HEAD', 'HEAD'])
})

test('stale build outputs cannot carry files over a newer live pair', async (t) => {
  const siteUrl = await siteHolding(t, release('B'))
  const old = release('A')
  const outputDirectory = await outputHolding(t, old)
  const github = async () => ({ status: 'behind' })
  const result = await keepReplacedFiles({ siteUrl, outputDirectory, now: NOW, github })
  assert.equal(result.is_newer, false)
  assert.deepEqual(JSON.parse(await readFile(join(outputDirectory, DESCRIPTION_FILE))), old.description)
  assert.deepEqual((await readdir(outputDirectory)).sort(), fileNames(old))
})

test('even a first publish refuses a null description returned with success', async t => {
  const siteUrl = await siteServing(t, () => ({ contents: 'null' }))
  const outputDirectory = await outputHolding(t, release('A'))
  await assert.rejects(keepReplacedFiles({ siteUrl, outputDirectory, now: NOW, firstPublish: true }), /invalid description/)
})

test('the check waits for the published build time even when the commit has not changed', async t => {
  const pair = release('A')
  let requests = 0
  const siteUrl = await siteHolding(t, pair, file => {
    if (file === DESCRIPTION_FILE && ++requests === 1) {
      const dataset = { ...pair.description.dataset, built_at: minutesAgo(5).toISOString() }
      return { contents: JSON.stringify({ ...pair.description, dataset }) }
    }
  })
  await checkPublishedPair({ siteUrl, apiCommit: 'A', builtAt: NOW.toISOString(), pauseMs: 0 })
  assert.equal(requests, 3)
})
