import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { resolveNodeBinary } from './node-tool.mjs';
import { ensureCargoLock, ensureLinuxBuildDependencies, ensureRustToolchain, parseBuildTarget, prepareWindowsBuildEnv, resolveRepoRoot } from './toolchain.mjs';
import { syncNpmPackageVersion } from './app-version.mjs';

// 依据显式 --target 或当前宿主识别目标平台，并在构建前后对比安装包快照以确保产物已重新生成。
// Resolve target platform from --target or host and snapshot installers to ensure fresh build output.
let targetLabel;
let stage = 'preflight';

function runTauri(args, env) {
  const result = spawnSync(process.execPath, args, { env, stdio: 'inherit', windowsHide: true });
  if (result.error) throw new Error(`Failed to start Tauri: ${result.error.message}`);
  if (result.status !== 0) {
    console.error(`[${targetLabel}] ${stage} failed (${result.signal || `exit code ${result.status}`})`);
    process.exit(result.status ?? 1);
  }
}

function main() {
  const root = resolveRepoRoot();
  const { targetTriple, platform, cpu } = parseBuildTarget(process.argv.slice(2), process.env);
  const isWindowsTarget = platform === 'Windows';
  const isMacTarget = platform === 'macOS';
  const isLinuxTarget = platform === 'Linux';
  targetLabel = targetTriple || `${platform} ${process.arch} host`;
  const host = ensureRustToolchain(isLinuxTarget || (process.platform === 'win32' && isWindowsTarget));
  if (isLinuxTarget) {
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

  if (isLinuxTarget) {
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

  const releaseDir = join(root, 'src-tauri', 'target', targetTriple, 'release');
  const previous = new Map();
  const statOptions = { bigint: true, throwIfNoEntry: false };
  if (isWindowsTarget || isLinuxTarget) {
    stage = 'installer snapshot';
    for (const format of bundleTargets) {
      const dir = join(releaseDir, 'bundle', format);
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
  if (isLinuxTarget) {
    stage = 'Tauri bundle';
    process.umask(0o022);
    chmodSync(join(releaseDir, 'clipanchor'), 0o755);
    const iconDir = mkdtempSync(join(releaseDir, 'bundle-icons-'));
    process.once('exit', () => rmSync(iconDir, { recursive: true, force: true }));
    const config = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'));
    const icon = config.bundle.icon.filter(file => file.endsWith('.png')).map(file => {
      const copy = join(iconDir, basename(file));
      writeFileSync(copy, readFileSync(join(root, 'src-tauri', file)), { mode: 0o644 });
      return copy;
    });
    const bundleArgs = [tauriEntry, 'bundle', '--ci', '--bundles', bundleTargets.join(','),
      '--config', JSON.stringify({ bundle: { icon } })];
    if (targetTriple) bundleArgs.push('--target', targetTriple);
    runTauri(bundleArgs, linuxEnv.bundleEnv || linuxEnv.buildEnv);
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
  console.error(targetLabel ? `[${targetLabel}] ${stage} failed: ${message}` : message);
  process.exit(1);
}
