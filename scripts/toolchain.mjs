import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

function probe(command, args = ['--version']) {
  return spawnSync(command, args, {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true
  });
}

export function ensureRustToolchain(readHost = false) {
  for (const command of ['cargo', 'rustc']) {
    const verbose = readHost && command === 'rustc';
    const result = probe(command, verbose ? ['-vV'] : undefined);
    if (!result.error && result.status === 0) {
      if (verbose) return result.stdout.match(/^host:\s*(\S+)/m)?.[1];
      continue;
    }

    const detail = result.error?.code === 'ENOENT'
      ? `${command} was not found in PATH`
      : (result.stderr || result.stdout || result.error?.message || 'unknown error').trim();

    // 在启动 Vite 前校验 Rust 工具链，是为了避免 Tauri 失败后留下无用的开发服务器，并把重复底层错误收敛为一条可执行提示。
    // Checking the Rust toolchain before Vite starts prevents a useless dev server from surviving a Tauri failure and collapses duplicate low-level errors into one actionable message.
    throw new Error(`Rust toolchain is unavailable: ${detail}. Install Rust with rustup, restart the terminal, and verify both cargo and rustc are on PATH.`);
  }
}

function* windowsToolDirectories(clang) {
  const env = process.env;
  if (/^[a-z]:[\\/]/i.test(env.SystemRoot)) {
    const reg = join(env.SystemRoot, 'System32', 'reg.exe');
    for (const key of ['HKCU\\Environment', 'HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment']) {
      const result = probe(reg, ['query', key, '/v', 'Path']);
      const entry = result.stdout?.match(/^\s*Path\s+(REG_(?:EXPAND_)?SZ)\s+(.+)$/im);
      if (!entry) continue;
      const path = entry[1].toUpperCase() === 'REG_EXPAND_SZ'
        ? entry[2].replace(/%([^%]+)%/g, (token, name) => env[name] ?? token)
        : entry[2];
      yield* path.split(';');
    }
  }

  const programs = env.LOCALAPPDATA && join(env.LOCALAPPDATA, 'Programs');
  const roots = new Set([env.ProgramW6432, env.ProgramFiles, env['ProgramFiles(x86)']].filter(Boolean));
  if (!clang) {
    if (env.LOCALAPPDATA) yield join(env.LOCALAPPDATA, 'bin', 'NASM');
    if (programs) yield join(programs, 'NASM');
    for (const root of roots) yield join(root, 'NASM');
    return;
  }

  if (programs && existsSync(programs)) {
    yield join(programs, 'LLVM', 'bin');
    const versions = readdirSync(programs).filter(name => /^LLVM-\d+(\.\d+)*$/i.test(name));
    for (const name of versions.sort((a, b) => b.localeCompare(a, 'en', { numeric: true }))) {
      yield join(programs, name, 'bin');
    }
  }
  for (const root of roots) yield join(root, 'LLVM', 'bin');

  const installations = new Set([env.VSINSTALLDIR].filter(Boolean));
  const installerRoot = env['ProgramFiles(x86)'] || env.ProgramFiles;
  if (/^[a-z]:[\\/]/i.test(installerRoot)) {
    const vswhere = join(installerRoot, 'Microsoft Visual Studio', 'Installer', 'vswhere.exe');
    const result = probe(vswhere, ['-products', '*', '-prerelease', '-property', 'installationPath', '-utf8']);
    for (const dir of result.stdout?.trim().split(/\r?\n/) || []) {
      if (dir) installations.add(dir);
    }
  }
  for (const root of installations) {
    for (const arch of ['ARM64', 'x64']) yield join(root, 'VC', 'Tools', 'Llvm', arch, 'bin');
  }
}

export function prepareWindowsBuildEnv(targetTriple = '', host = '') {
  const env = process.env;
  const target = (targetTriple || env.CARGO_BUILD_TARGET || host).toLowerCase();
  if (process.platform !== 'win32' || !/^(i686|x86_64|aarch64)-pc-windows-msvc$/.test(target)) return env;

  const clang = target.startsWith('aarch64');
  if (clang) {
    const suffix = target.replaceAll('-', '_');
    for (const key of [target === host ? 'HOST_CC' : 'TARGET_CC', 'CC']) {
      const scoped = `AWS_LC_SYS_${key}`;
      const compiler = env[`${scoped}_${suffix}`] || env[scoped]
        || env[`${key}_${suffix}`] || env[`${key}_${target}`] || env[key];
      if (!compiler) continue;
      if (!/^clang-cl(?:\.exe)?$/i.test(compiler)) return env;
      break;
    }
  }

  const tool = clang ? 'clang-cl.exe' : 'nasm.exe';
  const args = [clang ? '--version' : '-version'];
  const current = probe(tool, args);
  if (current.status === 0) return env;
  if (current.error?.code === 'ENOENT') {
    for (const candidate of windowsToolDirectories(clang)) {
      const dir = candidate.trim().replace(/^"(.*)"$/, '$1');
      if (!/^[a-z]:[\\/]/i.test(dir)) continue;
      const file = join(dir, tool);
      if (!existsSync(file) || probe(file, args).status !== 0) continue;
      const pathKey = Object.keys(env).find(key => key.toLowerCase() === 'path') || 'Path';
      return { ...env, [pathKey]: [env[pathKey], dir].filter(Boolean).join(';') };
    }
  }
  if (target.startsWith('x86_64')) return env;
  const detail = current.error?.code === 'ENOENT' ? 'not found'
    : current.error?.message || current.stderr?.trim() || current.signal || `exit code ${current.status}`;
  const fix = clang ? 'Install LLVM or the Visual Studio C++ Clang Compiler for Windows component.'
    : 'Install NASM with winget install --id NASM.NASM --exact --source winget.';
  throw new Error(`Windows ${clang ? 'ARM64' : 'x86'} requires ${tool}. ${tool} ${args[0]}: ${detail}. ${fix}`);
}

export function ensureCargoLock() {
  const manifestPath = join(process.cwd(), 'src-tauri', 'Cargo.toml');
  const lockPath = join(process.cwd(), 'src-tauri', 'Cargo.lock');
  if (!existsSync(manifestPath)) throw new Error('Missing src-tauri/Cargo.toml.');

  if (existsSync(lockPath)) {
    // --no-deps 仍由 --locked 判定锁是否过期，但不再输出约 3MB 的依赖 JSON。
    // 丢弃 stdout 是因为 Node spawnSync 默认只缓冲 1MB，完整 metadata 会把一次成功检查变成失败。
    // --no-deps still lets --locked decide whether the lock is stale, without emitting the ~3MB dependency JSON.
    // Stdout is discarded because Node spawnSync buffers only 1MB by default, so the full metadata document turns a successful check into a failure.
    const metadata = spawnSync('cargo', [
      'metadata',
      '--manifest-path', manifestPath,
      '--format-version', '1',
      '--locked',
      '--no-deps',
      '--quiet'
    ], {
      encoding: 'utf8',
      stdio: ['ignore', 'ignore', 'pipe'],
      windowsHide: true
    });

    if (!metadata.error && metadata.status === 0) return;

    const detail = (metadata.stderr || metadata.error?.message || 'unknown error').trim().slice(0, 2000);
    // 已有锁文件时拒绝 generate-lockfile，避免一次检查失败就重解整份依赖图。
    // An existing lock must not be regenerated, so a failed check cannot rewrite the dependency graph.
    throw new Error(`Cargo.lock is out of date. Restore src-tauri/Cargo.lock instead of regenerating it: ${detail}`);
  }

  // 只有锁文件缺失时才生成，覆盖压缩包未带锁的情况；清单里的波浪号版本把 Tauri 限制在当前次版本内。
  // Generate a lock only when it is missing, such as an archive shipped without one. Tilde requirements in the manifest keep Tauri on the current minor.
  const generated = spawnSync('cargo', [
    'generate-lockfile',
    '--manifest-path', manifestPath,
    '--quiet'
  ], {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true
  });

  if (!generated.error && generated.status === 0 && existsSync(lockPath)) return;
  const detail = (generated.stderr || generated.stdout || generated.error?.message || 'unknown error').trim();
  throw new Error(`Cargo.lock could not be synchronized: ${detail}`);
}

const LINUX_PKG_CONFIG_MODULES = [
  'glib-2.0',
  'gobject-2.0',
  'gtk+-3.0',
  'webkit2gtk-4.1',
  'ayatana-appindicator3-0.1',
  'librsvg-2.0'
];

export function ensureLinuxBuildDependencies() {
  if (process.platform !== 'linux') return;

  const missing = [];
  for (const moduleName of LINUX_PKG_CONFIG_MODULES) {
    const result = spawnSync('pkg-config', ['--exists', moduleName], {
      stdio: 'ignore',
      windowsHide: true
    });
    if (result.error?.code === 'ENOENT') {
      throw new Error('pkg-config was not found in PATH. Install it with: sudo apt install -y pkg-config');
    }
    if (result.status !== 0) missing.push(moduleName);
  }
  if (missing.length === 0) return;

  // 在 cargo 编译前检查这些 .pc，是为了避免缺库时先编到一半，再被 gobject-sys 的 pkg-config 输出淹没。
  // Checking these .pc files before cargo compiles avoids a mid-build failure buried in gobject-sys pkg-config output.
  throw new Error(
    `Linux build dependencies are missing (${missing.join(', ')}). `
    + 'Install them with: sudo apt update; sudo apt install -y build-essential curl wget file libssl-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libwebkit2gtk-4.1-dev'
  );
}
