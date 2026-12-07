// SPDX-License-Identifier: MIT OR Apache-2.0
// Renders public/icon.svg to the PNG sizes the web app manifest needs.
// Uses the Chromium that Playwright already installs, so no image library is added.
// Run: node scripts/make-icons.mjs
import { readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';

const svg = await readFile(new URL('../public/icon.svg', import.meta.url), 'utf8');
const inner = svg.replace(/^[\s\S]*?<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '');
const viewBox = /viewBox="([^"]+)"/.exec(svg)?.[1] ?? '0 0 512 512';
const vbWidth = Number(viewBox.split(/\s+/)[2]);

// "maskable" icons keep the glyph inside the central 80% safe zone.
const targets = [
  { file: 'icon-192.png', size: 192, scale: 1 },
  { file: 'icon-512.png', size: 512, scale: 1 },
  { file: 'icon-maskable-512.png', size: 512, scale: 0.8, background: '#1d4e89' },
];

const browser = await chromium.launch();
try {
  const page = await browser.newPage();
  for (const t of targets) {
    const bg = t.background ? `<rect width="100%" height="100%" fill="${t.background}"/>` : '';
    const pad = (1 - t.scale) / 2;
    const html = `<!doctype html><html><body style="margin:0;background:transparent">
      <svg xmlns="http://www.w3.org/2000/svg" width="${t.size}" height="${t.size}" viewBox="${viewBox}">
        ${bg}
        <g transform="translate(${pad * vbWidth} ${pad * vbWidth}) scale(${t.scale})">${inner}</g>
      </svg></body></html>`;
    await page.setViewportSize({ width: t.size, height: t.size });
    await page.setContent(html);
    const png = await page.screenshot({
      omitBackground: !t.background,
      clip: { x: 0, y: 0, width: t.size, height: t.size },
    });
    await writeFile(fileURLToPath(new URL(`../public/${t.file}`, import.meta.url)), png);
    console.log('wrote', t.file, png.length, 'bytes');
  }
} finally {
  await browser.close();
}
