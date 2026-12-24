// The order of the indicators: the column, its window of indicators and the list of the "Monitor" tab.
import { test, expect, Locator, Page } from '@playwright/test';
import { chmodSync, mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

/** A stand-in for nvidia-smi with two cards. */
function twoCards(): string {
  const dir = join(tmpdir(), `d256shell-e2e-order-${Date.now()}`);
  mkdirSync(dir, { recursive: true });
  const p = join(dir, 'nvidia-smi');
  const card = (i: number) => `echo '${i}, Card ${i}, ${i}0, 300, 4096, 40, 20.00, 75.00, 30, 1000'`;
  writeFileSync(p, ['#!/bin/sh', 'case "$1" in', `  --query-gpu*) ${card(0)}; ${card(1)};;`, "  --query-compute-apps*) echo '1, 100';;", 'esac', ''].join('\n'));
  chmodSync(p, 0o755);
  return p;
}

async function openColumn(page: Page) {
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await expect(page.getByTestId('mon-col-toggle')).toBeVisible();
  if (!(await page.getByTestId('mon-col').isVisible())) await page.getByTestId('mon-col-toggle').click();
  await expect(page.getByTestId('mon-col').locator('[data-tile="mem"]')).toBeVisible({ timeout: 15_000 });
}

const tiles = (col: Locator) => col.getByTestId('mon-tile').evaluateAll((l) => l.map((e) => (e as HTMLElement).dataset.tile!.replace(/^disk:.*/, 'disk')));
/** The tiles without the disks of the test machine repeated. */
const kinds = async (col: Locator) => (await tiles(col)).filter((x, i, a) => x !== 'disk' || a[i - 1] !== 'disk');
const settings = async () => (await rpc(bridge.url, 'get_settings')) as { monitor_order: Record<string, string[]>; monitor_side_order: Record<string, string[]>; monitor_cols: Record<string, string[]> };

/** Drag by the mouse: onto the upper or the lower half of the target. */
async function drag(page: Page, from: Locator, to: Locator, after: boolean, opts: { shift?: boolean; hold?: number } = {}) {
  await from.scrollIntoViewIfNeeded();
  const a = (await from.boundingBox())!;
  if (opts.shift) await page.keyboard.down('Shift');
  await page.mouse.move(a.x + 8, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(a.x + 8, a.y + a.height / 2 + 12, { steps: 3 });
  await to.scrollIntoViewIfNeeded();
  const b = (await to.boundingBox())!;
  await page.mouse.move(b.x + 10, b.y + (after ? b.height - 3 : 3), { steps: 6 });
  // the figures are updated under the pointer
  if (opts.hold) await page.waitForTimeout(opts.hold);
  await expect(page.getByTestId('order-ghost')).toBeVisible();
  await page.mouse.up();
  if (opts.shift) await page.keyboard.up('Shift');
}

test('order: the column starts as in 1.10.0, cards and rows are dragged and moved by keys, the reset forgets it', async ({ page }) => {
  bridge = await startBridge(undefined, { D256SHELL_NVIDIA_SMI: twoCards() });
  await page.setViewportSize({ width: 1280, height: 1100 });
  await page.goto(bridge.url);
  await createVault(page);
  await openColumn(page);
  const col = page.getByTestId('mon-col');
  await col.getByTestId('mon-col-pick').click();
  await col.getByTestId('mon-pick-gpu3d:1').check();
  await col.getByTestId('mon-pick-vram:0').uncheck();
  await col.getByTestId('mon-pick-disk').check();
  await col.getByTestId('mon-pick-net').check();
  await col.getByTestId('mon-col-pick').click();
  // processor, memory, video cards, disks, network
  await expect.poll(() => kinds(col)).toEqual(['cpu', 'mem', 'gpu3d:0', 'gpu3d:1', 'disk', 'net']);
  expect((await settings()).monitor_order['local']).toBeUndefined();

  // one card goes below the disks, the other stays above them; the figures keep coming during the drag
  const head = (id: string) => col.locator(`[data-tile="${id}"] .mt-head`);
  const lastDisk = col.locator('[data-tile^="disk:"]').last();
  await drag(page, head('gpu3d:1'), lastDisk, true, { hold: 4500 });
  await expect.poll(() => kinds(col)).toEqual(['cpu', 'mem', 'gpu3d:0', 'disk', 'gpu3d:1', 'net']);
  // the keys
  await col.locator('[data-tile="net"]').focus();
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(() => kinds(col)).toEqual(['cpu', 'mem', 'gpu3d:0', 'disk', 'net', 'gpu3d:1']);
  await expect(col.locator('[data-tile="net"]')).toBeFocused();
  // Shift: all disks at once, above the processor
  await drag(page, col.locator('[data-tile^="disk:"] .mt-head').first(), col.locator('[data-tile="cpu"]'), false, { shift: true });
  await expect.poll(() => kinds(col)).toEqual(['disk', 'cpu', 'mem', 'gpu3d:0', 'net', 'gpu3d:1']);

  // in the window: a row is dragged, the header moves the whole kind; a drag ticks nothing
  await col.getByTestId('mon-col-pick').click();
  const rowOf = (id: string) => col.getByTestId(`mon-row-${id}`);
  await page.screenshot({ path: 'screenshots/86-monitor-order.png' });
  await drag(page, rowOf('net'), rowOf('cpu'), false);
  await expect.poll(() => kinds(col)).toEqual(['disk', 'net', 'cpu', 'mem', 'gpu3d:0', 'gpu3d:1']);
  await expect(col.getByTestId('mon-pick-net')).toBeChecked();
  await drag(page, rowOf('all-gpu'), rowOf('cpu'), false);
  await expect.poll(async () => (await kinds(col)).filter((x) => x !== 'disk')).toEqual(['net', 'gpu3d:0', 'gpu3d:1', 'cpu', 'mem']);
  await col.getByTestId('mon-pick-mem').focus();
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(async () => (await kinds(col)).filter((x) => x !== 'disk')).toEqual(['net', 'gpu3d:0', 'gpu3d:1', 'mem', 'cpu']);
  await col.getByTestId('mon-col-pick').click();

  // kept after a new start of the page
  const before = await kinds(col);
  await page.reload();
  await openColumn(page);
  await expect.poll(() => kinds(page.getByTestId('mon-col'))).toEqual(before);

  // the reset brings back both the set and the order
  await page.getByTestId('mon-col').getByTestId('mon-col-pick').click();
  await page.getByTestId('mon-pick-reset').click();
  await expect.poll(async () => (await kinds(page.getByTestId('mon-col'))).join()).toBe('cpu,mem,gpu3d:0,vram:0');
  const s = await settings();
  expect(s.monitor_order['local']).toBeUndefined();
  expect(s.monitor_cols['local']).toBeUndefined();
});

test('order: an unplugged disk keeps its place, a new device goes to the end of its group; a server has its own order', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  // saved earlier: a disk that is not there now between memory and processor, the network first; no card of memory
  await rpc(bridge.url, 'set_settings', { monitor_order: { local: ['net', 'mem', 'disk:gone', 'cpu'] }, monitor_cols: { local: ['cpu', 'mem', 'net'] } });
  await page.reload();
  await openColumn(page);
  const col = page.getByTestId('mon-col');
  await expect.poll(() => kinds(col)).toEqual(['net', 'mem', 'cpu']);
  await col.locator('[data-tile="cpu"]').focus();
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(() => kinds(col)).toEqual(['net', 'cpu', 'mem']);
  const kept = (await settings()).monitor_order['local'];
  expect(kept).toContain('disk:gone');
  expect(kept.indexOf('disk:gone')).toBeGreaterThan(kept.indexOf('mem'));
  // what is new is put after the last disk
  const disks = kept.filter((k) => k.startsWith('disk:'));
  if (disks.length > 1) expect(kept.indexOf(disks[1])).toBe(kept.indexOf('disk:gone') + 1);

  // a server: the default order, untouched by that of this computer
  await page.getByTestId('rail-sessions').click();
  await addServer(page, { name: 'Ord', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('mon-cpu').filter({ visible: true })).toContainText(/\d+%/, { timeout: 15_000 });
  const vis = page.getByTestId('mon-col').filter({ visible: true });
  if (!(await vis.count())) await page.getByTestId('mon-col-toggle').filter({ visible: true }).click();
  await expect.poll(async () => (await kinds(vis)).join()).toBe('cpu,mem,net');
});

test('order: the list of the monitor tab is dragged too, keeps its default, its scroll and its own order', async ({ page }) => {
  bridge = await startBridge(undefined, { D256SHELL_NVIDIA_SMI: twoCards() });
  await page.setViewportSize({ width: 1200, height: 520 });
  await page.goto(bridge.url);
  await createVault(page);
  await openColumn(page);
  await page.getByTestId('monitor-bar').click({ position: { x: 20, y: 5 } });
  const tab = page.getByTestId('monitor');
  await expect(tab.getByTestId('md-item-gpu-1')).toBeAttached({ timeout: 15_000 });
  const side = tab.getByTestId('md-side');
  const ids = () => side.locator('[data-order]').evaluateAll((l) => l.map((x) => (x as HTMLElement).dataset.order!));
  const first = await ids();
  expect(first.slice(0, 2)).toEqual(['cpu', 'mem']); // as it always was
  await expect(tab.getByTestId('md-order-reset')).toBeHidden();

  // a card above the memory, the other stays where it was
  await side.evaluate((el) => (el.scrollTop = 0));
  await tab.getByTestId('md-item-mem').focus();
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(async () => (await ids()).slice(0, 2)).toEqual(['mem', 'cpu']);
  await tab.getByTestId('md-item-gpu-1').focus();
  await expect(tab.getByTestId('md-item-gpu-1')).toBeFocused();
  for (let i = 0; i < first.length; i++) await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(async () => (await ids())[0]).toBe('gpu:1');
  expect((await ids()).indexOf('gpu:0')).toBeGreaterThan(1);
  await drag(page, tab.getByTestId('md-item-cpu'), tab.getByTestId('md-item-gpu-1'), false, { hold: 4500 });
  await expect.poll(async () => (await ids()).slice(0, 3)).toEqual(['cpu', 'gpu:1', 'mem']);
  // the "click" that ends a drag selects nothing else; a scrolled list stays where it is while the figures change
  await side.evaluate((el) => (el.scrollTop = el.scrollHeight));
  const top = await side.evaluate((el) => el.scrollTop);
  expect(top).toBeGreaterThan(0);
  await page.waitForTimeout(4500);
  expect(await side.evaluate((el) => el.scrollTop)).toBe(top);

  // kept, apart from the order of the column; the button brings the default back
  const s = await settings();
  expect(s.monitor_side_order['local'].slice(0, 2)).toEqual(['cpu', 'gpu:1']);
  expect(s.monitor_order['local']).toBeUndefined();
  await tab.getByTestId('md-order-reset').click();
  await expect.poll(async () => (await ids()).slice(0, 2)).toEqual(['cpu', 'mem']);
});
