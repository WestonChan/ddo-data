import assert from 'node:assert/strict'
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { brotliDecompressSync, gunzipSync } from 'node:zlib'
import { hashInFileName, sha256Hex } from './pair-files.mjs'
import { packPair } from './pack.mjs'

const API_MODULE = Buffer.from('export const answer = 1\n'.repeat(20))
const DATABASE = Buffer.from('SQLite format 3\0'.repeat(200))

async function emptyDirectory(t) {
  const directory = await mkdtemp(join(tmpdir(), 'packed-pair-'))
  t.after(() => rm(directory, { recursive: true }))
  return directory
}

async function packed(t, changes = {}) {
  const outputDirectory = await emptyDirectory(t)
  return { outputDirectory, pair: await packPair({ apiModule: API_MODULE, database: DATABASE, outputDirectory, ...changes }) }
}

test('both files unpack to what was packed, with the described sizes and hashes', async (t) => {
  const { outputDirectory, pair } = await packed(t)
  const unpackByKind = { api: gunzipSync, database: brotliDecompressSync }
  const originalByKind = { api: API_MODULE, database: DATABASE }
  assert.deepEqual(Object.keys(pair), ['api', 'database'])
  for (const [kind, { file, sha256, bytes, unpacked_bytes }] of Object.entries(pair)) {
    const contents = await readFile(join(outputDirectory, file))
    assert.deepEqual(unpackByKind[kind](contents), originalByKind[kind])
    assert.equal(unpacked_bytes, originalByKind[kind].length)
    assert.equal(bytes, contents.length)
    assert.equal(sha256, sha256Hex(contents))
  }
})

test('a file is named after its contents, and only the changed file gets a new name', async (t) => {
  const { pair } = await packed(t)
  const { pair: packedAgain } = await packed(t)
  const { pair: withNewDatabase } = await packed(t, { database: Buffer.concat([DATABASE, DATABASE]) })
  assert.deepEqual(packedAgain, pair)
  assert.equal(withNewDatabase.api.file, pair.api.file)
  assert.notEqual(withNewDatabase.database.file, pair.database.file)
  for (const { file, sha256 } of Object.values(pair)) assert.ok(sha256.startsWith(hashInFileName(file)))
})

test('a pair one byte over the limit is refused and writes nothing', async (t) => {
  const { pair } = await packed(t)
  const packedByteCount = pair.api.bytes + pair.database.bytes
  await packed(t, { byteLimit: packedByteCount })

  const outputDirectory = await emptyDirectory(t)
  await assert.rejects(
    packPair({ apiModule: API_MODULE, database: DATABASE, outputDirectory, byteLimit: packedByteCount - 1 }),
    new RegExp(`are ${packedByteCount} bytes, over the limit of ${packedByteCount - 1}`),
  )
  assert.deepEqual(await readdir(outputDirectory), [])
})
