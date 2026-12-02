import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const saved = async () => ((await rpc(bridge.url, 'get_settings')) as { saved_tabs: { kind: string; title: string; dir?: string; files?: unknown[]; active?: boolean }[]; restore_tabs: boolean }).saved_tabs;

async function setStart(page: Page, remember: boolean) {
  await page.getByTestId('settings').click();
  await expect(page.getByTestId('settings-dialog')).toBeVisible();
  await page.getByTestId(remember ? 'set-start-remember' : 'set-start-clean').check();
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
}

test('remembered tabs: written down while working, back after a restart, servers connect when opened', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'Mgr', host: 'sshd-password', password: PASS });
  await setStart(page, true);
  expect(((await rpc(bridge.url, 'get_settings')) as { restore_tabs: boolean }).restore_tabs).toBe(true);
  // a session in a folder with an open file, an SFTP manager, a note
  await page.getByTestId('tab-home').click();
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await page.locator('[data-testid="explorer-row"][data-name="zone"]').dblclick();
  await expect(page.getByTestId('path-input')).toHaveValue('/home/tester/zone');
  await page.locator('[data-testid="explorer-row"][data-name="file with spaces.txt"]').dblclick();
  await expect(page.getByTestId('editor')).toBeVisible({ timeout: 20_000 });
  await page.getByTestId('sftp-open').click();
  await expect(page.getByTestId('tab-sftp1')).toBeVisible({ timeout: 20_000 });
  await rpc(bridge.url, 'note_save', { title: 'Remember me', text: 'text of the note' });
  await page.getByTestId('rail-notes').click();
  await page.getByTestId('note-item').filter({ hasText: 'Remember me' }).dblclick();
  await expect(page.getByTestId('note-editor')).toBeVisible();
  await page.getByTestId('tab-s1').click(); // the active tab at the "close"
  // it is written down (debounced), with the folder, the open file and the active tab
  await expect.poll(async () => (await saved()).map((t) => t.kind).join(), { timeout: 15_000 }).toBe('ssh,sftp,note');
  const s = await saved();
  expect(s[0]).toMatchObject({ kind: 'ssh', title: 'Mgr', dir: '/home/tester/zone', active: true });
  expect(s[0].files).toEqual(['/home/tester/zone/file with spaces.txt']);
  // no password or secret in what is written
  expect(JSON.stringify(s)).not.toContain(PASS);

  // the program is started again (the vault stays unlocked in this test bridge)
  await page.reload();
  await expect(page.getByTestId('tab-home')).toBeVisible();
  // the active tab connected at once and is a real session again, in the folder, with the file open
  await expect(page.getByTestId('path-input')).toHaveValue('/home/tester/zone', { timeout: 30_000 });
  await expect(page.locator('[data-testid="pane-f:/home/tester/zone/file with spaces.txt"]')).toBeVisible({ timeout: 30_000 }); // the file is a pane again
  // the order is kept: the session, then the manager (grey: not opened yet), then the note
  const titles = await page.locator('[role="tab"] .tab-title').allTextContents();
  expect(titles).toEqual(['Home', 'Mgr', 'SFTP · Mgr', 'Remember me']);
  await expect(page.locator('[data-testid="lazy-tab"]')).toHaveCount(1);
  await page.screenshot({ path: 'screenshots/99-restored-tabs.png' });
  // the grey tab connects when it is opened
  await page.locator('[role="tab"]').filter({ hasText: 'SFTP · Mgr' }).click();
  await expect(page.getByTestId('sftp-manager')).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId('pane-remote').getByTestId('path-input')).toHaveValue('/home/tester');
  await expect(page.locator('[data-testid="lazy-tab"]')).toHaveCount(0);
  // the note came back with its text
  await page.locator('[role="tab"]').filter({ hasText: 'Remember me' }).click();
  await expect(page.locator('[data-testid="note-editor"] .cm-content')).toContainText('text of the note');
});

test('a clean slate: nothing is remembered, and what was written is forgotten', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'Clean', host: 'sshd-password', password: PASS });
  await setStart(page, true);
  await page.getByTestId('tab-home').click();
  await connectFirst(page);
  await acceptHostKey(page);
  await expect.poll(async () => (await saved()).length, { timeout: 15_000 }).toBe(1);
  await setStart(page, false);
  await expect.poll(async () => (await saved()).length, { timeout: 15_000 }).toBe(0);
  await page.reload();
  await expect(page.getByTestId('tab-home')).toBeVisible();
  await expect(page.locator('[role="tab"]')).toHaveCount(1); // only Home
  await expect(page.getByTestId('lazy-tab')).toHaveCount(0);
});

test('a placeholder tab whose connection was not made stays and can try again; a deleted server is skipped', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'Keep', host: 'sshd-password', password: PASS });
  await addServer(page, { name: 'Gone', host: 'sshd-password', password: PASS });
  await setStart(page, true);
  await page.getByTestId('tab-home').click();
  await page.getByTestId('server-item').filter({ hasText: 'Keep' }).dblclick();
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await page.getByTestId('tab-home').click();
  await page.getByTestId('server-item').filter({ hasText: 'Gone' }).dblclick();
  await expect(page.getByTestId('tab-s2')).toBeVisible();
  await page.getByTestId('tab-home').click();
  await expect.poll(async () => (await saved()).length, { timeout: 15_000 }).toBe(2);
  // the server "Gone" is deleted before the next start
  const list = (await rpc(bridge.url, 'list_servers')) as { id: string; name: string }[];
  await rpc(bridge.url, 'delete_server', { id: list.find((x) => x.name === 'Gone')!.id });
  await page.reload();
  await expect(page.getByTestId('tab-home')).toBeVisible();
  await expect.poll(async () => page.locator('[role="tab"] .tab-title').allTextContents()).toEqual(['Home', 'Keep']);
  // Home was the active tab: nothing connected yet; "Keep" is grey until it is opened, and "Connect now" works too
  await expect(page.getByTestId('lazy-tab')).toHaveCount(1);
  await page.locator('[role="tab"]').filter({ hasText: 'Keep' }).click();
  await expect(page.getByTestId('path-input')).toHaveValue('/home/tester', { timeout: 30_000 });
  await expect(page.getByTestId('lazy-tab')).toHaveCount(0);
});
