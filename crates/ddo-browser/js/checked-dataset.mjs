import { parseArgs } from 'node:util'
import { isRunAsCommand, liveDescription } from './pair-files.mjs'

const BUILD_WORKFLOW = 'build-dataset.yml'
const BUILD_EVENTS = ['push', 'workflow_dispatch']

async function githubAnswer(path) {
  const { GITHUB_API_URL, GITHUB_REPOSITORY, GH_TOKEN } = process.env
  const response = await fetch(`${GITHUB_API_URL}/repos/${GITHUB_REPOSITORY}/${path}`, {
    headers: { Authorization: `Bearer ${GH_TOKEN}` },
    signal: AbortSignal.timeout(30_000),
  })
  if (!response.ok) throw new Error(`${path} answered ${response.status}`)
  return response.json()
}

async function* pages(github, path, field) {
  for (let page = 1; ; page++) {
    const answer = await github(`${path}${path.includes('?') ? '&' : '?'}per_page=100&page=${page}`)
    yield answer[field]
    if (page * 100 >= answer.total_count || answer[field].length === 0) return
  }
}

function datasetBuildTime(name, runId) {
  const match = /^dataset-(\d{4})(\d\d)(\d\d)T(\d\d)(\d\d)(\d\d)Z$/.exec(name)
  if (match) {
    const [, year, month, day, hour, minute, second] = match
    const time = `${year}-${month}-${day}T${hour}:${minute}:${second}Z`
    const timestamp = Date.parse(time)
    if (Number.isFinite(timestamp) && new Date(timestamp).toISOString() === time.replace('Z', '.000Z')) return time
  }
  throw new Error(`${BUILD_WORKFLOW} run ${runId} holds an invalid dataset name: ${name}. Run it with force.`)
}

async function datasetInRun(run, builtAt, github) {
  const path = `actions/runs/${run.id}/artifacts`
  let selected
  for await (const artifacts of pages(github, path, 'artifacts')) {
    for (const artifact of artifacts) {
      if (artifact.expired || !artifact.name.startsWith('dataset-')) continue
      const time = datasetBuildTime(artifact.name, run.id)
      if (builtAt && time !== builtAt) continue
      if (!selected || time > selected.builtAt) {
        selected = { commit: run.head_sha, builtAt: time, artifactId: artifact.id }
      }
    }
  }
  return selected
}

export async function checkedDataset({ commit, builtAt, live }, github = githubAnswer) {
  const runs = []
  for (const event of BUILD_EVENTS) {
    const query = new URLSearchParams({ event, branch: 'main', status: 'success' })
    if (commit) query.set('head_sha', commit)
    const path = `actions/workflows/${BUILD_WORKFLOW}/runs?${query}`
    for await (const page of pages(github, path, 'workflow_runs')) {
      runs.push(...page.filter(run => run.event === event))
    }
  }
  let foundPublishedBuild = false
  for (const run of runs.sort((a, b) => b.run_number - a.run_number)) {
    if (run.status !== 'completed' || run.conclusion !== 'success' || run.head_branch !== 'main') continue
    if (!run.repository.id || run.head_repository?.id !== run.repository.id) continue
    if (commit && run.head_sha !== commit) continue
    const { status } = await github(`compare/${run.head_sha}...main`)
    if (status !== 'ahead' && status !== 'identical') continue
    const dataset = await datasetInRun(run, builtAt, github)
    if (dataset) return dataset
    if (commit || foundPublishedBuild) continue
    if (await isNewer(live, { commit: run.head_sha }, github)) {
      throw new Error(`${BUILD_WORKFLOW} run ${run.id} of ${run.head_sha} has no usable dataset. Run it with force.`)
    }
    foundPublishedBuild = true
  }
  if (foundPublishedBuild) return null
  throw new Error(`No successful main run of ${BUILD_WORKFLOW} holds the requested dataset. Run it with force.`)
}

export async function isNewer(live, { commit, builtAt }, github = githubAnswer) {
  if (!live) return true
  const path = `compare/${live.api_commit}...${commit}`
  const { status } = await github(path)
  if (status === 'ahead') return true
  if (status === 'behind') return false
  if (status === 'identical') return builtAt !== undefined && Date.parse(builtAt) > Date.parse(live.dataset.built_at)
  throw new Error(`${path} returned ${status}`)
}

if (isRunAsCommand(import.meta.url)) {
  const { values } = parseArgs({
    options: {
      site: { type: 'string' }, 'first-publish': { type: 'boolean' },
      commit: { type: 'string' }, 'built-at': { type: 'string' },
    },
  })
  if (values.commit && values['built-at']) {
    const candidate = { commit: values.commit, builtAt: values['built-at'] }
    if (values.site) {
      const live = await liveDescription(values.site)
      if (await isNewer(live, candidate)) {
        throw new Error(`${candidate.commit} at ${candidate.builtAt} is still newer than the published pair. Run Publish again.`)
      }
    } else {
      const dataset = await checkedDataset(candidate)
      console.log(`artifact_id=${dataset.artifactId}`)
    }
  } else if (values.site) {
    const live = await liveDescription(values.site, values['first-publish'])
    const dataset = await checkedDataset({ live })
    if (dataset) {
      console.log(`api_commit=${dataset.commit}`)
      console.log(`artifact_id=${dataset.artifactId}`)
    }
    console.log(`is_published=${!dataset || !await isNewer(live, dataset)}`)
  } else {
    throw new Error('Specify --site URL [--first-publish] or --commit SHA --built-at TIME')
  }
}
