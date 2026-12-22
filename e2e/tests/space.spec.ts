import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

async function openServer(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'Space', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('mon-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
}

test('disk space: the disks of the server and of this computer, in the column and in the Monitor tab', async ({ page }) => {
  await openServer(page);
  await page.getByTestId('mon-col-toggle').click();
  const col = page.getByTestId('mon-col');
  await col.getByTestId('mon-col-pick').click();
  await col.getByTestId('mon-pick-space').check();
  await col.getByTestId('mon-col-pick').click();
  const root = col.getByTestId('mon-space').locator('[data-mount="/"]');
  await expect(root).toContainText(/\d+%/, { timeout: 15_000 });
  await expect(root).toContainText(/of .* free/);
  await page.screenshot({ path: 'screenshots/88-disk-space-column.png' });
  // the same on this computer
  await col.getByTestId('mon-col-target').selectOption('local');
  await col.getByTestId('mon-col-pick').click();
  await col.getByTestId('mon-pick-space').check();
  await col.getByTestId('mon-col-pick').click();
  await expect(col.getByTestId('mon-space').locator('[data-mount="/"]')).toContainText(/of .* free/, { timeout: 15_000 });
  // the Monitor tab
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor');
  await tab.getByTestId('md-item-space').click();
  await expect(tab.getByTestId('md-space').locator('[data-mount="/"]')).toContainText(/of .* free/);
  await page.screenshot({ path: 'screenshots/89-disk-space-tab.png' });
});

test('disk space: the colour changes at 80% and at 95%', async ({ page }) => {
  const disk = (mount: string, used: number) => ({ mount, total: 100 * 2 ** 30, used: used * 2 ** 30, free: (100 - used) * 2 ** 30 });
  await page.route('**/rpc', async (route) => {
    if (!route.request().postData()?.includes('"disk_space"')) return route.fallback();
    await route.fulfill({ json: { ok: true, result: { volumes: [disk('/', 79), disk('/data', 80), disk('/var', 95)] } } });
  });
  await openServer(page);
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor');
  await tab.getByTestId('md-item-space').click();
  const row = (m: string) => tab.locator(`[data-testid="space-row"][data-mount="${m}"]`);
  await expect(row('/')).not.toHaveClass(/warn|crit/);
  await expect(row('/data')).toHaveClass(/warn/);
  await expect(row('/var')).toHaveClass(/crit/);
  await page.screenshot({ path: 'screenshots/90-disk-space-levels.png' });
});

test('disk space: a server that cannot say has no such block and no error', async ({ page }) => {
  let asked = 0;
  await page.route('**/rpc', async (route) => {
    if (!route.request().postData()?.includes('"disk_space"')) return route.fallback();
    asked++;
    await route.fulfill({ json: { ok: true, result: { volumes: null } } });
  });
  await openServer(page);
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor');
  await expect(tab.getByTestId('md-item-mem')).toBeVisible();
  await expect.poll(() => asked).toBeGreaterThan(0);
  await expect(tab.getByTestId('md-item-space')).toBeHidden();
});
