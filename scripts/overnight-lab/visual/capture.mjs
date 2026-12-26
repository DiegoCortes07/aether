import { createHash, randomInt } from 'node:crypto';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';

const playwright = createRequire(import.meta.url)('playwright/package.json').version;
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const settings = {
  viewport: { width: 480, height: 320 }, deviceScaleFactor: 1,
  locale: 'es-ES', timezoneId: 'UTC', colorScheme: 'light',
  reducedMotion: 'reduce', offline: true, serviceWorkers: 'block',
};
const fixture = `<!doctype html>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<style>
  body { margin: 0; background: white; }
  main {
    position: absolute; top: 60px; left: 80px;
    display: grid; grid-template-columns: repeat(3, 80px); gap: 40px;
    width: 320px; overflow: hidden;
  }
  i { width: 80px; height: 80px; border-radius: 50%; background: #164884; }
  .shift i:last-child { transform: translateX(32px); }
  .repair i:last-child { transform: none; }
</style>
<main><i></i><i></i><i></i><i></i><i></i><i></i></main>`;

async function render(page, state) {
  const overflowPx = await page.locator('main').evaluate((grid, state) => {
    grid.className = state;
    return grid.lastElementChild.getBoundingClientRect().right - grid.getBoundingClientRect().right;
  }, state);
  const png = await page.screenshot({ type: 'png', animations: 'disabled', scale: 'css' });
  return { png, overflowPx, sha256: sha256(png) };
}

export async function capture(dir) {
  if (playwright !== '1.56.1') throw new Error('Se requiere Playwright 1.56.1');
  await mkdir(dir);
  const browser = await chromium.launch({ headless: true, chromiumSandbox: true });
  try {
    const page = await browser.newPage(settings);
    await page.setContent(fixture);
    const before = await render(page, '');
    const seeded = await render(page, 'shift');
    const corrected = await render(page, 'shift repair');
    if (before.overflowPx !== 0 || seeded.overflowPx !== 32 || corrected.overflowPx !== 0 ||
        before.sha256 === seeded.sha256 || before.sha256 !== corrected.sha256) {
      throw new Error('Falló el control de geometría o de igualdad de capturas');
    }

    const frames = {};
    const pool = Object.entries({ before, seeded, corrected });
    await mkdir(join(dir, 'blind'));
    for (const file of ['A.png', 'B.png', 'C.png']) {
      const [[stage, { png, ...metrics }]] = pool.splice(randomInt(pool.length), 1);
      await writeFile(join(dir, 'blind', file), png, { flag: 'wx' });
      frames[stage] = { file, ...metrics };
    }
    const manifest = {
      sourceSha256: sha256(await readFile(new URL(import.meta.url))),
      node: process.version, platform: process.platform, arch: process.arch,
      playwright, browser: browser.version(), settings, frames,
    };
    await writeFile(join(dir, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n', { flag: 'wx' });
  } finally {
    await browser.close();
  }
}

if (process.argv[1] && relative(process.argv[1], fileURLToPath(import.meta.url)) === '') {
  if (process.argv.length !== 3) throw new Error('Uso: node capture.mjs <directorio-nuevo>');
  await capture(process.argv[2]);
}
