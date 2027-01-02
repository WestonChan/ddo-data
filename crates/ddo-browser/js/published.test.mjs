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
  return { description: { format: 1, api, database, api_commit: apiCommit, kept_files: [] }, files }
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
    const { status = 200, headers = {}, contents = '' } = answer(file) ?? { status: 404 }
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
    await keepReplacedFiles({ siteUrl, outputDirectory, now: at })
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
  await assert.rejects(keepReplacedFiles({ siteUrl, outputDirectory, now: NOW }), /answered 503/)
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
  await assert.rejects(keepReplacedFiles({ siteUrl, outputDirectory, now: NOW }), /bytes its name promises/)
})

test('a live description cannot name a file outside the output directory', async (t) => {
  const live = pairOf('api 1', 'database 1')
  live.description.kept_files = [{ file: '../escaped.bin', replaced_at: NOW.toISOString() }]
  const siteUrl = await siteServing(t, (file) => ({
    contents: file === DESCRIPTION_FILE ? JSON.stringify(live.description) : 'api 1',
  }))
  const outputDirectory = await outputHolding(t, pairOf('api 2', 'database 2'))
  await assert.rejects(keepReplacedFiles({ siteUrl, outputDirectory, now: NOW }), /is not the name of/)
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
  await keepReplacedFiles({ siteUrl, outputDirectory, now: NOW })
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
