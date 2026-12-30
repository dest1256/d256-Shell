// A table of the task manager: only the rows on screen are in the document, rows are kept and only what changed in
// them is rewritten. Names of processes are chosen by others: everything goes in as text.
import { h, setText } from './dom';
import { pref } from './util';

export const ROW = 24;

/** The widths the user has dragged: by table, then by column. */
function saved(): Record<string, Record<string, number>> {
  try {
    return JSON.parse(pref.get('taskcols') ?? '{}') as Record<string, Record<string, number>>;
  } catch {
    return {};
  }
}

export interface Col<T> {
  id: string;
  title: string;
  /** The width by default; the user may drag another one. */
  w: number;
  num?: boolean;
  /** For sorting. */
  v: (p: T) => number | string;
  text: (p: T) => string;
  tip?: (p: T) => string;
  /** 0..1: how strongly the cell is tinted. */
  heat?: (p: T) => number;
  /** Before the text (an icon) and after it (a mark). */
  before?: (p: T) => Node | null;
  after?: (p: T) => Node | null;
  /** The large figure over the title. */
  total?: string;
}

export interface GridRow<T> {
  key: string;
  p?: T;
  /** A title row instead of the cells. */
  group?: string;
  /** Position in a tree. */
  depth?: number;
  expandable?: boolean;
  open?: boolean;
  cls?: string;
}

export interface GridOptions<T> {
  select: (r: GridRow<T>) => void;
  toggle?: (r: GridRow<T>) => void;
  /** A double click on a row. */
  open?: (r: GridRow<T>) => void;
  menu?: (r: GridRow<T>, x: number, y: number) => void;
  head?: (x: number, y: number) => void;
  sort?: (col: string) => void;
  reorder?: (from: string, to: string) => void;
}

export class Grid<T> {
  readonly el: HTMLElement;
  private head = h('div', { class: 'tk-gh' });
  private body = h('div', { class: 'tk-gb' });
  private els = new Map<string, { el: HTMLElement; sig: string }>();
  private index = new Map<string, number>();
  private cols: Col<T>[] = [];
  rows: GridRow<T>[] = [];
  private sel = '';
  private headSig = '';
  /** The pointer is over the list: the order is held, so that rows do not move away from under it. */
  hover = false;
  /** Places of the rows while the order is held. */
  rank = new Map<string, number>();
  /** The row at the top stays at the top when rows come and go above it. */
  anchored = false;
  /** The column that takes the free width instead of the description or the last word column. */
  fillColumn = '';

  private widths: Record<string, number>;

  /** `store`: what the widths are remembered under, when several tables share a test id. */
  constructor(
    private o: GridOptions<T>,
    testid: string,
    private store = testid,
  ) {
    this.widths = saved()[store] ?? {};
    this.el = h('div', { class: 'tk-grid', tabindex: '0', role: 'grid', 'data-testid': testid }, this.head, this.body);
    this.el.addEventListener('scroll', () => this.paint());
    this.el.addEventListener('pointerenter', () => (this.hover = true));
    this.el.addEventListener('pointerleave', () => (this.hover = false));
    this.body.addEventListener('mousedown', (e) => {
      const r = this.rowOf(e);
      if (!r || e.button) return;
      if ((e.target as Element).classList.contains('tk-tw') && r.expandable) return this.o.toggle?.(r);
      if (r.p) this.o.select(r);
      else if (r.group) this.o.toggle?.(r);
    });
    this.body.addEventListener('dblclick', (e) => {
      const r = this.rowOf(e);
      if (r?.p && !(e.target as Element).classList.contains('tk-tw')) this.o.open?.(r);
    });
    this.body.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      const r = this.rowOf(e);
      if (!r?.p) return;
      this.o.select(r);
      this.o.menu?.(r, e.clientX, e.clientY);
    });
    this.head.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      this.o.head?.(e.clientX, e.clientY);
    });
    this.head.addEventListener('pointerdown', (e) => this.drag(e));
    // a double click on the edge of a heading: the width by default again
    this.head.addEventListener('dblclick', (e) => {
      const col = this.edge(e);
      if (!col) return;
      delete this.widths[col];
      this.keep();
      this.layout();
    });
    // a text that does not fit is told whole
    this.el.addEventListener('pointerover', (e) => {
      const cell = (e.target as Element).closest<HTMLElement>('.tk-gc, .tk-gh > div');
      if (!cell) return;
      const cut = cell.scrollWidth > cell.clientWidth;
      if (cell.parentElement === this.head) cell.title = cut ? (cell.textContent ?? '') : '';
      else if (cut) cell.dataset.cut = '1';
      else delete cell.dataset.cut;
      const col = this.cols.find((c) => c.id === cell.dataset.col);
      const r = this.rowOf(e);
      if (col && !col.tip && r?.p) cell.title = cut ? col.text(r.p) : '';
    });
  }

  /** The column whose edge the pointer is on. */
  private edge(e: Event): string | undefined {
    const t = e.target as Element;
    return t.classList.contains('tk-rs') ? t.parentElement?.dataset.col : undefined;
  }

  private keep(): void {
    const all = saved();
    all[this.store] = this.widths;
    pref.set('taskcols', JSON.stringify(all));
  }

  /** The widths of the columns. The room left goes to "Description", or else to the last column of text; a column the
   * user has sized keeps its width. */
  private layout(): void {
    const narrow = this.el.clientWidth > 0 && this.el.clientWidth < 760;
    const free = (c: Col<T>) => this.widths[c.id] === undefined;
    const text = this.cols.filter((c) => !c.num);
    const fill = this.fillColumn ? text.find((c) => c.id === this.fillColumn && free(c)) : (text.find((c) => c.id === 'desc' && free(c)) ?? text.reverse().find(free));
    const width = (c: Col<T>) => this.widths[c.id] ?? (narrow && c.id === 'name' ? Math.min(c.w, 190) : c.w);
    this.el.style.setProperty('--cols', this.cols.map((c) => (c === fill ? `minmax(${width(c)}px,1fr)` : `${width(c)}px`)).join(' '));
    this.el.style.setProperty('--min', `${this.cols.reduce((a, c) => a + width(c), 0)}px`);
  }

  private resize(e: PointerEvent, col: string): void {
    e.preventDefault();
    const from = e.clientX;
    const width = (e.target as Element).parentElement!.getBoundingClientRect().width;
    const move = (ev: PointerEvent) => {
      if (Math.abs(ev.clientX - from) < 2 && this.widths[col] === undefined) return;
      this.widths[col] = Math.round(Math.max(40, Math.min(1200, width + ev.clientX - from)));
      this.layout();
    };
    const up = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', up);
      this.keep();
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', up);
  }

  private rowOf(e: Event): GridRow<T> | undefined {
    const key = (e.target as Element).closest<HTMLElement>('.tk-gr')?.dataset.key;
    return key === undefined ? undefined : this.rows[this.index.get(key)!];
  }

  /** A click on a heading sorts, a drag moves the column. */
  private drag(e: PointerEvent): void {
    const edge = this.edge(e);
    if (edge) {
      if (!e.button) this.resize(e, edge);
      return;
    }
    const from = (e.target as Element).closest<HTMLElement>('[data-col]')?.dataset.col;
    if (!from || e.button) return;
    const x = e.clientX;
    let to: string | undefined;
    let moved = false;
    const move = (ev: PointerEvent) => {
      moved ||= Math.abs(ev.clientX - x) > 6;
      if (!moved || !this.o.reorder) return;
      to = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>('[data-col]')?.dataset.col;
      for (const d of this.head.children) d.classList.toggle('drop', (d as HTMLElement).dataset.col === to && to !== from);
    };
    const up = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', up);
      if (!moved) this.o.sort?.(from);
      else if (to && to !== from) this.o.reorder?.(from, to);
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', up);
  }

  /** The row of `key` is brought into view. */
  reveal(key: string): boolean {
    const i = this.index.get(key);
    if (i === undefined) return false;
    const top = i * ROW;
    const height = this.el.clientHeight - this.head.offsetHeight;
    if (top < this.el.scrollTop || top + ROW > this.el.scrollTop + height) this.el.scrollTop = Math.max(0, top - 3 * ROW);
    this.paint();
    return true;
  }

  set(cols: Col<T>[], rows: GridRow<T>[], sel: string, sort?: [string, number]): void {
    const top = Math.floor(this.el.scrollTop / ROW);
    const anchor = this.anchored && this.el.scrollTop > 0 ? this.rows[top]?.key : undefined;
    const off = this.el.scrollTop % ROW;
    this.cols = cols;
    this.rows = rows;
    this.sel = sel;
    this.index = new Map(rows.map((r, i) => [r.key, i]));
    this.rank = new Map(rows.map((r, i) => [r.key, i]));
    this.layout();
    const sig = JSON.stringify([cols.map((c) => [c.id, c.title, c.total]), sort]);
    if (sig !== this.headSig) {
      this.headSig = sig;
      this.head.replaceChildren(
        ...cols.map((c) => h('div', { 'data-col': c.id, 'data-testid': `tk-col-${c.id}`, class: c.num ? 'n' : '' }, c.total !== undefined ? h('big', {}, c.total) : null, c.title + (sort?.[0] === c.id ? (sort[1] > 0 ? ' ▲' : ' ▼') : ''), h('i', { class: 'tk-rs', 'data-testid': `tk-rs-${c.id}` }))),
      );
    }
    this.body.style.height = `${rows.length * ROW}px`;
    if (anchor !== undefined && this.index.has(anchor)) this.el.scrollTop = this.index.get(anchor)! * ROW + off;
    this.paint();
  }

  paint(): void {
    const from = Math.max(0, Math.floor(this.el.scrollTop / ROW) - 6);
    const to = Math.min(this.rows.length, from + Math.ceil((this.el.clientHeight || 900) / ROW) + 14);
    const keep = new Set<string>();
    for (let i = from; i < to; i++) {
      const r = this.rows[i];
      keep.add(r.key);
      let row = this.els.get(r.key);
      if (!row) {
        row = { el: h('div', { class: 'tk-gr', role: 'row', 'data-key': r.key }), sig: '' };
        this.els.set(r.key, row);
        this.body.append(row.el);
      }
      const cls = `tk-gr ${r.cls ?? ''}${r.key === this.sel ? ' sel' : ''}`;
      if (row.el.className !== cls) row.el.className = cls;
      row.el.style.top = `${i * ROW}px`;
      this.fill(row, r);
    }
    for (const [key, row] of this.els)
      if (!keep.has(key)) {
        row.el.remove();
        this.els.delete(key);
      }
  }

  private fill(row: { el: HTMLElement; sig: string }, r: GridRow<T>): void {
    const p = r.p;
    // what decides which nodes there are; the texts and tints are then written into them
    const shape = r.group !== undefined ? `g ${r.open}` : `${this.cols.map((c) => c.id).join()}|${r.depth}|${r.expandable}|${r.open}|${p && this.cols.map((c) => `${c.before?.(p)?.textContent ?? ''}${c.after?.(p)?.textContent ?? ''}`).join()}`;
    if (shape !== row.sig) {
      row.sig = shape;
      const tw = (open: boolean | undefined, can: boolean | undefined) => h('span', { class: 'tk-tw' }, can ? (open ? '▾' : '▸') : '');
      if (r.group !== undefined) row.el.replaceChildren(h('div', { class: 'tk-gc', style: 'grid-column:1/-1' }, tw(r.open, true), h('span', { class: 'tk-text' })));
      else
        row.el.replaceChildren(
          ...this.cols.map((c, n) => {
            const indent = n === 0 && r.depth !== undefined ? h('span', { class: 'tk-indent', style: `width:${r.depth * 16}px` }) : null;
            return h('div', { class: 'tk-gc' + (c.num ? ' n' : ''), role: 'gridcell', 'data-col': c.id }, indent, indent ? tw(r.open, r.expandable) : null, p ? (c.before?.(p) ?? null) : null, h('span', { class: 'tk-text' }), p ? (c.after?.(p) ?? null) : null);
          }),
        );
    }
    if (r.group !== undefined) return setText(row.el.firstElementChild!.lastElementChild!, r.group);
    if (!p) return;
    this.cols.forEach((c, n) => {
      const cell = row.el.children[n] as HTMLElement;
      setText(cell.querySelector('.tk-text')!, c.text(p));
      const tip = c.tip ? c.tip(p) : cell.dataset.cut ? c.text(p) : '';
      if (cell.title !== tip) cell.title = tip;
      const heat = c.heat ? `rgba(255,170,40,${Math.min(0.72, c.heat(p)).toFixed(2)})` : '';
      if (cell.dataset.heat !== heat) cell.style.background = cell.dataset.heat = heat;
    });
  }
}
