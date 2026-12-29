import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = resolve(fileURLToPath(new URL('../', import.meta.url)));

export function resolveRepoRoot() {
  if (!existsSync(join(repoRoot, 'package.json')) || !existsSync(join(repoRoot, 'src-tauri', 'Cargo.toml'))) {
    throw new Error(`Expected package.json and src-tauri/Cargo.toml under ${repoRoot}`);
  }
  return repoRoot;
}

function checkTargetEnv(targetTriple, env) {
  for (const key of ['CARGO_BUILD_TARGET', 'TAURI_TARGET_TRIPLE']) {
    if (env[key] && env[key] !== targetTriple) {
      throw new Error(`${key}=${env[key]} conflicts with ${targetTriple || 'the default host build'}.`);
    }
  }
}

export function parseBuildTarget(argv, env) {
  if (argv.length && (argv.length !== 2 || argv[0] !== '--target' || !argv[1]?.trim())) {
    throw new Error('Expected no arguments or --target <triple>');
  }
  const targetTriple = argv[1] || env.TAURI_TARGET_TRIPLE || env.CARGO_BUILD_TARGET || '';
  let platform = { win32: 'Windows', darwin: 'macOS', linux: 'Linux' }[process.platform];
  if (targetTriple) {
    if (/^(x86_64|aarch64)-apple-darwin$/.test(targetTriple)) platform = 'macOS';
    else if (/^(x86_64|i686|aarch64)-pc-windows-msvc$/.test(targetTriple)) platform = 'Windows';
    else if (targetTriple.endsWith('-linux-gnu')) platform = 'Linux';
    else throw new Error(`Unsupported build target: ${targetTriple}`);
  }
  if (!platform) throw new Error(`Unsupported build platform: ${process.platform}`);
  if (platform === 'Linux') return { targetTriple, platform, cpu: linuxReleaseTarget(targetTriple, env) };
  checkTargetEnv(targetTriple, env);
  return { targetTriple, platform };
}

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

// 从注册表与常见安装目录定位 Windows 构建所需的 NASM 或 clang-cl，避免跨架构编译因 PATH 缺失中断。
// Locate NASM or clang-cl from registry and standard install paths so Windows builds succeed even if PATH is stale.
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
  const manifestPath = join(repoRoot, 'src-tauri', 'Cargo.toml');
  const lockPath = join(repoRoot, 'src-tauri', 'Cargo.lock');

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

const LINUX_TARGETS = [
  { triple: 'x86_64-unknown-linux-gnu', arch: 'x64', machine: 62, deb: 'amd64', rpm: 'x86_64', loader: '/lib64/ld-linux-x86-64.so.2' },
  { triple: 'aarch64-unknown-linux-gnu', arch: 'arm64', machine: 183, deb: 'arm64', rpm: 'aarch64', loader: '/lib/ld-linux-aarch64.so.1' }
];

// 校验 Linux 目标环境变量一致性并解析 ELF64 头部字节，拦截错架构二进制或目标目录冲突。
// Validate Linux target env consistency and inspect ELF64 headers to reject mismatched binaries or target dirs.
export function linuxReleaseTarget(targetTriple, env = process.env) {
  if (process.platform !== 'linux') throw new Error('Linux packages require a Linux build host.');
  checkTargetEnv(targetTriple, env);
  const targetDir = env.CARGO_TARGET_DIR;
  if (targetDir && resolve(targetDir) !== join(repoRoot, 'src-tauri', 'target')) {
    throw new Error(`CARGO_TARGET_DIR=${targetDir} conflicts with the project's src-tauri/target directory.`);
  }
  const cpu = LINUX_TARGETS.find(({ triple, arch }) => targetTriple ? triple === targetTriple : arch === process.arch);
  if (!cpu) throw new Error(`Unsupported Linux target: ${targetTriple || process.arch}`);
  return cpu;
}

export function readLinuxElf(file, cpu, sharedLibrary = false) {
  const image = readFileSync(file);
  const types = sharedLibrary ? [3] : [2, 3];
  if (image.length < 64 || image.readUInt32BE() !== 0x7f454c46 || image[4] !== 2 || image[5] !== 1 ||
      !types.includes(image.readUInt16LE(16)) || image.readUInt16LE(18) !== cpu.machine) {
    throw new Error(`Expected a little-endian ${cpu.rpm} ELF64 ${sharedLibrary ? 'shared library' : 'executable'} in ${file}`);
  }
  return image;
}

const LINUX_PKG_CONFIG_MODULES = [
  'glib-2.0',
  'gobject-2.0',
  'gtk+-3.0 >= 3.24',
  'webkit2gtk-4.1 >= 2.40',
  'dbus-1',
  'ayatana-appindicator3-0.1',
  'librsvg-2.0'
];

// 注入路径重映射与 ARM64 交叉编译 sysroot/pkg-config 隔离环境，确保构建可复现且不混入宿主库。
// Inject path remapping and isolated ARM64 sysroot/pkg-config variables to keep Linux builds reproducible.
function linuxBuildEnvironments(target, host) {
  const env = process.env;
  const suffix = target.replaceAll('-', '_');
  const cargoTarget = `CARGO_TARGET_${suffix.toUpperCase()}`;
  const rustSource = ['CARGO_ENCODED_RUSTFLAGS', 'RUSTFLAGS', `${cargoTarget}_RUSTFLAGS`]
    .find(key => env[key] !== undefined) ?? 'CARGO_BUILD_RUSTFLAGS';
  const flags = rustSource === 'CARGO_ENCODED_RUSTFLAGS' ? env[rustSource] : env[rustSource]?.trim().split(/\s+/).join('\x1f');
  const buildEnv = {
    ...env,
    CARGO_ENCODED_RUSTFLAGS: [flags, `--remap-path-prefix=${env.CARGO_HOME || join(homedir(), '.cargo')}=/cargo`,
      `--remap-path-prefix=${repoRoot}=/clipanchor`].filter(Boolean).join('\x1f')
  };
  if (env.CARGO_TARGET_DIR) buildEnv.CARGO_TARGET_DIR = resolve(env.CARGO_TARGET_DIR);
  if (target === host) return { buildEnv };
  if (host !== 'x86_64-unknown-linux-gnu' || target !== 'aarch64-unknown-linux-gnu') {
    throw new Error(`Unsupported Linux cross build: ${host} -> ${target}.`);
  }

  const root = join(repoRoot, '.cache', 'linux-arm64');
  const bin = join(root, 'toolchain/usr/bin');
  const gcc = join(bin, 'aarch64-linux-gnu-gcc');
  const sysroot = join(root, 'sysroot');
  const libdir = join(sysroot, 'usr/lib/aarch64-linux-gnu');
  const pkgConfig = {
    PKG_CONFIG_PATH: '',
    PKG_CONFIG_LIBDIR: `${libdir}/pkgconfig:${sysroot}/usr/share/pkgconfig`,
    PKG_CONFIG_SYSROOT_DIR: sysroot
  };
  buildEnv.PATH = `${bin}:${env.PATH}`;
  buildEnv.LD_LIBRARY_PATH = [join(root, 'toolchain/usr/lib/x86_64-linux-gnu'), env.LD_LIBRARY_PATH].filter(Boolean).join(':');
  buildEnv.PKG_CONFIG_FDO_SYSROOT_RULES = '1';
  buildEnv[`${cargoTarget}_LINKER`] = gcc;
  const bundleEnv = { ...env, ...pkgConfig, PKG_CONFIG_FDO_SYSROOT_RULES: '1' };
  if (env.CARGO_TARGET_DIR) bundleEnv.CARGO_TARGET_DIR = buildEnv.CARGO_TARGET_DIR;

  const tools = { CC: gcc, AR: join(bin, 'aarch64-linux-gnu-ar'), PKG_CONFIG: 'pkg-config', ...pkgConfig };
  for (const [name, value] of Object.entries(tools)) {
    for (const key of [`${name}_${target}`, `${name}_${suffix}`]) {
      if (env[key] && env[key] !== value) throw new Error(`${key} conflicts with the Linux ARM64 toolchain.`);
    }
    buildEnv[`${name}_${suffix}`] = value;
  }

  const ccOverrides = ['AWS_LC_SYS_TARGET_', 'TARGET_', 'AWS_LC_SYS_'];
  const compilers = ccOverrides.flatMap(prefix => [`${prefix}CC_${suffix}`, `${prefix}CC`]);
  for (const key of [`${cargoTarget}_LINKER`, ...compilers]) {
    if (env[key] && env[key] !== gcc) throw new Error(`${key} conflicts with the Linux ARM64 compiler.`);
  }

  const cflags = `CFLAGS_${suffix}`;
  const awsFlags = ccOverrides.flatMap(prefix => [`${prefix}${cflags}`, `${prefix}CFLAGS`]).find(key => env[key] !== undefined);
  for (const key of ['CPATH', 'C_INCLUDE_PATH', 'LIBRARY_PATH']) {
    if (env[key]) throw new Error(`${key} adds unscoped search paths to the Linux ARM64 compiler.`);
  }
  for (const key of ['CFLAGS', 'TARGET_CFLAGS', cflags, `CFLAGS_${target}`, awsFlags, rustSource]) {
    if (key && env[key] && /(?:^|[\s\x1f=])(?:-B|(?:-C)?linker=|--target[=\s]|-isysroot)|(?:^|[\s\x1f=,])--sysroot|\/x86_64-linux-gnu\b/.test(env[key])) {
      throw new Error(`${key} overrides the Linux ARM64 target, linker or sysroot.`);
    }
  }
  buildEnv[cflags] = [env[cflags], `--sysroot=${sysroot}`].filter(Boolean).join(' ');
  if (awsFlags) {
    buildEnv[`AWS_LC_SYS_TARGET_${cflags}`] = [awsFlags === 'TARGET_CFLAGS' ? '' : env[awsFlags], buildEnv[cflags]].filter(Boolean).join(' ');
  }
  buildEnv.CARGO_ENCODED_RUSTFLAGS = [buildEnv.CARGO_ENCODED_RUSTFLAGS, `-Clink-arg=--sysroot=${sysroot}`, `-Clink-arg=-B${libdir}/`].join('\x1f');

  const machine = spawnSync(gcc, ['-dumpmachine'], { env: buildEnv, encoding: 'utf8' });
  if (machine.status !== 0 || machine.stdout.trim() !== 'aarch64-linux-gnu') {
    const detail = machine.error?.message || machine.stderr.trim() || machine.stdout.trim();
    throw new Error(`Linux ARM64 cross compiler unavailable (${detail}). Run bash scripts/prepare-linux-arm64.sh.`);
  }
  return { buildEnv, bundleEnv };
}

export function ensureLinuxBuildDependencies(targetTriple = '', host = '') {
  if (process.platform !== 'linux') return;

  const linuxEnv = targetTriple || host ? linuxBuildEnvironments(targetTriple || host, host) : undefined;
  const result = spawnSync('pkg-config', ['--exists', '--print-errors', ...LINUX_PKG_CONFIG_MODULES], {
    env: linuxEnv?.bundleEnv,
    encoding: 'utf8'
  });
  if (result.error?.code === 'ENOENT') {
    throw new Error('pkg-config was not found in PATH. Install it with: sudo apt install -y pkg-config');
  }
  if (result.status === 0) return linuxEnv;

  // 在 cargo 编译前检查这些 .pc，是为了避免缺库时先编到一半，再被 gobject-sys 的 pkg-config 输出淹没。
  // Checking these .pc files before cargo compiles avoids a mid-build failure buried in gobject-sys pkg-config output.
  throw new Error(
    `Linux dependency check failed: ${result.error?.message || result.stderr.trim() || result.stdout.trim() || result.signal || result.status}\n`
    + (linuxEnv?.bundleEnv ? 'Run bash scripts/prepare-linux-arm64.sh.'
      : 'Ubuntu packages: build-essential pkg-config libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libwebkit2gtk-4.1-dev libdbus-1-dev')
  );
}
