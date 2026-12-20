// Probes of the OLD terminal (xterm.js) used to make part (c) of the Rust terminal 1:1: wheel step, Ctrl+C with a selection,
// Ctrl+V / Ctrl+Shift+V, double and triple click selection, Shift+PageUp. Output: lines starting with PROBE.
import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '/workspaces/shellport/e2e/fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS } from '/workspaces/shellport/e2e/helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());
type XTerm = import('@xterm/xterm').Terminal;
const term = <T>(page: Page, f: (t: XTerm) => T) =>
  page.evaluate(`(${f.toString()})((document.querySelector('[data-testid="terminal"]')).__term)`) as Promise<T>;
const screen = (page: Page) =>
  term(page, (t) => {
    const b = t.buffer.active;
    const o: string[] = [];
    for (let i = b.baseY; i < b.baseY + t.rows; i++) o.push(b.getLine(i)?.translateToString(true) ?? '');
    return o.join('\n');
  });

test('old terminal behaviour probes', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'T', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await expect.poll(() => screen(page), { timeout: 30_000 }).toMatch(/\$ $/m);
  const el = page.getByTestId('terminal');
  await el.click();
  const info = await term(page, (t) => ({ cols: t.cols, rows: t.rows }));
  await page.keyboard.type('echo alpha-beta gamma_delta');
  await page.keyboard.press('Enter');
  await page.waitForTimeout(500);
  const rows = (await screen(page)).split('\n');
  const row = rows.findIndex((l) => l.startsWith('alpha-beta'));
  const box = (await el.boundingBox())!;
  const w = (await term(page, (t) => (t as any)._core._renderService.dimensions.css.cell.width)) as number;
  const ch = (await term(page, (t) => (t as any)._core._renderService.dimensions.css.cell.height)) as number;
  const sx = await page.evaluate(() => (document.querySelector('.xterm-screen') as HTMLElement).getBoundingClientRect().x);
  const sy = await page.evaluate(() => (document.querySelector('.xterm-screen') as HTMLElement).getBoundingClientRect().y);
  console.log('PROBE cell', w, ch, 'row', row, 'screen origin', sx, sy);
  const yy = sy + (row + 0.5) * ch;
  const sel = async (x0: number, x1: number) => {
    await page.mouse.move(x0, yy);
    await page.mouse.down();
    await page.mouse.move((x0 + x1) / 2, yy, { steps: 3 });
    await page.mouse.move(x1, yy, { steps: 3 });
    await page.mouse.up();
    const r = await term(page, (t) => t.getSelection());
    await page.mouse.click(sx + 500, yy + 3 * ch);
    return r;
  };
  for (const f of [0.55, 0.62, 0.68, 0.74, 0.8, 0.86]) {
    console.log(`PROBE end of drag at frac ${f}:`, JSON.stringify(await sel(sx + 0.1 * w, sx + (9 + f) * w)), ' start at frac', f, JSON.stringify(await sel(sx + f * w, sx + 9.95 * w)));
  }
});
