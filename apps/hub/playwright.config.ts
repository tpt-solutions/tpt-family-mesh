// SPDX-License-Identifier: MIT OR Apache-2.0
import { defineConfig, devices } from '@playwright/test';

// The E2E run starts a real tpt-cortex on 127.0.0.1:9911, serving the PWA build.
// Run with `npm run test:e2e`, which builds the PWA first.
const PORT = 9911;
// Test-only family key. It is not used anywhere else.
const TEST_FAMILY_KEY = 'ab'.repeat(32);

export default defineConfig({
  testDir: 'tests/e2e',
  timeout: 60_000,
  fullyParallel: false,
  workers: 1,
  reporter: [['list']],
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    trace: 'retain-on-failure',
  },
  projects: [
    {
      name: 'chromium',
      use: {
        ...devices['Desktop Chrome'],
        launchOptions: {
          // Show real host IPs in WebRTC candidates. Otherwise Chrome sends
          // mDNS names, which the headless test network may not resolve.
          args: ['--disable-features=WebRtcHideLocalIpsWithMdns'],
        },
      },
    },
  ],
  webServer: {
    command: `cargo run -q -p tpt-cortex -- --bind 127.0.0.1:${PORT} --static-dir apps/hub/dist --no-mdns`,
    cwd: '../..',
    url: `http://127.0.0.1:${PORT}/health`,
    reuseExistingServer: false,
    timeout: 300_000,
    env: { TPT_CORTEX_KEY: TEST_FAMILY_KEY },
  },
});
