// SPDX-License-Identifier: MIT OR Apache-2.0
// Accessibility audit with axe-core (dev-only tool, MPL-2.0, never shipped; see
// docs/decisions.md D8). Every tab is scanned against WCAG 2.0/2.1 A and AA.
import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const TABS = ['connect', 'chat', 'lists', 'calendar', 'album', 'vault', 'settings'];

test('every tab passes axe WCAG 2.1 AA with no violations', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByTestId('fingerprint')).toContainText('This device:');

  const report: string[] = [];
  for (const name of TABS) {
    await page.getByTestId(`tab-${name}`).click();
    await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible();
    const results = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze();
    for (const v of results.violations) {
      const nodes = v.nodes.map((n) => n.target.join(' ')).join('; ');
      report.push(`[${name}] ${v.id} (${v.impact ?? 'n/a'}): ${v.help} -> ${nodes}`);
    }
  }
  expect(report, report.join('\n')).toEqual([]);
});
