// The monitor column to the right of a terminal: the indicators the user ticked, one below the other, for the target the
// user chose (this computer or any connected server). Both choices are remembered in settings.json.
import { clear, h, patch, setText } from './dom';
import { t } from './i18n';
import { icon } from './icons';
import { COLORS, drawChart, fmtBytes, fmtRate, GpuSample, LOCAL_TARGET, monitors, MonitorSource, Part, Point, Sample, Series, windowOf } from './monitor';
import { countersDown, whyText } from './winsource';
import { countedText, NetStore } from './nets';
import { attachReorder, Grouping, keepFocus, mergeOrder, moveKeys } from './reorder';
import { getSettings, onSettings, updateOrder, updateSettings } from './settings';
import { renderSpace, SpaceHistory } from './space';
import { diskTitle, fmt1, fmtGhz, fmtPct } from './taskmgr';

/** Every indicator, in the default order (that of 1.10.0, the disk space before the disks): processor, memory, video
 * cards, disks, network, the rest. The user can drag them into another one. */
const ORDER = ['cpu', 'mem', 'gpu3d', 'cuda', 'vram', 'gputemp', 'cputemp', 'space', 'disk', 'net', 'procs'] as const;
type Ind = (typeof ORDER)[number];

const DEFAULTS: Record<'local' | 'server', Ind[]> = {
  local: ['cpu', 'mem', 'gpu3d', 'cuda', 'vram'],
  server: ['cpu', 'mem', 'net'],
};

/** The indicators of a video card: each card is ticked on its own (`kind:id`); the plain `kind` (the defaults, and the
 * settings of older versions) means the first card, which is the real one: the others are often idle or virtual adapters. */
const GPU_KINDS: readonly Ind[] = ['gpu3d', 'cuda', 'vram', 'gputemp'];
const isGpu = (k: Ind): boolean => GPU_KINDS.includes(k);
const gpuOn = (set: Set<string>, kind: Ind, g: GpuSample, first: GpuSample | undefined): boolean => set.has(`${kind}:${g.id}`) || (set.has(kind) && g === first);
/** Can this card give this indicator at all? */
const gpuHas = (k: Ind, g: GpuSample): boolean => (k === 'cuda' ? Object.keys(g.engines).length > 0 : k === 'vram' ? g.vram_used !== null : k === 'gputemp' ? g.temp !== null || g.power !== null : true);
/** The keys of a ticked set in a fixed order (by indicator, then by card). */
const sorted = (set: Set<string>): string[] => [...set].sort((a, b) => ORDER.indexOf(a.split(':')[0] as Ind) - ORDER.indexOf(b.split(':')[0] as Ind) || a.localeCompare(b));

/** A disk in the order: Windows names it by number and letters, and the letters come and go. */
const diskKey = (name: string): string => `disk:${/^(\d+)( |$)/.exec(name)?.[1] ?? name}`;
const kindOf = (key: string): string => key.split(':')[0];
export const COLUMN_GROUPS: Grouping = {
  group: (key) => (isGpu(kindOf(key) as Ind) ? 'gpu' : kindOf(key)),
  unit: (key) => (isGpu(kindOf(key) as Ind) && key.includes(':') ? key.slice(key.indexOf(':') + 1) : null),
};

/** Everything that has a place in the order of this target, in the default order. */
function orderKeys(s: Sample | null, space: SpaceHistory | undefined): string[] {
  const have = available(s, space);
  const out: string[] = [];
  for (const k of ORDER) {
    if (!have.has(k)) continue;
    if (isGpu(k) && s?.gpus?.length) for (const g of s.gpus) { if (gpuHas(k, g)) out.push(`${k}:${g.id}`); }
    else if (k === 'disk' && s?.disks?.length) for (const d of s.disks) out.push(diskKey(d.name));
    else out.push(k);
  }
  return out;
}

const label = (k: Ind): string =>
  ({ cpu: 'CPU', mem: t('Memory'), gpu3d: t('GPU 3D'), cuda: 'CUDA (Compute)', vram: t('Video memory'), gputemp: t('GPU temperature'), cputemp: t('CPU temp.'), disk: t('Disks'), space: t('Disk space'), net: t('Network'), procs: t('Processes') })[k];

/** Which indicators this target can show (a server has no process list). */
function available(s: Sample | null, space: SpaceHistory | undefined): Set<Ind> {
  const out = new Set<Ind>(['cpu', 'mem', 'disk', 'net']);
  if (space?.cards !== null) out.add('space'); // not offered where the computer cannot say
  if (!s) return out;
  for (const k of GPU_KINDS) if (s.gpus?.some((g) => gpuHas(k, g))) out.add(k); // CUDA: only the Windows counters tell it
  // a server whose cards are not read yet: ticked, they are
  if (!s.gpus?.length && s.gpu_cards) for (const k of ['gpu3d', 'vram', 'gputemp'] as const) out.add(k);
  if (s.cpu_temp != null) out.add('cputemp');
  if (s.procs) out.add('procs');
  return out;
}

/** What is drawn for one indicator. */
interface Spec {
  id: string;
  /** Its key in the order, where it differs from `id`. */
  order?: string;
  title: string;
  value: string;
  color: string;
  series: Series[];
  max?: number;
  min?: number;
  rows?: string[][];
  /** Why there is no figure (shown as a tooltip). */
  tip?: string;
  /** The list of disks and their free space instead of a graph. */
  space?: SpaceHistory;
}

function specs(chosen: Set<string>, s: Sample, pts: Point[], space: SpaceHistory, nets: NetStore): Spec[] {
  const last = pts[pts.length - 1];
  const out: Spec[] = [];
  const multi = (s.gpus?.length ?? 0) > 1;
  for (const k of ORDER) {
    if (!isGpu(k) && !chosen.has(k)) continue;
    if (k === 'cpu') out.push({ id: 'cpu', title: 'CPU', tip: whyText(s.why?.cpu), value: `${fmtPct(last?.cpu)} ${fmtGhz(s.cpu_mhz)}`.trim(), color: COLORS.cpu, series: [{ data: pts.map((p) => p.cpu), color: COLORS.cpu, fill: true }], max: 100 });
    else if (k === 'mem') {
      const m = s.mem;
      out.push({ id: 'mem', title: t('Memory'), value: m ? `${fmt1((m.total - m.available) / 1073741824)}/${fmt1(m.total / 1073741824)} GB (${fmtPct(last?.mem ?? null)})` : '—', color: COLORS.mem, series: [{ data: pts.map((p) => p.mem), color: COLORS.mem, fill: true }], max: 100 });
    } else if (k === 'disk') {
      if (s.why?.disks) out.push({ id: 'disk', title: t('Disks'), tip: whyText(s.why.disks), value: t('No data'), color: '#5cc258', series: [] });
      (s.disks ?? []).forEach((d, i) => {
        const dp = last?.disks.find((x) => x.name === d.name);
        out.push({ id: `disk:${d.name}`, order: diskKey(d.name), title: diskTitle(d.name, i), value: fmtPct(dp?.util), color: '#5cc258', series: [{ data: pts.map((p) => p.disks.find((x) => x.name === d.name)?.util ?? null), color: '#5cc258', fill: true }], max: 100 });
      });
    } else if (k === 'space') {
      if (space.cards?.length) out.push({ id: 'space', title: t('Disk space'), value: '', color: '#5cc258', series: [], space });
    } else if (k === 'net') {
      out.push({
        id: 'net',
        title: t('Network'),
        tip: whyText(s.why?.net) || countedText(s, nets, last),
        value: s.why?.net ? t('No data') : last ? `↓ ${fmtRate(last.rx)}  ↑ ${fmtRate(last.tx)}` : '…',
        color: COLORS.rx,
        series: [
          { data: pts.map((p) => p.rx), color: COLORS.rx, fill: true },
          { data: pts.map((p) => p.tx), color: COLORS.tx },
        ],
        min: 10 * 1024,
      });
    } else if (k === 'cputemp') {
      if (s.cpu_temp != null) out.push({ id: 'cputemp', title: t('CPU temp.'), value: `${Math.round(s.cpu_temp)} °C`, color: COLORS.temp, series: [{ data: pts.map((p) => p.cpuTemp), color: COLORS.temp, fill: true }], max: 100 });
    } else if (k === 'procs') {
      if (s.procs) out.push({ id: 'procs', tip: whyText(s.why?.procs), title: t('Processes'), value: s.why?.procs ? t('No data') : '', color: '#94a3b8', series: [], rows: s.procs.slice(0, 5).map((p) => [p.name, fmtPct(p.cpu), p.gpu == null ? '—' : fmtPct(p.gpu), p.vram == null ? '—' : fmtBytes(p.vram)]) });
    } else {
      for (const g of s.gpus ?? []) {
        if (!gpuOn(chosen, k, g, s.gpus![0])) continue;
        const gp = last?.gpus.find((x) => x.id === g.id);
        const of = (f: (x: NonNullable<typeof gp>) => number | null) => pts.map((p) => { const q = p.gpus.find((x) => x.id === g.id); return q ? f(q) : null; });
        const name = (base: string) => (multi ? `${base} · ${g.name}` : base);
        if (k === 'gpu3d') out.push({ id: `gpu3d:${g.id}`, tip: whyText(s.why?.gpu), title: name(t('GPU 3D')), value: fmtPct(gp?.d3), color: COLORS.gpu3d, series: [{ data: of((x) => x.d3), color: COLORS.gpu3d, fill: true }], max: 100 });
        else if (k === 'cuda') {
          if (gp?.compute != null || pts.some((p) => p.gpus.find((x) => x.id === g.id)?.compute != null)) out.push({ id: `cuda:${g.id}`, title: name('CUDA (Compute)'), value: fmtPct(gp?.compute ?? null), color: COLORS.cuda, series: [{ data: of((x) => x.compute), color: COLORS.cuda, fill: true }], max: 100 });
        } else if (k === 'vram') {
          if (g.vram_used !== null) out.push({ id: `vram:${g.id}`, title: name(t('Video memory')), value: g.vram_total ? `${fmtBytes(g.vram_used)} / ${fmtBytes(g.vram_total)}` : fmtBytes(g.vram_used), color: COLORS.vram, series: [{ data: of((x) => x.vram), color: COLORS.vram, fill: true }], max: 100 });
        } else if (k === 'gputemp') {
          if (g.temp !== null || g.power !== null) out.push({ id: `gputemp:${g.id}`, title: name(t('GPU temperature')), value: [g.temp !== null ? `${Math.round(g.temp)} °C` : '', g.power !== null ? `${Math.round(g.power)} W` : ''].filter(Boolean).join(' · '), color: COLORS.temp, series: [{ data: of((x) => x.temp), color: COLORS.temp, fill: true }], max: 100 });
        }
      }
    }
  }
  return out;
}

interface Tile {
  el: HTMLElement;
  title: HTMLElement;
  value: HTMLElement;
  canvas: HTMLCanvasElement | null;
  table: HTMLElement | null;
  space: HTMLElement | null;
}

export class MonitorColumn {
  readonly el: HTMLElement;
  private sel = h('select', { 'data-testid': 'mon-col-target', title: t('What the column monitors') }) as HTMLSelectElement;
  private pop = h('div', { class: 'mc-pop hidden', 'data-testid': 'mon-col-popover' });
  private body = h('div', { class: 'mc-body', 'data-testid': 'mon-col-body' });
  private down = h('div', { class: 'error', 'data-testid': 'mon-col-counters-down' });
  private tiles = new Map<string, Tile>();
  private key = '';
  private watch: ReturnType<typeof monitors.watch> | null = null;
  private offSrc: (() => void) | null = null;
  private offs: (() => void)[] = [];
  private raf = 0;
  private lastPick = '';

  /** `own`: the target of the tab the column sits in; `active`: whether that tab is on screen. */
  constructor(
    private own: string,
    private active: () => boolean,
  ) {
    const pick = h('button', { class: 'mon-col-btn', type: 'button', title: t('Indicators on the monitor'), 'aria-label': t('Indicators on the monitor'), 'data-testid': 'mon-col-pick', onclick: () => this.togglePop() }, icon('settings', 13));
    this.el = h('div', { class: 'mon-colbox', 'data-testid': 'monitor-column' }, h('div', { class: 'mc-head' }, this.sel, pick), this.pop, this.down, this.body);
    this.sel.addEventListener('change', () => void updateSettings({ monitor_col_target: this.sel.value === this.own ? 'auto' : this.sel.value }));
    const away = (e: Event) => {
      if (!this.pop.classList.contains('hidden') && !this.pop.contains(e.target as Node) && !pick.contains(e.target as Node)) this.pop.classList.add('hidden');
    };
    document.addEventListener('pointerdown', away);
    this.offs.push(() => document.removeEventListener('pointerdown', away));
    const moving = (key: string, shift: boolean): string[] => {
      const all = this.order();
      if (key.startsWith('all:')) return all.filter((k) => COLUMN_GROUPS.group(k) === key.slice(4));
      if (!shift) return [key];
      const unit = COLUMN_GROUPS.unit(key);
      return all.filter((k) => (unit === null ? COLUMN_GROUPS.group(k) === COLUMN_GROUPS.group(key) : COLUMN_GROUPS.unit(k) === unit));
    };
    const move = (keys: string[], target: string, after: boolean) => {
      // a group header as the target: its first or last member
      let to = target;
      if (to.startsWith('all:')) {
        const members = this.order().filter((k) => COLUMN_GROUPS.group(k) === to.slice(4) && !keys.includes(k));
        if (!members.length) return;
        to = after ? members[members.length - 1] : members[0];
      }
      void updateOrder({ monitor_order: { ...getSettings().monitor_order, [this.key]: moveKeys(this.order(), keys, to, after) } });
    };
    // a group header stands just before its first member
    const place = (key: string): number => {
      const all = this.order();
      return key.startsWith('all:') ? all.findIndex((k) => COLUMN_GROUPS.group(k) === key.slice(4)) - 0.5 : all.indexOf(key);
    };
    attachReorder({ root: this.body, handle: '.mt-head', scroller: this.body, moving, move, place });
    attachReorder({ root: this.pop, scroller: this.pop, moving, move, place });
    this.offs.push(monitors.onTargets(() => this.sync()));
    this.offs.push(onSettings(() => this.sync()));
    this.sync();
  }

  dispose(): void {
    this.offSrc?.();
    this.watch?.release();
    this.offs.forEach((f) => f());
    cancelAnimationFrame(this.raf);
  }

  /** The target shown: the chosen one while it is connected, else the one of this tab. */
  private effective(): string {
    const c = getSettings().monitor_col_target;
    return c !== 'auto' && monitors.targets().some((x) => x.key === c) ? c : this.own;
  }

  /** What a server has to read for the ticked indicators (the processes exist only on this computer). */
  private parts(): Part[] {
    const map: Partial<Record<string, Part>> = { cpu: 'cpu', mem: 'mem', disk: 'disks', space: 'space', net: 'net', gpu3d: 'gpu', cuda: 'gpu', vram: 'gpu', gputemp: 'gpu' };
    return [...this.chosen()].flatMap((k) => (map[k.split(':')[0]] ? [map[k.split(':')[0]]!] : []));
  }

  private chosen(): Set<string> {
    return new Set(getSettings().monitor_cols[this.key] ?? DEFAULTS[this.key === LOCAL_TARGET ? 'local' : 'server']);
  }

  /** The whole order of the target: the user's, with what is new put in, or the default one. */
  private order(): string[] {
    return mergeOrder(getSettings().monitor_order[this.key], orderKeys(this.watch?.src.last ?? null, this.watch?.src.space), COLUMN_GROUPS);
  }

  private save(next: Set<string>): void {
    void updateSettings({ monitor_cols: { ...getSettings().monitor_cols, [this.key]: sorted(next) } });
  }

  /** Targets, selected target and the indicator list may have changed. */
  private sync(): void {
    const key = this.effective();
    if (key !== this.key || !this.watch) {
      this.offSrc?.();
      this.watch?.release();
      this.key = key;
      this.watch = monitors.watch(key, this.active, () => this.parts());
      void NetStore.of(key).load();
      this.offSrc = this.watch.src.subscribe(() => this.schedule());
      for (const tl of this.tiles.values()) tl.el.remove();
      this.tiles.clear();
    }
    const list = monitors.targets();
    if (!list.some((x) => x.key === key)) list.push({ key, name: key });
    patch(this.sel, list.map((x) => h('option', { value: x.key, 'data-key': x.key }, x.name)));
    if (this.sel.value !== key) this.sel.value = key;
    this.lastPick = '';
    this.fillPop();
    this.schedule();
  }

  private togglePop(): void {
    this.pop.classList.toggle('hidden');
    this.fillPop();
  }

  private fillPop(): void {
    const sample = this.watch?.src.last ?? null;
    const have = available(sample, this.watch?.src.space);
    const on = this.chosen();
    const gpus = sample?.gpus ?? [];
    const first = gpus[0];
    // what is offered, in the order of the column: an indicator, one line per video card (the card's name tells them
    // apart), one per disk under the box of the disks
    const order = this.order();
    const rows: { key: string; k: Ind; g?: GpuSample; disk?: string }[] = [];
    for (const key of order) {
      const k = kindOf(key) as Ind;
      if (!have.has(k)) continue;
      if (isGpu(k) && gpus.length) {
        const g = gpus.find((x) => `${k}:${x.id}` === key);
        if (g && gpuHas(k, g)) rows.push({ key, k, g });
      } else if (k === 'disk' && sample?.disks?.length) {
        const at = sample.disks.findIndex((d) => diskKey(d.name) === key);
        if (at >= 0) rows.push({ key, k, disk: diskTitle(sample.disks[at].name, at) });
      } else rows.push({ key, k });
    }
    const sig = rows.map((r) => `${r.key}:${r.disk ?? ''}:${r.g ? gpuOn(on, r.k, r.g, first) : on.has(r.k)}`).join() + '|' + this.key;
    if (sig === this.lastPick) return;
    this.lastPick = sig;
    const box = (testid: string, checked: boolean, change: (v: boolean) => void) => {
      const el = h('input', { type: 'checkbox', 'data-testid': testid }) as HTMLInputElement;
      el.checked = checked;
      el.addEventListener('change', () => change(el.checked));
      return el;
    };
    const tick = (k: Ind, g: GpuSample | undefined, v: boolean) => {
      const next = this.chosen();
      if (!g) {
        if (v) next.add(k);
        else next.delete(k);
      } else {
        // from now on the cards are ticked one by one: the plain kind becomes the key of the first card
        if (next.delete(k) && first) next.add(`${k}:${first.id}`);
        if (v) next.add(`${k}:${g.id}`);
        else next.delete(`${k}:${g.id}`);
      }
      this.save(next);
    };
    const line = (key: string, id: string, text: string, input: HTMLElement | null, cls = '') =>
      h('label', { class: `mc-pick${cls}`, 'data-key': `${this.key}:${id}`, 'data-order': key, 'data-label': text, 'data-testid': `mon-row-${id}`, tabindex: input ? undefined : '0' }, h('span', { class: 'cfg-grip', 'aria-hidden': 'true' }, '⠿'), input, h('span', {}, text));
    const out: HTMLElement[] = [h('div', { class: 'mc-pop-title', 'data-key': 'title' }, t('Indicators on the monitor')), h('div', { class: 'muted small mc-hint', 'data-key': 'hint' }, t('Drag to reorder (or Alt+↑ / Alt+↓). With Shift the whole video card or all disks move.'))];
    const groups = new Set<string>();
    for (const { key, k, g, disk } of rows) {
      const group = COLUMN_GROUPS.group(key);
      const head = group === 'gpu' && rows.filter((r) => COLUMN_GROUPS.group(r.key) === 'gpu').length > 1;
      if (head && !groups.has('gpu')) out.push(line('all:gpu', 'all-gpu', t('Video cards'), null, ' mc-group'));
      if (disk && !groups.has('disk')) out.push(line('all:disk', 'all-disk', label('disk'), box('mon-pick-disk', on.has('disk'), (v) => tick('disk', undefined, v)), ' mc-group'));
      groups.add(group);
      if (disk) {
        out.push(line(key, key, disk, null, ' mc-member'));
        continue;
      }
      const many = gpus.filter((x) => gpuHas(k, x)).length > 1;
      const id = g && many ? `${k}:${g.id}` : k;
      out.push(line(key, id, g && many ? `${label(k)} · ${g.name}` : label(k), box(`mon-pick-${id}`, g ? gpuOn(on, k, g, first) : on.has(k), (v) => tick(k, g, v))));
    }
    out.push(
      h('button', { class: 'tool-sm', type: 'button', 'data-key': 'reset', 'data-testid': 'mon-pick-reset', onclick: () => {
        const cols = { ...getSettings().monitor_cols };
        const orders = { ...getSettings().monitor_order };
        delete cols[this.key];
        delete orders[this.key];
        void updateOrder({ monitor_cols: cols, monitor_order: orders });
      } }, t('Default set')),
    );
    keepFocus(this.pop, () => patch(this.pop, out));
  }

  private schedule(): void {
    if (this.raf) return;
    this.raf = requestAnimationFrame(() => {
      this.raf = 0;
      this.render();
    });
  }

  private tile(sp: Spec): Tile {
    let tl = this.tiles.get(sp.id);
    if (tl) return tl;
    const title = h('span', { class: 'mt-t' });
    const value = h('span', { class: 'mt-v' });
    const canvas = sp.rows || sp.space ? null : (h('canvas', { class: 'mt-chart' }) as HTMLCanvasElement);
    const table = sp.rows ? h('table', { class: 'tm-procs', 'data-testid': 'mon-procs' }) : null;
    const space = sp.space ? h('div', { class: 'sp-list', 'data-testid': 'mon-space' }) : null;
    const el = h('div', { class: 'mt', 'data-testid': 'mon-tile', 'data-tile': sp.id, 'data-order': sp.order ?? sp.id, tabindex: '0' }, h('div', { class: 'mt-head' }, title, value), canvas ?? table ?? space);
    tl = { el, title, value, canvas, table, space };
    this.tiles.set(sp.id, tl);
    return tl;
  }

  private render(): void {
    const src: MonitorSource | undefined = this.watch?.src;
    if (!src) return;
    this.fillPop();
    const s = src.last;
    setText(this.down, src.error && s ? src.error : countersDown(s)); // the graphs below are old then
    this.down.hidden = !this.down.textContent;
    if (!s) {
      if (this.tiles.size && !src.error) return; // the graphs start again: the tiles stay until the next figures
      for (const tl of this.tiles.values()) tl.el.remove();
      this.tiles.clear();
      if (!this.body.querySelector('.mt-wait')) this.body.append(h('div', { class: 'muted mt-wait', 'data-testid': 'mon-col-wait' }, src.error ?? t('Collecting data…')));
      else this.body.querySelector('.mt-wait')!.textContent = src.error ?? t('Collecting data…');
      return;
    }
    this.body.querySelector('.mt-wait')?.remove();
    this.body.classList.toggle('mon-stale', src.stale);
    const { pts, n } = windowOf(src.history, src.intervalSec);
    const order = this.order();
    const place = (x: Spec) => order.indexOf(x.order ?? x.id);
    const list = specs(this.chosen(), s, pts, src.space, NetStore.of(this.key)).sort((a, b) => place(a) - place(b));
    const keep = new Set(list.map((x) => x.id));
    for (const [id, tl] of this.tiles) {
      if (!keep.has(id)) {
        tl.el.remove();
        this.tiles.delete(id);
      }
    }
    this.body.querySelector('.mt-empty')?.remove();
    if (!list.length) this.body.append(h('div', { class: 'muted mt-empty' }, t('Nothing is chosen: use the button above to pick the indicators.')));
    keepFocus(this.body, () =>
      list.forEach((sp, i) => {
        const tl = this.tile(sp);
        if (this.body.children[i] !== tl.el) this.body.insertBefore(tl.el, this.body.children[i] ?? null);
      }),
    );
    list.forEach((sp) => {
      const tl = this.tile(sp);
      tl.el.dataset.label = sp.title;
      setText(tl.title, sp.title);
      setText(tl.value, sp.value);
      tl.el.title = sp.tip ?? '';
      tl.el.style.borderLeftColor = sp.color;
      if (tl.canvas) drawChart(tl.canvas, sp.series, { max: sp.max, min: sp.min, frame: sp.color, points: n, grid: true });
      if (tl.space && sp.space) renderSpace(tl.space, sp.space);
      if (tl.table && sp.rows) {
        patch(tl.table, [
          h('tr', {}, h('th', {}, t('Name')), h('th', {}, 'CPU'), h('th', {}, 'GPU'), h('th', {}, t('VRAM'))),
          ...sp.rows.map((r) => h('tr', { 'data-testid': 'mon-proc', 'data-key': r[0] }, ...r.map((c) => h('td', {}, c)))),
        ]);
      }
    });
  }
}
