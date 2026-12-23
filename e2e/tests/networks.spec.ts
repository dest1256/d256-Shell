import { test, expect, Page } from '@playwright/test';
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
  const state = { samples: 0, nets: server() };
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"local_disk_space"')) return route.fulfill({ json: { ok: true, result: { disks: [] } } });
    if (!body.includes('"local_monitor_sample"')) return route.fallback();
    const n = ++state.samples;
    const ifaces = state.nets.map((x) => ({ name: x.name, rx: n * 1_000_000, tx: n * 250_000 }));
    await route.fulfill({ json: { ok: true, result: { cpu: [n * 30, n * 100], cores: [[n * 30, n * 100]], mem: { total: 16 * G, available: 8 * G, free: 4 * G, cached: 2 * G, swap_total: 0, swap_free: 0 }, load: null, uptime: n, net: { rx: n * 1_000_000, tx: n * 250_000 }, disks: [], ifaces, nets: state.nets, net_by: 'route', cpu_mhz: 3000, info: { hostname: 'nas', os: 'Linux', cpu_model: 'x', devices: { disks: {} } } } } });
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
