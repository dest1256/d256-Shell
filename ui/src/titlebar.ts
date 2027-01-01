// Windows Terminal style title bar: app mark, tabs, "+" button, caption buttons.
import { getCurrentWindow } from '@tauri-apps/api/window';
import { inTauri } from './api';
import { clear, h } from './dom';
import { icon } from './icons';
import { attachTabDrag } from './tabdrag';
import { iconFor } from './iconkit';
import { t as tr } from './i18n';
import { isMobile } from './platform';

/** Linux (WebKitGTK) windows keep the native title bar and resize borders. */
export const NATIVE_FRAME = typeof navigator !== 'undefined' && /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent);

/** Test hook: `?captions` in the address shows the caption buttons in a browser (they do nothing there). */
const PREVIEW_CAPTIONS = !inTauri && /[?&]captions\b/.test(location.search);

export interface Tab {
  id: string;
  title: string;
  icon: string;
  /** settings.icons key: a custom icon chosen by the user replaces `icon`. */
  iconKey?: string;
  closable?: boolean;
  /** Connection indicator shown on the tab: busy (connecting), ok, off (session ended). */
  state?: 'busy' | 'ok' | 'off';
  /** Short text on the active tab, e.g. the engine of the terminal. */
  badge?: string;
  /** Tooltip of the badge. */
  badgeTitle?: string;
}

export interface TabHandlers {
  onSelect: (id: string) => void;
  onAdd?: (() => void) | null;
  onClose?: (id: string) => void;
  onRename?: (id: string) => void;
  /** Right click on a tab (the menu of the tab). */
  onContext?: (id: string, x: number, y: number) => void;
  /** A tab was dragged to the place `to` among the tabs that can be moved (the closable ones). */
  onMove?: (id: string, to: number) => void;
}

export class Titlebar {
  readonly el: HTMLElement;
  private tabsEl = h('div', { class: 'tabs', role: 'tablist' });
  private arrowL = h('button', { class: 'tab-arrow left', tabindex: '-1', 'aria-hidden': 'true', 'data-testid': 'tabs-scroll-left' }, icon('chevron-left', 12));
  private arrowR = h('button', { class: 'tab-arrow right', tabindex: '-1', 'aria-hidden': 'true', 'data-testid': 'tabs-scroll-right' }, icon('chevron-right', 12));
  private wrapEl = h('div', { class: 'tabs-wrap' });
  private addEl = h('button', { class: 'tab-add', title: tr('New session (Ctrl+T)'), 'data-testid': 'tab-add' }, icon('plus'));
  private onAdd: (() => void) | null = null;
  private onMove: ((id: string, to: number) => void) | undefined;
  private drag = attachTabDrag({ root: this.tabsEl, axis: 'x', move: (id, to) => this.onMove?.(id, to) });

  constructor() {
    this.addEl.addEventListener('click', () => this.onAdd?.());
    const mark = h('div', { class: 'brand', 'data-tauri-drag-region': true }, icon('terminal', 16), h('span', { 'data-tauri-drag-region': true }, 'd256 Shell'));
    this.wrapEl.append(this.arrowL, this.tabsEl, this.arrowR);
    this.el = h('div', { class: 'titlebar', 'data-tauri-drag-region': true }, mark, this.wrapEl, this.addEl, h('div', { class: 'drag', 'data-tauri-drag-region': true }));
    // the strip scrolls sideways with the wheel (no scroll bar), the arrows at its edges appear when it overflows
    this.tabsEl.addEventListener(
      'wheel',
      (e) => {
        const d = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
        if (this.tabsEl.scrollWidth <= this.tabsEl.clientWidth) return;
        e.preventDefault();
        this.tabsEl.scrollLeft += d;
      },
      { passive: false },
    );
    this.tabsEl.addEventListener('scroll', () => this.updateArrows());
    this.arrowL.addEventListener('click', () => this.tabsEl.scrollBy({ left: -200, behavior: 'smooth' }));
    this.arrowR.addEventListener('click', () => this.tabsEl.scrollBy({ left: 200, behavior: 'smooth' }));
    if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => this.afterLayout(false)).observe(this.el);
    // own caption buttons only where the window has no native frame (Windows); Linux keeps the system title bar
    if ((inTauri && !NATIVE_FRAME && !isMobile) || PREVIEW_CAPTIONS) this.el.append(this.captionButtons());
  }

  /** Show an arrow at an edge only while there is more to scroll to. */
  private updateArrows(): void {
    const t = this.tabsEl;
    this.arrowL.classList.toggle('on', t.scrollLeft > 1);
    this.arrowR.classList.toggle('on', t.scrollLeft + t.clientWidth < t.scrollWidth - 1);
  }

  /** Bring the active tab fully into view (with room for its rounded corners), then refresh the arrows. */
  private afterLayout(reveal: boolean): void {
    const t = this.tabsEl;
    const act = t.querySelector<HTMLElement>('.tab.active');
    if (act && reveal) {
      const pad = 10;
      const left = act.offsetLeft - t.offsetLeft;
      if (left - pad < t.scrollLeft) t.scrollLeft = Math.max(0, left - pad);
      else if (left + act.offsetWidth + pad > t.scrollLeft + t.clientWidth) t.scrollLeft = left + act.offsetWidth + pad - t.clientWidth;
    }
    this.updateArrows();
  }

  /** Tabs live in the left column instead of the title bar. */
  setVertical(on: boolean): void {
    this.el.classList.toggle('tabs-left', on);
  }

  /** Replace the tab strip. Without `onAdd` the "+" button is hidden (e.g. on the unlock screen). */
  setTabs(tabs: Tab[], activeId: string, hd: TabHandlers, reveal = true): void {
    const scrolled = this.tabsEl.scrollLeft;
    this.onMove = hd.onMove;
    clear(this.tabsEl);
    for (const t of tabs) {
      const active = t.id === activeId;
      const el = h(
        'div',
        {
          class: 'tab' + (active ? ' active' : ''),
          role: 'tab',
          tabindex: '0',
          title: t.badge ? `${t.title} · ${t.badge}` : t.title,
          'aria-selected': String(active),
          'data-testid': `tab-${t.id}`,
          'data-tab': t.closable ? t.id : undefined,
          onclick: () => hd.onSelect(t.id),
          ondblclick: () => t.closable && hd.onRename?.(t.id),
          oncontextmenu: (e) => {
            e.preventDefault();
            hd.onContext?.(t.id, (e as MouseEvent).clientX, (e as MouseEvent).clientY);
          },
          onkeydown: (e) => {
            const k = (e as KeyboardEvent).key;
            if (k === 'Enter' || k === ' ') hd.onSelect(t.id);
          },
          // middle click closes, like in Windows Terminal
          onauxclick: (e) => {
            if ((e as MouseEvent).button === 1 && t.closable) hd.onClose?.(t.id);
          },
        },
        t.iconKey ? iconFor(t.iconKey, t.icon, 14) : icon(t.icon, 14),
        t.state ? h('span', { class: `dot ${t.state}`, title: { busy: tr('Connecting…'), ok: tr('Connected'), off: tr('Disconnected') }[t.state], 'data-testid': `tab-state-${t.id}`, 'data-state': t.state }) : null,
        h('span', { class: 'tab-title' }, t.title),
        t.badge && active ? h('span', { class: 'tab-badge', title: t.badgeTitle, 'data-testid': `tab-badge-${t.id}` }, t.badge) : null,
      );
      if (t.closable) {
        el.append(
          h(
            'button',
            {
              class: 'tab-close',
              title: tr('Close tab (Ctrl+W)'),
              'aria-label': tr('Close tab'),
              'data-testid': `tab-close-${t.id}`,
              onclick: (e) => (e.stopPropagation(), hd.onClose?.(t.id)),
            },
            icon('close', 10),
          ),
        );
      }
      this.tabsEl.append(el);
    }
    this.onAdd = hd.onAdd ?? null;
    this.addEl.style.display = this.onAdd ? '' : 'none';
    this.tabsEl.scrollLeft = scrolled;
    this.afterLayout(reveal && !this.tabsEl.classList.contains('sorting'));
    this.drag.refresh();
  }

  private captionButtons(): HTMLElement {
    const win = inTauri ? getCurrentWindow() : null;
    const maxBtn = h('button', { class: 'cap', title: tr('Maximize'), onclick: () => void win?.toggleMaximize() }, icon('max', 12));
    const sync = async () => {
      const m = (await win?.isMaximized().catch(() => false)) ?? false;
      maxBtn.replaceChildren(icon(m ? 'restore' : 'max', 12));
      maxBtn.title = m ? tr('Restore') : tr('Maximize');
    };
    void win?.onResized(sync);
    void sync();
    return h(
      'div',
      { class: 'caption' },
      h('button', { class: 'cap', title: tr('Minimize'), onclick: () => void win?.minimize() }, icon('min', 12)),
      maxBtn,
      h('button', { class: 'cap close', title: tr('Close'), onclick: () => void win?.close() }, icon('close', 12)),
    );
  }
}
