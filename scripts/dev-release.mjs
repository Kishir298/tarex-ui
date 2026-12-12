#!/usr/bin/env node
/**
 * Development Tarex release tool.
 *
 * A development release is deliberately separate from Stable Tarex:
 *
 * - the tag must start with `dev-`, so it can never be picked up by
 *   `/releases/latest/download/latest.json`;
 * - the release is always a prerelease and is never marked latest;
 * - an updater manifest (`latest.json`) is refused as an asset, so no install
 *   can ever be offered this build;
 * - nothing is created without `--confirm`; the default is a plan only.
 *
 * The token is read from `TAREX_DEV_GITHUB_TOKEN` or `GITHUB_TOKEN` and is
 * never printed.
 */
import {createHash} from 'node:crypto';
import {createReadStream} from 'node:fs';
import {stat} from 'node:fs/promises';
import {basename, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

export const DEV_REPO = 'Kishir298/tarex-ui';
export const DEV_API_BASE = 'https://api.github.com';
const DEV_TAG = /^dev-[a-z0-9][a-z0-9._-]*$/;

export function validateDevTag(tag) {
  if (typeof tag !== 'string' || tag.length === 0) throw new Error('a release tag is required');
  if (tag === 'latest' || tag.endsWith('/latest')) throw new Error('`latest` is reserved for Stable Tarex');
  if (!DEV_TAG.test(tag)) throw new Error(`tag "${tag}" must start with "dev-" (for example dev-2026-12-12)`);
  return tag;
}

export function isUpdaterManifest(path) {
  return basename(path).toLowerCase() === 'latest.json';
}

export function parseDevReleaseArgs(argv) {
  const options = {tag: null, notes: '', assets: [], repo: DEV_REPO, confirm: false, apiBase: DEV_API_BASE};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const [name, inline] = arg.includes('=') ? [arg.slice(0, arg.indexOf('=')), arg.slice(arg.indexOf('=') + 1)] : [arg, null];
    const take = () => inline ?? argv[++i];
    switch (name) {
      case '--tag': options.tag = take(); break;
      case '--notes': options.notes = take() ?? ''; break;
      case '--asset': options.assets.push(take()); break;
      case '--repo': options.repo = take(); break;
      case '--api-base': options.apiBase = take(); break;
      case '--confirm': options.confirm = true; break;
      default: throw new Error(`unknown argument: ${arg}`);
    }
  }
  options.repo = String(options.repo ?? '');
  if (!/^[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+$/.test(options.repo)) throw new Error('--repo must look like owner/name');
  return options;
}

/** Pure checks that must pass before any network call is made. */
export function assertDevReleasePlan(plan) {
  validateDevTag(plan.tag);
  if (!Array.isArray(plan.assets) || plan.assets.length === 0) throw new Error('at least one --asset is required');
  for (const asset of plan.assets) {
    if (isUpdaterManifest(asset.path)) throw new Error(`refusing to publish an updater manifest: ${asset.path}`);
    if (!asset.size || asset.size <= 0) throw new Error(`asset is empty: ${asset.path}`);
    if (!/^[0-9a-f]{64}$/.test(asset.sha256)) throw new Error(`asset has no sha256: ${asset.path}`);
  }
  return plan;
}

export async function sha256File(path) {
  const hash = createHash('sha256');
  await new Promise((resolvePromise, reject) => {
    const stream = createReadStream(path);
    stream.on('error', reject);
    stream.on('data', (chunk) => hash.update(chunk));
    stream.on('end', resolvePromise);
  });
  return hash.digest('hex');
}

export async function buildPlan(plan) {
  const assets = [];
  for (const input of plan.assets) {
    const path = resolve(input);
    if (isUpdaterManifest(path)) throw new Error(`refusing to publish an updater manifest: ${path}`);
    const info = await stat(path);
    if (!info.isFile()) throw new Error(`asset is not a file: ${path}`);
    assets.push({path, name: basename(path), size: info.size, sha256: await sha256File(path)});
  }
  return assertDevReleasePlan({...plan, assets});
}

export function verifyUploadedAssets(expected, uploaded) {
  if (expected.length !== uploaded.length) throw new Error(`expected ${expected.length} assets, GitHub reports ${uploaded.length}`);
  for (const asset of expected) {
    const match = uploaded.find((item) => item.name === asset.name);
    if (!match) throw new Error(`missing uploaded asset: ${asset.name}`);
    if (Number(match.size) !== asset.size) throw new Error(`size mismatch for ${asset.name}: local ${asset.size}, GitHub ${match.size}`);
  }
  return true;
}

async function github(apiBase, token, method, path, body, headers = {}) {
  const response = await fetch(`${apiBase}${path}`, {
    method,
    headers: {
      Accept: 'application/vnd.github+json',
      Authorization: `Bearer ${token}`,
      'X-GitHub-Api-Version': '2022-11-28',
      ...headers,
    },
    body,
  });
  if (!response.ok) {
    const text = await response.text();
    throw new Error(`GitHub ${method} ${path} failed: ${response.status} ${text.slice(0, 300)}`);
  }
  return response.status === 204 ? null : response.json();
}

export async function publishDevRelease(plan, token, log = () => {}) {
  const base = `/repos/${plan.repo}`;
  const release = await github(plan.apiBase, token, 'POST', `${base}/releases`, JSON.stringify({
    tag_name: plan.tag,
    name: `Development ${plan.tag}`,
    body: plan.notes || `Development Tarex build ${plan.tag}. Not for Stable Tarex installs.`,
    prerelease: true,
    draft: false,
    make_latest: 'false',
  }), {'Content-Type': 'application/json'});
  log(`created prerelease ${plan.tag}`);
  const uploaded = [];
  for (const asset of plan.assets) {
    const url = `https://uploads.github.com/repos/${plan.repo}/releases/${release.id}/assets?name=${encodeURIComponent(asset.name)}`;
    const response = await fetch(url, {
      method: 'POST',
      headers: {
        Accept: 'application/vnd.github+json',
        Authorization: `Bearer ${token}`,
        'X-GitHub-Api-Version': '2022-11-28',
        'Content-Type': 'application/octet-stream',
      },
      body: createReadStream(asset.path),
      duplex: 'half',
    });
    if (!response.ok) throw new Error(`upload of ${asset.name} failed: ${response.status}`);
    uploaded.push(await response.json());
    log(`uploaded ${asset.name}`);
  }
  verifyUploadedAssets(plan.assets, uploaded);
  log('verified uploaded asset names and sizes');
  return {id: release.id, tag: plan.tag};
}

export function describePlan(plan) {
  const lines = [
    `repository: ${plan.repo}`,
    `tag: ${plan.tag} (prerelease, never latest, never an updater channel)`,
    `mode: ${plan.confirm ? 'PUBLISH' : 'dry run (add --confirm to publish)'}`,
  ];
  for (const asset of plan.assets) lines.push(`asset: ${asset.name} ${asset.size}B sha256=${asset.sha256}`);
  return lines.join('\n');
}

async function main(argv) {
  const options = parseDevReleaseArgs(argv);
  if (!options.tag) throw new Error('--tag is required');
  const plan = await buildPlan(options);
  console.log(describePlan(plan));
  if (!plan.confirm) {
    console.log('\nDry run only. Nothing was created. Publishing needs --confirm and the maintainer\'s authorisation.');
    return;
  }
  const token = process.env.TAREX_DEV_GITHUB_TOKEN || process.env.GITHUB_TOKEN;
  if (!token) throw new Error('set TAREX_DEV_GITHUB_TOKEN (or GITHUB_TOKEN) to publish');
  const result = await publishDevRelease(plan, token, (line) => console.log(line));
  console.log(`published Development Tarex release ${result.tag}`);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(`dev-release: ${error.message}`);
    process.exitCode = 1;
  });
}
