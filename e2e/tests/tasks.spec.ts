import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS } from '../helpers';

// The task manager inside the "Monitor" tab, against a real test server.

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

async function openManager(page: Page) {
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  await expect(page.getByTestId('mp-monitor')).toHaveClass(/on/);
  await page.getByTestId('mp-tasks').click();
}

const rows = (page: Page) => page.getByTestId('tk-grid').locator('.tk-gr:not(.group)');
const row = (page: Page, text: string) => rows(page).filter({ hasText: text });

test('processes of a server: search, views, a confirmed end, a second consent for the system, the view remembered', async ({ page }) => {
  await connect(page, 'sshd-password');
  await expect(page.getByTestId('terminal')).toBeVisible();
  await page.getByTestId('terminal').click();
  // the terminal is drawn on a canvas: its text is read from the buffer
  const text = () =>
    page.evaluate(() => {
      const b = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: { buffer: { active: { length: number; getLine: (i: number) => { translateToString: (trim: boolean) => string } | undefined } } } }).__term.buffer.active;
      return Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').join('\n');
    });
  await expect.poll(text, { timeout: 15_000 }).toContain('$');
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

  // the search and the selected process stay over a switch to the monitor and to the advanced view
  await page.getByTestId('tk-search').fill('sleep');
  const sleep = row(page, 'sleep 7780');
  await sleep.click();
  await expect(sleep).toHaveClass(/sel/);
  await page.getByTestId('mp-monitor').click();
  await expect(page.getByTestId('tasks')).toBeHidden();
  await page.getByTestId('mp-tasks').click();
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

  // the tab closed and opened again: the manager, advanced, as it was left
  await page.getByTestId('pane-close-monitor').click();
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  await expect(page.getByTestId('mp-tasks')).toHaveClass(/on/);
  await expect(page.getByTestId('mp-advanced')).toHaveClass(/on/);
  await expect(rows(page).first()).toBeVisible({ timeout: 15_000 });
  await page.getByTestId('mp-simple').click();
  await page.getByTestId('tk-tab-perf').click();
  await expect(page.getByTestId('monitor')).toBeVisible();
  await expect(page.getByTestId('mp-monitor')).toHaveClass(/on/);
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
    const fact = (pid: number, name: string, over: object) => ({ pid, start: '133000000000000000', began: 1_655_000_000_000, name, user: 'PC\\anna', cmd: name, exe: `C:\\Apps\\${name}`, ctr: null, kind: 'own', desc: null, critical: false, noaccess: false, ...over });
    return ok({
      os: 'windows',
      actions: true,
      cores: 4,
      ram: 2 ** 33,
      full: true,
      procs: [row(10, { window: 'Notes' }), row(11, { ppid: 10 }), row(20, { prio: 13 }), row(30, {})],
      facts: [fact(10, 'notes.exe', { desc: 'Notes' }), fact(11, 'notes.exe', { desc: 'Notes' }), fact(20, 'svchost.exe', { kind: 'svc', user: '' }), fact(30, 'tool.exe', {})],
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
