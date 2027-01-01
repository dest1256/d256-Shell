// The terminal on a touch screen: the row of keys a phone keyboard does not have, and the gestures (scroll with a
// finger, long press to select, two fingers for the font size).
import { h, toast } from '../dom';
import { pref } from '../util';
import { t } from '../i18n';
import { getSettings, updateSettings } from '../settings';
import { copyText, TerminalView } from '../terminal';
import { native } from './native';

const KEYS = ['Ctrl', 'Alt', 'Esc', 'Tab', '↑', 'paste', '|', '/', '~', '←', '↓', '→'] as const;
export type Key = (typeof KEYS)[number];
export const ALL_KEYS: readonly Key[] = KEYS;
const KEYS_PREF = 'm-keys';
/** The buttons of the row, in their order (the settings change them; all of them until then). */
export function keyOrder(): Key[] {
  try {
    const saved = JSON.parse(pref.get(KEYS_PREF) ?? 'null') as unknown;
    if (Array.isArray(saved)) return saved.filter((k): k is Key => (KEYS as readonly string[]).includes(k as string));
  } catch {
    /* not ours: all of them */
  }
  return [...KEYS];
}
export const keyLabel = (k: Key): string => (k === 'paste' ? t('Paste') : k);
export function setKeyOrder(keys: Key[]): void {
  pref.set(KEYS_PREF, JSON.stringify(keys));
  window.dispatchEvent(new Event('d256-keys'));
}

const ARROWS: Record<string, string> = { '↑': 'A', '↓': 'B', '→': 'C', '←': 'D' };

export async function clipboardText(): Promise<string> {
  const r = await native<{ text?: string }>('clipboardRead').catch(() => ({ text: '' }));
  if (r.text !== undefined) return r.text;
  return navigator.clipboard.readText().catch(() => '');
}

export function keyRow(view: () => TerminalView | null): HTMLElement {
  const mods = { Ctrl: false, Alt: false };
  const row = h('div', { class: 'm-keys', 'data-testid': 'keys' });
  const buttons = new Map<string, HTMLElement>();
  const paint = () => {
    for (const m of ['Ctrl', 'Alt'] as const) {
      buttons.get(m)!.classList.toggle('on', mods[m]);
      buttons.get(m)!.setAttribute('aria-pressed', String(mods[m]));
    }
  };
  // a sticky Ctrl / Alt changes the next character, wherever it comes from (this row or the phone keyboard)
  const apply = (d: string): string => {
    if (!mods.Ctrl && !mods.Alt) return d;
    let out = d;
    if (mods.Ctrl && d.length === 1) {
      const c = d.toUpperCase().charCodeAt(0);
      if (c >= 64 && c <= 95) out = String.fromCharCode(c - 64);
      else if (d === ' ') out = '\0';
    }
    if (mods.Alt) out = '\x1b' + out;
    mods.Ctrl = mods.Alt = false;
    paint();
    return out;
  };
  const press = async (k: (typeof KEYS)[number]) => {
    const v = view();
    if (!v) return;
    v.transform = apply;
    if (k === 'Ctrl' || k === 'Alt') {
      mods[k] = !mods[k];
      paint();
      return;
    }
    if (k === 'paste') return void v.paste(await clipboardText());
    const term = v.term;
    if (k === 'Esc') term.input('\x1b');
    else if (k === 'Tab') term.input('\t');
    else if (k in ARROWS) {
      const mod = (mods.Ctrl ? 4 : 0) + (mods.Alt ? 2 : 0);
      if (mod) {
        mods.Ctrl = mods.Alt = false;
        paint();
        term.input(`\x1b[1;${mod + 1}${ARROWS[k]}`);
      } else term.input((term.modes.applicationCursorKeysMode ? '\x1bO' : '\x1b[') + ARROWS[k]);
    } else term.input(k);
  };
  for (const k of KEYS) {
    const b = h('button', { type: 'button', 'data-testid': `key-${k}`, class: k === 'paste' ? 'm-word' : '' }, keyLabel(k));
    // the terminal keeps the focus: the phone keyboard stays
    b.addEventListener('pointerdown', (e) => e.preventDefault());
    b.addEventListener('click', () => void press(k));
    buttons.set(k, b);
  }
  const lay = () => row.replaceChildren(...keyOrder().map((k) => buttons.get(k)!));
  lay();
  // a row of a closed session is not in the page any more and takes no harm from being laid again
  window.addEventListener('d256-keys', lay);
  // the keyboard's own letters too
  row.addEventListener('d256-attach', () => {
    const v = view();
    if (v) v.transform = apply;
  });
  return row;
}

/** Install the gestures on a terminal (once per view). */
export function gestures(view: TerminalView, bar: HTMLElement): void {
  const host = view.el.querySelector<HTMLElement>('.term-host')!;
  const term = view.term;
  let start: { x: number; y: number; id: number } | null = null;
  let lastY = 0;
  let rest = 0;
  let scrolled = false;
  let hold = 0;
  let selecting: { a: number; b: number } | null = null;
  let pinch: { d: number; size: number } | null = null;

  const cell = () => {
    const r = (host.querySelector('.xterm-screen') as HTMLElement).getBoundingClientRect();
    return { r, w: r.width / term.cols, h: r.height / term.rows };
  };
  /** The place of a finger as a position in the buffer, counted in cells from its start. */
  const at = (x: number, y: number): number => {
    const { r, w, h: ch } = cell();
    const col = Math.max(0, Math.min(term.cols - 1, Math.floor((x - r.left) / w)));
    const line = Math.max(0, Math.min(term.rows - 1, Math.floor((y - r.top) / ch))) + term.buffer.active.viewportY;
    return line * term.cols + col;
  };
  const select = (a: number, b: number) => {
    const from = Math.min(a, b);
    term.select(from % term.cols, Math.floor(from / term.cols), Math.abs(b - a) + 1);
  };
  const word = (pos: number): { a: number; b: number } => {
    const line = Math.floor(pos / term.cols);
    const text = term.buffer.active.getLine(line)?.translateToString(false) ?? '';
    let a = pos % term.cols;
    let b = a;
    const part = (i: number) => /\S/.test(text[i] ?? '');
    if (part(a)) {
      while (a > 0 && part(a - 1)) a--;
      while (part(b + 1)) b++;
    }
    return { a: line * term.cols + a, b: line * term.cols + b };
  };
  const showBar = (on: boolean) => {
    bar.classList.toggle('on', on);
  };
  const clearSelection = () => {
    selecting = null;
    term.clearSelection();
    showBar(false);
  };
  bar.replaceChildren(
    h('button', { type: 'button', class: 'primary', 'data-testid': 'sel-copy', onclick: () => {
      const s = term.getSelection();
      void native('clipboardWrite', { text: s }).catch(() => undefined);
      void copyText(s);
      toast(t('Copied: {0} chars', s.length));
      clearSelection();
    } }, t('Copy')),
    h('button', { type: 'button', 'data-testid': 'sel-all', onclick: () => term.selectAll() }, t('Select all')),
    h('button', { type: 'button', 'data-testid': 'sel-off', 'aria-label': t('Cancel'), onclick: clearSelection }, '✕'),
  );

  host.addEventListener(
    'touchstart',
    (e) => {
      window.clearTimeout(hold);
      if (e.touches.length === 2) {
        const [p, q] = [e.touches[0], e.touches[1]];
        pinch = { d: Math.hypot(p.clientX - q.clientX, p.clientY - q.clientY), size: term.options.fontSize ?? 14 };
        start = null;
        return;
      }
      const p = e.touches[0];
      start = { x: p.clientX, y: p.clientY, id: p.identifier };
      lastY = p.clientY;
      rest = 0;
      scrolled = false;
      if (selecting) {
        // move the nearer end of the selection
        const pos = at(p.clientX, p.clientY);
        selecting = { a: Math.abs(pos - selecting.a) < Math.abs(pos - selecting.b) ? selecting.b : selecting.a, b: pos };
        select(selecting.a, selecting.b);
        return;
      }
      hold = window.setTimeout(() => {
        if (!start || scrolled) return;
        navigator.vibrate?.(20);
        term.blur();
        selecting = word(at(start.x, start.y));
        select(selecting.a, selecting.b);
        showBar(true);
      }, 450);
    },
    { capture: true, passive: true },
  );
  host.addEventListener(
    'touchmove',
    (e) => {
      if (pinch && e.touches.length === 2) {
        e.preventDefault();
        const [p, q] = [e.touches[0], e.touches[1]];
        const size = Math.max(10, Math.min(24, Math.round((pinch.size * Math.hypot(p.clientX - q.clientX, p.clientY - q.clientY)) / pinch.d)));
        if (size !== term.options.fontSize) {
          term.options.fontSize = size;
          host.dispatchEvent(new Event('d256-font'));
        }
        return;
      }
      const p = e.touches[0];
      if (!start) return;
      e.preventDefault();
      e.stopPropagation();
      if (Math.abs(p.clientX - start.x) > 10 || Math.abs(p.clientY - start.y) > 10) {
        scrolled = true;
        window.clearTimeout(hold);
      }
      if (selecting) {
        selecting.b = at(p.clientX, p.clientY);
        select(selecting.a, selecting.b);
        return;
      }
      if (!scrolled) return;
      rest += lastY - p.clientY;
      lastY = p.clientY;
      const step = cell().h;
      const lines = Math.trunc(rest / step);
      if (!lines) return;
      rest -= lines * step;
      // a full screen program has no scrollback: the arrows move in it
      if (term.buffer.active.type === 'alternate') term.input(((term.modes.applicationCursorKeysMode ? '\x1bO' : '\x1b[') + (lines < 0 ? 'A' : 'B')).repeat(Math.min(Math.abs(lines), 10)));
      else term.scrollLines(lines);
    },
    { capture: true, passive: false },
  );
  const end = () => {
    window.clearTimeout(hold);
    if (pinch) {
      pinch = null;
      const size = term.options.fontSize ?? 14;
      if (size !== getSettings().font_size) void updateSettings({ font_size: size });
      toast(t('Font size: {0}', size));
    }
    start = null;
  };
  host.addEventListener('touchend', end, { capture: true });
  host.addEventListener('touchcancel', end, { capture: true });
}
