// The order of the indicators of a monitor: the merge of the saved order with what there is now, and reordering by
// dragging or with Alt+↑ / Alt+↓. Pointer events: the HTML5 drag does not work while Tauri's file drop is on.
import { h } from './dom';

/** The kind of a key that moves as one group with Shift (the disks, the networks), and for a video card the card. */
export interface Grouping {
  group(key: string): string;
  /** A finer group inside `group`, `null` where there is none: the video card of a key. */
  unit(key: string): string | null;
}

/**
 * The whole order: the saved one, with what it does not know put at the end of its group (of its card first), or else
 * after its neighbour of the default order. What is saved and not there now (an unplugged disk) keeps its place.
 */
export function mergeOrder(saved: readonly string[] | undefined, current: readonly string[], g: Grouping): string[] {
  if (!saved?.length) return [...current];
  const out = [...new Set(saved)];
  const have = new Set(out);
  const lastOf = (f: (k: string) => boolean): number => {
    for (let i = out.length - 1; i >= 0; i--) if (f(out[i])) return i;
    return -1;
  };
  current.forEach((k, i) => {
    if (have.has(k)) return;
    const unit = g.unit(k);
    let at = unit === null ? -1 : lastOf((x) => g.unit(x) === unit);
    if (at < 0) at = lastOf((x) => g.group(x) === g.group(k));
    if (at < 0) {
      let j = i - 1;
      while (j >= 0 && !have.has(current[j])) j--;
      at = j >= 0 ? out.indexOf(current[j]) : -1;
    }
    out.splice(at + 1, 0, k);
    have.add(k);
  });
  return out;
}

/** `moving` (in their present order) put before or after `target`. */
export function moveKeys(order: readonly string[], moving: readonly string[], target: string, after: boolean): string[] {
  if (moving.includes(target)) return [...order];
  const set = new Set(moving);
  const block = order.filter((k) => set.has(k));
  const rest = order.filter((k) => !set.has(k));
  const at = rest.indexOf(target);
  if (at < 0 || !block.length) return [...order];
  rest.splice(at + (after ? 1 : 0), 0, ...block);
  return rest;
}

export interface Reorder {
  /** The elements that can be dragged and be dropped on; they carry `data-order="<key>"`. */
  root: HTMLElement;
  /** The part of an element one drags by; the whole element when absent. */
  handle?: string;
  /** What scrolls. */
  scroller: HTMLElement;
  /** The keys that move when the element with `key` is taken (with Shift: its group). */
  moving(key: string, shift: boolean): string[];
  move(moving: string[], target: string, after: boolean): void;
  /** Where an element stands now (the screen may be a frame behind). */
  place(key: string): number;
  /** May `moving` be put next to `target`? Everything may when absent. `keys`: asked for Alt+↑ / Alt+↓. */
  accepts?(moving: string[], target: string, keys: boolean): boolean;
  /** The place a target takes, where it is more than its own element (a header with the rows under it). */
  area?(moving: string[], target: string): DOMRect | null;
  /** Show the target in its own way (`null`: nothing to show); true: no line is drawn then. */
  over?(moving: string[], target: string | null): boolean;
}

const itemOf = (r: Reorder, t: EventTarget | null): HTMLElement | null => {
  const el = t instanceof Element ? t.closest<HTMLElement>('[data-order]') : null;
  return el && r.root.contains(el) ? el : null;
};
const items = (r: Reorder) => [...r.root.querySelectorAll<HTMLElement>('[data-order]')];

/** Listeners sit on the root only: the elements may be redrawn under a drag, everything is looked up by key. */
export function attachReorder(r: Reorder): void {
  r.root.addEventListener('pointerdown', (e) => {
    const item = itemOf(r, e.target);
    if (!item || e.button !== 0 || (r.handle && !(e.target as Element).closest(r.handle))) return;
    // a box, a list or a button inside the element is used, not dragged
    const inner = (e.target as Element).closest('input, select, button, a');
    if (inner && inner !== item && item.contains(inner)) return;
    const key = item.dataset.order!;
    const label = item.dataset.label ?? item.textContent ?? key;
    const sx = e.clientX;
    const sy = e.clientY;
    let ghost: HTMLElement | null = null;
    let line: HTMLElement | null = null;
    let moving: string[] = [];
    let drop: { key: string; after: boolean } | null = null;
    const rectOf = (el: HTMLElement) => r.area?.(moving, el.dataset.order!) ?? el.getBoundingClientRect();
    const find = (x: number, y: number) => {
      drop = null;
      const box = r.scroller.getBoundingClientRect();
      if (x < box.left || x > box.right || y < box.top || y > box.bottom) return;
      const list = items(r).filter((el) => !moving.includes(el.dataset.order!) && (r.accepts?.(moving, el.dataset.order!, false) ?? true));
      let at: HTMLElement | undefined;
      let after = false;
      for (const el of list) {
        const b = rectOf(el);
        at = el;
        after = y > b.top + b.height / 2;
        if (y < b.bottom) break;
      }
      if (at) drop = { key: at.dataset.order!, after };
    };
    const move = (m: PointerEvent) => {
      if (!ghost) {
        if (Math.hypot(m.clientX - sx, m.clientY - sy) < 6) return;
        moving = r.moving(key, m.shiftKey);
        ghost = h('div', { class: 'drag-ghost', 'data-testid': 'order-ghost' }, label);
        line = h('div', { class: 'order-line', 'data-testid': 'order-line' });
        document.body.append(ghost, line);
        document.body.classList.add('ordering');
      }
      ghost.style.left = `${m.clientX + 12}px`;
      ghost.style.top = `${m.clientY + 10}px`;
      const box = r.scroller.getBoundingClientRect();
      if (m.clientY < box.top + 24) r.scroller.scrollTop -= 14;
      else if (m.clientY > box.bottom - 24) r.scroller.scrollTop += 14;
      find(m.clientX, m.clientY);
      const over = drop && items(r).find((el) => el.dataset.order === drop!.key);
      const marked = !!r.over?.(moving, over ? drop!.key : null);
      line!.style.display = over && !marked ? '' : 'none';
      if (over && !marked) {
        const b = rectOf(over);
        line!.style.left = `${b.left}px`;
        line!.style.width = `${b.width}px`;
        line!.style.top = `${(drop!.after ? b.bottom : b.top) - 1}px`;
      }
    };
    const end = (m: Event) => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', end);
      window.removeEventListener('pointercancel', end);
      window.removeEventListener('keydown', esc, true);
      if (!ghost) return;
      r.over?.(moving, null);
      ghost.remove();
      line?.remove();
      ghost = null;
      document.body.classList.remove('ordering');
      // the click that ends a drag must not tick or select anything
      const stop = (c: Event) => (c.preventDefault(), c.stopPropagation());
      window.addEventListener('click', stop, true);
      setTimeout(() => window.removeEventListener('click', stop, true), 0);
      if (m.type === 'pointerup' && drop) r.move(moving, drop.key, drop.after);
    };
    const esc = (k: KeyboardEvent) => {
      if (k.key !== 'Escape') return;
      k.stopPropagation();
      k.preventDefault();
      drop = null;
      end(k);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', end);
    window.addEventListener('pointercancel', end);
    window.addEventListener('keydown', esc, true);
  });

  r.root.addEventListener('keydown', (e) => {
    const k = e as KeyboardEvent;
    const item = itemOf(r, k.target);
    if (!item || !k.altKey || k.ctrlKey || (k.key !== 'ArrowUp' && k.key !== 'ArrowDown')) return;
    k.preventDefault();
    k.stopPropagation();
    const key = item.dataset.order!;
    const moving = r.moving(key, k.shiftKey);
    const all = items(r)
      .map((el) => el.dataset.order!)
      .filter((x) => moving.includes(x) || (r.accepts?.(moving, x, true) ?? true))
      .sort((a, b) => r.place(a) - r.place(b));
    const up = k.key === 'ArrowUp';
    const inside = all.map((x, i) => (moving.includes(x) ? i : -1)).filter((i) => i >= 0);
    if (!inside.length) return;
    let at = up ? inside[0] - 1 : inside[inside.length - 1] + 1;
    while (all[at] !== undefined && moving.includes(all[at])) at += up ? -1 : 1;
    if (all[at] === undefined) return;
    r.move(moving, all[at], !up);
  });
}

/**
 * A new arrangement of what there is now: what was saved and is not there now stays after the one it stood after.
 */
export function keepAbsent(saved: readonly string[], next: readonly string[]): string[] {
  const out = [...next];
  const have = new Set(out);
  saved.forEach((k, i) => {
    if (have.has(k)) return;
    let j = i - 1;
    while (j >= 0 && !have.has(saved[j])) j--;
    out.splice(j >= 0 ? out.indexOf(saved[j]) + 1 : 0, 0, k);
    have.add(k);
  });
  return out;
}

/** After the elements were put in their new order: the one that had the focus gets it back (a move drops it). */
export function keepFocus(root: HTMLElement, redraw: () => void): void {
  const active = document.activeElement as HTMLElement | null;
  const had = active && root.contains(active) ? active : null;
  redraw();
  if (had && had.isConnected && document.activeElement !== had) had.focus();
}
