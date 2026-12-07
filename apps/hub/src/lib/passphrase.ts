// SPDX-License-Identifier: MIT OR Apache-2.0
// Passphrase strength for the vault (decision D15 and the vault review).
// Two checks must both pass: the zxcvbn estimator (MIT, loaded on first use so
// it stays out of the first paint) and the core checkPassphrase floor.

/** zxcvbn score (0-4) a vault passphrase must reach. 3 means roughly 10^8 offline guesses or more. */
export const MIN_VAULT_SCORE = 3;

export interface StrengthReport {
  score: number;
  /** True when the passphrase may be used to create a vault. */
  ok: boolean;
  /** zxcvbn feedback, then core warnings, in display order. */
  warnings: string[];
}

type Zxcvbn = typeof import('zxcvbn');
let estimator: Promise<Zxcvbn> | undefined;

function loadEstimator(): Promise<Zxcvbn> {
  estimator ??= import('zxcvbn').then((m) => (m as unknown as { default: Zxcvbn }).default);
  return estimator;
}

/**
 * Score a passphrase. `userInputs` are words the estimator should treat as
 * guessable, such as the device or family name. They are not secret.
 */
export async function estimatePassphrase(
  mesh: { checkPassphrase(passphrase: string): { strength: string; warnings: string[] } },
  passphrase: string,
  userInputs: string[] = [],
): Promise<StrengthReport> {
  if (passphrase.length === 0) return { score: 0, ok: false, warnings: [] };
  const zxcvbn = await loadEstimator();
  const result = zxcvbn(passphrase, userInputs);
  const core = mesh.checkPassphrase(passphrase);
  const warnings = [
    ...(result.feedback.warning ? [result.feedback.warning] : []),
    ...result.feedback.suggestions,
    ...core.warnings,
  ];
  const ok = result.score >= MIN_VAULT_SCORE && core.strength !== 'weak';
  return { score: result.score, ok, warnings: [...new Set(warnings)] };
}

export function scoreLabel(score: number): string {
  return ['very weak', 'weak', 'fair', 'good', 'strong'][score] ?? 'very weak';
}
