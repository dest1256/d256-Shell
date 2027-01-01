// The touch interface (Android) in a browser: the real core behind devbridge, `?mobile=1`, and a stand-in for what
// Android answers (`window.__d256Native`). What needs Android itself is checked on the emulator.
import { test, expect, Page } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, createVault, PASS, row } from '../helpers';

const PHONE = { width: 390, height: 844 };
const TABLET = { width: 1280, height: 800 };

let bridge: Bridge;
test.use({ viewport: PHONE, hasTouch: true });
test.beforeAll(() => mkdirSync('screenshots/mobile', { recursive: true }));
test.afterEach(async () => bridge?.stop());

async function start(page: Page) {
  bridge = await startBridge();
  // where the stand-in of the system chooser "saves": a folder of the bridge's throw-away data
  await page.addInitScript((dir) => {
    const w = window as unknown as { __calls: string[]; __usage: boolean; __d256Native: (m: string, a: Record<string, unknown>) => unknown };
    w.__calls = [];
    w.__usage = false;
    w.__d256Native = (method) => {
      w.__calls.push(method);
      if (method === 'pickFolder') return { dir };
      if (method === 'exportFiles') return { count: 1 };
      if (method === 'bioAvailable') return { available: false, enrolled: false };
      if (method === 'phoneStats') return { mem: { total: 8e9, available: 3e9 }, storage: { total: 128e9, free: 60e9 }, battery: { percent: 71, temperature: 31.5, charging: false }, net: { rx: 5e8, tx: 1e8 }, cores_mhz: [1800, 1800, 2400, 300], thermal: 0, uptime: 93784 };
      if (method === 'phoneApps') return w.__usage ? { access: true, days: 7, mobile: false, apps: [{ id: 'org.example.a', name: 'Example A', used_ms: 5_400_000, last_used: Date.now() - 3_600_000, size: 2e8, traffic: 3e7 }, { id: 'org.example.b', name: 'Example B' }] } : { access: false, days: 7 };
      return {};
    };
  }, bridge.dataDir);
  await page.goto(`${bridge.url}/?mobile=1`);
}

const shot = (page: Page, name: string) => page.screenshot({ path: `screenshots/mobile/${name}.png` });
const back = (page: Page) => page.evaluate(() => (window as unknown as { __d256Back: () => boolean }).__d256Back());

async function addServer(page: Page, name = 'Test-1') {
  await page.getByTestId('add').first().click();
  await page.getByTestId('add-server').click();
  await page.getByTestId('f-name').fill(name);
  await page.getByTestId('f-host').fill('sshd-password');
  await page.getByTestId('f-user').fill('tester');
  await page.getByTestId('f-password').fill(PASS);
  await page.getByTestId('form-save').click();
  await expect(page.getByTestId('server-item').filter({ hasText: name }).first()).toBeVisible();
}

/** The text of the terminal on the screen (drawn by WebGL: read from its buffer). */
const screen = (page: Page) =>
  expect.poll(
    () =>
      page.evaluate(() => {
        const e = document.querySelector('.m-session [data-testid="terminal"]') as unknown as { __term?: import('@xterm/xterm').Terminal } | null;
        const b = e?.__term?.buffer.active;
        if (!b) return '';
        return Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').join('\n');
      }),
    { timeout: 20_000 },
  );

test('phone: vault, server, terminal with the key row, files, task manager, Back', async ({ page }) => {
  await start(page);
  await shot(page, '01-setup');
  await expect.poll(() => page.evaluate(() => document.documentElement.dataset.secure)).toBe('1');
  await createVault(page);
  await expect.poll(() => page.evaluate(() => document.documentElement.dataset.secure)).toBe('0');
  await addServer(page);
  await shot(page, '02-servers');
  await page.getByTestId('server-item').first().click();
  await acceptHostKey(page);
  await screen(page).toContain('$');
  await page.keyboard.type('echo mob-$((6*7))\n');
  await screen(page).toContain('mob-42');
  // the key row: Ctrl + C ends a running command
  await page.keyboard.type('sleep 100\n');
  await page.getByTestId('key-Ctrl').click();
  await page.keyboard.type('c');
  await page.keyboard.type('echo after-$((1+1))\n');
  await screen(page).toContain('after-2');
  await shot(page, '03-terminal');

  await page.getByTestId('view-files').click();
  await expect(row(page, 'zone')).toBeVisible();
  await row(page, 'zone').click();
  await expect(page.getByTestId('path-input')).toHaveValue('/home/tester/zone');
  await shot(page, '04-files');
  await page.getByTestId('view-tasks').click();
  await expect(page.locator('.m-tasks')).toContainText(/CPU/i, { timeout: 20_000 });
  await shot(page, '05-tasks');

  // Back: from the session to the list (the session stays open), then nothing is left
  expect(await back(page)).toBe(true);
  await expect(page.getByTestId('server-list').first()).toBeVisible();
  expect(await back(page)).toBe(false);
  await page.getByTestId('server-item').first().click();
  await page.getByTestId('view-term').click();
  await screen(page).toContain('after-2');

  // turning the phone and a tablet keep the session and its text
  await page.setViewportSize({ width: PHONE.height, height: PHONE.width });
  await screen(page).toContain('after-2');
  await shot(page, '06-terminal-landscape');
  await page.setViewportSize(TABLET);
  await expect(page.getByTestId('m-list')).toBeVisible();
  await page.getByTestId('wide-term').click();
  await screen(page).toContain('after-2');
  await expect(page.locator('.m-session .m-files')).toBeVisible();
  await shot(page, '07-tablet');
  const calls = await page.evaluate(() => (window as unknown as { __calls: string[] }).__calls);
  expect(calls).toContain('keepAlive');
});

test('phone: settings, export and import, this phone', async ({ page }) => {
  await start(page);
  await createVault(page);
  await addServer(page);

  await page.getByTestId('settings').first().click();
  await shot(page, '08-settings');
  await page.getByTestId('set-export').click();
  await expect(page.getByTestId('ex-keys')).not.toBeChecked();
  await page.getByTestId('ex-pw1').fill('export-file-pw');
  await page.getByTestId('ex-pw2').fill('export-file-pw');
  await shot(page, '09-export');
  await page.getByTestId('ex-save').click();
  await expect(page.getByTestId('export-dialog')).toHaveCount(0);
  expect(await back(page)).toBe(true);
  await expect(page.getByTestId('settings-page')).toHaveCount(0);

  await page.getByTestId('this-phone').first().click();
  await expect(page.locator('body')).toContainText('71');
  await shot(page, '10-this-phone');
  await page.getByTestId('phone-tab-apps').click();
  await shot(page, '11-apps-no-access');
  await expect(page.getByRole('button', { name: 'Open the settings' })).toBeVisible();
  await page.getByRole('button', { name: 'Open the settings' }).click();
  await page.evaluate(() => ((window as unknown as { __usage: boolean }).__usage = true));
  // coming back from the settings of the system
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  await expect(page.locator('body')).toContainText('Example A', { timeout: 10_000 });
  await shot(page, '12-apps');
  expect(await back(page)).toBe(true);
});
