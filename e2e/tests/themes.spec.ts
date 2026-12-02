import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { createVault, rpc } from '../helpers';

type XTerm = import('@xterm/xterm').Terminal;

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const cssVar = (page: Page, name: string) => page.evaluate((n) => document.documentElement.style.getPropertyValue(n), name);

async function start(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
}

async function openSettings(page: Page, tab: string) {
  await page.getByTestId('settings').click();
  await expect(page.getByTestId('settings-dialog')).toBeVisible();
  await page.getByTestId(`settings-tab-${tab}`).click();
}

test('program themes: a click previews at once, Cancel puts the saved one back, Save keeps it across a restart', async ({ page }) => {
  await start(page);
  expect(await cssVar(page, '--chrome')).toBe('#202020'); // the theme of every earlier version
  await openSettings(page, 'appearance');
  const cards = await page.getByTestId('theme-grid').locator('button').count();
  expect(cards).toBe(15);
  await page.getByTestId('theme-nord').click();
  await expect(page.getByTestId('theme-nord')).toHaveAttribute('aria-pressed', 'true');
  expect(await cssVar(page, '--chrome')).toBe('#3b4252'); // previewed
  await page.screenshot({ path: 'screenshots/96-themes.png' });
  await page.getByTestId('settings-cancel').click();
  expect(await cssVar(page, '--chrome')).toBe('#202020'); // a cancel restores it
  // Save
  await openSettings(page, 'appearance');
  await page.getByTestId('theme-light').click();
  expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe('light');
  await page.getByTestId('settings-save').click();
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { app_theme: string }).app_theme).toBe('light');
  await page.screenshot({ path: 'screenshots/97-light-theme.png' });
  // after a new page load the theme is on from the first frame of the program
  await page.reload();
  await expect(page.getByTestId('server-list')).toBeVisible();
  await expect.poll(() => cssVar(page, '--chrome')).toBe('#f3f3f3');
  expect(await cssVar(page, '--term-bg')).toBe('#ffffff');
});

test('terminal schemes: 28 of them with a search; the chosen one is applied to the open terminal', async ({ page }) => {
  await start(page);
  await page.getByTestId('rail-terminals').click();
  await page.getByTestId('profile-item').first().dblclick();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
  await openSettings(page, 'appearance');
  expect(await page.getByTestId('scheme-grid').locator('button').count()).toBe(28);
  await page.getByTestId('scheme-find').fill('solarized');
  expect(await page.getByTestId('scheme-grid').locator('button').count()).toBe(2); // dark and light
  await page.getByTestId('scheme-find').fill('light');
  const lightNames = await page.getByTestId('scheme-grid').locator('button b').allTextContents();
  expect(lightNames).toEqual(expect.arrayContaining(['One Half Light', 'Gruvbox Light', 'GitHub Light', 'Catppuccin Latte']));
  await page.getByTestId('scheme-find').fill('');
  await page.getByTestId('scheme-dracula').click();
  await page.screenshot({ path: 'screenshots/98-schemes.png' });
  await page.getByTestId('settings-save').click();
  await expect(page.getByTestId('settings-dialog')).toHaveCount(0);
  const bg = await page.evaluate(() => (document.querySelector('[data-testid="local-terminal"]') as unknown as { __term: XTerm }).__term.options.theme?.background);
  expect(bg).toBe('#282A36');
  await expect.poll(async () => ((await rpc(bridge.url, 'get_settings')) as { scheme: string }).scheme).toBe('dracula');
});

test('the program can take its colours from the terminal scheme, or follow the system', async ({ page }) => {
  await start(page);
  await openSettings(page, 'appearance');
  await page.getByTestId('scheme-nord').click();
  await page.getByTestId('set-theme-match').check();
  expect(await cssVar(page, '--term-bg')).toBe('#2E3440'); // the background of the scheme
  expect(await cssVar(page, '--accent')).toBe('#81A1C1'); // its blue
  await page.getByTestId('set-theme-match').uncheck();
  expect(await cssVar(page, '--term-bg')).toBe('#0c0c0c');
  // follow the system: a light system gets the light theme, a dark one the chosen dark theme
  await page.getByTestId('theme-graphite').click();
  await page.getByTestId('set-theme-auto').check();
  await page.emulateMedia({ colorScheme: 'light' });
  await expect.poll(() => cssVar(page, '--chrome')).toBe('#f3f3f3');
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.getByTestId('set-theme-auto').uncheck();
  await page.getByTestId('set-theme-auto').check();
  expect(await cssVar(page, '--chrome')).toBe('#23262a');
  await page.getByTestId('settings-save').click();
  await expect.poll(async () => (await rpc(bridge.url, 'get_settings')) as { app_theme_auto: boolean; app_theme: string; scheme: string }).toMatchObject({ app_theme_auto: true, app_theme: 'graphite', scheme: 'nord' });
  await page.emulateMedia({ colorScheme: 'light' });
  await expect.poll(() => cssVar(page, '--chrome')).toBe('#f3f3f3'); // follows while the program runs
});

test('the settings window: the title, the tabs and the buttons stay in place, only the body scrolls (any window size, any tab)', async ({ page }) => {
  await start(page);
  for (const size of [{ width: 1200, height: 800 }, { width: 760, height: 520 }]) {
    await page.setViewportSize(size);
    await openSettings(page, 'general');
    for (const tab of ['general', 'appearance', 'terminal', 'files', 'monitor', 'security', 'about']) {
      await page.getByTestId(`settings-tab-${tab}`).click();
      const m = (await page.locator('.modal').boundingBox())!;
      const body = (await page.getByTestId('settings-body').boundingBox())!;
      const save = (await page.getByTestId('settings-save').boundingBox())!;
      const head = (await page.getByTestId('settings-tabs').boundingBox())!;
      expect(m.y).toBeGreaterThanOrEqual(0);
      expect(m.y + m.height, `${tab}: the window fits the screen`).toBeLessThanOrEqual(size.height);
      expect(head.y + head.height, `${tab}: the tabs are above the body`).toBeLessThanOrEqual(body.y + 1);
      expect(body.y + body.height, `${tab}: the body ends above the buttons`).toBeLessThanOrEqual(save.y + 1);
      expect(save.y + save.height, `${tab}: the buttons are inside the window`).toBeLessThanOrEqual(m.y + m.height);
      expect(save.x + save.width).toBeLessThanOrEqual(m.x + m.width);
    }
    // the long list of schemes scrolls inside the body, the buttons stay visible
    await page.getByTestId('settings-tab-appearance').click();
    await page.getByTestId('scheme-amber').scrollIntoViewIfNeeded();
    await expect(page.getByTestId('settings-save')).toBeInViewport();
    await page.screenshot({ path: `screenshots/102-settings-${size.width}.png` });
    await page.getByTestId('settings-cancel').click();
  }
});
