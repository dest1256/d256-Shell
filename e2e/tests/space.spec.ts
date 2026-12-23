import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const G = 2 ** 30;
const part = (mount: string, total: number, pct: number, role?: string) => ({ mount, fs: 'ext4', role, total: total * G, used: ((total * pct) / 100) * G, free: ((total * (100 - pct)) / 100) * G });
const size = (total: number, pct: number) => ({ total: total * G, used: ((total * pct) / 100) * G, free: ((total * (100 - pct)) / 100) * G });
const card = (id: string, over: object) => ({ id, type: 'disk', kind: 'HDD', model: `Model ${id}`, capacity: 1000 * G, members: [], part_of: '', temp: null, parts: [], ...over });
const DISKS = [
  card('sda', { kind: 'SSD', temp: 31, ...size(200, 4), parts: [part('/', 199, 4), part('/boot/efi', 1, 2, 'boot')] }),
  card('sdb', { ...size(100, 79), parts: [part('/home', 100, 79)] }),
  card('sdc', { ...size(100, 80), parts: [part('/data', 100, 80)] }),
  card('sdd', { ...size(100, 97), parts: [part('/var', 100, 97)] }),
  card('sde', {}),
  card('sdf', { part_of: 'md0' }),
  card('sdg', { unknown: true }),
  card('nas', { type: 'network', kind: 'NFS', model: 'nas.lan:/media', capacity: null, parts: [{ mount: '/mnt/nas', fs: 'nfs4' }] }),
];

async function mockDisks(page: Page, disks: () => unknown) {
  await page.route('**/rpc', async (route) => {
    if (!route.request().postData()?.includes('"disk_space"')) return route.fallback();
    await route.fulfill({ json: { ok: true, result: { disks: disks() } } });
  });
}

async function openLocal(page: Page) {
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
}

async function openServer(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'Space', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('mon-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
}

const openTab = async (page: Page) => {
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  return page.getByTestId('monitor');
};
const barDisks = (page: Page) => page.getByTestId('mon-disk');
const barIds = (page: Page) => barDisks(page).evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.id));
const barConfig = async (page: Page) => (await rpc(bridge.url, 'get_settings') as { monitor_bar: { id: string; on?: boolean; view?: string }[] }).monitor_bar;

test('disk space: the disks of a real server and of this computer', async ({ page }) => {
  await openServer(page);
  await page.getByTestId('mon-col-toggle').click();
  const col = page.getByTestId('mon-col');
  await col.getByTestId('mon-col-target').selectOption('local');
  await col.getByTestId('mon-col-pick').click();
  await col.getByTestId('mon-pick-space').check();
  await col.getByTestId('mon-col-pick').click();
  await expect(col.getByTestId('mon-space').locator('[data-mount="/"]')).toContainText(/of .* free/, { timeout: 15_000 });
  const tab = await openTab(page);
  // right under the memory
  await expect(tab.locator('[data-testid^="md-item-"]').nth(2)).toHaveAttribute('data-testid', 'md-item-space');
  await tab.getByTestId('md-item-space').click();
  await expect(tab.getByTestId('space-sum')).toBeVisible();
  await expect(tab.getByTestId('space-card').filter({ hasText: /of .* free/ }).first()).toBeVisible();
});

test('disk space: cards, their states and colours, the totals and the page of a disk', async ({ page }) => {
  await mockDisks(page, () => DISKS);
  await openServer(page);
  const tab = await openTab(page);
  await tab.getByTestId('md-item-space').click();
  const c = (id: string) => tab.locator(`[data-testid="space-card"][data-id="${id}"]`);
  await expect(c('sdb')).not.toHaveClass(/warn-l|crit-l/);
  await expect(c('sdc')).toHaveClass(/warn-l/);
  await expect(c('sdd')).toHaveClass(/crit-l/);
  await expect(c('sde')).toContainText('Not mounted');
  await expect(c('sdf')).toContainText('Part of md0');
  await expect(c('sdg')).toContainText('No data about used space');
  await expect(c('nas')).toContainText('No answer');
  await expect(c('sda')).toContainText('/, /boot/efi');
  // the share is not counted; the four mounted disks are 500 GB
  await expect(tab.getByTestId('space-sum')).toContainText('500 GB');
  await expect(tab.getByTestId('space-sum')).toContainText('8');
});

test('bottom bar: the default set, ticking, forms, order, reset, and they are remembered', async ({ page }) => {
  await mockDisks(page, () => DISKS);
  await openServer(page);
  // every mounted disk, the fullest first; the boot partition and the empty disks are off
  await expect(barDisks(page).first()).toBeVisible({ timeout: 15_000 });
  await expect.poll(() => barIds(page)).toEqual(['disk:/var', 'disk:/data', 'disk:/home', 'disk:/', 'disk:/mnt/nas']);
  await page.getByTestId('mon-bar-gear').click();
  const dlg = page.getByTestId('bar-config');
  const row = (id: string) => dlg.locator(`[data-testid="bar-row"][data-id="${id}"]`);
  await expect(row('disk:/boot/efi').locator('input')).not.toBeChecked();
  await expect(row('disk:dev:sde').locator('input')).not.toBeChecked();
  await row('disk:/boot/efi').locator('input').check();
  await row('disk:/var').locator('input').uncheck();
  await row('disk:/data').locator('select').selectOption('free');
  // ticks and forms alone keep the fullest first
  await expect.poll(async () => (await barConfig(page)).some((x) => x.id === '@order')).toBe(false);
  await row('net').dragTo(row('cpu'));
  await expect.poll(async () => (await barConfig(page)).slice(0, 2).map((x) => x.id)).toEqual(['net', 'cpu']);
  expect((await barConfig(page)).some((x) => x.id === '@order')).toBe(true);
  await row('uptime').focus();
  await page.keyboard.press('Alt+ArrowUp');
  await dlg.getByTestId('bar-done').click();
  await expect(page.getByTestId('mon-nums').locator('.mon-item').first()).toHaveAttribute('data-testid', 'mon-net');
  await expect(barDisks(page).filter({ hasText: '/data' })).toContainText('free');
  await expect.poll(() => barIds(page)).not.toContain('disk:/var');
  expect(await barIds(page)).toContain('disk:/boot/efi');
  // after a reload of the page
  await page.reload();
  await connectFirst(page);
  await expect(barDisks(page).first()).toBeVisible({ timeout: 20_000 });
  await expect(page.getByTestId('mon-nums').locator('.mon-item').first()).toHaveAttribute('data-testid', 'mon-net');
  expect(await barIds(page)).not.toContain('disk:/var');
  await page.getByTestId('mon-bar-gear').click();
  await dlg.getByTestId('bar-reset').click();
  await expect.poll(() => barConfig(page)).toEqual([]);
  await dlg.getByTestId('bar-done').click();
  await expect.poll(() => barIds(page)).toEqual(['disk:/var', 'disk:/data', 'disk:/home', 'disk:/', 'disk:/mnt/nas']);
});

test('bottom bar: a disk of another server is not shown and not forgotten', async ({ page }) => {
  let disks = DISKS;
  await mockDisks(page, () => disks);
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await rpc(bridge.url, 'set_settings', { monitor_bar: [{ id: 'disk:/srv/other', on: true, view: 'used' }, { id: 'cpu', on: true, view: 'num' }, { id: '@order' }] });
  await page.reload();
  await addServer(page, { name: 'Space', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(barDisks(page).first()).toBeVisible({ timeout: 15_000 });
  expect(await barIds(page)).not.toContain('disk:/srv/other');
  await expect(page.getByTestId('mon-off')).toHaveCount(0);
  await page.getByTestId('mon-bar-gear').click();
  await page.getByTestId('bar-config').locator('[data-id="load"] input').uncheck();
  await expect.poll(async () => (await barConfig(page)).find((x) => x.id === 'disk:/srv/other')?.view).toBe('used');
});

test('bottom bar: in a narrow window the rest goes behind "…", the fullest disks stay longest', async ({ page }) => {
  await mockDisks(page, () => DISKS);
  await openServer(page);
  await expect(barDisks(page).first()).toBeVisible({ timeout: 15_000 });
  await page.setViewportSize({ width: 900, height: 700 });
  const more = page.getByTestId('mon-more');
  await expect(more).toBeVisible();
  await expect(more).toHaveText('…');
  await expect(more).toHaveAttribute('title', /does not fit/);
  const bar = (await page.getByTestId('monitor-bar').boundingBox())!;
  for (const b of [await more.boundingBox(), await page.getByTestId('mon-bar-gear').boundingBox()]) expect(b!.x + b!.width).toBeLessThanOrEqual(bar.x + bar.width + 1);
  // hidden from the end: whatever disks are shown are the first of the order
  const visible = await barDisks(page).evaluateAll((els) => els.filter((e) => (e as HTMLElement).style.display !== 'none').map((e) => (e as HTMLElement).dataset.id));
  expect(visible).toEqual((await barIds(page)).slice(0, visible.length));
  await more.click();
  await expect(page.getByTestId('bar-config')).toBeVisible();
});

test('disk space: a server that cannot say has no such block and no error', async ({ page }) => {
  let asked = 0;
  await mockDisks(page, () => (asked++, null));
  await openServer(page);
  const tab = await openTab(page);
  await expect(tab.getByTestId('md-item-mem')).toBeVisible();
  await expect.poll(() => asked).toBeGreaterThan(0);
  await expect(tab.getByTestId('md-item-space')).toBeHidden();
  await expect(barDisks(page)).toHaveCount(0);
});

// what "This computer" sends on Windows: disks by number and letters, a disk that says nothing, no processor load
test('this computer as Windows sends it: disk names, "No data" instead of 0%, a network drive', async ({ page }) => {
  let n = 0;
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"local_disk_space"'))
      return route.fulfill({ json: { ok: true, result: { disks: [card('C:', { kind: 'NVMe', model: 'Fast 1TB', ...size(1000, 10), parts: [part('C:\\', 1000, 10)] }), card('J:', { type: 'network', kind: '', model: '', capacity: null, ...size(100, 20), parts: [part('J:\\', 100, 20)] })] } } });
    if (!body.includes('"local_monitor_sample"')) return route.fallback();
    n++;
    const c = [n * 10, n * 100, n * 5, n * 10, n * 100, n * 5, n * 100, 0];
    const gpu = { id: '1', name: 'Intel(R) UHD Graphics 770', util: null, engines: { '3D': 1 }, vram_used: 0, vram_total: null, temp: null, power: null };
    const devices = { disks: { '0 C:': { size: 1000 * G, kind: 'NVMe', model: 'Fast 1TB' }, '1': { size: 500 * G, kind: 'HDD', model: 'Slow 500' } }, ifaces: {} };
    await route.fulfill({ json: { ok: true, result: { cpu: null, cores: [], mem: null, load: null, uptime: 100, net: null, disks: [{ name: '0 C:', c }, { name: '1' }], ifaces: [{ name: 'Intel(R) Wi-Fi 6E', rx: n, tx: n }], cpu_mhz: null, gpus: [gpu, { ...gpu, id: '2', name: 'Card without counters', engines: {}, vram_used: null }], cpu_temp: null, procs: [], info: { hostname: 'pc', os: 'Windows', cpu_model: 'x', devices } } } });
  });
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await openLocal(page);
  const tab = await openTab(page);
  const item = (name: string) => tab.getByTestId(`md-item-disk-${name}`);
  await expect(item('0 C:')).toContainText('Disk 0 (C:)');
  await expect(item('0 C:')).toContainText(/NVMe \d+%/, { timeout: 15_000 });
  await expect(item('1')).toContainText('Disk 1');
  await expect(item('1')).toContainText('No data');
  await expect(tab.getByTestId('md-item-cpu')).toContainText('No data');
  // processor, memory, disk space, disks, networks, the adapter, video cards, processes
  const order = await tab.locator('[data-testid^="md-item-"]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.testid));
  expect(order).toEqual(['md-item-cpu', 'md-item-mem', 'md-item-space', 'md-item-disk-0 C:', 'md-item-disk-1', 'md-item-nets', 'md-item-net-Intel(R) Wi-Fi 6E', 'md-item-gpu-1', 'md-item-gpu-2', 'md-item-procs']);
  await expect(tab.getByTestId('md-item-gpu-1')).toContainText('Intel(R) UHD Graphics 770');
  await expect(tab.getByTestId('md-item-gpu-2')).toContainText('3D No data');
  await item('1').click();
  await expect(tab).toContainText('Slow 500');
  await expect(tab).not.toContainText('/dev/');
  await tab.getByTestId('md-item-space').click();
  await expect(tab.locator('[data-testid="space-card"][data-id="J:"]')).toContainText('J:\\ · Network drive');
  await expect(tab.locator('[data-testid="space-card"][data-id="C:"]')).toContainText('C:\\ · Fast 1TB');
});

// the setting "Windows data source": shown where a sample names its sources; "No data" with the reason
test('windows data source: hidden on Linux; what it says, the counters that do not answer, the graphs start again', async ({ page }) => {
  let windows = false;
  let mode = 'auto';
  let n = 0;
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"set_settings"') && body.includes('monitor_windows_source')) mode = 'pdh';
    if (!windows || !body.includes('"local_monitor_sample"')) return route.fallback();
    n++;
    const ok = mode !== 'pdh';
    const t = n * 1000;
    const why = ok ? {} : { cpu: 'counters:0xC0000BB8', mhz: 'counters:0xC0000BB8', disks: 'counters:0xC0000BB8', net: 'counters:0xC0000BB8', procs: 'counters:0xC0000BB8', gpu: 'counters:0xC0000BB8' };
    const source = ok ? { cpu: 'direct', mhz: 'direct', disks: 'direct', net: 'direct', procs: 'direct', gpu: 'counters' } : { cpu: null, mhz: null, disks: null, net: null, procs: null, gpu: null };
    await route.fulfill({ json: { ok: true, result: { windows_source: mode, source, why, cpu: ok ? [t / 10, t] : null, cores: ok ? [[t / 10, t]] : [], mem: null, load: null, uptime: 100, net: ok ? { rx: n, tx: n } : null, disks: [], ifaces: [], cpu_mhz: ok ? 3000 : null, gpus: [], cpu_temp: null, procs: [], info: { hostname: 'pc', os: 'Windows', cpu_model: 'x', devices: { disks: {}, ifaces: {} } } } } });
  });
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  const openSettings = async () => {
    await page.getByTestId('settings').click();
    await page.getByTestId('settings-tab-monitor').click();
  };
  await openSettings();
  await expect(page.getByTestId('set-mon-interval')).toBeVisible();
  await expect(page.getByTestId('set-win-source')).toHaveCount(0);
  await page.keyboard.press('Escape');
  windows = true;
  await openLocal(page);
  await openSettings();
  await expect(page.getByTestId('set-win-source')).toHaveValue('auto');
  await expect(page.getByTestId('set-win-now')).toHaveText('Now: direct calls; Video cards: performance counters');
  await page.keyboard.press('Escape');
  const tab = await openTab(page);
  await expect(tab.getByTestId('md-item-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
  await expect(page.getByTestId('md-counters-down')).toBeHidden();
  await openSettings();
  await page.getByTestId('set-win-source').selectOption('pdh');
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('md-counters-down')).toHaveText('Windows counters do not respond. Choose "Automatic".', { timeout: 15_000 });
  await expect(tab.getByTestId('md-item-cpu')).toContainText('No data');
  await expect(tab.getByTestId('md-item-cpu')).toHaveAttribute('title', 'The performance counters answered 0xC0000BB8');
  await expect(tab.getByTestId('md-item-none-disks')).toContainText('No data');
  await expect(tab.getByTestId('md-item-none-net')).toContainText('No data');
  await expect(tab.getByTestId('md-item-cpu')).not.toContainText('0%');
  expect((await rpc(bridge.url, 'get_settings') as { monitor_windows_source: string }).monitor_windows_source).toBe('pdh');
});
