// The bar under a terminal: the items the user ticked, in their order, each in the form they chose; what does not fit
// goes behind "…". A click on the bar opens the "Monitor" tab, the gear opens the settings of the bar.
import type { Card } from './api';
import { clear, h, modal, patch, type Painted } from './dom';
import { icon } from './icons';
import { locale, t } from './i18n';
import { COLORS, drawChart, fmtBytes, fmtRate, fmtUptime, level, type MonitorSource, type Part, type Point, type Sample, type Series } from './monitor';
import { whyText } from './winsource';
import { countedText } from './nets';
import { getSettings, onSettings, updateSettings } from './settings';
import { freeText, mountsOf, ofText, percentFull, stateText } from './space';

type View = 'num' | 'graph' | 'pct' | 'free' | 'used' | 'bar';
/** What is kept in the settings; the entry `@order` says that the user arranged the items. */
interface Saved {
  id: string;
  on?: boolean;
  view?: View;
}
interface Item {
  id: string;
  name: string;
  on: boolean;
  view: View;
  views: View[];
  /** Disks only: the figures and how full they are. */
  disk?: { card: Card; mount: string; size: { total?: number; used?: number; free?: number } };
}

const ORDER = '@order';
const VIEW_NAMES: Record<View, () => string> = { num: () => t('Number'), graph: () => t('Number and graph'), pct: () => t('Percent'), free: () => t('Free space'), used: () => t('Used of total'), bar: () => t('Bar and percent') };
const SPARK: View[] = ['num', 'graph'];
const DISK_VIEWS: View[] = ['pct', 'free', 'used', 'bar'];

const saved = (): Saved[] => (getSettings().monitor_bar ?? []) as unknown as Saved[];

/** The disks of the bar: one for every card, and boot and recovery partitions on their own (off until asked for). */
function diskItems(cards: Card[]): Item[] {
  const out: Item[] = [];
  const add = (card: Card, id: string, mount: string, name: string, on: boolean, size: Item['disk'] extends infer _ ? { total?: number; used?: number; free?: number } : never) =>
    out.push({ id: `disk:${id}`, name: `${card.id} · ${name}`, on, view: 'bar', views: DISK_VIEWS, disk: { card, mount, size } });
  for (const c of cards) {
    const main = c.parts.filter((p) => !p.role);
    if (c.type === 'zfs') {
      main.forEach((p, i) => add(c, p.mount, p.mount, p.mount, i === 0, p));
    } else if (main.length) {
      const first = main.find((p) => p.mount === '/') ?? main[0];
      add(c, first.mount, first.mount, mountsOf(c), true, c);
    } else if (!c.parts.length) {
      add(c, `dev:${c.id}`, c.id, stateText(c) ?? '', false, c);
    }
    for (const p of c.parts.filter((x) => x.role)) add(c, p.mount, p.mount, p.mount, false, p);
  }
  return out;
}

/** Everything this computer can show, in the default order, with the default ticks. */
function available(s: Sample, cards: Card[], server: boolean): Item[] {
  const item = (id: string, name: string, on: boolean, view: View, views: View[] = SPARK): Item => ({ id, name, on, view, views });
  const g = s.gpus?.[0];
  // the video card of a server is off until it is ticked (its figures cost a running nvidia-smi), and has its own
  // ticks: the ones saved for this computer do not switch it on
  const theirs = server && (!!g || !!s.gpu_cards);
  return [
    item('cpu', 'CPU', true, 'graph'),
    item('mem', 'RAM', true, 'graph'),
    ...(s.mem && s.mem.swap_total > 0 ? [item('swap', t('Swap'), true, 'num')] : []),
    ...(s.load ? [item('load', t('Load'), true, 'num')] : []),
    ...(s.cpu_temp != null ? [item('cputemp', t('CPU temp.'), true, 'num')] : []),
    ...diskItems(cards),
    item('net', t('Network'), true, 'graph'),
    ...(g && !server ? [item('gpu3d', t('GPU 3D'), true, 'graph'), item('cuda', 'CUDA', true, 'num')] : []),
    ...(g && !server && g.vram_used !== null ? [item('vram', t('VRAM'), true, 'graph')] : []),
    ...(g && !server && (g.temp !== null || g.power !== null) ? [item('gputemp', t('GPU'), true, 'num')] : []),
    ...(theirs ? [item('server.gpu3d', 'GPU', false, 'graph'), item('server.vram', t('VRAM'), false, 'graph'), item('server.gputemp', t('Temperature'), false, 'num')] : []),
    item('uptime', t('Uptime'), true, 'num', ['num']),
  ];
}

/** Put the entries of `extra` into `base`, each after the one that precedes it in `order`. */
function weave<T extends { id: string }>(base: T[], extra: T[], order: { id: string }[]): T[] {
  const out = [...base];
  for (const x of extra) {
    const before = order.slice(0, order.findIndex((o) => o.id === x.id)).reverse();
    const at = before.map((o) => out.findIndex((y) => y.id === o.id)).find((i) => i >= 0);
    out.splice(at === undefined ? out.length : at + 1, 0, x);
  }
  return out;
}

/** The items with the choices of the user. Unless they arranged them, the fullest disks come first. */
function arrange(all: Item[], store: Saved[]): Item[] {
  const by = new Map(store.map((x) => [x.id, x]));
  const items = all.map((x) => {
    const s = by.get(x.id);
    return { ...x, on: s?.on ?? x.on, view: s?.view && x.views.includes(s.view) ? s.view : x.view };
  });
  if (!by.has(ORDER)) {
    const disks = items.filter((x) => x.disk).sort((a, b) => (percentFull(b.disk!.size) ?? -1) - (percentFull(a.disk!.size) ?? -1));
    let n = 0;
    return items.map((x) => (x.disk ? disks[n++] : x));
  }
  const kept = store.flatMap((s) => items.filter((x) => x.id === s.id));
  return weave(kept, items.filter((x) => !by.has(x.id)), items);
}

/** Keep the choices; what this computer does not have now (a disk of another server) stays as it was. */
function save(items: Item[], custom: boolean): void {
  const store = saved().filter((x) => x.id !== ORDER);
  const here = new Set(items.map((x) => x.id));
  const list: Saved[] = weave<Saved>(items.map(({ id, on, view }) => ({ id, on, view })), store.filter((x) => !here.has(x.id)), store);
  if (custom) list.push({ id: ORDER });
  void updateSettings({ monitor_bar: list as unknown as Record<string, unknown>[] });
}

/** What a server has to read for the ticked items. */
export function barParts(): Part[] {
  const off = new Set(saved().filter((x) => x.on === false).map((x) => x.id));
  const added = saved().some((x) => x.id.startsWith('server.') && x.on === true);
  const parts: [string[], Part][] = [
    [['cpu'], 'cpu'],
    [['mem', 'swap'], 'mem'],
    [['load'], 'load'],
    [['uptime'], 'uptime'],
    [['net'], 'net'],
  ];
  // the disks are always asked: which of them there are is not known before
  return [...parts.filter(([ids]) => ids.some((i) => !off.has(i))).map(([, p]) => p), ...(added ? ['gpu' as const] : []), 'space'];
}

export class MonitorBar {
  readonly el: HTMLElement;
  private nums = h('div', { class: 'mon-nums', 'data-testid': 'mon-nums' });
  private more = h('button', { class: 'mon-more', type: 'button', 'data-testid': 'mon-more', onclick: (e) => (e.stopPropagation(), void this.configure()) }, '…');
  private gear = h('button', { class: 'mon-col-btn', type: 'button', title: t('Configure the bar'), 'aria-label': t('Configure the bar'), 'data-testid': 'mon-bar-gear', onclick: (e) => (e.stopPropagation(), void this.configure()) }, icon('settings', 13));
  private off: (() => void)[];
  private raf = 0;

  constructor(
    private src: MonitorSource,
    onOpen: () => void,
    private unavailable?: string,
    /** When given, the bar has a button that folds / unfolds the monitor column next to the terminal. */
    onColumn?: () => void,
  ) {
    const column = onColumn
      ? h('button', { class: 'mon-col-btn', type: 'button', title: t('Monitor column on the right'), 'aria-label': t('Monitor column on the right'), 'data-testid': 'mon-col-toggle', onclick: (e) => (e.stopPropagation(), onColumn()) }, icon('sidebar', 13))
      : null;
    this.el = h(
      'div',
      { class: 'mon-bar', role: 'button', tabindex: '0', title: t('Click to open the detailed monitor'), 'data-testid': 'monitor-bar', onclick: onOpen, onkeydown: (e) => (e.target === this.el && (e as KeyboardEvent).key === 'Enter' ? onOpen() : undefined) },
      this.nums,
      this.more,
      this.gear,
      column,
    );
    this.off = [src.subscribe(() => this.schedule()), onSettings(() => this.schedule())];
    this.render();
    new ResizeObserver(() => this.schedule()).observe(this.el);
  }

  dispose(): void {
    this.off.forEach((f) => f());
  }

  setUnavailable(msg?: string): void {
    this.unavailable = msg;
    this.schedule();
  }

  setVisible(v: boolean): void {
    this.el.style.display = v ? '' : 'none';
  }

  private schedule(): void {
    if (this.raf) return;
    this.raf = requestAnimationFrame(() => {
      this.raf = 0;
      this.render();
    });
  }

  private items(): Item[] {
    const s = this.src.last;
    return s ? arrange(available(s, this.src.space.cards ?? [], !this.src.local), saved()) : [];
  }

  private render(): void {
    this.more.hidden = true;
    const s = this.src.last;
    const off = this.unavailable || (!s && this.src.error);
    this.gear.hidden = !!off || !s;
    if (off) {
      patch(this.nums, [h('span', { class: 'mon-off', 'data-testid': 'mon-off' }, this.unavailable ?? this.src.error ?? '')]);
      return;
    }
    if (!s) {
      patch(this.nums, [h('span', { class: 'mon-off' }, t('Collecting data…'))]);
      return;
    }
    const p = this.src.history[this.src.history.length - 1];
    const out: HTMLElement[] = [];
    for (const it of this.items()) {
      if (!it.on) continue;
      const el = it.disk ? this.diskItem(it) : this.item(it, s, p);
      if (el) out.push(el);
    }
    patch(this.nums, out);
    this.fit();
    this.nums.querySelectorAll<Painted>('canvas').forEach((c) => c.paint?.());
  }

  /** What does not fit is hidden from the end and counted in the title of "…". */
  private fit(): void {
    const items = [...this.nums.children] as HTMLElement[];
    const hidden: string[] = [];
    const cut = () => {
      for (let i = items.length - 1; i >= 0 && items[i].getBoundingClientRect().right > this.nums.getBoundingClientRect().right + 0.5; i--) {
        if (items[i].style.display === 'none') continue;
        hidden.unshift(items[i].textContent ?? '');
        items[i].style.display = 'none';
      }
    };
    cut();
    if (!hidden.length) return;
    this.more.hidden = false;
    cut(); // the button itself takes room
    this.more.title = t('More: {0} (does not fit)', String(hidden.length)) + '\n' + hidden.join('\n');
  }

  private span(label: string, value: string, extra: HTMLElement | null, cls: string, testid: string, title = ''): HTMLElement {
    return h('span', { class: 'mon-item ' + cls, 'data-testid': testid, title: title || undefined }, h('span', { class: 'mon-l' }, label), extra, h('span', { class: 'mon-v' }, value));
  }

  private diskItem(it: Item): HTMLElement {
    const { card, mount, size } = it.disk!;
    const pct = percentFull(size);
    const label = pct === null ? card.id : mount;
    const value =
      pct === null ? (stateText(card) ?? t('No answer')) : it.view === 'free' ? freeText(size) : it.view === 'used' ? ofText(size) : `${pct}%`;
    const mini = pct !== null && it.view === 'bar' ? h('span', { class: 'mon-mini' }, h('i', { style: `width:${pct}%` })) : null;
    const el = this.span(label, value, mini, pct === null ? '' : level(pct, 80, 95), 'mon-disk', pct === null ? card.model : `${card.id} ${card.kind} · ${mountsOf(card)} · ${ofText(size)}`);
    el.dataset.id = it.id;
    return el;
  }

  private item(it: Item, s: Sample, p: Point | undefined): HTMLElement | null {
    const hist = this.src.history;
    const spark = (series: Series[], opts: { max?: number; min?: number }) => {
      if (it.view !== 'graph') return null;
      const canvas = h('canvas', { class: 'mon-spark' }) as Painted;
      canvas.paint = function (this: Painted) {
        drawChart(this, series, opts);
      };
      return canvas;
    };
    const pct = (v: number | null | undefined) => (v === undefined ? '…' : v === null ? t('No data') : `${Math.round(v)}%`);
    const line = (color: string, f: (x: Point) => number | null): Series[] => [{ data: hist.map(f), color, fill: true }];
    const g = s.gpus?.[0];
    const gp = p?.gpus[0];
    // the items of a server's video card are shown like those of this computer
    const kind = it.id.replace('server.', '');
    const make = (value: string, extra: HTMLElement | null, cls = '', tip = '') => this.span(it.name, value, extra, cls, `mon-${kind}`, tip);
    switch (kind) {
      case 'cpu':
        return make(pct(p?.cpu), spark(line(COLORS.cpu, (x) => x.cpu), { max: 100 }), level(p?.cpu ?? null), whyText(s.why?.cpu));
      case 'mem': {
        const m = s.mem;
        const used = m ? m.total - m.available : 0;
        const share = p?.mem ?? (m && m.total ? (used / m.total) * 100 : null);
        return make(share === null || !m ? '—' : `${Math.round(share)}% · ${t('{0} of {1}', fmtBytes(used), fmtBytes(m.total))}`, spark(line(COLORS.mem, (x) => x.mem), { max: 100 }), level(share));
      }
      case 'swap':
        return s.mem?.swap_total ? make(pct(p?.swap ?? ((s.mem.swap_total - s.mem.swap_free) / s.mem.swap_total) * 100), spark(line(COLORS.swap, (x) => x.swap), { max: 100 }), level(p?.swap ?? null)) : null;
      case 'load':
        return s.load ? make(s.load.l1.toLocaleString(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 }), spark(line(COLORS.cpu, (x) => x.load), { min: 1 })) : null;
      case 'cputemp':
        return s.cpu_temp != null ? make(`${Math.round(s.cpu_temp)} °C`, spark(line(COLORS.temp, (x) => x.cpuTemp), { max: 100 }), level(s.cpu_temp, 70, 85)) : null;
      case 'gpu3d':
        return make(pct(gp?.d3), spark([...line(COLORS.gpu3d, (x) => x.gpus[0]?.d3 ?? null), { data: hist.map((x) => x.gpus[0]?.compute ?? null), color: COLORS.cuda }], { max: 100 }), level(gp?.d3 ?? null), whyText(s.why?.gpu));
      case 'cuda':
        return gp?.compute != null ? make(pct(gp.compute), spark(line(COLORS.cuda, (x) => x.gpus[0]?.compute ?? null), { max: 100 }), level(gp.compute)) : null;
      case 'vram':
        if (g && g.vram_used === null && s.why?.gpu) return make(t('No data'), null, '', whyText(s.why.gpu));
        return g && g.vram_used !== null ? make(g.vram_total ? `${fmtBytes(g.vram_used)} / ${fmtBytes(g.vram_total)}` : fmtBytes(g.vram_used), spark(line(COLORS.vram, (x) => x.gpus[0]?.vram ?? null), { max: 100 }), level(gp?.vram ?? null)) : null;
      case 'gputemp':
        if (g && g.temp === null && g.power === null && s.why?.gpu) return make(t('No data'), null, '', whyText(s.why.gpu));
        return g ? make([g.temp !== null ? `${Math.round(g.temp)} °C` : '', g.power !== null ? `${Math.round(g.power)} W` : ''].filter(Boolean).join(' · '), spark(line(COLORS.temp, (x) => x.gpus[0]?.temp ?? null), { max: 100 }), level(g.temp, 75, 88)) : null;
      case 'net':
        return make(s.why?.net ? t('No data') : p ? `↓ ${fmtRate(p.rx)}  ↑ ${fmtRate(p.tx)}` : '…', spark([{ data: hist.map((x) => x.rx), color: COLORS.rx }, { data: hist.map((x) => x.tx), color: COLORS.tx }], { min: 10 * 1024 }), '', whyText(s.why?.net) || countedText(s));
      default:
        return make(fmtUptime(s.uptime), null);
    }
  }

  private async configure(): Promise<void> {
    await modal<void>((close) => {
      const list = h('div', { class: 'cfg-list', 'data-testid': 'bar-list' });
      let dragged = '';
      /** The list shows the choice at once; the settings answer a moment later. */
      let items = this.items();
      let custom = saved().some((x) => x.id === ORDER);
      const commit = () => {
        save(items, custom);
        draw();
      };
      const move = (id: string, onto: string, after: boolean) => {
        if (id === onto) return;
        const moved = items.find((x) => x.id === id);
        if (!moved) return;
        items = items.filter((x) => x.id !== id);
        items.splice(items.findIndex((x) => x.id === onto) + (after ? 1 : 0), 0, moved);
        custom = true;
        commit();
      };
      const after = (id: string, onto: string) => items.findIndex((x) => x.id === id) < items.findIndex((x) => x.id === onto);
      const draw = () => {
        const top = list.scrollTop;
        clear(list);
        for (const it of items) {
          const box = h('input', { type: 'checkbox', 'aria-label': it.name }) as HTMLInputElement;
          box.checked = it.on;
          box.addEventListener('change', () => ((it.on = box.checked), commit()));
          const sel = h('select', { 'aria-label': it.name }, ...it.views.map((v) => h('option', { value: v }, VIEW_NAMES[v]()))) as HTMLSelectElement;
          sel.value = it.view;
          sel.addEventListener('change', () => ((it.view = sel.value as View), commit()));
          const row = h('div', { class: 'cfg-row' + (it.on ? '' : ' off'), draggable: 'true', tabindex: '0', 'data-testid': 'bar-row', 'data-id': it.id }, h('span', { class: 'cfg-grip' }, '⠿'), box, h('span', { class: 'cfg-n', title: it.name }, it.name), sel);
          row.addEventListener('dragstart', (e) => {
            dragged = it.id;
            row.classList.add('drag');
            (e as DragEvent).dataTransfer!.setData('text/plain', it.id);
          });
          row.addEventListener('dragover', (e) => {
            if (!dragged) return;
            e.preventDefault();
            list.querySelectorAll('.over').forEach((x) => x.classList.remove('over'));
            row.classList.add('over');
          });
          row.addEventListener('drop', (e) => {
            e.preventDefault();
            const id = dragged;
            dragged = '';
            move(id, it.id, after(id, it.id));
          });
          row.addEventListener('dragend', () => ((dragged = ''), list.querySelectorAll('.over, .drag').forEach((x) => x.classList.remove('over', 'drag'))));
          row.addEventListener('keydown', (e) => {
            const k = e as KeyboardEvent;
            if (!k.altKey || (k.key !== 'ArrowUp' && k.key !== 'ArrowDown')) return;
            e.preventDefault();
            const other = items[items.findIndex((x) => x.id === it.id) + (k.key === 'ArrowUp' ? -1 : 1)];
            if (!other) return;
            move(it.id, other.id, k.key === 'ArrowDown');
            list.querySelector<HTMLElement>(`[data-id="${CSS.escape(it.id)}"]`)?.focus();
          });
          list.append(row);
        }
        list.scrollTop = top;
      };
      draw();
      const reset = () => {
        items = this.src.last ? arrange(available(this.src.last, this.src.space.cards ?? [], !this.src.local), []) : [];
        custom = false;
        void updateSettings({ monitor_bar: [] });
        draw();
      };
      return h(
        'div',
        { class: 'bar-cfg', 'data-testid': 'bar-config' },
        h('h3', {}, t('Bottom bar')),
        h('div', { class: 'muted cfg-hint' }, t('Drag to reorder (or Alt+↑ / Alt+↓). Tick what to show.')),
        list,
        h('div', { class: 'cfg-foot' }, h('button', { type: 'button', 'data-testid': 'bar-reset', onclick: reset }, t('Reset')), h('button', { type: 'button', class: 'primary', 'data-testid': 'bar-done', onclick: () => close() }, t('Done'))),
      );
    });
  }
}
