import assert from 'node:assert/strict'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const LARGEST_MEMORY_PER_DATABASE_BYTE = 2.5

const { values } = parseArgs({
  options: {
    description: { type: 'string' },
    files: { type: 'string' },
    requests: { type: 'string' },
    out: { type: 'string' },
  },
})
if (!values.description || !values.files || !values.requests || !values.out) {
  console.error('usage: answers.mjs --description FILE --files DIR --requests FILE --out DIR')
  process.exit(2)
}

const description = JSON.parse(await readFile(values.description, 'utf8'))
const requests = JSON.parse(await readFile(values.requests, 'utf8'))
const [packedApi, databaseFile] = await Promise.all(
  [description.api, description.database].map(({ file }) => readFile(join(values.files, file))),
)

const openGameDataApi = await openingFunction(packedApi)
await assert.rejects(openGameDataApi(description, withOneChangedByte(databaseFile)), /should have SHA-256/)

const gameDataApi = await openGameDataApi(description, databaseFile)
const largestMemoryByteCount = LARGEST_MEMORY_PER_DATABASE_BYTE * description.database.unpacked_bytes
const memoryByteCount = gameDataApi.memoryByteCount()
assert.ok(
  memoryByteCount <= largestMemoryByteCount,
  `the open API holds ${memoryByteCount} bytes of memory, over the limit of ${largestMemoryByteCount}`,
)

await mkdir(values.out, { recursive: true })
const answerHeads = []
for (const [position, pathAndQuery] of requests.entries()) {
  const { status, location, body } = gameDataApi.answer(pathAndQuery)
  answerHeads.push({ status, location })
  await writeFile(join(values.out, `${position}.body`), body)
}
await writeFile(join(values.out, 'heads.json'), `${JSON.stringify(answerHeads)}\n`)
console.log(`answered ${requests.length} requests, holding ${memoryByteCount} bytes of memory once open`)

async function openingFunction(packedApiFile) {
  const unpackedApi = new Blob([packedApiFile]).stream().pipeThrough(new DecompressionStream('gzip'))
  const moduleDirectory = await mkdtemp(join(tmpdir(), 'game-data-api-'))
  try {
    const modulePath = join(moduleDirectory, 'api.mjs')
    await writeFile(modulePath, unpackedApi)
    return (await import(pathToFileURL(modulePath))).openGameDataApi
  } finally {
    await rm(moduleDirectory, { recursive: true })
  }
}

function withOneChangedByte(contents) {
  const changedContents = Uint8Array.from(contents)
  changedContents[changedContents.length >> 1] ^= 1
  return changedContents
}
