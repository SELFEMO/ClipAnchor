import { cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { linuxReleaseTarget, readLinuxElf, resolveRepoRoot } from './toolchain.mjs';

// 收集 Linux 便携版所需的共享库与资源，禁止符号链接越出所在目录并校验所有 .so 架构一致。
// Collect Linux portable shared libraries and resources while confining symlinks and verifying .so ELF arches.
function linuxExtras(release, cpu) {
  const library = /\.so(?:\..+)?$/i;
  const files = [];
  function collect(folder) {
    const dir = join(release, folder);
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const shared = library.test(entry.name);
      if (!folder && !shared && entry.name !== 'resources') continue;
      if (/\.(dll|dylib)$/i.test(entry.name)) continue;
      const name = join(folder, entry.name);
      const file = join(dir, entry.name);
      if (entry.isDirectory() && !shared) {
        files.push({ name, directory: true });
        collect(name);
      } else if (entry.isSymbolicLink() && shared) {
        const target = realpathSync(file);
        if (dirname(target) !== realpathSync(dir) || !library.test(basename(target))) {
          throw new Error(`Portable library link leaves its library directory: ${file}`);
        }
        files.push({ name, link: basename(target) });
      } else {
        if (!entry.isFile() || (!folder && !shared)) throw new Error(`Invalid portable resource: ${file}`);
        if (shared) readLinuxElf(file, cpu, true);
        files.push({ name });
      }
    }
  }
  collect('');
  return files;
}

// 按平台经临时目录原子组装便携目录并写入便携标记与数据目录，若目标已存在则中止以保护用户数据。
// Atomically assemble platform-specific portable payloads via a staging dir, aborting if the target exists.
export function packagePortable(root = process.cwd(), platform = process.platform, output, targetTriple = '') {
  if (targetTriple && platform !== 'linux') throw new Error('--target is only supported for Linux portable packages.');
  const cpu = platform === 'linux' ? linuxReleaseTarget(targetTriple) : null;
  const release = join(root, 'src-tauri', 'target', targetTriple, 'release');
  output ??= targetTriple
    ? join(root, 'release', 'portable', `ClipAnchor_Linux_${cpu.arch}`)
    : join(root, 'portable', 'ClipAnchor');
  const payload = platform === 'darwin' ? join(release, 'bundle', 'macos', 'ClipAnchor.app')
    : join(release, platform === 'win32' ? 'clipanchor.exe' : 'clipanchor');
  if (!existsSync(payload)) throw new Error(`Portable executable payload is missing: ${payload}`);
  if (lstatSync(output, { throwIfNoEntry: false })) throw new Error(`Portable output already exists; select a fresh output directory: ${output}`);
  if (cpu) {
    const stat = lstatSync(payload);
    if (!stat.isFile() || !(stat.mode & 0o100)) throw new Error(`Invalid portable executable: ${payload}`);
    readLinuxElf(payload, cpu);
  }
  const extras = cpu ? linuxExtras(release, cpu) : null;
  // 旧便携目录可能存有用户数据库，拒绝覆盖可以避免打包动作清空运行数据或混入旧文件。
  // Existing portable directories may hold user databases; refusing overwrite protects data and prevents stale payloads.
  mkdirSync(dirname(output), { recursive: true });
  const stage = mkdtempSync(join(dirname(output), '.portable-'));
  try {
    const executableName = platform === 'darwin' ? 'ClipAnchor.app' : platform === 'win32' ? 'clipanchor.exe' : 'clipanchor';
    cpSync(payload, join(stage, executableName), { recursive: platform === 'darwin', dereference: false });
    if (extras) {
      for (const { name, directory, link } of extras) {
        const dest = join(stage, name);
        if (directory) mkdirSync(dest);
        else if (link) symlinkSync(link, dest);
        else cpSync(join(release, name), dest);
      }
    } else {
      const library = platform === 'darwin' ? /\.dylib$/i : /\.dll$/i;
      for (const entry of readdirSync(release, { withFileTypes: true })) {
        if (entry.isFile() && library.test(entry.name)) cpSync(join(release, entry.name), join(stage, entry.name));
      }
      if (existsSync(join(release, 'resources'))) cpSync(join(release, 'resources'), join(stage, 'resources'), { recursive: true });
    }
    if (platform === 'win32') writeFileSync(join(stage, 'ClipAnchor.portable'), '');
    if (platform !== 'darwin') mkdirSync(join(stage, 'data'));
    renameSync(stage, output);
  } catch (error) {
    rmSync(stage, { recursive: true, force: true });
    throw error;
  }
  return output;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const { values, positionals } = parseArgs({
      options: { target: { type: 'string', multiple: true } },
      allowPositionals: true
    });
    if (positionals.length > 1 || (values.target && (values.target.length !== 1 || !values.target[0]))) {
      throw new Error('Usage: node scripts/package-portable.mjs [output] [--target <triple>]');
    }
    const destination = positionals[0] ? resolve(positionals[0]) : undefined;
    const output = packagePortable(resolveRepoRoot(), process.platform, destination, values.target?.[0]);
    console.log(`Portable package prepared under ${output}`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
