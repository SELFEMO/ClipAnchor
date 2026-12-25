import fs from 'node:fs';
import path from 'node:path';
import { execFileSync, spawnSync } from 'node:child_process';
import { homedir, tmpdir } from 'node:os';
import { createHash } from 'node:crypto';
import { readCargoPackageVersion } from './app-version.mjs';
import { linuxReleaseTarget, readLinuxElf } from './toolchain.mjs';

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

function readTargetTriple() {
  const targetIndex = process.argv.indexOf('--target');
  if (targetIndex >= 0 && process.argv[targetIndex + 1]) return process.argv[targetIndex + 1];
  if (process.platform === 'linux') return '';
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
  return readPeArch(path.join(path.dirname(bundleRoot), 'clipanchor.exe'), targetTriple && archFromTriple(targetTriple));
}

function readPeArch(exe, expected) {
  const image = fs.readFileSync(exe);
  const offset = image.length >= 64 ? image.readUInt32LE(0x3c) : 0;
  if (offset < 64 || offset + 6 > image.length || image.readUInt16LE(0) !== 0x5a4d || image.readUInt32LE(offset) !== 0x4550) {
    throw new Error(`Invalid PE header in ${exe}`);
  }
  const machine = image.readUInt16LE(offset + 4);
  const cpu = { 0x8664: 'x64', 0x014c: 'x86', 0xaa64: 'arm64' }[machine];
  if (!cpu || (expected && cpu !== expected)) {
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

function inspect(command, args, options = {}) {
  const result = spawnSync(command, args, {
    env: { ...process.env, LC_ALL: 'C' }, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024, ...options
  });
  if (result.error) throw result.error;
  if (result.stderr?.length) process.stderr.write(result.stderr);
  if (result.status !== 0 || /^error:/m.test(result.stderr)) {
    const detail = typeof result.stdout === 'string' ? result.stdout.trim() : '';
    throw new Error(`${command} ${args.join(' ')} failed (${result.signal || 'exit ' + result.status}) ${detail}`.trim());
  }
  return result.stdout;
}

function linuxElf(file, cpu) {
  const image = readLinuxElf(file, cpu);
  const info = inspect('readelf', ['-W', '-l', '-d', '-V', file]);
  const loader = info.match(/Requesting program interpreter: ([^\]]+)/)?.[1];
  const needed = [...info.matchAll(/\(NEEDED\).*?\[([^\]]+)\]/g)].map((match) => match[1]);
  const paths = info.match(/^.*\((?:RPATH|RUNPATH)\).*$/gm) || [];
  if (loader !== cpu.loader || !needed.length || needed.some((lib) => lib.includes('/')) || paths.length) {
    throw new Error(`Invalid ELF loader, dependencies or search paths in ${file}: ${loader}, ${needed}, ${paths}`);
  }
  const buildPaths = [root, process.env.CARGO_HOME || path.join(homedir(), '.cargo')];
  if (cpu.arch === 'arm64') buildPaths.push('/usr/lib/x86_64-linux-gnu');
  const leaked = buildPaths.find((dir) => image.includes(dir + '/'));
  if (leaked) throw new Error(`Build host path ${leaked} embedded in ${file}`);
  const needs = info.split('Version needs section')[1] || '';
  const versions = [...needs.matchAll(/Name: ((?:GLIBC|GLIBCXX|CXXABI)_\S+)/g)].map((match) => match[1]);
  if (!versions.some((version) => version.startsWith('GLIBC_'))) throw new Error(`Missing GLIBC requirements in ${file}`);
  versions.sort((a, b) => a.localeCompare(b, 'en', { numeric: true }));
  console.log(`${file}: ELF64 ${cpu.rpm} interpreter=${loader} NEEDED=${needed} RPATH/RUNPATH=none versions=${versions}`);
  return image;
}

const executable = 'usr/bin/clipanchor';
const desktop = 'usr/share/applications/ClipAnchor.desktop';
const icons = new Map([
  ['32x32', '32x32.png'], ['128x128', '128x128.png'], ['256x256@2', '128x128@2x.png']
].map(([size, source]) => [`usr/share/icons/hicolor/${size}/apps/clipanchor.png`, source]));
const payload = [executable, desktop, ...icons.keys()];

function verifyManifest(listing, files) {
  const missing = new Set(files);
  for (const line of listing.trimEnd().split('\n')) {
    const fields = line.split(/\s+/);
    const mode = fields[0];
    const name = fields.at(-1).replace(/^\.\//, '').replace(/\/$/, '');
    const ownedByRoot = ['root/root', '0/0'].includes(fields[1]) || (fields[2] === '0' && fields[3] === '0');
    if (!ownedByRoot) throw new Error(`Unexpected package ownership: ${line}`);
    if (mode.startsWith('d') && (name === '' || files.some((file) => file.startsWith(name + '/')))) continue;
    if (!missing.delete(name) || !/^-rw[x-]r[w-][x-]r-[x-]$/.test(mode) ||
        (name === executable && !/^-rwxr[w-]xr-x$/.test(mode))) {
      throw new Error(`Unexpected package member or mode: ${line}`);
    }
  }
  if (missing.size) throw new Error(`Missing package members: ${[...missing].join(', ')}`);
}

function hashFile(file, algorithm = 'sha256') {
  return createHash(algorithm).update(fs.readFileSync(file)).digest('hex');
}

function unpackDeb(file, dir, version, cpu) {
  if (inspect('ar', ['t', file]).trim() !== 'debian-binary\ncontrol.tar.gz\ndata.tar.gz') {
    throw new Error(`Unexpected DEB archive layout: ${file}`);
  }
  const control = inspect('dpkg-deb', ['--ctrl-tarfile', file], { encoding: 'buffer' });
  verifyManifest(inspect('tar', ['-tvf', '-'], { input: control }), ['control', 'md5sums']);
  const fields = inspect('dpkg-deb', ['--field', file, 'Package', 'Version', 'Architecture', 'Maintainer', 'Installed-Size', 'Depends']);
  const meta = Object.fromEntries([...fields.matchAll(/^([\w-]+): (.*)$/gm)].map(([, key, value]) => [key, value]));
  const deps = meta.Depends?.split(/,\s*/) || [];
  if (meta.Package !== 'clip-anchor' || meta.Version !== version || meta.Architecture !== cpu.deb ||
      !meta.Maintainer?.trim() || !/^[1-9]\d*$/.test(meta['Installed-Size']) ||
      deps.some((dep) => dep.includes('/')) ||
      !['libgtk-3-0', 'libwebkit2gtk-4.1-0', 'libayatana-appindicator3-1', 'libsecret-tools'].every((dep) => deps.includes(dep))) {
    throw new Error(`Unexpected DEB metadata:\n${fields}`);
  }
  verifyManifest(inspect('dpkg-deb', ['--contents', file]), payload);
  inspect('dpkg-deb', ['--extract', file, dir]);
  const missing = new Set(payload);
  for (const line of inspect('dpkg-deb', ['--info', file, 'md5sums']).trimEnd().split('\n')) {
    const [sum, name] = line.split('  ');
    if (!missing.delete(name) || hashFile(path.join(dir, name), 'md5') !== sum) throw new Error(`Invalid DEB md5sums: ${line}`);
  }
  if (missing.size) throw new Error(`Missing DEB md5sums: ${[...missing]}`);
  console.log(fields.trimEnd(), '\nDEB md5sums OK (unsigned)');
}

function unpackRpm(file, dir, version, cpu) {
  const [keyring, dbPath] = inspect('rpm', ['--eval', '%{_keyring}\n%{_dbpath}']).trim().split('\n');
  const emptyDatabase = keyring === 'rpmdb' && path.isAbsolute(dbPath) &&
    (!fs.statSync(dbPath, { throwIfNoEntry: false }) || fs.readdirSync(dbPath).length === 0);
  const dbArgs = emptyDatabase ? ['--dbpath', fs.mkdtempSync(dir + '.rpmdb-')] : [];
  const query = (...args) => inspect('rpm', [...dbArgs, '-qp', ...args, file]);
  const check = inspect('rpmkeys', [...dbArgs, '--checksig', file]).trimEnd();
  if (!/: digests(?: signatures)? OK$/.test(check)) throw new Error(`RPM integrity check failed: ${check}`);
  console.log(check, check.endsWith(' signatures OK') ? '(signed)' : '(no verified signature)');
  const identity = query('--qf', '%{NAME} %{VERSION} %{RELEASE} %{ARCH}');
  const deps = query('--requires').trimEnd().split('\n');
  const secretTool = '/usr/bin/secret-tool';
  if (identity !== `clip-anchor ${version} 1 ${cpu.rpm}` || !deps.includes(secretTool) ||
      deps.some((dep) => dep.includes('/') && dep !== secretTool) ||
      !['libgtk-3.so.0', 'libwebkit2gtk-4.1.so.0', 'libayatana-appindicator3.so.1'].every((lib) => deps.includes(lib + '()(64bit)'))) {
    throw new Error(`Unexpected RPM metadata: ${identity}, Requires: ${deps}`);
  }
  console.log(`RPM ${identity}, Requires: ${deps}`);
  if (query('--scripts', '--triggers', '--filetriggers').trim()) {
    throw new Error(`Unexpected RPM scripts or triggers: ${file}`);
  }
  const members = query('--qf', '[%{FILEMODES:perms} %{FILEUSERNAME}/%{FILEGROUPNAME} %{FILENAMES}\n]');
  verifyManifest(members.replaceAll(' /', ' '), payload);
  const archive = dir + '.cpio';
  const fd = fs.openSync(archive, 'wx');
  try {
    inspect('rpm2cpio', [file], { stdio: ['ignore', fd, 'inherit'] });
  } finally {
    fs.closeSync(fd);
  }
  verifyManifest(inspect('cpio', ['-itvn', '--quiet', '-F', archive]), payload);
  fs.mkdirSync(dir);
  inspect('cpio', ['-id', '--quiet', '--no-absolute-filenames', '--no-preserve-owner', '-F', archive], { cwd: dir });
}

function collectLinux() {
  if (process.argv.length !== 2 && (process.argv.length !== 4 || !targetTriple)) {
    throw new Error('Expected no arguments or --target <triple>');
  }
  const cpu = linuxReleaseTarget(targetTriple);
  const { arch } = cpu;
  const version = readCargoPackageVersion();
  const files = [
    path.join(bundleRoot, 'deb', `ClipAnchor_${version}_${cpu.deb}.deb`),
    path.join(bundleRoot, 'rpm', `ClipAnchor-${version}-1.${cpu.rpm}.rpm`)
  ];
  const missing = new Set(files);
  for (const file of ['deb', 'rpm'].flatMap((format) => walk(path.join(bundleRoot, format)))) {
    const name = path.basename(file);
    if (!/\.(deb|rpm)$/i.test(name)) continue;
    if (/^ClipAnchor[_-]\d+\.\d+\.\d+[_-]/.test(name) &&
        !name.startsWith(`ClipAnchor_${version}_`) && !name.startsWith(`ClipAnchor-${version}-`)) continue;
    const stat = fs.lstatSync(file);
    if (!missing.delete(file) || !stat.isFile() || !stat.size) throw new Error(`Unexpected or empty Linux installer: ${file}`);
  }
  if (missing.size) throw new Error(`Missing Linux installers: ${[...missing].join(', ')}`);

  linuxStage = 'release ELF';
  const binary = path.join(path.dirname(bundleRoot), 'clipanchor');
  const stat = fs.lstatSync(binary);
  if (!stat.isFile() || !(stat.mode & 0o100)) throw new Error(`Invalid release executable: ${binary}`);
  const expected = linuxElf(binary, cpu);
  const offset = expected.indexOf('__TAURI_BUNDLE_TYPE_VAR_UNK');
  if (offset < 0) throw new Error(`Missing Tauri bundle type marker in ${binary}`);

  fs.mkdirSync(releaseDir, { recursive: true });
  const work = fs.mkdtempSync(path.join(releaseDir, `.linux-${arch}-`));
  try {
    const staged = [];
    for (const file of files) {
      const format = path.extname(file).slice(1);
      linuxStage = `${format} integrity and metadata`;
      const dir = path.join(work, format);
      if (format === 'deb') unpackDeb(file, dir, version, cpu);
      else unpackRpm(file, dir, version, cpu);

      linuxStage = `${format} payload`;
      const entry = fs.readFileSync(path.join(dir, desktop), 'utf8');
      const launch = entry.match(/^(?:Exec|Icon|TryExec|Path|DBusActivatable)=.*$/gm) || [];
      if (!entry.startsWith('[Desktop Entry]\n') || launch.length !== 2 || !launch.includes('Exec=clipanchor') ||
          !launch.includes('Icon=clipanchor') || !/^Type=Application$/m.test(entry) || !/^Name=ClipAnchor$/m.test(entry)) {
        throw new Error(`Invalid ${desktop}`);
      }
      for (const [name, source] of icons) {
        if (!fs.readFileSync(path.join(dir, name)).equals(fs.readFileSync(path.join(root, 'src-tauri', 'icons', source)))) {
          throw new Error(`Unexpected icon: ${name}`);
        }
      }
      const packaged = fs.readFileSync(path.join(dir, executable));
      expected.write(`__TAURI_BUNDLE_TYPE_VAR_${format.toUpperCase()}`, offset, 'ascii');
      if (!packaged.equals(expected)) throw new Error(`Bundled ${executable} differs from the expected Tauri-patched ELF`);
    }

    linuxStage = 'release SHA-256';
    for (const file of files) {
      const name = `ClipAnchor_Linux_${arch}${path.extname(file)}`;
      const copy = path.join(work, name);
      fs.copyFileSync(file, copy);
      const hash = hashFile(file);
      if (hashFile(copy) !== hash) throw new Error(`SHA-256 mismatch copying ${file}`);
      staged.push({ copy, name, hash });
    }
    linuxStage = 'publish';
    for (const { copy, name, hash } of staged) {
      fs.renameSync(copy, path.join(releaseDir, name));
      console.log(`release/${name} SHA-256 ${hash}`);
    }
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

function collectWindows() {
  const version = readCargoPackageVersion();
  const versionPrefix = `ClipAnchor_${version}_`;
  const prefix = versionPrefix + arch;
  const languages = { 'en-US': '1033', 'zh-CN': '2052' };
  const expected = new Set([
    path.join(bundleRoot, 'nsis', `${prefix}-setup.exe`),
    ...Object.keys(languages).map((locale) => path.join(bundleRoot, 'msi', `${prefix}_${locale}.msi`))
  ]);
  const files = ['nsis', 'msi'].flatMap((dir) => walk(path.join(bundleRoot, dir)))
    .filter((file) => path.basename(file).startsWith(versionPrefix) && /\.(exe|msi)$/i.test(file));
  for (const file of files) {
    const stat = fs.lstatSync(file);
    if (!expected.delete(file) || !stat.isFile() || !stat.size) {
      throw new Error(`Unexpected, duplicate or empty Windows installer: ${file}`);
    }
  }
  if (expected.size) throw new Error(`Missing Windows installers: ${[...expected].join(', ')}`);

  const work = fs.mkdtempSync(path.join(releaseDir, `.windows-${arch}-`));
  try {
    const staged = [];
    for (const file of files) {
      const ext = path.extname(file);
      const locale = ext === '.msi' ? path.basename(file, ext).split('_').at(-1) : '';
      const dir = path.join(work, path.basename(file));
      if (locale) {
        const [template, productVersion, productLanguage] = inspect('cscript.exe', [
          '//nologo', '//E:JScript', path.join(root, 'scripts', 'read-msi.js'), file
        ]).trimEnd().split(/\r?\n/);
        const cpu = { arm64: 'arm64', x64: 'x64', intel: 'x86' }[template.split(';')[0].toLowerCase()];
        if (cpu !== arch || productVersion !== version || productLanguage !== languages[locale]) {
          throw new Error(`Unexpected MSI metadata in ${file}: Template=${template}, ProductVersion=${productVersion}, ProductLanguage=${productLanguage}`);
        }
        inspect('7z.exe', ['e', '-tCompound', file, 'app.cab', `-o${dir}`]);
        inspect('7z.exe', ['e', '-tCab', path.join(dir, 'app.cab'), 'Path', `-o${dir}`]);
        readPeArch(path.join(dir, 'Path'), arch);
      } else {
        inspect('7z.exe', ['e', '-tNSIS', '-r', file, 'clipanchor.exe', `-o${dir}`]);
        readPeArch(path.join(dir, 'clipanchor.exe'), arch);
      }
      const name = `ClipAnchor_Windows_${arch}${locale ? `_${locale}` : ''}${ext}`;
      const copy = path.join(work, name);
      fs.copyFileSync(file, copy);
      const hash = hashFile(file);
      if (hashFile(copy) !== hash) throw new Error(`SHA-256 mismatch copying ${file}`);
      staged.push({ copy, name, hash });
    }
    for (const { copy, name, hash } of staged) {
      fs.renameSync(copy, path.join(releaseDir, name));
      console.log(`release/${name} SHA-256 ${hash}`);
    }
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

let linuxStage = 'Linux target and installers';
if (platform !== 'Linux') fs.mkdirSync(releaseDir, { recursive: true });
let artifacts = [];
if (platform === 'Windows') {
  collectWindows();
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
} else if (platform === 'Linux') {
  try {
    collectLinux();
  } catch (error) {
    console.error(`[${targetTriple || process.arch}] ${linuxStage} failed: ${error.message}`);
    process.exitCode = 1;
  }
} else {
  throw new Error(`Unsupported release platform: ${platform}`);
}

for (const artifact of artifacts) {
  const ext = path.extname(artifact);
  // 中文：交叉构建会把产物写入 target/<triple>/release/bundle，因此命名必须优先使用目标 triple 而不是当前机器架构。
  // English: Cross builds write artifacts under target/<triple>/release/bundle, so naming must prefer the target triple rather than the host architecture.
  const target = path.join(releaseDir, `ClipAnchor_${platform}_${arch}${ext}`);
  if (ext === '.app') {
    fs.rmSync(target, { recursive: true, force: true });
    fs.cpSync(artifact, target, { recursive: true, verbatimSymlinks: true });
    verifyMacApp(target);
  } else {
    fs.copyFileSync(artifact, target);
  }
  console.log(`Copied ${path.relative(root, artifact)} -> ${path.relative(root, target)}`);
}
