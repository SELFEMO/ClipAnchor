import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { writeChecksumManifest } from './release-checksums.mjs';
import { packagePortable } from './package-portable.mjs';

function fixture(t) {
  const temporary = process.env.CLIPANCHOR_TEST_TMP_DIR || tmpdir();
  mkdirSync(temporary, { recursive: true });
  const root = mkdtempSync(join(temporary, 'clipanchor-release-test-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

test('published manifest covers every installer and changes after content replacement', (t) => {
  const root = fixture(t);
  writeFileSync(join(root, 'ClipAnchor.exe'), 'installer');
  writeFileSync(join(root, 'ClipAnchor.deb'), 'linux');
  writeFileSync(join(root, 'notes.txt'), 'excluded');
  const target = writeChecksumManifest(root);
  const expected = createHash('sha256').update('installer').digest('hex');
  assert.match(readFileSync(target, 'utf8'), new RegExp(`${expected}  ClipAnchor.exe`));
  assert.equal(readFileSync(target, 'utf8').trim().split('\n').length, 2);
  writeFileSync(join(root, 'ClipAnchor.exe'), 'different');
  writeChecksumManifest(root);
  assert.ok(!readFileSync(target, 'utf8').includes(expected));
});

test('missing installers cannot produce a successful manifest or portable directory', (t) => {
  const root = fixture(t);
  assert.throws(() => writeChecksumManifest(root), /without installer/);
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
