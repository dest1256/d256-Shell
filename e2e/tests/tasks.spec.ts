import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS } from '../helpers';

// The "Task Manager" tab of a session, against a real test server.

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

async function connect(page: Page, host: string) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: host, host, password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
}

// the terminal is drawn on a canvas: its text is read from the buffer
const termText = (page: Page) =>
  page.evaluate(() => {
    const b = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: { buffer: { active: { length: number; getLine: (i: number) => { translateToString: (trim: boolean) => string } | undefined } } } }).__term.buffer.active;
    return Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').join('\n');
  });

async function openManager(page: Page) {
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  await expect(perfTab(page)).toHaveClass(/on/);
  await page.getByTestId('tk-tab-processes').or(page.getByTestId('tk-atab-proc')).click();
}
/** The tab "Performance" of the view on screen. */
const perfTab = (page: Page) => page.getByTestId('tk-tab-perf').or(page.getByTestId('tk-atab-perf'));

const rows = (page: Page) => page.getByTestId('tk-grid').locator('.tk-gr:not(.group)');
const row = (page: Page, text: string) => rows(page).filter({ hasText: text });

test('processes of a server: search, views, a confirmed end, a second consent for the system, the view remembered', async ({ page }) => {
  await connect(page, 'sshd-password');
  await expect(page.getByTestId('terminal')).toBeVisible();
  await page.getByTestId('terminal').click();
  await expect.poll(() => termText(page), { timeout: 15_000 }).toContain('$');
  await page.keyboard.type("sh -c 'sleep 7781; true' x --password=hunter2 &\n");
  await page.keyboard.type('sleep 7780\n');

  await openManager(page);
  // the simple view: groups, the number of processes; "View only" is not said
  await expect(page.getByTestId('tk-grid').locator('.tk-gr.group').first()).toBeVisible({ timeout: 15_000 });
  await expect(page.getByTestId('tk-count')).toContainText(/\d+/);
  await expect(page.getByTestId('tk-banner')).toBeHidden();
  await expect(page.getByTestId('tk-end')).toBeDisabled();

  await page.screenshot({ path: 'screenshots/149-tasks-simple.png' });

  // details: what looks like a password is hidden until asked for
  await page.getByTestId('tk-tab-details').click();
  await page.getByTestId('tk-search').fill('sh');
  const secret = row(page, '--password=');
  await expect(secret).toContainText('--password=••••••');
  await expect(secret).not.toContainText('hunter2');
  await secret.click({ button: 'right' });
  await page.getByTestId('tk-m-secret').click();
  await expect(secret).toContainText('hunter2');

  // the search and the selected process stay over a switch to "Performance" and to the advanced view
  await page.getByTestId('tk-search').fill('sleep');
  const sleep = row(page, 'sleep 7780');
  await sleep.click();
  await expect(sleep).toHaveClass(/sel/);
  await page.getByTestId('tk-tab-perf').click();
  await expect(page.getByTestId('tk-grid')).toBeHidden();
  await expect(page.getByTestId('monitor')).toBeVisible();
  await page.getByTestId('tk-tab-details').click();
  await expect(sleep).toHaveClass(/sel/);
  await page.keyboard.press('Control+e');
  await expect(page.getByTestId('mp-advanced')).toHaveClass(/on/);
  await expect(page.getByTestId('tk-search')).toHaveValue('sleep');
  await expect(row(page, 'sleep').and(page.locator('.sel'))).toHaveCount(1);
  await expect(page.getByTestId('tk-mini-cpu')).toBeVisible();
  // the tree shows the shell above the process found; the table only what is found
  await expect(row(page, 'bash').first()).toBeVisible();
  await page.getByTestId('tk-tree').click();
  await expect(row(page, 'bash')).toHaveCount(0);

  // ending asks first, and then the process is gone from the list and from the server
  const target = row(page, 'sleep 7780');
  await target.click();
  await page.keyboard.press('Delete');
  await expect(page.getByTestId('tk-confirm')).toContainText('sleep');
  await expect(page.getByTestId('tk-confirm-check')).toHaveCount(0);
  await page.getByTestId('tk-confirm-cancel').click();
  await expect(target).toBeVisible();
  await target.click({ button: 'right' });
  await page.getByTestId('tk-m-end').click();
  await page.getByTestId('tk-confirm-ok').click();
  await expect(row(page, 'sleep 7780')).toHaveCount(0, { timeout: 15_000 });

  // suspend and resume from the menu
  const other = rows(page).filter({ hasText: 'sleep 7781' }).filter({ hasNotText: 'password' });
  await other.click({ button: 'right' });
  await page.getByTestId('tk-m-suspend').click();
  await page.getByTestId('tk-tree').click();
  await page.getByTestId('tk-columns').click();
  await page.keyboard.press('Escape');

  // the connection this list comes over: a box has to be ticked
  await page.getByTestId('tk-search').fill('sshd');
  await rows(page).first().click();
  await page.getByTestId('tk-end').click();
  await expect(page.getByTestId('tk-confirm-ok')).toBeDisabled();
  await page.getByTestId('tk-confirm-check').check();
  await expect(page.getByTestId('tk-confirm-ok')).toBeEnabled();
  await page.getByTestId('tk-confirm-cancel').click();
  await page.screenshot({ path: 'screenshots/150-tasks-advanced.png' });

  // the tab closed and opened again by the graphs: the view as it was left, on "Performance"
  await page.getByTestId('pane-close-monitor').click();
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  await expect(page.getByTestId('mp-advanced')).toHaveClass(/on/);
  await expect(page.getByTestId('tk-atab-perf')).toHaveClass(/on/);
  await expect(page.getByTestId('monitor')).toBeVisible();
  await page.getByTestId('tk-atab-proc').click();
  await expect(rows(page).first()).toBeVisible({ timeout: 15_000 });
});

/** The stored view of the only server: "view:tab of the simple view:tab of the advanced one". */
const stored = (page: Page) =>
  page.evaluate(() => {
    const k = Object.keys(localStorage).find((x) => x.startsWith('d256shell.taskview:'));
    return k ? localStorage.getItem(k) : null;
  });
/** Forget the view of the server and leave a choice of 1.10 in its place. */
const leaveOldChoice = (page: Page, value: string) =>
  page.evaluate((v) => {
    const k = Object.keys(localStorage).find((x) => x.startsWith('d256shell.taskview:'))!;
    localStorage.removeItem(k);
    localStorage.setItem(k.replace('.taskview:', '.monview:'), v);
  }, value);

test('"Performance" is what opens: by default, by the graphs under the terminal, from a choice of 1.10; no processes are read behind it', async ({ page }) => {
  let samples = 0;
  page.on('request', (r) => (r.url().endsWith('/rpc') && r.postData()?.includes('"tasks_sample"') ? samples++ : 0));
  await connect(page, 'sshd-password');
  const bar = page.getByTestId('monitor-bar');
  await bar.click({ position: { x: 20, y: 5 } });
  // a new server: the simple view, "Performance", the tabs in place and the graphs drawn
  await expect(page.getByTestId('pane-monitor')).toContainText('Task Manager');
  await expect(page.getByTestId('mp-simple')).toHaveClass(/on/);
  await expect(page.getByTestId('tk-tab-perf')).toHaveClass(/on/);
  await expect(page.getByTestId('tk-tab-processes')).toBeVisible();
  await expect(page.getByTestId('monitor').getByTestId('md-side')).toContainText('CPU', { timeout: 15_000 });
  expect(await stored(page)).toBe('simple:perf:perf');
  await page.waitForTimeout(2500);
  expect(samples).toBe(0);

  // the advanced view keeps "Performance" and its tabs
  await page.getByTestId('mp-advanced').click();
  await expect(page.getByTestId('tk-atab-perf')).toHaveClass(/on/);
  await expect(page.getByTestId('tk-atab-net')).toBeVisible();
  await expect(page.getByTestId('monitor')).toBeVisible();
  expect(samples).toBe(0);

  // the processes are read once they are looked at, and no longer behind "Performance"
  await page.getByTestId('tk-atab-proc').click();
  await expect(rows(page).first()).toBeVisible({ timeout: 15_000 });
  await page.getByTestId('tk-atab-perf').click();
  await page.waitForTimeout(1000);
  const before = samples;
  await page.waitForTimeout(2500);
  expect(samples).toBe(before);

  // the graphs under the terminal open "Performance" again, by the mouse and by Enter, whatever was looked at
  await page.getByTestId('tk-atab-svc').click();
  await page.getByTestId('pane-term').click();
  await bar.click({ position: { x: 20, y: 5 } });
  await expect(page.getByTestId('tk-atab-perf')).toHaveClass(/on/);
  await page.getByTestId('tk-atab-proc').click();
  await page.getByTestId('pane-term').click();
  await bar.press('Enter');
  await expect(page.getByTestId('tk-atab-perf')).toHaveClass(/on/);

  // a choice of 1.10: its view is kept; "Monitor" is "Performance", the task manager keeps its tab
  for (const [old, mode, kept] of [['monitor:advanced', 'advanced', 'advanced:perf:perf'], ['tasks:advanced', 'advanced', 'advanced:processes:perf'], ['monitor:simple', 'simple', 'simple:perf:perf']]) {
    await page.getByTestId('pane-close-monitor').click();
    await leaveOldChoice(page, old);
    await bar.click({ position: { x: 20, y: 5 } });
    await expect(page.getByTestId(`mp-${mode}`)).toHaveClass(/on/);
    await expect(page.getByTestId('monitor')).toBeVisible();
    expect(await stored(page)).toBe(kept);
  }
});

test('"Performance" of this computer and of a server without commands shows its graphs', async ({ page }) => {
  await connect(page, 'sshd-sftponly');
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  await expect(page.getByTestId('tk-tab-perf')).toHaveClass(/on/);
  await expect(page.getByTestId('monitor').getByTestId('md-side')).toContainText('Memory', { timeout: 15_000 });
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await page.getByTestId('monitor-bar').filter({ visible: true }).click({ position: { x: 20, y: 5 } });
  await expect(page.getByTestId('tk-tab-perf').filter({ visible: true })).toHaveClass(/on/);
  await expect(page.getByTestId('md-side').filter({ visible: true })).toContainText('CPU', { timeout: 15_000 });
});

test('a server that runs no commands: the list is only looked at', async ({ page }) => {
  await connect(page, 'sshd-sftponly');
  await openManager(page);
  await expect(page.getByTestId('tk-banner')).toBeVisible({ timeout: 20_000 });
  await expect(rows(page).first()).toBeVisible();
  await page.getByTestId('tk-tab-details').click();
  await rows(page).first().click();
  await expect(page.getByTestId('tk-end')).toBeDisabled();
});

// Windows has no test server: the answers of this computer are made up, the window is the real one.
test('Windows: applications, "I/O", the priority menu, a refused action offered again with administrator rights', async ({ page }) => {
  bridge = await startBridge();
  const asked: { action: string; value: string; elevated: boolean; targets: { pid: number; start: string }[] }[] = [];
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    const ok = (result: unknown) => route.fulfill({ json: { ok: true, result } });
    if (body.includes('"tasks_act"')) {
      const p = JSON.parse(body).params;
      asked.push(p);
      return ok({ results: p.targets.map((t: { pid: number }) => ({ pid: t.pid, code: p.elevated ? 'ok' : 'denied', message: '' })) });
    }
    if (!body.includes('"tasks_sample"')) return route.fallback();
    const row = (pid: number, over: object) => ({ pid, ppid: 4, start: '133000000000000000', state: 'run', cpu: 1, mem: 5e7, threads: 3, prio: 8, nice: 0, r: 2048, w: 0, handles: 10, ...over });
    const fact = (pid: number, name: string, over: object) => ({ pid, start: '133000000000000000', began: 1_655_000_000_000, name, user: 'PC\\anna', cmd: name, exe: `C:\\Apps\\${name}`, ctr: null, kind: 'own', desc: null, critical: false, noaccess: false, local: true, ...over });
    return ok({
      os: 'windows',
      actions: true,
      cores: 4,
      ram: 2 ** 33,
      full: true,
      procs: [row(10, { window: 'Notes' }), row(11, { ppid: 10 }), row(20, { prio: 13, r: 0, w: 0 }), row(30, { r: null, w: null })],
      facts: [fact(10, 'notes.exe', { desc: 'Notes' }), fact(11, 'notes.exe', { desc: 'Notes' }), fact(20, 'svchost.exe', { kind: 'svc', user: '' }), fact(30, 'tool.exe', { user: 'CORP\\boris', local: false })],
    });
  });
  await page.goto(bridge.url);
  await createVault(page);
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await openManager(page);
  const grid = page.getByTestId('tk-grid');
  await expect(grid.locator('.tk-gr.group').first()).toContainText('Applications (1)', { timeout: 15_000 });
  await expect(row(page, 'Notes (2)')).toBeVisible();
  await expect(page.getByTestId('tk-col-io')).toContainText('I/O');
  await expect(page.getByTestId('tk-col-gpu')).toHaveCount(0); // nothing to show
  await row(page, 'Notes (2)').locator('.tk-tw').click();
  await expect(row(page, 'notes.exe')).toHaveCount(2);

  await page.getByTestId('mp-advanced').click();
  // an account of this computer is named without it, a domain account with its domain
  const user = (text: string) => row(page, text).locator('[data-col="user"]');
  await expect(user('notes.exe').first()).toHaveText('anna');
  await expect(user('notes.exe').first()).toHaveAttribute('title', 'PC\\anna');
  await expect(user('tool.exe')).toHaveText('CORP\\boris');
  // no data is a dash; nothing read and written is an empty cell
  const io = (text: string) => row(page, text).locator('[data-col="io"]');
  await expect(io('tool.exe')).toHaveText('—');
  await expect(io('svchost.exe')).toHaveText('');
  await expect(io('notes.exe').first()).toContainText('KB');
  await row(page, 'tool.exe').click({ button: 'right' });
  await expect(page.getByTestId('tk-m-signal')).toHaveCount(0);
  await page.getByTestId('tk-m-priority').click();
  await page.getByTestId('tk-m-priority-1').click();
  await expect(page.getByTestId('tk-elevate')).toBeVisible();
  expect(asked).toEqual([expect.objectContaining({ action: 'priority', value: '1', elevated: false })]);
  await page.getByTestId('tk-elevate-ok').click();
  await expect.poll(() => asked.length).toBe(2);
  expect(asked[1]).toEqual(expect.objectContaining({ action: 'priority', value: '1', elevated: true, targets: [{ pid: 30, start: '133000000000000000' }] }));
});

test('the disks say "not told" only after the second sample: the first has no rates for anybody', async ({ page }) => {
  bridge = await startBridge();
  let release = () => {};
  const second = new Promise<void>((r) => (release = r));
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (!body.includes('"tasks_sample"')) return route.fallback();
    if (!JSON.parse(body).params.full) await second;
    const start = '133000000000000000';
    return route.fulfill({
      json: {
        ok: true,
        result: {
          os: 'windows',
          actions: true,
          cores: 4,
          ram: 2 ** 33,
          full: true,
          procs: [{ pid: 30, ppid: 4, start, state: 'run', cpu: null, mem: 5e7, threads: 3, prio: 8, nice: 0, r: null, w: null }],
          facts: [{ pid: 30, start, began: 1_655_000_000_000, name: 'tool.exe', user: 'PC\\anna', cmd: 'tool.exe', exe: null, ctr: null, kind: 'own', desc: null, critical: false, noaccess: false, local: true }],
        },
      },
    });
  });
  await page.goto(bridge.url);
  await createVault(page);
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await openManager(page);
  await page.getByTestId('mp-advanced').click();
  await expect(row(page, 'tool.exe')).toBeVisible({ timeout: 15_000 });
  await page.getByTestId('tk-atab-disk').click();
  await expect(page.getByTestId('tk-disknote')).toBeHidden();
  release();
  await expect(page.getByTestId('tk-disknote')).toContainText('does not tell');
});

test('the panel, the properties, the network, the disks and the search by a port', async ({ page }) => {
  // a dozen pages, each read from the server
  test.setTimeout(150_000);
  await connect(page, 'sshd-password');
  await page.getByTestId('terminal').click();
  await expect.poll(() => termText(page), { timeout: 15_000 }).toContain('$');
  // whether this server counts the input and output of processes is for its kernel to say, not for the test
  await page.keyboard.type('head -c 1 /proc/self/io >/dev/null 2>&1; echo "io=$?"\n');
  await expect.poll(() => termText(page)).toMatch(/io=\d/);
  const counted = /io=0/.test(await termText(page));
  await page.keyboard.type('busybox nc -l -p 5999 >/tmp/d256-nc.log &\n');
  await page.keyboard.type('cd /tmp; D256_TOKEN=hunter3 D256_PLAIN=visible sleep 7790 > /tmp/d256-held\n');
  await openManager(page);
  await page.getByTestId('mp-advanced').click();
  await page.getByTestId('tk-tree').click();
  await page.getByTestId('tk-search').fill('sleep');

  // the panel under the list shows the chosen process
  await expect(page.getByTestId('tk-detail')).toContainText('Select a process.');
  const sleep = row(page, 'sleep 7790');
  await sleep.click();
  const detail = page.getByTestId('tk-detail');
  await expect(detail).toContainText('/tmp', { timeout: 10_000 });
  await expect(detail).toContainText('sleep 7790');
  await page.screenshot({ path: 'screenshots/153-tasks-panel.png' });
  await page.getByTestId('tk-page-files').click();
  await expect(detail).toContainText('/tmp/d256-held', { timeout: 10_000 });
  await page.getByTestId('tk-page-thr').click();
  await expect(detail).toContainText('Sleeping', { timeout: 10_000 });
  await page.getByTestId('tk-page-mod').click();
  await expect(detail.locator('tbody tr').first()).toContainText('/', { timeout: 10_000 });
  await page.getByTestId('tk-page-mem').click();
  await expect(detail).toContainText('Resident', { timeout: 10_000 });
  await page.getByTestId('tk-page-perm').click();
  await expect(detail).toContainText('tester (', { timeout: 10_000 });
  await page.getByTestId('tk-page-graph').click();
  await expect(page.getByTestId('tk-graph-mem')).toContainText('B', { timeout: 10_000 });
  // variables: what looks like a secret is hidden until asked for
  await page.getByTestId('tk-page-env').click();
  await expect(detail).toContainText('visible', { timeout: 10_000 });
  await expect(detail).not.toContainText('hunter3');
  await page.getByTestId('tk-reveal').click();
  await expect(detail).toContainText('hunter3');
  await page.getByTestId('tk-reveal').click();
  await expect(detail).not.toContainText('hunter3');

  // the panel can be hidden and comes back
  await page.getByTestId('tk-lower').click();
  await expect(page.getByTestId('tk-detail')).toHaveCount(0);
  await page.getByTestId('tk-lower').click();
  await expect(page.getByTestId('tk-detail')).toBeVisible();

  // a window of its own, by a double click; it says when the process has ended
  await sleep.dblclick();
  const props = page.getByTestId('tk-props');
  await expect(props).toContainText('sleep — PID');
  await expect(props).toContainText('/tmp', { timeout: 10_000 });
  await page.screenshot({ path: 'screenshots/154-tasks-properties.png' });
  await sleep.click({ button: 'right', position: { x: 40, y: 12 } });
  await page.getByTestId('tk-m-end').click();
  await page.getByTestId('tk-confirm-ok').click();
  await expect(props.getByTestId('tk-exited')).toBeVisible({ timeout: 10_000 });
  await expect(props).toContainText('sleep 7790');
  await page.getByTestId('tk-props-close').click();
  await expect(props).toHaveCount(0);

  // the network: listening ports, whose they are, and what is not told without root
  await page.getByTestId('tk-search').fill('');
  await page.getByTestId('tk-atab-net').click();
  const net = page.getByTestId('tk-net').locator('.tk-gr');
  await expect(net.filter({ hasText: ':5999' })).toContainText('LISTEN', { timeout: 10_000 });
  await expect(net.filter({ hasText: ':5999' })).toContainText('busybox');
  await expect(page.getByTestId('tk-netnote')).toContainText('without root');
  await page.getByTestId('tk-search').fill('5999');
  await expect(net).toHaveCount(1);
  await page.screenshot({ path: 'screenshots/155-tasks-network.png' });
  await page.getByTestId('tk-search').fill('');

  // a system that counts no input and output says so instead of showing nothing
  await page.getByTestId('tk-atab-disk').click();
  const note = page.getByTestId('tk-disknote');
  if (counted) await expect(note).not.toContainText('does not tell');
  else await expect(note).toContainText('does not tell');

  // who uses a port: found, shown in the list
  await page.getByTestId('tk-port').click();
  await page.getByTestId('tk-port-number').fill('1');
  await page.getByTestId('tk-port-ok').click();
  await expect(page.getByTestId('tk-port-list')).toContainText('Nobody uses port 1.', { timeout: 10_000 });
  await page.getByTestId('tk-port-number').fill('5999');
  await page.getByTestId('tk-port-ok').click();
  await expect(page.getByTestId('tk-port-list')).toContainText('busybox', { timeout: 10_000 });
  await page.screenshot({ path: 'screenshots/156-tasks-port.png' });
  await page.getByTestId('tk-port-show').first().click();
  await expect(page.getByTestId('tk-atab-proc')).toHaveClass(/on/);
  await expect(row(page, 'nc -l -p 5999').and(page.locator('.sel'))).toHaveCount(1);
});

test('services, startup, users and "fewer details": nothing changes without a word, the way in asks twice', async ({ page }) => {
  await connect(page, 'sshd-password');
  await page.getByTestId('terminal').click();
  await expect.poll(() => termText(page), { timeout: 15_000 }).toContain('$');
  await openManager(page);

  // users: what each takes, and their processes when opened
  await page.getByTestId('tk-tab-users').click();
  const users = page.getByTestId('tk-users').locator('.tk-gr');
  await expect(users.filter({ hasText: 'tester' })).toBeVisible({ timeout: 15_000 });
  await users.filter({ hasText: 'tester' }).locator('.tk-tw').click();
  await expect(users.filter({ hasText: 'bash' }).first()).toBeVisible();
  await expect(page.getByTestId('tk-note')).toContainText('Users:');

  // only the processes of the user and one button
  await page.getByTestId('tk-tab-processes').click();
  await page.getByTestId('tk-less').click();
  await expect(page.getByTestId('tk-tab-users')).toHaveCount(0);
  await expect(row(page, 'bash').first()).toBeVisible();
  await expect(page.getByTestId('tk-end')).toBeVisible();
  await page.screenshot({ path: 'screenshots/157-tasks-less.png' });
  await page.getByTestId('tk-less').click();
  await expect(page.getByTestId('tk-tab-users')).toBeVisible();

  // the test server has init scripts and no systemd; the user is not root
  await page.getByTestId('tk-tab-svc').click();
  await expect(page.getByTestId('tk-note')).toContainText('/etc/init.d', { timeout: 15_000 });
  const ssh = page.getByTestId('tk-svc').locator('.tk-gr').filter({ hasText: 'ssh' }).first();
  await ssh.click();
  await expect(page.getByTestId('tk-svc-type')).toBeHidden();
  await page.screenshot({ path: 'screenshots/158-tasks-services.png' });
  // the way to the server: a box has to be ticked first
  await ssh.click({ button: 'right' });
  await page.getByTestId('tk-m-svc-stop').click();
  await expect(page.getByTestId('tk-confirm')).toContainText('you may lose the connection');
  await expect(page.getByTestId('tk-confirm-ok')).toBeDisabled();
  await page.screenshot({ path: 'screenshots/159-tasks-service-warning.png' });
  await page.getByTestId('tk-confirm-check').check();
  await expect(page.getByTestId('tk-confirm-ok')).toBeEnabled();
  await page.getByTestId('tk-confirm-cancel').click();

  // what starts with the system, and Delete on these pages ends no process
  await page.getByTestId('tk-tab-start').click();
  const entry = page.getByTestId('tk-start').locator('.tk-gr').first();
  await expect(entry).toContainText('init.d', { timeout: 15_000 });
  await entry.click();
  await expect(page.getByTestId('tk-start-toggle')).toBeEnabled();
  await page.keyboard.press('Delete');
  await expect(page.getByTestId('tk-confirm')).toHaveCount(0);
  await page.screenshot({ path: 'screenshots/160-tasks-startup.png' });

  // the advanced view has the services too
  await page.getByTestId('mp-advanced').click();
  await page.getByTestId('tk-atab-svc').click();
  await expect(page.getByTestId('tk-svc').locator('.tk-gr').first()).toBeVisible({ timeout: 15_000 });
});

test('a server that runs no commands has no list of services', async ({ page }) => {
  await connect(page, 'sshd-sftponly');
  await openManager(page);
  await page.getByTestId('tk-tab-svc').click();
  await expect(page.getByTestId('tk-note')).toContainText('Commands cannot be run', { timeout: 15_000 });
});

test('the widths of the columns: Name by default, the room left, a dragged width kept, on every page', async ({ page }) => {
  test.setTimeout(150_000);
  await connect(page, 'sshd-password');
  await openManager(page);
  const col = (grid: string, id: string) => page.getByTestId(grid).locator(`.tk-gh [data-col="${id}"]`);
  const width = async (grid: string, id: string) => Math.round((await col(grid, id).boundingBox())!.width);
  const headings = (grid: string) => page.getByTestId(grid).locator('.tk-gh > div');
  /** The table is filled to its edge. */
  const filled = async (grid: string) => {
    const box = (await page.getByTestId(grid).boundingBox())!;
    const last = (await headings(grid).last().boundingBox())!;
    expect(last.x + last.width).toBeGreaterThan(box.x + box.width - 25);
  };
  const views: [string, string, string | null][] = [
    ['tk-tab-processes', 'tk-grid', 'name'],
    ['tk-tab-details', 'tk-grid', 'cmd'],
    ['tk-tab-users', 'tk-users', 'name'],
    ['tk-tab-svc', 'tk-svc', 'desc'],
    ['tk-tab-start', 'tk-start', 'command'],
    ['tk-atab-proc', 'tk-grid', null],
    ['tk-atab-svc', 'tk-svc', 'desc'],
    ['tk-atab-net', 'tk-net', 'state'],
    ['tk-atab-disk', 'tk-disk', null],
  ];
  for (const [size, suffix] of [[{ width: 1500, height: 800 }, 'wide'], [{ width: 900, height: 700 }, 'narrow']] as const) {
    await page.setViewportSize(size);
    await page.getByTestId('mp-simple').click();
    for (const [tab, grid, fill] of views) {
      if (tab === 'tk-atab-proc') await page.getByTestId('mp-advanced').click();
      await page.getByTestId(tab).click();
      await expect(headings(grid).first()).toBeVisible({ timeout: 15_000 });
      await page.screenshot({ path: `screenshots/161-${suffix}-${tab}.png` });
      if (suffix !== 'wide') continue;
      const name = await col(grid, 'name').count();
      if (name && fill !== 'name') expect(await width(grid, 'name'), tab).toBeGreaterThanOrEqual(255);
      if (name && fill && fill !== 'name') expect(await width(grid, 'name'), tab).toBeLessThanOrEqual(265);
      if (fill) await filled(grid);
      // "Processes": the room goes to the name, the status stays narrow
      if (tab === 'tk-tab-processes') {
        expect(await width(grid, 'name')).toBeGreaterThan(600);
        expect(await width(grid, 'state')).toBeLessThanOrEqual(100);
      }
    }
  }

  // a dragged width stays: over the refresh, a switch of pages and another load; a double click gives it back
  await page.setViewportSize({ width: 1500, height: 800 });
  await page.getByTestId('mp-simple').click();
  await page.getByTestId('tk-tab-details').click();
  const before = await width('tk-grid', 'name');
  const edge = (await page.getByTestId('tk-grid').getByTestId('tk-rs-name').boundingBox())!;
  await page.mouse.move(edge.x + 3, edge.y + 5);
  await page.mouse.down();
  await page.mouse.move(edge.x + 93, edge.y + 5, { steps: 5 });
  await page.mouse.up();
  await expect.poll(() => width('tk-grid', 'name')).toBe(before + 90);
  await page.getByTestId('tk-tab-users').click();
  await page.getByTestId('tk-tab-details').click();
  expect(await width('tk-grid', 'name')).toBe(before + 90);
  await page.waitForTimeout(2500);
  expect(await width('tk-grid', 'name')).toBe(before + 90);
  await page.getByTestId('tk-grid').getByTestId('tk-rs-name').dblclick();
  await expect.poll(() => width('tk-grid', 'name')).toBe(before);

  // what does not fit is told whole
  const cell = page.getByTestId('tk-grid').locator('.tk-gr [data-col="cmd"]').filter({ hasText: 'sshd' }).first();
  const edge2 = (await page.getByTestId('tk-grid').getByTestId('tk-rs-user').boundingBox())!;
  await page.mouse.move(edge2.x + 3, edge2.y + 5);
  await page.mouse.down();
  await page.mouse.move(edge2.x - 200, edge2.y + 5, { steps: 5 });
  await page.mouse.up();
  const user = page.getByTestId('tk-grid').locator('.tk-gr [data-col="user"]').filter({ hasText: 'tester' }).first();
  await user.hover();
  await expect(user).toHaveAttribute('title', 'tester');
  await expect(cell).toBeVisible();
});
