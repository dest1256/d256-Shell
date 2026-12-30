import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { createVault, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const G = 2 ** 30;

/** A computer with 40 adapters, many processes and disks; `adapters` may be changed while the monitor is open. */
async function busyComputer(page: Page) {
  const state = { samples: 0, taskSamples: 0, adapters: Array.from({ length: 40 }, (_, i) => `veth${String(i).padStart(2, '0')}`) };
  const part = (mount: string) => ({ mount, fs: 'ext4', total: 100 * G, used: 50 * G, free: 50 * G });
  const cards = Array.from({ length: 12 }, (_, i) => ({ id: `sd${i}`, type: 'disk', kind: 'HDD', model: `Model ${i}`, capacity: 100 * G, members: [], part_of: '', temp: null, total: 100 * G, used: 50 * G, free: 50 * G, parts: [part(`/mnt/disk${i}`)] }));
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"local_disk_space"')) return route.fulfill({ json: { ok: true, result: { disks: cards } } });
    // the task manager: the same thirty processes, their processor share changing with every request
    if (body.includes('"tasks_sample"')) {
      const t = ++state.taskSamples;
      const list = Array.from({ length: 30 }, (_, i) => ({ pid: 100 + i, ppid: 1, start: '1', state: 'sleep', cpu: (t + i) % 90, mem: (i + 1) * 1024 * 1024, threads: 1, prio: 20, nice: 0, r: null, w: null }));
      const facts = list.map((p, i) => ({ pid: p.pid, start: '1', name: `worker-${String(i).padStart(2, '0')}`, user: 'me', cmd: 'worker', exe: null, ctr: null, kind: 'own', desc: null, critical: false, noaccess: false }));
      return route.fulfill({ json: { ok: true, result: { os: 'linux', actions: true, cores: 1, ram: 16 * G, full: true, procs: list, facts } } });
    }
    if (!body.includes('"local_monitor_sample"')) return route.fallback();
    const n = ++state.samples;
    const ifaces = state.adapters.map((name, i) => ({ name, rx: n * 1000 * (i + 1), tx: n * 500 }));
    const procs = Array.from({ length: 30 }, (_, i) => ({ pid: 100 + i, name: `worker-${i}`, cpu: (n + i) % 90, gpu: null, vram: 0, mem: (i + 1) * 1024 * 1024 }));
    await route.fulfill({ json: { ok: true, result: { cpu: [n * 30, n * 100], cores: [[n * 30, n * 100]], mem: { total: 16 * G, available: 8 * G, free: 4 * G, cached: 2 * G, swap_total: 0, swap_free: 0 }, load: null, uptime: 100 + n, net: { rx: n * 1000, tx: n * 500 }, disks: [], ifaces, cpu_mhz: 3000, gpus: [], cpu_temp: null, procs, info: { hostname: 'pc', os: 'Linux', cpu_model: 'x', devices: { disks: {}, ifaces: {} } } } } });
  });
  /** Five more samples have reached the page. */
  const refreshed = async () => {
    const from = state.samples;
    await expect.poll(() => state.samples, { timeout: 30_000 }).toBeGreaterThanOrEqual(from + 6);
  };
  return { state, refreshed };
}

async function open(page: Page) {
  await page.setViewportSize({ width: 1280, height: 520 });
  bridge = await startBridge();
  await rpc(bridge.url, 'set_settings', { monitor_interval_ms: 250, monitor_cols: { local: ['cpu', 'mem', 'net', 'space', 'procs'] } });
  await page.goto(bridge.url);
  await createVault(page);
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
}

const scrollTo = (page: Page, testid: string, top: number) => page.getByTestId(testid).first().evaluate((el, y) => (el.scrollTop = y), top);
const scrollOf = (page: Page, testid: string) => page.getByTestId(testid).first().evaluate((el) => el.scrollTop);

test('a refresh moves nothing: the list of the monitor with 40 adapters, the pages, the processes', async ({ page }) => {
  const { state, refreshed } = await busyComputer(page);
  await open(page);
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor');
  const item = (name: string) => tab.getByTestId(`md-item-net-${name}`);
  await expect(item('veth39')).toBeAttached({ timeout: 15_000 });

  // the list scrolled down, an item focused: five refreshes later both are where they were
  await item('veth30').scrollIntoViewIfNeeded();
  await item('veth30').focus();
  const top = await scrollOf(page, 'md-side');
  expect(top).toBeGreaterThan(500);
  await item('veth30').evaluate((el) => ((el as HTMLElement & { seen?: boolean }).seen = true));
  const where = async () => (await item('veth30').boundingBox())!.y;
  const y = await where();
  await refreshed();
  expect(await scrollOf(page, 'md-side')).toBe(top);
  expect(await item('veth30').evaluate((el) => [(el as HTMLElement & { seen?: boolean }).seen, el === document.activeElement])).toEqual([true, true]);

  // adapters come and go (above and below what is seen): what is seen stays where it was
  for (const change of [() => state.adapters.push('veth-new'), () => state.adapters.splice(state.adapters.indexOf('veth-new'), 1), () => state.adapters.splice(2, 1), () => state.adapters.splice(2, 0, 'veth02')]) {
    change();
    await refreshed();
    expect(Math.abs((await where()) - y)).toBeLessThan(1);
    expect(await item('veth30').evaluate((el) => el === document.activeElement)).toBe(true);
  }

  // the page of an adapter: it stays scrolled, and a selected value stays selected while the figures change
  await item('veth30').click();
  const value = tab.locator('.tm-tv').first();
  await expect(value).toHaveText('veth30');
  await value.selectText();
  await scrollTo(page, 'md-main', 10_000);
  const main = await scrollOf(page, 'md-main');
  expect(main).toBeGreaterThan(0);
  await refreshed();
  expect(await scrollOf(page, 'md-main')).toBe(main);
  expect(await page.evaluate(() => String(getSelection()))).toBe('veth30');

  // the processes (the task manager): the rows are the same ones after their figures changed, the list stays scrolled
  await tab.getByTestId('md-item-procs').click();
  await page.getByTestId('tk-tab-details').click();
  const grid = page.getByTestId('tk-grid');
  await expect(grid.locator('.tk-gr[data-key="100:1"]')).toBeAttached({ timeout: 15_000 });
  await grid.evaluate((el) => (el.scrollTop = 240));
  const row = grid.locator('.tk-gr[data-key="120:1"]');
  await expect(row).toBeAttached();
  await row.evaluate((el) => ((el as HTMLElement & { seen?: boolean }).seen = true));
  const cpu = await row.locator('[data-col="cpu"]').textContent();
  await expect(row.locator('[data-col="cpu"]')).not.toHaveText(cpu!, { timeout: 15_000 });
  expect(await grid.evaluate((el) => el.scrollTop)).toBe(240);
  expect(await row.evaluate((el) => (el as HTMLElement & { seen?: boolean }).seen)).toBe(true);
  // back on "Performance": the page chosen before and its scrolling are still there
  await page.getByTestId('tk-tab-perf').click();

  // disk space: the cards are updated, not built again
  await tab.getByTestId('md-item-space').click();
  const card = tab.locator('[data-testid="space-card"][data-id="sd9"]');
  await card.scrollIntoViewIfNeeded();
  await card.evaluate((el) => ((el as HTMLElement & { seen?: boolean }).seen = true));
  const space = await scrollOf(page, 'md-main');
  await refreshed();
  expect(await scrollOf(page, 'md-main')).toBe(space);
  expect(await card.evaluate((el) => (el as HTMLElement & { seen?: boolean }).seen)).toBe(true);
});

test('a refresh moves nothing: the column beside the terminal, its open menu, and the bar under it', async ({ page }) => {
  const { refreshed } = await busyComputer(page);
  await open(page);
  await page.getByTestId('mon-col-toggle').click();
  const col = page.getByTestId('mon-col');
  await expect(col.locator('[data-tile="procs"]')).toBeAttached({ timeout: 15_000 });
  await scrollTo(page, 'mon-col-body', 10_000);
  const top = await scrollOf(page, 'mon-col-body');
  expect(top).toBeGreaterThan(0);
  await col.getByTestId('mon-col-pick').click();
  const tick = page.getByTestId('mon-pick-mem');
  await tick.focus();
  const bar = page.getByTestId('mon-cpu');
  await bar.evaluate((el) => ((el as HTMLElement & { seen?: boolean }).seen = true));
  await refreshed();
  expect(await scrollOf(page, 'mon-col-body')).toBe(top);
  await expect(page.getByTestId('mon-col-popover')).toBeVisible();
  expect(await tick.evaluate((el) => el === document.activeElement)).toBe(true);
  expect(await bar.evaluate((el) => (el as HTMLElement & { seen?: boolean }).seen)).toBe(true);
  // a tick made from the menu keeps the focus too
  await page.keyboard.press('Space');
  await expect(col.locator('[data-tile="mem"]')).toHaveCount(0);
  expect(await page.getByTestId('mon-pick-mem').evaluate((el) => el === document.activeElement)).toBe(true);
});
