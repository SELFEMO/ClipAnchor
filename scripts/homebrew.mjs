import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { readCargoPackageVersion } from './app-version.mjs';

const targets = [
  { path: 'Casks/clipanchor.rb', template: 'cask', name: 'ClipAnchor_macOS_arm64.dmg' },
  { path: 'Formula/clipanchor.rb', template: 'formula', name: 'ClipAnchor_Linux_x64.deb' }
];
const downloadBase = 'https://github.com/SELFEMO/ClipAnchor/releases/download/';

function parseTag(tag) {
  const match = /^release-v(\d+\.\d+\.\d+)(-rebuild)?$/.exec(tag);
  if (!match) throw new Error('Expected release-vX.Y.Z with an optional -rebuild suffix.');
  const version = match[1];
  const rebuild = Boolean(match[2]);
  return { version, rebuild, order: [...version.split('.').map(Number), Number(rebuild)] };
}

export function selectRelease(release, cargoVersion, current) {
  const tag = release.tag_name;
  if (release.draft || release.prerelease || tag.startsWith('pre-release-v')) return null;
  const { version, rebuild, order } = parseTag(tag);
  if (version !== cargoVersion) throw new Error('Release tag does not match Cargo.toml.');

  const packages = [];
  for (const { path, template, name } of targets) {
    const asset = release.assets.find(item => item.name === name);
    if (!asset) continue;

    const recipe = current[path];
    let sameVersion = false;
    if (recipe !== undefined) {
      const url = recipe.match(/^  url "([^"]+)"$/m)?.[1];
      if (!url?.startsWith(downloadBase) || !url.endsWith('/' + name)) {
        throw new Error('Unexpected download URL in ' + path);
      }
      const previous = parseTag(url.slice(downloadBase.length, -name.length - 1)).order;
      const difference = order.findIndex((part, index) => part !== previous[index]);
      if (difference !== -1 && order[difference] < previous[difference]) continue;
      sameVersion = difference === -1;
    }
    const sha = asset.digest?.match(/^sha256:([a-f0-9]{64})$/i)?.[1].toLowerCase();
    if (asset.state !== 'uploaded' || !sha) throw new Error('Invalid asset or GitHub SHA-256 for ' + name);
    if (sameVersion && !recipe.includes('  sha256 "' + sha + '"')) {
      throw new Error('Asset changed under the same release tag: ' + name);
    }
    packages.push({ path, template, name, sha });
  }
  if (!packages.length) return null;
  const manifest = release.assets.find(asset => asset.name === 'SHA256SUMS');
  if (manifest && manifest.state !== 'uploaded') throw new Error('SHA256SUMS upload incomplete.');
  return { tag, version, rebuild, packages, manifestId: manifest?.id };
}

export function renderRecipes({ tag, version, rebuild, packages }, manifest) {
  const entries = manifest?.trim().split(/\r?\n/).map(line => line.trim().split(/\s+/));
  const recipes = {};
  for (const { path, template, name, sha } of packages) {
    if (entries) {
      const matches = entries.filter(([, file]) => file === name || file === '*' + name);
      if (matches.length !== 1 || matches[0].length !== 2 || matches[0][0].toLowerCase() !== sha) {
        throw new Error('Missing, duplicate or mismatched SHA256SUMS entry for ' + name);
      }
    }
    recipes[path] = readFileSync('.github/homebrew/' + template + '.rb.in', 'utf8')
      .replace('@URL@', downloadBase + tag + '/' + name)
      .replace('@SHA256@', sha)
      .replace('@VERSION@', rebuild && template === 'cask' ? version + ',1' : version)
      .replace('@REVISION@', rebuild ? '\n  revision 1' : '');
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
    const manifest = selected.manifestId === undefined ? undefined : execFileSync('gh', [
      'api', api + 'assets/' + selected.manifestId, '-H', 'Accept: application/octet-stream'
    ], { encoding: 'utf8' });
    const recipes = renderRecipes(selected, manifest);
    for (const [path, contents] of Object.entries(recipes)) {
      const file = join('tap', path);
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, contents);
    }
  } else {
    console.log('No eligible Homebrew packages to update.');
  }
}
