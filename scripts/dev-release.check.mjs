import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync, writeFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {
  buildPlan,
  isUpdaterManifest,
  parseDevReleaseArgs,
  validateDevTag,
  verifyUploadedAssets,
} from './dev-release.mjs';

test('development tags must be dev-prefixed and never latest', () => {
  assert.equal(validateDevTag('dev-2026-12-12'), 'dev-2026-12-12');
  assert.throws(() => validateDevTag('build-12-1'));
  assert.throws(() => validateDevTag('latest'));
  assert.throws(() => validateDevTag(''));
  assert.throws(() => validateDevTag(undefined));
});

test('the updater manifest can never be a development asset', () => {
  assert.equal(isUpdaterManifest('/tmp/LATEST.json'), true);
  assert.equal(isUpdaterManifest('/tmp/app.dmg'), false);
});

test('arguments parse with a dry run by default', () => {
  const options = parseDevReleaseArgs(['--tag', 'dev-1', '--asset', 'a.dmg', '--asset=b.zip']);
  assert.equal(options.tag, 'dev-1');
  assert.deepEqual(options.assets, ['a.dmg', 'b.zip']);
  assert.equal(options.confirm, false);
  assert.equal(options.repo, 'Kishir298/tarex-ui');
  assert.throws(() => parseDevReleaseArgs(['--bogus']));
  assert.throws(() => parseDevReleaseArgs(['--repo', 'not-a-repo']));
});

test('a plan needs files, checksums and refuses an updater manifest', async () => {
  const directory = mkdtempSync(join(tmpdir(), 'tarex-dev-release-'));
  try {
    const asset = join(directory, 'Tarex-UI-Development.zip');
    writeFileSync(asset, 'development build');
    const plan = await buildPlan({tag: 'dev-2026-12-12', notes: '', repo: 'Kishir298/tarex-ui', assets: [asset], confirm: false, apiBase: 'https://api.github.com'});
    assert.equal(plan.assets[0].name, 'Tarex-UI-Development.zip');
    assert.ok(plan.assets[0].size > 0);
    assert.match(plan.assets[0].sha256, /^[0-9a-f]{64}$/);

    const manifest = join(directory, 'latest.json');
    writeFileSync(manifest, '{}');
    await assert.rejects(() => buildPlan({tag: 'dev-1', assets: [manifest], repo: 'Kishir298/tarex-ui', confirm: false, apiBase: 'https://api.github.com'}));
    await assert.rejects(() => buildPlan({tag: 'build-1', assets: [asset], repo: 'Kishir298/tarex-ui', confirm: false, apiBase: 'https://api.github.com'}));
  } finally {
    rmSync(directory, {recursive: true, force: true});
  }
});

test('upload verification compares names and sizes', () => {
  const expected = [{name: 'a.zip', size: 3, sha256: 'a'.repeat(64)}];
  assert.equal(verifyUploadedAssets(expected, [{name: 'a.zip', size: 3}]), true);
  assert.throws(() => verifyUploadedAssets(expected, [{name: 'b.zip', size: 3}]));
  assert.throws(() => verifyUploadedAssets(expected, [{name: 'a.zip', size: 4}]));
  assert.throws(() => verifyUploadedAssets(expected, []));
});
