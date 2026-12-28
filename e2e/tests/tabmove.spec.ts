import { test, expect, Page, Locator } from '@playwright/test';
import { createHash, randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { AddressInfo, connect, createServer, Socket } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS, rpc, row } from '../helpers';

type XTerm = import('@xterm/xterm').Terminal;

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

async function start(page: Page) {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
}

const set = (patch: Record<string, unknown>) => rpc(bridge.url, 'set_settings', patch);
const names = (n: number) => Array.from({ length: n }, (_, i) => `N${String(i + 1).padStart(2, '0')}`);

/** `n` tabs that cost nothing: remembered notes and (every third) servers that are not connected yet, "grey" ones. */
async function openTabs(page: Page, n: number, more: Record<string, unknown> = {}, grey = true): Promise<string[]> {
  const titles = names(n);
  const saved: Record<string, unknown>[] = [];
  for (const [i, title] of titles.entries()) {
    if (grey && i % 3 === 1) {
      await rpc(bridge.url, 'save_server', { name: title, host: 'sshd-password', port: 22, username: 'tester', password: PASS });
      const list = (await rpc(bridge.url, 'list_servers')) as { id: string; name: string }[];
      saved.push({ kind: 'ssh', id: list.find((s) => s.name === title)!.id, title });
    } else {
      await rpc(bridge.url, 'note_save', { title, text: `text of ${title}` });
      const r = await rpc(bridge.url, 'note_list');
      const list = (r.notes ?? r) as { id: string; title: string }[];
      saved.push({ kind: 'note', id: list.find((x) => x.title === title)!.id, title });
    }
  }
  await set({ restore_tabs: true, saved_tabs: saved, ...more });
  await page.reload();
  await expect.poll(() => order(page, !!more.tabs_position)).toEqual(['Home', ...titles]);
  return titles;
}

const order = (page: Page, left = false): Promise<string[]> => page.locator(left ? '.vtab .vtab-title' : '.titlebar .tab .tab-title').allTextContents();
const tabEl = (page: Page, title: string, left = false): Locator => page.locator(left ? '.vtab' : '.titlebar .tab').filter({ has: page.locator(left ? '.vtab-title' : '.tab-title', { hasText: new RegExp(`^${title}$`) }) });
const active = (page: Page, left = false) => page.locator(left ? '.vtab.active .vtab-title' : '.titlebar .tab.active .tab-title').textContent();
const saved = async () => ((await rpc(bridge.url, 'get_settings')) as { saved_tabs: { title: string }[] }).saved_tabs.map((t) => t.title);

async function centre(l: Locator) {
  // the list on the left is drawn again when settings are saved: wait for an element that is there
  let box: Awaited<ReturnType<Locator['boundingBox']>> = null;
  await expect.poll(async () => (box = await l.boundingBox())).not.toBeNull();
  const b = box!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2, ...{ w: b.width, h: b.height, left: b.x, top: b.y } };
}

/** Press on a tab and move to the middle of another one (the button stays down). */
async function take(page: Page, what: string, to: string, left = false) {
  const a = await centre(tabEl(page, what, left));
  const b = await centre(tabEl(page, to, left));
  await page.mouse.move(a.x - (left ? 0 : 20), a.y); // not on the close button
  await page.mouse.down();
  await page.mouse.move(b.x - (left ? 0 : 20), b.y, { steps: 8 });
}
async function drag(page: Page, what: string, to: string, left = false) {
  await take(page, what, to, left);
  await page.mouse.up();
}

/** `what` moved to the place of `to`. */
function moved(list: string[], what: string, to: string): string[] {
  const out = list.filter((x) => x !== what);
  out.splice(list.indexOf(to), 0, what);
  return out;
}

for (const left of [false, true]) {
  const where = left ? 'the list on the left' : 'the strip';
  for (const n of [3, 15, 40]) {
    test(`${where}, ${n} tabs: dragged both ways, Home stays first, the order survives a restart and a lock`, async ({ page }) => {
      test.setTimeout(120_000);
      await start(page);
      const t = await openTabs(page, n, left ? { tabs_position: 'left' } : {});
      let want = ['Home', ...t];
      // two neighbours near the start: visible with any number of tabs
      await drag(page, 'N01', 'N03', left);
      want = moved(want, 'N01', 'N03');
      expect(await order(page, left)).toEqual(want);
      await drag(page, 'N01', 'N02', left);
      want = moved(want, 'N01', 'N02');
      expect(await order(page, left)).toEqual(want);
      expect(await active(page, left)).toBe('Home'); // an inactive tab was moved without switching to it
      // before Home: it stops right after it; Home itself cannot be taken
      await drag(page, 'N03', 'Home', left);
      want = moved(want, 'N03', want[1]);
      expect(await order(page, left)).toEqual(want);
      await drag(page, 'Home', 'N02', left);
      expect(await order(page, left)).toEqual(want);
      await expect.poll(saved).toEqual(want.slice(1)); // written down, grey tabs like the others
      await page.reload();
      await expect.poll(() => order(page, left)).toEqual(want);
      // a lock right after a move: nothing is lost
      await drag(page, want[1], want[2], left);
      want = moved(want, want[1], want[2]);
      await page.getByTestId('lock').click();
      await page.getByTestId('master').fill('e2e-master-pass');
      await page.getByTestId('unlock').click();
      await expect.poll(() => order(page, left)).toEqual(want);
    });
  }

  test(`${where}: a click is a click, middle and right buttons and the close button work, Esc and lost focus cancel`, async ({ page }) => {
    await start(page);
    await openTabs(page, 6, left ? { tabs_position: 'left' } : {});
    const before = await order(page, left);
    // under 5 px: a click that opens the tab
    const a = await centre(tabEl(page, 'N03', left));
    await page.mouse.move(a.x - 10, a.y);
    await page.mouse.down();
    await page.mouse.move(a.x - 7, a.y + 2);
    await page.mouse.up();
    await expect.poll(() => active(page, left)).toBe('N03');
    expect(await order(page, left)).toEqual(before);
    // cancelled by Esc, with the button still down: back in place, and the release opens nothing
    await take(page, 'N01', 'N05', left);
    await expect(page.locator('.dragging')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(page.locator('.dragging')).toHaveCount(0);
    await page.mouse.up();
    expect(await order(page, left)).toEqual(before);
    expect(await active(page, left)).toBe('N03');
    // the window loses the focus
    await take(page, 'N01', 'N05', left);
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    await page.mouse.up();
    expect(await order(page, left)).toEqual(before);
    // the next click is a click again
    await tabEl(page, 'N04', left).click({ position: { x: 20, y: 10 } });
    await expect.poll(() => active(page, left)).toBe('N04');
    // let go far outside the strip: the nearest place
    await take(page, 'N01', 'N02', left);
    await page.mouse.move(left ? 900 : 1190, left ? 778 : 700, { steps: 4 }); // for the list: below its end
    await page.mouse.up();
    expect((await order(page, left)).at(-1)).toBe('N01');
    // right button: the menu; middle button (the strip) and the cross: closes
    await tabEl(page, 'N02', left).click({ button: 'right' });
    await expect(page.getByTestId('ctx-menu')).toBeVisible();
    await page.keyboard.press('Escape');
    if (!left) {
      await tabEl(page, 'N02').click({ button: 'middle' });
      await expect(tabEl(page, 'N02')).toHaveCount(0);
    }
    await tabEl(page, 'N05', left).locator('button').click();
    await expect(tabEl(page, 'N05', left)).toHaveCount(0);
  });

  test(`${where}: keys and the menu move a tab, Ctrl+Tab and “close to the right” follow the new order`, async ({ page }) => {
    await start(page);
    // notes only: a grey tab would connect when a key brings it to the front
    await openTabs(page, 4, left ? { tabs_position: 'left' } : {}, false);
    await tabEl(page, 'N02', left).click({ position: { x: 20, y: 10 } });
    await expect.poll(() => active(page, left)).toBe('N02');
    await page.keyboard.press('Control+Shift+PageDown');
    expect(await order(page, left)).toEqual(['Home', 'N01', 'N03', 'N02', 'N04']);
    await page.keyboard.press('Control+Shift+PageUp');
    await page.keyboard.press('Control+Shift+PageUp');
    await page.keyboard.press('Control+Shift+PageUp'); // already first after Home
    expect(await order(page, left)).toEqual(['Home', 'N02', 'N01', 'N03', 'N04']);
    expect(await active(page, left)).toBe('N02');
    await page.keyboard.press('Control+Tab');
    await expect.poll(() => active(page, left)).toBe('N01');
    // the menu: the items are named after the direction, the outermost tabs lack one of them
    const [back, forward] = left ? ['Move up', 'Move down'] : ['Move left', 'Move right'];
    await tabEl(page, 'N02', left).click({ button: 'right' });
    await expect(page.getByTestId('tabmenu-move-back')).toHaveText(new RegExp(back));
    await expect(page.getByTestId('tabmenu-move-back')).toBeDisabled();
    await page.getByTestId('tabmenu-move-forward').click();
    expect(await order(page, left)).toEqual(['Home', 'N01', 'N02', 'N03', 'N04']);
    await tabEl(page, 'N04', left).click({ button: 'right' });
    await expect(page.getByTestId('tabmenu-move-forward')).toHaveText(new RegExp(forward));
    await expect(page.getByTestId('tabmenu-move-forward')).toBeDisabled();
    await page.getByTestId('tabmenu-move-back').click();
    expect(await order(page, left)).toEqual(['Home', 'N01', 'N02', 'N04', 'N03']);
    await tabEl(page, 'N02', left).click({ button: 'right' });
    await page.getByTestId('tabmenu-close-right').click();
    await expect.poll(() => order(page, left)).toEqual(['Home', 'N01', 'N02']);
  });
}

test('40 tabs: the strip scrolls by itself at its edge, faster nearer, and by the wheel', async ({ page }) => {
  test.setTimeout(90_000);
  await start(page);
  await openTabs(page, 40);
  const strip = page.locator('.titlebar .tabs');
  const scrolled = () => strip.evaluate((e) => Math.round(e.scrollLeft));
  await strip.evaluate((e) => (e.scrollLeft = 0));
  const box = (await strip.boundingBox())!;
  const a = await centre(tabEl(page, 'N01'));
  await page.mouse.move(a.x - 20, a.y);
  await page.mouse.down();
  // inside the edge zone, far from the very edge: slow; beyond the edge: fast
  const speed = async (x: number) => {
    await page.mouse.move(x, a.y, { steps: 3 });
    const from = await scrolled();
    await page.waitForTimeout(250);
    return (await scrolled()) - from;
  };
  const slow = await speed(box.x + box.width - 34);
  const fast = await speed(box.x + box.width + 30);
  expect(slow).toBeGreaterThan(0);
  expect(fast).toBeGreaterThan(slow);
  // the wheel works while a tab is in the hand, wherever the pointer is
  await page.mouse.move(box.x + box.width / 2, a.y, { steps: 3 });
  const from = await scrolled();
  await page.mouse.wheel(0, 300);
  await expect.poll(scrolled).toBeGreaterThan(from);
  await page.screenshot({ path: 'screenshots/150-tab-drag-scrolled.png' });
  // hold at the edge until the end
  await page.mouse.move(box.x + box.width + 30, a.y);
  await expect.poll(() => strip.evaluate((e) => e.scrollWidth - e.clientWidth - e.scrollLeft), { timeout: 20_000 }).toBeLessThan(2);
  await page.mouse.up();
  expect((await order(page)).at(-1)).toBe('N01');
});

test('40 tabs on the left: the list scrolls by itself at its edge', async ({ page }) => {
  test.setTimeout(90_000);
  await start(page);
  await openTabs(page, 40, { tabs_position: 'left' });
  const list = page.getByTestId('open-tabs');
  await list.evaluate((e) => (e.scrollTop = 0));
  const box = (await list.boundingBox())!;
  const a = await centre(tabEl(page, 'N01', true));
  await page.mouse.move(a.x, a.y);
  await page.mouse.down();
  await page.mouse.move(a.x, box.y + box.height + 30, { steps: 5 });
  await expect.poll(() => list.evaluate((e) => e.scrollHeight - e.clientHeight - e.scrollTop), { timeout: 20_000 }).toBeLessThan(2);
  await page.mouse.up();
  expect((await order(page, true)).at(-1)).toBe('N01');
});

/** Lines of the terminal of the local tab, the place it is scrolled to and what is selected. */
const term = (page: Page) =>
  page.getByTestId('local-terminal').first().evaluate((e) => {
    const t = (e as unknown as { __term: XTerm }).__term;
    const b = t.buffer.active;
    const lines: string[] = [];
    for (let i = 0; i < b.length; i++) lines.push(b.getLine(i)?.translateToString(true) ?? '');
    return { lines, top: b.viewportY, selection: t.getSelection() };
  });

test('a terminal with output running keeps its lines, scroll, selection and canvas; a tab may change or close under the hand', async ({ page }) => {
  await start(page);
  await openTabs(page, 3);
  await rpc(bridge.url, 'script_create', { name: 'count.sh', text: 'i=0; while [ $i -lt 400 ]; do i=$((i+1)); echo "line $i."; sleep 0.02; done; echo finished; sleep 1\n' });
  await page.getByTestId('rail-scripts').click();
  await page.getByTestId('script-item').filter({ hasText: 'count.sh' }).locator('.srv-name').dblclick();
  await expect(page.getByTestId('tab-local1')).toBeVisible();
  await expect.poll(async () => (await term(page)).lines.filter((l) => l.startsWith('line ')).length, { timeout: 20_000 }).toBeGreaterThan(60);
  // scrolled up, some text selected, the elements marked
  await page.getByTestId('local-terminal').evaluate((e) => {
    const t = (e as unknown as { __term: XTerm }).__term;
    t.scrollToLine(3);
    t.select(0, 5, 7);
    (e as unknown as { __mark: number }).__mark = 1;
    for (const c of e.querySelectorAll('canvas')) (c as unknown as { __mark: number }).__mark = 1;
  });
  const before = await term(page);
  const canvases = await page.locator('[data-testid="local-terminal"] canvas').count();
  await drag(page, 'count.sh', 'N01');
  expect((await order(page))[1]).toBe('count.sh');
  await page.locator('[data-testid="local-terminal"] .xterm-helper-textarea').focus();
  await page.keyboard.press('Control+Shift+PageDown');
  expect((await order(page))[2]).toBe('count.sh');
  const after = await term(page);
  expect(after.top).toBe(before.top); // Ctrl+Shift+PageDown moved the tab, not the terminal
  expect(after.selection).toBe(before.selection);
  await expect(page.locator('[data-testid="local-terminal"] .xterm-helper-textarea')).toBeFocused();
  expect(
    await page.getByTestId('local-terminal').evaluate((e) => [(e as unknown as { __mark?: number }).__mark, [...e.querySelectorAll('canvas')].filter((c) => (c as unknown as { __mark?: number }).__mark).length]),
  ).toEqual([1, canvases]);
  // Shift+PageUp still scrolls the terminal
  await page.getByTestId('local-terminal').evaluate((e) => (e as unknown as { __term: XTerm }).__term.scrollToBottom());
  const bottom = (await term(page)).top;
  await page.keyboard.press('Shift+PageUp');
  await expect.poll(async () => (await term(page)).top).toBeLessThan(bottom);
  // the output goes on and nothing is missing: take the tab in the hand while it ends (its state changes, the strip is drawn again)
  await take(page, 'N01', 'N03');
  await expect.poll(async () => (await term(page)).lines.join('\n'), { timeout: 30_000 }).toContain('finished');
  await expect(page.getByTestId('tab-state-local1')).toHaveAttribute('data-state', 'off', { timeout: 20_000 });
  await expect(page.locator('.titlebar .tab.dragging')).toHaveCount(1); // still in the hand
  await page.mouse.up();
  const got = (await term(page)).lines.filter((l) => /^line \d+\.$/.test(l)).map((l) => Number(l.slice(5, -1)));
  expect(got).toEqual(Array.from({ length: 400 }, (_, i) => i + 1));
  // the dragged tab closes under the hand (Ctrl+Shift+W closes the active one): no error, nothing moves
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await tabEl(page, 'N03').click({ position: { x: 20, y: 10 } });
  const list = await order(page);
  await take(page, 'N03', 'N01');
  await page.keyboard.press('Control+Shift+W');
  await expect(tabEl(page, 'N03')).toHaveCount(0);
  await page.mouse.up();
  expect(await order(page)).toEqual(list.filter((x) => x !== 'N03'));
  await expect(page.locator('.dragging')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('an SSH tab is moved without touching its terminal, files or unsaved text', async ({ page }) => {
  await start(page);
  await addServer(page, { name: 'Box', host: 'sshd-password', password: PASS });
  await addServer(page, { name: 'Other', host: 'sshd-password', password: PASS });
  await page.getByTestId('tab-home').click();
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-state-s1')).toHaveAttribute('data-state', 'ok', { timeout: 20_000 });
  await page.getByTestId('tab-home').click();
  await page.getByTestId('server-item').filter({ hasText: 'Other' }).dblclick();
  await expect(page.getByTestId('tab-s2')).toBeVisible({ timeout: 20_000 });
  await tabEl(page, 'Box').click({ position: { x: 20, y: 10 } });
  await row(page, 'zone').filter({ visible: true }).dblclick(); // the other session has an explorer of its own
  await row(page, 'file with spaces.txt').filter({ visible: true }).dblclick();
  const editor = page.locator('[data-testid="editor"] .cm-content');
  await expect(editor).toBeVisible({ timeout: 20_000 });
  await editor.click();
  await page.keyboard.type('NOT SAVED ');
  await page.getByTestId('tab-s1').evaluate(() => ((document.querySelector('.session') as unknown as { __mark: number }).__mark = 1));
  await drag(page, 'Box', 'Other');
  expect(await order(page)).toEqual(['Home', 'Other', 'Box']);
  await expect(editor).toContainText('NOT SAVED ');
  expect(await page.evaluate(() => (document.querySelector('.session') as unknown as { __mark?: number }).__mark)).toBe(1);
  await expect(page.getByTestId('tab-state-s1')).toHaveAttribute('data-state', 'ok');
  await expect(page.getByTestId('path-input').filter({ visible: true }).first()).toHaveValue('/home/tester/zone');
});

test('pictures: every language, a dark and a light theme', async ({ page }) => {
  test.setTimeout(180_000);
  await start(page);
  await openTabs(page, 4);
  for (const [i, language] of ['en', 'ru', 'es', 'de', 'fr', 'pt-BR', 'zh-CN', 'ja'].entries()) {
    await set({ language });
    await page.reload();
    // the program reloads itself once more when the language is another one
    await expect(async () => expect(await order(page)).toHaveLength(5)).toPass();
    await page.waitForLoadState('networkidle');
    await expect(async () => expect(await order(page)).toHaveLength(5)).toPass();
    await tabEl(page, 'N02').click({ button: 'right' });
    await expect(page.getByTestId('tabmenu-move-back')).toBeVisible();
    await page.screenshot({ path: `screenshots/151-tab-menu-${i}-${language}.png` });
    await page.keyboard.press('Escape');
  }
  await set({ language: 'en' });
  for (const [theme, position] of [['dark', 'top'], ['light', 'top'], ['dark', 'left'], ['light', 'left']]) {
    await set({ app_theme: theme, app_theme_auto: false, app_theme_match: false, tabs_position: position });
    await page.reload();
    const left = position === 'left';
    await expect(async () => expect(await order(page, left)).toHaveLength(5)).toPass();
    await take(page, 'N01', 'N03', left);
    await page.screenshot({ path: `screenshots/152-tab-drag-${position}-${theme}.png` });
    await page.keyboard.press('Escape');
    await page.mouse.up();
  }
});

/** A way to the test server that can be stopped in the middle of a transfer: armed, it lets `limit` bytes through (both
 * directions together) and then holds everything until `resume`. */
async function stoppingProxy() {
  const sockets: Socket[] = [];
  let left = Infinity;
  let held = false;
  const server = createServer((from) => {
    const to = connect(22, 'sshd-password');
    for (const [a, b] of [[from, to], [to, from]]) {
      sockets.push(a);
      a.on('data', (d) => {
        b.write(d);
        left -= d.length;
        if (left <= 0 && !held) {
          held = true;
          sockets.forEach((x) => x.pause());
        }
      });
      a.on('error', () => b.destroy());
      a.on('close', () => b.destroy());
    }
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
  return {
    port: (server.address() as AddressInfo).port,
    arm: (limit: number) => ((left = limit), (held = false)),
    held: () => held,
    resume: () => ((left = Infinity), (held = false), sockets.forEach((x) => x.resume())),
    close: () => (sockets.forEach((x) => x.destroy()), server.close()),
  };
}

test('a tab moved while a file is being transferred: the transfer goes on, the bytes are the same', async ({ page }) => {
  test.setTimeout(120_000);
  const proxy = await stoppingProxy();
  const name = `moving-${Date.now()}.bin`;
  try {
    await start(page);
    await rpc(bridge.url, 'save_server', { name: 'Slow', host: '127.0.0.1', port: proxy.port, username: 'tester', password: PASS });
    await page.reload();
    await connectFirst(page);
    await acceptHostKey(page);
    await expect(page.getByTestId('tab-s1')).toBeVisible();
    await page.getByTestId('sftp-open').click();
    await expect(page.getByTestId('sftp-manager')).toBeVisible({ timeout: 20_000 });

    await page.getByTestId('sm-filter').click(); // the server's home folder is long, and the list draws only what is in view
    await page.getByTestId('pane-remote').getByTestId('filter-remote').fill(name);
    const up = join(tmpdir(), `d256shell-move-up-${Date.now()}`);
    const down = join(tmpdir(), `d256shell-move-down-${Date.now()}`);
    mkdirSync(up);
    mkdirSync(down);
    const bytes = randomBytes(8 * 1024 * 1024);
    writeFileSync(join(up, name), bytes);
    const local = async (dir: string) => {
      const input = page.getByTestId('pane-local').getByTestId('path-input');
      await input.fill(dir);
      await input.press('Enter');
      await expect(input).toHaveValue(dir);
    };
    const file = (side: string) => page.getByTestId(`pane-${side}`).locator(`[data-testid="explorer-row"][data-name="${name}"]`);
    const running = page.locator('[data-testid="sm-job"][data-state="running"]');
    const ids = () => page.locator('.titlebar .tab').evaluateAll((all) => all.map((e) => (e as HTMLElement).dataset.testid));

    /** F5 on the file of `side`, stop half way, move the tab of the manager both ways, let the transfer finish. */
    const copyAndMove = async (side: 'local' | 'remote', arrived: () => Promise<void>) => {
      await file(side).click();
      proxy.arm(2 * 1024 * 1024);
      await page.keyboard.press('F5');
      await expect.poll(() => proxy.held(), { timeout: 20_000 }).toBe(true);
      await expect(running).toHaveCount(1);
      await page.keyboard.press('Control+Shift+PageUp'); // by the keys…
      await expect.poll(ids).toEqual(['tab-home', 'tab-sftp1', 'tab-s1']);
      const a = await centre(page.getByTestId('tab-sftp1'));
      const b = await centre(page.getByTestId('tab-s1'));
      await page.mouse.move(a.x - 20, a.y); // …and back with the mouse
      await page.mouse.down();
      await page.mouse.move(b.x - 20, b.y, { steps: 8 });
      await page.mouse.up();
      await expect.poll(ids).toEqual(['tab-home', 'tab-s1', 'tab-sftp1']);
      await expect(running).toHaveCount(1); // still the same job, not finished and not broken
      proxy.resume();
      await arrived();
    };
    const sha = (b: Buffer) => createHash('sha256').update(b).digest('hex');

    await local(up);
    await copyAndMove('local', async () => {
      await page.getByTestId('sm-qtab-done').click();
      await expect(page.locator('[data-testid="sm-job"][data-state="done"]')).toHaveCount(1, { timeout: 60_000 });
      await page.getByTestId('sm-qtab-queue').click();
      await expect(file('remote')).toBeVisible({ timeout: 20_000 });
    });
    await local(down);
    await copyAndMove('remote', async () => {
      await expect.poll(() => existsSync(join(down, name)) && readFileSync(join(down, name)).length, { timeout: 60_000 }).toBe(bytes.length);
    });
    // there and back again: equal to the original only if both directions are
    expect(sha(readFileSync(join(down, name)))).toBe(sha(bytes));
    // the shared home of the test server does not keep the file (through the proxy: its host key is the one accepted)
    await file('remote').click();
    await page.keyboard.press('F8');
    await page.getByTestId('confirm-ok').click();
    await expect(file('remote')).toHaveCount(0);
  } finally {
    proxy.close();
  }
});
