import {parseArgs} from 'node:util';
import {pathToFileURL} from 'node:url';

// Pin the Code Import pipeline with reusable migration images and per-tag synchronization.
export const CODE_IMPORT_SHA = '0c6117044cc383a4a8735efa7187818d116f976e';
const CNB_API = 'https://api.cnb.cool/PhysicalWorldDo/code-import/-';

export async function syncCnb({repo, tag}, {
  env = process.env,
  fetch = globalThis.fetch,
  intervalMs = 10_000,
  timeoutMs = 30 * 60_000,
  now = Date.now,
  sleep = ms => new Promise(resolve => setTimeout(resolve, ms)),
  log = console.log,
} = {}) {
  if (!/^PhysicalWorldDo\/[A-Za-z0-9][A-Za-z0-9._-]*$/.test(repo ?? '')) {
    throw new Error('Specify one PhysicalWorldDo repository, without commas or extra paths.');
  }
  if (!/^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$/.test(tag ?? '')) {
    throw new Error('Specify a stable release tag in vX.Y.Z format.');
  }
  for (const name of ['CNB_TRIGGER_TOKEN', 'CNB_SYNC_TOKEN', 'GITHUB_TOKEN']) {
    if (!env[name]) throw new Error(`${name} is required.`);
  }

  const deadline = now() + timeoutMs;
  async function request(url, token, options = {}) {
    if (now() >= deadline) throw new Error('CNB synchronization timed out after 30 minutes.');
    let response;
    try {
      response = await fetch(url, {
        ...options,
        headers: {'Content-Type': 'application/json', Authorization: `Bearer ${token}`},
        signal: AbortSignal.timeout(Math.max(1, Math.min(60_000, deadline - now()))),
      });
    } catch {
      throw new Error('Release synchronization network request failed.');
    }
    if (!response.ok) throw new Error(`Release synchronization request failed (HTTP ${response.status}).`);
    try {
      return await response.json();
    } catch {
      throw new Error('Release synchronization received invalid JSON.');
    }
  }

  const release = await request(`https://api.github.com/repos/${repo}/releases/tags/${tag}`, env.GITHUB_TOKEN);
  if (release.tag_name !== tag || release.draft !== false || release.prerelease !== false) {
    throw new Error('The GitHub release must be the requested published stable release.');
  }
  if (!Array.isArray(release.assets) || release.assets.length === 0 || release.assets.some(asset =>
    asset.state !== 'uploaded' || !Number.isSafeInteger(asset.size) || asset.size <= 0 ||
    !/^sha256:[0-9a-f]{64}$/i.test(asset.digest ?? ''))) {
    throw new Error('The GitHub release must have fully uploaded assets with size and SHA-256 digest.');
  }

  const build = await request(`${CNB_API}/build/start`, env.CNB_TRIGGER_TOKEN, {
    method: 'POST',
    body: JSON.stringify({
      branch: 'main', sha: CODE_IMPORT_SHA, event: 'api_trigger_code_import', sync: 'false',
      title: `Sync ${repo}@${tag} from GitHub`,
      env: {
        PLUGIN_SOURCE_PLATFORM: 'github', PLUGIN_SOURCE_URL: 'https://github.com',
        PLUGIN_SOURCE_REPO: repo, PLUGIN_MIGRATE_RELEASE_TAG: tag,
        PLUGIN_MIGRATE_CODE: 'true', PLUGIN_MIGRATE_FORCE_PUSH: 'false',
        PLUGIN_MIGRATE_RELEASE: 'true', PLUGIN_MIGRATE_RELEASE_ASSET_OVERWRITE: 'false',
        PLUGIN_CNB_TOKEN: env.CNB_SYNC_TOKEN, PLUGIN_SOURCE_TOKEN: env.GITHUB_TOKEN,
      },
    }),
  });
  if (build.success !== true || !build.sn) throw new Error('CNB did not start the synchronization build.');
  log(`CNB synchronization started: ${build.sn}`);
  let previous;
  while (now() < deadline) {
    const {status} = await request(`${CNB_API}/build/status/${encodeURIComponent(build.sn)}`, env.CNB_TRIGGER_TOKEN);
    if (status !== previous) log(`CNB synchronization status: ${status}`);
    previous = status;
    if (status === 'success') return {sn: build.sn, status};
    if (status === 'error' || status === 'cancel') throw new Error(`CNB synchronization ended with ${status}.`);
    await sleep(Math.min(intervalMs, Math.max(0, deadline - now())));
  }
  throw new Error('CNB synchronization timed out after 30 minutes.');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const {values} = parseArgs({options: {repo: {type: 'string'}, tag: {type: 'string'}}});
    await syncCnb(values);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
