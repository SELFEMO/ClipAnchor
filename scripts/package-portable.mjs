import { cpSync, existsSync, mkdirSync, readdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

export function packagePortable(root = process.cwd(), platform = process.platform, output = join(root, 'portable', 'ClipAnchor')) {
  const release = join(root, 'src-tauri', 'target', 'release');
  const payload = platform === 'darwin' ? join(release, 'bundle', 'macos', 'ClipAnchor.app')
    : join(release, platform === 'win32' ? 'clipanchor.exe' : 'clipanchor');
  if (!existsSync(payload)) throw new Error(`Portable executable payload is missing: ${payload}`);
  if (existsSync(output)) throw new Error(`Portable output already exists; select a fresh output directory: ${output}`);
  // 旧便携目录可能存有用户数据库，拒绝覆盖可以避免打包动作清空运行数据或混入旧文件。
  // Existing portable directories may hold user databases; refusing overwrite protects data and prevents stale payloads.
  mkdirSync(dirname(output), { recursive: true });
  mkdirSync(output);
  const executableName = platform === 'darwin' ? 'ClipAnchor.app' : platform === 'win32' ? 'clipanchor.exe' : 'clipanchor';
  cpSync(payload, join(output, executableName), { recursive: platform === 'darwin', dereference: false });
  for (const entry of readdirSync(release, { withFileTypes: true })) {
    if (entry.isFile() && /\.(dll|so(?:\..*)?|dylib)$/i.test(entry.name)) cpSync(join(release, entry.name), join(output, entry.name));
  }
  if (existsSync(join(release, 'resources'))) cpSync(join(release, 'resources'), join(output, 'resources'), { recursive: true });
  if (platform !== 'darwin') mkdirSync(join(output, 'data'));
  return output;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const output = packagePortable(process.cwd(), process.platform, process.argv[2] ? resolve(process.argv[2]) : undefined);
    console.log(`Portable package prepared under ${output}`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
