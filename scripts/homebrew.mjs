import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { readCargoPackageVersion } from './app-version.mjs';

const targets = [
  { path: 'Casks/clipanchor.rb', template: 'cask', name: 'ClipAnchor_macOS_#{arch}.dmg' },
  { path: 'Formula/clipanchor.rb', template: 'formula', name: 'ClipAnchor_Linux_x64.deb' }
];
const downloadBase = 'https://github.com/SELFEMO/ClipAnchor/releases/download/';

export function selectRelease(release, cargoVersion, current) {
  const tag = release.tag_name;
  if (release.draft || release.prerelease || tag.startsWith('pre-release-v')) return null;
  if (!/^release-v(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}$/.test(tag)) throw new Error('Expected release-vX.Y.Z.');
  if (tag !== 'release-v' + cargoVersion) throw new Error('Release tag does not match Cargo.toml.');

  const order = cargoVersion.split('.').map(Number);
  const packages = [];
  for (const { path, template, name } of targets) {
    const names = template === 'cask' ? ['arm64', 'x64'].map(arch => name.replace('#{arch}', arch)) : [name];
    const recipe = current[path];
    let pinned = [];
    if (recipe !== undefined) {
      const version = recipe.match(/^  version "(\d+\.\d+\.\d+)"$/m)?.[1];
      const url = recipe.match(/^  url "([^"]+)"$/m)?.[1];
      const base = downloadBase + 'release-v' + version + '/';
      if (!version || (url !== base + name && url !== base + names[0])) {
        throw new Error('Unexpected version or download URL in ' + path);
      }
      const previous = version.split('.').map(Number);
      const difference = order.findIndex((part, index) => part !== previous[index]);
      if (difference !== -1 && order[difference] < previous[difference]) continue;
      if (difference === -1) {
        // The first dual-arch sync must preserve the original ARM-only cask digest.
        pinned = url === base + names[0]
          ? [recipe.match(/^  sha256 "([a-f0-9]{64})"$/m)?.[1]]
          : [recipe.match(/^  sha256 arm:\s+"([a-f0-9]{64})",$/m)?.[1],
             recipe.match(/^\s+intel:\s+"([a-f0-9]{64})"$/m)?.[1]];
      }
    }

    const hashes = names.map((assetName, index) => {
      const matches = release.assets.filter(asset => asset.name === assetName);
      if (matches.length > 1) throw new Error('Duplicate release asset: ' + assetName);
      const asset = matches[0];
      if (!asset || asset.state !== 'uploaded') {
        console.log(assetName + (asset ? ' is not fully uploaded' : ' is missing') + '. Keeping ' + path);
        return null;
      }
      if (asset.browser_download_url !== downloadBase + tag + '/' + assetName) {
        throw new Error('Unexpected release URL for ' + assetName);
      }
      const sha = typeof asset.digest === 'string' && asset.digest.match(/^sha256:([a-fA-F0-9]{64})$/)?.[1].toLowerCase();
      if (!sha) throw new Error('Missing or invalid GitHub SHA-256 digest for ' + assetName);
      if (index < pinned.length && pinned[index] !== sha) {
        throw new Error('Asset changed under the same release tag: ' + assetName);
      }
      return sha;
    });
    if (hashes.every(Boolean)) packages.push({ path, template, name, hashes });
  }
  return packages.length ? { tag, version: cargoVersion, packages } : null;
}

export function renderRecipes({ tag, version, packages }) {
  const recipes = {};
  for (const { path, template, name, hashes } of packages) {
    const source = readFileSync('.github/homebrew/' + template + '.rb.in', 'utf8')
      .replace('@URL@', downloadBase + tag + '/' + name)
      .replace('@VERSION@', version);
    recipes[path] = template === 'cask'
      ? source.replace('@ARM_SHA256@', hashes[0]).replace('@INTEL_SHA256@', hashes[1])
      : source.replace('@SHA256@', hashes[0]);
  }
  return recipes;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const api = 'repos/' + process.env.GITHUB_REPOSITORY + '/releases/';
  const { RELEASE_ID, RELEASE_TAG } = process.env;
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
