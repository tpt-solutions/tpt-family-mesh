// SPDX-License-Identifier: MIT OR Apache-2.0
import { describe, expect, it } from 'vitest';
import { estimatePassphrase, MIN_VAULT_SCORE, scoreLabel } from '../../src/lib/passphrase';

/** Stands in for the wasm checkPassphrase floor, which is tested in the core crate. */
const coreStrong = { checkPassphrase: () => ({ strength: 'strong', warnings: [] }) };
const coreWeak = { checkPassphrase: () => ({ strength: 'weak', warnings: ['Too short.'] }) };

describe('vault passphrase strength', () => {
  it('rejects a common passphrase', async () => {
    const r = await estimatePassphrase(coreStrong, 'password123');
    expect(r.ok).toBe(false);
    expect(r.score).toBeLessThan(MIN_VAULT_SCORE);
  });

  it('accepts several unrelated words', async () => {
    const r = await estimatePassphrase(coreStrong, 'marmalade-violin-quartz-harbour-ninety');
    expect(r.ok).toBe(true);
    expect(r.score).toBeGreaterThanOrEqual(MIN_VAULT_SCORE);
  });

  it('treats user inputs such as the device name as guessable', async () => {
    const plain = await estimatePassphrase(coreStrong, 'tpt-family-mesh');
    const informed = await estimatePassphrase(coreStrong, 'tpt-family-mesh', ['tpt-family-mesh']);
    expect(plain.ok).toBe(true);
    expect(informed.ok).toBe(false);
    expect(informed.score).toBeLessThan(plain.score);
  });

  it('still refuses when the core floor says weak, even if the estimator is satisfied', async () => {
    const r = await estimatePassphrase(coreWeak, 'marmalade-violin-quartz-harbour-ninety');
    expect(r.ok).toBe(false);
    expect(r.warnings).toContain('Too short.');
  });

  it('refuses an empty passphrase without loading the estimator', async () => {
    expect((await estimatePassphrase(coreStrong, '')).ok).toBe(false);
  });

  it('labels scores for display', () => {
    expect(scoreLabel(0)).toBe('very weak');
    expect(scoreLabel(3)).toBe('good');
    expect(scoreLabel(9)).toBe('very weak');
  });
});
