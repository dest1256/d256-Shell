import { test, expect, Page, Locator } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, connectFirst, createVault, PASS, rpc, stoppingProxy } from '../helpers';

// The graphs of the bar under a terminal. While samples are taken a graph must move: see `expectMoving`.

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

/** A server monitor answered by the test: figures that differ from sample to sample. */
async function mockedSamples(page: Page) {
  const state = { n: 0, load: null as number | null, fail: 0, code: 'monitor_no_answer', hang: false, onFail: null as null | (() => Promise<void>), busy: 0, total: 0, rx: 0 };
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (!body.includes('"method":"monitor_sample"')) return route.continue();
    if (state.hang) return; // never answered
    if (state.fail > 0) {
      state.fail--;
      await state.onFail?.();
      return route.fulfill({ json: { ok: false, error: { code: state.code, message: 'Monitoring is unavailable: the server does not provide /proc (Linux is required).' } } });
    }
    const load = state.load ?? [0.1, 0.7, 0.3, 0.9, 0.2][state.n % 5];
    state.n++;
    state.busy += Math.round(load * 1000);
    state.total += 1000;
    state.rx += Math.round(load * 1_000_000);
    const gib = 1024 ** 3;
    const sample = { cpu: [state.busy, state.total], cores: [[state.busy, state.total]], mem: { total: 8 * gib, available: (1 - load) * 8 * gib, free: gib, cached: 0, swap_total: 0, swap_free: 0 }, load: null, uptime: 100 + state.n, net: { rx: state.rx, tx: state.rx / 2 } };
    return route.fulfill({ json: { ok: true, result: sample } });
  });
  return state;
}

/** Connect to the test server, through `port` of this machine when given. */
async function open(page: Page, port?: number, engine = 'auto') {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await rpc(bridge.url, 'set_settings', { sftp_engine: engine, monitor_engine: engine });
  await rpc(bridge.url, 'save_server', { name: 'Bar', host: port ? '127.0.0.1' : 'sshd-password', port: port ?? 22, username: 'tester', password: PASS });
  await page.reload();
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('monitor-bar')).toBeVisible();
}

const spark = (page: Page, item: string) => page.getByTestId(`mon-${item}`).locator('canvas');
const picture = (c: Locator) => c.evaluate((e) => (e as HTMLCanvasElement).toDataURL());

/** A graph that stays the same for 10 seconds while samples are taken is a frozen one. */
async function expectMoving(c: Locator) {
  const before = await picture(c);
  await expect.poll(() => picture(c), { timeout: 10_000, message: 'the graph has not changed for 10 s' }).not.toBe(before);
}

/** The share of the columns of a graph whose line is in the upper half. */
const high = (c: Locator) =>
  c.evaluate((e) => {
    const cv = e as HTMLCanvasElement;
    const d = cv.getContext('2d')!.getImageData(0, 0, cv.width, cv.height).data;
    let n = 0;
    for (let x = 0; x < cv.width; x++) for (let y = 0; y < cv.height / 2; y++) if (d[(y * cv.width + x) * 4 + 3] > 100) { n++; break; }
    return n / cv.width;
  });

test('after a long time the bar still shows the last minute: new points are seen', async ({ page }) => {
  test.setTimeout(120_000);
  await page.clock.install();
  const state = await mockedSamples(page);
  await open(page);
  const step = async (samples: number) => {
    for (let i = 0; i < samples; i++) {
      const n = state.n;
      await page.clock.runFor(2000);
      await expect.poll(() => state.n).toBeGreaterThan(n);
    }
    await page.clock.runFor(100); // the frame that draws them
  };
  state.load = 0.1;
  await step(150); // five minutes
  expect(await high(spark(page, 'cpu'))).toBeLessThan(0.02);
  state.load = 0.9;
  await step(6); // 12 seconds of a minute
  await expect.poll(() => high(spark(page, 'cpu'))).toBeGreaterThan(0.1);
  await expect.poll(() => high(spark(page, 'mem'))).toBeGreaterThan(0.1);
});

test('one sample that fails does not stop the monitor', async ({ page }) => {
  const state = await mockedSamples(page);
  await open(page);
  await expectMoving(spark(page, 'cpu'));
  state.fail = 1;
  await expect.poll(() => state.fail, { timeout: 10_000 }).toBe(0);
  const n = state.n;
  await expect.poll(() => state.n, { timeout: 10_000, message: 'no more samples are taken' }).toBeGreaterThan(n + 2);
  await expectMoving(spark(page, 'cpu'));
});

const nums = (page: Page) => page.getByTestId('mon-nums');
const DIMMED = /(^|\s)mon-stale(\s|$)/;

for (const missed of [1, 2]) {
  test(`${missed} missed sample(s): the text of the bar stays, dimmed, until the next answer`, async ({ page }) => {
    const state = await mockedSamples(page);
    await open(page);
    await expectMoving(spark(page, 'cpu'));
    let before = '';
    state.onFail = async () => void (before ||= (await nums(page).textContent())!);
    state.fail = missed;
    await expect(nums(page)).toHaveClass(DIMMED, { timeout: 10_000 });
    expect(await nums(page).textContent()).toBe(before);
    await expect.poll(() => state.fail, { timeout: 10_000 }).toBe(0);
    expect(await nums(page).textContent()).toBe(before);
    await expect(page.getByTestId('mon-off')).toHaveCount(0);
    await expect(nums(page)).not.toHaveClass(DIMMED, { timeout: 10_000 });
    await expectMoving(spark(page, 'cpu'));
  });
}

for (const [how, interval, least] of [['fails', 2000, 10], ['is not answered', 2000, 10], ['fails', 5000, 15]] as const) {
  test(`a sample that ${how}, again and again, every ${interval} ms: the reason after ${least} s, in the column and on the page too`, async ({ page }) => {
    test.setTimeout(90_000);
    const state = await mockedSamples(page);
    await open(page);
    await rpc(bridge.url, 'set_settings', { monitor_interval_ms: interval });
    await page.reload();
    await connectFirst(page);
    await expect.poll(() => state.n, { timeout: 30_000 }).toBeGreaterThan(2);
    await page.getByTestId('mon-col-toggle').click();
    await page.getByTestId('monitor-bar').click(); // the Monitor page; the bar is behind it
    await expect(page.getByTestId('md-chart-cpu')).toBeVisible();
    const warnings = [page.getByTestId('mon-col-counters-down'), page.locator('.tm-main > .error')];
    const dimmed = [page.getByTestId('mon-col-body'), page.locator('.tm-main')];
    const start = Date.now();
    if (how === 'fails') state.fail = 1000;
    else state.hang = true;
    for (const d of dimmed) await expect(d).toHaveClass(DIMMED, { timeout: 15_000 });
    for (const w of warnings) await expect(w).toBeHidden();
    await expect(warnings[0]).toBeVisible({ timeout: 30_000 });
    // counted from the first request that got no answer, one interval at most after `start`
    expect((Date.now() - start) / 1000).toBeGreaterThan(least - 1);
    expect((Date.now() - start) / 1000).toBeLessThan(least + interval / 1000 + 4);
    await expect(warnings[1]).toBeVisible();
    await page.getByTestId('pane-term').click();
    await expect(page.getByTestId('mon-off')).toBeVisible();
  });
}

test('a clear break is told at once', async ({ page }) => {
  const state = await mockedSamples(page);
  await open(page);
  await expectMoving(spark(page, 'cpu'));
  state.code = 'connection_lost';
  state.fail = 1000;
  await expect(page.getByTestId('mon-off')).toBeVisible({ timeout: 4000 }); // one interval and a little
});

for (const engine of ['openssh', 'builtin']) {
  test(`the server is silent for a while (sleep of the computer, a bad network), ${engine}: the graphs go on afterwards`, async ({ page }) => {
    test.setTimeout(150_000);
    const proxy = await stoppingProxy();
    try {
      await open(page, proxy.port, engine);
      await expect(spark(page, 'cpu')).toBeVisible();
      await page.waitForTimeout(5000);
      proxy.arm(1); // from the next byte on nothing gets through
      await page.waitForTimeout(25_000);
      await expect(page.getByTestId('mon-off')).toBeVisible(); // old figures are not shown as current ones
      proxy.resume();
      await expect(spark(page, 'cpu')).toBeVisible({ timeout: 40_000 });
      await expectMoving(spark(page, 'cpu'));
    } finally {
      proxy.close();
    }
  });

  test(`the connection breaks, ${engine}: after reconnecting the graphs go on`, async ({ page }) => {
    test.setTimeout(90_000);
    const proxy = await stoppingProxy();
    try {
      await open(page, proxy.port, engine);
      await expect(spark(page, 'cpu')).toBeVisible();
      await page.waitForTimeout(5000);
      proxy.cut();
      // the built-in client does not come back by itself; the system ssh of the monitor is simply started again
      if (engine === 'builtin') await expect(page.getByTestId('mon-off')).toBeVisible({ timeout: 20_000 });
      await expect(page.getByTestId('tab-state-s1')).toHaveAttribute('data-state', 'off', { timeout: 20_000 });
      await page.getByTestId('terminal').click();
      await page.keyboard.press('Enter'); // reconnect
      await expect(spark(page, 'cpu')).toBeVisible({ timeout: 30_000 });
      await expectMoving(spark(page, 'cpu'));
    } finally {
      proxy.close();
    }
  });
}

test('the graphs go on after everything that is done with the window: bar, column and the Monitor page', async ({ page }) => {
  test.setTimeout(240_000);
  await page.addInitScript(() => {
    // a minimised window, as the page sees it
    let hidden = false;
    Object.defineProperty(document, 'hidden', { get: () => hidden });
    Object.defineProperty(document, 'visibilityState', { get: () => (hidden ? 'hidden' : 'visible') });
    (window as unknown as { minimise: (v: boolean) => void }).minimise = (v) => ((hidden = v), void document.dispatchEvent(new Event('visibilitychange')));
  });
  const state = await mockedSamples(page);
  await open(page);
  await rpc(bridge.url, 'set_settings', { monitor_interval_ms: 500 });
  await page.reload();
  await connectFirst(page);
  const bar = () => spark(page, 'cpu').filter({ visible: true });
  const column = page.locator('[data-testid="mon-tile"][data-tile="cpu"] canvas').filter({ visible: true });
  const detail = page.getByTestId('md-chart-cpu').filter({ visible: true }); // the test server has one processor
  await expectMoving(bar());

  await page.getByTestId('tab-home').click();
  await page.waitForTimeout(2000);
  await page.getByTestId('tab-s1').click();
  await expectMoving(bar());

  const minimise = (v: boolean) => page.evaluate((h) => (window as unknown as { minimise: (v: boolean) => void }).minimise(h), v);
  await minimise(true);
  await page.waitForTimeout(1000); // the sample on its way arrives
  const n = state.n;
  await page.waitForTimeout(3000);
  expect(state.n).toBe(n); // nobody looks: nothing is asked
  await minimise(false);
  await expectMoving(bar());

  await page.keyboard.press('Control+Shift+PageUp'); // the tab is moved
  await expectMoving(bar());

  // an item of the bar dragged and given up with Esc
  await page.getByTestId('mon-bar-gear').click();
  const rows = page.getByTestId('bar-row');
  const a = (await rows.nth(1).boundingBox())!;
  await page.mouse.move(a.x + 20, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(a.x + 20, a.y + a.height * 2, { steps: 5 });
  await expect(page.getByTestId('order-ghost')).toBeVisible();
  await page.keyboard.press('Escape');
  await page.mouse.up();
  if (await page.getByTestId('bar-done').isVisible()) await page.getByTestId('bar-done').click();
  await expect(page.getByTestId('order-ghost')).toHaveCount(0);
  await expectMoving(bar());

  await page.getByTestId('mon-col-toggle').click();
  await expectMoving(column);
  await page.getByTestId('mon-col-toggle').click();
  await expectMoving(bar());
  await page.getByTestId('mon-col-toggle').click();
  await expectMoving(column);

  await page.getByTestId('monitor-bar').click(); // the Monitor page
  await expectMoving(detail);
  await expectMoving(column);
  await page.getByTestId('pane-term').click();
  await expectMoving(bar());

  // half an hour with nobody at the keyboard is in "after a long time"; here: the vault locked and opened again
  await page.getByTestId('lock').click();
  await page.getByTestId('confirm-ok').click();
  await page.getByTestId('master').fill('e2e-master-pass');
  await page.getByTestId('unlock').click();
  await connectFirst(page);
  await expectMoving(bar());

  // two servers at once: each tab has its own, and going back and forth keeps both
  await rpc(bridge.url, 'save_server', { name: 'Second', host: 'sshd-password', port: 22, username: 'tester', password: PASS });
  await page.reload();
  await page.getByTestId('server-item').filter({ hasText: 'Bar' }).dblclick();
  await expectMoving(bar());
  await page.getByTestId('tab-home').click();
  await page.getByTestId('server-item').filter({ hasText: 'Second' }).dblclick();
  await expectMoving(bar());
  for (const tab of ['tab-s1', 'tab-s2', 'tab-s1']) {
    await page.getByTestId(tab).click();
    await expectMoving(bar());
  }
});
