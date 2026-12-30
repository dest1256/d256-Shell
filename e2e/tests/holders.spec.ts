import { test, expect, Page } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS } from '../helpers';

// "Who uses it" in the file panel of a session, against a real test server.

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const DIR = '/home/tester/d256-who';

async function connect(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'srv', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('terminal')).toBeVisible();
}

const screen = (page: Page) =>
  page.evaluate(() => {
    const b = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: { buffer: { active: { length: number; getLine: (i: number) => { translateToString: (trim: boolean) => string } | undefined } } } }).__term.buffer.active;
    return Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').join('\n');
  });

const entry = (page: Page, name: string) => page.getByTestId('explorer').locator(`[data-name="${name}"]`);

async function menu(page: Page, name: string, item: string) {
  await entry(page, name).click({ button: 'right' });
  await page.getByTestId(`ctx-${item}`).click();
}

test('who uses a folder of a server: the tab, another program, a confirmed end; why a delete is refused', async ({ page }) => {
  await connect(page);
  await page.getByTestId('terminal').click();
  await expect.poll(() => screen(page), { timeout: 15_000 }).toContain('$');
  // one process of its own session, detached from the tab; then the shell of the tab goes into the folder
  await page.keyboard.type(`rm -rf ${DIR} ${DIR}-ro; mkdir -p ${DIR}/inner ${DIR}-ro; : > ${DIR}/inner/log.txt; : > ${DIR}-ro/kept.txt; chmod 555 ${DIR}-ro\n`);
  await page.keyboard.type(`(setsid sleep 7790 < ${DIR}/inner/log.txt > /dev/null 2>&1 &)\n`);
  await page.keyboard.type(`cd ${DIR}/inner && echo ready-$((40+2))\n`);
  await expect.poll(() => screen(page), { timeout: 15_000 }).toContain('ready-42');

  const explorer = page.getByTestId('explorer');
  await explorer.click({ position: { x: 60, y: 200 } });
  await page.keyboard.press('F5');
  await menu(page, 'd256-who', 'Who uses it');
  const who = page.getByTestId('who');
  const rows = who.getByTestId('who-row');
  const sleeper = rows.filter({ hasText: 'sleep' });
  await expect(sleeper).toContainText(`${DIR}/inner/log.txt`, { timeout: 15_000 });
  await expect(sleeper.getByTestId('who-end')).toBeVisible();
  // the shell of this tab is named as such, and is closed with its tab rather than ended
  const shell = rows.filter({ has: page.getByTestId('who-own') });
  await expect(shell).toContainText('tab “srv”');
  await expect(shell).toContainText(`${DIR}/inner`);
  await expect(shell.getByTestId('who-close-tab')).toBeVisible();
  await expect(shell.getByTestId('who-end')).toHaveCount(0);
  await expect(who).toContainText('Without root only your processes are seen');
  await page.screenshot({ path: 'screenshots/151-who-uses.png' });

  await sleeper.getByTestId('who-end').click();
  await page.getByTestId('tk-confirm-ok').click();
  await expect(sleeper).toHaveCount(0, { timeout: 15_000 });

  // shown in the task manager, the process is selected there
  const pid = (await shell.locator('td').nth(1).textContent()) as string;
  await shell.getByTestId('who-show').click();
  await expect(who).toHaveCount(0);
  await expect(page.getByTestId('tk-tab-details')).toHaveClass(/on/);
  await expect(page.getByTestId('tk-grid').locator('.tk-gr.sel')).toContainText(pid, { timeout: 15_000 });
  await page.getByTestId('pane-term').click();

  // a delete that is refused says why
  await explorer.click({ position: { x: 60, y: 200 } });
  await entry(page, 'd256-who-ro').dblclick();
  await entry(page, 'kept.txt').click();
  await page.keyboard.press('Delete');
  await page.getByTestId('confirm-ok').click();
  await page.getByTestId('toast-action').click();
  await expect(page.getByTestId('who-failed')).toBeVisible();
  await expect(page.getByTestId('who-notes')).toContainText(`No right to change the folder ${DIR}-ro.`, { timeout: 15_000 });
  await expect(page.getByTestId('who-retry')).toBeVisible();
  await page.screenshot({ path: 'screenshots/152-who-refused.png' });
  await page.getByTestId('who-done').click();

  await page.getByTestId('terminal').click();
  await page.keyboard.type(`cd; chmod 755 ${DIR}-ro; rm -rf ${DIR} ${DIR}-ro\n`);
});

test('a failed upload offers "who uses it" and tells why the server refused', async ({ page }) => {
  await connect(page);
  await page.getByTestId('sftp-open').click();
  await expect(page.getByTestId('sftp-manager')).toBeVisible({ timeout: 20_000 });
  const local = join(tmpdir(), `d256shell-who-${Date.now()}`);
  mkdirSync(local, { recursive: true });
  writeFileSync(join(local, 'up.txt'), 'x');
  const go = async (side: 'local' | 'remote', dir: string) => {
    const input = page.getByTestId(`pane-${side}`).getByTestId('path-input');
    await input.fill(dir);
    await input.press('Enter');
    await expect(input).toHaveValue(dir);
  };
  await go('local', local);
  await go('remote', '/etc');
  await page.getByTestId('pane-local').locator('[data-testid="explorer-row"][data-name="up.txt"]').click();
  await page.keyboard.press('F5');
  await page.getByTestId('sm-qtab-failed').click();
  await expect(page.locator('[data-testid="sm-job"][data-state="error"]')).toBeVisible({ timeout: 20_000 });
  await page.getByTestId('xfer-who').click();
  await expect(page.getByTestId('who')).toContainText('/etc/up.txt');
  await expect(page.getByTestId('who-notes')).toContainText('No right to change the folder /etc.', { timeout: 15_000 });
});
