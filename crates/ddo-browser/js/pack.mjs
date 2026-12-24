import { readFile, mkdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { brotliCompressSync, constants, gzipSync } from 'node:zlib'
import { FIRST_VISIT_BYTE_LIMIT, isRunAsCommand, pairFileName, sha256Hex } from './pair-files.mjs'

const BROTLI_WINDOW_BITS = 24

export async function packPair({ apiModule, database, outputDirectory, byteLimit = FIRST_VISIT_BYTE_LIMIT }) {
  const packedFiles = [
    packedFile('api', apiModule, gzipSync(apiModule, { level: constants.Z_BEST_COMPRESSION })),
    packedFile('database', database, strongestBrotli(database)),
  ]
  const packedByteCount = packedFiles.reduce((total, { described }) => total + described.bytes, 0)
  if (packedByteCount > byteLimit) {
    throw new Error(`the packed API and database are ${packedByteCount} bytes, over the limit of ${byteLimit}`)
  }
  await mkdir(outputDirectory, { recursive: true })
  await Promise.all(
    packedFiles.map(({ described, contents }) => writeFile(join(outputDirectory, described.file), contents)),
  )
  return Object.fromEntries(packedFiles.map(({ kind, described }) => [kind, described]))
}

function packedFile(kind, unpackedContents, contents) {
  const sha256 = sha256Hex(contents)
  const file = pairFileName(kind, sha256)
  return { kind, contents, described: { file, sha256, bytes: contents.length, unpacked_bytes: unpackedContents.length } }
}

function strongestBrotli(contents) {
  return brotliCompressSync(contents, {
    params: {
      [constants.BROTLI_PARAM_QUALITY]: constants.BROTLI_MAX_QUALITY,
      [constants.BROTLI_PARAM_LGWIN]: BROTLI_WINDOW_BITS,
      [constants.BROTLI_PARAM_SIZE_HINT]: contents.length,
    },
  })
}

if (isRunAsCommand(import.meta.url)) {
  const { values } = parseArgs({
    options: {
      api: { type: 'string' },
      database: { type: 'string' },
      'answer-shapes': { type: 'string' },
      out: { type: 'string' },
    },
  })
  if (values.api && values.database && values['answer-shapes'] && values.out) {
    const [apiModule, database, answerShapes] = await Promise.all(
      [values.api, values.database, values['answer-shapes']].map((path) => readFile(path)),
    )
    const pair = await packPair({ apiModule, database, outputDirectory: values.out })
    console.log(JSON.stringify({ ...pair, answer_shapes: sha256Hex(answerShapes) }))
  } else {
    console.error('usage: pack.mjs --api MODULE.js --database TRIMMED.db --answer-shapes FILE --out DIR')
    process.exitCode = 2
  }
}
