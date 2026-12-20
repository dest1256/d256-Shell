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
  const info = await term(page, (t) => ({ cols: t.cols, rows: t.rows, fs: t.options.fontSize, ss: t.options.scrollSensitivity, fss: t.options.fastScrollSensitivity, sb: t.options.scrollback }));
  console.log('PROBE size', JSON.stringify(info));

  // fill the scrollback
  await page.keyboard.type('seq 1 300');
  await page.keyboard.press('Enter');
  await expect.poll(() => screen(page)).toContain('300');
  // wheel: lines per notch (deltaY 100 = one notch of a mouse wheel in Chromium)
  const box = (await el.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const y0 = await term(page, (t) => t.buffer.active.viewportY);
  await page.mouse.wheel(0, -100);
  await page.waitForTimeout(300);
  const y1 = await term(page, (t) => t.buffer.active.viewportY);
  console.log('PROBE wheel one notch up (deltaY -100): lines', y0 - y1);
  await page.mouse.wheel(0, -100);
  await page.waitForTimeout(300);
  const y2 = await term(page, (t) => t.buffer.active.viewportY);
  console.log('PROBE wheel second notch: lines', y1 - y2);
  // Shift+PageUp
  await page.keyboard.press('Shift+PageUp');
  await page.waitForTimeout(200);
  const y3 = await term(page, (t) => t.buffer.active.viewportY);
  console.log('PROBE Shift+PageUp: lines', y2 - y3, 'rows', info.rows);
  // typing scrolls to the bottom
  await page.keyboard.type('x');
  await page.waitForTimeout(200);
  const y4 = await term(page, (t) => ({ y: t.buffer.active.viewportY, base: t.buffer.active.baseY }));
  console.log('PROBE after typing: viewportY', y4.y, 'baseY', y4.base);
  await page.keyboard.press('Control+U');

  // double / triple click selection
  await page.keyboard.type('echo alpha-beta gamma_delta "quoted,word" /usr/lib/x.so');
  await page.keyboard.press('Enter');
  await page.waitForTimeout(400);
  const rows = (await screen(page)).split('\n');
  const row = rows.findIndex((l) => l.startsWith('alpha-beta'));
  const cell = { w: box.width / (info.cols + 1), h: (box.height - 8) / info.rows };
  const cx = (c: number) => box.x + 4 + (c + 0.5) * (await_w.w);
  const await_w = { w: (await term(page, (t) => (t as any)._core._renderService.dimensions.css.cell.width)) as number };
  const ch = (await term(page, (t) => (t as any)._core._renderService.dimensions.css.cell.height)) as number;
  const yy = box.y + (row + 0.5) * ch + 4;
  const sel = async (x: number, n: number) => {
    await page.mouse.click(x, yy, { clickCount: n });
    return term(page, (t) => t.getSelection());
  };
  console.log('PROBE cell', await_w.w, ch, 'row', row);
  console.log('PROBE dblclick on "beta":', JSON.stringify(await sel(cx(8), 2)));
  console.log('PROBE dblclick on "gamma_delta":', JSON.stringify(await sel(cx(13), 2)));
  console.log('PROBE dblclick on quoted:', JSON.stringify(await sel(cx(28), 2)));
  console.log('PROBE dblclick on path:', JSON.stringify(await sel(cx(40), 2)));
  console.log('PROBE tripleclick:', JSON.stringify(await sel(cx(8), 3)));
  // single click clears the selection
  await page.mouse.click(cx(5), yy);
  console.log('PROBE after single click selection:', JSON.stringify(await term(page, (t) => t.getSelection())));

  // Ctrl+C with a selection: goes to the server?
  await page.keyboard.type('sleep 30');
  await page.keyboard.press('Enter');
  await page.waitForTimeout(300);
  await term(page, (t) => t.selectAll());
  await page.keyboard.press('Control+C');
  await page.waitForTimeout(600);
  const s1 = await screen(page);
  console.log('PROBE Ctrl+C with selection: interrupted =', /\^C/.test(s1), 'selection kept =', JSON.stringify(await term(page, (t) => t.getSelection().length > 0)));
  await term(page, (t) => t.clearSelection());

  // Ctrl+V: pasted without ^V?
  await page.evaluate(() => navigator.clipboard.writeText('pasted-text'));
  await page.keyboard.type('cat -v');
  await page.keyboard.press('Enter');
  await page.waitForTimeout(300);
  await page.keyboard.press('Control+V');
  await page.waitForTimeout(400);
  console.log('PROBE after Ctrl+V:', JSON.stringify((await screen(page)).split('\n').filter((l) => /pasted-text|\^V/.test(l))));
  await page.keyboard.press('Control+Shift+V');
  await page.waitForTimeout(400);
  console.log('PROBE after Ctrl+Shift+V:', JSON.stringify((await screen(page)).split('\n').filter((l) => /pasted-text|\^V/.test(l))));
  await page.keyboard.press('Control+C');
  // Ctrl+Shift+C copies the selection and keeps it
  await page.keyboard.type('echo COPYME');
  await page.keyboard.press('Enter');
  await page.waitForTimeout(300);
  await term(page, (t) => t.selectAll());
  await page.keyboard.press('Control+Shift+C');
  const clip = await page.evaluate(() => navigator.clipboard.readText());
  console.log('PROBE Ctrl+Shift+C clipboard has COPYME =', clip.includes('COPYME'), 'selection kept =', await term(page, (t) => t.hasSelection()));
  // bracketed paste of two lines
  await term(page, (t) => t.clearSelection());
  await page.evaluate(() => navigator.clipboard.writeText('a\nb'));
  await page.keyboard.press('Control+Shift+V');
  await page.waitForTimeout(500);
  console.log('PROBE paste of 2 lines shows dialog =', await page.getByTestId('paste-confirm').isVisible());
  console.log('PROBE paste dialog text', JSON.stringify(await page.getByTestId('paste-warning').textContent()));
  await page.getByTestId('paste-cancel').click();
});
