import fs from 'node:fs';
import path from 'node:path';
import { execFileSync, spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { readCargoPackageVersion } from './app-version.mjs';

const root = process.cwd();
const releaseDir = path.join(root, 'release');
const platformMap = { win32: 'Windows', darwin: 'macOS', linux: 'Linux' };
const archMap = { x64: 'x64', arm64: 'arm64', ia32: 'x86' };
const targetTriple = readTargetTriple();
const platform = targetTriple ? platformFromTriple(targetTriple) : (platformMap[process.platform] || process.platform);
const macVersion = platform === 'macOS' ? readCargoPackageVersion() : null;
const bundleRoot = targetTriple
  ? path.join(root, 'src-tauri', 'target', targetTriple, 'release', 'bundle')
  : path.join(root, 'src-tauri', 'target', 'release', 'bundle');
const arch = platform === 'Windows'
  ? windowsArch()
  : targetTriple ? archFromTriple(targetTriple) : (archMap[process.arch] || process.arch);
const wanted = new Set(['.deb', '.rpm']);

function readTargetTriple() {
  const targetIndex = process.argv.indexOf('--target');
  if (targetIndex >= 0 && process.argv[targetIndex + 1]) return process.argv[targetIndex + 1];
  return process.env.TAURI_TARGET_TRIPLE || process.env.CARGO_BUILD_TARGET || '';
}

function platformFromTriple(triple) {
  const value = triple.toLowerCase();
  if (value.includes('apple-darwin')) return 'macOS';
  if (value.includes('windows')) return 'Windows';
  if (value.includes('linux')) return 'Linux';
  return platformMap[process.platform] || process.platform;
}

function archFromTriple(triple) {
  const value = triple.toLowerCase();
  if (value.startsWith('aarch64') || value.startsWith('arm64')) return 'arm64';
  if (value.startsWith('x86_64') || value.startsWith('amd64')) return 'x64';
  if (value.startsWith('i686') || value.startsWith('i386')) return 'x86';
  return archMap[process.arch] || process.arch;
}

function walk(dir) {
  if (!fs.existsSync(dir)) return [];
  const entries = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) entries.push(...walk(full));
    else entries.push(full);
  }
  return entries;
}

function windowsArch() {
  if (targetTriple && !/^(x86_64|i686|aarch64)-pc-windows-msvc$/.test(targetTriple)) {
    throw new Error(`Unsupported Windows release target: ${targetTriple}`);
  }
  const exe = path.join(path.dirname(bundleRoot), 'clipanchor.exe');
  const image = fs.readFileSync(exe);
  const offset = image.length >= 64 ? image.readUInt32LE(0x3c) : 0;
  if (offset < 64 || offset + 6 > image.length || image.readUInt16LE(0) !== 0x5a4d || image.readUInt32LE(offset) !== 0x4550) {
    throw new Error(`Invalid PE header in ${exe}`);
  }
  const machine = image.readUInt16LE(offset + 4);
  const cpu = { 0x8664: 'x64', 0x014c: 'x86', 0xaa64: 'arm64' }[machine];
  if (!cpu || (targetTriple && cpu !== archFromTriple(targetTriple))) {
    throw new Error(`Unexpected PE machine 0x${machine.toString(16)} in ${exe}`);
  }
  return cpu;
}

function verifyMacApp(app) {
  execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', '--verbose=2', app], { stdio: 'inherit' });
  const details = spawnSync('/usr/bin/codesign', ['-dv', '--verbose=4', app], { encoding: 'utf8' });
  if (details.error) throw details.error;
  const info = details.stderr;
  process.stderr.write(info);
  if (details.status !== 0 || !/^Signature=adhoc$/m.test(info) || info.includes('linker-signed') ||
      !/^Identifier=com\.clipanchor\.desktop$/m.test(info) || !/^Info\.plist entries=[1-9]/m.test(info) ||
      !/^Sealed Resources version=2 .*files=[1-9]/m.test(info)) {
    throw new Error('Expected a fully sealed Ad-hoc ClipAnchor application: ' + app);
  }
  const plist = path.join(app, 'Contents', 'Info.plist');
  const version = execFileSync('/usr/libexec/PlistBuddy', ['-c', 'Print :CFBundleShortVersionString', plist], { encoding: 'utf8' }).trim();
  const executable = execFileSync('/usr/libexec/PlistBuddy', ['-c', 'Print :CFBundleExecutable', plist], { encoding: 'utf8' }).trim();
  const cpu = execFileSync('/usr/bin/lipo', ['-archs', path.join(app, 'Contents', 'MacOS', executable)], { encoding: 'utf8' }).trim();
  if (version !== macVersion || cpu !== (arch === 'x64' ? 'x86_64' : arch)) {
    throw new Error('Unexpected ClipAnchor version or CPU in ' + app + ': ' + version + ' / ' + cpu);
  }
}

fs.mkdirSync(releaseDir, { recursive: true });
let artifacts;
if (platform === 'Windows') {
  const versionPrefix = `ClipAnchor_${readCargoPackageVersion()}_`;
  const prefix = versionPrefix + arch;
  const expected = new Set([
    path.join(bundleRoot, 'nsis', `${prefix}-setup.exe`),
    path.join(bundleRoot, 'msi', `${prefix}_en-US.msi`),
    path.join(bundleRoot, 'msi', `${prefix}_zh-CN.msi`)
  ]);
  artifacts = ['nsis', 'msi'].flatMap((dir) => walk(path.join(bundleRoot, dir)))
    .filter((file) => path.basename(file).startsWith(versionPrefix) && /\.(exe|msi)$/i.test(file));
  for (const file of artifacts) {
    const stat = fs.lstatSync(file);
    if (!expected.delete(file) || !stat.isFile() || !stat.size) {
      throw new Error(`Unexpected, duplicate or empty Windows installer: ${file}`);
    }
  }
  if (expected.size) throw new Error(`Missing Windows installers: ${[...expected].join(', ')}`);
} else if (platform === 'macOS') {
  const dmgArch = arch === 'arm64' ? 'aarch64' : arch;
  const app = path.join(bundleRoot, 'macos', 'ClipAnchor.app');
  const dmg = path.join(bundleRoot, 'dmg', `ClipAnchor_${macVersion}_${dmgArch}.dmg`);
  if (!fs.statSync(app).isDirectory() || !fs.statSync(dmg).isFile()) {
    throw new Error(`Expected both a macOS app bundle and a DMG under ${bundleRoot}`);
  }
  verifyMacApp(app);
  const mount = fs.mkdtempSync(path.join(tmpdir(), 'clipanchor-dmg-'));
  let mounted = false;
  try {
    execFileSync('/usr/bin/hdiutil', ['attach', dmg, '-verify', '-readonly', '-nobrowse', '-mountpoint', mount], { stdio: 'inherit' });
    mounted = true;
    verifyMacApp(path.join(mount, 'ClipAnchor.app'));
  } finally {
    if (mounted) execFileSync('/usr/bin/hdiutil', ['detach', mount], { stdio: 'inherit' });
    if (fs.existsSync(mount)) fs.rmdirSync(mount);
  }
  artifacts = [app, dmg];
} else {
  artifacts = walk(bundleRoot).filter((file) => wanted.has(path.extname(file).toLowerCase()));
}
if (!artifacts.length) {
  // 构建成功后却找不到安装包属于发布失败而不是可忽略警告，返回非零状态可避免 CI 误报成功。
  // Missing installers after a successful build is a release failure rather than an ignorable warning, so a nonzero status prevents false-positive CI success.
  console.error(`No installer artifacts found under ${bundleRoot}`);
  process.exit(1);
}

for (const artifact of artifacts) {
  const ext = path.extname(artifact);
  // 中文：交叉构建会把产物写入 target/<triple>/release/bundle，因此命名必须优先使用目标 triple 而不是当前机器架构。
  // English: Cross builds write artifacts under target/<triple>/release/bundle, so naming must prefer the target triple rather than the host architecture.
  const suffix = ext === '.msi' ? `_${path.basename(artifact, ext).split('_').at(-1)}` : '';
  const target = path.join(releaseDir, `ClipAnchor_${platform}_${arch}${suffix}${ext}`);
  if (ext === '.app') {
    fs.rmSync(target, { recursive: true, force: true });
    fs.cpSync(artifact, target, { recursive: true, verbatimSymlinks: true });
    verifyMacApp(target);
  } else {
    fs.copyFileSync(artifact, target);
  }
  console.log(`Copied ${path.relative(root, artifact)} -> ${path.relative(root, target)}`);
}
