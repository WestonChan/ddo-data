const LINE_FEED = 10

export async function openGameDataApi(description, databaseFile) {
  const compressedDatabase = new Uint8Array(databaseFile)
  await refuseUndescribedBytes(compressedDatabase, description.database)

  const api = await createGameDataApi()
  const pairFacts = {
    api_commit: description.api_commit,
    built_at: description.dataset.built_at,
    unpacked_bytes: description.database.unpacked_bytes,
  }
  sendToApi(api, new TextEncoder().encode(`${JSON.stringify(pairFacts)}\n`), compressedDatabase)
  if (!api._open_database()) throw new Error(textFromApi(api))

  return {
    answer(pathAndQuery) {
      sendToApi(api, new TextEncoder().encode(pathAndQuery))
      if (!api._answer_request()) throw new Error(textFromApi(api))
      const headAndBody = bytesFromApi(api)
      const headEnd = headAndBody.indexOf(LINE_FEED)
      const { status, location } = JSON.parse(new TextDecoder().decode(headAndBody.subarray(0, headEnd)))
      return { status, location, body: headAndBody.subarray(headEnd + 1) }
    },
    memoryByteCount: () => api.HEAPU8.length,
  }
}

async function refuseUndescribedBytes(compressedDatabase, { file, sha256 }) {
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', compressedDatabase))
  const actualSha256 = Array.from(digest, (byte) => byte.toString(16).padStart(2, '0')).join('')
  if (actualSha256 !== sha256) throw new Error(`${file} should have SHA-256 ${sha256}, and has ${actualSha256}`)
}

function sendToApi(api, ...parts) {
  const byteCount = parts.reduce((total, part) => total + part.length, 0)
  let position = api._incoming_buffer(byteCount) >>> 0
  for (const part of parts) {
    api.HEAPU8.set(part, position)
    position += part.length
  }
}

function bytesFromApi(api) {
  const position = api._outgoing_pointer() >>> 0
  return api.HEAPU8.slice(position, position + (api._outgoing_byte_count() >>> 0))
}

function textFromApi(api) {
  return new TextDecoder().decode(bytesFromApi(api))
}
