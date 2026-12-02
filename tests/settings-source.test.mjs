import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import vm from 'node:vm';
import * as model from '../frontend/assets/model.mjs';

const source = (await readFile(new URL('../frontend/assets/app.mjs', import.meta.url), 'utf8'))
  .replace(/^import .*\r?\n/gm, '');

async function app(settings = {}) {
  const calls = [], nodes = new Map();
  const snapshot = {protocol: 1, sessionId: 'settings-session', seq: 0, catalog: {tools: [], revision: 1, source: 'empty'}, preferences: {pinnedToolIds: []}, settings: {revision: 3, channel: 'stable', githubProxy: {enabled: true, urls: ['https://proxy.invalid/']}, ...settings}, operations: [], toolbox: {version: '0.4.0'}, about: {githubUrl: 'https://github.com/PhysicalWorldDo/DNFtoolBox-Rust'}, directoryWarning: {}, capabilities: {}};
  const node = id => nodes.get(id) || nodes.set(id, {id, dataset: {}, classList: {add() {}, remove() {}}, setAttribute() {}, addEventListener() {}, focus() {}, close() {}, showModal() {}, querySelectorAll() {return [];}}).get(id);
  const bridge = {available: true, listen: async () => () => {}, async dispatch(method, params = {}) {
    calls.push({method, params});
    if (method === 'app.bootstrap') return structuredClone(snapshot);
    if (method === 'settings.proxyDefaults') return ['https://default.invalid/'];
    if (method === 'settings.update') return snapshot.settings = {...snapshot.settings, ...params.patch, revision: snapshot.settings.revision + 1};
    return {accepted: true};
  }};
  const context = vm.createContext({...model, createBridge: () => bridge, URL, location: {hash: '#settings'}, history: {pushState() {}}, document: {getElementById: node, activeElement: null, addEventListener() {}}, window: {scrollTo() {}, addEventListener() {}}, requestAnimationFrame(callback) {queueMicrotask(callback);}, setTimeout: () => 1, clearTimeout() {}, console});
  vm.runInContext(source, context);
  const settle = async () => {for (let i = 0; i < 10; i++) await new Promise(resolve => setImmediate(resolve));};
  await settle();
  const evaluate = code => vm.runInContext(code, context);
  const draft = () => JSON.parse(evaluate('JSON.stringify(ui.settingsDraft)'));
  const form = (values = {}) => {
    const current = {...draft(), ...values};
    const stamp = {};
    return {elements: {downloadSource: {value: current.downloadSource}, enabled: {checked: current.enabled}, nodes: {value: current.nodes, focus() {this.focused = true;}}, directoryWarning: {checked: current.directoryWarning}, channel: {value: current.channel}}, querySelector: () => stamp};
  };
  return {calls, snapshot, node, context, evaluate, draft, form, settle,
    async save(form) {context.settingsForm = form; await evaluate('saveSettings(settingsForm)'); await settle();},
    read(form) {context.settingsForm = form; evaluate('readSettingsDraft(settingsForm)');},
    action(act) {return evaluate(`handleAction({dataset: {act: ${JSON.stringify(act)}}})`);}
  };
}

test('legacy settings default to automatic and expose all download sources with their scope', async () => {
  const ui = await app();
  assert.equal(ui.draft().downloadSource, 'auto');
  const html = ui.node('surface').innerHTML;
  assert.match(html, /下载源[\s\S]*<select name="downloadSource">/);
  assert.match(html, /<option value="auto" selected>自动（CNB 优先）<\/option>/);
  assert.match(html, /<option value="cnb"[^>]*>CNB<\/option>/);
  assert.match(html, /<option value="github"[^>]*>GitHub<\/option>/);
  assert.match(html, /自动优先使用 CNB，不可用时回退 GitHub。/);
  assert.match(html, /工具目录、工具安装包与本体更新/);
});

for (const downloadSource of ['auto', 'cnb', 'github']) {
  test(`saving ${downloadSource} carries the selected source and preserves proxy settings`, async () => {
    const ui = await app({downloadSource: 'github'});
    await ui.save(ui.form({downloadSource, nodes: 'https://proxy.invalid/\nhttps://second.invalid/'}));
    const update = ui.calls.find(call => call.method === 'settings.update');
    assert.ok(update);
    assert.equal(update.params.patch.downloadSource, downloadSource);
    assert.equal(update.params.revision, 3);
    assert.deepEqual(JSON.parse(JSON.stringify(update.params.patch.githubProxy)), {enabled: true, urls: ['https://proxy.invalid/', 'https://second.invalid/']});
    assert.equal(ui.draft().downloadSource, downloadSource);
    assert.equal(ui.evaluate('ui.settingsDirty'), false);
  });
}

test('CNB saves with an enabled but empty GitHub proxy draft', async () => {
  const ui = await app({downloadSource: 'cnb'});
  await ui.save(ui.form({downloadSource: 'cnb', nodes: ''}));
  const update = ui.calls.find(call => call.method === 'settings.update');
  assert.ok(update, 'GitHub-only proxy validation must not block CNB settings');
  assert.deepEqual(JSON.parse(JSON.stringify(update.params.patch.githubProxy)), {enabled: true, urls: []});
  assert.equal(ui.evaluate('ui.settingsMessage'), '设置已保存。');
});

for (const downloadSource of ['auto', 'github']) {
  test(`${downloadSource} still validates enabled GitHub proxy nodes`, async () => {
    const ui = await app({downloadSource});
    const form = ui.form({downloadSource, nodes: ''});
    await ui.save(form);
    assert.equal(ui.calls.some(call => call.method === 'settings.update'), false);
    assert.equal(form.elements.nodes.focused, true);
    assert.match(ui.node('settings-message').textContent, /代理地址/);
  });
}

test('source and proxy drafts survive host changes until settings are reloaded', async () => {
  const ui = await app({downloadSource: 'auto'});
  ui.read(ui.form({downloadSource: 'cnb', nodes: 'https://draft.invalid/'}));
  ui.context.changedSettings = {...ui.snapshot.settings, revision: 4, downloadSource: 'github', githubProxy: {enabled: false, urls: []}};
  ui.evaluate("handleEvent({v: 1, sessionId: 'settings-session', seq: 1, event: 'settings.changed', data: changedSettings})");
  await ui.settle();
  assert.equal(ui.draft().downloadSource, 'cnb');
  assert.equal(ui.draft().nodes, 'https://draft.invalid/');
  assert.match(ui.node('surface').innerHTML, /保留当前草稿/);
  await ui.action('reload-settings');
  assert.equal(ui.draft().downloadSource, 'github');
  assert.equal(ui.draft().nodes, '');
});

test('restoring defaults stages automatic downloads and default proxy nodes before saving', async () => {
  const ui = await app({downloadSource: 'cnb'});
  await ui.action('proxy-defaults');
  assert.equal(ui.draft().downloadSource, 'auto');
  assert.equal(ui.draft().nodes, 'https://default.invalid/');
  assert.equal(ui.draft().enabled, true);
  assert.equal(ui.evaluate('ui.settingsDirty'), true);
  assert.equal(ui.calls.some(call => call.method === 'settings.update'), false);
  await ui.save(ui.form());
  assert.equal(ui.calls.find(call => call.method === 'settings.update').params.patch.downloadSource, 'auto');
});

test('self-update status names the configured source generically and preserves the GitHub project link', async () => {
  const ui = await app();
  assert.match(ui.evaluate('selfUpdateBody()'), /按下载源设置检查本体版本/);
  ui.evaluate("ui.pending.add('self-check')");
  assert.match(ui.evaluate('selfUpdateBody()'), /正在查询本体版本/);
  assert.doesNotMatch(ui.evaluate('selfUpdateBody()'), /GitHub/);
  ui.evaluate("ui.pending.delete('self-check'); state.toolbox = {...state.toolbox, hasUpdate: true, canDownload: false}");
  assert.match(ui.evaluate('selfUpdateBody()'), /可从发布页手动下载/);
  assert.match(ui.evaluate('renderAbout()'), /GitHub 项目/);
});
