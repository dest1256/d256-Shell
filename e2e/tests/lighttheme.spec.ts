import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { createVault, rpc } from '../helpers';

// Light themes: fields in focus / hover and buttons in hover / pressed keep a readable contrast (no colours fixed for the dark theme),
// and the paste-confirmation box takes its colours from the theme.
let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const LIGHT = ['light', 'paper', 'solarizedlight', 'ice'];
const DARK = ['dark', 'graphite'];

/** WCAG contrast ratio of two `rgb()/rgba()` colours (alpha over `under`). */
const ratioFn = `(a, b, under) => {
  const p = (c) => { const m = c.match(/[\\d.]+/g).map(Number); return { r: m[0], g: m[1], b: m[2], a: m[3] ?? 1 }; };
  const over = (f, u) => ({ r: f.r * f.a + u.r * (1 - f.a), g: f.g * f.a + u.g * (1 - f.a), b: f.b * f.a + u.b * (1 - f.a), a: 1 });
  const lum = (c) => { const l = [c.r, c.g, c.b].map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }); return 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]; };
  const u = p(under);
  const x = over(p(a), u), y = over(p(b), u);
  const [hi, lo] = [lum(x), lum(y)].sort((m, n) => n - m);
  return (hi + 0.05) / (lo + 0.05);
}`;

async function colours(page: Page, sel: string, state: 'hover' | 'focus' | 'active'): Promise<{ bg: string; fg: string; page: string }> {
  const el = page.locator(sel).first();
  await el.scrollIntoViewIfNeeded();
  if (state === 'focus') await el.focus();
  else {
    const b = (await el.boundingBox())!;
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    if (state === 'active') await page.mouse.down();
  }
  await page.waitForTimeout(250); // the buttons fade their background
  const r = await el.evaluate((e) => {
    const cs = getComputedStyle(e);
    return { bg: cs.backgroundColor, fg: cs.color, page: getComputedStyle(document.body).backgroundColor };
  });
  if (state === 'active') await page.mouse.up();
  return r;
}

for (const theme of [...LIGHT, ...DARK]) {
  test(`controls keep their contrast in the theme ${theme}`, async ({ page }) => {
    bridge = await startBridge();
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(bridge.url);
    await createVault(page);
    await rpc(bridge.url, 'set_settings', { app_theme: theme, app_theme_auto: false, app_theme_match: false });
    await page.goto(bridge.url);
    await expect(page.getByTestId('tab-home')).toBeVisible();
    const ratio = (a: string, b: string, under: string) => page.evaluate(`(${ratioFn})(${JSON.stringify(a)}, ${JSON.stringify(b)}, ${JSON.stringify(under)})`) as Promise<number>;

    // a field: hover and focus
    const field = 'input:visible:not([type=checkbox]):not([type=radio])';
    for (const st of ['hover', 'focus'] as const) {
      const c = await colours(page, field, st);
      expect(await ratio(c.bg, c.fg, c.page), `${theme}: text in a ${st} field`).toBeGreaterThan(7);
    }
    // the focused field must not be the dark default on a light theme
    const f = await colours(page, field, 'focus');
    const rgb = f.bg.match(/[\d.]+/g)!.map(Number);
    const light = LIGHT.includes(theme);
    expect(light ? Math.min(...rgb.slice(0, 3)) > 150 : Math.max(...rgb.slice(0, 3)) < 120, `${theme}: focused field ${f.bg}`).toBe(true);

    // a button: hover and pressed (the pressed text is the muted colour)
    const btn = 'button:visible:not(.primary):not(:disabled)';
    for (const st of ['hover', 'active'] as const) {
      const c = await colours(page, btn, st);
      expect(await ratio(c.bg, c.fg, c.page), `${theme}: text in a ${st} button (${c.bg} / ${c.fg})`).toBeGreaterThan(st === 'active' ? 3 : 4.5);
    }
  });
}

test('the paste confirmation is readable in a light theme', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await rpc(bridge.url, 'set_settings', { app_theme: 'light', app_theme_auto: false, app_theme_match: false });
  await page.goto(bridge.url);
  await expect(page.getByTestId('tab-home')).toBeVisible();
  await page.evaluate(() => {
    const ta = document.createElement('textarea');
    ta.className = 'paste-edit';
    ta.id = 'probe';
    ta.value = 'ls -la\nrm -rf x';
    document.body.append(ta);
  });
  const c = await page.locator('#probe').evaluate((e) => ({ bg: getComputedStyle(e).backgroundColor, fg: getComputedStyle(e).color }));
  const r = (await page.evaluate(`(${ratioFn})(${JSON.stringify(c.bg)}, ${JSON.stringify(c.fg)}, ${JSON.stringify(c.bg)})`)) as number;
  expect(r, `${c.fg} on ${c.bg}`).toBeGreaterThan(7);
});
