import { test, expect, Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc, totp } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type XTerm = import('@xterm/xterm').Terminal;

/** Whole terminal buffer (scrollback included) as text. */
const buffer = (page: Page) =>
  page.evaluate(() => {
    const t = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term;
    const b = t.buffer.active;
    const out: string[] = [];
    for (let i = 0; i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? '');
    return out.join('\n');
  });

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

async function waitFor(page: Page, text: string | RegExp, timeout = 30_000) {
  const re = text instanceof RegExp ? text : new RegExp(escapeRe(text));
  await expect.poll(() => buffer(page), { timeout, message: `terminal should contain ${re}` }).toMatch(re);
}

async function openTerminal(page: Page, host = 'sshd-password', password = PASS) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'T', host, password });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await waitFor(page, /\$ $/m);
  await page.getByTestId('terminal').click();
}

/**
 * Type ASCII with real key events. Non-ASCII text must NOT go through `keyboard.type()`: for characters
 * missing from the US layout Playwright falls back to `insertText`, which xterm handles asynchronously
 * and which reorders input in automation (a test artefact: real keyboards send key events). Use `paste()`.
 */
const type = async (page: Page, s: string) => {
  await page.keyboard.type(s);
  await page.keyboard.press('Enter');
};

const paste = (page: Page, text: string) =>
  page.evaluate((t) => {
    const dt = new DataTransfer();
    dt.setData('text', t);
    document.querySelector('.term-host')!.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
  }, text);

test('login without typing a password, command, output, state indicator', async ({ page }) => {
  await openTerminal(page);
  await expect(page.getByTestId('tab-state-s1')).toHaveAttribute('data-state', 'ok');
  await type(page, 'echo marker-$((1000+234))');
  await waitFor(page, /^marker-1234$/m);
  const text = await buffer(page);
  expect(text.toLowerCase()).not.toContain('password');
  await expect(page.getByTestId('prompt-dialog')).toHaveCount(0);
  await page.screenshot({ path: 'screenshots/30-terminal.png' });
});

test('Ctrl+C goes to the server as ^C', async ({ page }) => {
  await openTerminal(page);
  await type(page, 'sleep 30');
  await page.waitForTimeout(500);
  await page.keyboard.press('Control+c');
  await waitFor(page, /\^C/);
  await type(page, 'echo alive-$((2*21))');
  await waitFor(page, /^alive-42$/m);
});

test('exit: exit code, Enter reconnects, Esc closes the tab', async ({ page }) => {
  await openTerminal(page);
  await type(page, 'exit 3');
  await waitFor(page, /Session ended, code 3/);
  await expect(page.getByTestId('tab-state-s1')).toHaveAttribute('data-state', 'off');
  await page.screenshot({ path: 'screenshots/31-session-ended.png' });

  await page.keyboard.press('Enter'); // reconnect in the same tab
  await expect(page.getByTestId('tab-state-s1')).toHaveAttribute('data-state', 'ok');
  // the first session's last prompt line carries "exit 3", so a line that ends with "$ " is the new prompt
  await expect.poll(async () => (await buffer(page)).split('\n').filter((l) => /\$ $/.test(l)).length, { timeout: 30_000 }).toBeGreaterThan(0);
  await type(page, 'echo again-$((10+11))');
  await waitFor(page, /^again-21$/m);

  await type(page, 'exit');
  await waitFor(page, /Session ended, code 0/);
  await page.keyboard.press('Escape'); // closes the tab (no confirmation for an ended session)
  await expect(page.getByTestId('tab-s1')).toHaveCount(0);
});

test('pasting several lines warns, a single line does not', async ({ page }) => {
  await openTerminal(page);
  const p = (text: string) => paste(page, text);

  await p('echo one\necho two\necho three\n');
  await expect(page.getByTestId('paste-confirm')).toBeVisible();
  await expect(page.getByTestId('paste-confirm')).toContainText('Paste 4 lines');
  await page.screenshot({ path: 'screenshots/32-paste-warning.png' });
  await page.getByTestId('paste-cancel').click();
  await page.waitForTimeout(400);
  expect(await buffer(page)).not.toContain('echo one');

  await p('echo one-$((3+4))\necho two-$((3+5))\n');
  await page.getByTestId('paste-ok').click();
  // bracketed paste: the shell inserts the text but does NOT execute it until the user presses Enter
  await waitFor(page, /echo two-\$\(\(3\+5\)\)/);
  await page.waitForTimeout(600);
  expect(await buffer(page)).not.toMatch(/^one-7$/m);
  await page.keyboard.press('Enter');
  await waitFor(page, /^one-7$/m);
  await waitFor(page, /^two-8$/m);

  // a single line is pasted without asking
  await p('echo single-$((6*7))');
  await expect(page.getByTestId('paste-confirm')).toHaveCount(0);
  await page.keyboard.press('Enter');
  await waitFor(page, /^single-42$/m);

  // a very large single line is also confirmed
  await p('#' + 'x'.repeat(6000));
  await expect(page.getByTestId('paste-warning')).toBeVisible();
  await page.getByTestId('paste-cancel').click();
});

test('the terminal size reaches the server', async ({ page }) => {
  await openTerminal(page);
  await page.setViewportSize({ width: 1000, height: 620 });
  await page.waitForTimeout(600);
  const dims = await page.evaluate(() => {
    const t = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term;
    return { cols: t.cols, rows: t.rows };
  });
  await type(page, 'stty size');
  await waitFor(page, new RegExp(`^${dims.rows} ${dims.cols}$`, 'm'));
});

test('UTF-8: Cyrillic, symbols, emoji; the stream is lossless', async ({ page }) => {
  await openTerminal(page);
  // Cyrillic input (UTF-16 -> UTF-8) reaches the server and comes back unchanged
  await paste(page, 'echo привет-мир-$((6*7))');
  await page.keyboard.press('Enter');
  await waitFor(page, /^привет-мир-42$/m);
  // the emoji are produced by the server from UTF-8 bytes: typing a surrogate pair through the
  // browser automation is unreliable and is not what is being tested here
  const sample = "$(printf '\\xd1\\x91\\xd0\\xb6\\xd0\\xb8\\xd0\\xba-\\xe2\\x9c\\x93-\\xf0\\x9f\\x99\\x82')";
  await type(page, `printf '%s\\n' "${sample}"`);
  await waitFor(page, /^ёжик-✓-🙂$/m);
  await type(page, `yes "${sample}" | head -n 30000; echo END-$((6*7))`);
  await waitFor(page, /^END-42$/m, 60_000);
  const text = await buffer(page);
  expect(text).not.toContain('�');
  expect(text.split('\n').filter((l) => l === 'ёжик-✓-🙂').length).toBeGreaterThan(4500); // scrollback is 5 000 lines by default (Settings)
});

test('search in the output (Ctrl+Shift+F)', async ({ page }) => {
  await openTerminal(page);
  await type(page, 'echo needle-$((5+5))');
  await waitFor(page, /^needle-10$/m);
  await page.keyboard.press('Control+Shift+F');
  await expect(page.getByTestId('term-search')).toBeVisible();
  await page.getByTestId('term-search-input').fill('needle-10');
  await page.getByTestId('term-search-input').press('Enter');
  await page.getByTestId('term-search-input').press('Escape');
  await expect(page.getByTestId('term-search')).toBeHidden();
});

test('Ctrl+B/W inside the terminal go to the server, Ctrl+Shift+B goes to the app', async ({ page }) => {
  await openTerminal(page);
  await page.keyboard.press('Control+b'); // tmux/readline key: must not toggle the sidebar
  await expect(page.getByTestId('sidebar')).toBeHidden(); // hidden automatically in an SSH tab
  await page.keyboard.press('Control+Shift+b');
  await expect(page.getByTestId('sidebar')).toBeVisible();
  await page.keyboard.press('Control+Shift+b');
  await expect(page.getByTestId('sidebar')).toBeHidden();
  await page.getByTestId('terminal').click();
  await page.keyboard.press('Control+w'); // readline word-rubout: must not close the tab
  await expect(page.getByTestId('tab-s1')).toBeVisible();
});

test('settings: the scheme and font size apply to the open terminal', async ({ page }) => {
  await openTerminal(page);
  await page.getByTestId('settings').click();
  await expect(page.getByTestId('ssh-info')).toContainText('OpenSSH_');
  await expect(page.getByTestId('ssh-info')).toContainText('askpass');
  await page.screenshot({ path: 'screenshots/33-settings.png' });
  await page.getByTestId('settings-tab-appearance').click();
  await page.getByTestId('scheme-onehalfdark').click();
  await page.getByTestId('settings-tab-terminal').click();
  await page.getByTestId('set-font-size').fill('18');
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
  const o = await page.evaluate(() => {
    const t = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term;
    return { size: t.options.fontSize, bg: t.options.theme?.background };
  });
  expect(o).toEqual({ size: 18, bg: '#282C34' });
  const saved = JSON.parse(readFileSync(join(bridge.dataDir, 'settings.json'), 'utf8'));
  expect(saved.scheme).toBe('onehalfdark');
  expect(saved.font_size).toBe(18);
});

test('server without SFTP: the terminal works, the file panel explains why', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'NoSftp', host: 'sshd-nosftp', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await expect(page.getByTestId('sftp-unavailable')).toContainText('SFTP');
  await expect(page.getByTestId('error-dialog')).toHaveCount(0);
  await waitFor(page, /\$ $/m);
  await page.getByTestId('terminal').click();
  await type(page, 'echo shell-ok-$((40+2))');
  await waitFor(page, /^shell-ok-42$/m);
  await page.screenshot({ path: 'screenshots/34-no-sftp.png' });
});

test('2FA: the code for the terminal is requested from the user', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: '2FA', host: 'sshd-2fa', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await page.getByTestId('prompt-input').fill(totp()); // SFTP login
  await page.getByTestId('prompt-ok').click();
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  // the terminal's own ssh login asks for the code again
  await expect(page.getByTestId('prompt-dialog')).toBeVisible({ timeout: 20_000 });
  await expect(page.getByTestId('prompt-text')).toContainText(/verification code/i);
  await page.getByTestId('prompt-input').fill(totp());
  await page.getByTestId('prompt-ok').click();
  await waitFor(page, /\$ $/m);
});

test('mouse wheel in a full-screen program with mouse tracking (btop) sends arrows', async ({ page }) => {
  await openTerminal(page);
  // like btop: alternate screen + mouse tracking; cat -v shows what actually arrived
  await type(page, String.raw`printf '\033[?1049h\033[?1000h\033[?1006h'; cat -v`);
  await page.waitForTimeout(500);
  const box = (await page.getByTestId('terminal').boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -120);
  await waitFor(page, '^[[A^[[A^[[A');
  await page.mouse.wheel(0, 120);
  await waitFor(page, '^[[B^[[B^[[B');
});

test('paste window: the text can be edited, the edited text is pasted', async ({ page }) => {
  await openTerminal(page);
  await paste(page, 'echo keep-1\necho DANGEROUS-LINE\necho keep-2\n');
  const ta = page.getByTestId('paste-text');
  await expect(ta).toBeVisible();
  await expect(ta).toBeFocused();
  await expect(ta).toHaveValue('echo keep-1\necho DANGEROUS-LINE\necho keep-2\n');
  // editing: the title and counter follow the text, the dangerous line is removed, one is fixed
  await ta.fill('echo keep-1\necho fixed-$((6*7))\n');
  await expect(page.getByTestId('paste-confirm')).toContainText('Paste 3 lines');
  await page.screenshot({ path: 'screenshots/68-paste-edit.png' });
  await page.getByTestId('paste-ok').click();
  await page.keyboard.press('Enter');
  await waitFor(page, /^fixed-42$/m);
  expect(await buffer(page)).not.toMatch(/^DANGEROUS-LINE$/m);

  // Ctrl+Enter pastes straight from the field
  await paste(page, 'echo ctrl-enter-1\necho ctrl-enter-2\n');
  await page.getByTestId('paste-text').press('Control+Enter');
  await expect(page.getByTestId('paste-confirm')).toHaveCount(0);
  await page.keyboard.press('Enter');
  await waitFor(page, /^ctrl-enter-2$/m);

  // empty text after editing = cancel, nothing is pasted
  await paste(page, 'echo never-1\necho never-2\n');
  await page.getByTestId('paste-text').fill('');
  await page.getByTestId('paste-ok').click();
  await page.waitForTimeout(400);
  expect(await buffer(page)).not.toContain('echo never-1');
});

/** A terminal the backend marks as one that may stay silent (Windows through a jump host). */
async function silentCase(page: Page, mute: boolean) {
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"term_open"')) {
      const res = await route.fetch();
      const json = (await res.json()) as { ok: boolean; result: Record<string, unknown> };
      json.result.silence_hint = true;
      return route.fulfill({ json });
    }
    // escape sequences only, as ConPTY sends them, and then nothing
    if (mute && body.includes('"term_read"')) await new Promise((r) => setTimeout(r, 200));
    if (mute && body.includes('"term_read"')) return route.fulfill({ json: { ok: true, result: { data: Buffer.from('\x1b[6n\x1b]0;ssh.exe\x07\x1b[?25h').toString('base64'), exit: null } } });
    return route.fallback();
  });
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'T', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
}

test('the built-in terminal warns once that port forwarding does not work', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await rpc(bridge.url, 'set_settings', { terminal_engine: 'builtin' });
  await rpc(bridge.url, 'save_server', { name: 'F', host: 'sshd-password', port: 22, username: 'tester', password: PASS, ssh_extra_args: '-L 8080:localhost:80' });
  await page.reload();
  await expect(page.getByTestId('server-list')).toBeVisible();
  await connectFirst(page);
  await acceptHostKey(page);
  const warning = page.locator('.toast', { hasText: 'Port forwarding' });
  await expect(warning).toHaveCount(1);
  await expect(warning).toHaveCount(0, { timeout: 30_000 });
  // the same server again: not told twice
  await page.getByTestId('tab-home').click();
  await connectFirst(page);
  await expect(page.getByTestId('tab-s2')).toBeVisible();
  await page.waitForTimeout(2000);
  await expect(warning).toHaveCount(0);
});

test('a terminal that may stay silent says what to do after 20 seconds of nothing', async ({ page }) => {
  await silentCase(page, true);
  await page.waitForTimeout(15_000);
  expect(await buffer(page)).not.toContain('No answer from ssh');
  await waitFor(page, 'No answer from ssh', 15_000);
});

test('a terminal that answers gets no such message', async ({ page }) => {
  await silentCase(page, false);
  await waitFor(page, /\$ $/m);
  await page.waitForTimeout(22_000);
  expect(await buffer(page)).not.toContain('No answer from ssh');
});
