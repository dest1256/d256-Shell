import { test, expect, Page } from '@playwright/test';
import { chmodSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type Folder = { bytes: number; partial: boolean; done: boolean; failed: boolean };

/** A local explorer on a folder made for the test (devbridge runs on the machine of the test). */
async function openLocal(page: Page, dir: string) {
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  const ex = page.getByTestId('local-ex');
  await ex.getByTestId('path-input').fill(dir);
  await ex.getByTestId('path-input').press('Enter');
  return ex;
}

test('folder size: Space, the menu, the total, "at least", links, leaving the folder', async ({ page }) => {
  const base = mkdtempSync(join(tmpdir(), 'd256shell-size-'));
  for (const [name, bytes] of [['a dir', 3000], ['b', 1000], ['closed', 500]] as const) {
    mkdirSync(join(base, name, 'sub'), { recursive: true });
    writeFileSync(join(base, name, 'sub', 'f'), Buffer.alloc(bytes));
  }
  writeFileSync(join(base, 'file.bin'), Buffer.alloc(100));
  symlinkSync(base, join(base, 'b', 'loop'));
  chmodSync(join(base, 'closed', 'sub'), 0o000);
  try {
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    const ex = await openLocal(page, base);
    const row = (n: string) => ex.locator(`[data-testid="explorer-row"][data-name="${n}"]`);
    const size = (n: string) => row(n).getByTestId('row-size');
    await expect(size('a dir')).toHaveText('');
    await row('a dir').click();
    await page.keyboard.press('Space');
    await expect(size('a dir')).toHaveText('2.9 KB');
    // the menu, several folders: each and the total
    await row('b').click({ modifiers: ['Control'] });
    await row('file.bin').click({ modifiers: ['Control'] });
    await row('b').click({ button: 'right' });
    await page.getByTestId('ctx-Calculate size').click();
    await expect(size('b')).toHaveText('1000 B');
    await expect(ex.getByTestId('explorer-status')).toContainText('total size: 4.0 KB');
    await row('closed').click();
    await page.keyboard.press('Space');
    await expect(size('closed')).toHaveText(/at least 0 B/);
    // another folder and back: nothing is remembered
    await ex.getByTestId('path-input').fill(join(base, 'b'));
    await ex.getByTestId('path-input').press('Enter');
    await expect(row('sub')).toBeVisible();
    await ex.getByTestId('path-input').fill(base);
    await ex.getByTestId('path-input').press('Enter');
    await expect(size('a dir')).toHaveText('');
  } finally {
    chmodSync(join(base, 'closed', 'sub'), 0o755);
    rmSync(base, { recursive: true, force: true });
  }
});

test('folder size: Esc gives the counting up', async ({ page }) => {
  let cancelled = 0;
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    const ok = (result: unknown) => route.fulfill({ json: { ok: true, result } });
    if (body.includes('"dirsize_start"')) return ok({ id: 7 });
    if (body.includes('"dirsize_poll"')) return ok({ folders: [{ bytes: 2048, partial: false, done: false, failed: false }], finished: false });
    if (body.includes('"dirsize_cancel"')) return cancelled++, ok({});
    return route.fallback();
  });
  const base = mkdtempSync(join(tmpdir(), 'd256shell-size-'));
  mkdirSync(join(base, 'slow'));
  try {
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    const ex = await openLocal(page, base);
    const size = ex.locator('[data-testid="explorer-row"][data-name="slow"]').getByTestId('row-size');
    await ex.locator('[data-testid="explorer-row"][data-name="slow"]').click();
    await page.keyboard.press('Space');
    await expect(size).toHaveText('2.0 KB…');
    await page.keyboard.press('Escape');
    await expect(size).toHaveText('');
    await expect.poll(() => cancelled).toBe(1);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

/** Count folders of a connected server through the same calls as the panel. */
async function count(session: string, paths: string[]): Promise<Folder[]> {
  const { id } = (await rpc(bridge.url, 'dirsize_start', { session_id: session, paths })) as { id: number };
  for (let i = 0; i < 300; i++) {
    const r = (await rpc(bridge.url, 'dirsize_poll', { id })) as { folders: Folder[]; finished: boolean };
    if (r.finished) return r.folders;
    await new Promise((f) => setTimeout(f, 100));
  }
  throw new Error('not counted in time');
}

// `du` with a shell (OpenSSH), and the walk where only SFTP is allowed
for (const [host, du] of [['sshd-password', true], ['sshd-sftponly', false]] as const) {
  test(`folder size on a server: ${du ? 'du over the open login' : 'SFTP only, the folder is walked'}, awkward names, no rights`, async ({ page }) => {
    let session = '';
    page.on('response', async (r) => {
      if (r.url().endsWith('/rpc') && r.request().postData()?.includes('"connect"')) session = ((await r.json()) as { result?: { session_id?: string } }).result?.session_id ?? session;
    });
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    // `du` is run over the login of the built-in client (the system ssh of this container would be walked)
    if (du) await rpc(bridge.url, 'set_settings', { sftp_engine: 'builtin' });
    await addServer(page, { name: 'Size', host, password: PASS });
    await connectFirst(page);
    await acceptHostKey(page);
    await expect.poll(() => session).not.toBe('');
    const home = ((await rpc(bridge.url, 'list_dir', { session_id: session })) as { path: string }).path;
    const base = `${home}/size-${du ? 'du' : 'walk'}-${Date.now()}`;
    const mk = (parent: string, name: string) => rpc(bridge.url, 'fs', { session_id: session, op: 'mkdir', parent, name });
    // the work folders are removed afterwards (those of an interrupted run too): they push real files out of view
    const sweep = async () => {
      const { entries } = (await rpc(bridge.url, 'list_dir', { session_id: session, path: home })) as { entries: { name: string }[] };
      const paths = entries.filter((e) => /^size-(du|walk)-\d+$/.test(e.name)).map((e) => `${home}/${e.name}`);
      if (paths.length) await rpc(bridge.url, 'fs', { session_id: session, op: 'delete', paths });
    };
    await sweep();
    await mk(home, base.slice(home.length + 1));
    const names = ['with space', `it's "quoted"`, '-dash', '$(id);`x`'];
    for (const n of names) await mk(base, n);
    for (const n of names) await mk(`${base}/${n}`, 'inner');
    // a line break in a name: the program does not make one itself, the shell does
    // (a server with SFTP only has no shell, and nothing is put on a command line there)
    if (du) {
      await page.locator('.xterm').first().click();
      await page.keyboard.type(`mkdir -p "$(printf '${base}/new\\nline/inner')"`);
      await page.keyboard.press('Enter');
      names.push('new\nline');
      await expect.poll(async () => ((await rpc(bridge.url, 'list_dir', { session_id: session, path: base })) as { entries: unknown[] }).entries.length).toBe(names.length);
    }
    // one file in each, so that there is something to count on any file system
    const shell = async (command: string) => {
      await page.keyboard.type(command);
      await page.keyboard.press('Enter');
    };
    if (du) await shell(`for d in '${base}'/*/; do head -c 5000 /dev/urandom > "$d/inner/f"; done; echo ok > '${base}/done'`);
    if (du) await expect.poll(async () => ((await rpc(bridge.url, 'list_dir', { session_id: session, path: base })) as { entries: unknown[] }).entries.length).toBe(names.length + 1);
    const got = await count(session, names.map((n) => `${base}/${n}`));
    expect(got.map((f) => [f.done, f.failed, f.partial])).toEqual(names.map(() => [true, false, false]));
    // `du` answers in whole KiB of disk usage; the walk adds up the files, and there are none
    for (const f of got) {
      if (du) expect([f.bytes > 0, f.bytes % 1024]).toEqual([true, 0]);
      else expect(f.bytes).toBe(0);
    }
    // a tree with a part that may not be read: at least the rest
    await mk(base, 'part');
    await mk(`${base}/part`, 'locked');
    await rpc(bridge.url, 'fs', { session_id: session, op: 'touch', parent: `${base}/part`, name: 'a' });
    await rpc(bridge.url, 'fs', { session_id: session, op: 'chmod', path: `${base}/part/locked`, mode: 0 });
    const [part, closed, gone] = await count(session, [`${base}/part`, `${base}/part/locked`, `${base}/no such folder`]);
    expect([part.done, part.failed, part.partial]).toEqual([true, false, true]);
    // nothing at all of it may be read, or it is not there
    expect(closed.done && (du ? closed.partial : closed.failed)).toBe(true);
    expect([gone.done, gone.failed]).toEqual([true, true]);
    await rpc(bridge.url, 'fs', { session_id: session, op: 'chmod', path: `${base}/part/locked`, mode: 0o755 });
    await sweep();
  });
}
