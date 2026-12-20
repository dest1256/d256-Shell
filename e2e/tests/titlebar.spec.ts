import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { createVault, rpc } from '../helpers';

// The title bar with many tabs: the logo stays on one line, the caption buttons are never covered, the tabs shrink and then
// scroll, "+" stays at the end of the visible strip, the active tab is always in view, a free area to drag the window remains.
// TB_PHASE=before|after names the folder of the screenshots (screenshots/titlebar-<phase>); TB_ASSERT=0 only takes them.

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

const PHASE = process.env.TB_PHASE ?? 'after';
const CHECK = process.env.TB_ASSERT !== '0';
const SIZES = [
  { w: 1920, h: 1080 },
  { w: 1280, h: 800 },
  { w: 800, h: 600 },
];
const COUNTS = [3, 15, 40]; // tabs besides Home

async function openTabs(page: Page, n: number, theme: string, activeIndex: number) {
  const notes: { id: string; title: string }[] = [];
  for (let i = 0; i < n; i++) {
    await rpc(bridge.url, 'note_save', { title: `Server number ${i + 1} with a long name`, text: 'x' });
  }
  const list = ((await rpc(bridge.url, 'note_list')) as { notes: { id: string; title: string }[] }).notes;
  for (const x of list.slice(0, n)) notes.push({ id: x.id, title: x.title });
  await rpc(bridge.url, 'set_settings', {
    restore_tabs: true,
    app_theme: theme,
    saved_tabs: notes.map((x, i) => ({ kind: 'note', id: x.id, title: x.title, active: i === activeIndex })),
  });
  await page.goto(bridge.url + '/?captions');
  await expect(page.getByTestId('tab-home')).toBeVisible();
  await expect(page.locator('.titlebar .tab')).toHaveCount(n + 1);
  await page.waitForTimeout(400);
}

interface Geo {
  brandLines: number;
  brandNoWrap: boolean;
  brandFits: boolean;
  captionLeft: number;
  captionRight: number;
  win: number;
  tabsRight: number;
  addLeft: number;
  addRight: number;
  addVisible: boolean;
  dragW: number;
  active: { left: number; right: number } | null;
  strip: { left: number; right: number };
  closeInside: boolean;
  titlesVisible: boolean;
  scrollbar: boolean;
  overflow: boolean;
  arrows: { left: boolean; right: boolean };
  fullTitles: boolean;
}

const geo = (page: Page): Promise<Geo> =>
  page.evaluate(() => {
    const r = (e: Element | null) => e?.getBoundingClientRect();
    const q = (s: string) => document.querySelector(s);
    const span = q('.brand span') as HTMLElement;
    const lh = parseFloat(getComputedStyle(span).lineHeight) || parseFloat(getComputedStyle(span).fontSize) * 1.4;
    const caption = r(q('.caption'))!;
    const add = r(q('.tab-add'))!;
    const strip = q('.titlebar .tabs') as HTMLElement;
    const sr = r(strip)!;
    const act = r(q('.titlebar .tab.active'));
    const tabs = [...document.querySelectorAll('.titlebar .tab')] as HTMLElement[];
    const vis = (e: Element) => {
      const a = r(e)!;
      return a.left >= sr.left - 0.5 && a.right <= sr.right + 0.5;
    };
    const inView = tabs.filter(vis);
    const arrow = (s: string) => {
      const e = q(s) as HTMLElement | null;
      return !!e && getComputedStyle(e).display !== 'none' && r(e)!.width > 0;
    };
    return {
      brandLines: Math.round(r(span)!.height / lh),
      brandNoWrap: getComputedStyle(span).whiteSpace === 'nowrap',
      brandFits: r(q('.brand'))!.width >= span.scrollWidth + 4,
      captionLeft: caption.left,
      captionRight: caption.right,
      win: window.innerWidth,
      tabsRight: Math.max(...tabs.map((t) => r(t)!.right)),
      addLeft: add.left,
      addRight: add.right,
      addVisible: add.width > 0 && add.left >= 0 && add.right <= window.innerWidth,
      dragW: r(q('.titlebar .drag'))?.width ?? 0,
      active: act ? { left: act.left, right: act.right } : null,
      strip: { left: sr.left, right: sr.right },
      closeInside: inView.every((t) => {
        const c = t.querySelector('.tab-close');
        return !c || r(c)!.right <= r(t)!.right + 0.5;
      }),
      titlesVisible: inView.every((t) => {
        const ti = t.querySelector('.tab-title') as HTMLElement;
        return ti.getBoundingClientRect().width >= 8;
      }),
      scrollbar: strip.offsetHeight !== strip.clientHeight,
      overflow: strip.scrollWidth > strip.clientWidth + 1,
      arrows: { left: arrow('.tab-arrow.left'), right: arrow('.tab-arrow.right') },
      fullTitles: tabs.every((t) => (t.getAttribute('title') ?? '').length > 0),
    };
  });

for (const theme of ['dark', 'light']) {
  for (const size of SIZES) {
    for (const n of COUNTS) {
      test(`title bar: ${n + 1} tabs at ${size.w}px, ${theme} theme`, async ({ page }) => {
        bridge = await startBridge();
        await page.setViewportSize({ width: size.w, height: size.h });
        await page.goto(bridge.url);
        await createVault(page);
        await openTabs(page, n, theme, n - 1); // the last tab is the active one
        await page.locator('.titlebar').screenshot({ path: `screenshots/titlebar-${PHASE}/${theme}-${size.w}-${n + 1}tabs.png` });
        if (!CHECK) return;
        let g = await geo(page);
        expect(g.brandLines, 'the logo is on one line').toBe(1);
        // independent of the fonts of the machine: one line high, never wrapped, never squeezed below its text
        expect(g.brandNoWrap, 'the logo never wraps').toBe(true);
        expect(g.brandFits, 'the logo keeps the width of its text').toBe(true);
        expect(g.captionRight, 'the caption buttons are inside the window').toBeLessThanOrEqual(g.win + 0.5);
        expect(g.tabsRight, 'no tab goes under the caption buttons').toBeLessThanOrEqual(g.captionLeft + 0.5);
        expect(g.strip.right, 'the strip stops before the caption buttons').toBeLessThanOrEqual(g.captionLeft + 0.5);
        expect(g.addVisible && g.addRight <= g.captionLeft + 0.5, '"+" is visible, before the caption buttons').toBe(true);
        expect(g.dragW, 'a free area to drag the window').toBeGreaterThanOrEqual(30);
        expect(g.scrollbar, 'no scroll bar').toBe(false);
        expect(g.closeInside && g.titlesVisible, 'dot, title and close button stay in the tab').toBe(true);
        expect(g.fullTitles, 'the full title is in the tooltip').toBe(true);
        expect(g.active, 'the active tab is in view').not.toBeNull();
        expect(g.active!.left).toBeGreaterThanOrEqual(g.strip.left - 0.5);
        expect(g.active!.right).toBeLessThanOrEqual(g.strip.right + 0.5);
        if (g.overflow) {
          expect(g.arrows.left, 'arrow at the left edge of an overflowing strip').toBe(true);
          // the wheel scrolls the strip sideways
          const before = await page.locator('.titlebar .tabs').evaluate((e) => e.scrollLeft);
          const box = (await page.locator('.titlebar .tabs').boundingBox())!;
          await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
          await page.mouse.wheel(0, -300);
          await expect.poll(() => page.locator('.titlebar .tabs').evaluate((e) => e.scrollLeft)).toBeLessThan(before);
        }
        // switching to the first and to a middle tab keeps the active one in view
        for (const idx of [0, Math.floor(n / 2), n - 1]) {
          await page.locator('.titlebar .tab').nth(idx + 1).click();
          await page.waitForTimeout(250);
          g = await geo(page);
          expect(g.active!.left, `tab ${idx + 1} in view (left)`).toBeGreaterThanOrEqual(g.strip.left - 0.5);
          expect(g.active!.right, `tab ${idx + 1} in view (right)`).toBeLessThanOrEqual(g.strip.right + 0.5);
          expect(g.addVisible).toBe(true);
        }
      });
    }
  }
}

test('title bar: a new tab is scrolled into view and the arrows scroll the strip', async ({ page }) => {
  bridge = await startBridge();
  await page.setViewportSize({ width: 800, height: 600 });
  await page.goto(bridge.url + '/?captions');
  await createVault(page);
  await openTabs(page, 30, 'dark', 0);
  const strip = page.locator('.titlebar .tabs');
  await expect(page.locator('.tab-arrow.right')).toBeVisible();
  const s0 = await strip.evaluate((e) => e.scrollLeft);
  await page.locator('.tab-arrow.right').click();
  await expect.poll(() => strip.evaluate((e) => e.scrollLeft)).toBeGreaterThan(s0);
  // a note opened now becomes the last tab and the active one
  await rpc(bridge.url, 'note_save', { title: 'Brand new note', text: 'x' });
  await page.getByTestId('rail-notes').click();
  await page.getByTestId('note-item').filter({ hasText: 'Brand new note' }).dblclick();
  await expect(page.locator('.titlebar .tab.active .tab-title')).toHaveText('Brand new note');
  await page.waitForTimeout(300);
  const g = await geo(page);
  expect(g.active!.right).toBeLessThanOrEqual(g.strip.right + 0.5);
  expect(g.active!.left).toBeGreaterThanOrEqual(g.strip.left - 0.5);
});
