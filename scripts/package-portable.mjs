import { cpSync, existsSync, lstatSync, mkdirSync, readdirSync, realpathSync, symlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { linuxReleaseTarget, readLinuxElf } from './toolchain.mjs';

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
  mkdirSync(output);
  const executableName = platform === 'darwin' ? 'ClipAnchor.app' : platform === 'win32' ? 'clipanchor.exe' : 'clipanchor';
  cpSync(payload, join(output, executableName), { recursive: platform === 'darwin', dereference: false });
  if (extras) {
    for (const { name, directory, link } of extras) {
      const dest = join(output, name);
      if (directory) mkdirSync(dest);
      else if (link) symlinkSync(link, dest);
      else cpSync(join(release, name), dest);
    }
  } else {
    const library = platform === 'darwin' ? /\.dylib$/i : /\.dll$/i;
    for (const entry of readdirSync(release, { withFileTypes: true })) {
      if (entry.isFile() && library.test(entry.name)) cpSync(join(release, entry.name), join(output, entry.name));
    }
    if (existsSync(join(release, 'resources'))) cpSync(join(release, 'resources'), join(output, 'resources'), { recursive: true });
  }
  if (platform === 'win32') writeFileSync(join(output, 'ClipAnchor.portable'), '');
  if (platform !== 'darwin') mkdirSync(join(output, 'data'));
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
    const output = packagePortable(process.cwd(), process.platform, destination, values.target?.[0]);
    console.log(`Portable package prepared under ${output}`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
