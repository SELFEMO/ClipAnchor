import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync, mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const source = readFileSync(new URL('../src-tauri/src/update_service.rs', import.meta.url), 'utf8');

// 从 Rust 更新服务源码提取内嵌 Shell/PowerShell 模板并验证语法与 macOS 事务式替换回滚逻辑。
// Extract embedded Shell/PowerShell updater scripts from Rust source to test syntax and macOS transactional rollback.
function script(name, rawDelimiter) {
  const declaration = source.indexOf(`fn ${name}(`);
  assert.ok(declaration >= 0);
  const beginIndex = source.indexOf(`${rawDelimiter}"`, declaration);
  assert.ok(beginIndex >= 0);
  const begin = beginIndex + rawDelimiter.length + 1;
  const closing = `"${rawDelimiter.slice(1)}`;
  const endIndex = source.indexOf(closing, begin);
  assert.ok(endIndex >= 0);
  let content = source.slice(begin, endIndex);
  if (rawDelimiter === 'r###') {
    content = content.replace(/(?<!\{)\{[a-z_]+\}(?!\})/g, "'fixture'").replaceAll('{{', '{').replaceAll('}}', '}');
  }
  return content;
}

const unixShell = process.env.CLIPANCHOR_TEST_SHELL || (process.platform === 'win32' ? 'C:/Program Files/Git/bin/bash.exe' : '/bin/sh');
for (const [name, delimiter] of [['linux_installer_script', 'r###'], ['macos_copy_helper_script', 'r#'], ['macos_dmg_installer_script', 'r###']]) {
  test(`${name} has valid shell syntax`, { skip: !existsSync(unixShell) }, () => {
    const checked = spawnSync(unixShell, ['-n'], { input: script(name, delimiter), encoding: 'utf8', windowsHide: true });
    assert.equal(checked.status, 0, checked.stderr || checked.error?.message);
  });
}

test('Windows update helper has valid PowerShell syntax', { skip: process.platform !== 'win32' }, () => {
  const parser = '$text = [Console]::In.ReadToEnd(); $tokens = $null; $errors = $null; [System.Management.Automation.Language.Parser]::ParseInput($text, [ref]$tokens, [ref]$errors) | Out-Null; if ($errors.Count) { $errors | Out-String | Write-Output; exit 1 }';
  const checked = spawnSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', parser], { input: script('windows_installer_script', 'r###'), encoding: 'utf8', windowsHide: true });
  assert.equal(checked.status, 0, checked.stdout || checked.stderr || checked.error?.message);
});

test('macOS transactional copy preserves original on failure and supports rollback', { skip: !existsSync(unixShell) }, (t) => {
  const root = mkdtempSync(join(process.env.CLIPANCHOR_TEST_TMP_DIR || tmpdir(), 'clipanchor update 中文 test '));
  const shellPath = (value) => process.platform === 'win32' ? value.replaceAll('\\', '/').replace(/^([A-Za-z]):/, (_, drive) => `/${drive.toLowerCase()}`) : value;
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const commands = join(root, 'commands');
  mkdirSync(commands);
  writeFileSync(join(commands, 'ditto'), '#!/bin/sh\nmkdir -p "$2"\n[ "$TEST_COPY_FAIL" != yes ] || exit 1\ncp -R "$1"/. "$2"/\n', { mode: 0o755 });
  writeFileSync(join(commands, 'fixture-codesign'), '#!/bin/sh\n[ "$TEST_SIGN_FAIL" != yes ] && [ -d "$5/Contents" ]\n', { mode: 0o755 });
  writeFileSync(join(commands, 'fixture-plist'), '#!/bin/sh\ncase "$2" in *Identifier) printf "%s" "${TEST_BUNDLE_ID:-com.clipanchor.desktop}";; *) printf clipanchor;; esac\n', { mode: 0o755 });
  const helper = join(root, 'copy helper.sh');
  writeFileSync(helper, script('macos_copy_helper_script', 'r#')
    .replaceAll('/usr/bin/ditto', 'ditto')
    .replaceAll('/usr/libexec/PlistBuddy', 'fixture-plist')
    .replaceAll('/usr/bin/codesign', 'fixture-codesign'), { mode: 0o755 });
  const original = join(root, 'ClipAnchor.app');
  const incoming = join(root, 'incoming.app');
  const appContent = (label) => `#!/bin/sh\n# ${label}\nexit 0\n`;
  for (const [directory, content] of [[original, 'original'], [incoming, 'incoming']]) {
    mkdirSync(join(directory, 'Contents', 'MacOS'), { recursive: true });
    writeFileSync(join(directory, 'Contents', 'Info.plist'), 'fixture');
    writeFileSync(join(directory, 'Contents', 'MacOS', 'clipanchor'), appContent(content), { mode: 0o755 });
  }
  // 隔离命令替身使复制故障可复现，测试只操作夹具目录，中文与空格路径也必须原样传递。
  // Isolated command doubles reproduce copy failures using only fixture directories and preserve Chinese characters and spaces in paths.
  const invoke = (action, overrides = {}) => spawnSync(unixShell, ['-c', 'PATH="$1:$PATH"; export PATH; shift; exec /bin/sh "$@"', 'fixture', shellPath(commands), shellPath(helper), action, shellPath(incoming), shellPath(original), '1-1'], {
    encoding: 'utf8', windowsHide: true, env: { ...process.env, TEST_COPY_FAIL: '', TEST_SIGN_FAIL: '', TEST_BUNDLE_ID: '', ...overrides }
  });
  assert.notEqual(invoke('replace', { TEST_COPY_FAIL: 'yes' }).status, 0);
  assert.equal(readFileSync(join(original, 'Contents', 'MacOS', 'clipanchor'), 'utf8'), appContent('original'));
  assert.equal(existsSync(`${original}.clipanchor-backup-1-1`), false);
  assert.notEqual(invoke('replace', { TEST_BUNDLE_ID: 'invalid.bundle' }).status, 0);
  assert.equal(readFileSync(join(original, 'Contents', 'MacOS', 'clipanchor'), 'utf8'), appContent('original'));
  mkdirSync(join(original, 'Contents', 'MacOS', 'data'));
  writeFileSync(join(original, 'Contents', 'MacOS', 'data', 'history.db'), 'original user data');
  assert.equal(invoke('replace', { TEST_SIGN_FAIL: 'yes' }).status, 65);
  assert.equal(readFileSync(join(original, 'Contents', 'MacOS', 'data', 'history.db'), 'utf8'), 'original user data');
  assert.equal(existsSync(`${original}.clipanchor-backup-1-1`), false);
  const copied = invoke('replace');
  assert.equal(copied.status, 0, copied.stderr);
  assert.equal(readFileSync(join(original, 'Contents', 'MacOS', 'clipanchor'), 'utf8'), appContent('incoming'));
  assert.equal(existsSync(join(original, 'Contents', 'MacOS', 'data')), false);
  const backup = `${original}.clipanchor-backup-1-1`;
  assert.equal(readFileSync(join(backup, 'Contents', 'MacOS', 'data', 'history.db'), 'utf8'), 'original user data');
  assert.equal(readFileSync(join(backup, 'Contents', 'MacOS', 'clipanchor'), 'utf8'), appContent('original'));
  const restored = invoke('rollback');
  assert.equal(restored.status, 0, restored.stderr);
  assert.equal(readFileSync(join(original, 'Contents', 'MacOS', 'clipanchor'), 'utf8'), appContent('original'));
});
