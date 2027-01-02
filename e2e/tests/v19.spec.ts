import { test, expect, Locator, Page } from '@playwright/test';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type XTerm = import('@xterm/xterm').Terminal;
const screen = (page: Page) =>
  page.evaluate(() =>
    [...document.querySelectorAll('[data-testid="local-terminal"]')]
      .map((e) => {
        const t = (e as unknown as { __term: XTerm }).__term.buffer.active;
        let s = '';
        for (let i = 0; i < t.length; i++) s += t.getLine(i)?.translateToString(true) + '\n';
        return s;
      })
      .join('|'),
  );

async function start(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
}

/** A mouse drag (the program uses pointer events): from the middle of `from` to the middle of `to`, resting over `via` on the way. */
/** The box of an element that may be redrawn at this moment. */
const boxOf = async (l: Locator) => {
  let b = null;
  await expect.poll(async () => ((b = await l.boundingBox()), b !== null)).toBe(true);
  return b as unknown as { x: number; y: number; width: number; height: number };
};

async function drag(page: Page, from: Locator, to: Locator, via?: Locator, bottom = false) {
  const a = await boxOf(from);
  await page.mouse.move(a.x + Math.min(40, a.width / 2), a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(a.x + 60, a.y + a.height / 2 + 12, { steps: 4 });
  if (via) {
    const v = await boxOf(via);
    await page.mouse.move(v.x + v.width / 2, v.y + v.height / 2, { steps: 6 });
    await page.waitForTimeout(800); // the section opens when something rests over its button
  }
  const b2 = await boxOf(to);
  await page.mouse.move(b2.x + Math.min(60, b2.width / 2), bottom ? b2.y + b2.height - 8 : b2.y + b2.height / 2, { steps: 8 });
  await page.mouse.up();
}

const folders = async () => (await rpc(bridge.url, 'folders_get')) as { folders: { id: string; name: string; parent: string | null }[]; placement: Record<string, string> };

test('folders: anything goes in (a server, a script, a note), by the folder button or by dragging; they nest, survive a restart, open on a double click', async ({ page }) => {
  await start(page);
  await addServer(page, { name: 'Songs-srv', host: 'sshd-password', password: PASS });
  await rpc(bridge.url, 'note_save', { title: 'Lyrics', text: 'la la' });
  await rpc(bridge.url, 'script_create', { name: 'play.sh', text: 'echo playing; sleep 60\n' });

  // an empty section explains itself; a folder is made with a name
  await page.getByTestId('rail-folders').click();
  await expect(page.getByTestId('folders-empty')).toBeVisible();
  await page.getByTestId('folder-new').click();
  await page.getByTestId('prompt-input').fill('Songs');
  await page.getByTestId('prompt-ok').click();
  await expect(page.getByTestId('folder-row').filter({ hasText: 'Songs' })).toBeVisible();

  // the folder button of a server
  await page.getByTestId('rail-sessions').click();
  const srv = page.getByTestId('server-item').filter({ hasText: 'Songs-srv' });
  await srv.hover();
  await srv.getByTestId('in-folder').click();
  await expect(page.getByTestId('folder-pick-dialog')).toBeVisible();
  await page.getByTestId('folder-pick').selectOption({ label: 'Songs' });
  await page.getByTestId('folder-pick-ok').click();
  await expect.poll(async () => Object.keys((await folders()).placement)).toHaveLength(1);

  // dragging a note: rests over the Folders button (it opens), then onto the folder
  await page.getByTestId('rail-notes').click();
  await drag(page, page.getByTestId('note-item').filter({ hasText: 'Lyrics' }), page.getByTestId('folder-row').filter({ hasText: 'Songs' }), page.getByTestId('rail-folders'));
  await expect.poll(async () => Object.keys((await folders()).placement).sort().map((k) => k.split(':')[0]).join()).toBe('note,server');

  // and a script, from the Scripts section
  await page.getByTestId('rail-scripts').click();
  await drag(page, page.getByTestId('script-item').filter({ hasText: 'play.sh' }), page.getByTestId('folder-row').filter({ hasText: 'Songs' }), page.getByTestId('rail-folders'));
  await expect.poll(async () => Object.keys((await folders()).placement).length).toBe(3);

  // the folder holds all three, side by side; a subfolder inside
  const songs = page.getByTestId('folder-row').filter({ hasText: 'Songs' });
  await expect(page.getByTestId('folder-item')).toHaveCount(3);
  await songs.hover();
  await songs.getByTestId('folder-new-sub').click();
  await page.getByTestId('prompt-input').fill('Live');
  await page.getByTestId('prompt-ok').click();
  await expect(page.getByTestId('folder-row').filter({ hasText: 'Live' })).toBeVisible();
  const live = page.getByTestId('folder-row').filter({ hasText: 'Live' });
  // the note goes into the subfolder by dragging it onto that folder
  await drag(page, page.getByTestId('folder-item').filter({ hasText: 'Lyrics' }), live);
  await expect.poll(async () => { const g = await folders(); const l = g.folders.find((f) => f.name === 'Live')!; return g.placement[Object.keys(g.placement).find((k) => k.startsWith('note:'))!] === l.id; }).toBe(true);
  await page.screenshot({ path: 'screenshots/104-folders.png' });
  // the structure is in the vault: it is still there after a restart
  await page.reload();
  await page.getByTestId('rail-folders').click();
  await expect(page.getByTestId('folder-row').filter({ hasText: 'Songs' })).toBeVisible();
  const g = await folders();
  expect(g.folders.map((f) => f.name).sort()).toEqual(['Live', 'Songs']);
  expect(g.folders.find((f) => f.name === 'Live')!.parent).toBe(g.folders.find((f) => f.name === 'Songs')!.id);

  // a double click on an item opens it: the note
  await expect(page.getByTestId('folder-row').filter({ hasText: 'Live' })).toHaveAttribute('aria-expanded', 'true'); // the open folders are remembered
  await expect(page.getByTestId('folder-item').filter({ hasText: 'Lyrics' })).toBeVisible();
  await page.getByTestId('folder-item').filter({ hasText: 'Lyrics' }).dblclick();
  await expect(page.getByTestId('note-editor')).toBeVisible();
  await page.getByTestId('rail-folders').click();
  // a folder dragged to the empty part of the tree goes to the top
  await drag(page, page.getByTestId('folder-row').filter({ hasText: 'Live' }), page.getByTestId('folder-tree'), undefined, true);
  await expect.poll(async () => (await folders()).folders.find((f) => f.name === 'Live')!.parent).toBe(null);

  // deleting a folder deletes nothing else: its items move up (to the top: out of any folder)
  const row = page.getByTestId('folder-row').filter({ hasText: 'Songs' });
  await row.hover();
  await row.getByTestId('folder-delete').click();
  await page.getByTestId('confirm-ok').click();
  await expect.poll(async () => (await folders()).folders.map((f) => f.name)).toEqual(['Live']);
  expect(Object.keys((await folders()).placement).length).toBe(1); // only the note that is in "Live"
  expect(((await rpc(bridge.url, 'list_servers')) as unknown[]).length).toBe(1); // the server itself is untouched
  expect(((await rpc(bridge.url, 'scripts_list')) as { scripts: unknown[] }).scripts.length).toBe(1);
});

test('folders: an item of a folder opens on a double click (a server connects)', async ({ page }) => {
  await start(page);
  await addServer(page, { name: 'InFolder', host: 'sshd-password', password: PASS });
  const f = (await rpc(bridge.url, 'folder_save', { name: 'Work' })) as { id: string };
  const sid = ((await rpc(bridge.url, 'list_servers')) as { id: string }[])[0].id;
  await rpc(bridge.url, 'folder_place', { keys: [`server:${sid}`], folder: f.id });
  await page.getByTestId('rail-folders').click();
  await page.getByTestId('folder-row').filter({ hasText: 'Work' }).dblclick();
  await page.getByTestId('folder-item').filter({ hasText: 'InFolder' }).dblclick();
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  // a bad request is refused: nothing in the structure changes
  await expect(rpc(bridge.url, 'folder_move', { id: f.id, parent: f.id })).rejects.toThrow();
  await expect(rpc(bridge.url, 'folder_place', { keys: ['nonsense'], folder: f.id })).rejects.toThrow();
});

test('dragging from one pane of the SFTP manager to the other copies, as F5 does', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'Mgr', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  // the button acts on the active tab: pressed before the session's tab is there, it only says to open one
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await page.getByTestId('sftp-open').click();
  await expect(page.getByTestId('sftp-manager')).toBeVisible({ timeout: 20_000 });
  const tag = `d${Date.now()}`;
  const up = join(tmpdir(), `d256shell-dnd-${tag}`);
  const down = join(tmpdir(), `d256shell-dnd-down-${tag}`);
  for (const d of [up, down]) mkdirSync(d, { recursive: true });
  writeFileSync(join(up, `drag-${tag}.txt`), 'dragged to the server');
  const pane = (side: 'local' | 'remote') => page.getByTestId(`pane-${side}`);
  const row = (side: 'local' | 'remote', name: string) => pane(side).locator(`[data-testid="explorer-row"][data-name="${name}"]`);
  const input = pane('local').getByTestId('path-input');
  await input.fill(up);
  await input.press('Enter');
  await page.getByTestId('sm-filter').click();
  await pane('remote').getByTestId('filter-remote').fill(tag);
  await expect(row('local', `drag-${tag}.txt`)).toBeVisible();
  // local -> server: dropped on the remote list
  await drag(page, row('local', `drag-${tag}.txt`), pane('remote').getByTestId('explorer-list'));
  await expect(row('remote', `drag-${tag}.txt`)).toBeVisible({ timeout: 20_000 });
  await page.screenshot({ path: 'screenshots/105-sftp-drag.png' });
  // server -> this computer: into the folder shown on the left
  await input.fill(down);
  await input.press('Enter');
  await expect(input).toHaveValue(down);
  await drag(page, row('remote', `drag-${tag}.txt`), pane('local').getByTestId('explorer-list'));
  await expect.poll(() => existsSync(join(down, `drag-${tag}.txt`)), { timeout: 20_000 }).toBe(true);
  expect(readFileSync(join(down, `drag-${tag}.txt`), 'utf8')).toBe('dragged to the server');
  // the original of a copy stays
  await expect(row('local', `drag-${tag}.txt`)).toBeVisible();
  // tidy the server
  await row('remote', `drag-${tag}.txt`).click();
  await page.keyboard.press('F8');
  await page.getByTestId('confirm-ok').click();
  await expect(row('remote', `drag-${tag}.txt`)).toHaveCount(0, { timeout: 10_000 });
});

test('the owner of the selected files and folders is changed from the manager, also for everything inside a folder', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  // root of the test server (it permits root login for the tests only)
  await addServer(page, { name: 'Root', host: 'sshd-password', password: 'rootpass', user: 'root' });
  await connectFirst(page);
  await acceptHostKey(page);
  // the button acts on the active tab: pressed before the session's tab is there, it only says to open one
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await page.getByTestId('sftp-open').click();
  await expect(page.getByTestId('sftp-manager')).toBeVisible({ timeout: 20_000 });
  const tag = `o${Date.now()}`;
  const pane = (side: 'local' | 'remote') => page.getByTestId(`pane-${side}`);
  const row = (name: string) => pane('remote').locator(`[data-testid="explorer-row"][data-name="${name}"]`);
  await page.getByTestId('sm-filter').click();
  await pane('remote').getByTestId('filter-remote').fill(tag);
  // a folder with a file inside, made on the server
  await pane('remote').getByTestId('explorer-list').click();
  await page.keyboard.press('F7');
  await page.getByTestId('prompt-input').fill(`dir-${tag}`);
  await page.getByTestId('prompt-ok').click();
  await expect(row(`dir-${tag}`)).toBeVisible();
  await row(`dir-${tag}`).dblclick();
  await expect(pane('remote').getByTestId('path-input')).toHaveValue(new RegExp(`dir-${tag}$`));
  const src = join(tmpdir(), `d256shell-own-${tag}`);
  mkdirSync(src, { recursive: true });
  writeFileSync(join(src, `in-${tag}.txt`), 'x');
  const input = pane('local').getByTestId('path-input');
  await input.fill(src);
  await input.press('Enter');
  await pane('local').locator(`[data-testid="explorer-row"][data-name="in-${tag}.txt"]`).click();
  await page.keyboard.press('F5');
  await pane('remote').getByTestId('filter-remote').fill('');
  await expect(row(`in-${tag}.txt`)).toBeVisible({ timeout: 20_000 });
  await expect(row(`in-${tag}.txt`).locator('.c-owner')).toHaveText('root');
  // go up and change the owner of the folder, with everything inside
  await row('..').dblclick();
  await pane('remote').getByTestId('filter-remote').fill(tag);
  await row(`dir-${tag}`).click({ button: 'right' });
  await page.getByTestId('ctx-menu').getByText('Owner and group…').click();
  await expect(page.getByTestId('owner-dialog')).toBeVisible();
  // the names of the server are suggested
  await expect(page.locator('#owner-users option[value="otheruser"]')).toHaveCount(1);
  await expect(page.locator('#owner-groups option[value="tester"]')).toHaveCount(1);
  await page.screenshot({ path: 'screenshots/106-owner.png' });
  await page.getByTestId('owner-ok').click(); // nothing given: asks for something
  await expect(page.getByTestId('owner-error')).toContainText('Give a user');
  await page.getByTestId('owner-user').fill('otheruser');
  await page.getByTestId('owner-recursive').check();
  await page.getByTestId('owner-ok').click();
  await expect(page.getByTestId('owner-dialog')).toHaveCount(0);
  await expect(row(`dir-${tag}`).locator('.c-owner')).toHaveText('otheruser', { timeout: 10_000 });
  await row(`dir-${tag}`).dblclick();
  await expect(row(`in-${tag}.txt`).locator('.c-owner')).toHaveText('otheruser', { timeout: 10_000 }); // inside too
  // the group alone, a name the server does not know is explained
  await row(`in-${tag}.txt`).click({ button: 'right' });
  await page.getByTestId('ctx-menu').getByText('Owner and group…').click();
  await page.getByTestId('owner-group').fill('nosuchgroup');
  await page.getByTestId('owner-ok').click();
  await expect(page.getByRole('alert').filter({ hasText: 'no group' })).toBeVisible();
  await expect(page.getByTestId('owner-dialog')).toHaveCount(0);
  await expect(row(`in-${tag}.txt`).locator('.c-owner')).toHaveText('otheruser');
  // tidy the server
  await row('..').dblclick();
  await pane('remote').getByTestId('filter-remote').fill(tag);
  await row(`dir-${tag}`).click();
  await page.keyboard.press('F8');
  await page.getByTestId('confirm-ok').click();
  await expect(row(`dir-${tag}`)).toHaveCount(0, { timeout: 10_000 });
});

test('scripts that were running come back at the next start when Settings say so; a finished one and the default do not', async ({ page }) => {
  await start(page);
  await rpc(bridge.url, 'script_create', { name: 'long.sh', text: 'echo long-run-$$; sleep 300\n' });
  await rpc(bridge.url, 'script_create', { name: 'quick.sh', text: 'echo quick-done\n' });
  const settings = async (restore: boolean, scripts: boolean) => {
    await page.getByTestId('settings').click();
    await page.getByTestId(restore ? 'set-start-remember' : 'set-start-clean').check();
    if (restore) {
      await expect(page.getByTestId('set-start-scripts')).toBeEnabled();
      if (scripts) await page.getByTestId('set-start-scripts').check();
      else await page.getByTestId('set-start-scripts').uncheck();
    } else {
      await expect(page.getByTestId('set-start-scripts')).toBeDisabled();
    }
    await page.getByTestId('settings-save').click();
    await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
  };
  await settings(true, true);
  await page.getByTestId('rail-scripts').click();
  await page.getByTestId('script-item').filter({ hasText: 'long.sh' }).locator('.srv-name').dblclick();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
  await expect.poll(() => screen(page), { timeout: 20_000 }).toContain('long-run-');
  await page.getByTestId('tab-home').click();
  await page.getByTestId('script-item').filter({ hasText: 'quick.sh' }).locator('.srv-name').dblclick();
  await expect(page.getByTestId('tab-local2')).toBeVisible();
  await expect.poll(() => screen(page), { timeout: 20_000 }).toContain('quick-done');
  // the one that ran to the end is not written down, the running one is
  const saved = async () => ((await rpc(bridge.url, 'get_settings')) as { saved_tabs: { kind: string; id: string }[] }).saved_tabs.filter((x) => x.kind === 'run').map((x) => x.id);
  await expect.poll(saved, { timeout: 15_000 }).toEqual(['own:long.sh']);
  await page.screenshot({ path: 'screenshots/107-scripts-restore-settings.png' });

  // the program starts again: the running script is started by itself (a new run, a new shell)
  await page.reload();
  await expect(page.getByTestId('tab-home')).toBeVisible();
  await expect(page.getByTestId('run-tab')).toHaveCount(1, { timeout: 30_000 });
  await expect.poll(() => screen(page), { timeout: 30_000 }).toContain('long-run-');
  await expect(page.locator('[role="tab"] .tab-title').filter({ hasText: 'long.sh' })).toHaveCount(1);

  // the option is off: the same tabs come back, nothing is started
  await settings(true, false);
  await expect.poll(saved, { timeout: 15_000 }).toEqual(['own:long.sh']);
  await page.reload();
  await expect(page.getByTestId('tab-home')).toBeVisible();
  await page.waitForTimeout(1500);
  await expect(page.getByTestId('run-tab')).toHaveCount(0);
  // the clean slate: not even a note of it
  await settings(false, false);
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { saved_tabs: unknown[] }).saved_tabs.length, { timeout: 15_000 }).toBe(0);
});
