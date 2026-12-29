import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { readCargoPackageVersion } from './app-version.mjs';

const targets = [
  { path: 'Casks/clipanchor.rb', template: 'cask', name: 'ClipAnchor_macOS_#{arch}.dmg' },
  { path: 'Formula/clipanchor.rb', template: 'formula' }
];
const downloadBase = 'https://github.com/SELFEMO/ClipAnchor/releases/download/';
const linuxAssets = {
  intel: { name: 'ClipAnchor_Linux_x64.deb', cpu: 'x86_64' },
  arm: { name: 'ClipAnchor_Linux_arm64.deb', cpu: 'arm64' }
};
const formulaBlock = /^  on_(intel|arm) do\r?\n(.*?)^  end(?:\r?\n|$)/gms;

// 解析现有 Formula 的单架构或双架构锁定信息，用于在增量同步时保留另一架构的已发布摘要。
// Parse existing single- or dual-arch Linux Formula pins so partial syncs preserve the other architecture.
function linuxPins(recipe) {
  const pins = {};
  if (recipe === undefined) return pins;
  const blocks = [...recipe.matchAll(formulaBlock)].map(([, arch, body]) => [arch, body]);
  if (!blocks.length) {
    const cpu = recipe.match(/^  depends_on arch: :(\w+)$/m)?.[1];
    const arch = Object.keys(linuxAssets).find(key => linuxAssets[key].cpu === cpu);
    if (!arch) throw new Error('Unexpected Linux Formula architecture.');
    blocks.push([arch, recipe]);
  }
  if ((recipe.match(/^ +(?:url|version|sha256) /gm) || []).length !== 3 * blocks.length) {
    throw new Error('Unexpected Linux Formula download fields.');
  }
  for (const [arch, source] of blocks) {
    const version = source.match(/^ +version "(\d+\.\d+\.\d+)"$/m)?.[1];
    const url = source.match(/^ +url "([^"]+)"$/m)?.[1];
    const sha = source.match(/^ +sha256 "([a-f0-9]{64})"$/m)?.[1];
    if (pins[arch] || !version || !sha || url !== downloadBase + 'release-v' + version + '/' + linuxAssets[arch].name) {
      throw new Error('Unexpected Linux Formula version, URL or SHA-256 for ' + arch);
    }
    pins[arch] = { version, url, sha };
  }
  return pins;
}

function releaseDigest(release, assetName) {
  const matches = release.assets.filter(asset => asset.name === assetName);
  if (matches.length > 1) throw new Error('Duplicate release asset: ' + assetName);
  const asset = matches[0];
  if (!asset || asset.state !== 'uploaded') {
    console.log(assetName + (asset ? ' is not fully uploaded.' : ' is missing.'));
    return null;
  }
  if (asset.browser_download_url !== downloadBase + release.tag_name + '/' + assetName) {
    throw new Error('Unexpected release URL for ' + assetName);
  }
  const sha = typeof asset.digest === 'string' && asset.digest.match(/^sha256:([a-fA-F0-9]{64})$/)?.[1].toLowerCase();
  if (!sha) throw new Error('Missing or invalid GitHub SHA-256 digest for ' + assetName);
  return sha;
}

// 仅允许正式 release-vX.Y.Z 且版本单调递增的发行版更新配方，并禁止同一 tag 下替换已锁定资产摘要。
// Allow only stable, monotonically newer release-vX.Y.Z tags and reject digest changes under the same tag.
export function selectRelease(release, cargoVersion, current) {
  const tag = release.tag_name;
  if (release.draft || release.prerelease || tag.startsWith('pre-release-v')) return null;
  if (!/^release-v(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}$/.test(tag)) throw new Error('Expected release-vX.Y.Z.');
  if (tag !== 'release-v' + cargoVersion) throw new Error('Release tag does not match Cargo.toml.');

  const order = cargoVersion.split('.').map(BigInt);
  const isOlder = version => {
    const previous = version.split('.').map(BigInt);
    const difference = order.findIndex((part, index) => part !== previous[index]);
    return difference !== -1 && order[difference] < previous[difference];
  };
  const packages = [];
  for (const { path, template, name } of targets) {
    const recipe = current[path];
    if (template === 'formula') {
      const pins = linuxPins(recipe);
      let available = false;
      for (const [arch, asset] of Object.entries(linuxAssets)) {
        const sha = releaseDigest(release, asset.name);
        if (!sha) continue;
        const previous = pins[arch];
        if (previous && isOlder(previous.version)) continue;
        if (previous?.version === cargoVersion && previous.sha !== sha) {
          throw new Error('Asset changed under the same release tag: ' + asset.name);
        }
        pins[arch] = { version: cargoVersion, url: downloadBase + tag + '/' + asset.name, sha };
        available = true;
      }
      if (available) packages.push({ path, template, pins });
      continue;
    }

    const names = ['arm64', 'x64'].map(arch => name.replace('#{arch}', arch));
    const hashes = names.map(assetName => releaseDigest(release, assetName));
    if (recipe !== undefined) {
      const version = recipe.match(/^  version "(\d+\.\d+\.\d+)"$/m)?.[1];
      const url = recipe.match(/^  url "([^"]+)"$/m)?.[1];
      const base = downloadBase + 'release-v' + version + '/';
      if (!version || (url !== base + name && url !== base + names[0])) {
        throw new Error('Unexpected version or download URL in ' + path);
      }
      if (isOlder(version)) continue;
      if (version === cargoVersion) {
        // The first dual-arch sync must preserve the original ARM-only cask digest.
        const pinned = url === base + names[0]
          ? [recipe.match(/^  sha256 "([a-f0-9]{64})"$/m)?.[1]]
          : [recipe.match(/^  sha256 arm:\s+"([a-f0-9]{64})",$/m)?.[1],
             recipe.match(/^\s+intel:\s+"([a-f0-9]{64})"$/m)?.[1]];
        pinned.forEach((sha, index) => {
          if (hashes[index] && hashes[index] !== sha) {
            throw new Error('Asset changed under the same release tag: ' + names[index]);
          }
        });
      }
    }

    if (hashes.every(Boolean)) packages.push({ path, template, name, hashes });
  }
  return packages.length ? { tag, version: cargoVersion, packages } : null;
}

// 根据已就绪架构数量将模板渲染为双架构 Cask 及单/双架构 Linux Formula。
// Render templates into the dual-arch Cask and single- or dual-arch Linux Formula based on available assets.
export function renderRecipes({ tag, version, packages }) {
  const recipes = {};
  for (const { path, template, name, hashes, pins } of packages) {
    const source = readFileSync('.github/homebrew/' + template + '.rb.in', 'utf8');
    if (template === 'formula') {
      recipes[path] = source.replace(formulaBlock, (block, arch, body) => {
        const pin = pins[arch];
        if (!pin) return '';
        const spec = pins.intel && pins.arm
          ? block
          : body.replace(/^  /gm, '') + '  depends_on arch: :' + linuxAssets[arch].cpu + '\n';
        return spec.replace('@URL@', pin.url).replace('@VERSION@', pin.version).replace('@SHA256@', pin.sha);
      });
      continue;
    }
    recipes[path] = source
      .replace('@URL@', downloadBase + tag + '/' + name)
      .replace('@VERSION@', version)
      .replace('@ARM_SHA256@', hashes[0])
      .replace('@INTEL_SHA256@', hashes[1]);
  }
  return recipes;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const api = 'repos/' + process.env.GITHUB_REPOSITORY + '/releases/';
  const { RELEASE_ID, RELEASE_TAG } = process.env;
  if (!/^release-v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$/.test(RELEASE_TAG)) {
    throw new Error('Expected release-vX.Y.Z.');
  }
  const endpoint = RELEASE_ID || 'tags/' + encodeURIComponent(RELEASE_TAG);
  const release = JSON.parse(execFileSync('gh', ['api', api + endpoint], { encoding: 'utf8' }));
  if (release.tag_name !== RELEASE_TAG) throw new Error('Release tag changed since publication.');

  const current = {};
  for (const { path } of targets) {
    const file = join('tap', path);
    if (existsSync(file)) current[path] = readFileSync(file, 'utf8');
  }
  const selected = selectRelease(release, readCargoPackageVersion(RELEASE_ID ? '.' : 'release-source'), current);
  if (selected) {
    const recipes = renderRecipes(selected);
    for (const [path, contents] of Object.entries(recipes)) {
      const file = join('tap', path);
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, contents);
    }
  } else {
    console.log('No eligible Homebrew packages to update.');
  }
}
