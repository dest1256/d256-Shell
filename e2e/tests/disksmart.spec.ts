import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { fillColor, fillHex, fillMix, overall, percentFull } from '../../ui/src/fill';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

// The page of one disk: "Read and written" with the figures of SMART, "Space" and the colours of how full a disk is.

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const GIB = 1024 ** 3;

test('how full: a disk as a whole, and the colour of it', () => {
  const part = (used: number, free: number) => ({ used, free });
  expect(percentFull(part(1, 2))).toBe(34); // rounded up, as "df" does
  expect(percentFull({})).toBeNull();
  // the file systems added up; one without figures (a disk that does not answer) has no part in it
  expect(overall([part(90, 10), part(0, 100), {}])).toEqual({ used: 90, free: 110, percent: 45 });
  expect(overall([{}])).toBeNull();
  expect(overall([])).toBeNull();

  expect([0, 50].map(fillColor)).toEqual(['var(--fill-green)', 'var(--fill-green)']);
  expect([75, 90, 100].map(fillColor)).toEqual(['var(--fill-yellow)', 'var(--fill-orange)', 'var(--fill-red)']);
  expect(fillColor(60)).toBe('color-mix(in srgb, var(--fill-yellow) 40%, var(--fill-green))');
  expect(fillMix(95)).toEqual({ from: 'orange', to: 'red', share: 0.5 });
  const hex = (name: string) => ({ green: '#00ff00', yellow: '#ffff00', orange: '#ff8000', red: '#ff0000' })[name]!;
  expect([40, 75, 95].map((p) => fillHex(p, hex))).toEqual(['#00ff00', '#ffff00', '#ff4000']);
});

type Report = { read: number | null; written: number | null; hours: number | null; bad_hours: boolean; why: string; install: string | null };
const good: Report = { read: 28_463_601_130 * 512, written: 42_550_932_630 * 512, hours: 25_120, bad_hours: false, why: '', install: null };

/** A server with the disk sda: "/" 90 % full on 100 GiB, "/data" empty on 300 GiB. */
async function mocked(page: Page, report: () => Report) {
  const state = { smart: 0, written: 1000 };
  const size = (total: number, used: number) => ({ total: total * GIB, used: used * GIB, free: (total - used) * GIB });
  const part = (mount: string, total: number, used: number) => ({ mount, fs: 'ext4', ...size(total, used) });
  const cards = [{ id: 'sda', type: 'disk', kind: 'SSD', model: 'Samsung SSD 870', capacity: 400 * GIB, members: [], devices: ['sda'], part_of: '', temp: null, ...size(400, 90), parts: [part('/', 100, 90), part('/data', 300, 0)] }];
  let n = 0;
  await page.route('**/rpc', async (route) => {
    const body = route.request().postData() ?? '';
    const ok = (result: unknown) => route.fulfill({ json: { ok: true, result } });
    if (body.includes('"method":"disk_smart"')) {
      expect(JSON.parse(body).params.disk).toBe('sda');
      state.smart++;
      return ok(report());
    }
    if (body.includes('"method":"disk_io"')) {
      state.written += 100_000;
      return ok({ boot: 'one', unit: 512, disks: [{ n: 'sda', r: 2 ** 21, w: state.written, p: true }] });
    }
    if (body.includes('"method":"disk_space"')) return ok({ disks: cards });
    if (body.includes('"method":"monitor_sample"')) {
      n++;
      return ok({ cpu: [n, n * 10], cores: [[n, n * 10]], mem: { total: GIB, available: GIB / 2, free: 0, cached: 0, swap_total: 0, swap_free: 0 }, load: null, uptime: 7200 + n, net: { rx: n, tx: n }, disks: [{ name: 'sda', c: [n, n, n, n, n, n, n, 0] }] });
    }
    return route.continue();
  });
  return state;
}

async function diskPage(page: Page, settings: object = {}) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await rpc(bridge.url, 'set_settings', { sftp_engine: 'builtin', monitor_engine: 'builtin', ...settings });
  await page.reload();
  await addServer(page, { name: 'Smart', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('mon-cpu')).toContainText(/\d+%/, { timeout: 15_000 });
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor');
  await tab.getByTestId('md-item-disk-sda').click();
  return tab;
}

/** Nothing of the table is cut off: every figure and name lies inside the block and fits its own box. */
const cut = (page: Page) =>
  page.getByTestId('md-disk-session').evaluate((box) => {
    const edge = box.getBoundingClientRect();
    return [...box.querySelectorAll<HTMLElement>('.io-v, .io-name, button, code')]
      .filter((e) => e.offsetParent)
      .filter((e) => e.scrollWidth > e.clientWidth + 1 || e.getBoundingClientRect().right > edge.right + 1 || e.getBoundingClientRect().left < edge.left - 1)
      .map((e) => e.textContent);
  });

test('read and written: this session, since the start, over the life of the disk; the space of the disk', async ({ page }) => {
  const state = await mocked(page, () => good);
  const tab = await diskPage(page);
  const cell = (id: string) => tab.getByTestId(`md-disk-session-${id}`);
  await expect(cell('life-written')).toHaveText('19.8 TB', { timeout: 15_000 });
  await expect(cell('life-read')).toHaveText('13.3 TB');
  await expect(cell('life-time')).toHaveText('25,120 h');
  await expect(cell('life-time')).toHaveAttribute('title', /do not count the time they sleep/);
  await expect(cell('life-avg')).toHaveText('—');
  await expect(cell('why')).toHaveText('');
  await expect(cell('boot-read')).toHaveText('1 GB');
  await expect(cell('boot-time')).toHaveText(/^2 h \d+ min$/);
  await expect(cell('boot-avg')).toContainText('/s');
  await expect(cell('written')).not.toHaveText('0 B', { timeout: 15_000 });
  // reset: the first row only
  const since = await cell('boot-written').textContent();
  await cell('reset').click();
  await expect(cell('written')).toHaveText('0 B');
  await expect(cell('time')).toHaveText(/^[0-2] s$/);
  expect(since).not.toBe('0 B');
  await expect(cell('boot-written')).not.toHaveText('0 B');
  await expect(cell('life-written')).toHaveText('19.8 TB');

  // "Space": 90 of 400 GiB of the whole disk; the partitions have a bar and "used of", no percentage
  await expect(tab.getByTestId('md-space-pct')).toHaveText('23%');
  const parts = tab.getByTestId('space-part');
  await expect(parts).toHaveCount(2);
  await expect(parts.first()).toContainText('90 GB of 100 GB');
  await expect(parts.first()).not.toContainText('%');
  await expect(parts.first().locator('.sp-bar')).toBeVisible();

  // asked once: leaving the page and coming back does not ask again
  await tab.getByTestId('md-item-cpu').click();
  await tab.getByTestId('md-item-disk-sda').click();
  await expect(cell('life-written')).toHaveText('19.8 TB');
  await page.waitForTimeout(2500);
  expect(state.smart).toBe(1);

  // wide: a table; narrow: a block per row; nowhere is anything cut off
  for (const width of [1700, 1200, 820]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(cell('life-written')).toBeVisible();
    expect(await cut(page), `${width} px`).toEqual([]);
    await tab.getByTestId('md-disk-session').screenshot({ path: `screenshots/170-disk-life-${width}.png` });
    await tab.getByTestId('md-disk-space').screenshot({ path: `screenshots/171-disk-space-${width}.png` });
  }
});

test('a figure that is missing is a dash with the reason; the command can be copied; a broken hour counter', async ({ page }) => {
  await mocked(page, () => ({ read: null, written: 5781731068 * 512, hours: null, bad_hours: true, why: 'tools', install: 'apt install smartmontools' }));
  const tab = await diskPage(page);
  const cell = (id: string) => tab.getByTestId(`md-disk-session-${id}`);
  await expect(cell('life-written')).toHaveText('2.7 TB', { timeout: 15_000 });
  await expect(cell('life-read')).toHaveText('—');
  await expect(cell('life-time')).toHaveText('—');
  await expect(cell('life-time')).toHaveAttribute('title', /not to be believed/);
  await expect(cell('why')).toContainText('smartmontools');
  await expect(cell('install')).toHaveText('apt install smartmontools');
});

for (const theme of ['dark', 'light']) {
  test(`the colours of how full a disk is: ${theme} theme`, async ({ page }) => {
    await mocked(page, () => ({ read: null, written: null, hours: null, bad_hours: false, why: 'root', install: null }));
    const tab = await diskPage(page, { app_theme: theme });
    await expect(tab.getByTestId('md-disk-session-why')).toContainText('root', { timeout: 15_000 });
    await expect(tab.getByTestId('md-disk-session-install')).toBeHidden();
    const colour = (i: number) => tab.getByTestId('space-part').nth(i).locator('.sp-fill').evaluate((e) => getComputedStyle(e).backgroundColor);
    // 90 % is the orange of the theme, an empty file system the green: each a colour of its own, and not "transparent"
    const [orange, green] = [await colour(0), await colour(1)];
    const want = (name: string) =>
      page.evaluate((v) => {
        const probe = document.body.appendChild(document.createElement('div'));
        probe.style.background = `var(--fill-${v})`;
        const got = getComputedStyle(probe).backgroundColor;
        probe.remove();
        return got;
      }, name);
    expect(orange).toBe(await want('orange'));
    expect(green).toBe(await want('green'));
    expect(orange).not.toBe(green);
    await page.setViewportSize({ width: 1700, height: 900 });
    await tab.getByTestId('md-disk-space').screenshot({ path: `screenshots/172-disk-${theme}.png` });
    await tab.getByTestId('md-disk-session').screenshot({ path: `screenshots/173-disk-${theme}.png` });
  });
}
