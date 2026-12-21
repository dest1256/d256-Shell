import { test, expect, Page } from '@playwright/test';
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type XTerm = import('@xterm/xterm').Terminal;

const termBg = (page: Page) => page.evaluate(() => (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term.options.theme?.background);
const termFont = (page: Page) => page.evaluate(() => (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term.options.fontSize);

async function start(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
}

/** A folder "Production" holding the server (made through the API, like a user would by dragging). */
async function productionFolder(page: Page): Promise<{ folder: string; server: string }> {
  await addServer(page, { name: 'prod-1', host: 'sshd-password', password: PASS });
  const list = (await rpc(bridge.url, 'list_servers')) as { id: string; name: string }[];
  const server = list.find((s) => s.name === 'prod-1')!.id;
  const { id: folder } = (await rpc(bridge.url, 'folder_save', { name: 'Production' })) as { id: string };
  await rpc(bridge.url, 'folder_place', { keys: [`server:${server}`], folder });
  return { folder, server };
}

test('folder settings: a reddish scheme for “Production” reaches the terminal of its server, the server can override the font, and “reset” returns to the inherited value', async ({ page }) => {
  await start(page);
  const { folder } = await productionFolder(page);

  // the folder's own screen: nothing set, everything inherited from the general settings
  await page.getByTestId('rail-folders').click();
  const row = page.getByTestId('folder-row').filter({ hasText: 'Production' });
  await row.hover();
  await row.getByTestId('folder-settings').click();
  await expect(page.getByTestId('folder-settings-dialog')).toBeVisible();
  await expect(page.getByTestId('ov-src-scheme')).toContainText(/Inherited/);
  // the scheme of the folder
  await page.getByTestId('ov-in-scheme').selectOption('redalert');
  await expect(page.getByTestId('ov-scheme')).toHaveAttribute('data-own', 'true');
  await expect(page.getByTestId('ov-src-scheme')).toHaveText(/Set here/);
  // global-only keys are not offered
  await expect(page.getByTestId('ov-language')).toHaveCount(0);
  await expect(page.getByTestId('ov-ssh_path')).toHaveCount(0);
  await page.getByTestId('folder-settings-close').click();

  // the server of the folder: connects with the folder's scheme, the general settings are not touched
  await page.getByTestId('rail-sessions').click();
  await page.getByTestId('server-item').first().dblclick();
  await acceptHostKey(page);
  await expect(page.getByTestId('terminal')).toBeVisible();
  await expect.poll(() => termBg(page)).toBe('#2A0A0A');
  expect(((await rpc(bridge.url, 'get_settings')) as { scheme: string }).scheme).toBe('campbell');

  // the server's own screen shows "inherited from the folder"; its own font size wins over everything
  await page.getByTestId('tab-home').click();
  const srv = page.getByTestId('server-item').first();
  await srv.hover();
  await srv.getByTestId('edit').click();
  await page.getByTestId('srv-tab-settings').click();
  await expect(page.getByTestId('ov-src-scheme')).toContainText('Production');
  await page.getByTestId('ov-in-font_size').fill('20');
  await page.getByTestId('ov-in-font_size').dispatchEvent('change');
  await expect(page.getByTestId('ov-font_size')).toHaveAttribute('data-own', 'true');
  // the open terminal follows at once
  await expect.poll(() => termFont(page)).toBe(20);
  // reset: back to the inherited (general) value, the scheme override stays
  await page.getByTestId('ov-reset-font_size').click();
  await expect(page.getByTestId('ov-font_size')).toHaveAttribute('data-own', 'false');
  await expect.poll(() => termFont(page)).toBe(14);
  expect(await termBg(page)).toBe('#2A0A0A');
  await page.getByTestId('form-cancel').click();

  // the old version never sees the overrides: they are only in settings.v2.json
  const v2 = join(bridge.dataDir, 'settings.v2.json');
  expect(existsSync(v2)).toBe(true);
  expect(readFileSync(v2, 'utf8')).toContain('redalert');
  const legacy = join(bridge.dataDir, 'settings.json'); // (not even created: no general setting was changed)
  if (existsSync(legacy)) expect(readFileSync(legacy, 'utf8')).not.toContain('redalert');

  // deleting the folder removes its overrides
  await rpc(bridge.url, 'folder_delete', { id: folder });
  expect(readFileSync(v2, 'utf8')).not.toContain('redalert');
});

test('settings search finds a setting in any tab, edits it at once and resets it to the default; a section can be reset', async ({ page }) => {
  await start(page);
  await page.getByTestId('settings').click();
  await expect(page.getByTestId('settings-dialog')).toBeVisible();
  await page.getByTestId('settings-search').fill('scrollback');
  await expect(page.getByTestId('settings-results')).toBeVisible();
  await expect(page.getByTestId('settings-tabs')).toBeHidden();
  await expect(page.getByTestId('ov-scrollback')).toBeVisible();
  await page.getByTestId('ov-in-scrollback').fill('8000');
  await page.getByTestId('ov-in-scrollback').dispatchEvent('change');
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { scrollback: number }).scrollback).toBe(8000);
  await expect(page.getByTestId('ov-src-scrollback')).toHaveText(/Changed from the default/);
  await page.getByTestId('ov-reset-scrollback').click();
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { scrollback: number }).scrollback).toBe(5000);
  await page.getByTestId('settings-search').fill('zzzz-nothing');
  await expect(page.getByTestId('settings-search-empty')).toBeVisible();
  await page.getByTestId('settings-search').fill('');
  await expect(page.getByTestId('settings-tabs')).toBeVisible();

  // a search edit is not overwritten by the (old) values of the form when it is saved
  await page.getByTestId('settings-search').fill('font size');
  await page.getByTestId('ov-in-font_size').fill('18');
  await page.getByTestId('ov-in-font_size').dispatchEvent('change');
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { font_size: number }).font_size).toBe(18);
  await page.getByTestId('settings-search').fill('');
  await page.getByTestId('settings-save').click();
  expect(((await rpc(bridge.url, 'get_settings')) as { font_size: number }).font_size).toBe(18);

  // reset the Terminal section from its tab
  await page.getByTestId('settings').click();
  await page.getByTestId('settings-tab-terminal').click();
  await page.getByTestId('reset-section-terminal').click();
  await page.getByTestId('confirm-ok').click();
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { font_size: number }).font_size).toBe(14);
  await expect(page.getByTestId('settings-dialog')).toBeVisible(); // reopened with the new values
  await page.getByTestId('settings-cancel').click();
});

test('export and import: the preview lists the changes first, nothing is changed until “Apply”; a foreign file is refused', async ({ page }) => {
  await start(page);
  const { folder } = await productionFolder(page);
  await rpc(bridge.url, 'layer_set', { kind: 'folder', id: folder, key: 'scheme', value: 'redalert' });
  await rpc(bridge.url, 'set_settings', { scrollback: 9000 });

  // export into a folder (in the browser the "picker" is a text prompt)
  await page.getByTestId('settings').click();
  await page.getByTestId('settings-export').click();
  await page.getByTestId('prompt-input').fill(bridge.dataDir);
  await page.getByTestId('prompt-ok').click();
  const file = join(bridge.dataDir, 'd256-shell-settings.json');
  await expect.poll(() => existsSync(file)).toBe(true);
  const doc = JSON.parse(readFileSync(file, 'utf8'));
  expect(doc.format).toBe('d256-shell-settings');
  expect(doc.global.scrollback).toBe(9000);
  expect(doc.folders[folder].scheme).toBe('redalert');
  expect(JSON.stringify(doc)).not.toContain(PASS);

  // go back to the defaults, then import
  await rpc(bridge.url, 'layer_reset', { kind: 'folder', id: folder });
  await rpc(bridge.url, 'set_settings', { scrollback: 5000 });
  await page.getByTestId('settings-import').click();
  await page.getByTestId('prompt-input').fill(file);
  await page.getByTestId('prompt-ok').click();
  await expect(page.getByTestId('import-dialog')).toBeVisible();
  const changes = page.getByTestId('import-change');
  await expect(changes.filter({ hasText: 'scrollback' }).or(changes.filter({ hasText: /scrollback/i }))).toHaveCount(1);
  await expect(changes.filter({ hasText: 'Production' })).toHaveCount(1);
  // nothing has changed yet
  expect(((await rpc(bridge.url, 'get_settings')) as { scrollback: number }).scrollback).toBe(5000);
  await page.getByTestId('import-apply').click();
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { scrollback: number }).scrollback).toBe(9000);
  expect(readFileSync(join(bridge.dataDir, 'settings.v2.json'), 'utf8')).toContain('redalert');

  // a file that is not ours is refused with a message; an entry with a bad value is shown as skipped
  const bad = join(bridge.dataDir, 'bad.json');
  writeFileSync(bad, JSON.stringify({ hello: 1 }));
  await expect(page.getByTestId('settings-dialog')).toBeVisible(); // reopened after the import
  await page.getByTestId('settings-import').click();
  await page.getByTestId('prompt-input').fill(bad);
  await page.getByTestId('prompt-ok').click();
  await expect(page.getByTestId('import-dialog')).toHaveCount(0);
  const odd = join(bridge.dataDir, 'odd.json');
  writeFileSync(odd, JSON.stringify({ format: 'd256-shell-settings', schema_version: 1, global: { scrollback: 'many', nonsense: 1 }, folders: {}, hosts: {} }));
  await page.getByTestId('settings-import').click();
  await page.getByTestId('prompt-input').fill(odd);
  await page.getByTestId('prompt-ok').click();
  await expect(page.getByTestId('import-rejected').first()).toBeVisible();
  await page.getByTestId('import-cancel').click();
});
