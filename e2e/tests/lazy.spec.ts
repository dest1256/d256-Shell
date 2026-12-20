import { test, expect } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { createVault, rpc } from '../helpers';

// Memory: only the catalog of the language in use is loaded, and the editor (CodeMirror, ~780 kB) only when a file,
// a script or a note is opened.
let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

test('lazy loading: one language catalog, the editor only when something is opened in it', async ({ page }) => {
  bridge = await startBridge();
  const js: string[] = [];
  page.on('request', (r) => {
    const u = new URL(r.url());
    if (u.pathname.startsWith('/assets/') && u.pathname.endsWith('.js')) js.push(u.pathname.slice('/assets/'.length));
  });
  await rpc(bridge.url, 'set_settings', { language: 'ru' });
  await page.goto(bridge.url);
  await page.waitForLoadState('networkidle'); // the first start reloads once to apply the saved language
  await createVault(page);
  await expect(page.getByRole('button', { name: 'Настройки' })).toBeVisible();
  const has = (p: string) => js.some((f) => f.startsWith(p + '-'));
  expect(has('ru'), `the Russian catalog is loaded: ${js}`).toBe(true);
  for (const other of ['es', 'de', 'fr', 'pt-BR', 'zh-CN', 'ja']) expect(has(other), `${other} must not be loaded: ${js}`).toBe(false);
  expect(has('editor'), `the editor is not needed yet: ${js}`).toBe(false);

  // a note opens in the editor: now it is loaded
  await rpc(bridge.url, 'note_save', { title: 'Lazy', text: 'text' });
  await page.getByTestId('rail-notes').click();
  await page.getByTestId('note-item').filter({ hasText: 'Lazy' }).dblclick();
  await expect(page.getByTestId('note-tab')).toBeVisible({ timeout: 10_000 });
  expect(has('editor'), `the editor is loaded for the note: ${js}`).toBe(true);
});
