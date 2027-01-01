import { defineConfig } from '@playwright/test';

// Each test file starts its own devbridge on a temp data dir (see fixtures.ts).
export default defineConfig({
  testDir: './tests',
  timeout: 60_000,
  // E2E_WORKERS=N: spec files in parallel (the specs share the docker sshd containers, see scripts/check-all.sh)
  workers: Number(process.env.E2E_WORKERS ?? 1),
  // the second one makes a run that comes up short fail
  reporter: [['list'], ['./count-reporter.ts']],
  use: { browserName: 'chromium', viewport: { width: 1200, height: 780 }, locale: 'en-US' },
});
