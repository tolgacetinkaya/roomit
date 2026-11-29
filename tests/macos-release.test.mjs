import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

test('stable Mac manifests require notarization and test manifests describe their signing mode', t => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'roomit-mac-manifest-'));
  t.after(() => fs.rmSync(directory, {recursive:true, force:true}));
  const version = '1.2.3';
  const archive = 'Roomit-1.2.3-macos-arm64.app.tar.gz';
  const files = [archive, 'Roomit-1.2.3-macos-arm64.dmg'].map(file => {
    fs.writeFileSync(path.join(directory, file), file);
    return {file, sha256:createHash('sha256').update(file).digest('hex')};
  });
  fs.writeFileSync(path.join(directory, archive + '.sig'), Buffer.from('fixture signature').toString('base64'));
  fs.writeFileSync(path.join(directory, 'READ-ME-FIRST.md'), 'Fixture');
  const record = appleSigning => fs.writeFileSync(path.join(directory, 'Roomit-build.json'),
    JSON.stringify({version, target:'aarch64-apple-darwin', appleSigning, files}));
  const generate = tag => spawnSync(process.execPath,
    [fileURLToPath(new URL('../scripts/macos-release-manifest.mjs', import.meta.url)), directory, tag], {encoding:'utf8'});
  const manifest = path.join(directory, 'latest-macos.json');
  record('ad-hoc; not notarized');
  assert.match(generate('v1.2.3').stderr, /stable Mac release requires a notarized package/);
  assert.equal(fs.existsSync(manifest), false);
  assert.equal(generate('v1.2.3-macos-test.1').status, 0);
  assert.match(JSON.parse(fs.readFileSync(manifest)).notes, /ad-hoc/);
  record('Developer ID; notarized and stapled');
  assert.equal(generate('v1.2.3').status, 0);
  assert.match(JSON.parse(fs.readFileSync(manifest)).notes, /notarized by Apple/);
});
