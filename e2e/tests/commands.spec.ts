import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

// "Allow running commands on servers": the confirmation, and what the pages say when it is off.

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

async function start(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await rpc(bridge.url, 'set_settings', { sftp_engine: 'builtin', monitor_engine: 'builtin' });
  await page.reload();
  await addServer(page, { name: 'Quiet', host: 'sshd-password', password: PASS });
}

test('turned off only after a confirmation; every page that needs a command says so and leads to the setting', async ({ page }) => {
  await start(page);

  // the general settings: on by default, off only when confirmed
  await page.getByTestId('tab-home').click();
  await page.getByRole('button', { name: 'Settings' }).first().click();
  await page.getByTestId('settings-tab-security').click();
  const box = page.getByTestId('set-commands');
  await expect(box).toBeChecked();
  await box.click();
  await expect(page.getByText('The program will stop running commands on servers.', { exact: false })).toBeVisible();
  await page.screenshot({ path: 'screenshots/190-commands-confirm.png' });
  await page.getByRole('button', { name: 'Cancel' }).last().click();
  await expect(box).toBeChecked();
  await box.click();
  await page.getByRole('button', { name: 'Turn off' }).click();
  await expect(box).not.toBeChecked();
  await page.screenshot({ path: 'screenshots/191-commands-setting.png' });
  await page.getByTestId('settings-save').click();

  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('mon-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });

  // processes: they are listed, the reason and the button are above them
  await page.getByTestId('tk-tab-processes').click();
  await expect(page.getByTestId('tk-banner')).toContainText('Running commands on this server is turned off.', { timeout: 15_000 });
  await expect(page.getByTestId('tk-grid').locator('.tk-gr:not(.group)').first()).toBeVisible({ timeout: 15_000 });
  await expect(page.getByTestId('tk-end')).toBeDisabled();
  await page.screenshot({ path: 'screenshots/192-commands-off-processes.png' });
  for (const tab of ['svc', 'start']) {
    await page.getByTestId(`tk-tab-${tab}`).click();
    const note = page.getByTestId('commands-off').filter({ visible: true });
    await expect(note).toContainText('Running commands on this server is turned off.', { timeout: 15_000 });
    await expect(page.getByText('Reading…')).toHaveCount(0);
    await page.screenshot({ path: `screenshots/193-commands-off-${tab}.png` });
  }

  // SMART of a disk
  await page.getByTestId('tk-tab-perf').click();
  await page.locator('[data-testid^="md-item-disk-"]').first().click(); // whatever the disk of the machine is called
  await expect(page.getByTestId('md-disk-session-why')).toHaveText('Running commands on this server is turned off.', { timeout: 15_000 });
  await page.screenshot({ path: 'screenshots/194-commands-off-disk.png' });

  // the button opens the general settings; allowed again, the list of services comes back
  await page.getByTestId('tk-tab-svc').click();
  await page.getByTestId('commands-off-settings').filter({ visible: true }).click();
  await expect(page.getByTestId('settings-panel-security')).toBeVisible();
  await page.getByTestId('set-commands').check();
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('commands-off').filter({ visible: true })).toHaveCount(0, { timeout: 20_000 });
});

test('a server answers for itself: forbid, confirmed; the button then opens the server', async ({ page }) => {
  await start(page);
  const server = page.getByTestId('server-item').first();
  await server.hover();
  await server.getByTestId('edit').click();
  await page.getByTestId('srv-tab-settings').click();
  const own = page.getByTestId('ov-in-server_commands');
  await expect(own).toHaveValue('general');
  await own.selectOption('forbid');
  await page.getByRole('button', { name: 'Turn off' }).click();
  await expect(page.getByTestId('ov-server_commands')).toHaveAttribute('data-own', 'true');
  await page.screenshot({ path: 'screenshots/195-commands-server.png' });
  await page.getByRole('button', { name: 'Cancel' }).last().click();

  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('mon-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  await page.getByTestId('tk-tab-svc').click();
  await page.getByTestId('commands-off-settings').filter({ visible: true }).click();
  await expect(page.getByTestId('ov-in-server_commands')).toHaveValue('forbid');
});
