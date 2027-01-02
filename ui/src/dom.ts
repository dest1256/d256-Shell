import { t } from './i18n';
import { isMobile } from './platform';
// Tiny DOM helpers (no framework).
type Attrs = Record<string, string | boolean | ((e: Event) => void) | undefined>;

export function h(tag: string, attrs: Attrs = {}, ...kids: (Node | string | null | undefined)[]): HTMLElement {
  const el = document.createElement(tag);
  // A phone keyboard capitalizes and corrects what is typed unless told not to, and nearly every field here holds a
  // host, a login, a path or a file name.
  if (isMobile && (tag === 'input' || tag === 'textarea')) {
    el.setAttribute('autocapitalize', 'off');
    el.setAttribute('autocorrect', 'off');
  }
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === false) continue;
    if (typeof v === 'function') el.addEventListener(k.replace(/^on/, ''), v);
    else if (v === true) el.setAttribute(k, '');
    else el.setAttribute(k, v);
  }
  for (const k of kids) if (k != null) el.append(k);
  return el;
}

/** Set a text without replacing its node when nothing changed (a selection in it stays). */
export function setText(el: Node, text: string): void {
  if (el.textContent !== text) el.textContent = text;
}

/** A canvas that is painted after it was put (or kept) on the page. */
export type Painted = HTMLCanvasElement & { paint?: () => void };

const keyOf = (n: Node): string =>
  n instanceof Element
    ? `${n.tagName}|${n.getAttribute('data-key') ?? n.getAttribute('data-id') ?? n.getAttribute('data-pid') ?? n.getAttribute('data-mount') ?? n.getAttribute('data-testid') ?? ''}`
    : `#${n.nodeType}`;

/**
 * Make the children of `parent` look like `next`, keeping the nodes that are already there (matched by their key, else
 * by their place among the same tags): what is refreshed keeps its scroll position, selection, focus and open menus.
 * A node that stays keeps its own listeners, so they may only depend on what its key says.
 */
export function patch(parent: Node, next: Node[]): void {
  const old = [...parent.childNodes];
  const pool = new Map<string, ChildNode[]>();
  for (const o of old) {
    const k = keyOf(o);
    pool.get(k)?.push(o) ?? pool.set(k, [o]);
  }
  const kept = next.map((n) => {
    const o = pool.get(keyOf(n))?.shift();
    if (!o) return n;
    morph(o, n);
    return o;
  });
  // what goes is removed first, so that what stays does not have to be moved
  const stay = new Set(kept);
  for (const o of old) if (!stay.has(o)) o.remove();
  kept.forEach((n, i) => {
    if (parent.childNodes[i] !== n) parent.insertBefore(n, parent.childNodes[i] ?? null);
  });
}

function morph(old: Node, next: Node): void {
  if (!(old instanceof Element) || !(next instanceof Element)) {
    if (old.nodeValue !== next.nodeValue) old.nodeValue = next.nodeValue;
    return;
  }
  // the size of a canvas belongs to its drawing
  const own = (name: string) => old.tagName === 'CANVAS' && (name === 'width' || name === 'height');
  for (const a of [...old.attributes]) if (!next.hasAttribute(a.name) && !own(a.name)) old.removeAttribute(a.name);
  for (const a of [...next.attributes]) if (old.getAttribute(a.name) !== a.value) old.setAttribute(a.name, a.value);
  if (old instanceof HTMLInputElement) old.checked = (next as HTMLInputElement).checked;
  if (old.tagName === 'CANVAS') (old as Painted).paint = (next as Painted).paint;
  patch(old, [...next.childNodes]);
}

export function clear(el: Element): void {
  while (el.firstChild) el.removeChild(el.firstChild);
}

/** Modal dialog; resolves with the value passed to `close`. */
export function modal<T>(build: (close: (v: T | null) => void) => HTMLElement): Promise<T | null> {
  return new Promise((resolve) => {
    const back = h('div', { class: 'modal-back' });
    const close = (v: T | null) => {
      back.remove();
      resolve(v);
    };
    const box = build(close);
    box.classList.add('modal');
    back.append(box);
    back.addEventListener('keydown', (e) => {
      if ((e as KeyboardEvent).key === 'Escape') close(null);
    });
    document.body.append(back);
    (box.querySelector('input,button') as HTMLElement | null)?.focus();
  });
}

type Confirm = (title: string, text: string, okLabel: string) => Promise<boolean>;
let dangerControl: Confirm | null = null;
/** The touch interface replaces the buttons of a dangerous confirmation by a slider (it cannot be hit by chance). */
export const setDangerControl = (f: Confirm): void => void (dangerControl = f);

export function confirmDialog(title: string, text: string, okLabel = 'OK', danger = false): Promise<boolean> {
  if (danger && dangerControl) return dangerControl(title, text, okLabel);
  return modal<boolean>((close) =>
    h(
      'div',
      { role: 'dialog', 'data-testid': 'confirm' },
      h('h3', {}, title),
      h('p', {}, text),
      h(
        'div',
        { class: 'row end' },
        h('button', { onclick: () => close(false), 'data-testid': 'confirm-cancel' }, t('Cancel')),
        h('button', { class: danger ? 'danger' : 'primary', onclick: () => close(true), 'data-testid': 'confirm-ok' }, okLabel),
      ),
    ),
  ).then((v) => v === true);
}

export function toast(msg: string, detail?: string, action?: { label: string; run: () => void }): void {
  const el = h('div', { class: 'toast', role: 'alert' }, msg);
  if (action) el.append(h('button', { class: 'link toast-act', 'data-testid': 'toast-action', onclick: () => (el.remove(), action.run()) }, action.label));
  if (detail) {
    const d = h('pre', { class: 'detail' }, detail);
    d.style.display = 'none';
    el.append(
      h('button', { class: 'link', onclick: () => (d.style.display = d.style.display === 'none' ? 'block' : 'none') }, t('Details')),
      d,
    );
  }
  document.body.append(el);
  setTimeout(() => el.remove(), 8000);
}

/** Single-line text prompt; resolves with the entered text or null on cancel. */
export function promptDialog(title: string, label: string, value = '', okLabel = 'OK', select?: [number, number]): Promise<string | null> {
  return modal<string>((close) => {
    const input = h('input', { type: 'text', value, 'data-testid': 'prompt-input', spellcheck: 'false', autocomplete: 'off' }) as HTMLInputElement;
    queueMicrotask(() => {
      input.focus();
      if (select) input.setSelectionRange(select[0], select[1]);
      else input.select();
    });
    return h(
      'form',
      { role: 'dialog', 'data-testid': 'prompt', onsubmit: (e) => (e.preventDefault(), close(input.value)) },
      h('h3', {}, title),
      h('label', {}, label, input),
      h(
        'div',
        { class: 'row end' },
        h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'prompt-cancel' }, t('Cancel')),
        h('button', { type: 'submit', class: 'primary', 'data-testid': 'prompt-ok' }, okLabel),
      ),
    );
  });
}

export interface MenuItem {
  label: string;
  /** Shown on the right (the shortcut). */
  hint?: string;
  disabled?: boolean;
  testid?: string;
  run: () => void;
}

/** A context menu at the pointer (the same look as the explorer menu); `null` is a separator. Closed by a click elsewhere or Esc. */
export function popupMenu(x: number, y: number, items: (MenuItem | null)[]): void {
  document.querySelectorAll('.ctx-menu.popup').forEach((e) => e.remove());
  const menu = h('div', { class: 'ctx-menu popup', role: 'menu', 'data-testid': 'ctx-menu' });
  const close = () => {
    menu.remove();
    document.removeEventListener('mousedown', away, true);
    document.removeEventListener('keydown', esc, true);
  };
  const away = (e: Event) => {
    if (!menu.contains(e.target as Node)) close();
  };
  const esc = (e: KeyboardEvent) => e.key === 'Escape' && close();
  for (const it of items) {
    if (!it) {
      menu.append(h('div', { class: 'sep' }));
      continue;
    }
    const b = h('button', { class: 'ctx-item', role: 'menuitem', type: 'button', 'data-testid': it.testid ?? 'ctx-' + it.label, onclick: () => (close(), it.run()) }, h('span', {}), h('span', {}, it.label), h('kbd', {}, it.hint ?? ''));
    if (it.disabled) b.setAttribute('disabled', '');
    menu.append(b);
  }
  document.body.append(menu);
  const r = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(4, Math.min(x, window.innerWidth - r.width - 4))}px`;
  menu.style.top = `${Math.max(4, Math.min(y, window.innerHeight - r.height - 4))}px`;
  document.addEventListener('mousedown', away, true);
  document.addEventListener('keydown', esc, true);
}
