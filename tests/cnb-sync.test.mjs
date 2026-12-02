import test from 'node:test';
import assert from 'node:assert/strict';

const sync = await import('../scripts/sync-cnb.mjs');
const repo = 'PhysicalWorldDo/DNFtoolBox-Rust';
const tag = 'v0.4.7';
const env = {CNB_TRIGGER_TOKEN: 'test-cnb-trigger', CNB_SYNC_TOKEN: 'test-cnb-secret', GITHUB_TOKEN: 'test-github-secret'};
const release = {
  tag_name: tag, draft: false, prerelease: false,
  assets: [{name: 'PhysicalWorldToolbox-0.4.7-win-x64.zip', state: 'uploaded', size: 6330000, digest: `sha256:${'a'.repeat(64)}`}],
};

function scenario({releaseData = release, states = ['pending', 'running', 'success'], startStatus = 200} = {}) {
  const requests = [], logs = [];
  let elapsed = 0;
  const fetch = async (url, options = {}) => {
    requests.push({url, ...options});
    if (url.startsWith('https://api.github.com/')) return Response.json(releaseData);
    if (url.endsWith('/build/start')) return Response.json({sn: 'build-123', success: true}, {status: startStatus});
    assert.equal(url, 'https://api.cnb.cool/PhysicalWorldDo/code-import/-/build/status/build-123');
    return Response.json({status: states.length > 1 ? states.shift() : states[0]});
  };
  return {requests, logs, options: {
    env, fetch, intervalMs: 1, timeoutMs: 5,
    now: () => elapsed,
    sleep: async ms => { elapsed += ms; },
    log: message => logs.push(message),
  }};
}

test('exports the reusable CNB release synchronizer', () => {
  assert.equal(typeof sync.syncCnb, 'function');
});

test('waits for a fixed-tag CNB build after verifying uploaded GitHub assets', async () => {
  const s = scenario();
  const result = await sync.syncCnb({repo, tag}, s.options);
  assert.equal(result.sn, 'build-123');
  assert.equal(result.status, 'success');
  assert.equal(s.requests[0].url, `https://api.github.com/repos/${repo}/releases/tags/${tag}`);
  assert.equal(s.requests[0].headers.Authorization, `Bearer ${env.GITHUB_TOKEN}`);
  const trigger = s.requests[1];
  assert.equal(trigger.method, 'POST');
  assert.equal(trigger.headers.Authorization, `Bearer ${env.CNB_TRIGGER_TOKEN}`);
  for (const poll of s.requests.slice(2)) assert.equal(poll.headers.Authorization, `Bearer ${env.CNB_TRIGGER_TOKEN}`);
  const body = JSON.parse(trigger.body);
  assert.equal(body.branch, 'main');
  assert.equal(body.sha, sync.CODE_IMPORT_SHA);
  assert.equal(body.event, 'api_trigger_code_import');
  assert.equal(body.sync, 'false');
  assert.deepEqual(body.env, {
    PLUGIN_SOURCE_PLATFORM: 'github', PLUGIN_SOURCE_URL: 'https://github.com',
    PLUGIN_SOURCE_REPO: repo, PLUGIN_MIGRATE_RELEASE_TAG: tag,
    PLUGIN_MIGRATE_CODE: 'true', PLUGIN_MIGRATE_FORCE_PUSH: 'false',
    PLUGIN_MIGRATE_RELEASE: 'true', PLUGIN_MIGRATE_RELEASE_ASSET_OVERWRITE: 'false',
    PLUGIN_CNB_TOKEN: env.CNB_SYNC_TOKEN, PLUGIN_SOURCE_TOKEN: env.GITHUB_TOKEN,
  });
  assert.equal(s.requests.length, 5);
  assert.ok(!s.logs.join('\n').includes(env.CNB_SYNC_TOKEN));
  assert.ok(!s.logs.join('\n').includes(env.CNB_TRIGGER_TOKEN));
  assert.ok(!s.logs.join('\n').includes(env.GITHUB_TOKEN));
});

test('rejects multiple repositories and malformed or nonstable tags before network calls', async () => {
  for (const input of [
    {repo: `${repo},PhysicalWorldDo/Other`, tag},
    {repo: 'SomeoneElse/Repo', tag},
    {repo: 'PhysicalWorldDo/a/b', tag},
    {repo, tag: 'v01.4.7'}, {repo, tag: '0.4.7'}, {repo, tag: 'v0.4.7-beta'},
  ]) {
    const s = scenario();
    await assert.rejects(() => sync.syncCnb(input, s.options), /repository|tag/i);
    assert.equal(s.requests.length, 0);
  }
});

test('requires trigger and migration credentials before network calls', async () => {
  for (const missing of ['CNB_TRIGGER_TOKEN', 'CNB_SYNC_TOKEN', 'GITHUB_TOKEN']) {
    const s = scenario();
    await assert.rejects(() => sync.syncCnb({repo, tag}, {...s.options, env: {...env, [missing]: ''}}), new RegExp(missing));
    assert.equal(s.requests.length, 0);
  }
});

test('rejects a draft, prerelease, wrong tag, or incomplete GitHub asset before triggering CNB', async () => {
  for (const change of [
    {draft: true}, {prerelease: true}, {tag_name: 'v0.4.6'}, {assets: []},
    {assets: [{...release.assets[0], size: 0}]},
    {assets: [{...release.assets[0], digest: null}]},
    {assets: [{...release.assets[0], state: 'new'}]},
  ]) {
    const s = scenario({releaseData: {...release, ...change}});
    await assert.rejects(() => sync.syncCnb({repo, tag}, s.options), /release|asset/i);
    assert.equal(s.requests.length, 1);
  }
});

test('fails the job for a failed or cancelled CNB build', async () => {
  for (const state of ['error', 'cancel']) {
    const s = scenario({states: [state]});
    await assert.rejects(() => sync.syncCnb({repo, tag}, s.options), new RegExp(state));
  }
});

test('times out when a CNB build never reaches a terminal state', async () => {
  const s = scenario({states: ['running']});
  await assert.rejects(() => sync.syncCnb({repo, tag}, s.options), /timed out/i);
  assert.ok(s.requests.length < 10);
});

test('reports a failed CNB request without exposing the response body or credentials', async () => {
  const s = scenario({startStatus: 403});
  await assert.rejects(() => sync.syncCnb({repo, tag}, s.options), /403/);
  assert.ok(!s.logs.join('\n').includes(env.CNB_SYNC_TOKEN));
  assert.ok(!s.logs.join('\n').includes(env.GITHUB_TOKEN));
});

test('requires CNB to acknowledge a build before polling', async () => {
  const s = scenario();
  const fetch = async (url, options) => url.endsWith('/build/start')
    ? Response.json({success: false, message: env.CNB_SYNC_TOKEN})
    : s.options.fetch(url, options);
  await assert.rejects(() => sync.syncCnb({repo, tag}, {...s.options, fetch}), /start/i);
});
