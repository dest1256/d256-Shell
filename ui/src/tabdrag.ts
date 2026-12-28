// Moving a tab with the mouse, in the strip of the title bar and in the list on the left. Pointer events (the HTML5
// drag does not work while Tauri's file drop is on). The dragged tab follows the pointer along the strip and the others
// make room with `transform`; the order itself changes only when the button is let go.

export interface TabDrag {
  /** The strip or the list: it stays while its tabs are drawn again, and it is what scrolls. */
  root: HTMLElement;
  axis: 'x' | 'y';
  /** `id` is put at `to`, counted among the tabs that can be moved. */
  move(id: string, to: number): void;
}

/** Movement after which a press is a drag and no longer a click. */
const START = 5;
/** Near an edge the strip scrolls by itself, faster the nearer (and fastest beyond the edge). */
const EDGE = 40;
const SPEED = 18;

/**
 * Tabs carry `data-tab="<id>"`; one that must not move or be passed (Home) has no such attribute. Returns `refresh`,
 * to be called after the tabs were drawn again (a title changed, a tab closed, a connection was lost).
 */
export function attachTabDrag(d: TabDrag): { refresh(): void } {
  const x = d.axis === 'x';
  const tabs = () => [...d.root.querySelectorAll<HTMLElement>('[data-tab]')];
  const startOf = (el: HTMLElement) => (x ? el.offsetLeft : el.offsetTop); // where it is laid out, without `transform`
  const sizeOf = (el: HTMLElement) => (x ? el.offsetWidth : el.offsetHeight);
  let refresh = () => {};

  // a press on a tab takes no focus: the cursor stays in the terminal while a tab is moved
  d.root.addEventListener('mousedown', (e) => {
    const t = e.target as Element;
    if (t.closest('[data-tab]') && !t.closest('button')) e.preventDefault();
  });

  d.root.addEventListener('pointerdown', (e) => {
    const t = e.target as Element;
    const tab = t.closest<HTMLElement>('[data-tab]');
    if (!tab || e.button !== 0 || t.closest('button')) return;
    const id = tab.dataset.tab!;
    const down = x ? e.clientX : e.clientY;
    const sx = e.clientX;
    const sy = e.clientY;
    let pointer = down;
    let grab = 0;
    let active = false;
    let to = -1;
    let frame = 0;

    const box = () => d.root.getBoundingClientRect();
    /** The pointer in the coordinates of the laid out tabs (scrolling counted). */
    const inContent = () => pointer - (x ? box().left - d.root.scrollLeft : box().top - d.root.scrollTop) + (x ? d.root.offsetLeft : d.root.offsetTop);

    const layout = () => {
      const all = tabs();
      const from = all.findIndex((el) => el.dataset.tab === id);
      if (from < 0) return finish(false); // closed (or became another tab) under the hand
      const me = all[from];
      const size = sizeOf(me);
      const gap = all.length > 1 ? startOf(all[1]) - startOf(all[0]) - sizeOf(all[0]) : 0;
      const first = startOf(all[0]);
      const end = startOf(all[all.length - 1]) + sizeOf(all[all.length - 1]);
      const at = Math.min(end - size, Math.max(first, inContent() - grab));
      // a neighbour gives way when the leading edge of the dragged tab passes its middle
      to = from;
      all.forEach((el, j) => {
        const middle = startOf(el) + sizeOf(el) / 2;
        if (j > from && at + size > middle) to++;
        if (j < from && at < middle) to--;
      });
      all.forEach((el, j) => {
        const shift = j === from ? at - startOf(el) : j > from && j <= to ? -(size + gap) : j < from && j >= to ? size + gap : 0;
        el.classList.toggle('dragging', j === from);
        el.style.transform = shift ? `translate${x ? 'X' : 'Y'}(${shift}px)` : '';
      });
    };

    const tick = () => {
      const b = box();
      const lo = x ? b.left : b.top;
      const hi = x ? b.right : b.bottom;
      const near = pointer < lo + EDGE ? -(lo + EDGE - pointer) : pointer > hi - EDGE ? pointer - (hi - EDGE) : 0;
      if (near) {
        const step = Math.sign(near) * Math.ceil((Math.min(EDGE, Math.abs(near)) / EDGE) * SPEED);
        const was = x ? d.root.scrollLeft : d.root.scrollTop;
        if (x) d.root.scrollLeft += step;
        else d.root.scrollTop += step;
        if ((x ? d.root.scrollLeft : d.root.scrollTop) !== was) layout();
      }
      if (active) frame = requestAnimationFrame(tick);
    };

    const wheel = (w: WheelEvent) => {
      w.preventDefault();
      w.stopPropagation();
      const by = Math.abs(w.deltaX) > Math.abs(w.deltaY) ? w.deltaX : w.deltaY;
      if (x) d.root.scrollLeft += by;
      else d.root.scrollTop += by;
      layout();
    };

    const move = (m: PointerEvent) => {
      pointer = x ? m.clientX : m.clientY;
      if (!active) {
        if (Math.hypot(m.clientX - sx, m.clientY - sy) < START) return;
        const me = tabs().find((el) => el.dataset.tab === id);
        if (!me) return finish(false);
        active = true;
        grab = down - (x ? me.getBoundingClientRect().left : me.getBoundingClientRect().top);
        d.root.classList.add('sorting');
        document.body.classList.add('ordering');
        window.addEventListener('wheel', wheel, { capture: true, passive: false });
        try {
          d.root.setPointerCapture(m.pointerId);
        } catch {
          /* the pointer is gone already */
        }
        frame = requestAnimationFrame(tick);
      }
      // let go while we did not see it (a system window took the mouse): no move
      if (!(m.buttons & 1)) return finish(false);
      layout();
    };
    const up = () => finish(true);
    const cancel = () => finish(false);
    const key = (k: KeyboardEvent) => {
      if (k.key !== 'Escape' || !active) return;
      k.preventDefault();
      k.stopPropagation();
      finish(false);
    };

    let done = false;
    /** `released`: the button is up already. */
    function finish(apply: boolean, released = apply): void {
      if (done) return;
      done = true;
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      window.removeEventListener('blur', cancel);
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('wheel', wheel, true);
      refresh = () => {};
      if (!active) return;
      active = false;
      cancelAnimationFrame(frame);
      d.root.classList.remove('sorting');
      document.body.classList.remove('ordering');
      for (const el of tabs()) {
        el.classList.remove('dragging');
        el.style.transform = '';
      }
      // the click that ends a drag must not open a tab
      const stop = (c: Event) => (c.preventDefault(), c.stopPropagation());
      window.addEventListener('click', stop, true);
      const allow = () => setTimeout(() => window.removeEventListener('click', stop, true), 0);
      if (released) allow();
      else {
        // cancelled with the button still down: its release must not click either (a new press ends the watch)
        window.addEventListener('pointerup', allow, { capture: true, once: true });
        window.addEventListener('pointerdown', () => window.removeEventListener('click', stop, true), { capture: true, once: true });
      }
      if (apply && to >= 0) d.move(id, to);
    }

    refresh = () => {
      if (active) layout();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
    window.addEventListener('blur', cancel);
    window.addEventListener('keydown', key, true);
  });

  return { refresh: () => refresh() };
}
