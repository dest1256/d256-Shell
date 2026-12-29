import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, connectFirst, createVault, PASS, rpc, stoppingProxy } from '../helpers';

// What the disks read and wrote since the connection. The counters are made up by the test, the connection is real.

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const GIB = 1024 ** 3;
/** Sectors of 512 bytes in so many GiB. */
const gib = (n: number) => (n * GIB) / 512;

type Disk = { n: string; r: number; w: number; p: boolean };

/** A server with the disks sda (a partition and an LVM volume on it) and sdb. */
async function mocked(page: Page) {
  const disk = (n: string, r: number, w: number, p = true): Disk => ({ n, r, w, p });
  const state = {
    boot: 'one' as string | null,
    disks: [disk('sda', gib(100), gib(50)), disk('sda2', gib(90), gib(40), false), disk('dm-0', gib(80), gib(30), false), disk('sdb', 5000, 7000)],
    down: false,
    reads: 0,
    sessions: new Set<string>(),
    /** Sessions whose connection has broken: they answer nothing any more. */
    dead: new Set<string>(),
    at: (n: string) => state.disks.find((d) => d.n === n)!,
    /** The same traffic on the disk, on its partition and on the volume above. */
    traffic(read: number, written: number) {
      for (const n of ['sda', 'sda2', 'dm-0']) {
        state.at(n).r += gib(read);
        state.at(n).w += gib(written);
      }
    },
    add: (n: string, r: number, w: number) => state.disks.push(disk(n, r, w)),
    pull: (n: string) => (state.disks = state.disks.filter((d) => d.n !== n)),
    /** Wait until the counters of now have been read. */
    async seen() {
      const n = state.reads;
      await expect.poll(() => state.reads, { timeout: 40_000 }).toBeGreaterThan(n + 1);
    },
  };
  const size = { total: 100 * GIB, used: 10 * GIB, free: 90 * GIB };
  const card = (id: string, over: object) => ({ id, type: 'disk', kind: 'SSD', model: id, capacity: 100 * GIB, members: [], devices: [id], part_of: '', temp: null, parts: [], ...over });
  const cards = [
    card('sda', { ...size, parts: [{ mount: '/', fs: 'ext4', ...size }] }),
    card('sdb', {}),
    card('vg-data', { type: 'volume', kind: 'LVM', members: ['sda'], devices: ['dm-0'], ...size, parts: [{ mount: '/data', fs: 'xfs', ...size }] }),
    card('tank', { type: 'zfs', kind: 'ZFS', devices: [], capacity: null }),
  ];
  let n = 0;
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    const ok = (result: unknown) => route.fulfill({ json: { ok: true, result } });
    const lost = () => route.fulfill({ json: { ok: false, error: { code: 'connection_lost', message: 'Connection to the server lost.' } } });
    if ((body.includes('"method":"disk_io"') || body.includes('"method":"monitor_sample"')) && state.dead.has(JSON.parse(body).params.session_id)) return lost();
    if (body.includes('"method":"disk_io"')) {
      if (state.down) return route.fulfill({ json: { ok: false, error: { code: 'monitor_no_answer', message: 'No disk counters.' } } });
      state.reads++;
      state.sessions.add(JSON.parse(body).params.session_id);
      return ok({ boot: state.boot, unit: 512, disks: state.disks });
    }
    if (body.includes('"method":"disk_space"')) return ok({ disks: cards });
    if (body.includes('"method":"monitor_sample"')) {
      n++;
      return ok({ cpu: [n, n * 10], cores: [[n, n * 10]], mem: { total: GIB, available: GIB / 2, free: 0, cached: 0, swap_total: 0, swap_free: 0 }, load: null, uptime: 100 + n, net: { rx: n, tx: n }, disks: [{ name: 'sda', c: [n, n, n, n, n, n, n, 0] }] });
    }
    return route.continue();
  });
  return state;
}

async function open(page: Page, port?: number) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await rpc(bridge.url, 'set_settings', { sftp_engine: 'builtin', monitor_engine: 'builtin' });
  await rpc(bridge.url, 'save_server', { name: 'Io', host: port ? '127.0.0.1' : 'sshd-password', port: port ?? 22, username: 'tester', password: PASS });
  await page.reload();
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('mon-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
}

/** The Monitor page on "Disk space". */
async function diskSpace(page: Page) {
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor');
  await tab.getByTestId('md-item-space').click();
  return tab;
}

test('counted from the connection: cards, totals without volumes twice, disks that come and go, reset', async ({ page }) => {
  test.setTimeout(120_000);
  const state = await mocked(page);
  await open(page);
  // read right at the connection; the monitor page is opened only after the traffic
  await expect.poll(() => state.reads).toBeGreaterThan(0);
  state.traffic(1, 2);
  const tab = await diskSpace(page);
  const total = (id: string) => tab.getByTestId(`md-session-${id}`);
  const card = (id: string) => tab.locator(`[data-testid="space-card"][data-id="${id}"]`).getByTestId('space-io');
  // the disk, its partition and the LVM volume all wrote 2 GB: it is 2 GB, not 6
  await expect(total('read')).toHaveText('1 GB', { timeout: 15_000 });
  await expect(total('written')).toHaveText('2 GB');
  await expect(total('time')).toHaveText(/\d+ (s|min)/);
  await expect(total('avg')).toContainText('/s');
  await expect(total('boot')).toContainText('read 101 GB, written 52 GB');
  await expect(card('sda')).toHaveText('↓ 1 GB  ↑ 2 GB this session');
  await expect(card('vg-data')).toHaveText('↓ 1 GB  ↑ 2 GB this session');
  await expect(card('sdb')).toHaveText('↓ 0 B  ↑ 0 B this session');
  await expect(card('tank')).toHaveText('This session: no data');
  await page.screenshot({ path: 'screenshots/70-disk-session.png' });

  // a disk plugged in during the session: what it did before is not counted
  state.add('sdc', gib(500), gib(500));
  await state.seen();
  state.at('sdc').w += gib(3);
  await expect(total('written')).toHaveText('5 GB', { timeout: 15_000 });
  await expect(total('read')).toHaveText('1 GB');
  // pulled out again: what it had stays, and is said
  state.pull('sdc');
  await expect(total('gone')).toContainText('sdc · disconnected: ↓ 0 B  ↑ 3 GB', { timeout: 15_000 });
  await expect(total('written')).toHaveText('5 GB');

  // the page of one disk has the same block
  await tab.getByTestId('md-item-disk-sda').click();
  await expect(tab.getByTestId('md-disk-session-written')).toHaveText('2 GB');
  // reset: from now on
  await tab.getByTestId('md-disk-session-reset').click();
  await expect(tab.getByTestId('md-disk-session-written')).toHaveText('0 B');
  await tab.getByTestId('md-item-space').click();
  await expect(total('written')).toHaveText('0 B');
  await expect(total('gone')).toBeHidden();
  state.traffic(0, 1);
  await expect(total('written')).toHaveText('1 GB', { timeout: 15_000 });
});

test('a counter that ran over or went back, and a restart of the server', async ({ page }) => {
  test.setTimeout(120_000);
  const state = await mocked(page);
  // a router that counts sectors in 32 bits, close to the top
  state.at('sda').w = 2 ** 32 - 1000;
  await open(page);
  await expect.poll(() => state.reads).toBeGreaterThan(0);
  const tab = await diskSpace(page);
  const total = (id: string) => tab.getByTestId(`md-session-${id}`);
  await expect(total('written')).toHaveText('0 B', { timeout: 15_000 });
  state.at('sda').w = gib(1) - 1000; // ran over: 1 GiB was written
  await expect(total('written')).toHaveText('1 GB', { timeout: 15_000 });
  // a counter that went back (no overflow): nothing negative and nothing huge
  state.at('sda').w = 100;
  await state.seen();
  await expect(total('written')).toHaveText('1 GB');
  state.at('sda').w += gib(1);
  await expect(total('written')).toHaveText('2 GB', { timeout: 15_000 });
  // another boot_id: the count starts again
  state.boot = 'two';
  state.at('sda').w = 100;
  await expect(total('written')).toHaveText('0 B', { timeout: 15_000 });
  state.at('sda').w += gib(1);
  await expect(total('written')).toHaveText('1 GB', { timeout: 15_000 });
});

test('the count goes on over a broken connection and ends with the tab', async ({ page }) => {
  test.setTimeout(150_000);
  const proxy = await stoppingProxy();
  try {
    const state = await mocked(page);
    await open(page, proxy.port);
    await expect.poll(() => state.reads).toBeGreaterThan(0);
    state.traffic(0, 1);
    await state.seen();
    const before = new Set(state.sessions);
    proxy.cut();
    before.forEach((s) => state.dead.add(s));
    await expect(page.getByTestId('mon-off')).toBeVisible({ timeout: 20_000 });
    await expect(page.getByTestId('tab-state-s1')).toHaveAttribute('data-state', 'off', { timeout: 20_000 });
    state.traffic(0, 1); // written while there was no connection
    await page.getByTestId('terminal').click();
    await page.keyboard.press('Enter'); // reconnect
    await expect.poll(() => [...state.sessions].some((s) => !before.has(s)), { timeout: 60_000 }).toBe(true);
    const tab = await diskSpace(page);
    await expect(tab.getByTestId('md-session-written')).toHaveText('2 GB', { timeout: 15_000 });

    // the tab is closed: a new connection counts from the start
    await page.getByTestId('tab-close-s1').click();
    await page.getByRole('dialog').getByRole('button', { name: 'Close', exact: true }).click();
    await connectFirst(page);
    await expect(page.getByTestId('mon-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
    const again = await diskSpace(page);
    await expect(again.getByTestId('md-session-written')).toHaveText('0 B', { timeout: 15_000 });
  } finally {
    proxy.close();
  }
});

test('the bar item is off until ticked; no counters is "No data", never 0', async ({ page }) => {
  test.setTimeout(90_000);
  const state = await mocked(page);
  state.down = true;
  await open(page);
  await expect(page.getByTestId('mon-diskio')).toHaveCount(0);
  await page.getByTestId('mon-bar-gear').click();
  const row = page.getByTestId('bar-config').locator('[data-testid="bar-row"][data-id="diskio"]');
  await expect(row).toContainText('Disks: read and written this session');
  await expect(row.locator('input')).not.toBeChecked();
  await row.locator('input').check();
  await page.getByTestId('bar-done').click();
  await expect(page.getByTestId('mon-diskio')).toContainText('No data');
  const tab = await diskSpace(page);
  await expect(tab.getByTestId('md-session-none')).toHaveText('No data');
  await expect(tab.getByTestId('md-session-written')).toBeHidden();
  await expect(tab.locator('[data-testid="space-card"][data-id="sda"]').getByTestId('space-io')).toHaveText('This session: no data');
  // the counters come: counted from there
  state.down = false;
  await state.seen();
  state.traffic(0, 1);
  await expect(tab.getByTestId('md-session-written')).toHaveText('1 GB', { timeout: 15_000 });
});
