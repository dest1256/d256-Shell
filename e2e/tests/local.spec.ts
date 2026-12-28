import { test, expect, Page } from '@playwright/test';
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { addServer, createVault, PASS, row } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type XTerm = import('@xterm/xterm').Terminal;
const buffer = (page: Page) =>
  page.evaluate(() => {
    const t = (document.querySelector('[data-testid="local-terminal"]') as unknown as { __term: XTerm }).__term;
    const b = t.buffer.active;
    const out: string[] = [];
    for (let i = 0; i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? '');
    return out.join('\n');
  });
const waitFor = (page: Page, text: string) => expect.poll(() => buffer(page), { timeout: 20_000 }).toContain(text);
const rpc = (page: Page, method: string, params: object = {}) =>
  page.evaluate(async ([m, p]) => (await (await fetch('/rpc', { method: 'POST', body: JSON.stringify({ method: m, params: p }) })).json()).result, [method, params] as [string, object]);

async function start(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
}

test('terminals: local shells are listed and open in a tab next to the SSH sessions', async ({ page }) => {
  await start(page);
  await page.getByTestId('rail-terminals').click();
  const items = page.getByTestId('profile-item');
  await expect(items.first()).toBeVisible();
  // the home page now shows the shells too, and only shells
  await expect(page.getByTestId('home-terminals')).toBeVisible();
  await expect(page.getByTestId('server-item')).toHaveCount(0);
  await items.first().dblclick(); // a double click opens
  await expect(page.getByTestId('tab-local1')).toBeVisible();
  await page.getByTestId('local-terminal').click();
  await page.keyboard.type('echo local-$((20+22))');
  await page.keyboard.press('Enter');
  await waitFor(page, 'local-42');
  await page.screenshot({ path: 'screenshots/71-local-terminal.png' });
  // a single click only selects; closing a running shell asks, like an SSH tab
  await page.getByTestId('tab-close-local1').click();
  await expect(page.getByTestId('confirm')).toBeVisible();
  await page.getByTestId('confirm-cancel').click();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
  await page.getByTestId('tab-close-local1').click();
  await page.getByTestId('confirm-ok').click();
  await expect(page.getByTestId('tab-local1')).toHaveCount(0);

  // an own profile from Settings-like dialog
  await page.getByTestId('profiles-edit').click();
  await page.getByTestId('prof-add').click();
  await page.getByTestId('prof-name-0').fill('My sh');
  await page.getByTestId('prof-prog-0').fill('/bin/sh');
  await page.getByTestId('prof-save').click();
  await expect(items.filter({ hasText: 'My sh' })).toBeVisible();
  await items.filter({ hasText: 'My sh' }).dblclick();
  await page.getByTestId('local-terminal').click();
  await page.keyboard.type('echo mine-$((1+1))');
  await page.keyboard.press('Enter');
  await waitFor(page, 'mine-2');
});

test('scripts: write one in the editor and run it; link a file (never copied), grey when missing', async ({ page }) => {
  await start(page);
  await page.getByTestId('rail-scripts').click();
  await expect(page.getByTestId('script-drop')).toBeVisible();
  await page.getByTestId('sc-new').click();
  await page.getByTestId('sc-new-name').fill('hello');
  await page.getByTestId('sc-new-ext').selectOption('.sh');
  await page.getByTestId('sc-new-ok').click();
  await expect(page.getByTestId('script-editor')).toBeVisible();
  await page.locator('[data-testid="script-editor"] .cm-content').click();
  await page.keyboard.type('echo from-script-$((1+2))');
  await page.keyboard.press('Control+s');
  await expect(page.getByTestId('sc-status')).toHaveText('Saved');
  // an own script is stored encrypted in the vault: no plain file, no plain text in vault.bin
  expect(existsSync(join(bridge.dataDir, 'scripts', 'hello.sh'))).toBe(false);
  expect(readFileSync(join(bridge.dataDir, 'vault.bin')).toString('latin1')).not.toContain('from-script');
  expect(((await rpc(page, 'script_read', { id: 'own:hello.sh' })) as { text: string }).text).toBe('echo from-script-$((1+2))');
  await page.getByTestId('sc-run').click();
  await waitFor(page, 'from-script-3');
  await page.screenshot({ path: 'screenshots/72-script-run.png' });
  await page.getByTestId('rail-scripts').click(); // back to the list (the side panel is hidden while a tab is busy)

  // a link: the file stays where it is
  const dir = join(tmpdir(), `d256shell-e2e-links-${Date.now()}`);
  mkdirSync(dir, { recursive: true });
  const file = join(dir, 'tool.sh');
  writeFileSync(file, 'echo linked\n');
  await page.getByTestId('sc-link').click();
  await page.getByTestId('prompt-input').fill(file);
  await page.getByTestId('prompt-ok').click();
  const item = page.getByTestId('script-item').filter({ hasText: 'tool.sh' });
  await expect(item).toBeVisible();
  await expect(item).toContainText('🔗');
  expect(existsSync(join(bridge.dataDir, 'scripts', 'tool.sh'))).toBe(false);
  await page.screenshot({ path: 'screenshots/73-scripts-list.png' });

  // missing: grey, with a reason; the entry stays
  renameSync(file, file + '.gone');
  await page.getByTestId('rail-sessions').click();
  await page.getByTestId('rail-scripts').click();
  await expect(page.getByTestId('script-item').filter({ hasText: 'tool.sh' })).toHaveAttribute('data-missing', '1');
  await expect(page.getByTestId('script-item').filter({ hasText: 'tool.sh' })).toContainText('file not found');

  // removing a link removes only the entry
  await page.getByTestId('script-item').filter({ hasText: 'tool.sh' }).hover();
  await page.getByTestId('script-item').filter({ hasText: 'tool.sh' }).getByTestId('script-delete').click();
  await expect(page.getByTestId('script-item').filter({ hasText: 'tool.sh' })).toHaveCount(0);
  expect(existsSync(file + '.gone')).toBe(true);
  // deleting an own script asks first and removes the file
  const own = page.getByTestId('script-item').filter({ hasText: 'hello.sh' });
  await own.hover();
  await own.getByTestId('script-delete').click();
  await page.getByTestId('confirm-ok').click();
  await expect(own).toHaveCount(0);
  expect(existsSync(join(bridge.dataDir, 'scripts', 'hello.sh'))).toBe(false);
});

test('notes: any title, saved by itself, encrypted in the vault', async ({ page }) => {
  await start(page);
  await page.getByTestId('rail-notes').click();
  await expect(page.getByTestId('note-list')).toContainText('No notes yet');
  await page.getByTestId('note-new').click();
  await page.getByTestId('note-title').fill('VPS passwords');
  await page.locator('[data-testid="note-editor"] .cm-content').click();
  await page.keyboard.type('root: very-secret-123');
  await expect(page.getByTestId('note-status')).toHaveText('Saved', { timeout: 10_000 });
  await page.screenshot({ path: 'screenshots/74-note.png' });
  await page.getByTestId('rail-notes').click();
  await expect(page.getByTestId('note-item').filter({ hasText: 'VPS passwords' })).toBeVisible();
  // encrypted at rest
  expect(readFileSync(join(bridge.dataDir, 'vault.bin')).toString('latin1')).not.toContain('very-secret-123');

  // lock and unlock: the note is still there
  await page.getByTestId('lock').click();
  await page.getByTestId('master').fill('e2e-master-pass');
  await page.getByTestId('unlock').click();
  await page.getByTestId('rail-notes').click();
  await page.getByTestId('note-item').filter({ hasText: 'VPS passwords' }).dblclick();
  await expect(page.locator('[data-testid="note-editor"] .cm-content')).toContainText('very-secret-123');

  // delete with confirmation
  await page.getByTestId('note-delete').click();
  await page.getByTestId('confirm-ok').click();
  await expect(page.getByTestId('note-item')).toHaveCount(0);
  expect(((await rpc(page, 'note_list')) as { notes: unknown[] }).notes).toHaveLength(0);
});

test('icons: a built-in glyph or your own image for a session; remembered', async ({ page }) => {
  await start(page);
  await addServer(page, { name: 'Iconic', host: 'sshd-password', password: PASS });
  const row = page.getByTestId('server-item').first();
  await row.hover();
  await row.getByTestId('server-icon').click();
  await page.getByTestId('icon-bolt').click();
  const icons = async () => Object.values(((await rpc(page, 'get_settings')) as { icons: Record<string, string> }).icons);
  await expect.poll(icons).toEqual(['bolt']);

  // an own image is copied into data/icons and shown as <img>
  const png = join(tmpdir(), `d256shell-e2e-icon-${Date.now()}.png`);
  writeFileSync(png, Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64'));
  await row.hover();
  await row.getByTestId('server-icon').click();
  await page.getByTestId('icon-file').click();
  await page.getByTestId('prompt-input').fill(png);
  await page.getByTestId('prompt-ok').click();
  await expect(page.locator('[data-testid="server-item"] img.custom-ico').first()).toBeVisible();
  await expect.poll(async () => (await icons())[0]).toMatch(/.png$/);
  const file = (await icons())[0];
  expect(file).toMatch(/\.png$/);
  expect(existsSync(join(bridge.dataDir, 'icons', file))).toBe(true);
  await page.screenshot({ path: 'screenshots/75-icons.png' });
  // back to the default
  await row.hover();
  await row.getByTestId('server-icon').click();
  await page.getByTestId('icon-reset').click();
  await expect.poll(async () => Object.keys(((await rpc(page, 'get_settings')) as { icons: object }).icons).length).toBe(0);
});

test('tabs on the left and the shell that opens at start', async ({ page }) => {
  await start(page);
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByTestId('set-tabs').selectOption('left');
  const startup = page.getByTestId('set-startup');
  const first = (await startup.locator('option').evaluateAll((os) => os.map((o) => (o as HTMLOptionElement).value))).find((v) => v.startsWith('auto:'));
  expect(first).toBeTruthy();
  await startup.selectOption(first!);
  await page.getByTestId('settings-save').click();
  // tabs moved to the left column
  await expect(page.getByTestId('open-tabs')).toBeVisible();
  await expect(page.getByTestId('vtab-home')).toBeVisible();
  await expect(page.locator('.titlebar .tabs')).toBeHidden();
  // the startup shell opens after a restart of the UI
  await page.reload();
  await expect(page.getByTestId('tab-local1')).toHaveCount(1);
  await expect(page.getByTestId('vtab-local1')).toBeVisible();
  await page.getByTestId('vtab-home').click();
  await expect(page.getByTestId('home')).toBeVisible();
  await page.screenshot({ path: 'screenshots/76-left-tabs.png' });
  await page.getByTestId('vtab-close-local1').click();
  await page.getByTestId('confirm-ok').click();
  await expect(page.getByTestId('vtab-local1')).toHaveCount(0);
});

test('local explorer: folders of this computer on the left of a local terminal, like the SFTP one', async ({ page }) => {
  await start(page);
  const dir = join(tmpdir(), `d256shell-e2e-lfs-${Date.now()}`);
  mkdirSync(join(dir, 'sub'), { recursive: true });
  writeFileSync(join(dir, 'a.txt'), 'first\n');
  writeFileSync(join(dir, '.hidden'), 'h');

  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  const ex = page.getByTestId('local-ex');
  await expect(ex).toBeVisible();
  // explorer on the left, terminal on the right
  const exBox = (await ex.boundingBox())!;
  const termBox = (await page.getByTestId('local-terminal').boundingBox())!;
  expect(exBox.x + exBox.width).toBeLessThanOrEqual(termBox.x + 1);
  // the SFTP-only actions are not offered
  await expect(ex.getByTestId('upload')).toHaveCount(0);
  await expect(ex.getByTestId('download')).toHaveCount(0);

  await ex.getByTestId('path-input').fill(dir);
  await ex.getByTestId('path-input').press('Enter');
  await expect(ex.getByTestId('path-input')).toHaveValue(dir);
  await expect(row(page, 'a.txt')).toBeVisible();
  await expect(row(page, 'sub')).toBeVisible();
  await expect(row(page, '.hidden')).toBeVisible(); // hidden files are shown (the toggle is on by default)

  // create, rename, copy, paste
  await ex.getByTestId('new-folder').click();
  await page.getByTestId('prompt-input').fill('made');
  await page.getByTestId('prompt-ok').click();
  await expect(row(page, 'made')).toBeVisible();
  expect(existsSync(join(dir, 'made'))).toBe(true);
  await row(page, 'a.txt').click();
  await page.keyboard.press('F2');
  await page.getByTestId('prompt-input').fill('b.txt');
  await page.getByTestId('prompt-ok').click();
  await expect(row(page, 'b.txt')).toBeVisible();
  expect(existsSync(join(dir, 'a.txt'))).toBe(false);
  await page.keyboard.press('Control+c');
  await page.keyboard.press('Control+v');
  await expect(row(page, 'b (copy).txt')).toBeVisible();
  expect(readFileSync(join(dir, 'b (copy).txt'), 'utf8')).toBe('first\n');

  // open a text file in the built-in editor, change it, save
  await row(page, 'b.txt').dblclick();
  // the file opens as a pane of the same tab (Terminal | b.txt), like in an SSH tab
  await expect(page.locator('[data-testid^="pane-f:"]')).toBeVisible();
  await expect(page.locator('[data-testid^="tab-localfile"]')).toHaveCount(0);
  await page.locator('[data-testid="script-editor"] .cm-content').click();
  await page.keyboard.press('Control+End');
  await page.keyboard.type('second');
  await page.keyboard.press('Control+s');
  await expect(page.getByTestId('sc-status')).toHaveText('Saved');
  expect(readFileSync(join(dir, 'b.txt'), 'utf8')).toBe('first\nsecond');
  await expect(page.getByTestId('sc-run')).toHaveCount(0);
  await page.screenshot({ path: 'screenshots/77-local-explorer-editor.png' });

  // back to the terminal tab: delete with confirmation, the folder goes up with ".."
  await page.getByTestId('pane-term').click();
  await row(page, 'made').click();
  await page.keyboard.press('Delete');
  await page.getByTestId('confirm-ok').click();
  await expect(row(page, 'made')).toHaveCount(0);
  expect(existsSync(join(dir, 'made'))).toBe(false);
  await row(page, 'sub').dblclick();
  await expect(ex.getByTestId('path-input')).toHaveValue(join(dir, 'sub'));
  await ex.getByTestId('up').click();
  await expect(ex.getByTestId('path-input')).toHaveValue(dir);
  await page.screenshot({ path: 'screenshots/78-local-explorer.png' });
});

test('scripts: a click runs the script or switches to its running tab; edit, run a copy, rename', async ({ page }) => {
  await start(page);
  await rpc(page, 'script_create', { name: 'svc.sh', text: 'echo running-here; sleep 60\n' });
  await page.getByTestId('rail-scripts').click();
  const item = page.getByTestId('script-item').filter({ hasText: 'svc.sh' });

  // rename: any name; the file name stays visible underneath
  await item.hover();
  await item.getByTestId('script-rename').click();
  await page.getByTestId('prompt-input').fill('My service');
  await page.getByTestId('prompt-ok').click();
  const named = page.getByTestId('script-item').filter({ hasText: 'My service' });
  await expect(named).toBeVisible();
  await expect(named).toContainText('svc.sh');
  await expect.poll(async () => ((await rpc(page, 'get_settings')) as { script_names: Record<string, string> }).script_names['own:svc.sh']).toBe('My service');

  // a single click only selects; a double click starts it
  await named.locator('.srv-name').click();
  await expect(named).toHaveClass(/selected/);
  await expect(page.locator('[data-testid^="tab-local"]')).toHaveCount(0);
  await named.locator('.srv-name').dblclick();
  await expect(page.getByTestId('tab-local1')).toContainText('My service');
  await expect.poll(() => page.evaluate(() => [...document.querySelectorAll('[data-testid="local-terminal"]')].map((e) => { const t = (e as unknown as { __term: XTerm }).__term.buffer.active; let s = ''; for (let i = 0; i < t.length; i++) s += t.getLine(i)?.translateToString(true) + '\n'; return s; }).join('|')), { timeout: 20_000 }).toContain('running-here');

  // a second start does NOT start another one: it switches to the running tab
  await page.getByTestId('tab-home').click();
  await page.getByTestId('script-item').filter({ hasText: 'My service' }).locator('.srv-name').dblclick();
  await expect(page.getByTestId('tab-local1')).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('[data-testid^="tab-local"]')).toHaveCount(1);

  // "run a copy" starts a second one
  await page.getByTestId('rail-scripts').click();
  const row2 = page.getByTestId('script-item').filter({ hasText: 'My service' });
  await row2.hover();
  await row2.getByTestId('script-run-copy').click();
  await expect(page.getByTestId('tab-local2')).toContainText('My service');

  // edit opens the editor and does not run anything
  await page.getByTestId('rail-scripts').click();
  await row2.hover();
  await row2.getByTestId('script-edit').click();
  await expect(page.getByTestId('script-editor')).toBeVisible();
  await expect(page.locator('[data-testid^="tab-local"]')).toHaveCount(2);
  await page.screenshot({ path: 'screenshots/79-script-run-edit.png' });
});

test('panel: a click on the active rail icon folds and unfolds the panel, another icon switches', async ({ page }) => {
  await start(page);
  const side = page.getByTestId('sidebar');
  await expect(side).toBeVisible();
  await page.getByTestId('rail-scripts').click(); // inactive: switches and shows
  await expect(page.getByTestId('section-scripts')).toBeVisible();
  await page.getByTestId('rail-scripts').click(); // active: folds
  await expect(side).toBeHidden();
  await page.getByTestId('rail-scripts').click(); // active again: unfolds
  await expect(side).toBeVisible();
  await page.getByTestId('rail-scripts').click();
  await expect(side).toBeHidden();
  await page.getByTestId('rail-notes').click(); // another icon: switches AND unfolds
  await expect(side).toBeVisible();
  await expect(page.getByTestId('section-notes')).toBeVisible();
});

test('scripts: choose the encoding when editing (reread, save as another one, BOM)', async ({ page }) => {
  await start(page);
  await rpc(page, 'script_create', { name: 'enc.bat', text: '' });
  await rpc(page, 'script_write', { id: 'own:enc.bat', text: '@echo Привет\n', eol: 'crlf', bom: false, encoding: 'windows-1251' });
  await page.getByTestId('rail-scripts').click();
  const item = page.getByTestId('script-item').filter({ hasText: 'enc.bat' });
  await item.hover();
  await item.getByTestId('script-edit').click();
  // detected automatically; the text is right; the encoding is shown on the button
  await expect(page.getByTestId('sc-enc')).toHaveText('windows-1251');
  await expect(page.getByTestId('sc-status')).toContainText('detected automatically');
  await expect(page.locator('[data-testid="script-editor"] .cm-content')).toContainText('Привет');
  // reread in a wrong encoding shows other letters, reread in the right one brings them back
  await page.getByTestId('sc-enc').click();
  await page.getByTestId('enc-select').selectOption('KOI8-R');
  await page.getByTestId('enc-reread').click();
  await expect(page.getByTestId('sc-enc')).toHaveText('KOI8-R');
  await expect(page.locator('[data-testid="script-editor"] .cm-content')).not.toContainText('Привет');
  await page.getByTestId('sc-enc').click();
  await page.getByTestId('enc-select').selectOption('windows-1251');
  await page.getByTestId('enc-reread').click();
  await expect(page.locator('[data-testid="script-editor"] .cm-content')).toContainText('Привет');
  // save as UTF-8 with a BOM: the stored bytes change, the text does not
  await page.getByTestId('sc-enc').click();
  await page.getByTestId('enc-select').selectOption('UTF-8');
  await page.getByTestId('enc-bom').check();
  await page.getByTestId('enc-save-as').click();
  await expect(page.getByTestId('sc-enc')).toHaveText('UTF-8');
  await page.locator('[data-testid="script-editor"] .cm-content').click();
  await page.keyboard.press('Control+s');
  await expect(page.getByTestId('sc-status')).toHaveText('Saved');
  const r = (await rpc(page, 'script_read', { id: 'own:enc.bat' })) as { encoding: string; bom: boolean; eol: string; text: string };
  expect(r).toMatchObject({ encoding: 'UTF-8', bom: true, eol: 'crlf', text: '@echo Привет\n' });
  await page.screenshot({ path: 'screenshots/80-script-encoding.png' });
});

test('the explorer of this computer has no owner column (no owner names there)', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  const ex = page.getByTestId('local-ex');
  await expect(ex.getByTestId('sort-name')).toBeVisible();
  await expect(ex.getByTestId('sort-owner')).toHaveCount(0);
  await expect(ex.locator('.c-owner')).toHaveCount(0);
});

test('the browser menu and the reload keys of the web view do not reload the window', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
  const r = await page.evaluate(() => {
    const fire = (sel: string) => !document.querySelector(sel)!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    const key = (k: string, ctrl = false) => !document.body.dispatchEvent(new KeyboardEvent('keydown', { key: k, ctrlKey: ctrl, bubbles: true, cancelable: true }));
    return { tab: fire('[data-testid="tab-local1"]'), bar: fire('[data-testid="titlebar"], .titlebar'), f5: key('F5'), ctrlR: key('r', true) };
  });
  expect(r).toEqual({ tab: true, bar: true, f5: true, ctrlR: true }); // true = the default (the reload menu) was cancelled
  // the right click on the tab opened its menu in the corner: closed, it would cover the buttons below
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('ctx-menu')).toHaveCount(0);
  // text fields keep the native menu (copy / paste)
  await page.getByTestId('rail-notes').click();
  const input = await page.evaluate(() => {
    const i = document.createElement('input');
    document.body.append(i);
    const cancelled = !i.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    i.remove();
    return cancelled;
  });
  expect(input).toBe(false);
  await expect(page.getByTestId('tab-local1')).toBeVisible(); // nothing was reloaded
});
