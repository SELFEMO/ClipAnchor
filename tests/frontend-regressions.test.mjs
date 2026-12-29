import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { transform } from 'esbuild';
import { updateAction } from '../src/updateState.js';
import { acceptSettings, createMutationQueue, createLatestLoader } from '../src/settingsState.js';
import { captureShortcutValue, normalizeShortcutForStorage } from '../src/shortcutDisplay.js';

test('a delayed response cannot undo a later privacy change', () => {
  const paused = { settings_epoch: 9, clipboard_paused: true };
  assert.equal(acceptSettings(paused, { settings_epoch: 8, clipboard_paused: false }), paused);
  assert.equal(acceptSettings(paused, { settings_epoch: 10, clipboard_paused: false }).clipboard_paused, false);
});

test('mutation failures do not reorder or block later changes', async () => {
  const enqueue = createMutationQueue();
  const seen = [];
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const first = enqueue(async () => { seen.push('start'); await gate; throw new Error('write failed'); });
  const rejected = assert.rejects(first, /write failed/);
  const second = enqueue(async () => { seen.push('next'); return 'saved'; });
  await Promise.resolve();
  assert.deepEqual(seen, ['start']);
  release();
  await rejected;
  assert.equal(await second, 'saved');
  assert.deepEqual(seen, ['start', 'next']);
});

test('a slow language scan cannot restore a dictionary superseded by a directory event', async () => {
  const resolvers = [];
  const load = createLatestLoader(() => new Promise((resolve) => resolvers.push(resolve)));
  const initial = load();
  const changed = load();
  await Promise.resolve();
  resolvers[1](['updated dictionary']);
  assert.deepEqual(await changed, ['updated dictionary']);
  resolvers[0](['obsolete dictionary']);
  assert.deepEqual(await initial, ['updated dictionary']);
});

// 从 SettingsPage 源码中提取 persist/chooseLocale 并在隔离 VM 中运行，验证延迟语言切换仅提交局部补丁。
// Slices persist/chooseLocale from SettingsPage source into an isolated VM to verify delayed locale switches submit partial patches only.
test('the real delayed locale handler submits only its own patch', async () => {
  const source = await fs.readFile(new URL('../src/pages/SettingsPage.jsx', import.meta.url), 'utf8');
  const between = (start, end) => source.slice(source.indexOf(start), source.indexOf(end));
  let stored = { locale: 'en', clipboard_paused: false, theme: 'dark', settings_epoch: 1 };
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const patches = [];
  const context = vm.createContext({
    settings: { ...stored }, enqueueMutation: createMutationQueue(),
    applySettings: (value) => value, normalizeLocaleCode: (value) => value,
    showSettingsAlert: () => assert.fail('unexpected alert'), t: (value) => value,
    api: {
      logLanguagePackEvent: async (event) => { if (event === 'activate_requested') await gate; },
      saveSettings: async (patch) => { patches.push(JSON.parse(JSON.stringify(patch))); stored = { ...stored, ...patch }; return stored; }
    }
  });
  vm.runInContext(between('  async function persist(patch)', '  async function toggleService')
    + between('  const update = (patch)', '  async function saveTranslationProvider')
    + '\nglobalThis.activate = chooseLocale;', context);
  const operation = context.activate('fr');
  stored = { ...stored, clipboard_paused: true, theme: 'light', settings_epoch: 2 };
  release();
  await operation;
  assert.deepEqual(patches, [{ locale: 'fr' }]);
  assert.equal(stored.clipboard_paused, true);
  assert.equal(stored.theme, 'light');
});

test('shortcut capture waits for a real key and preserves Space and Plus', () => {
  assert.equal(captureShortcutValue({ key: 'Control', ctrlKey: true }), '');
  assert.equal(captureShortcutValue({ key: 'Shift', ctrlKey: true, shiftKey: true }), '');
  assert.equal(captureShortcutValue({ key: ' ', ctrlKey: true }), 'Ctrl+Space');
  assert.equal(captureShortcutValue({ key: '+', ctrlKey: true, shiftKey: true }), 'Ctrl+Shift+Plus');
  assert.equal(captureShortcutValue({ key: 'P', ctrlKey: true, shiftKey: true }), 'Ctrl+Shift+P');
  assert.equal(captureShortcutValue({ key: 'P', ctrlKey: true, repeat: true }), '');
  assert.equal(normalizeShortcutForStorage('Control+Space'), 'Ctrl+Space');
});

test('unverified releases offer only manual download and never an install action', () => {
  assert.equal(updateAction({ status: 'update_failed', asset_url: 'release', message: 'release_checksum_unavailable' }), 'download');
  assert.equal(updateAction({ status: 'downloaded', install_ready: true, asset_url: 'release' }), 'install');
  assert.equal(updateAction({ status: 'manual_update', asset_url: 'release' }), 'download');
  assert.equal(updateAction({ status: 'downloading', asset_url: 'release' }), null);
});

test('every frontend module parses without producing a build artifact', async () => {
  const root = new URL('../src/', import.meta.url);
  async function inspect(directory) {
    for (const entry of await fs.readdir(directory, { withFileTypes: true })) {
      const file = path.join(directory, entry.name);
      if (entry.isDirectory()) await inspect(file);
      else if (/\.(jsx|js)$/.test(entry.name)) {
        await transform(await fs.readFile(file, 'utf8'), { loader: entry.name.endsWith('.jsx') ? 'jsx' : 'js', sourcefile: file });
      }
    }
  }
  await inspect(fileURLToPath(root));
});
