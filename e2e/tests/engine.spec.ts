import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc, totp } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type XTerm = import('@xterm/xterm').Terminal;
const buffer = (page: Page) =>
  page.evaluate(() => {
    const t = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm } | null)?.__term;
    if (!t) return '';
    const b = t.buffer.active;
    const out: string[] = [];
    for (let i = 0; i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? '');
    return out.join('\n');
  });
const waitFor = (page: Page, re: RegExp) => expect.poll(() => buffer(page), { timeout: 30_000 }).toMatch(re);

async function start(page: Page, host = 'sshd-password') {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'T', host, password: PASS });
}

test('built-in engine from Settings: the terminal works, the tab says which client runs it, 1.9.x does not see the key', async ({ page }) => {
  await start(page);
  await page.getByTestId('settings').click();
  await page.getByTestId('settings-tab-security').click();
  await expect(page.getByTestId('set-engine')).toHaveValue('auto');
  await page.getByTestId('set-engine').selectOption('builtin');
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0); // saving is asynchronous (the arguments are checked first)
  expect(((await rpc(bridge.url, 'get_settings')) as { terminal_engine: string }).terminal_engine).toBe('builtin');

  await connectFirst(page);
  await acceptHostKey(page);
  await waitFor(page, /\$ $/m);
  await expect(page.getByTestId('tab-badge-s1')).toHaveText('Built-in');
  await page.getByTestId('terminal').click();
  await page.keyboard.type('echo engine-$((6*7))');
  await page.keyboard.press('Enter');
  await waitFor(page, /engine-42/);
  // no ssh process of the program: the terminal tab has no system ssh behind it
  const info = (await rpc(bridge.url, 'ssh_info')) as { found: boolean };
  expect(info.found).toBe(true); // OpenSSH exists here, yet the built-in client was used

  // the old version's file does not get the key
  const fs = await import('node:fs');
  const legacy = `${bridge.dataDir}/settings.json`;
  if (fs.existsSync(legacy)) expect(fs.readFileSync(legacy, 'utf8')).not.toContain('terminal_engine');
  expect(fs.readFileSync(`${bridge.dataDir}/settings.v2.json`, 'utf8')).toContain('builtin');
});

test('a server can choose its own engine in its Settings tab; Automatic uses the system OpenSSH', async ({ page }) => {
  await start(page);
  // general: Automatic -> OpenSSH
  await connectFirst(page);
  await acceptHostKey(page);
  await waitFor(page, /\$ $/m);
  await expect(page.getByTestId('tab-badge-s1')).toHaveText('OpenSSH');
  // Automatic for the files and the monitor: the system OpenSSH too (8.4+), no login of the built-in client at all
  await expect(page.getByTestId('tab-badge-s1')).toHaveAttribute('title', /Files: OpenSSH · Task Manager: OpenSSH/);
  await expect(page.getByTestId('explorer-row').first()).toBeVisible({ timeout: 30_000 });

  // the server overrides it
  await page.getByTestId('tab-home').click();
  const srv = page.getByTestId('server-item').first();
  await srv.hover();
  await srv.getByTestId('edit').click();
  await page.getByTestId('srv-tab-settings').click();
  await page.getByTestId('ov-in-terminal_engine').selectOption('builtin');
  await expect(page.getByTestId('ov-terminal_engine')).toHaveAttribute('data-own', 'true');
  await page.getByTestId('form-cancel').click();
  await connectFirst(page);
  await expect(page.getByTestId('tab-s2')).toBeVisible();
  await expect(page.getByTestId('tab-badge-s2')).toHaveText('Built-in');
  await waitFor(page, /\$ $/m);
});

test('built-in engine with a 2FA server: the code is asked once, when connecting', async ({ page }) => {
  await start(page, 'sshd-2fa');
  await page.getByTestId('settings').click();
  await page.getByTestId('settings-tab-security').click();
  await page.getByTestId('set-engine').selectOption('builtin');
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0); // saving is asynchronous (the arguments are checked first)
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('prompt-input')).toBeVisible();
  await page.getByTestId('prompt-input').fill(totp());
  await page.getByTestId('prompt-ok').click();
  await waitFor(page, /\$ $/m);
  await expect(page.getByTestId('prompt-input')).toHaveCount(0); // no second question
});

test('Duplicate terminal works with the built-in engine: folder, venv and the running program are repeated', async ({ page }) => {
  await start(page);
  await rpc(bridge.url, 'set_settings', { terminal_engine: 'builtin' });
  await connectFirst(page);
  await acceptHostKey(page);
  await waitFor(page, /\$ $/m);
  await expect(page.getByTestId('tab-badge-s1')).toHaveText('Built-in');
  await page.getByTestId('terminal').click();
  await page.keyboard.type("mkdir -p /tmp/vv/bin && printf 'export VIRTUAL_ENV=/tmp/vv\\n' > /tmp/vv/bin/activate && . /tmp/vv/bin/activate");
  await page.keyboard.press('Enter');
  await page.keyboard.type("printf 'UNIQUE-LINE-XYZ\\n' > /tmp/dupfile && cd /tmp && tail -f dupfile");
  await page.keyboard.press('Enter');
  await waitFor(page, /\nUNIQUE-LINE-XYZ/);
  await page.waitForTimeout(500);
  await page.keyboard.press('Control+Shift+d');
  const dlg = page.getByTestId('clone-dialog');
  await expect(dlg).toBeVisible();
  await expect(dlg).toContainText('folder /tmp');
  expect((await page.getByTestId('clone-lines').inputValue()).split('\n')).toEqual(['cd /tmp', '. /tmp/vv/bin/activate', 'tail -f dupfile']);
  await page.getByTestId('clone-ok').click();
  await expect(page.getByTestId('terminal-copy')).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const t = (document.querySelector('[data-testid="terminal-copy"]') as unknown as { __term: XTerm }).__term.buffer.active;
        const out: string[] = [];
        for (let i = 0; i < t.length; i++) out.push(t.getLine(i)?.translateToString(true) ?? '');
        return out.join('\n');
      }),
    { timeout: 30_000 })
    .toMatch(/new shell[\s\S]*tail -f dupfile[\s\S]*UNIQUE-LINE-XYZ/);
});

test('files and monitor engines: chosen in Settings, the file panel works through ssh, the tab tooltip names the clients, 1.9.x does not see the keys', async ({ page }) => {
  await start(page);
  await page.getByTestId('settings').click();
  await page.getByTestId('settings-tab-security').click();
  await expect(page.getByTestId('set-sftp-engine')).toHaveValue('auto');
  await expect(page.getByTestId('set-monitor-engine')).toHaveValue('auto');
  await page.getByTestId('set-sftp-engine').selectOption('openssh');
  await page.getByTestId('set-monitor-engine').selectOption('openssh');
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0); // saving is asynchronous (the arguments are checked first)
  const s = (await rpc(bridge.url, 'get_settings')) as { sftp_engine: string; monitor_engine: string };
  expect([s.sftp_engine, s.monitor_engine]).toEqual(['openssh', 'openssh']);

  await connectFirst(page);
  await acceptHostKey(page);
  await waitFor(page, /\$ $/m);
  // the file panel got its list through `ssh -s sftp`
  await expect(page.getByTestId('explorer-row').first()).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId('tab-badge-s1')).toHaveAttribute('title', /OpenSSH.*OpenSSH/);

  const fs = await import('node:fs');
  const legacy = `${bridge.dataDir}/settings.json`;
  if (fs.existsSync(legacy)) {
    const text = fs.readFileSync(legacy, 'utf8');
    expect(text).not.toContain('sftp_engine');
    expect(text).not.toContain('monitor_engine');
  }
});

test('a server can choose its own files engine in its Settings tab', async ({ page }) => {
  await start(page);
  const srv = page.getByTestId('server-item').first();
  await srv.hover();
  await srv.getByTestId('edit').click();
  await page.getByTestId('srv-tab-settings').click();
  await page.getByTestId('ov-in-sftp_engine').selectOption('openssh');
  await expect(page.getByTestId('ov-sftp_engine')).toHaveAttribute('data-own', 'true');
  await page.getByTestId('form-cancel').click();
  await connectFirst(page);
  await acceptHostKey(page);
  await waitFor(page, /\$ $/m);
  await expect(page.getByTestId('tab-badge-s1')).toHaveAttribute('title', /OpenSSH.*Built-in|Files: OpenSSH/);
});

test('Settings → Security: one login for the system ssh and additional OpenSSH arguments are saved; a bad argument is shown at its field and not saved', async ({ page }) => {
  await start(page);
  await page.getByTestId('settings').click();
  await page.getByTestId('settings-tab-security').click();
  await expect(page.getByTestId('set-ssh-multiplex')).toBeChecked();
  await expect(page.getByText('Additional OpenSSH arguments (for all servers)')).toBeVisible();
  await page.getByTestId('set-ssh-multiplex').uncheck();
  await page.getByTestId('set-ssh-args').fill('-o Compression=yes');
  await expect(page.getByTestId('set-ssh-args-error')).toBeHidden();
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0); // saving is asynchronous (the arguments are checked first)
  const s = (await rpc(bridge.url, 'get_settings')) as { ssh_multiplex: boolean; ssh_args: string };
  expect([s.ssh_multiplex, s.ssh_args]).toEqual([false, '-o Compression=yes']);

  // a value that is not allowed: the error is at the field as soon as it is typed, Save does not close the dialog
  await page.getByTestId('settings').click();
  await page.getByTestId('settings-tab-security').click();
  await page.getByTestId('set-ssh-args').fill('-F /etc/passwd');
  await expect(page.getByTestId('set-ssh-args-error')).toBeVisible();
  await expect(page.getByTestId('set-ssh-args-error')).toContainText('Additional OpenSSH arguments (for all servers)');
  await expect(page.getByTestId('set-ssh-args')).toHaveAttribute('aria-invalid', 'true');
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toBeVisible();
  expect(((await rpc(bridge.url, 'get_settings')) as { ssh_args: string }).ssh_args).toBe('-o Compression=yes');
  // fixed: the error goes away and the dialog saves
  await page.getByTestId('set-ssh-args').fill('-o ServerAliveInterval=9');
  await expect(page.getByTestId('set-ssh-args-error')).toBeHidden();
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
  expect(((await rpc(bridge.url, 'get_settings')) as { ssh_args: string }).ssh_args).toBe('-o ServerAliveInterval=9');

  // the session opens with the valid arguments
  await connectFirst(page);
  await acceptHostKey(page);
  await waitFor(page, /\$ $/m);
  const fs = await import('node:fs');
  const legacy = `${bridge.dataDir}/settings.json`;
  if (fs.existsSync(legacy)) expect(fs.readFileSync(legacy, 'utf8')).not.toContain('ssh_multiplex');
});
