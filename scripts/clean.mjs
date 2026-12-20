import { randomUUID } from 'node:crypto';
import { lstat, readdir, realpath, rename, rm } from 'node:fs/promises';
import { join, relative } from 'node:path';

const root = await realpath(process.cwd());
const tauriTarget = join('src-tauri', 'target');
const targets = ['node_modules', tauriTarget];

function ignoreMissing(error) {
  if (error.code !== 'ENOENT') throw error;
}

async function assertUnredirected(path) {
  const resolved = await realpath(path).catch(ignoreMissing);
  if (resolved && relative(path, resolved)) throw new Error(`Path resolves to another location: ${path} → ${resolved}`);
}

async function migrateLegacyDevelopmentData(target) {
  const entries = await readdir(target, { withFileTypes: true }).catch(ignoreMissing);
  if (!entries) return;
  const profiles = ['debug', 'release'];
  const data = join(root, 'data');
  const buildRoots = [target, ...entries.filter((entry) => entry.isDirectory() && !profiles.includes(entry.name)).map((entry) => join(target, entry.name))];

  // 先移出旧的可执行文件同级数据，再删除构建目录；迁移报错时，上层会保留整个 target。
  // Move legacy sibling data before deleting build output; a migration error leaves the target directory in place.
  for (const buildRoot of buildRoots) {
    for (const profile of profiles) {
      const legacy = join(buildRoot, profile, 'data');
      const source = await lstat(legacy).catch(ignoreMissing);
      if (!source) continue;
      if (!source.isDirectory()) throw new Error(`Legacy development data is not a directory: ${legacy}`);
      await assertUnredirected(legacy);

      const existing = await lstat(data).catch(ignoreMissing);
      if (!existing) {
        await rename(legacy, data);
        console.log(`moved legacy development data from ${legacy} to ${data}`);
      } else {
        if (!existing.isDirectory()) throw new Error(`Repository data is not a directory: ${data}`);
        await assertUnredirected(data);
        const backup = join(data, `legacy-dev-${profile}-${randomUUID()}`);
        await rename(legacy, backup);
        console.warn(`repository data already exists at ${data}; kept legacy data from ${legacy} separately at ${backup}`);
      }
    }
  }
}

let failed = false;

for (const target of targets) {
  const path = join(root, target);
  try {
    await assertUnredirected(path);
    if (target === tauriTarget && (process.platform === 'win32' || process.platform === 'linux')) {
      await migrateLegacyDevelopmentData(path);
    }
    // 只删除可再生成的构建目录。package-lock.json 与 Cargo.lock 必须保留，
    // 否则重新安装或构建会解析出不同依赖并让 Git 工作区无故变脏。
    // Remove only regenerable build directories. Keep package-lock.json and Cargo.lock
    // so reinstalling or building cannot silently resolve a different dependency graph.
    await rm(path, { recursive: true, force: true, maxRetries: 5, retryDelay: 120 });
    console.log(`cleaned ${target}`);
  } catch (error) {
    failed = true;
    console.error(`failed to clean ${target}: ${error.message}`);
  }
}

console.log('preserved package-lock.json');
console.log('preserved src-tauri/Cargo.lock');
if (failed) process.exitCode = 1;
else console.log('clean finished');
