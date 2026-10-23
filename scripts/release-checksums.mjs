import { createHash } from 'node:crypto';
import { closeSync, openSync, readSync, readdirSync, renameSync, writeFileSync } from 'node:fs';
import { extname, join } from 'node:path';

export function writeChecksumManifest(directory) {
  const extensions = new Set(['.exe', '.msi', '.dmg', '.deb', '.rpm']);
  const files = readdirSync(directory, { withFileTypes: true })
    .filter((entry) => entry.isFile() && extensions.has(extname(entry.name).toLowerCase()))
    .map((entry) => entry.name).sort();
  if (!files.length) throw new Error('Cannot publish checksums without installer packages.');
  const lines = files.map((name) => {
    if (/[\r\n]/.test(name)) throw new Error('Installer names must not contain line breaks.');
    const descriptor = openSync(join(directory, name), 'r');
    const hash = createHash('sha256');
    const buffer = Buffer.alloc(64 * 1024);
    try {
      let count;
      while ((count = readSync(descriptor, buffer, 0, buffer.length, null)) > 0) hash.update(buffer.subarray(0, count));
    } finally { closeSync(descriptor); }
    return `${hash.digest('hex')}  ${name}`;
  });
  // 完整清单原子替换，发布工具不会读取到只包含部分安装包的半写入文件。
  // Atomically replace the complete manifest so publishing tools never read a partially written package list.
  const target = join(directory, 'SHA256SUMS');
  writeFileSync(`${target}.tmp`, `${lines.join('\n')}\n`);
  renameSync(`${target}.tmp`, target);
  return target;
}
