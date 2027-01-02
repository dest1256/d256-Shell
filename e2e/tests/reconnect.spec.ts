// A lost connection: one question at a time, with the name of the server, and what is typed serves every session of that
// server in this reconnection. A page that is loaded again takes the sessions over. A new language does not leave shells
// running unseen. Both interfaces; the network is a proxy in front of the test server that can be cut.
import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { createVault, PASS, row, rpc, stoppingProxy } from '../helpers';

let bridge: Bridge;
let proxies: Awaited<ReturnType<typeof stoppingProxy>>[] = [];
test.afterEach(async () => {
  await bridge?.stop();
  proxies.splice(0).forEach((p) => p.close());
});

const proxy = async () => {
  const p = await stoppingProxy();
  proxies.push(p);
  return p;
};

/** A server behind a proxy, saved without a password: it is asked for. */
async function addUnsaved(name: string, port: number): Promise<void> {
  await rpc(bridge.url, 'save_server', { name, host: '127.0.0.1', port, username: 'tester', password: '' });
}

const textOf = (page: Page, selector: string) =>
  page.evaluate((sel) => {
    const e = [...document.querySelectorAll(sel)].find((x) => (x as HTMLElement).checkVisibility()) as unknown as { __term?: import('@xterm/xterm').Terminal } | undefined;
    const b = e?.__term?.buffer.active;
    return b ? Array.from({ length: b.length }, (_, i) => b.getLine(i)?.translateToString(true) ?? '').join('\n') : '';
  }, selector);

/** Answer the host key and password questions until `done` holds; resolves with the questions asked. */
async function answerUntil(page: Page, done: () => Promise<boolean>): Promise<string[]> {
  const asked: string[] = [];
  await expect
    .poll(
      async () => {
        if (await page.getByTestId('hostkey-accept').count()) await page.getByTestId('hostkey-accept').click();
        else if (await page.getByTestId('prompt-input').count()) {
          asked.push((await page.getByTestId('prompt-server').textContent()) ?? '');
          await page.getByTestId('prompt-input').fill(PASS);
          await page.getByTestId('prompt-ok').click();
        } else return done();
        return false;
      },
      { timeout: 60_000, intervals: [400] },
    )
    .toBe(true);
  return asked;
}

const noSavedPasswords = async () => expect(((await rpc(bridge.url, 'list_servers')) as { has_password: boolean }[]).some((s) => s.has_password)).toBe(false);

test.describe('phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  async function start(page: Page): Promise<void> {
    bridge = await startBridge();
    await page.addInitScript(() => {
      (window as unknown as { __d256Native: (m: string) => unknown }).__d256Native = (m) => (m === 'bioAvailable' ? { available: false, enrolled: false } : {});
    });
    await page.goto(`${bridge.url}/?mobile=1`);
    await createVault(page);
  }

  const screen = (page: Page) => expect.poll(() => textOf(page, '.m-session [data-testid="terminal"]'), { timeout: 30_000 });
  const shell = async (page: Page) => (await textOf(page, '.m-session [data-testid="terminal"]')).includes('$');
  /** A finger on the shown terminal, then the keys (a closed question leaves it without focus). */
  const type = async (page: Page, text: string) => {
    await page.locator('.m-session:visible .term-host').click();
    await page.keyboard.type(text);
  };
  const list = (page: Page) => page.evaluate(() => (window as unknown as { __d256Back: () => boolean }).__d256Back());
  const server = (page: Page, name: string) => page.getByTestId('server-item').filter({ hasText: name }).first();

  test('after a break the passwords are asked one at a time, once per server, and nothing is saved', async ({ page }) => {
    test.setTimeout(180_000); // three sessions, and a wait longer than the countdown
    await start(page);
    const a = await proxy();
    const b = await proxy();
    await addUnsaved('Alpha', a.port);
    await addUnsaved('Beta', b.port);
    await page.reload();

    await server(page, 'Alpha').click();
    await answerUntil(page, () => shell(page));
    // a second session of the same server
    await list(page);
    await server(page, 'Alpha').click({ button: 'right' });
    await page.getByTestId('menu-connect').click();
    await answerUntil(page, async () => (await page.getByTestId('prompt-dialog').count()) === 0 && (await shell(page)));
    await list(page);
    await server(page, 'Beta').click();
    await answerUntil(page, () => shell(page));
    await type(page, 'echo before-$((1+1))\n');
    await screen(page).toContain('before-2');

    a.cut();
    b.cut();
    // one question, with the name of its server; the other sessions wait
    const dialog = page.getByTestId('prompt-dialog');
    await expect(dialog).toHaveCount(1, { timeout: 30_000 });
    const first = (await page.getByTestId('prompt-server').textContent())!;
    expect(first).toMatch(/Alpha|Beta/);
    await page.waitForTimeout(8_000); // longer than the countdown of the others
    await expect(dialog).toHaveCount(1);
    await expect(page.getByTestId('error-dialog')).toHaveCount(0);
    await expect(page.getByTestId('prompt-update')).toHaveCount(0);
    await page.screenshot({ path: 'screenshots/mobile/13-one-question.png' });

    const asked = await answerUntil(page, async () => (await page.locator('.m-lost.on').count()) === 0);
    expect(asked.sort()).toEqual(['Server “Alpha”', 'Server “Beta”']); // two for three sessions
    await noSavedPasswords();
    // every session has a shell again
    for (const n of [0, 1, 2]) {
      await page.getByTestId('switch').click();
      await page.getByTestId('open-session').nth(n).click();
      await type(page, `echo back-${n}-$((2+3))\n`);
      await screen(page).toContain(`back-${n}-5`);
    }
  });

  test('a page that is loaded again takes over the shells, their output and an unsaved file', async ({ page }) => {
    test.setTimeout(120_000);
    await start(page);
    const a = await proxy();
    await addUnsaved('Alpha', a.port);
    await page.reload();
    await server(page, 'Alpha').click();
    await answerUntil(page, () => shell(page));
    await type(page, 'MARK=same-shell; echo keep-$((6*7))\n');
    await screen(page).toContain('keep-42');
    await page.getByTestId('view-files').click();
    await row(page, '.profile').click(); // it is never saved
    const content = page.locator('[data-testid="editor"] .cm-content');
    await content.click();
    await page.keyboard.press('Control+End');
    await page.keyboard.type('unsaved-words');
    // tells a fault of the typing from a fault of what is taken over after the reload
    await expect(content).toContainText('unsaved-words');
    await page.waitForTimeout(1500); // what is open is written down every second

    await page.reload(); // what Android does after the renderer of the web view died
    await expect(content).toContainText('unsaved-words', { timeout: 30_000 });
    await expect(page.getByTestId('prompt-dialog')).toHaveCount(0);
    await page.getByTestId('editor-page').getByTestId('back').click();
    await page.getByTestId('slide-knob').press('Enter'); // the change is not saved: it is thrown away here
    await page.getByTestId('view-term').click();
    await screen(page).toContain('keep-42');
    await type(page, 'echo $MARK-$((8+8))\n');
    await screen(page).toContain('same-shell-16');
    const state = (await rpc(bridge.url, 'page_state_get')) as { state: unknown; sessions: string[]; terms: unknown[] };
    expect([state.sessions.length, state.terms.length]).toEqual([1, 1]);
    expect(JSON.stringify(state.state)).not.toContain(PASS);
  });
});

test.describe('computer', () => {
  const shell = (page: Page) => async () => (await textOf(page, '.session [data-testid="terminal"]')).trimEnd().endsWith('$');

  async function open(page: Page, name: string): Promise<void> {
    await page.getByTestId('tab-home').click();
    await page.getByTestId('server-item').filter({ hasText: name }).first().dblclick();
    await answerUntil(page, shell(page));
  }

  test('the password of a server is typed once for all its tabs after a break', async ({ page }) => {
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    const a = await proxy();
    await addUnsaved('Alpha', a.port);
    await page.reload();
    await open(page, 'Alpha');
    await open(page, 'Alpha');
    await expect(page.getByTestId('tab-s2')).toBeVisible();

    a.cut();
    const ended = (id: string) => expect(page.getByTestId(`tab-state-${id}`)).toHaveAttribute('data-state', 'off', { timeout: 30_000 });
    await ended('s1');
    await ended('s2');
    const again = async (id: string) => {
      await page.getByTestId(`tab-${id}`).click();
      await page.locator('.session:visible [data-testid="terminal"]').first().click();
      await page.keyboard.press('Enter');
      return answerUntil(page, shell(page));
    };
    expect(await again('s1')).toEqual(['Server “Alpha”']);
    expect(await again('s2')).toEqual([]);
    await noSavedPasswords();
  });

  test('a new language waits for the open sessions, or closes them when told to', async ({ page }) => {
    bridge = await startBridge();
    await page.goto(bridge.url);
    await createVault(page);
    const a = await proxy();
    await addUnsaved('Alpha', a.port);
    await page.reload();
    await open(page, 'Alpha');
    await page.evaluate(() => ((window as unknown as { __loaded: boolean }).__loaded = true));
    const loaded = () => page.evaluate(() => !!(window as unknown as { __loaded?: boolean }).__loaded).catch(() => true); // while it loads
    const pick = async (code: string) => {
      await page.getByTestId('settings').click();
      await page.getByTestId('set-lang').selectOption(code);
      await page.getByTestId('settings-save').click();
    };
    const running = async () => {
      const r = (await rpc(bridge.url, 'page_state_get')) as { sessions: string[]; terms: unknown[] };
      return [r.sessions.length > 0, r.terms.length > 0];
    };

    // later: nothing is touched until the tab is closed
    await pick('ru');
    await expect(page.getByTestId('confirm')).toBeVisible();
    await page.screenshot({ path: 'screenshots/71-language-sessions.png' });
    await page.getByTestId('confirm-cancel').click();
    await page.getByTestId('tab-s1').click();
    await page.locator('.session:visible [data-testid="terminal"]').first().click();
    await page.keyboard.type('echo still-$((3+4))\n');
    await expect.poll(() => textOf(page, '.session [data-testid="terminal"]')).toContain('still-7');
    expect(await loaded()).toBe(true);
    await page.getByTestId('tab-close-s1').click();
    await page.getByTestId('confirm-ok').click();
    await expect.poll(loaded, { timeout: 15_000 }).toBe(false);
    await expect(page.getByRole('button', { name: 'Настройки' })).toBeVisible();

    // at once: the sessions and their shells end before the window is loaded again
    await open(page, 'Alpha');
    expect(await running()).toEqual([true, true]);
    await page.evaluate(() => ((window as unknown as { __loaded: boolean }).__loaded = true));
    await pick('en');
    await page.getByTestId('confirm-ok').click();
    await expect.poll(loaded, { timeout: 15_000 }).toBe(false);
    await expect(page.getByRole('button', { name: 'Settings' })).toBeVisible();
    expect(await running()).toEqual([false, false]);
    await expect(page.getByTestId('tab-s1')).toHaveCount(0);
  });
});
