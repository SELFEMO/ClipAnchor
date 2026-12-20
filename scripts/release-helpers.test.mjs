import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { selectRelease, renderRecipes } from './homebrew.mjs';
import { packagePortable } from './package-portable.mjs';

function fixture(t) {
  const temporary = process.env.CLIPANCHOR_TEST_TMP_DIR || tmpdir();
  mkdirSync(temporary, { recursive: true });
  const root = mkdtempSync(join(temporary, 'clipanchor-release-test-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

const cask = 'Casks/clipanchor.rb';
const formula = 'Formula/clipanchor.rb';
const arm = 'ClipAnchor_macOS_arm64.dmg';
const intel = 'ClipAnchor_macOS_x64.dmg';
const deb = 'ClipAnchor_Linux_x64.deb';

function release(version = '1.0.2') {
  const tag = 'release-v' + version;
  return {
    tag_name: tag, draft: false, prerelease: false,
    assets: [arm, intel, deb].map((name, index) => ({
      name, state: 'uploaded', digest: 'sha256:' + 'ABC'[index].repeat(64),
      browser_download_url: 'https://github.com/SELFEMO/ClipAnchor/releases/download/' + tag + '/' + name
    }))
  };
}

test('one dual-arch cask and one Linux formula use only the matching GitHub digests', () => {
  const source = release();
  source.assets.reverse();
  const recipes = renderRecipes(selectRelease(source, '1.0.2', {}));
  assert.ok(recipes[cask].includes('arch arm: "arm64", intel: "x64"'));
  assert.match(recipes[cask], /sha256 arm:\s+"a{64}",\s+intel:\s+"b{64}"/);
  assert.ok(recipes[cask].includes('release-v1.0.2/ClipAnchor_macOS_#{arch}.dmg'));
  assert.match(recipes[formula], /sha256 "c{64}"/);
  assert.ok(recipes[formula].includes(source.assets[0].browser_download_url));
  assert.deepEqual(renderRecipes(selectRelease(source, '1.0.2', recipes)), recipes);
});

test('missing or unfinished assets leave only complete platforms eligible', () => {
  const source = release();
  source.assets.splice(1, 1);
  assert.deepEqual(Object.keys(renderRecipes(selectRelease(source, '1.0.2', {}))), [formula]);
  source.assets[1].state = 'new';
  assert.equal(selectRelease(source, '1.0.2', {}), null);
  const mac = release();
  mac.assets.pop();
  assert.deepEqual(Object.keys(renderRecipes(selectRelease(mac, '1.0.2', {}))), [cask]);
});

test('an invalid digest, duplicate or mismatched download URL blocks publication', () => {
  for (const digest of [null, 'sha512:' + 'a'.repeat(64), 'sha256:bad', 'sha256:' + 'Z'.repeat(64)]) {
    const source = release();
    source.assets[1].digest = digest;
    assert.throws(() => selectRelease(source, '1.0.2', {}), /digest for ClipAnchor_macOS_x64\.dmg/);
  }
  const source = release();
  source.assets.push(source.assets[0]);
  assert.throws(() => selectRelease(source, '1.0.2', {}), /Duplicate/);
  source.assets.pop();
  source.assets[2].browser_download_url = release('1.0.1').assets[2].browser_download_url;
  assert.throws(() => selectRelease(source, '1.0.2', {}), /URL for ClipAnchor_Linux_x64\.deb/);
});

test('only stable Cargo releases can advance each recipe in numeric version order', () => {
  const source = release();
  for (const flags of [{ draft: true }, { prerelease: true }, { tag_name: 'pre-release-v1.0.2' }]) {
    assert.equal(selectRelease({ ...source, ...flags }, '1.0.2', {}), null);
  }
  assert.throws(() => selectRelease({ ...source, tag_name: 'release-v1.0.2-rebuild' }, '1.0.2', {}), /Expected/);
  assert.throws(() => selectRelease(source, '1.0.1', {}), /Cargo/);
  const current = renderRecipes(selectRelease(release('1.0.10'), '1.0.10', {}));
  assert.equal(selectRelease(source, '1.0.2', current), null);
  assert.deepEqual(Object.keys(renderRecipes(selectRelease(source, '1.0.2', { [cask]: current[cask] }))), [formula]);
});

test('same-tag sync can add Intel but cannot replace a pinned installer', () => {
  const source = release();
  const original = { [cask]: [
    '  version "1.0.2"', '  sha256 "' + 'a'.repeat(64) + '"',
    '  url "' + source.assets[0].browser_download_url + '"', '  depends_on arch: :arm64'
  ].join('\n') };
  const both = renderRecipes(selectRelease(source, '1.0.2', original));
  assert.match(both[cask], /intel:\s+"b{64}"/);
  for (const asset of source.assets) {
    const previous = asset.digest;
    asset.digest = 'sha256:' + 'd'.repeat(64);
    assert.throws(() => selectRelease(source, '1.0.2', both), /Asset changed/);
    if (asset.name === arm) assert.throws(() => selectRelease(source, '1.0.2', original), /Asset changed/);
    asset.digest = previous;
  }
});

test('missing executables cannot produce a portable directory', (t) => {
  const root = fixture(t);
  assert.throws(() => packagePortable(root, 'win32'), /payload is missing/);
  assert.equal(existsSync(join(root, 'portable')), false);
});

test('portable packaging contains the executable and refuses to overwrite user data', (t) => {
  const root = fixture(t);
  const release = join(root, 'src-tauri', 'target', 'release');
  mkdirSync(release, { recursive: true });
  writeFileSync(join(release, 'clipanchor.exe'), 'executable-fixture');
  writeFileSync(join(release, 'runtime.dll'), 'dependency-fixture');
  const output = packagePortable(root, 'win32');
  assert.equal(readFileSync(join(output, 'clipanchor.exe'), 'utf8'), 'executable-fixture');
  assert.equal(readFileSync(join(output, 'runtime.dll'), 'utf8'), 'dependency-fixture');
  writeFileSync(join(output, 'data', 'sentinel'), 'user-data');
  assert.throws(() => packagePortable(root, 'win32'), /already exists/);
  assert.equal(readFileSync(join(output, 'data', 'sentinel'), 'utf8'), 'user-data');
});

test('clean migrates legacy development data and keeps a second directory when data exists', {
  skip: !['win32', 'linux'].includes(process.platform)
}, (t) => {
  const clean = fileURLToPath(new URL('./clean.mjs', import.meta.url));
  for (const hasCurrentData of [false, true]) {
    const root = fixture(t);
    const target = join(root, 'src-tauri', 'target');
    const legacy = join(target, 'debug', 'data');
    const data = join(root, 'data');
    mkdirSync(legacy, { recursive: true });
    writeFileSync(join(legacy, 'clipanchor.db'), 'legacy history');
    if (hasCurrentData) {
      mkdirSync(data);
      writeFileSync(join(data, 'clipanchor.db'), 'current history');
    }

    const result = spawnSync(process.execPath, [clean], { cwd: root, encoding: 'utf8' });
    assert.equal(result.status, 0, result.error?.message || result.stderr);
    assert.equal(existsSync(target), false);
    assert.equal(readFileSync(join(data, 'clipanchor.db'), 'utf8'), hasCurrentData ? 'current history' : 'legacy history');
    if (hasCurrentData) {
      const backup = readdirSync(data).find((name) => name.startsWith('legacy-dev-'));
      assert.ok(backup);
      assert.equal(readFileSync(join(data, backup, 'clipanchor.db'), 'utf8'), 'legacy history');
      assert.match(result.stderr, /kept legacy data .*separately/);
    }
  }
});
