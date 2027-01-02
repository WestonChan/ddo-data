import { readFile, writeFile } from 'node:fs/promises'
import http from 'node:http'
import https from 'node:https'
import { join } from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'
import { parseArgs } from 'node:util'
import { brotliDecompressSync, gunzipSync, inflateSync, zstdDecompressSync } from 'node:zlib'
import { DESCRIPTION_FILE, FIRST_VISIT_BYTE_LIMIT, hashInFileName, isRunAsCommand, sha256Hex } from './pair-files.mjs'

const REPLACED_FILE_LIFETIME_MS = 60 * 60 * 1000
const DESCRIPTION_TRIES = 12
const PAUSE_BETWEEN_TRIES_MS = 10_000
const LONGEST_DOWNLOAD_MS = 60_000
const UNWRAP_BY_CONTENT_ENCODING = {
  gzip: gunzipSync,
  deflate: inflateSync,
  br: brotliDecompressSync,
  zstd: zstdDecompressSync,
}

export async function keepReplacedFiles({ siteUrl, outputDirectory, now }) {
  const descriptionPath = join(outputDirectory, DESCRIPTION_FILE)
  const next = JSON.parse(await readFile(descriptionPath, 'utf8'))
  const live = await liveDescription(siteUrl, true)
  const keptFiles = live ? filesToKeep(live, next, now) : []
  await Promise.all(
    keptFiles.map(async ({ file }) => writeFile(join(outputDirectory, file), await replacedFile(siteUrl, file))),
  )
  await writeFile(descriptionPath, `${JSON.stringify({ ...next, kept_files: keptFiles }, null, 2)}\n`)
  return keptFiles
}

function filesToKeep(live, next, now) {
  const nextFiles = pairParts(next).map(({ file }) => file)
  const replacedNow = pairParts(live).map(({ file }) => ({ file, replaced_at: now.toISOString() }))
  const replacedFiles = [...replacedNow, ...live.kept_files].filter(({ file }) => !nextFiles.includes(file))
  const lastReplacement = Math.max(...replacedFiles.map(replacementTime))
  return replacedFiles.filter((replaced) => {
    const replacedAt = replacementTime(replaced)
    return replacedAt === lastReplacement || now.getTime() - replacedAt <= REPLACED_FILE_LIFETIME_MS
  })
}

function replacementTime({ file, replaced_at }) {
  const milliseconds = Date.parse(replaced_at)
  if (Number.isNaN(milliseconds)) throw new Error(`${file} has no valid replaced_at: ${JSON.stringify(replaced_at)}`)
  return milliseconds
}

async function replacedFile(siteUrl, file) {
  const expectedHash = hashInFileName(file)
  const { status, contents } = await publishedFile(siteUrl, file)
  if (status !== 200) throw new Error(`${file} is described as published but answered ${status}`)
  if (!sha256Hex(contents).startsWith(expectedHash)) throw new Error(`${file} does not hold the bytes its name promises`)
  return contents
}

export async function checkPublishedPair({ siteUrl, apiCommit, pauseMs = PAUSE_BETWEEN_TRIES_MS }) {
  const description = await descriptionOfCommit(siteUrl, apiCommit, pauseMs)
  const files = [{ file: DESCRIPTION_FILE }, ...pairParts(description)]
  const responses = await Promise.all(files.map(({ file }) => publishedFile(siteUrl, file)))
  const problems = files.flatMap((expected, index) => publishingProblems(expected, responses[index]))
  const sentByteCount = responses.reduce((total, response) => total + response.sentByteCount, 0)
  if (sentByteCount > FIRST_VISIT_BYTE_LIMIT) {
    problems.push(`a first visit downloads ${sentByteCount} bytes, over the limit of ${FIRST_VISIT_BYTE_LIMIT}`)
  }
  if (problems.length > 0) throw new Error(problems.join('\n'))
  return sentByteCount
}

function publishingProblems({ file, sha256 }, { status, headers, contents }) {
  if (status !== 200) return [`${file} answered ${status}`]
  const problems = []
  if (headers['access-control-allow-origin'] !== '*') problems.push(`${file} cannot be read by another site`)
  if (sha256 !== undefined && sha256Hex(contents) !== sha256) {
    problems.push(`${file} does not hold the bytes its description promises`)
  }
  return problems
}

async function descriptionOfCommit(siteUrl, apiCommit, pauseMs) {
  let lastAnswer
  for (let attempt = 1; attempt <= DESCRIPTION_TRIES; attempt += 1) {
    if (attempt > 1) await pause(pauseMs)
    try {
      const description = await liveDescription(siteUrl)
      if (description?.api_commit === apiCommit) return description
      lastAnswer = description ? `it names ${description.api_commit}` : 'there is none'
    } catch (error) {
      lastAnswer = error.message
    }
  }
  throw new Error(`no published description names ${apiCommit} after ${DESCRIPTION_TRIES} tries: ${lastAnswer}`)
}

function pairParts({ api, database }) {
  return [api, database]
}

export async function liveDescription(siteUrl, firstPublish = false) {
  const response = await fetch(`${siteUrl}/${DESCRIPTION_FILE}`, {
    signal: AbortSignal.timeout(LONGEST_DOWNLOAD_MS),
  })
  if (firstPublish && response.status === 404) return null
  if (response.status !== 200) throw new Error(`the published description answered ${response.status}`)
  return response.json()
}

async function publishedFile(siteUrl, file) {
  const { status, headers, sentBytes } = await responseAsSent(`${siteUrl}/${file}`)
  return { status, headers, sentByteCount: sentBytes.length, contents: contentsReadByFetch(headers, sentBytes) }
}

function contentsReadByFetch(headers, sentBytes) {
  const contentEncoding = headers['content-encoding']
  if (contentEncoding === undefined) return sentBytes
  return UNWRAP_BY_CONTENT_ENCODING[contentEncoding](sentBytes)
}

function responseAsSent(url) {
  const { get } = url.startsWith('https:') ? https : http
  const requestOptions = {
    headers: { 'accept-encoding': Object.keys(UNWRAP_BY_CONTENT_ENCODING).join(', ') },
    signal: AbortSignal.timeout(LONGEST_DOWNLOAD_MS),
  }
  return new Promise((resolve, reject) => {
    get(url, requestOptions, async (response) => {
      try {
        const sentBytes = Buffer.concat(await response.toArray())
        resolve({ status: response.statusCode, headers: response.headers, sentBytes })
      } catch (error) {
        reject(error)
      }
    }).on('error', reject)
  })
}

if (isRunAsCommand(import.meta.url)) {
  const { positionals, values } = parseArgs({
    allowPositionals: true,
    options: { 'first-publish': { type: 'boolean' }, site: { type: 'string' }, out: { type: 'string' }, commit: { type: 'string' } },
  })
  const [task] = positionals
  if (task === 'database' && values.site && values.out) {
    const live = await liveDescription(values.site, values['first-publish'])
    if (live) {
      const { file, sha256 } = live.database
      const { status, contents } = await publishedFile(values.site, file)
      if (status !== 200) throw new Error(`${file} answered ${status}`)
      if (sha256Hex(contents) !== sha256) throw new Error(`${file} does not hold the bytes its description promises`)
      await writeFile(values.out, brotliDecompressSync(contents))
    }
  } else if (task === 'keep' && values.site && values.out) {
    const keptFiles = await keepReplacedFiles({ siteUrl: values.site, outputDirectory: values.out, now: new Date() })
    console.log(`kept ${keptFiles.length} replaced files: ${keptFiles.map(({ file }) => file).join(', ') || 'none'}`)
  } else if (task === 'check' && values.site && values.commit) {
    const sentByteCount = await checkPublishedPair({ siteUrl: values.site, apiCommit: values.commit })
    console.log(`the published pair answers; a first visit downloads ${sentByteCount} bytes`)
  } else {
    console.error('usage: published.mjs database --site URL --out FILE [--first-publish] | published.mjs keep --site URL --out DIR | published.mjs check --site URL --commit SHA')
    process.exitCode = 2
  }
}
