// Stage 2 of REWRITE_TO_RUST.md: reference screenshots of every screen and state of the OLD UI.
//
// The old frontend (ui/dist) runs in headless Chromium against the real old core behind devbridge (a throw-away data folder)
// and the TEST sshd containers only. Nothing here touches a real server or a real data folder.
// Output: rust/parity/reference/<theme>/<NN-name>.png (1280x800) and manifest-<theme>.json.
//
// A step that fails does not stop the run: it is written to the manifest ("failed") so that the gap is visible, not silent.
import { test, expect, Page } from '@playwright/test';
import { appendFileSync, mkdirSync, mkdtempSync, writeFileSync, rmSync, readdirSync, utimesSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { determinism } from './determinism';
import { Bridge, startBridge } from '../../../e2e/fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc, row, totp } from '../../../e2e/helpers';

const THEME = process.env.REF_THEME === 'light' ? 'light' : 'dark';
const OUT = process.env.REF_OUT ?? '/workspaces/shellport/rust/parity/reference';
const DIR = join(OUT, THEME);
mkdirSync(DIR, { recursive: true });

type Entry = { file: string; what: string; status: 'ok' | 'failed'; error?: string };
const MANIFEST = join(OUT, `manifest-${THEME}.jsonl`); // appended as we go (a failed test restarts the worker); run-reference.sh clears it first
const manifest = { push: (e: Entry) => appendFileSync(MANIFEST, JSON.stringify(e) + '\n') };
let counter = 0;
let prefix = 'X';
test.beforeEach(({}, info) => {
  prefix = info.title.split('.')[0].trim();
  counter = 0;
});
const slug = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

async function shot(page: Page, name: string, what: string) {
  counter++;
  const file = `${prefix}${String(counter).padStart(2, '0')}-${slug(name)}.png`;
  await page.waitForTimeout(350);
  await page.screenshot({ path: join(DIR, file), animations: 'disabled', caret: 'hide' });
  manifest.push({ file, what, status: 'ok' });
}

/** A step: any failure is recorded and the run goes on (after closing whatever dialog is open). */
async function step(page: Page, name: string, fn: () => Promise<void>) {
  try {
    await fn();
  } catch (e) {
    const fail = `FAIL-${prefix}-${slug(name)}.png`;
    await page.screenshot({ path: join(DIR, fail), animations: 'disabled' }).catch(() => undefined);
    manifest.push({ file: fail, what: name, status: 'failed', error: String(e).split('\n').slice(0, 3).join(' | ').slice(0, 400) });
    for (let i = 0; i < 3; i++) await page.keyboard.press('Escape').catch(() => undefined);
  }
}

let bridge: Bridge | undefined;
const cleanup: string[] = [];
test.afterEach(async () => {
  await bridge?.stop();
  bridge = undefined;
  for (const d of cleanup.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** A fresh core on a throw-away folder whose settings.json already holds the theme (so even the first screen is themed). */
async function boot(page: Page, extraSettings: Record<string, unknown> = {}, env: Record<string, string> = {}, dir?: string): Promise<string> {
  const d = dir ?? mkdtempSync(join(tmpdir(), 'd256shell-ref-'));
  if (!dir) cleanup.push(d);
  writeFileSync(join(d, 'settings.json'), JSON.stringify({ app_theme: THEME === 'light' ? 'light' : 'dark', ...extraSettings }));
  bridge = await startBridge(d, env);
  await determinism(page);
  await page.goto(bridge.url);
  return d;
}

/** A local work folder with a stable path (the real tmp names would show up in the local tree). */
function fixedDir(name: string): string {
  const d = join('/home/dev/refdata', name);
  rmSync(d, { recursive: true, force: true });
  mkdirSync(d, { recursive: true });
  return d;
}
/** Give every file below `d` the same modification time (call after the files are written). */
function freezeLocal(d: string) {
  const when = new Date('2026-01-15T10:00:00Z');
  for (const e of readdirSync(d)) {
    const f = join(d, e);
    if (statSync(f).isDirectory()) freezeLocal(f);
    utimesSync(f, when, when);
  }
  utimesSync(d, when, when);
}

type XTerm = import('@xterm/xterm').Terminal;
const termText = (page: Page, testid = 'terminal') =>
  page.evaluate((id) => {
    const t = (document.querySelector(`[data-testid="${id}"]`) as unknown as { __term: XTerm }).__term;
    let s = '';
    for (let i = 0; i < t.buffer.active.length; i++) s += t.buffer.active.getLine(i)?.translateToString(true) + '\n';
    return s;
  }, testid);
const waitTerm = (page: Page, re: RegExp, testid = 'terminal') => expect.poll(() => termText(page, testid), { timeout: 30_000 }).toMatch(re);
const prompt = async (page: Page, text: string) => {
  await page.getByTestId('prompt-input').fill(text);
  await page.getByTestId('prompt-ok').click();
};
/** Close an open context menu by clicking the status bar (Escape does not always reach it). */
const closeMenu = (page: Page) => page.mouse.click(900, 788);
const settingsTab = async (page: Page, id: string) => {
  await page.getByTestId(`settings-tab-${id}`).click();
};
const openSettings = async (page: Page) => {
  await page.getByTestId('settings').click();
  await expect(page.getByTestId('settings-dialog')).toBeVisible();
};
const closeSettings = async (page: Page) => {
  await page.getByTestId('settings-cancel').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
};

/** A small demo project on the TEST server, made through the core (so that the explorer and the editor have something to show). */
async function demo(url: string): Promise<string> {
  const attempt = `ref${Math.random()}`;
  const pending = rpc(url, 'connect', { host: 'sshd-password', port: 22, username: 'tester', password: PASS, attempt });
  for (let i = 0; i < 60; i++) {
    const asks = (await rpc(url, 'poll_prompts', { attempt })) as { id: number; kind: string }[];
    const hk = asks.find((a) => a.kind === 'host_key');
    if (hk) {
      await rpc(url, 'answer_prompt', { id: hk.id, accept: true });
      break;
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  const c = await pending;
  const dir = '/home/tester/ref-demo';
  try {
    await rpc(url, 'fs', { session_id: c.session_id, op: 'delete', paths: [dir] }).catch(() => undefined); // the test server keeps its files between runs
    await rpc(url, 'fs', { session_id: c.session_id, op: 'mkdir', parent: '/home/tester', name: 'ref-demo' }).catch(() => undefined);
    for (const sub of ['static', 'templates', 'logs']) await rpc(url, 'fs', { session_id: c.session_id, op: 'mkdir', parent: dir, name: sub }).catch(() => undefined);
    const files: Record<string, string> = {
      'nginx.conf': 'upstream app {\n    server 127.0.0.1:8000;\n}\n\nserver {\n    listen 443 ssl http2;\n    server_name example.org;\n    location / {\n        proxy_pass http://app;\n        proxy_read_timeout 60s;\n    }\n}\n',
      'app.py': 'from flask import Flask, jsonify\n\napp = Flask(__name__)\n\n\n@app.get("/api/users")\ndef users():\n    return jsonify([{"id": 1, "name": "ada"}])\n',
      'README.md': '# web-app\n\nDemo project for the parity screenshots.\n',
      'deploy.sh': '#!/bin/bash\nset -euo pipefail\ndocker compose pull\ndocker compose up -d\n',
      'notes.txt': 'plain text\nsecond line\n',
      '../.bash_aliases': "export PS1='\\u@sshd:\\w\\$ '\n",
      '../.hushlogin': '',
    };
    for (const [name, text] of Object.entries(files)) {
      await rpc(url, 'edit_save', { session_id: c.session_id, path: `${dir}/${name}`, text, bom: false, eol: 'lf', base: null }).catch(() => undefined);
    }
  } finally {
    await rpc(url, 'disconnect', { session_id: c.session_id });
  }
  return dir;
}

async function sshSession(page: Page, name = 'prod-web-01', host = 'sshd-password', user = 'tester', pass = PASS) {
  await addServer(page, { name, host, password: pass, user });
  await connectFirst(page);
  // the demo() call already trusted this host; the dialog itself is captured in G
  await page.getByTestId('hostkey-dialog').waitFor({ timeout: 3000 }).then(() => page.getByTestId('hostkey-accept').click()).catch(() => undefined);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await expect(page.getByTestId('path-input')).toHaveValue(user === 'root' ? '/root' : '/home/tester');
  await waitTerm(page, /\$ $|# $/m);
  await page.getByTestId('terminal').click();
  await page.keyboard.type("find ~ -maxdepth 2 -exec touch -d '2026-01-15 10:00:00' {} + ; clear");
  await page.keyboard.press('Enter');
  await page.waitForTimeout(600);
}

// ------------------------------------------------------------------------------------------------ A. vault screens
test('A. setup, unlock, lock, master password, damaged vault', async ({ page }) => {
  await boot(page);
  await step(page, 'setup screen', async () => {
    await expect(page.getByTestId('master1')).toBeVisible();
    await shot(page, 'setup', 'First start: create the master password');
  });
  await step(page, 'setup errors', async () => {
    await page.getByTestId('master1').fill('short');
    await page.getByTestId('master2').fill('short');
    await page.getByTestId('create').click();
    await shot(page, 'setup-too-short', 'Setup: password shorter than 8 characters');
    await page.getByTestId('master1').fill('correct horse battery');
    await page.getByTestId('master2').fill('another password');
    await page.getByTestId('create').click();
    await shot(page, 'setup-mismatch', 'Setup: passwords do not match');
  });
  await createVault(page, 'correct horse battery');
  await step(page, 'home empty', async () => {
    await shot(page, 'home-empty', 'Home tab, no servers yet (side panel + welcome)');
  });
  await step(page, 'lock + unlock', async () => {
    await page.getByTestId('lock').click();
    await expect(page.getByTestId('master')).toBeVisible();
    await shot(page, 'unlock', 'Lock screen: enter the master password');
    await page.getByTestId('master').fill('wrong password');
    await page.getByTestId('unlock').click();
    await expect(page.getByTestId('error')).toContainText('Wrong master password');
    await shot(page, 'unlock-wrong', 'Lock screen: wrong master password');
    await page.getByTestId('master').fill('correct horse battery');
    await page.getByTestId('unlock').click();
    await expect(page.getByTestId('server-list')).toBeVisible();
  });
  await step(page, 'change master', async () => {
    await page.getByTestId('change-master').click();
    await expect(page.getByTestId('cm-old')).toBeVisible();
    await shot(page, 'change-master', 'Dialog: change the master password');
    await page.getByTestId('cm-old').fill('wrong');
    await page.getByTestId('cm-new1').fill('new master password');
    await page.getByTestId('cm-new2').fill('new master password');
    await page.getByTestId('cm-ok').click();
    await expect(page.getByTestId('cm-error')).toContainText('Wrong master password');
    await shot(page, 'change-master-error', 'Change master password: wrong current password');
    await page.keyboard.press('Escape');
  });
});

test('A2. damaged vault.bin', async ({ page }) => {
  const d = await boot(page);
  await createVault(page, 'correct horse battery');
  await addServer(page, { name: 'Keep', host: '203.0.113.5', password: 'pw' });
  await page.getByTestId('change-master').click();
  await page.getByTestId('cm-old').fill('correct horse battery');
  await page.getByTestId('cm-new1').fill('correct horse battery');
  await page.getByTestId('cm-new2').fill('correct horse battery');
  await page.getByTestId('cm-ok').click().catch(() => undefined);
  await bridge!.stop();
  writeFileSync(join(d, 'vault.bin'), 'garbage');
  bridge = await startBridge(d);
  await page.goto(bridge.url);
  await step(page, 'damaged', async () => {
    await page.getByTestId('master').fill('correct horse battery');
    await page.getByTestId('unlock').click();
    await expect(page.getByTestId('error')).toContainText('damaged');
    await shot(page, 'vault-damaged', 'Unlock: vault.bin is damaged, restore from the backup offered');
  });
});

// ------------------------------------------------------------------------------------------------ B. home, forms, sections
test('B. home, server form, rail sections', async ({ page }) => {
  await boot(page);
  await createVault(page);
  await step(page, 'sections empty', async () => {
    for (const [id, name] of [['rail-sftp', 'sftp'], ['rail-scripts', 'scripts'], ['rail-notes', 'notes'], ['rail-terminals', 'terminals'], ['rail-folders', 'folders']] as const) {
      await page.getByTestId(id).click();
      await shot(page, `section-${name}-empty`, `Left rail: ${name} section (empty)`);
    }
    await page.getByTestId('rail-sessions').click();
  });
  await step(page, 'form new', async () => {
    await page.getByTestId('add').click();
    await shot(page, 'form-new', 'Server form (new, empty)');
    await page.getByTestId('f-name').fill('Prod server');
    await page.getByTestId('f-host').fill('-oProxyCommand=evil');
    await page.getByTestId('f-user').fill('root');
    await page.getByTestId('form-save').click();
    await shot(page, 'form-error', 'Server form: invalid address error');
    await page.getByTestId('f-host').fill('203.0.113.10');
    await page.getByTestId('f-port').fill('2200');
    await page.getByTestId('f-password').fill('S3cret-password');
    await page.getByTestId('eye').click();
    await shot(page, 'form-filled', 'Server form filled in, password shown with the eye');
    await page.getByTestId('f-usekey').check();
    await page.getByTestId('f-keypath').fill('~/.ssh/id_ed25519');
    await shot(page, 'form-key', 'Server form: key login (key box open)');
    await page.getByTestId('f-usekey').uncheck();
    await page.getByTestId('form-save').click();
    await expect(page.getByTestId('server-item')).toHaveCount(1);
  });
  await step(page, 'home with servers', async () => {
    for (const [name, host, user] of [['Web-01', '203.0.113.1', 'deploy'], ['DB-main', '203.0.113.2', 'postgres'], ['Staging', '203.0.113.3', 'root']]) {
      await page.getByTestId('tab-add').click();
      await page.getByTestId('f-name').fill(name);
      await page.getByTestId('f-host').fill(host);
      await page.getByTestId('f-user').fill(user);
      await page.getByTestId('f-password').fill('pw');
      await page.getByTestId('form-save').click();
    }
    await page.getByTestId('server-item').nth(1).locator('.srv-name').click();
    await shot(page, 'home-servers', 'Home: list of 4 servers in the side panel + cards, one selected');
    await page.getByTestId('server-item').nth(2).hover();
    await shot(page, 'home-server-hover', 'Server row under the mouse (hover buttons)');
    await page.getByTestId('search').fill('203.0.113.2');
    await shot(page, 'home-search', 'Search in the server list: one match');
    await page.getByTestId('search').fill('nonexistent');
    await shot(page, 'home-search-empty', 'Search in the server list: nothing found');
    await page.getByTestId('search').fill('');
  });
  await step(page, 'quick connect', async () => {
    await page.getByTestId('quick').fill('not an address');
    await page.getByTestId('quick').press('Enter');
    await expect(page.getByRole('alert')).toBeVisible();
    await shot(page, 'quick-invalid', 'Quick connect with an invalid address (alert)');
    await page.locator('.toast').first().waitFor({ state: 'detached', timeout: 12_000 }).catch(() => undefined); // toasts live 8 s: do not carry one into the next shot
    await page.getByTestId('quick').fill('');
  });
  await step(page, 'delete confirm', async () => {
    await page.getByTestId('server-item').nth(3).hover();
    await page.getByTestId('delete').nth(3).click();
    await expect(page.getByTestId('confirm')).toBeVisible();
    await shot(page, 'confirm-delete-server', 'Confirmation: delete a server');
    await page.getByTestId('confirm-cancel').click();
  });
  await step(page, 'icon picker', async () => {
    await page.getByTestId('server-item').first().hover();
    await page.getByTestId('server-item').first().getByTestId('server-icon').click();
    await shot(page, 'icon-picker', 'Icon picker for a server');
    await page.getByTestId('icon-bolt').click();
    await shot(page, 'icon-set', 'Server with a built-in icon');
  });
  await step(page, 'folder pick', async () => {
    await page.getByTestId('rail-folders').click();
    await page.getByTestId('folder-new').click();
    await shot(page, 'folder-name-prompt', 'Prompt: new folder name');
    await prompt(page, 'Production');
    await page.getByTestId('rail-sessions').click();
    const srv = page.getByTestId('server-item').nth(1);
    await srv.hover();
    await srv.getByTestId('in-folder').click();
    await shot(page, 'folder-pick', 'Dialog: put an item into a folder');
    await page.getByTestId('folder-pick-ok').click();
    await page.getByTestId('rail-folders').click();
    await shot(page, 'folders-tree', 'Folders section with one folder holding a server');
  });
  await step(page, 'sftp-only form', async () => {
    await page.getByTestId('rail-sftp').click();
    await page.getByTestId('sftp-new').click();
    await expect(page.getByTestId('sftp-only-note')).toBeVisible();
    await shot(page, 'form-sftp-only', 'Form: new SFTP-only connection');
    await page.getByTestId('f-name').fill('Files of the box');
    await page.getByTestId('f-host').fill('sshd-password');
    await page.getByTestId('f-user').fill('tester');
    await page.getByTestId('f-password').fill(PASS);
    await page.getByTestId('form-save').click();
    await shot(page, 'section-sftp', 'SFTP section with one connection');
  });
  await step(page, 'narrow', async () => {
    await page.setViewportSize({ width: 760, height: 460 });
    await page.getByTestId('rail-sessions').click();
    await shot(page, 'home-min-size', 'Home at the minimum window size 760x460');
    await page.setViewportSize({ width: 1280, height: 800 });
  });
});

// ------------------------------------------------------------------------------------------------ C. one SSH session
test('C. SSH session: terminal, explorer, editor, transfers, monitor, duplication', async ({ page }) => {
  await boot(page);
  await createVault(page);
  const dir = await demo(bridge!.url);
  await sshSession(page);
  await step(page, 'connect dialogs', async () => {
    /* the host key dialog was accepted in sshSession(); captured separately in G */
  });
  await step(page, 'main window', async () => {
    await page.getByTestId('path-input').fill(dir);
    await page.getByTestId('path-input').press('Enter');
    await expect(row(page, 'nginx.conf')).toBeVisible();
    await page.getByTestId('terminal').click();
    await page.keyboard.type(`cd ${dir} && clear && printf '\\033[1;36mprod-web-01\\033[0m  ' && echo 'Linux 6.1.0-ref' && touch -d '2026-01-15 10:00:00' . .. * && ls -la --color=always`);
    await page.keyboard.press('Enter');
    await page.waitForTimeout(2500);
    await shot(page, 'ssh-main', 'SSH tab: explorer + terminal with coloured ls + monitor bar');
  });
  await step(page, 'explorer states', async () => {
    await row(page, 'app.py').click();
    await shot(page, 'explorer-selected', 'Explorer: one file selected, status line');
    await row(page, 'static').click({ button: 'right' });
    await expect(page.getByTestId('ctx-menu')).toBeVisible();
    await shot(page, 'explorer-ctx-folder', 'Explorer: context menu of a folder');
    await closeMenu(page);
    await page.mouse.click(200, 700, { button: 'right' });
    await expect(page.getByTestId('ctx-menu')).toBeVisible();
    await shot(page, 'explorer-ctx-empty', 'Explorer: context menu of the empty area');
    await closeMenu(page);
    await row(page, 'app.py').click({ button: 'right' });
    await page.getByTestId('ctx-Permissions…').click();
    await shot(page, 'dialog-permissions', 'Dialog: permissions (chmod)');
    await page.keyboard.press('Escape');
    await page.getByTestId('sort-size').click();
    await shot(page, 'explorer-sorted', 'Explorer sorted by size (indicator)');
    await page.getByTestId('hidden-toggle').click();
    await shot(page, 'explorer-no-hidden', 'Explorer with hidden files switched off');
    await page.getByTestId('hidden-toggle').click();
    await row(page, 'notes.txt').click();
    await page.keyboard.press('Delete');
    await expect(page.getByTestId('confirm')).toBeVisible();
    await shot(page, 'confirm-delete-file', 'Confirmation: delete files');
    await page.getByTestId('confirm-cancel').click();
    await page.getByTestId('new-folder').click();
    await shot(page, 'prompt-new-folder', 'Prompt: new folder');
    await page.keyboard.press('Escape');
  });
  await step(page, 'editor', async () => {
    await row(page, 'nginx.conf').dblclick();
    await expect(page.getByTestId('editor')).toBeVisible();
    await page.waitForTimeout(700);
    await shot(page, 'editor-nginx', 'Editor: nginx config (syntax highlighting), side by side with the terminal');
    await page.locator('.cm-content').click();
    await page.keyboard.press('Control+End');
    await page.keyboard.type('# changed');
    await shot(page, 'editor-dirty', 'Editor: unsaved changes (dirty dot)');
    await page.getByTestId('ed-enc').click();
    await expect(page.getByTestId('enc-dialog')).toBeVisible();
    await shot(page, 'editor-encoding', 'Editor: encoding dialog');
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+f');
    await shot(page, 'editor-search', 'Editor: search panel (Ctrl+F)');
    await page.keyboard.press('Escape');
    await page.getByTestId(`pane-close-f:${dir}/nginx.conf`).click();
    await expect(page.getByTestId('confirm')).toBeVisible();
    await shot(page, 'confirm-unsaved', 'Confirmation: close the editor with unsaved changes');
    await page.getByTestId('confirm-ok').click();
    await row(page, 'app.py').dblclick();
    await page.waitForTimeout(700);
    await shot(page, 'editor-python', 'Editor: Python file');
    await page.getByTestId(`pane-close-f:${dir}/app.py`).click();
    await row(page, 'README.md').dblclick();
    await page.waitForTimeout(500);
    await shot(page, 'editor-markdown', 'Editor: Markdown file');
    await page.getByTestId(`pane-close-f:${dir}/README.md`).click();
  });
  await step(page, 'transfers', async () => {
    const local = fixedDir('up');
    cleanup.push(local);
    writeFileSync(join(local, 'app.py'), '# newer\nprint(1)\n');
    writeFileSync(join(local, 'big.bin'), Buffer.alloc(2_000_000, 1));
    freezeLocal(local);
    await page.getByTestId('upload').click();
    await shot(page, 'prompt-upload-picker', 'Upload: file picker (in the browser it degrades to a text prompt; the native dialog is not part of the UI)');
    await prompt(page, `${join(local, 'app.py')}|${join(local, 'big.bin')}`);
    await expect(page.getByTestId('conflict-dialog')).toBeVisible();
    await shot(page, 'conflict-dialog', 'Transfer conflict: replace / skip / keep both');
    await page.getByTestId('conflict-rename').click();
    for (let i = 0; i < 3; i++) {
      // a second file may ask too
      if (await page.getByTestId('conflict-dialog').waitFor({ timeout: 2500 }).then(() => true, () => false)) await page.getByTestId('conflict-rename').click();
    }
    await expect(row(page, 'app (1).py')).toBeVisible({ timeout: 20_000 });
    await page.waitForTimeout(800);
    await shot(page, 'transfers-done', 'Transfer queue with finished jobs');
    await row(page, 'static').click();
    await page.keyboard.press('Control+x');
    await shot(page, 'explorer-cut', 'Explorer: item cut to the clipboard');
    await page.keyboard.press('Escape');
  });
  await step(page, 'terminal states', async () => {
    const term = page.getByTestId('terminal');
    await term.click();
    await page.keyboard.press('Control+Shift+f');
    await expect(page.getByTestId('term-search')).toBeVisible();
    await page.getByTestId('term-search-input').fill('ls');
    await shot(page, 'terminal-search', 'Terminal: search bar (Ctrl+Shift+F) with a match');
    await page.keyboard.press('Escape');
    await term.click();
    await page.evaluate(() => {
      const dt = new DataTransfer();
      dt.setData('text', 'echo one\necho two\necho three\n');
      document.querySelector('.term-host')!.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    });
    await expect(page.getByTestId('paste-confirm')).toBeVisible();
    await shot(page, 'terminal-paste-warning', 'Terminal: multi-line paste warning (editable)');
    await page.getByTestId('paste-cancel').click();
  });
  await step(page, 'tab menus', async () => {
    await page.getByTestId('tab-s1').click({ button: 'right' });
    await expect(page.getByTestId('ctx-menu')).toBeVisible();
    await shot(page, 'tab-menu-ssh', 'Tab context menu of an SSH tab');
    await page.getByTestId('tabmenu-restart').click();
    await expect(page.getByTestId('restart-dialog')).toBeVisible();
    await shot(page, 'restart-dialog', 'Dialog: restart the terminal (files and explorer stay)');
    await page.getByTestId('restart-cancel').click();
  });
  await step(page, 'duplication', async () => {
    const term = page.getByTestId('terminal');
    await term.click();
    await page.keyboard.type(`cd /tmp && printf 'one\\n' > dupfile && tail -f dupfile`);
    await page.keyboard.press('Enter');
    await page.waitForTimeout(1500);
    await page.keyboard.press('Control+Shift+d');
    await expect(page.getByTestId('clone-dialog')).toBeVisible({ timeout: 30_000 });
    await shot(page, 'clone-dialog', 'Dialog: duplicate the terminal (what will be repeated)');
    await page.getByTestId('clone-ok').click();
    await expect(page.getByTestId('side-col')).toBeVisible();
    await page.waitForTimeout(6000);
    await shot(page, 'terminal-split', 'Terminal duplicated: second live shell on the right');
  });
  await step(page, 'monitor tab', async () => {
    await page.getByTestId('monitor-bar').first().click();
    await expect(page.getByTestId('monitor')).toBeVisible();
    await page.waitForTimeout(9000);
    await shot(page, 'monitor-cpu', 'Monitor tab: CPU (per-core charts, stats)');
    await page.getByTestId('md-cpu-total').click();
    await shot(page, 'monitor-cpu-total', 'Monitor: CPU, total chart mode');
    await page.getByTestId('md-cpu-total').click();
    await page.getByTestId('md-item-mem').click();
    await shot(page, 'monitor-memory', 'Monitor: memory');
    await page.locator('[data-testid^="md-item-disk-"]').first().click();
    await shot(page, 'monitor-disk', 'Monitor: disk');
    await page.locator('[data-testid^="md-item-net-"]').first().click();
    await shot(page, 'monitor-network', 'Monitor: network');
    await page.getByTestId('md-rate').selectOption('custom');
    await page.getByTestId('md-rate-ms').fill('50');
    await page.getByTestId('md-rate-ms').press('Enter');
    await shot(page, 'monitor-rate-error', 'Monitor: custom refresh rate below the minimum (error)');
    await page.getByTestId('md-rate').selectOption('2000');
    await page.getByTestId('pane-close-monitor').click();
  });
  await step(page, 'monitor column', async () => {
    await page.getByTestId('tab-s1').click();
    await page.getByTestId('mon-col-toggle').click();
    await page.waitForTimeout(3500);
    await shot(page, 'monitor-column', 'SSH tab with the monitor column open on the right');
    await page.getByTestId('mon-col').getByTestId('mon-col-pick').click();
    await shot(page, 'monitor-column-picker', 'Monitor column: choose indicators');
    await page.keyboard.press('Escape');
  });
  await step(page, 'session ended', async () => {
    const term = page.getByTestId('terminal');
    await term.click();
    await page.keyboard.press('Control+c');
    await page.keyboard.type('exit 3');
    await page.keyboard.press('Enter');
    await waitTerm(page, /Session ended, code 3/);
    await shot(page, 'terminal-session-ended', 'Terminal: session ended, Enter reconnects / Esc closes');
  });
});

// ------------------------------------------------------------------------------------------------ D. SFTP manager
test('D. SFTP manager', async ({ page }) => {
  await boot(page);
  await createVault(page);
  const dir = await demo(bridge!.url);
  await sshSession(page, 'Mgr');
  const local = fixedDir('sm');
  cleanup.push(local);
  mkdirSync(join(local, 'sub'));
  writeFileSync(join(local, 'only-here.txt'), 'x');
  writeFileSync(join(local, '.bashrc'), 'different');
  writeFileSync(join(local, 'sub', 'c.txt'), 'c');
  const bundle = join(local, 'bundle');
  mkdirSync(join(bundle, 'inner'), { recursive: true });
  for (const f of ['a.txt', 'b.txt']) writeFileSync(join(bundle, f), f);
  writeFileSync(join(bundle, 'inner', 'c.txt'), 'c');
  freezeLocal(local);
  await step(page, 'open manager', async () => {
    await page.getByTestId('sftp-open').click();
    await expect(page.getByTestId('sftp-manager')).toBeVisible({ timeout: 20_000 });
    const input = page.getByTestId('pane-local').getByTestId('path-input');
    await input.fill(local);
    await input.press('Enter');
    await page.getByTestId('pane-remote').getByTestId('path-input').fill(dir);
    await page.getByTestId('pane-remote').getByTestId('path-input').press('Enter');
    await page.waitForTimeout(800);
    await shot(page, 'sftp-manager', 'SFTP manager: two panes with trees, log, function keys');
  });
  await step(page, 'selection + keys', async () => {
    await page.getByTestId('pane-local').locator('[data-testid="explorer-row"][data-name="only-here.txt"]').click();
    await page.keyboard.press('Insert');
    await shot(page, 'sftp-selection', 'SFTP manager: selection marked with Insert, summary under the list');
    await page.keyboard.press('F7');
    await shot(page, 'sftp-new-folder', 'SFTP manager: F7 new folder prompt');
    await page.keyboard.press('Escape');
  });
  await step(page, 'compare + filter', async () => {
    await page.getByTestId('sm-compare').click();
    await page.waitForTimeout(500);
    await shot(page, 'sftp-compare', 'SFTP manager: folders compared (marks)');
    await page.getByTestId('sm-compare').click();
    await page.getByTestId('sm-filter').click();
    await page.getByTestId('pane-remote').getByTestId('filter-remote').fill('app');
    await shot(page, 'sftp-filter', 'SFTP manager: quick filter fields');
    await page.getByTestId('pane-remote').getByTestId('filter-remote').fill('');
    await page.getByTestId('sm-filter').click();
  });
  await step(page, 'copy + queue', async () => {
    await page.getByTestId('pane-local').locator('[data-testid="explorer-row"][data-name="only-here.txt"]').click();
    await page.keyboard.press('F5');
    if (await page.getByTestId('conflict-dialog').waitFor({ timeout: 3000 }).then(() => true, () => false)) {
      await shot(page, 'sftp-conflict', 'SFTP manager: the file already exists on the other side');
      await page.getByTestId('conflict-rename').click();
    }
    await page.getByTestId('sm-qtab-done').click().catch(() => undefined);
    await page.waitForTimeout(1500);
    await shot(page, 'sftp-queue', 'SFTP manager: transfer queue (done tab)');
    await page.getByTestId('pane-local').locator('[data-testid="explorer-row"][data-name="only-here.txt"]').click();
    await page.keyboard.press('F6');
    await shot(page, 'sftp-move-confirm', 'SFTP manager: F6 move confirmation (local original goes to the trash)');
    await page.keyboard.press('Escape');
    await page.getByTestId('pane-local').locator('[data-testid="explorer-row"][data-name="only-here.txt"]').click();
    await page.keyboard.press('F8');
    await shot(page, 'sftp-delete-confirm', 'SFTP manager: F8 delete confirmation');
    await page.keyboard.press('Escape');
  });
  await step(page, 'archive', async () => {
    const input = page.getByTestId('pane-local').getByTestId('path-input');
    await page.getByTestId('pane-local').locator('[data-testid="explorer-row"][data-name="bundle"]').click();
    await page.keyboard.press('F5');
    await expect(page.getByTestId('archive-dialog')).toBeVisible();
    await shot(page, 'sftp-archive-offer', 'Dialog: send a folder as one tar.gz');
    await page.getByTestId('archive-yes').click();
    await expect(page.getByTestId('unpack-dialog')).toBeVisible({ timeout: 30_000 });
    await shot(page, 'sftp-unpack', 'Dialog: unpack command (typed into the terminal only after a click)');
    await page.getByTestId('unpack-go').click().catch(() => undefined);
    await page.getByTestId('tab-sftp1').click().catch(() => undefined);
    await expect(input).toBeVisible();
  });
  await step(page, 'owner dialog', async () => {
    await page.getByTestId('pane-remote').locator('[data-testid="explorer-row"][data-name="app.py"]').click({ button: 'right' });
    await page.getByTestId('ctx-menu').getByText('Owner and group…').click();
    await shot(page, 'sftp-owner', 'Dialog: owner and group (names of the server suggested)');
    await page.keyboard.press('Escape');
  });
  await step(page, 'hide log/trees', async () => {
    await page.getByTestId('sm-toggle-log').click();
    await page.getByTestId('sm-toggle-trees').click();
    await shot(page, 'sftp-no-log-no-trees', 'SFTP manager with the log and the trees hidden');
    await page.getByTestId('sm-toggle-log').click();
    await page.getByTestId('sm-toggle-trees').click();
  });
  await step(page, 'tab menu', async () => {
    await page.getByTestId('tab-sftp1').click({ button: 'right' });
    await shot(page, 'tab-menu-sftp', 'Tab context menu of an SFTP manager tab');
    await page.keyboard.press('Escape');
  });
});

// ------------------------------------------------------------------------------------------------ E. local features
test('E. local terminals, scripts, notes, folders, local monitor', async ({ page }) => {
  const smi = fixedDir('smi');
  cleanup.push(smi);
  writeFileSync(join(smi, 'nvidia-smi'), `#!/bin/sh\ncase "$1" in\n  --query-gpu*) echo '0, NVIDIA GeForce RTX 4090, 92, 21914, 24564, 71, 312.45, 450.00, 64, 2535';;\n  --query-compute-apps*) echo '1, 20800';;\nesac\n`, { mode: 0o755 });
  await boot(page, {}, { D256SHELL_NVIDIA_SMI: join(smi, 'nvidia-smi') });
  await createVault(page);
  await step(page, 'terminals section', async () => {
    await page.getByTestId('rail-terminals').click();
    await expect(page.getByTestId('profile-item').first()).toBeVisible();
    await shot(page, 'section-terminals', 'Terminals section: local shell profiles; Home shows the shells');
    await page.getByTestId('profiles-edit').click();
    await page.getByTestId('prof-add').click();
    await page.getByTestId('prof-name-0').fill('My sh');
    await page.getByTestId('prof-prog-0').fill('/bin/sh');
    await shot(page, 'profiles-edit', 'Dialog: edit shell profiles');
    await page.getByTestId('prof-save').click();
  });
  await step(page, 'local terminal', async () => {
    await page.getByTestId('profile-item').first().dblclick();
    await expect(page.getByTestId('tab-local1')).toBeVisible();
    await page.getByTestId('local-terminal').click();
    await page.keyboard.type('echo local-$((20+22)); ls --color=always /');
    await page.keyboard.press('Enter');
    await waitTerm(page, /local-42/m, 'local-terminal');
    await page.waitForTimeout(1500);
    await shot(page, 'local-terminal', 'Local terminal with the local explorer on the left and the monitor bar');
    await page.getByTestId('mon-col-toggle').click();
    await page.waitForTimeout(3500);
    await shot(page, 'local-monitor-column', 'Local terminal with the monitor column (CPU, memory, video card)');
    await page.getByTestId('mon-col').getByTestId('mon-col-pick').click();
    await shot(page, 'local-monitor-picker', 'Local monitor column: indicator picker');
    await page.keyboard.press('Escape');
    await page.getByTestId('monitor-bar').first().click({ position: { x: 20, y: 5 } });
    await page.waitForTimeout(3500);
    await page.getByTestId('monitor').getByTestId('md-item-gpu-0').click();
    await shot(page, 'local-monitor-gpu', 'Monitor tab of this computer: video card');
    await page.getByTestId('monitor').getByTestId('md-item-procs').click();
    await page.waitForTimeout(2500);
    await shot(page, 'local-monitor-processes', 'Monitor tab of this computer: processes');
    await page.getByTestId('tab-local1').click();
    await page.getByTestId('tab-local1').click({ button: 'right' });
    await shot(page, 'tab-menu-local', 'Tab context menu of a local terminal');
    await page.keyboard.press('Escape');
    await page.getByTestId('tab-close-local1').click();
    await expect(page.getByTestId('confirm')).toBeVisible();
    await shot(page, 'confirm-close-running', 'Confirmation: close a running shell');
    await page.getByTestId('confirm-cancel').click();
  });
  await step(page, 'scripts', async () => {
    await page.getByTestId('tab-home').click();
    await page.getByTestId('rail-scripts').click();
    await page.getByTestId('sc-new').click();
    await shot(page, 'script-new-dialog', 'Dialog: new script (name + extension)');
    await page.getByTestId('sc-new-name').fill('hello');
    await page.getByTestId('sc-new-ext').selectOption('.sh');
    await page.getByTestId('sc-new-ok').click();
    await expect(page.getByTestId('script-editor')).toBeVisible();
    await page.locator('[data-testid="script-editor"] .cm-content').click();
    await page.keyboard.type('#!/bin/sh\necho from-script-$((1+2))\n');
    await page.keyboard.press('Control+s');
    await shot(page, 'script-editor', 'Script editor (saved, run button)');
    await page.getByTestId('sc-enc').click();
    await shot(page, 'script-encoding', 'Script editor: encoding dialog');
    await page.keyboard.press('Escape');
    await page.getByTestId('sc-run').click();
    await page.waitForTimeout(2500);
    await shot(page, 'script-running', 'A script running in its own tab');
    await page.getByTestId('tab-home').click();
    if (!(await page.getByTestId('sc-link').isVisible())) await page.getByTestId('rail-scripts').click();
    if (!(await page.getByTestId('sc-link').isVisible())) await page.getByTestId('rail-scripts').click();
    const f = join(smi, 'tool.sh');
    writeFileSync(f, 'echo linked\n');
    await page.getByTestId('sc-link').click();
    await prompt(page, f);
    await rpc(bridge!.url, 'script_create', { name: 'svc.sh', text: 'echo hi\n' });
    await page.getByTestId('rail-sessions').click();
    await page.getByTestId('rail-scripts').click();
    await shot(page, 'scripts-list', 'Scripts section: own script, linked file (link mark), another script');
  });
  await step(page, 'notes', async () => {
    await page.getByTestId('rail-notes').click();
    await page.getByTestId('note-new').click();
    await page.getByTestId('note-title').fill('VPS notes');
    await page.locator('[data-testid="note-editor"] .cm-content').click();
    await page.keyboard.type('Remember: rotate the keys every 90 days.');
    await expect(page.getByTestId('note-status')).toHaveText('Saved', { timeout: 10_000 });
    await shot(page, 'note-editor', 'Note editor (saved automatically)');
    await page.getByTestId('rail-notes').click();
    await shot(page, 'section-notes', 'Notes section with one note');
  });
  await step(page, 'folders with items', async () => {
    await page.getByTestId('rail-folders').click();
    await page.getByTestId('folder-new').click();
    await prompt(page, 'Songs');
    await shot(page, 'folders-one', 'Folders section: one empty folder');
  });
});

// ------------------------------------------------------------------------------------------------ F. settings, themes, about
test('F. settings, themes, schemes, about, updates', async ({ page }) => {
  const GH = 'https://api.github.com/repos/dest1256/d256-Shell/releases/latest';
  await page.route(GH, (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', headers: { 'access-control-allow-origin': '*' }, body: JSON.stringify({ tag_name: 'v99.0.0', html_url: 'https://github.com/dest1256/d256-Shell/releases/tag/v99.0.0' }) }),
  );
  await boot(page);
  await createVault(page);
  await step(page, 'update banner', async () => {
    await expect(page.getByTestId('update-banner')).toBeVisible();
    await shot(page, 'update-banner', 'Banner: a newer version is available (never installed)');
    await page.getByTestId('update-hide').click();
  });
  await step(page, 'settings tabs', async () => {
    await openSettings(page);
    for (const id of ['general', 'appearance', 'terminal', 'files', 'monitor', 'security', 'about']) {
      await settingsTab(page, id);
      if (id === 'appearance') await page.waitForTimeout(1500); // the terminal scheme list is built after the tab opens
      await shot(page, `settings-${id}`, `Settings: ${id} tab`);
    }
    await settingsTab(page, 'appearance');
    await page.getByTestId('scheme-find').fill('light');
    await shot(page, 'settings-scheme-search', 'Settings: terminal scheme search "light"');
    await page.getByTestId('scheme-find').fill('');
    await page.getByTestId('theme-nord').click();
    await shot(page, 'settings-theme-nord-preview', 'Settings: theme Nord previewed at once');
    await page.getByTestId('theme-light').click();
    await shot(page, 'settings-theme-light-preview', 'Settings: light theme previewed');
    await page.getByTestId('theme-dracula').click().catch(() => undefined);
    await page.getByTestId('set-theme-match').check();
    await shot(page, 'settings-theme-match-scheme', 'Settings: program colours taken from the terminal scheme');
    await page.getByTestId('set-theme-match').uncheck();
    await settingsTab(page, 'general');
    await page.getByTestId('update-check').click();
    await page.waitForTimeout(600);
    await shot(page, 'settings-update-check', 'Settings: "Check now" result');
    await closeSettings(page);
  });
  await step(page, 'about', async () => {
    await openSettings(page);
    await settingsTab(page, 'about');
    await page.getByTestId('open-about').click();
    await shot(page, 'about', 'About dialog');
    await page.getByTestId('open-licenses').click();
    await shot(page, 'licenses', 'Open-source licences text');
    await page.getByTestId('licenses-close').click();
    await page.getByTestId('about-close').click();
    await closeSettings(page);
  });
  await step(page, 'languages', async () => {
    for (const [code, word] of [['ru', 'Настройки'], ['de', 'Einstellungen'], ['ja', '設定'], ['zh-CN', '设置']] as const) {
      await rpc(bridge!.url, 'set_settings', { language: code });
      await page.reload();
      await expect(page.getByRole('button', { name: word })).toBeVisible({ timeout: 10_000 });
      await shot(page, `language-${code}`, `Home in language ${code}`);
    }
    await rpc(bridge!.url, 'set_settings', { language: 'en' });
    await page.reload();
  });
  await step(page, 'tabs left', async () => {
    await rpc(bridge!.url, 'set_settings', { tabs_position: 'left' });
    const p2 = await page.context().newPage(); // a fresh page: reloading the old one while the core re-reads settings is flaky
    await p2.goto(bridge!.url);
    await expect(p2.getByTestId('open-tabs')).toBeVisible();
    await shot(p2, 'tabs-left', 'Layout with the tabs in a column on the left');
    await rpc(bridge!.url, 'set_settings', { tabs_position: 'top' });
    await p2.close();
  });
});

// ------------------------------------------------------------------------------------------------ G. dialogs and errors
test('G. host key, passwords, 2FA, key errors, no SFTP, cancel', async ({ page }) => {
  await boot(page);
  await createVault(page);
  await step(page, 'host key + wrong password', async () => {
    await addServer(page, { name: 'WrongPw', host: 'sshd-password', password: 'old-wrong-password' });
    await connectFirst(page);
    await expect(page.getByTestId('hostkey-dialog')).toBeVisible();
    await shot(page, 'hostkey-dialog', 'Dialog: unknown server key (fingerprint, accept / reject)');
    await page.getByTestId('hostkey-accept').click();
    await expect(page.getByTestId('wrong-password')).toBeVisible();
    await shot(page, 'wrong-password', 'Dialog: saved password was rejected (one attempt only)');
    await page.getByTestId('retry-password').fill(PASS);
    await page.getByTestId('retry-ok').click();
    await expect(page.getByTestId('tab-s1')).toBeVisible();
    await page.getByTestId('tab-close-s1').click();
    await page.getByTestId('confirm-ok').click();
  });
  await step(page, 'connecting + cancel', async () => {
    await page.getByTestId('tab-home').click();
    await addServer(page, { name: 'Dead', host: '10.255.255.1', password: 'x' });
    await page.getByTestId('server-item').filter({ hasText: 'Dead' }).dblclick();
    await expect(page.getByTestId('connecting')).toBeVisible();
    await shot(page, 'connecting', 'Connecting… (cancel available)');
    await page.getByTestId('connect-cancel').click();
  });
  await step(page, 'test connection', async () => {
    await page.getByTestId('add').click();
    await page.getByTestId('f-name').fill('Check');
    await page.getByTestId('f-host').fill('sshd-password');
    await page.getByTestId('f-user').fill('tester');
    await page.getByTestId('f-password').fill(PASS);
    await page.getByTestId('form-test').click();
    await expect(page.getByRole('alert').filter({ hasText: 'Connection successful' })).toBeVisible({ timeout: 20_000 });
    await shot(page, 'form-test-ok', 'Server form: "Test connection" succeeded');
    await page.locator('.toast').first().waitFor({ state: 'detached', timeout: 12_000 }).catch(() => undefined); // toasts live 8 s: do not carry one into the next shot
    await page.getByTestId('f-host').fill('sshd-password');
    await page.getByTestId('f-password').fill('bad');
    await page.getByTestId('form-test').click();
    await page.waitForTimeout(2500);
    await shot(page, 'form-test-fail', 'Server form: "Test connection" failed');
    await page.locator('.toast').first().waitFor({ state: 'detached', timeout: 12_000 }).catch(() => undefined); // toasts live 8 s: do not carry one into the next shot
    await page.keyboard.press('Escape');
    await page.getByTestId('form-cancel').click().catch(() => undefined);
  });
  await step(page, '2FA', async () => {
    await page.getByTestId('tab-home').click();
    await addServer(page, { name: '2FA', host: 'sshd-2fa', password: PASS });
    await page.getByTestId('server-item').filter({ hasText: '2FA' }).dblclick();
    await acceptHostKey(page);
    await expect(page.getByTestId('prompt-dialog')).toBeVisible();
    await shot(page, 'prompt-2fa', 'Dialog: verification code (two-factor)');
    await page.getByTestId('prompt-input').fill(totp());
    await page.getByTestId('prompt-ok').click();
    await expect(page.getByTestId('tab-s1').or(page.getByTestId('tab-s2')).first()).toBeVisible();
    // the terminal's own login asks for the code again
    await expect(page.getByTestId('prompt-dialog')).toBeVisible({ timeout: 25_000 });
    await shot(page, 'prompt-2fa-terminal', 'Dialog: second verification code (the terminal logs in separately)');
    await page.getByTestId('prompt-input').fill(totp());
    await page.getByTestId('prompt-ok').click();
  });
  await step(page, 'no sftp', async () => {
    await page.getByTestId('tab-home').click();
    await addServer(page, { name: 'NoSftp', host: 'sshd-nosftp', password: PASS });
    await page.getByTestId('server-item').filter({ hasText: 'NoSftp' }).dblclick();
    await acceptHostKey(page);
    await expect(page.getByTestId('sftp-unavailable')).toBeVisible({ timeout: 25_000 });
    await page.waitForTimeout(1500);
    await shot(page, 'no-sftp', 'SSH tab on a server without SFTP: the file panel explains why, the terminal works');
  });
  await step(page, 'key errors', async () => {
    await page.getByTestId('tab-home').click();
    await page.getByTestId('add').click();
    await page.getByTestId('f-name').fill('Bad key');
    await page.getByTestId('f-host').fill('sshd-key');
    await page.getByTestId('f-user').fill('tester');
    await page.getByTestId('f-usekey').check();
    await page.getByTestId('f-keypath').fill('/testkeys/id_putty.ppk');
    await page.getByTestId('form-test').click();
    await page.getByTestId('hostkey-dialog').waitFor({ timeout: 10_000 }).then(() => shot(page, 'hostkey-dialog-key-test', 'Host key question during "Test connection"')).catch(() => undefined);
    await page.getByTestId('hostkey-accept').click().catch(() => undefined);
    await expect(page.getByTestId('error-message')).toContainText('.ppk', { timeout: 15_000 });
    await shot(page, 'error-dialog-ppk', 'Error dialog: PuTTY .ppk key is not supported');
    await page.getByTestId('error-ok').click();
    await page.getByTestId('f-keypath').fill('/testkeys/id_other');
    await page.getByTestId('form-test').click();
    await expect(page.getByTestId('error-message')).toContainText('did not accept', { timeout: 15_000 });
    await shot(page, 'error-dialog-key-rejected', 'Error dialog: the server did not accept the private key');
    await page.getByTestId('error-ok').click();
    await page.getByTestId('f-keypath').fill('');
    await page.getByTestId('f-keytext').fill('this is not a key');
    await page.getByTestId('form-save').click();
    await shot(page, 'form-key-invalid', 'Server form: pasted text is not a private key');
    await page.getByTestId('form-cancel').click();
  });
  await step(page, 'passphrase', async () => {
    await page.getByTestId('add').click();
    await page.getByTestId('f-name').fill('Ask');
    await page.getByTestId('f-host').fill('sshd-key');
    await page.getByTestId('f-user').fill('tester');
    await page.getByTestId('f-usekey').check();
    await page.getByTestId('f-keypath').fill('/testkeys/id_enc');
    await page.getByTestId('form-save').click();
    await page.getByTestId('server-item').filter({ hasText: 'Ask' }).dblclick();
    await expect(page.getByTestId('prompt-dialog')).toBeVisible({ timeout: 25_000 });
    await shot(page, 'prompt-passphrase', 'Dialog: key passphrase (masked)');
    await page.getByTestId('prompt-cancel').click().catch(() => page.keyboard.press('Escape'));
  });
});

// ------------------------------------------------------------------------------------------------ H. server key changed
test('H. server key changed, restore tabs', async ({ page }) => {
  const d = await boot(page);
  await createVault(page);
  await step(page, 'key changed', async () => {
    await addServer(page, { name: 'Other', host: 'sshd-otherkey', password: PASS });
    await connectFirst(page);
    await acceptHostKey(page);
    await expect(page.getByTestId('tab-s1')).toBeVisible();
    await page.getByTestId('tab-close-s1').click();
    await page.getByTestId('confirm-ok').click();
    const kh = join(d, 'known_hosts');
    const fs = await import('node:fs');
    fs.writeFileSync(kh, fs.readFileSync(kh, 'utf8').replace('sshd-otherkey', 'sshd-password'));
    await addServer(page, { name: 'Victim', host: 'sshd-password', password: PASS });
    await page.getByTestId('server-item').filter({ hasText: 'Victim' }).dblclick();
    await expect(page.getByTestId('hostkey-changed')).toBeVisible();
    await shot(page, 'hostkey-changed', 'Warning: the server key changed, the connection was NOT made');
    await page.getByTestId('changed-replace').click();
    await expect(page.getByTestId('confirm')).toBeVisible();
    await shot(page, 'hostkey-changed-replace-confirm', 'Second confirmation before replacing a changed key');
    await page.getByTestId('confirm-cancel').click();
  });
});
