import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS } from '../helpers';

// A terminal of a hidden tab gives its WebGL renderer back and takes a new one when it is shown again:
// the scroll position, the selection and the cursor must survive that.
let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type XTerm = import('@xterm/xterm').Terminal;

const state = (page: Page) =>
  page.evaluate(() => {
    const host = document.querySelector('[data-testid="terminal"]') as unknown as HTMLElement & { __term: XTerm };
    const t = host.__term;
    const b = t.buffer.active;
    return { viewportY: b.viewportY, baseY: b.baseY, cursorX: b.cursorX, cursorY: b.cursorY, selection: t.getSelection(), gl: host.dataset.gl ?? '' };
  });

test('switching tabs: scroll position, selection and cursor survive the renderer being recreated', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'T', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await expect.poll(async () => (await state(page)).baseY, { timeout: 30_000 }).toBeGreaterThanOrEqual(0);
  await page.getByTestId('terminal').click();
  await page.keyboard.type('seq 1 300; echo done-$((6*7))');
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await state(page)).baseY, { timeout: 20_000 }).toBeGreaterThan(200);
  // type half a command (the cursor is not at column 0), scroll up and select two lines
  await page.keyboard.type('echo half');
  await expect
    .poll(() => page.evaluate(() => {
      const b = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term.buffer.active;
      return b.getLine(b.baseY + b.cursorY)?.translateToString(true) ?? '';
    }), { message: 'the echo of the typed text has arrived' })
    .toMatch(/echo half$/);
  await page.evaluate(() => {
    const t = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term;
    t.scrollToLine(120);
    t.selectLines(125, 126);
  });
  const before = await state(page);
  expect(before.selection).toMatch(/^\d+\n\d+$/);
  expect(before.viewportY).toBe(120);

  const gl0 = before.gl; // '1' where WebGL is available (not in every headless browser)
  for (let round = 0; round < 3; round++) {
    await page.getByTestId('tab-home').click();
    await expect(page.getByTestId('home')).toBeVisible();
    // the hidden terminal has no WebGL renderer (when it had one)
    if (gl0 === '1') await expect.poll(async () => (await page.locator('[data-testid="terminal"]').evaluate((e) => (e as HTMLElement).dataset.gl))).toBe('0');
    await page.getByTestId('tab-s1').click();
    if (gl0 === '1') await expect.poll(async () => (await state(page)).gl).toBe('1');
    const after = await state(page);
    expect(after.viewportY, 'scroll position').toBe(before.viewportY);
    expect(after.selection, 'selection').toBe(before.selection);
    expect([after.cursorX, after.cursorY], 'cursor').toEqual([before.cursorX, before.cursorY]);
  }
  test.info().annotations.push({ type: 'webgl', description: gl0 === '1' ? 'WebGL was active in this browser' : 'no WebGL here: the DOM renderer was tested' });
});
