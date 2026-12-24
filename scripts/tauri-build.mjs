import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { resolveNodeBinary } from './node-tool.mjs';
import { ensureCargoLock, ensureLinuxBuildDependencies, ensureRustToolchain, linuxReleaseTarget, prepareWindowsBuildEnv } from './toolchain.mjs';
import { syncNpmPackageVersion } from './app-version.mjs';

const targetIndex = process.argv.indexOf('--target');
const targetTriple = targetIndex >= 0 ? process.argv[targetIndex + 1] || '' : '';
const normalizedTarget = targetTriple.toLowerCase();
const isWindowsTarget = targetTriple ? normalizedTarget.includes('windows') : process.platform === 'win32';
const isMacTarget = process.platform === 'darwin' || normalizedTarget.includes('apple-darwin');
const isLinuxTarget = normalizedTarget.includes('linux') || (process.platform === 'linux' && !isWindowsTarget && !isMacTarget);
let targetLabel = targetTriple || (isLinuxTarget ? `Linux ${process.arch} host` : 'Windows host');
let stage = 'preflight';

function runTauri(args, env) {
  const result = spawnSync(process.execPath, args, { env, stdio: 'inherit', windowsHide: true });
  if (result.error) throw new Error(`Failed to start Tauri: ${result.error.message}`);
  if (result.status !== 0) {
    if (isWindowsTarget || isLinuxTarget) console.error(`[${targetLabel}] ${stage} failed (${result.signal || `exit code ${result.status}`})`);
    process.exit(result.status ?? 1);
  }
}

function main() {
  const host = ensureRustToolchain(isLinuxTarget || (process.platform === 'win32' && isWindowsTarget));
  if (isLinuxTarget) {
    if (process.argv.length !== 2 && (targetIndex !== 2 || !targetTriple || process.argv.length !== 4)) {
      throw new Error('Expected no arguments or --target <triple>');
    }
    const cpu = linuxReleaseTarget(targetTriple);
    if (!targetTriple && host !== cpu.triple) {
      throw new Error(`The Rust host ${host} does not match the Linux GNU ${cpu.arch} host build.`);
    }
    targetLabel = targetTriple || host;
  }
  const buildEnv = prepareWindowsBuildEnv(targetTriple, host);
  ensureCargoLock();
  const { version } = syncNpmPackageVersion();
  if (isLinuxTarget) stage = 'native dependency check';
  const linuxEnv = isLinuxTarget && ensureLinuxBuildDependencies(targetTriple, host);
  const cargoLockPath = join(process.cwd(), 'src-tauri', 'Cargo.lock');

  if (!existsSync(cargoLockPath)) {
    throw new Error('Missing src-tauri/Cargo.lock. Restore it from Git before building: git restore src-tauri/Cargo.lock');
  }

  if (isLinuxTarget) stage = 'Tauri CLI resolution';
  const tauriEntry = resolveNodeBinary('@tauri-apps/cli', 'tauri');
  // 构建脚本始终使用 CI 模式，是为了避免 npm run 在无人值守或重定向终端中触发交互提示及相关警告。
  // The build script always uses CI mode so npm run cannot trigger interactive prompts or related warnings in unattended or redirected terminals.
  const tauriArgs = [tauriEntry, 'build', '--ci'];
  const bundleTargets = isWindowsTarget
    ? ['nsis', 'msi']
    : isMacTarget
      ? ['app', 'dmg']
      : isLinuxTarget
        ? ['deb', 'rpm']
        : [];

  if (linuxEnv?.bundleEnv) {
    tauriArgs.push('--no-bundle');
  } else if (bundleTargets.length) {
    // 每个平台只请求其支持的安装包，是为了避免 Tauri 在 npm run 构建期间为其他平台目标输出无意义警告。
    // Requesting only the installers supported by the selected platform prevents Tauri from printing irrelevant cross-platform target warnings during npm run builds.
    tauriArgs.push('--bundles', bundleTargets.join(','));
  }

  if (isMacTarget) {
    // macOS 构建只在目标确实为 Darwin 时启用透明窗口 feature，避免其他平台继承无关参数和构建噪声。
    // The transparent-window feature is enabled only for Darwin targets so other platforms do not inherit irrelevant arguments or build noise.
    tauriArgs.push('--features', 'macos-private-api');
  }

  if (targetTriple) {
    // 显式目标用于交叉构建和产物命名，避免脚本错误地使用当前主机架构。
    // The explicit target drives cross-builds and artifact naming so the script does not accidentally use the host architecture.
    tauriArgs.push('--target', targetTriple);
  }

  const previous = new Map();
  const statOptions = { bigint: true, throwIfNoEntry: false };
  if (isWindowsTarget || isLinuxTarget) {
    stage = 'installer snapshot';
    const bundle = join(process.cwd(), 'src-tauri', 'target', targetTriple, 'release', 'bundle');
    for (const format of bundleTargets) {
      const dir = join(bundle, format);
      if (!existsSync(dir)) continue;
      const prefix = format === 'rpm' ? `ClipAnchor-${version}-` : `ClipAnchor_${version}_`;
      for (const name of readdirSync(dir)) {
        if (!name.startsWith(prefix) || !(isLinuxTarget ? name.endsWith(`.${format}`) : /\.(exe|msi)$/i.test(name))) continue;
        const file = join(dir, name);
        const before = statSync(file, statOptions);
        if (before?.isFile()) previous.set(file, before);
      }
    }
  }

  stage = 'Tauri build';
  runTauri(tauriArgs, isMacTarget ? { ...process.env, TAURI_BUNDLER_DMG_IGNORE_CI: 'true' } : linuxEnv?.buildEnv || buildEnv);
  if (linuxEnv?.bundleEnv) {
    stage = 'Tauri bundle';
    runTauri([tauriEntry, 'bundle', '--ci', '--bundles', bundleTargets.join(','), '--target', targetTriple], linuxEnv.bundleEnv);
  }

  stage = 'installer freshness check';
  for (const [file, before] of previous) {
    const after = statSync(file, statOptions);
    if (after?.isFile() && after.ino === before.ino && after.size === before.size && after.mtimeNs === before.mtimeNs) {
      throw new Error(`Installer was not regenerated: ${file}`);
    }
  }
}

try {
  main();
} catch (error) {
  // 构建前置错误只输出一条可执行信息，是为了避免 Node 堆栈掩盖真正缺失的工具或文件。
  // Build preflight failures print one actionable line so a Node stack trace cannot obscure the missing tool or file.
  const message = error instanceof Error ? error.message : String(error);
  console.error(isWindowsTarget || isLinuxTarget ? `[${targetLabel}] ${stage} failed: ${message}` : message);
  process.exit(1);
}
