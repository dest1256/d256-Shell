import { defineConfig } from '@playwright/test';

// Old version (xterm.js) benchmark for the Rust rewrite: run from the old dev container, see rust/parity/README.md.
export default defineConfig({
  testDir: '.',
  timeout: 300_000,
  workers: 1,
  reporter: [['list']],
  use: { browserName: 'chromium', viewport: { width: 1200, height: 780 }, locale: 'en-US' },
});
