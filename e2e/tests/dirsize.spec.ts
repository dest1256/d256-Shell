import { test, expect, Page } from '@playwright/test';
import { chmodSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type Folder = { bytes: number; partial: boolean; done: boolean; failed: boolean; disk: boolean };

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
    await expect(size('a dir')).toHaveAttribute('title', 'Sum of file sizes');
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

test('folder size: a failure is said in the cell and its tooltip; the numbers follow the language', async ({ page }) => {
  const base = mkdtempSync(join(tmpdir(), 'd256shell-size-'));
  mkdirSync(join(base, 'gone'));
  mkdirSync(join(base, 'kept'));
  writeFileSync(join(base, 'kept', 'f'), Buffer.alloc(3000));
  try {
    bridge = await startBridge();
    await rpc(bridge.url, 'set_settings', { language: 'ru' });
    await page.goto(bridge.url);
    await createVault(page);
    const ex = await openLocal(page, base);
    const size = (n: string) => ex.locator(`[data-testid="explorer-row"][data-name="${n}"]`).getByTestId('row-size');
    await size('kept').locator('..').click();
    await page.keyboard.press('Space');
    await expect(size('kept')).toHaveText('2,9 KB');
    // removed after it was listed
    rmSync(join(base, 'gone'), { recursive: true });
    await size('gone').locator('..').click();
    await page.keyboard.press('Space');
    await expect(size('gone')).toHaveText('Ошибка');
    await expect(size('gone')).toHaveAttribute('title', 'Нет такого файла или папки.');
    // the button that shows hidden files has its picture
    expect(await ex.getByTestId('hidden-toggle').locator('path').getAttribute('d')).not.toBe('');
  } finally {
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
for (const [what, host, du, user] of [
  ['du over the open login', 'sshd-password', true, 'tester'],
  ['BusyBox du', 'sshd-password', true, 'busybox'],
  ['SFTP only, the folder is walked', 'sshd-sftponly', false, 'tester'],
] as const) {
  test(`folder size on a server: ${what}, awkward names, no rights`, async ({ page }) => {
    let session = '';
    page.on('response', async (r) => {
      if (r.url().endsWith('/rpc') && r.request().postData()?.includes('"connect"')) session = ((await r.json()) as { result?: { session_id?: string } }).result?.session_id ?? session;
    });
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    // `du` is run over the login of the built-in client (the system ssh of this container would be walked)
    if (du) await rpc(bridge.url, 'set_settings', { sftp_engine: 'builtin' });
    await addServer(page, { name: 'Size', host, password: PASS, user });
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
      expect(f.disk).toBe(du);
    }
    // a tree with a part that may not be read: at least the rest
    await mk(base, 'part');
    await mk(`${base}/part`, 'locked');
    await rpc(bridge.url, 'fs', { session_id: session, op: 'touch', parent: `${base}/part`, name: 'a' });
    await rpc(bridge.url, 'fs', { session_id: session, op: 'chmod', path: `${base}/part/locked`, mode: 0 });
    const [part, closed, gone] = await count(session, [`${base}/part`, `${base}/part/locked`, `${base}/no such folder`]);
    expect([part.done, part.failed, part.partial]).toEqual([true, false, true]);
    // nothing at all of it may be read, or it is not there
    expect(closed.done && (closed.partial || closed.failed)).toBe(true);
    expect([gone.done, gone.failed]).toEqual([true, true]);
    await rpc(bridge.url, 'fs', { session_id: session, op: 'chmod', path: `${base}/part/locked`, mode: 0o755 });
    await sweep();
  });
}

/** A command on the test server through the ssh of this container: what is left running there. */
function onServer(user: string, command: string): string {
  const ask = join(tmpdir(), 'd256-askpass.sh');
  writeFileSync(ask, `#!/bin/sh\necho ${PASS}\n`, { mode: 0o700 });
  const args = ['-o', 'StrictHostKeyChecking=no', '-o', 'UserKnownHostsFile=/dev/null', '-o', 'LogLevel=ERROR', `${user}@sshd-password`, command];
  return execFileSync('ssh', args, { encoding: 'utf8', env: { ...process.env, SSH_ASKPASS: ask, SSH_ASKPASS_REQUIRE: 'force' } });
}

// cancelled, nothing of the count goes on reading the disk of the server
for (const user of ['tester', 'busybox'] as const) {
  test(`folder size on a server (${user}): Esc, leaving the folder and closing the tab end du on the server`, async ({ page }) => {
    const name = `slow-du-${Date.now()}`;
    onServer(user, `mkdir ${name} && cd ${name} && seq 1 2000 | xargs touch`);
    /** Processes of a count: the shell and du (they name the folder), du itself, and the watcher of the input. */
    const left = () => onServer(user, '/bin/busybox ps -o args').split('\n').map((l) => l.trim()).filter((l) => l.includes(name) || /(^|[ /])du /.test(l) || l === 'cat');
    try {
      bridge = await startBridge();
      await page.goto(bridge.url);
      await createVault(page);
      await rpc(bridge.url, 'set_settings', { sftp_engine: 'builtin' });
      await addServer(page, { name: 'Size', host: 'sshd-password', password: PASS, user });
      await connectFirst(page);
      await acceptHostKey(page);
      const folder = page.locator(`[data-testid="explorer-row"][data-name="${name}"]`);
      const start = async () => {
        await folder.click();
        await page.keyboard.press('Space');
        await expect.poll(() => left().some((l) => l.includes(`du -skx -- /home/${user}/${name}`)), { timeout: 10000 }).toBe(true);
      };
      const gone = async () => {
        await page.waitForTimeout(2000);
        expect(left()).toEqual([]);
      };
      await start();
      await page.keyboard.press('Escape');
      await gone();
      await start();
      await page.getByTestId('path-input').fill('/tmp');
      await page.getByTestId('path-input').press('Enter');
      await gone();
      await page.getByTestId('path-input').fill(`/home/${user}`);
      await page.getByTestId('path-input').press('Enter');
      await start();
      await page.getByTestId('tab-close-s1').click();
      const confirm = page.getByTestId('confirm-ok');
      if (await confirm.isVisible()) await confirm.click();
      await gone();
    } finally {
      onServer(user, `rm -rf ${name}`);
    }
  });
}

// the walk (here: the system ssh, so SFTP) does not go into other file systems, as `du -x`
test('folder size on a server: the walk of / stays out of other file systems', async ({ page }) => {
  onServer('tester', 'truncate -s 1T /dev/shm/d256-big');
  try {
    let session = '';
    page.on('response', async (r) => {
      if (r.url().endsWith('/rpc') && r.request().postData()?.includes('"connect"')) session = ((await r.json()) as { result?: { session_id?: string } }).result?.session_id ?? session;
    });
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    await addServer(page, { name: 'Size', host: 'sshd-password', password: PASS });
    await connectFirst(page);
    await acceptHostKey(page);
    await expect.poll(() => session).not.toBe('');
    const [all, shm] = await count(session, ['/', '/dev/shm']);
    // 1 TiB lies in /dev/shm (a file system of its own) and /proc/kcore is far larger still
    expect(shm.bytes).toBeGreaterThanOrEqual(2 ** 40);
    expect([all.done, all.failed, all.disk]).toEqual([true, false, false]);
    expect(all.bytes).toBeGreaterThan(1e6);
    expect(all.bytes).toBeLessThan(100 * 2 ** 30);
  } finally {
    onServer('tester', 'rm -f /dev/shm/d256-big');
  }
});
