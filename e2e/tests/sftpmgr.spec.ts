import { test, expect, Page } from '@playwright/test';
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync, utimesSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
type XTerm = import('@xterm/xterm').Terminal;
import { acceptHostKey, addServer, connectFirst, createVault, PASS, removeOnServer, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

/** A fresh folder on this computer (the test and the program run on the same machine). */
function scratch(name: string): string {
  const d = join(tmpdir(), `d256shell-sm-${name}-${Date.now()}`);
  mkdirSync(d, { recursive: true });
  return d;
}

async function openManager(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'Mgr', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await page.getByTestId('sftp-open').click();
  await expect(page.getByTestId('tab-sftp1')).toBeVisible({ timeout: 20_000 });
  await expect(page.getByTestId('sftp-manager')).toBeVisible();
}

const pane = (page: Page, side: 'local' | 'remote') => page.getByTestId(`pane-${side}`);
const row = (page: Page, side: 'local' | 'remote', name: string) => pane(page, side).locator(`[data-testid="explorer-row"][data-name="${name}"]`);
async function goLocal(page: Page, dir: string) {
  const input = pane(page, 'local').getByTestId('path-input');
  await input.fill(dir);
  await input.press('Enter');
  await expect(input).toHaveValue(dir);
}
const jobs = (page: Page, state: string) => page.locator(`[data-testid="sm-job"][data-state="${state}"]`);

test('the SFTP manager: two panes with trees, the status log, the function keys and a selection summary', async ({ page }) => {
  await openManager(page);
  // the server is on the right: the home folder, the owner of every entry, the tree of folders
  await expect(pane(page, 'remote').getByTestId('path-input')).toHaveValue('/home/tester');
  await expect(row(page, 'remote', 'zone')).toBeVisible();
  await expect(row(page, 'remote', 'zone').locator('.c-owner')).toHaveText('root');
  await expect(pane(page, 'remote').getByTestId('tree-remote').locator('.tn', { hasText: 'home' }).first()).toBeVisible();
  await expect(pane(page, 'remote').getByTestId('tree-remote').locator('.tn.sel')).toContainText('tester'); // the tree follows the list
  // this computer on the left: no owner column (no names there), a tree starting at the root of the computer
  await expect(pane(page, 'local').getByTestId('tree-local')).toBeVisible();
  await expect(pane(page, 'local').locator('.c-owner')).toHaveCount(0);
  // the status log is impersonal: what happens, not who does it
  const log = page.getByTestId('sm-log');
  await expect(log).toContainText('SFTP session open');
  await expect(log).toContainText('The listing of “/home/tester” is complete');
  await expect(log).not.toContainText(/\bI\b/);
  // the function keys
  const keys = await page.getByTestId('sm-fkeys').locator('button').allTextContents();
  expect(keys).toEqual(['F3View', 'F4Edit', 'F5Copy', 'F6Move', 'F7New folder', 'F8Delete', 'F2Rename', 'F9Terminal', 'Alt+XClose tab']);
  // the selection summary under the list
  await row(page, 'remote', 'zone').click();
  await expect(pane(page, 'remote').getByTestId('explorer-status')).toContainText('folders: 1 of ');
  await page.screenshot({ path: 'screenshots/89-sftp-manager.png' });
  // clicking a folder of the tree opens it in the list
  await pane(page, 'remote').getByTestId('tree-remote').locator('.tn', { hasText: 'zone' }).first().click();
  await expect(pane(page, 'remote').getByTestId('path-input')).toHaveValue('/home/tester/zone');
  // Tab switches the active pane
  await expect(pane(page, 'remote')).toHaveClass(/active/);
  await row(page, 'remote', '..').click();
  await page.keyboard.press('Tab');
  await expect(pane(page, 'local')).toHaveClass(/active/);
});

test('F5 copies to the other pane both ways, F6 moves; the queue shows the jobs; a local delete goes to the trash', async ({ page }) => {
  await openManager(page);
  const tag = `t${Date.now()}`; // the home of the test server is shared and grows: names of their own, and a filter to find them
  await page.getByTestId('sm-filter').click();
  await pane(page, 'remote').getByTestId('filter-remote').fill(tag);
  const up = scratch('up');
  const down = scratch('down');
  writeFileSync(join(up, `up-${tag}.txt`), 'to the server');
  writeFileSync(join(up, `move-${tag}.txt`), 'moved');
  writeFileSync(join(up, `trash-${tag}.txt`), 'bye');
  await goLocal(page, up);
  await expect(row(page, 'local', `up-${tag}.txt`)).toBeVisible();

  // local -> server (F5)
  await row(page, 'local', `up-${tag}.txt`).click();
  await page.keyboard.press('F5');
  await page.getByTestId('sm-qtab-done').click();
  await expect(jobs(page, 'done')).toHaveCount(1, { timeout: 20_000 });
  await expect(row(page, 'remote', `up-${tag}.txt`)).toBeVisible({ timeout: 20_000 }); // the pane that received the file shows it
  await expect(page.getByTestId('sm-log')).toContainText(`Transfer finished: up-${tag}.txt`);
  await page.screenshot({ path: 'screenshots/90-sftp-queue.png' });

  // server -> this computer (F5 from the right pane), into the folder of the left pane
  await goLocal(page, down);
  await row(page, 'remote', `up-${tag}.txt`).click();
  await page.keyboard.press('F5');
  await expect.poll(() => existsSync(join(down, `up-${tag}.txt`)), { timeout: 20_000 }).toBe(true);
  expect(readFileSync(join(down, `up-${tag}.txt`), 'utf8')).toBe('to the server');

  // F6: copied, then the original is gone (a local original goes to the trash)
  await goLocal(page, up);
  await row(page, 'local', `move-${tag}.txt`).click();
  await page.keyboard.press('F6');
  await expect(page.getByRole('dialog').filter({ hasText: 'moved to the trash here' })).toBeVisible();
  await page.getByTestId('confirm-ok').click();
  await expect(row(page, 'remote', `move-${tag}.txt`)).toBeVisible({ timeout: 20_000 });
  await expect(row(page, 'local', `move-${tag}.txt`)).toHaveCount(0, { timeout: 20_000 });
  expect(existsSync(join(up, `move-${tag}.txt`))).toBe(false);

  // F6 from the server: the file arrives here, then it is deleted on the server
  await goLocal(page, down);
  await row(page, 'remote', `move-${tag}.txt`).click();
  await page.keyboard.press('F6');
  await page.getByTestId('confirm-ok').click();
  await expect.poll(() => existsSync(join(down, `move-${tag}.txt`)), { timeout: 20_000 }).toBe(true);
  await expect(row(page, 'remote', `move-${tag}.txt`)).toHaveCount(0, { timeout: 20_000 });

  // F8 on the left pane: to the trash, not for good
  await goLocal(page, up);
  await row(page, 'local', `trash-${tag}.txt`).click();
  await page.keyboard.press('F8');
  await expect(page.getByRole('dialog').filter({ hasText: 'Moved to the trash' })).toBeVisible();
  await page.getByTestId('confirm-ok').click();
  await expect(row(page, 'local', `trash-${tag}.txt`)).toHaveCount(0, { timeout: 10_000 });
  const trashed = join(process.env.XDG_DATA_HOME || join(homedir(), '.local/share'), `Trash/files/trash-${tag}.txt`);
  expect(existsSync(trashed)).toBe(true);
  // the server side of F8 deletes for good (after a question)
  await row(page, 'remote', `up-${tag}.txt`).click();
  await page.keyboard.press('F8');
  await expect(page.getByRole('dialog').filter({ hasText: 'Permanently deleted on the server' })).toBeVisible();
  await page.getByTestId('confirm-ok').click();
  await expect(row(page, 'remote', `up-${tag}.txt`)).toHaveCount(0, { timeout: 10_000 });
});

test('F7 makes a folder, F2 renames, Insert selects several, a name typed jumps to it, F4 opens the editor', async ({ page }) => {
  await openManager(page);
  const dir = scratch('keys');
  writeFileSync(join(dir, 'alpha.txt'), 'a');
  writeFileSync(join(dir, 'beta.txt'), 'b');
  writeFileSync(join(dir, 'gamma.txt'), 'g');
  await goLocal(page, dir);
  await row(page, 'local', 'alpha.txt').click();
  // type-ahead: "g" jumps to gamma
  await page.keyboard.type('g');
  await expect(pane(page, 'local').locator('.vrow.cursor')).toHaveAttribute('data-name', 'gamma.txt');
  // Insert marks and goes down
  await row(page, 'local', 'alpha.txt').click(); // selected
  await page.keyboard.press('Insert'); // alpha off, on to beta
  await page.keyboard.press('Insert'); // beta on
  await page.keyboard.press('Insert'); // gamma on
  await expect(pane(page, 'local').getByTestId('explorer-status')).toContainText('files: 2 of 3');
  // F7: a new folder
  await page.keyboard.press('F7');
  await page.getByTestId('prompt-input').fill('made-here');
  await page.getByTestId('prompt-ok').click();
  await expect(row(page, 'local', 'made-here')).toBeVisible();
  // F2: rename
  await row(page, 'local', 'beta.txt').click();
  await page.keyboard.press('F2');
  await page.getByTestId('prompt-input').fill('beta-renamed.txt');
  await page.getByTestId('prompt-ok').click();
  await expect(row(page, 'local', 'beta-renamed.txt')).toBeVisible();
  // F4: the editor opens next to the files, as a pane of the tab
  await row(page, 'local', 'gamma.txt').click();
  await page.keyboard.press('F4');
  await expect(page.getByTestId('script-editor')).toBeVisible();
  await expect(page.getByTestId('pane-files')).toBeVisible();
  await page.getByTestId('pane-files').click();
  await expect(pane(page, 'local')).toBeVisible();
  // the same on the server: a file opens in the remote editor
  await rpc(bridge.url, 'noop').catch(() => undefined);
  await row(page, 'remote', '.bashrc').click();
  await page.keyboard.press('Tab'); // the active pane is the right one: Tab goes to the left; click the row again to be sure
  await row(page, 'remote', '.bashrc').click();
  await page.keyboard.press('F3');
  await expect(page.getByTestId('editor')).toBeVisible({ timeout: 20_000 });
});

test('compare the folders, the quick filter, hide the log and the trees; the choice is remembered', async ({ page }) => {
  await openManager(page);
  const dir = scratch('cmp');
  writeFileSync(join(dir, 'only-here.txt'), 'x');
  writeFileSync(join(dir, '.bashrc'), 'a different size than the one on the server'); // a name that exists on the server
  const old = new Date(Date.now() - 86_400_000 * 30);
  utimesSync(join(dir, '.bashrc'), old, old);
  await goLocal(page, dir);
  // "/home/tester" has .bashrc, zone, .config ...: left has only-here.txt and its own .bashrc
  await page.getByTestId('sm-compare').click();
  await expect(row(page, 'local', 'only-here.txt')).toHaveClass(/mark-only/);
  await expect(row(page, 'local', '.bashrc')).toHaveClass(/mark-diff/);
  await expect(row(page, 'remote', '.bashrc')).toHaveClass(/mark-diff/);
  await expect(row(page, 'remote', 'zone')).toHaveClass(/mark-only/);
  await expect(page.getByTestId('sm-log')).toContainText('The folders are compared');
  await page.screenshot({ path: 'screenshots/91-sftp-compare.png' });
  await page.getByTestId('sm-compare').click();
  await expect(row(page, 'remote', 'zone')).not.toHaveClass(/mark-only/);

  // the quick filter: both panes have a field; the list keeps what matches
  await page.getByTestId('sm-filter').click();
  await pane(page, 'remote').getByTestId('filter-remote').fill('zon');
  await expect(row(page, 'remote', 'zone')).toBeVisible();
  await expect(row(page, 'remote', '.bashrc')).toHaveCount(0);
  await pane(page, 'remote').getByTestId('filter-remote').press('Escape');
  await expect(row(page, 'remote', '.bashrc')).toBeVisible();
  await page.getByTestId('sm-filter').click(); // off: the fields go away

  // the log and the trees can be hidden, and Settings has the same switches
  await page.getByTestId('sm-toggle-log').click();
  await page.getByTestId('sm-toggle-trees').click();
  await expect(page.getByTestId('sm-log')).toBeHidden();
  await expect(page.getByTestId('tree-local')).toBeHidden();
  await expect(page.getByTestId('tree-remote')).toBeHidden();
  await expect(row(page, 'remote', 'zone')).toBeVisible(); // the lists take the room
  await page.screenshot({ path: 'screenshots/92-sftp-hidden.png' });
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { sftp_log: boolean; sftp_trees: boolean }).sftp_log).toBe(false);
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByTestId('settings-tab-files').click();
  await expect(page.getByTestId('set-sftp-log')).not.toBeChecked();
  await expect(page.getByTestId('set-sftp-trees')).not.toBeChecked();
  await expect(page.getByTestId('set-sftp-keys')).toBeChecked();
  await page.getByTestId('set-sftp-keys').uncheck();
  await page.getByTestId('set-sftp-log').check();
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('sm-fkeys')).toBeHidden();
  await expect(page.getByTestId('sm-log')).toBeVisible();
  await expect(page.getByTestId('tree-local')).toBeHidden();
});

test('Settings has tabs; closing the manager tab keeps the SSH tab alive', async ({ page }) => {
  await openManager(page);
  await page.getByRole('button', { name: 'Settings' }).click();
  await expect(page.getByTestId('settings-dialog')).toBeVisible();
  const tabs = await page.getByTestId('settings-tabs').locator('button').allTextContents();
  expect(tabs).toEqual(['General', 'Appearance', 'Terminal', 'Files and SFTP', 'Task Manager', 'Security', 'About']);
  await expect(page.getByTestId('settings-panel-general')).toBeVisible();
  await expect(page.getByTestId('settings-panel-terminal')).toBeHidden();
  for (const id of ['appearance', 'terminal', 'files', 'monitor', 'security', 'about', 'general']) {
    await page.getByTestId(`settings-tab-${id}`).click();
    await expect(page.getByTestId(`settings-panel-${id}`)).toBeVisible();
  }
  await page.getByTestId('settings-tab-files').click();
  await page.screenshot({ path: 'screenshots/93-settings-tabs.png' });
  await page.getByTestId('settings-cancel').click();
  // the manager and the SSH tab are two tabs of one server; closing one does not touch the other
  await page.getByTestId('tab-close-sftp1').click();
  await page.getByTestId('confirm-ok').click();
  await expect(page.getByTestId('tab-sftp1')).toHaveCount(0);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await page.getByTestId('tab-s1').click();
  await expect(page.getByTestId('path-input')).toHaveValue('/home/tester');
  await page.getByTestId('tab-s1').click({ button: 'right' });
  await page.getByTestId('tabmenu-sftp').click();
  await expect(page.getByTestId('tab-sftp2')).toBeVisible({ timeout: 20_000 });
});

test('the server password stays encrypted: nowhere in the data folder in plain text, also after the manager worked', async ({ page }) => {
  await openManager(page);
  const dir = scratch('pw');
  const pname = `pw${Date.now()}.txt`;
  writeFileSync(join(dir, pname), 'x');
  await page.getByTestId('sm-filter').click();
  await pane(page, 'remote').getByTestId('filter-remote').fill(pname);
  await goLocal(page, dir);
  await row(page, 'local', pname).click();
  await page.keyboard.press('F5');
  await expect(row(page, 'remote', pname)).toBeVisible({ timeout: 20_000 });
  await removeOnServer(bridge.url, `/home/tester/${pname}`);
  const files: string[] = [];
  const walk = (d: string) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) {
        if (e.name !== 'webview') walk(p);
      } else files.push(p);
    }
  };
  walk(bridge.dataDir);
  expect(files.some((f) => f.endsWith('vault.bin'))).toBe(true); // the password lives here, encrypted
  for (const f of files) expect(readFileSync(f).includes(Buffer.from(PASS)), `${f} must not contain the password`).toBe(false);
});

test('SFTP only: its own section in the left rail, a connection without a terminal that opens the manager', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  // the SFTP section is the fifth icon of the rail; it starts empty
  await page.getByTestId('rail-sftp').click();
  await expect(page.getByTestId('section-sftp')).toBeVisible();
  await expect(page.getByTestId('sftp-list')).toContainText('No SFTP connections yet');
  await page.getByTestId('sftp-new').click();
  await expect(page.getByTestId('server-form')).toContainText('New SFTP connection');
  await expect(page.getByTestId('f-args')).toHaveCount(1); // only -J (a jump host) makes sense here: the manager honours it
  await expect(page.getByTestId('sftp-only-note')).toBeVisible();
  await page.getByTestId('f-name').fill('Files of the box');
  await page.getByTestId('f-host').fill('sshd-password');
  await page.getByTestId('f-user').fill('tester');
  await page.getByTestId('f-password').fill(PASS);
  await page.screenshot({ path: 'screenshots/94-sftp-only-form.png' });
  await page.getByTestId('form-save').click();
  await expect(page.getByTestId('sftp-item').filter({ hasText: 'Files of the box' })).toBeVisible();
  await page.screenshot({ path: 'screenshots/95-sftp-section.png' });
  // not among the sessions
  await page.getByTestId('rail-sessions').click();
  await expect(page.getByTestId('server-item')).toHaveCount(0);
  await expect(page.getByTestId('server-list')).toContainText('No sessions yet');
  expect(((await rpc(bridge.url, 'list_servers')) as { kind: string; name: string }[]).map((s) => `${s.name}:${s.kind}`)).toEqual(['Files of the box:sftp']);
  // opening it: the host key question, then the manager; no SSH tab, no terminal
  await page.getByTestId('rail-sftp').click();
  await page.getByTestId('sftp-item').first().dblclick();
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-sftp1')).toBeVisible({ timeout: 20_000 });
  await expect(page.getByTestId('pane-remote').getByTestId('path-input')).toHaveValue('/home/tester');
  await expect(page.getByTestId('tab-s1')).toHaveCount(0); // no SSH tab was opened
  await expect(page.getByTestId('terminal')).toHaveCount(0);
  // F9 on the server side explains instead of opening a terminal
  await page.getByTestId('pane-remote').locator('[data-testid="explorer-row"]').first().click();
  await page.keyboard.press('F9');
  await expect(page.getByText('This is an SFTP-only connection: it has no terminal.')).toBeVisible();
  // the "+" of the toolbar adds an SFTP connection while the SFTP section is open
  await page.getByTestId('tab-home').click();
  await expect(page.getByTestId('sftp-card')).toBeVisible(); // the SFTP section is still the open one
  if (!(await page.getByTestId('sidebar').isVisible())) await page.getByTestId('toggle-sidebar').click();
  await page.getByTestId('add').click();
  await expect(page.getByTestId('server-form')).toContainText('New SFTP connection');
  await page.getByTestId('form-cancel').click();
  // edit keeps the kind; the password stays encrypted in the vault
  await page.getByTestId('sftp-item').first().hover();
  await page.getByTestId('sftp-item').first().getByTestId('edit').click();
  await expect(page.getByTestId('server-form')).toContainText('Edit SFTP connection');
  await page.getByTestId('form-save').click();
  expect(((await rpc(bridge.url, 'list_servers')) as { kind: string }[])[0].kind).toBe('sftp');
});

function bundle(name: string): { parent: string; dir: string; name: string } {
  const parent = scratch(name);
  const folder = `bundle${Date.now()}`; // the home of the test server is shared: a name of its own
  const dir = join(parent, folder);
  mkdirSync(join(dir, 'sub'), { recursive: true });
  writeFileSync(join(dir, 'a.txt'), 'alpha');
  writeFileSync(join(dir, 'b.txt'), 'beta');
  writeFileSync(join(dir, 'sub', 'c.txt'), 'gamma');
  return { parent, dir, name: folder };
}

test('a folder goes as one tar.gz: compressed here, uploaded, unpacked by a command typed into the terminal of the server', async ({ page }) => {
  await openManager(page);
  const { parent, name: folder } = bundle('arch');
  await page.getByTestId('sm-filter').click();
  await pane(page, 'remote').getByTestId('filter-remote').fill(folder);
  await goLocal(page, parent);
  await row(page, 'local', folder).click();
  await page.keyboard.press('F5');
  // the offer: what is sent and how
  await expect(page.getByTestId('archive-dialog')).toBeVisible();
  await expect(page.getByTestId('archive-dialog')).toContainText('Folders: 2, files: 3.');
  await page.screenshot({ path: 'screenshots/100-archive-offer.png' });
  await page.getByTestId('archive-yes').click();
  // the archive is on the server: the command is shown and typed only after a click
  await expect(page.getByTestId('unpack-dialog')).toBeVisible({ timeout: 30_000 });
  const cmd = (await page.getByTestId('unpack-command').textContent()) ?? '';
  expect(cmd).toMatch(/^tar -xzf '\/home\/tester\/bundle\d+-\d{14}\.tar\.gz' -C '\/home\/tester' && rm -- '\/home\/tester\/bundle\d+-\d{14}\.tar\.gz'$/);
  await expect(row(page, 'remote', cmd.match(/bundle\d+-\d{14}\.tar\.gz/)![0])).toBeVisible();
  await page.screenshot({ path: 'screenshots/101-archive-unpack.png' });
  await page.getByTestId('unpack-go').click();
  // the SSH tab came to the front: the command ran in the user's own shell
  await expect(page.getByTestId('tab-s1')).toHaveAttribute('aria-selected', 'true');
  await expect
    .poll(
      () =>
        page.evaluate(() => {
          const e = document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm };
          const b = e.__term.buffer.active;
          let s = '';
          for (let i = 0; i < b.length; i++) s += b.getLine(i)?.translateToString(true) + '\n';
          return s;
        }),
      { timeout: 20_000 },
    )
    .toContain('tar -xzf');
  await page.getByTestId('tab-sftp1').click();
  await page.getByTestId('sm-refresh').click();
  await expect(row(page, 'remote', folder)).toBeVisible({ timeout: 20_000 });
  await expect(pane(page, 'remote').locator('[data-testid="explorer-row"][data-name$=".tar.gz"]')).toHaveCount(0, { timeout: 20_000 }); // the archive was removed by the command
  await row(page, 'remote', folder).dblclick();
  await pane(page, 'remote').getByTestId('filter-remote').fill('');
  await expect(row(page, 'remote', 'a.txt')).toBeVisible();
  await expect(row(page, 'remote', 'sub')).toBeVisible();
  await expect(page.getByTestId('sm-log')).toContainText('Compressed: 3 files');
  // nothing stays in the temporary folder of the program
  const staged = readdirSync(join(bridge.dataDir, 'staging')).filter((n) => n.startsWith('arch-'));
  expect(staged).toEqual([]);
  await removeOnServer(bridge.url, `/home/tester/${folder}`);
});

test('"one by one" with "do not offer again": the folder goes as before and the question is off', async ({ page }) => {
  await openManager(page);
  const { parent, name: folder } = bundle('plain');
  await page.getByTestId('sm-filter').click();
  await pane(page, 'remote').getByTestId('filter-remote').fill(folder);
  await goLocal(page, parent);
  await row(page, 'local', folder).click();
  await page.keyboard.press('F5');
  await page.getByTestId('archive-never').check();
  await page.getByTestId('archive-plain').click();
  await expect(row(page, 'remote', folder)).toBeVisible({ timeout: 20_000 });
  expect(((await rpc(bridge.url, 'get_settings')) as { compress_uploads: boolean }).compress_uploads).toBe(false);
  // a second folder: no question any more
  await row(page, 'local', folder).click();
  await page.keyboard.press('F5');
  await expect(page.getByTestId('conflict-dialog')).toBeVisible(); // it exists now: the usual question, not the archive one
  await expect(page.getByTestId('archive-dialog')).toHaveCount(0);
  await page.getByTestId('conflict-cancel').click();
  await removeOnServer(bridge.url, `/home/tester/${folder}`);
  // Settings can switch the offer on again
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByTestId('settings-tab-files').click();
  await expect(page.getByTestId('set-compress')).not.toBeChecked();
});

test('small selections and SFTP-only connections go as before: no archive question', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await page.getByTestId('rail-sftp').click();
  await page.getByTestId('sftp-new').click();
  await page.getByTestId('f-name').fill('Files only');
  await page.getByTestId('f-host').fill('sshd-password');
  await page.getByTestId('f-user').fill('tester');
  await page.getByTestId('f-password').fill(PASS);
  await page.getByTestId('form-save').click();
  await page.getByTestId('sftp-item').first().dblclick();
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-sftp1')).toBeVisible({ timeout: 20_000 });
  const { parent, name: folder } = bundle('sftponly');
  await goLocal(page, parent);
  await row(page, 'local', folder).click();
  await page.keyboard.press('F5'); // a folder, but there is no terminal of this server to unpack in
  await expect(page.getByTestId('archive-dialog')).toHaveCount(0);
  await expect(row(page, 'remote', folder)).toBeVisible({ timeout: 20_000 });
  await removeOnServer(bridge.url, `/home/tester/${folder}`);
});
