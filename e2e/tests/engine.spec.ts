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
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('prompt-input')).toBeVisible();
  await page.getByTestId('prompt-input').fill(totp());
  await page.getByTestId('prompt-ok').click();
  await waitFor(page, /\$ $/m);
  await expect(page.getByTestId('prompt-input')).toHaveCount(0); // no second question
});
