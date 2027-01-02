// The app on a running emulator (in the emulator container, after scripts/android/emulator.sh and `adb install` of the
// debug APK): the page is driven through the WebView, the system (keyboard, Back, Home, rotation, network, the system
// chooser) through adb. Steps run in the order given; each is its own check.
//   node e2e/android-emulator.mjs vault connect terminal ...      SSH_HOST=<address of the test sshd>
import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { _android } = require('playwright');

const PKG = 'com.dest1256.d256shell.test';
const ACTIVITY = `${PKG}/com.dest1256.d256shell.MainActivity`;
const HOST = process.env.SSH_HOST;
const MASTER = 'emulator-master-pass'; // of the throw-away vault of the emulator

const adb = (...a) => execFileSync('adb', a, { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 });
const sh = (cmd) => adb('shell', cmd);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = (name) => execFileSync('bash', ['scripts/android/shot.sh', name]);
const api34 = () => Number(sh('getprop ro.build.version.sdk')) >= 30;

async function until(what, fn, timeout = 20_000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try {
      last = await fn();
      if (last) return last;
    } catch (e) {
      last = e.message;
    }
    await sleep(300);
  }
  throw new Error(`timed out: ${what} (last: ${String(last).slice(0, 300)})`);
}

// ------------------------------------------------------------------ the system's own windows

function nodes() {
  // uiautomator is killed now and then (a busy window): ask again
  for (let i = 0; ; i++) {
    try {
      sh('rm -f /sdcard/ui.xml; uiautomator dump --compressed /sdcard/ui.xml');
      break;
    } catch (e) {
      if (i === 7) throw e;
      execFileSync('sleep', ['2']);
    }
  }
  const xml = adb('exec-out', 'cat', '/sdcard/ui.xml');
  return [...xml.matchAll(/<node [^>]*>/g)].map(([n]) => {
    const get = (k) => n.match(new RegExp(` ${k}="([^"]*)"`))?.[1] ?? '';
    const [x1, y1, x2, y2] = get('bounds').match(/\d+/g)?.map(Number) ?? [0, 0, 0, 0];
    return { cls: get('class'), top: y1, left: x1, text: get('text'), desc: get('content-desc'), id: get('resource-id'), pkg: get('package'), x: (x1 + x2) >> 1, y: (y1 + y2) >> 1 };
  });
}

const find = (re) => nodes().find((n) => re.test(n.text) || re.test(n.desc));

async function tap(re, timeout = 15_000) {
  const n = await until(`${re} on the screen`, () => find(re), timeout);
  sh(`input tap ${n.x} ${n.y}`);
  await sleep(900);
  return n;
}

const tapIfThere = async (re) => {
  const n = find(re);
  if (n) {
    sh(`input tap ${n.x} ${n.y}`);
    await sleep(900);
  }
  return !!n;
};

// ------------------------------------------------------------------ the page

const connectDevice = async () => (await _android.devices({ omitDriverInstall: true }))[0];
let device = await connectDevice();
let page;
/** The page that is on the screen. A window made again has a new one, which the connection to the old does not show. */
async function attach() {
  await until(
    'the page of the app',
    async () => {
      const view = await device.webView({ pkg: PKG }, { timeout: 30_000 });
      const p = await view.page();
      const shown = p.evaluate(() => document.visibilityState === 'visible').catch(() => false);
      if (!p.isClosed() && (await Promise.race([shown, sleep(3000).then(() => false)]))) {
        page = p;
        page.setDefaultTimeout(20_000);
        return true;
      }
      await device.close();
      device = await connectDevice();
      return false;
    },
    60_000,
  );
}

// several sessions may be open (keys, jump, who): the hidden ones stay in the page, only what is shown is used
const id = (t) => page.locator(`[data-testid="${t}"]:visible`).first();
/** Back to the open session when the list of servers is shown. */
const session = async () => {
  await attach();
  // right after a change of the screen's size neither may be there yet
  await until('a session or the list', async () => (await id('view-term').isVisible()) || (await id('server-item').isVisible()), 30_000);
  if (await id('view-term').isVisible()) return;
  await serverItem('Test server').click();
  await id('view-term').waitFor();
};

/** A finger on an element of the page, through Android (the phone keyboard only opens to a real touch). `hold`: ms. */
async function finger(locator, hold = 0) {
  const box = await locator.boundingBox();
  if (!box) throw new Error('nothing to touch');
  // the page starts below the status bar (MainActivity pads it by the system bars); its own tree is too deep for
  // uiautomator, which is used for the windows of the system only
  const view = { left: 0, top: Number(/type=statusBars[^\n]*?frame=\[0,0\]\[\d+,(\d+)\]/.exec(sh('dumpsys window'))?.[1] ?? 0) };
  const dpr = await page.evaluate(() => devicePixelRatio);
  const x = Math.round(view.left + (box.x + box.width / 2) * dpr);
  const y = Math.round(view.top + (box.y + box.height / 2) * dpr);
  sh(hold ? `input swipe ${x} ${y} ${x} ${y} ${hold}` : `input tap ${x} ${y}`);
  await sleep(600);
}
const terminalText = () =>
  page.evaluate(() => {
    const e = [...document.querySelectorAll('.m-session')].find((s) => s.style.display !== 'none')?.querySelector('[data-testid="terminal"]');
    const b = e?.__term?.buffer.active;
    return b ? Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').join('\n') : '';
  });
const inTerminal = (text, timeout) => until(`"${text}" in the terminal`, async () => (await terminalText()).includes(text), timeout);
/** What the phone keyboard would send: through Android's input, not through the page. `%s` is a space. */
const type = (text) => sh(`input text '${text.replaceAll(' ', '%s')}'`);
const enter = () => sh('input keyevent KEYCODE_ENTER');
const run = (cmd) => (type(cmd), enter());
const keyboardShown = () => /mInputShown=true/.test(sh('dumpsys input_method'));
const focused = () => sh('dumpsys window | grep mCurrentFocus');

// ------------------------------------------------------------------ more servers

const KEY_HOST = process.env.KEY_HOST;
const JUMP_HOST = process.env.JUMP_HOST;

/** Back to the list of servers, whatever page is open. */
async function toList() {
  await attach();
  for (let i = 0; i < 6 && !(await page.getByTestId('this-phone').first().isVisible()); i++) {
    if (await page.getByTestId('back').first().isVisible()) await id('back').click();
    else await page.evaluate(() => window.__d256Back?.());
    await sleep(700);
  }
  await page.getByTestId('this-phone').first().waitFor();
}

const serverItem = (name) => page.getByTestId('server-item').filter({ hasText: name }).first();

/** The form of a new server; `more` fills what is special about it before it is saved. */
async function newServer(name, host, more) {
  await toList();
  if (await serverItem(name).count()) return false;
  await id('add').click();
  await id('add-server').click();
  await id('f-name').fill(name);
  await id('f-host').fill(host);
  await id('f-user').fill('tester');
  await more?.();
  await id('form-save').click();
  await serverItem(name).waitFor();
  return true;
}

/** Connect and answer what is asked; `answers`: by a word of the question. Resolves with the questions asked. */
async function open(name, answers = {}) {
  await serverItem(name).click();
  const asked = [];
  const end = Date.now() + 60_000;
  while (Date.now() < end) {
    await sleep(700);
    if (await page.getByTestId('hostkey-accept').count()) await id('hostkey-accept').click();
    else if (await page.getByTestId('prompt-dialog').count()) {
      const text = await id('prompt-text').innerText();
      asked.push(text);
      const word = Object.keys(answers).find((w) => text.includes(w));
      if (word === undefined) throw new Error(`an unexpected question: ${text}`);
      await id('prompt-input').fill(answers[word]);
      await id('prompt-ok').click();
    } else if ((await terminalText()).includes('$')) {
      await sleep(1000);
      await tapIfThere(/^allow$/i);
      return asked;
    }
  }
  throw new Error(`no shell on ${name}`);
}

/** Put the cursor into the terminal of the shown session and run a command through Android's input. */
async function inShell(command) {
  await id('view-term').click();
  await finger(page.locator('.m-session:visible .term-host').first());
  run(command);
}

const moreSteps = {
  /** Keys read from a file of the phone into the vault; one of them has a passphrase that is asked for. */
  async keys() {
    const take = (file) => async () => {
      await id('f-usekey').check();
      await id('f-keyload').scrollIntoViewIfNeeded();
      await id('f-keyload').click();
      await until('the system chooser', () => /documentsui/.test(focused()));
      await sleep(3000);
      const name = new RegExp(`^${file}$`);
      if (!find(name)) {
        await tap(/Show roots/);
        await tap(/^Downloads$/);
      }
      await tap(name);
      await tapIfThere(/^(Select|Open)$/i);
      await attach();
      await until('the key in the form', async () => (await id('f-keytext').inputValue()).includes('PRIVATE KEY') || (await page.getByTestId('key-stored-note').count()));
      shot(`16-key-form-${file}`);
    };
    await newServer('Key login', KEY_HOST, take('id_ed25519'));
    const asked = await open('Key login');
    if (asked.length) throw new Error(`a key without a passphrase asked: ${asked}`);
    await inShell('echo via-key-$((40+2))');
    await inTerminal('via-key-42');
    await newServer('Locked key', KEY_HOST, take('id_enc'));
    const questions = await open('Locked key', { passphrase: 'keypass', Passphrase: 'keypass' });
    if (!questions.length) throw new Error('the passphrase was not asked for');
    await inShell('echo via-locked-$((40+3))');
    await inTerminal('via-locked-43');
  },

  /** A server that only another one reaches (`-J`). */
  async jump() {
    await newServer('Behind a jump', 'sshd-inner', async () => {
      await id('f-password').fill('innerpass');
      await id('f-args').fill(`-J tester@${JUMP_HOST}`);
    });
    const asked = await open('Behind a jump', { [JUMP_HOST]: 'testpass', 'sshd-jump': 'testpass' });
    console.log('  asked:', asked.join(' | '));
    await inShell('echo inner-$(id -un)-$((6*6))');
    await inTerminal('inner-tester-36');
    await id('view-files').click();
    await page.locator('.m-session:visible [data-testid="explorer-row"]').first().waitFor({ timeout: 30_000 });
    shot('17-jump-files');
    await id('view-term').click();
  },

  /** "Who uses it" of a folder a process of the server holds. */
  async who() {
    await toList();
    await serverItem('Test server').click();
    if (!(await id('view-term').isVisible())) await open('Test server');
    await inShell('mkdir -p ~/d256-held && : > ~/d256-held/log && (setsid sleep 7791 < ~/d256-held/log > /dev/null 2>&1 &)');
    await sleep(1000);
    await id('view-files').click();
    await page.getByRole('button', { name: /^Refresh/ }).first().click();
    const row = page.locator('.m-session:visible [data-testid="explorer-row"][data-name="d256-held"]').first();
    await sleep(2000);
    await row.scrollIntoViewIfNeeded();
    await sleep(500);
    await finger(row, 900);
    await page.locator('.ctx-item', { hasText: /^Who uses it/ }).first().click();
    await page.getByTestId('who-row').filter({ hasText: 'sleep' }).first().waitFor({ timeout: 30_000 });
    shot('18-who-uses');
    await page.getByTestId('who-row').filter({ hasText: 'sleep' }).first().getByTestId('who-end').click();
    await sleep(1000);
    shot('19-who-confirm');
    // the confirmation of the task manager
    const ok = page.locator('[role="dialog"] button.danger, [role="dialog"] button.primary').last();
    await ok.click();
    await until('the process is gone', async () => !(await page.getByTestId('who-row').filter({ hasText: 'sleep' }).count()), 30_000);
    await page.evaluate(() => window.__d256Back?.());
    await sleep(700);
    await id('view-term').click();
    await inShell('rm -rf ~/d256-held');
  },
};

const steps = {
  async vault() {
    await attach();
    if (await page.getByTestId('master1').count()) {
      await id('master1').fill(MASTER);
      await id('master2').fill(MASTER);
      await id('create').click();
    } else if (await page.getByTestId('master').count()) {
      await id('master').fill(MASTER);
      await id('unlock').click();
    }
    await page.getByTestId('add').first().waitFor();
    // a screen without a password: screenshots are allowed again
    await until('screenshots allowed', async () => (await page.evaluate(() => document.documentElement.dataset.secure)) === '0');
  },

  async server() {
    await attach();
    if (await page.getByTestId('server-item').count()) return;
    await id('add').click();
    await id('add-server').click();
    await id('f-name').fill('Test server');
    await id('f-host').fill(HOST);
    await id('f-user').fill('tester');
    await id('f-password').fill('testpass');
    await until('screenshots forbidden with a password field', async () => (await page.evaluate(() => document.documentElement.dataset.secure)) === '1');
    await id('form-save').click();
    await id('server-item').waitFor();
    shot('02-servers');
  },

  async connect() {
    await attach();
    await id('server-item').click();
    await until('host key or session', async () => (await page.getByTestId('hostkey-accept').count()) || (await page.getByTestId('session').count()));
    if (await page.getByTestId('hostkey-accept').count()) await id('hostkey-accept').click();
    await inTerminal('$', 30_000);
    // Android 13+ asks about notifications when the first session opens
    await sleep(1500);
    await tapIfThere(/^allow$/i);
  },

  async terminal() {
    await attach();
    await finger(page.locator('.m-session:visible .term-host').first());
    await until('the phone keyboard', keyboardShown);
    // no suggestions, no capitals, no correcting, and the words are not learnt (TYPE_TEXT_FLAG_NO_SUGGESTIONS and
    // IME_FLAG_NO_PERSONALIZED_LEARNING; the second comes from .cargo/config.toml and is lost without it)
    await until('the keyboard told what the terminal is', () => /mInputEditorInfo:\s+inputType=0xa00a1 imeOptions=0x13000001/.test(sh('dumpsys input_method')));
    run('echo mob-$((6*7))');
    await inTerminal('mob-42');
    run('sleep 100');
    await finger(id('key-Ctrl'));
    type('c');
    run('echo after-$((1+1))');
    await inTerminal('after-2');
    // the keyboard does not cover the key row: it ends above the keyboard
    const gap = await page.evaluate(() => window.innerHeight - document.querySelector('.m-session .m-keys').getBoundingClientRect().bottom);
    if (gap < 0) throw new Error(`the key row is ${-gap}px below the page`);
    shot('03-terminal-keyboard');
  },

  async rotate() {
    await attach();
    const before = await terminalText();
    sh('settings put system accelerometer_rotation 0');
    sh('settings put system user_rotation 1');
    await until('landscape', () => page.evaluate(() => window.innerWidth > window.innerHeight));
    await inTerminal('after-2');
    shot('04-landscape');
    sh('settings put system user_rotation 0');
    await until('portrait', () => page.evaluate(() => window.innerWidth < window.innerHeight));
    await inTerminal('after-2');
    if (!(await terminalText()).includes(before.trim().split('\n')[0])) throw new Error('the first line of the output is gone');
    run('echo turned-$((2+3))');
    await inTerminal('turned-5');
  },

  async background() {
    await attach();
    run('(sleep 20; echo behind-$((4+4))) &');
    sh('input keyevent KEYCODE_HOME');
    await sleep(2000);
    const services = sh(`dumpsys activity services ${PKG}`);
    if (!services.includes('KeepAliveService') || !/isForeground=true/.test(services)) throw new Error('no foreground service');
    if (!sh('dumpsys notification --noredact').includes(`pkg=${PKG}`)) throw new Error('no notification of the open sessions');
    await sleep(45_000);
    sh(`am start -n ${ACTIVITY}`);
    await attach();
    await inTerminal('behind-8');
    run('echo back-$((5+5))');
    await inTerminal('back-10');
  },

  async files() {
    await attach();
    await id('view-files').click();
    await page.locator('.m-session:visible [data-testid="explorer-row"][data-name="zone"]').first().waitFor();
    shot('05-files');
    await id('view-tasks').click();
    await until('the task manager', async () => /CPU/.test(await page.locator('.m-tasks:visible').first().innerText()), 30_000);
    await sleep(6000);
    shot('06-tasks');
    await id('view-term').click();
  },

  /** The same emulator with the screen of a 10" tablet, on its side: list, tabs, files beside the terminal. */
  async tablet() {
    await session();
    sh('wm size 1600x2560');
    sh('wm density 320');
    sh('settings put system accelerometer_rotation 0');
    sh('settings put system user_rotation 1');
    try {
      await until('the wide layout', () => page.evaluate(() => window.innerWidth >= 900), 30_000);
      await attach();
      await page.getByTestId('m-list').waitFor();
      await id('wide-term').click();
      await page.locator('.m-session:visible [data-testid="explorer-row"]').first().waitFor();
      await inTerminal('after-2');
      // the keyboard left from the phone layout would cover the screen
      // not with Back: Android may still report a keyboard that is gone, and Back would then leave the session
      await page.evaluate(() => document.activeElement?.blur());
      await sleep(1500);
      shot('10-tablet');
      await id('wide-tasks').click();
      await until('the task manager', async () => /CPU/.test(await page.locator('.m-tasks:visible').first().innerText()), 30_000);
      await sleep(6000);
      shot('11-tablet-tasks');
      await id('wide-term').click();
    } finally {
      sh('settings put system user_rotation 0');
      sh('wm size reset');
      sh('wm density reset');
    }
    await until('the phone layout', () => page.evaluate(() => window.innerWidth < 900), 30_000);
    await id('view-term').waitFor();
    await inTerminal('after-2');
  },

  async upload() {
    await session();
    // an earlier run may have left the files on the test server
    await id('view-term').click();
    await finger(page.locator('.m-session:visible .term-host').first());
    enter(); // whatever is left on the line goes first
    run('rm -f ~/d256-up.txt ~/d256-down.txt');
    await sleep(1000);
    sh('mkdir -p /sdcard/Download && echo uploaded-from-the-phone > /sdcard/Download/d256-up.txt');
    sh('am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Download/d256-up.txt >/dev/null');
    await id('view-files').click();
    await page.locator('.m-session:visible [data-testid="explorer-row"][data-name="zone"]').first().waitFor();
    await page.getByRole('button', { name: /^Upload/ }).first().click();
    await sleep(500);
    await tapIfThere(/^Files$|^Upload files/);
    await until('the system chooser', () => /documentsui/.test(focused()));
    if (!find(/^d256-up\.txt$/)) {
      await tap(/Show roots/);
      await tap(/^Downloads$/);
    }
    await tap(/^d256-up\.txt$/);
    await tapIfThere(/^(Select|Open)$/i);
    await page.locator('.m-session:visible [data-testid="explorer-row"][data-name="d256-up.txt"]').first().waitFor({ timeout: 30_000 });
    await id('view-term').click();
    await finger(page.locator('.m-session:visible .term-host').first());
    run('cat ~/d256-up.txt');
    await inTerminal('uploaded-from-the-phone');
  },

  async download() {
    await session();
    run('echo made-on-the-server > ~/d256-down.txt');
    await sleep(800);
    sh('rm -rf /sdcard/Download/d256-got; mkdir -p /sdcard/Download/d256-got');
    await id('view-files').click();
    await page.getByRole('button', { name: /^Refresh/ }).first().click();
    const row = page.locator('.m-session:visible [data-testid="explorer-row"][data-name="d256-down.txt"]').first();
    await sleep(2000); // the list is drawn again after "Refresh"
    await row.scrollIntoViewIfNeeded();
    await sleep(500);
    // long press opens the menu of the file
    await finger(row, 900);
    await page.locator('.ctx-item', { hasText: /^Download/ }).first().click();
    await until('the system chooser', () => /documentsui/.test(focused()));
    await sleep(3000);
    if (!find(/^d256-got$/)) await tap(/^Download$/);
    await tap(/^d256-got$/);
    await tap(/use this folder/i);
    await tap(/^allow$/i);
    await until('the file on the phone', () => sh('cat /sdcard/Download/d256-got/d256-down.txt').includes('made-on-the-server'), 30_000);
    await id('view-term').click();
  },

  async editor() {
    await session();
    await id('view-term').click();
    await finger(page.locator('.m-session:visible .term-host').first());
    enter();
    run('echo first-line > ~/d256-edit.txt');
    await sleep(800);
    await id('view-files').click();
    await page.getByRole('button', { name: /^Refresh/ }).first().click();
    const row = page.locator('.m-session:visible [data-testid="explorer-row"][data-name="d256-edit.txt"]').first();
    await sleep(2000);
    await row.scrollIntoViewIfNeeded();
    await sleep(500);
    await finger(row, 900);
    await page.locator('.ctx-item', { hasText: /^Edit/ }).first().click();
    await page.locator('[data-testid="editor"] .cm-content').waitFor();
    await finger(page.locator('[data-testid="editor"] .cm-line').first());
    await until('the phone keyboard', keyboardShown);
    sh('input keyevent KEYCODE_MOVE_END');
    type('-edited');
    await sleep(800);
    shot('13-editor');
    await id('ed-save').click();
    await until('saved', async () => /Saved/.test(await id('ed-status').innerText()));
    sh('input keyevent KEYCODE_BACK'); // the keyboard
    await sleep(500);
    if (await page.getByTestId('editor').first().isVisible()) sh('input keyevent KEYCODE_BACK');
    await id('view-term').waitFor();
    await id('view-term').click();
    await finger(page.locator('.m-session:visible .term-host').first());
    run('cat ~/d256-edit.txt; rm ~/d256-edit.txt');
    await inTerminal('first-line-edited');
  },

  /** Servers out to an encrypted file in a folder of the phone, and back from it. */
  async exchange() {
    const password = 'export-file-pw'; // of a file that lives as long as the emulator
    await attach();
    if (await page.getByTestId('back').first().isVisible()) await id('back').click();
    await id('server-item').waitFor();
    const servers = await page.getByTestId('server-item').count(); // all are exported, all come back as duplicates
    await id('settings').click();
    await id('set-export').click();
    await id('ex-pw1').fill(password);
    await id('ex-pw2').fill(password);
    sh('rm -rf /sdcard/Download/d256-got; mkdir -p /sdcard/Download/d256-got');
    shot('14-export');
    await id('ex-save').click();
    await until('the system chooser', () => /documentsui/.test(focused()));
    await sleep(3000);
    if (!find(/^d256-got$/)) await tap(/^Download$/);
    await tap(/^d256-got$/);
    await tap(/use this folder/i);
    await tap(/^allow$/i);
    const name = await until('the exported file on the phone', () => sh('ls /sdcard/Download/d256-got').match(/\S+\.d256x/)?.[0], 30_000);
    await attach();
    await id('set-import').click();
    await until('the system chooser', () => /documentsui/.test(focused()));
    await sleep(3000);
    const file = new RegExp(`^${name.replaceAll('.', '\\.')}$`); // not the "Preview the file …" button
    if (!find(file)) await tap(/^d256-got$/);
    await tap(file);
    await tapIfThere(/^(Select|Open)$/i);
    await attach();
    await id('im-pw').fill(password);
    await id('im-open').click();
    await id('dup').waitFor();
    shot('15-import');
    await id('im-apply').click();
    await until('the summary', async () => (await page.locator('body').innerText()).includes(`Added: 0, replaced: 0, skipped: ${servers}.`));
    sh('rm -rf /sdcard/Download/d256-got');
    sh('input keyevent KEYCODE_BACK');
    await page.getByTestId('server-item').first().waitFor();
    if (adb('logcat', '-d').includes(password)) throw new Error('the password of the file is in the system log');
  },

  async network() {
    await session();
    sh('svc wifi disable; svc data disable');
    const started = Date.now();
    try {
      await until('the "connection is lost" banner', () => page.evaluate(() => !!document.querySelector('.m-lost.on')), 150_000);
      console.log(`  lost noticed after ${Math.round((Date.now() - started) / 1000)} s`);
      shot('07-lost');
    } finally {
      sh('svc wifi enable; svc data enable');
    }
    // every open session reconnects, and what is not saved (the jump host, a passphrase) is asked again, one question
    // at a time with the name of its server: answer before typing, or the command would go into the question
    for (let quiet = 0, end = Date.now() + 90_000; quiet < 5; ) {
      if (Date.now() > end) throw new Error('the questions of the reconnection did not end');
      await sleep(1000);
      const questions = await page.getByTestId('prompt-dialog').count();
      if (questions > 1) throw new Error(`${questions} questions lie on each other`);
      if (questions) {
        const dialog = page.getByTestId('prompt-dialog');
        const text = await dialog.getByTestId('prompt-text').innerText();
        console.log('  asked again:', await dialog.getByTestId('prompt-server').innerText(), '|', text);
        await dialog.getByTestId('prompt-input').fill(/passphrase/i.test(text) ? 'keypass' : 'testpass');
        await dialog.getByTestId('prompt-ok').click();
        quiet = 0;
      } else if (await page.evaluate(() => !!document.querySelector('.m-lost.on, [data-testid="connecting"]'))) quiet = 0;
      else quiet++;
    }
    if (await page.getByTestId('error-dialog').count()) throw new Error(await id('error-message').innerText());
    await inShell('echo again-$((6+6))'); // a tap first: a closed question leaves the terminal without focus
    await inTerminal('again-12', 30_000);
    await inTerminal('after-2');
  },

  async back() {
    await attach();
    await finger(page.locator('.m-session:visible .term-host').first());
    if (keyboardShown()) sh('input keyevent KEYCODE_BACK');
    await sleep(500);
    sh('input keyevent KEYCODE_BACK');
    await page.getByTestId('this-phone').first().waitFor();
    sh('input keyevent KEYCODE_BACK');
    await until('the app in the background', () => !focused().includes(PKG));
    sh(`am start -n ${ACTIVITY}`);
    await attach();
    await id('server-item').click();
    await inTerminal('after-2');
  },

  async phone() {
    await attach();
    sh(`appops set ${PKG} GET_USAGE_STATS default`);
    if (await page.getByTestId('back').first().isVisible()) await id('back').click();
    await id('this-phone').click();
    await id('tile-mem').waitFor();
    await sleep(7000);
    shot('08-this-phone');
    await id('phone-tab-apps').click();
    await id('usage-explain').waitFor();
    await id('usage-settings').click();
    await until('the settings of Android', () => /settings/i.test(focused()));
    await sleep(4000); // long enough for the app to be covered, as when a person is there
    sh(`appops set ${PKG} GET_USAGE_STATS allow`);
    sh('input keyevent KEYCODE_BACK');
    await page.getByTestId('app-row').first().waitFor({ timeout: 30_000 });
    shot('09-apps');
    console.log('  apps:', await page.getByTestId('app-row').count(), '|', (await page.getByTestId('app-row').first().innerText()).replaceAll('\n', ' '));
    sh('input keyevent KEYCODE_BACK');
  },

  /** Android replaces the window (here: another navigation bar overlay): the app must still act on the new one. */
  async recreate() {
    await session();
    const overlay = 'com.android.internal.systemui.navbar.gestural';
    const relaunches = () => (adb('logcat', '-d', '-b', 'events').match(/wm_(relaunch\w*|on_create)[^\n]*d256shell/g) ?? []).length;
    const before = relaunches();
    sh(`cmd overlay enable ${overlay}`);
    try {
      await sleep(5000);
      if (relaunches() === before) throw new Error('Android did not replace the activity');
      await attach();
      await page.locator('body').waitFor();
      await sleep(2000);
      shot('12-recreated');
      const light = sh('dumpsys window windows')
        .split(/\n  Window #/)
        .some((w) => w.includes(PKG) && /LIGHT_STATUS_BARS/.test(w));
      if (light) throw new Error('light status bar over the dark program');
      console.log('  page after the replacement:', await page.evaluate(() => (document.querySelector('[data-testid="master"]') ? 'locked' : 'open')));
    } finally {
      sh(`cmd overlay disable ${overlay}`);
      await sleep(5000); // the window is replaced once more
    }
  },

  /** The render process of the WebView dies: the program stays, the screen is made again and takes the shells over.
   * The fourth death within a minute is not answered by itself. */
  async renderer() {
    await session();
    await id('view-term').click();
    // not through the phone keyboard: this step is about the screen, and the keyboard of the emulator now and then puts a
    // word typed before into a later line (docs/STATUS-1.12.0.md, "Known")
    const put = (command) =>
      page.evaluate((c) => [...document.querySelectorAll('.m-session')].find((x) => x.style.display !== 'none').querySelector('[data-testid="terminal"]').__term.input(`${c}\r`), command);
    await put('MARK=same-shell; echo before-$((20+3))');
    await inTerminal('before-23');
    const pid = sh(`pidof ${PKG}`).trim();
    await sleep(1500); // what is open is written down every second
    const crash = async () => {
      const cdp = await page.context().newCDPSession(page);
      cdp.send('Page.crash').catch(() => undefined); // it never answers
      await sleep(5000);
      if (sh(`pidof ${PKG} || true`).trim() !== pid) throw new Error('the program did not survive');
    };
    const returned = async () => {
      await until('the new page', async () => {
        await attach();
        return (await terminalText()).includes('before-23');
      }, 40_000);
    };
    await crash();
    await returned();
    shot('16-after-crash');
    if (await page.getByTestId('prompt-dialog').count()) throw new Error('a question after the crash');
    await put('echo $MARK-$((30+3))');
    await inTerminal('same-shell-33');
    for (let i = 0; i < 2; i++) {
      await sleep(1500);
      await crash();
      await returned();
    }
    await crash();
    await tap(/try again|повторить/i);
    await returned();
    await put('echo once-more-$((40+4))');
    await inTerminal('once-more-44');
  },

  async logcat() {
    const log = adb('logcat', '-d');
    for (const secret of [MASTER, 'testpass']) if (log.includes(secret)) throw new Error('a password is in the system log');
  },
};

Object.assign(steps, moreSteps);

let failed = 0;
for (const name of process.argv.slice(2)) {
  try {
    await steps[name]();
    console.log(`ok   ${name}`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}: ${e.message.split('\n').slice(0, 6).join('\n    ')}`);
    try {
      shot(`fail-${name}`);
    } catch {}
    break;
  }
}
await device.close();
process.exit(failed ? 1 : 0);
