import { test, expect, Locator, Page } from '@playwright/test';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const G = 2 ** 30;

type Net = { name: string; group: string; kind: string; state: string; speed_mbit: number | null; ips: string[]; mac: string | null; auto_hidden: boolean; counted: boolean; under: boolean };
const net = (name: string, group: string, kind: string, o: Partial<Net> = {}): Net => ({ name, group, kind, state: 'up', speed_mbit: null, ips: [], mac: null, auto_hidden: group === 'docker', counted: false, under: false, ...o });

/** A Docker server as the core describes it: one card, docker0, four networks and twenty veth. */
function server() {
  const nets = [net('enp2s0', 'physical', 'ethernet', { speed_mbit: 2500, ips: ['192.168.1.20'], counted: true }), net('docker0', 'docker', 'docker_bridge', { ips: ['172.17.0.1'] })];
  for (let i = 0; i < 4; i++) nets.push(net(`br-00000000000${i}`, 'docker', 'docker_bridge', { ips: [`172.${18 + i}.0.1`] }));
  for (let i = 0; i < 20; i++) nets.push(net(`veth${String(i).padStart(4, '0')}`, 'docker', 'veth', { under: true }));
  return nets;
}

async function mocked(page: Page) {
  const state = { samples: 0, nets: server(), rate: {} as Record<string, number>, mhz: 3000 as number | null, model: 'x' as string | null };
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"local_disk_space"')) return route.fulfill({ json: { ok: true, result: { disks: [] } } });
    if (!body.includes('"local_monitor_sample"')) return route.fallback();
    const n = ++state.samples;
    const ifaces = state.nets.map((x) => ({ name: x.name, rx: n * (state.rate[x.name] ?? 1_000_000), tx: n * 250_000 }));
    await route.fulfill({ json: { ok: true, result: { cpu: [n * 30, n * 100], cores: [[n * 30, n * 100]], mem: { total: 16 * G, available: 8 * G, free: 4 * G, cached: 2 * G, swap_total: 0, swap_free: 0 }, load: null, uptime: n, net: { rx: n * 1_000_000, tx: n * 250_000 }, disks: [], ifaces, nets: state.nets, net_by: 'route', cpu_mhz: state.mhz, info: { hostname: 'nas', os: 'Linux', cpu_model: state.model, devices: { disks: {} } } } } });
  });
  const refreshed = async () => {
    const from = state.samples;
    await expect.poll(() => state.samples, { timeout: 30_000 }).toBeGreaterThanOrEqual(from + 4);
  };
  return { state, refreshed };
}

async function openMonitor(page: Page, create = true) {
  await page.goto(bridge.url);
  if (create) await createVault(page);
  else {
    await page.getByTestId('master').fill('e2e-master-pass');
    await page.getByTestId('unlock').click();
  }
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  await expect(page.getByTestId('md-item-nets')).toBeVisible({ timeout: 15_000 });
}

test('the list hides the virtual networks, the page "Networks" shows all of them, and the choices are kept', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const { state, refreshed } = await mocked(page);
  const dir = mkdtempSync(join(tmpdir(), 'd256shell-nets-'));
  bridge = await startBridge(dir);
  await rpc(bridge.url, 'set_settings', { monitor_interval_ms: 250 });
  await openMonitor(page);
  const tab = page.getByTestId('monitor');
  const listed = tab.locator('[data-testid^="md-item-net-"]');
  const rows = tab.getByTestId('nets-row');
  const row = (name: string) => tab.locator(`.x-row[data-net="${name}"]`);

  await expect(listed).toHaveCount(1);
  await expect(tab.getByTestId('md-item-hidden')).toHaveText('Hidden: 25');
  // "Networks" stands right before the adapters
  const order = await tab.getByTestId('md-side').locator('> button').evaluateAll((l) => l.map((x) => x.getAttribute('data-testid')));
  expect(order.indexOf('md-item-nets') + 1).toBe(order.indexOf('md-item-net-enp2s0'));

  await tab.getByTestId('md-item-hidden').click();
  await expect(rows).toHaveCount(26);
  await expect(tab.getByTestId('nets-stat-active')).toHaveText('26');
  await expect(tab.getByTestId('nets-stat-all')).toHaveText('26');
  // the total is the counted card alone, not the sum of 26
  await expect(tab.getByTestId('nets-stat-rx')).toHaveText(await row('enp2s0').locator('.x-rate > div').first().textContent().then((t) => t!.replace('↓ ', '')), { timeout: 5000 });
  await expect(tab.getByTestId('nets-sum')).toHaveAttribute('title', /enp2s0 \(they carry the default route\)/);

  // one network switched on, a whole group, then back
  await row('docker0').locator('input').check();
  await expect(listed).toHaveCount(2);
  await tab.getByTestId('nets-group').nth(1).getByTestId('nets-all').click();
  await expect(listed).toHaveCount(26);
  await expect(tab.getByTestId('md-item-hidden')).toHaveCount(0);
  await tab.getByTestId('nets-reset').click();
  await expect(listed).toHaveCount(1);

  await tab.getByTestId('nets-search').fill('192.168');
  await expect(rows).toHaveCount(1);
  await tab.getByTestId('nets-search').fill('');
  await expect(rows).toHaveCount(26);

  // a group of the user's own, a card dragged into it, a group folded
  await tab.getByTestId('nets-grouping').selectOption('own');
  await tab.getByTestId('nets-add-group').click();
  await page.getByTestId('prompt-input').fill('Home');
  await page.getByTestId('prompt-ok').click();
  const home = tab.getByTestId('nets-group').filter({ hasText: 'Home' });
  await row('enp2s0').dragTo(home);
  await expect(home.locator('.muted').first()).toHaveText('1');
  await home.getByTestId('nets-fold').click();
  await expect(rows).toHaveCount(25);
  await home.getByTestId('nets-fold').click();

  // the right button: own name (seen everywhere, the real one in the tooltip)
  await row('enp2s0').click({ button: 'right' });
  await page.getByTestId('net-ctx-rename').click();
  await expect(page.getByTestId('net-veth-warn')).toHaveCount(0);
  await page.getByTestId('net-name').fill('LAN');
  await page.getByTestId('net-name-ok').click();
  await expect(tab.getByTestId('md-item-net-enp2s0').locator('.tm-name')).toHaveText('LAN');
  await expect(tab.getByTestId('md-item-net-enp2s0')).toHaveAttribute('title', 'Real name: enp2s0');
  await row('veth0001').click({ button: 'right' });
  await page.getByTestId('net-ctx-rename').click();
  await expect(page.getByTestId('net-veth-warn')).toBeVisible();
  await page.keyboard.press('Escape');
  await row('veth0001').click({ button: 'right' });
  await page.getByTestId('net-ctx-group').click();
  await page.getByTestId('net-ctx-to-Home').click();
  await expect(home.locator('.muted').first()).toHaveText('2');

  // a hidden network opens its page and stays there
  await row('veth0002').click();
  await expect(tab.getByTestId('md-title')).toHaveText('veth0002');
  await refreshed();
  await expect(tab.getByTestId('md-title')).toHaveText('veth0002');

  // a container is restarted: its veth gets another name; nothing breaks and the new one is hidden too
  await tab.getByTestId('md-item-nets').click();
  state.nets = state.nets.map((n) => (n.name === 'veth0001' ? { ...n, name: 'vethffff' } : n));
  await expect(row('vethffff')).toBeAttached();
  await expect(row('veth0001')).toHaveCount(0);
  await expect(rows).toHaveCount(26);
  await expect(listed).toHaveCount(1);
  await expect(home.locator('.muted').first()).toHaveText('1');

  // kept in settings.v2.json and there after a restart of the program
  await expect.poll(async () => (await rpc(bridge.url, 'nets_get', { target: 'local' })).prefs?.names?.enp2s0).toBe('LAN');
  await bridge.stop();
  bridge = await startBridge(dir);
  await openMonitor(page, false);
  await expect(page.getByTestId('md-item-net-enp2s0').locator('.tm-name')).toHaveText('LAN');
  await page.getByTestId('md-item-nets').click();
  await expect(page.getByTestId('nets-grouping')).toHaveValue('own');
  expect(errors).toEqual([]);
});

test('a computer that tells no frequency and no model: neither is shown, and no dash in their place', async ({ page }) => {
  const { state } = await mocked(page);
  state.mhz = null;
  state.model = null;
  bridge = await startBridge();
  await rpc(bridge.url, 'set_settings', { monitor_interval_ms: 250 });
  await openMonitor(page);
  const tab = page.getByTestId('monitor');
  await expect(tab.getByTestId('md-item-cpu').locator('.tm-sub')).toHaveText(/^\d+%$/);
  await expect(tab.getByTestId('stat-cpu-util')).toHaveText(/\d+%/);
  await expect(tab.getByTestId('stat-cpu-speed')).toBeHidden();
  await expect(tab.getByTestId('md-main').locator('.tm-model')).toHaveText('');
});

test('40 adapters and more: the page "Networks" stays where it is scrolled', async ({ page }) => {
  const { state, refreshed } = await mocked(page);
  for (let i = 0; i < 20; i++) state.nets.push(net(`vethx${i}`, 'docker', 'veth', { under: true }));
  await page.setViewportSize({ width: 1280, height: 520 });
  bridge = await startBridge();
  await rpc(bridge.url, 'set_settings', { monitor_interval_ms: 250 });
  await openMonitor(page);
  const tab = page.getByTestId('monitor');
  await tab.getByTestId('md-item-nets').click();
  await expect(tab.getByTestId('nets-row')).toHaveCount(46);
  const box = tab.locator('.x-row[data-net="vethx5"] input');
  await box.scrollIntoViewIfNeeded();
  await box.focus();
  const top = await tab.getByTestId('md-main').evaluate((el) => el.scrollTop);
  expect(top).toBeGreaterThan(400);
  await refreshed();
  state.nets.splice(3, 1);
  await refreshed();
  expect(await box.evaluate((el) => el === document.activeElement)).toBe(true);
  expect(Math.abs((await tab.getByTestId('md-main').evaluate((el) => el.scrollTop)) - top)).toBeLessThan(45);
});

/** Drag by the mouse onto the upper or the lower half of the target. */
async function dragTo(page: Page, from: Locator, to: Locator, after = false) {
  await from.scrollIntoViewIfNeeded();
  const a = (await from.boundingBox())!;
  await page.mouse.move(a.x + 60, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(a.x + 60, a.y + a.height / 2 + 12, { steps: 3 });
  const b = (await to.boundingBox())!;
  await page.mouse.move(b.x + 60, b.y + (after ? b.height - 3 : 3), { steps: 6 });
  await expect(page.getByTestId('order-ghost')).toBeVisible();
  await page.mouse.up();
}

test('the order of the networks: dragged and by keys, one for the page and the list, sorting, and the reset of the order alone', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const { state, refreshed } = await mocked(page);
  state.nets.splice(1, 0, net('enp3s0', 'physical', 'ethernet'), net('enp4s0', 'physical', 'ethernet'));
  await page.setViewportSize({ width: 1280, height: 900 });
  bridge = await startBridge();
  await rpc(bridge.url, 'set_settings', { monitor_interval_ms: 250 });
  await openMonitor(page);
  const tab = page.getByTestId('monitor');
  await tab.getByTestId('md-item-nets').click();
  const row = (name: string) => tab.locator(`.x-row[data-net="${name}"]`);
  const names = () => tab.getByTestId('nets-row').evaluateAll((l) => l.map((x) => x.getAttribute('data-net')!));
  const physical = async () => (await names()).filter((n) => n.startsWith('enp'));
  const listed = () => tab.locator('.tm-item[data-net]').evaluateAll((l) => l.map((x) => x.getAttribute('data-net')!));
  const groups = () => tab.getByTestId('nets-group').evaluateAll((l) => l.map((x) => x.getAttribute('data-order')!));
  const header = (id: string) => tab.locator(`[data-order="g:type:${id}"]`);
  const stored = async () => (await rpc(bridge.url, 'nets_get', { target: 'local' })).prefs;
  await expect(tab.getByTestId('nets-reset-order')).toBeDisabled();

  // dragged within its group; the list on the left follows
  await dragTo(page, row('enp4s0'), row('enp2s0'));
  await expect.poll(physical).toEqual(['enp4s0', 'enp2s0', 'enp3s0']);
  await expect.poll(listed).toEqual(['enp4s0', 'enp2s0', 'enp3s0']);
  await expect(tab.getByTestId('md-title')).toHaveText('Networks'); // the drag opened nothing
  await row('enp4s0').focus();
  await page.keyboard.press('Alt+ArrowDown');
  await expect.poll(physical).toEqual(['enp2s0', 'enp4s0', 'enp3s0']);
  await expect(row('enp4s0')).toBeFocused();
  // a network does not leave its type: dragged onto another one, it stops at the end of its own
  await dragTo(page, row('enp4s0'), row('docker0'), true);
  await expect.poll(async () => (await names()).slice(0, 4)).toEqual(['enp2s0', 'enp3s0', 'enp4s0', 'docker0']);

  // the groups among themselves, the standard ones too
  expect(await groups()).toEqual(['g:type:physical', 'g:type:docker']);
  await dragTo(page, header('docker'), header('physical'));
  await expect.poll(groups).toEqual(['g:type:docker', 'g:type:physical']);
  await expect.poll(async () => (await names())[0]).toBe('docker0');
  await header('physical').focus();
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(groups).toEqual(['g:type:physical', 'g:type:docker']);

  // a hidden network keeps its place
  await row('enp4s0').locator('input').uncheck();
  await dragTo(page, row('enp3s0'), row('enp2s0'));
  await expect.poll(physical).toEqual(['enp3s0', 'enp2s0', 'enp4s0']);
  await row('enp4s0').locator('input').check();
  await expect.poll(listed).toEqual(['enp3s0', 'enp2s0', 'enp4s0']);
  // the list on the left is dragged too, and the page follows
  await dragTo(page, tab.getByTestId('md-item-net-enp4s0'), tab.getByTestId('md-item-net-enp3s0'));
  await expect.poll(physical).toEqual(['enp4s0', 'enp3s0', 'enp2s0']);

  // a new network: the end of its group; veth have no place of their own
  state.nets.push(net('enp0s9', 'physical', 'ethernet'), net('veth00000', 'docker', 'veth', { under: true }));
  await refreshed();
  await expect.poll(physical).toEqual(['enp4s0', 'enp3s0', 'enp2s0', 'enp0s9']);
  await expect.poll(async () => (await names()).filter((n) => n.startsWith('veth')).slice(0, 2)).toEqual(['veth0000', 'veth00000']);
  expect((await names()).at(-1)!.startsWith('veth')).toBe(true);
  expect((await stored()).order.filter((n: string) => n.startsWith('veth'))).toEqual([]);

  // sorting by name; by speed: not under the mouse and not more often than every 5 s
  await tab.getByTestId('nets-sort').selectOption('name');
  await expect.poll(physical).toEqual(['enp0s9', 'enp2s0', 'enp3s0', 'enp4s0']);
  state.rate = { enp2s0: 9_000_000, enp3s0: 5_000_000, enp4s0: 3_000_000, enp0s9: 2_000_000 };
  await refreshed();
  await tab.getByTestId('nets-sort').selectOption('speed');
  await expect.poll(physical).toEqual(['enp2s0', 'enp3s0', 'enp4s0', 'enp0s9']);
  await row('enp2s0').hover();
  state.rate = { enp0s9: 9_000_000, enp4s0: 5_000_000 };
  await page.waitForTimeout(6500);
  expect(await physical()).toEqual(['enp2s0', 'enp3s0', 'enp4s0', 'enp0s9']);
  await page.mouse.move(5, 5);
  await expect.poll(async () => (await physical()).slice(0, 2), { timeout: 8000 }).toEqual(['enp0s9', 'enp4s0']);
  // dragging takes what is on the screen as the user's own order
  await dragTo(page, row('enp4s0'), row('enp0s9'));
  await expect(tab.getByTestId('nets-sort')).toHaveValue('own');
  await expect.poll(async () => (await physical()).slice(0, 2)).toEqual(['enp4s0', 'enp0s9']);

  // the reset of the order leaves names, hidden ones and the grouping
  await row('enp2s0').click({ button: 'right' });
  await page.getByTestId('net-ctx-rename').click();
  await page.getByTestId('net-name').fill('LAN');
  await page.getByTestId('net-name-ok').click();
  await row('enp3s0').locator('input').uncheck();
  await tab.getByTestId('nets-reset-order').click();
  await expect.poll(physical).toEqual(['enp2s0', 'enp3s0', 'enp4s0', 'enp0s9']);
  await expect(row('enp2s0').locator('.x-n1')).toHaveText('LAN');
  await expect(row('enp3s0').locator('input')).not.toBeChecked();
  await expect.poll(async () => (await stored()).order).toEqual([]);
  expect(errors).toEqual([]);
});

// ------------------------------------------------------------------ the video card of a server

/** A server monitor answered by the test: an NVIDIA card (`state.why`: no figures) and an AMD one from /sys. */
async function gpuServer(page: Page) {
  const state = { samples: 0, why: null as string | null, cards: true, asked: [] as (string[] | undefined)[], stops: 0 };
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"disk_space"')) return route.fulfill({ json: { ok: true, result: { disks: [] } } });
    if (body.includes('"monitor_gpu_stop"')) state.stops++;
    if (!body.includes('"monitor_sample"')) return route.fallback();
    const n = ++state.samples;
    state.asked.push((JSON.parse(body) as { params: { want?: string[] } }).params.want);
    const none = { util: null, engines: {}, vram_used: null, vram_total: null, temp: null, power: null, power_limit: null, fan: null, clock: null };
    const figures = { util: 65, vram_used: 14 * G, vram_total: 24 * G, temp: 68, power: 250, power_limit: 350, fan: 56, clock: 1700 };
    const gpus = state.cards ? [{ ...none, id: '0', name: 'NVIDIA GeForce RTX 3090', ...(state.why ? {} : figures) }, { ...none, id: 'sys0', name: 'AMD Radeon', temp: 47 }] : [];
    await route.fulfill({ json: { ok: true, result: { cpu: [n * 30, n * 100], cores: [[n * 30, n * 100]], mem: { total: 16 * G, available: 8 * G, free: 4 * G, cached: 2 * G, swap_total: 0, swap_free: 0 }, load: null, uptime: n, net: { rx: n, tx: n }, disks: [], ifaces: [{ name: 'eth0', rx: n, tx: n }], nets: [net('eth0', 'physical', 'ethernet', { counted: true })], net_by: 'route', cpu_mhz: 3000, gpus, gpu_procs: state.why ? [] : [{ pid: 2211, name: 'ffmpeg', vram: G, gpu: '0' }], ...(state.why ? { why: { gpu: state.why } } : {}), info: { hostname: 'srv', os: 'Linux', cpu_model: 'x', devices: { disks: {} } } } } });
  });
  return state;
}

test('the video cards of a server: figures, processes, "No data" with advice, no card no item', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const state = await gpuServer(page);
  bridge = await startBridge();
  await rpc(bridge.url, 'set_settings', { monitor_interval_ms: 250 });
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'srv', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  const bar = page.getByTestId('monitor-bar').filter({ visible: true });
  // by default the bar does not show the video card, and nothing asks for it
  await expect(bar.getByTestId('mon-cpu')).toContainText('%', { timeout: 15_000 });
  await expect.poll(() => state.asked.length).toBeGreaterThan(2);
  await expect(bar.getByTestId('mon-gpu3d')).toHaveCount(0);
  expect(state.asked.every((w) => w && !w.includes('gpu'))).toBe(true);
  expect(state.stops).toBe(0);
  // the monitor tab shows the card: it is asked for; back at the terminal it is stopped
  await bar.click({ position: { x: 20, y: 5 } });
  await expect.poll(() => state.asked.at(-1)).toBeUndefined();
  await page.getByTestId('pane-term').filter({ visible: true }).click();
  await expect.poll(() => state.stops).toBe(1);
  await expect.poll(() => state.asked.at(-1)?.includes('gpu')).toBe(false);
  // added to the bar by hand
  await bar.getByTestId('mon-bar-gear').click();
  for (const id of ['server.gpu3d', 'server.vram', 'server.gputemp']) await page.locator(`[data-testid="bar-row"][data-id="${id}"] input`).check();
  await page.getByTestId('bar-done').click();
  await expect.poll(() => state.asked.at(-1)?.includes('gpu')).toBe(true);
  await expect(bar.getByTestId('mon-gpu3d')).toContainText('65%', { timeout: 15_000 });
  await expect(bar.getByTestId('mon-vram')).toContainText('24 GB');
  await expect(bar.getByTestId('mon-gputemp')).toContainText('68 °C');
  await bar.click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor').filter({ visible: true });
  await tab.getByTestId('md-item-gpu-0').click();
  await expect(tab.getByTestId('stat-gpu-load')).toHaveText('65%');
  await expect(tab.getByTestId('md-gpu-none')).toBeHidden();
  await expect(tab.getByTestId('stat-gpu-fan')).toHaveText('56%');
  await expect(tab.getByTestId('md-gpu-proc')).toContainText(['ffmpeg']);
  // the second card is its own item and has only what /sys gives
  await tab.getByTestId('md-item-gpu-sys0').click();
  await expect(tab.getByTestId('stat-gpu-temp')).toHaveText('47 °C');
  await expect(tab.getByTestId('stat-gpu-load')).toHaveText('—');
  await expect(tab.getByTestId('md-gpu-procs')).toBeHidden();

  // commands cannot be run: no data and the advice; the /sys card is not concerned
  await tab.getByTestId('md-item-gpu-0').click();
  state.why = 'no_command';
  await expect(tab.getByTestId('md-gpu-why')).toContainText('Choose the built-in engine');
  await expect(tab.getByTestId('md-item-gpu-0')).toContainText('No data');
  await page.getByTestId('pane-term').filter({ visible: true }).click();
  await expect(bar.getByTestId('mon-gpu3d')).toContainText('No data');
  await expect(bar.getByTestId('mon-vram')).toContainText('No data');
  await expect(page.getByTestId('hostkey-dialog')).toHaveCount(0);

  state.cards = false;
  state.why = null;
  await expect(bar.getByTestId('mon-gpu3d')).toHaveCount(0);
  await page.getByTestId('pane-monitor').filter({ visible: true }).click();
  await expect(tab.locator('[data-testid^="md-item-gpu-"]')).toHaveCount(0);
  expect(errors).toEqual([]);
});
