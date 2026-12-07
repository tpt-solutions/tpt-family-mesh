// SPDX-License-Identifier: MIT OR Apache-2.0
// Best-effort phone timing. Chromium's CPU throttling slows this page down by a
// fixed factor, which approximates a slower CPU. It is NOT a measurement on a
// phone. The numbers are recorded as EMULATED in docs/performance.md.
import { test, expect, type Browser, type Page } from '@playwright/test';

const PASS = 'marmalade-violin-quartz-harbour-ninety';
const SLOWDOWNS = [1, 4, 6];

async function openDevice(browser: Browser): Promise<Page> {
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto('/');
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');
  return page;
}

test.describe('vault key derivation under emulated slow CPUs', () => {
  for (const rate of SLOWDOWNS) {
    test(`derive time at ${rate}x CPU slowdown (emulated)`, async ({ browser }) => {
      test.setTimeout(180_000);
      const page = await openDevice(browser);
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Emulation.setCPUThrottlingRate', { rate });

      await page.getByTestId('tab-vault').click();
      await page.getByLabel('Passphrase', { exact: true }).fill(PASS);
      await page.getByLabel('Confirm passphrase').fill(PASS);
      await page.getByRole('button', { name: 'Create vault' }).click();
      await expect(page.getByRole('button', { name: 'Save entry' })).toBeVisible({
        timeout: 150_000,
      });

      const text = await page.getByTestId('vault-timing').innerText();
      const ms = Number(/(\d+) ms/.exec(text)?.[1]);
      console.log(`EMULATED argon2 derive at ${rate}x slowdown: ${ms} ms`);
      expect(ms).toBeGreaterThan(0);
      await page.context().close();
    });
  }
});
