import { test, expect, Page } from '@playwright/test';
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const row = (scope: ReturnType<Page['getByTestId']> | Page, n: string) => scope.locator(`[data-testid="explorer-row"][data-name="${n}"]`);

async function properties(page: Page, scope: ReturnType<Page['getByTestId']> | Page, name: string) {
  await row(scope, name).click({ button: 'right' });
  await page.getByTestId('ctx-Properties').click();
  return page.getByTestId('props-dialog');
}

test('properties of local folders: counted by themselves, the column, several at once, no rights', async ({ page }) => {
  const base = mkdtempSync(join(tmpdir(), 'd256shell-props-'));
  for (const [name, bytes] of [['a', 3000], ['closed', 500]] as const) {
    mkdirSync(join(base, name, 'sub'), { recursive: true });
    writeFileSync(join(base, name, 'sub', 'f'), Buffer.alloc(bytes));
  }
  writeFileSync(join(base, 'file.bin'), Buffer.alloc(100));
  chmodSync(join(base, 'closed', 'sub'), 0o000);
  try {
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    await page.getByTestId('rail-terminals').click();
    await page.getByTestId('profile-item').first().dblclick();
    const ex = page.getByTestId('local-ex');
    await ex.getByTestId('path-input').fill(base);
    await ex.getByTestId('path-input').press('Enter');

    let dlg = await properties(page, ex, 'a');
    await expect(dlg.getByTestId('props-size')).toContainText('2.9 KB (3,000 bytes)');
    await expect(dlg.getByTestId('props-contains')).toHaveText('files 1, folders 1');
    await expect(dlg.getByTestId('props-kind')).toHaveText('Sum of file sizes');
    await expect(dlg.getByTestId('props-recalc')).toBeVisible();
    // counted again on request
    writeFileSync(join(base, 'a', 'g'), Buffer.alloc(1000));
    await dlg.getByTestId('props-recalc').click();
    await expect(dlg.getByTestId('props-size')).toContainText('(4,000 bytes)');
    await page.keyboard.press('Escape');
    await expect(dlg).toHaveCount(0);
    await expect(row(ex, 'a').getByTestId('row-size')).toHaveText('3.9 KB');

    dlg = await properties(page, ex, 'closed');
    await expect(dlg.getByTestId('props-size')).toContainText('at least 0 B (0 bytes)');
    await dlg.getByTestId('props-close').click();

    await row(ex, 'a').click();
    await row(ex, 'file.bin').click({ modifiers: ['Control'] });
    dlg = await properties(page, ex, 'a');
    await expect(dlg.getByTestId('props-selected')).toHaveText('files 1, folders 1');
    await expect(dlg.getByTestId('props-size')).toContainText('(4,100 bytes)');
    await expect(dlg.getByTestId('props-contains')).toHaveText('files 2, folders 1');
  } finally {
    chmodSync(join(base, 'closed', 'sub'), 0o755);
    rmSync(base, { recursive: true, force: true });
  }
});

/** A command on the test server through the ssh of this container. */
function onServer(user: string, command: string): string {
  const ask = join(tmpdir(), 'd256-askpass.sh');
  writeFileSync(ask, `#!/bin/sh\necho ${PASS}\n`, { mode: 0o700 });
  const args = ['-o', 'StrictHostKeyChecking=no', '-o', 'UserKnownHostsFile=/dev/null', '-o', 'LogLevel=ERROR', `${user}@sshd-password`, command];
  return execFileSync('ssh', args, { encoding: 'utf8', env: { ...process.env, SSH_ASKPASS: ask, SSH_ASKPASS_REQUIRE: 'force' } });
}

async function server(page: Page, host: string, du: boolean) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  if (du) await rpc(bridge.url, 'set_settings', { sftp_engine: 'builtin' });
  await addServer(page, { name: 'srv', host, password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
}

test('properties on a server: du, no line "Contains"; closing the window ends du', async ({ page }) => {
  const stamp = Date.now();
  const quick = `props-du-${stamp}`;
  // on this test server `du` of such a folder never finishes
  const slow = `slow-du-props-${stamp}`;
  onServer('tester', `mkdir ${quick} ${slow} && head -c 5000 /dev/urandom > ${quick}/f`);
  const left = () => onServer('tester', '/bin/busybox ps -o args').split('\n').map((l) => l.trim()).filter((l) => l.includes(slow) || /(^|[ /])du /.test(l) || l === 'cat');
  try {
    await server(page, 'sshd-password', true);
    let dlg = await properties(page, page, quick);
    await expect(dlg.getByTestId('props-kind')).toHaveText('Space used on disk', { timeout: 30_000 });
    await expect(dlg.getByTestId('props-size')).toContainText(' bytes)');
    await expect(dlg.getByTestId('props-contains')).toBeHidden();
    await dlg.getByTestId('props-close').click();
    await expect(row(page, quick).getByTestId('row-size')).not.toHaveText('');
    // counted already: shown at once
    dlg = await properties(page, page, quick);
    await expect(dlg.getByTestId('props-busy')).toHaveText('', { timeout: 100 });
    await expect(dlg.getByTestId('props-recalc')).toBeVisible();
    await dlg.getByTestId('props-close').click();

    // closed while du runs
    dlg = await properties(page, page, slow);
    await expect(dlg.getByTestId('props-busy')).toHaveText('counting…');
    await expect.poll(() => left().some((l) => l.includes(`du -skx -- /home/tester/${slow}`)), { timeout: 10_000 }).toBe(true);
    await page.keyboard.press('Escape');
    await page.waitForTimeout(2000);
    expect(left()).toEqual([]);
    await expect(row(page, slow).getByTestId('row-size')).toHaveText('');

    // counted with Space: the window shows the running count, and closing it leaves that count alone
    await row(page, slow).click();
    await page.keyboard.press('Space');
    dlg = await properties(page, page, slow);
    await expect(dlg.getByTestId('props-busy')).toHaveText('counting…');
    await dlg.getByTestId('props-close').click();
    await expect(row(page, slow).getByTestId('row-size')).toHaveText('…');
    await row(page, slow).click();
    await page.keyboard.press('Escape');
    await page.waitForTimeout(2000);
    expect(left()).toEqual([]);
  } finally {
    onServer('tester', `rm -rf ${quick} ${slow}`);
  }
});

test('properties on a server without commands (SFTP only), also from the SFTP manager: walked, with the count', async ({ page }) => {
  let session = '';
  page.on('response', async (r) => {
    if (r.url().endsWith('/rpc') && r.request().postData()?.includes('"connect"')) session = ((await r.json()) as { result?: { session_id?: string } }).result?.session_id ?? session;
  });
  await server(page, 'sshd-sftponly', false);
  await expect.poll(() => session).not.toBe('');
  const home = ((await rpc(bridge.url, 'list_dir', { session_id: session })) as { path: string }).path;
  const name = `props-walk-${Date.now()}`;
  const mk = (parent: string, n: string) => rpc(bridge.url, 'fs', { session_id: session, op: 'mkdir', parent, name: n });
  await mk(home, name);
  await mk(`${home}/${name}`, 'inner');
  await rpc(bridge.url, 'fs', { session_id: session, op: 'touch', parent: `${home}/${name}/inner`, name: 'a' });
  await mk(`${home}/${name}`, 'locked');
  try {
    await rpc(bridge.url, 'fs', { session_id: session, op: 'chmod', path: `${home}/${name}/locked`, mode: 0 });
    await page.getByTestId('sftp-open').click();
    const manager = page.getByTestId('sftp-manager');
    await expect(row(manager, name).first()).toBeVisible();
    const dlg = await properties(page, manager, name);
    await expect(dlg.getByTestId('props-size')).toContainText('at least 0 B (0 bytes)');
    await expect(dlg.getByTestId('props-contains')).toHaveText('files 1, folders 2');
    await expect(dlg.getByTestId('props-kind')).toHaveText('Sum of file sizes');
  } finally {
    await rpc(bridge.url, 'fs', { session_id: session, op: 'chmod', path: `${home}/${name}/locked`, mode: 0o755 });
    await rpc(bridge.url, 'fs', { session_id: session, op: 'delete', paths: [`${home}/${name}`] });
  }
});
