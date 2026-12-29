import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), '..');

// 以 src-tauri/Cargo.toml 作为应用版本唯一真源，并将其同步至 npm 清单与锁文件。
// Treat src-tauri/Cargo.toml as the single version source of truth and sync it to npm manifests.
export function readCargoPackageVersion(root = repoRoot) {
  const text = readFileSync(join(root, 'src-tauri', 'Cargo.toml'), 'utf8');
  let inPackage = false;
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (line.startsWith('[')) {
      inPackage = line === '[package]';
      continue;
    }
    if (!inPackage || !line.startsWith('version')) continue;
    const matched = line.match(/^version\s*=\s*"([^"]+)"/);
    if (matched) return matched[1];
  }
  throw new Error('Could not read [package].version from src-tauri/Cargo.toml.');
}

export function syncNpmPackageVersion(root = repoRoot) {
  const version = readCargoPackageVersion(root);
  const packagePath = join(root, 'package.json');
  const lockPath = join(root, 'package-lock.json');
  let changed = false;

  changed = writeNamedPackageVersion(packagePath, version, 1) || changed;
  changed = writeNamedPackageVersion(lockPath, version, 2) || changed;

  return { version, changed };
}

// 仅替换 clipanchor 包自身的 version 字段并校验匹配次数，避免误改锁文件中其他依赖的版本号。
// Replace only clipanchor's own version field with match-count validation so dependency versions stay intact.
function writeNamedPackageVersion(path, version, expected) {
  const original = readFileSync(path, 'utf8');
  let count = 0;
  const next = original.replace(/("name": "clipanchor",\s*"version": ")[^"]+"/g, (_, prefix) => {
    count++;
    return prefix + version + '"';
  });
  if (count !== expected) {
    throw new Error('Expected ' + expected + ' ClipAnchor version entries in ' + path + ', found ' + count + '.');
  }
  if (next === original) return false;
  writeFileSync(path, next);
  return true;
}

const invokedDirectly = Boolean(process.argv[1]) && import.meta.url === pathToFileURL(process.argv[1]).href;
if (invokedDirectly) {
  try {
    const result = syncNpmPackageVersion();
    if (result.changed) {
      console.log(`Synced npm package version to ${result.version} from Cargo.toml.`);
    }
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}
