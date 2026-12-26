import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { capture } from './capture.mjs';

test('tres PNG ciegos, recorte aislado y restauración reproducible', async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'visual-'));
  t.after(() => rm(root, { recursive: true }));

  async function run(name) {
    const dir = join(root, name);
    await capture(dir);
    const readManifest = () => readFile(join(dir, 'manifest.json'), 'utf8');
    const original = await readManifest();
    const { browser, playwright, frames } = JSON.parse(original);
    assert.match(browser, /^\d+\./);
    assert.equal(playwright, '1.56.1');
    assert.deepEqual(Object.keys(frames).sort(), ['before', 'corrected', 'seeded']);
    const files = ['A.png', 'B.png', 'C.png'];
    assert.deepEqual((await readdir(join(dir, 'blind'))).sort(), files);
    assert.deepEqual(Object.values(frames).map(f => f.file).sort(), files);
    for (const { file, sha256 } of Object.values(frames)) {
      const png = await readFile(join(dir, 'blind', file));
      assert.equal(png.subarray(0, 8).toString('hex'), '89504e470d0a1a0a');
      assert.equal(png.readUInt32BE(16), 480);
      assert.equal(png.readUInt32BE(20), 320);
      assert.equal(createHash('sha256').update(png).digest('hex'), sha256);
    }
    const ordered = [frames.before, frames.seeded, frames.corrected];
    assert.deepEqual(ordered.map(f => f.overflowPx), [0, 32, 0]);
    assert.notEqual(frames.before.sha256, frames.seeded.sha256);
    assert.equal(frames.before.sha256, frames.corrected.sha256);
    await assert.rejects(capture(dir), { code: 'EEXIST' });
    assert.equal(await readManifest(), original);
    return ordered.map(f => f.sha256);
  }
  assert.deepEqual(await run('one'), await run('two'));
});
