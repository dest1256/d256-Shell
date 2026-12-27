// End to end on Windows (CI): the built program with its real window opens a terminal through the system ssh.exe and gets
// a prompt of the shell. xterm.js answers ConPTY here, as on the machine of a user, not a test harness.
//   node e2e/window-terminal.mjs path\to\d256Shell.exe
// The program is started from a folder of its own (portable mode) with the debugging port of WebView2; Playwright attaches
// to it. Only the process started here is stopped. The server is the throw-away sshd of the runner
// (scripts/ci/setup-win-sshd.ps1): D256_WIN_SSH_USER / D256_WIN_SSH_PASS. The password is typed into the window and is
// printed nowhere.
// Without a path: D256_PAGE_URL is opened in a browser instead (devbridge and a test server), to check the steps of this
// script where there is no WebView2; D256_CHECK_HOST names the server.
import { chromium } from '@playwright/test';
import { execFileSync, spawn } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const exe = process.argv[2];
const user = process.env.D256_WIN_SSH_USER;
const password = process.env.D256_WIN_SSH_PASS;
const host = process.env.D256_CHECK_HOST ?? '127.0.0.1';
if (!user || !password) throw new Error('D256_WIN_SSH_USER / D256_WIN_SSH_PASS are not set');

const PORT = 9223;
const T = 60_000;
// cmd.exe: `C:\Users\name>`; the check of the script itself runs against a POSIX shell
const PROMPT = exe ? /[A-Za-z]:\\[^\n]*>/ : /\$ *$/m;
const COMMAND = exe ? 'echo d256win-%USERNAME%' : 'echo d256win-$USER';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** ssh, console hosts and the program, with their parents. */
function processes() {
  if (!exe) return '';
  const script =
    "Get-CimInstance Win32_Process | Where-Object { $_.Name -in 'ssh.exe','conhost.exe','OpenConsole.exe','d256Shell.exe' } | " +
    "ForEach-Object { '{0} <- {1}  {2}  {3}' -f $_.ProcessId,$_.ParentProcessId,$_.Name,$_.CommandLine }";
  return execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8' });
}

let program;
let browser;

async function openPage() {
  if (!exe) {
    browser = await chromium.launch();
    const page = await browser.newPage();
    await page.goto(process.env.D256_PAGE_URL);
    return page;
  }
  const dir = mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), 'd256-window-'));
  mkdirSync(join(dir, 'data'));
  copyFileSync(exe, join(dir, 'd256Shell.exe'));
  program = spawn(join(dir, 'd256Shell.exe'), [], {
    stdio: 'ignore',
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` },
  });
  console.log(`started the program, pid ${program.pid}`);
  for (const t = Date.now(); Date.now() - t < T; await sleep(500)) {
    if (program.exitCode !== null) throw new Error(`the program ended with code ${program.exitCode}`);
    browser ??= await chromium.connectOverCDP(`http://127.0.0.1:${PORT}`).catch(() => undefined);
    const page = browser?.contexts()[0]?.pages()[0];
    if (page) return page;
  }
  throw new Error(`no page of the program on the debugging port ${PORT}`);
}

/** The whole buffer of the terminal as text. */
const buffer = (page) =>
  page.evaluate(() => {
    const t = document.querySelector('[data-testid="terminal"]')?.__term;
    if (!t) return '';
    const b = t.buffer.active;
    const out = [];
    for (let i = 0; i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? '');
    return out.join('\n').trimEnd();
  });

async function waitFor(page, what, re) {
  let text = '';
  for (const t = Date.now(); Date.now() - t < T; await sleep(200)) {
    text = await buffer(page);
    if (re.test(text)) return text;
  }
  throw new Error(`timeout waiting for ${what}. Terminal:\n${JSON.stringify(text)}\nProcesses:\n${processes()}`);
}

async function secret(page, testid, value) {
  await page.getByTestId(testid).focus();
  await page.keyboard.insertText(value); // fill() would name the value in the log of a failed call
}

let page;
try {
  page = await openPage();
  page.setDefaultTimeout(T);
  const master = 'ci-window-master';
  await secret(page, 'master1', master);
  await secret(page, 'master2', master);
  await page.getByTestId('create').click();
  await page.getByTestId('tab-home').click();
  await page.getByTestId('add').click();
  await page.getByTestId('f-name').fill('window');
  await page.getByTestId('f-host').fill(host);
  await page.getByTestId('f-user').fill(user);
  await secret(page, 'f-password', password);
  await page.getByTestId('form-save').click();
  await page.getByTestId('server-item').first().dblclick();
  await page.getByTestId('hostkey-accept').click();
  await page.getByTestId('terminal').waitFor();

  const first = await waitFor(page, 'the prompt', PROMPT);
  console.log(`prompt: ${JSON.stringify(first.slice(-300))}`);
  await page.getByTestId('terminal').click();
  await page.keyboard.type(COMMAND);
  await page.keyboard.press('Enter');
  await waitFor(page, 'the output of the command', new RegExp(`d256win-${user}`));

  if (exe) {
    // the terminal of this run really is ssh.exe under the program, not the built-in client
    const list = processes();
    console.log(list);
    if (!new RegExp(`<- ${program.pid}\\s+ssh\\.exe`, 'i').test(list)) throw new Error('no ssh.exe of the program: the terminal does not run through it');
  }
  console.log('OK: the terminal through the system ssh shows a prompt and runs a command');
} finally {
  if (page) {
    mkdirSync('ci-logs', { recursive: true });
    await page.screenshot({ path: `ci-logs/window-terminal-${process.arch}.png` }).catch(() => undefined);
  }
  await browser?.close().catch(() => undefined);
  if (program && program.exitCode === null) execFileSync('taskkill', ['/T', '/F', '/PID', String(program.pid)], { stdio: 'ignore' });
}
