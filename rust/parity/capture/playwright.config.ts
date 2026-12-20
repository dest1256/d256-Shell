import { defineConfig } from '@playwright/test';

// Reference screenshots of the OLD UI (Stage 2 of REWRITE_TO_RUST.md).
// Run inside the dev container: bash rust/parity/run-reference.sh
export default defineConfig({
  testDir: '.',
  testMatch: /capture\.spec\.ts/,
  timeout: 420_000,
  workers: 1,
  reporter: [['list']],
  outputDir: '/tmp/parity-test-results',
  use: {
    browserName: 'chromium',
    viewport: { width: 1280, height: 800 },
    deviceScaleFactor: 1,
    locale: 'en-US',
    timezoneId: 'UTC',
    reducedMotion: 'reduce',
    colorScheme: 'dark',
    actionTimeout: 15_000, // a hung step must become a recorded failure, not a 7-minute test timeout
  },
});
