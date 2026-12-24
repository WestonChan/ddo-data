import { createHash } from 'node:crypto'
import { realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

export const DESCRIPTION_FILE = 'latest.json'
export const FIRST_VISIT_BYTE_LIMIT = 10_000_000

const HASH_CHARACTERS_IN_NAME = 16
const PAIR_FILE_NAME = /^(?:api|database)-(?<hash>[0-9a-f]{16})\.bin$/

export function sha256Hex(contents) {
  return createHash('sha256').update(contents).digest('hex')
}

export function pairFileName(kind, sha256) {
  return `${kind}-${sha256.slice(0, HASH_CHARACTERS_IN_NAME)}.bin`
}

export function hashInFileName(file) {
  const hash = PAIR_FILE_NAME.exec(file)?.groups.hash
  if (!hash) throw new Error(`${JSON.stringify(file)} is not the name of an API or database file`)
  return hash
}

export function isRunAsCommand(moduleUrl) {
  return process.argv[1] !== undefined && realpathSync(process.argv[1]) === fileURLToPath(moduleUrl)
}
