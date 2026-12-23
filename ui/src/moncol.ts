// The monitor column to the right of a terminal: the indicators the user ticked, one below the other, for the target the
// user chose (this computer or any connected server). Both choices are remembered in settings.json.
import { clear, h, patch, setText } from './dom';
import { t } from './i18n';
import { icon } from './icons';
import { COLORS, drawChart, fmtBytes, fmtRate, GpuSample, LOCAL_TARGET, monitors, MonitorSource, Part, Point, Sample, Series } from './monitor';
import { countersDown, whyText } from './winsource';
import { countedText } from './nets';
import { getSettings, onSettings, updateSettings } from './settings';
import { renderSpace, SpaceHistory } from './space';
import { diskTitle, fmt1, fmtGhz, fmtPct, windowOf } from './taskmgr';

/** Every indicator, in the order they are shown. */
const ORDER = ['cpu', 'mem', 'space', 'disk', 'net', 'gpu3d', 'cuda', 'vram', 'gputemp', 'cputemp', 'procs'] as const;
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

function specs(chosen: Set<string>, s: Sample, pts: Point[], space: SpaceHistory): Spec[] {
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
        out.push({ id: `disk:${d.name}`, title: diskTitle(d.name, i), value: fmtPct(dp?.util), color: '#5cc258', series: [{ data: pts.map((p) => p.disks.find((x) => x.name === d.name)?.util ?? null), color: '#5cc258', fill: true }], max: 100 });
      });
    } else if (k === 'space') {
      if (space.cards?.length) out.push({ id: 'space', title: t('Disk space'), value: '', color: '#5cc258', series: [], space });
    } else if (k === 'net') {
      out.push({
        id: 'net',
        title: t('Network'),
        tip: whyText(s.why?.net) || countedText(s),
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
    // what is offered: an indicator, and for a video card one line per card (the card's name tells them apart)
    const lines: { k: Ind; g?: GpuSample }[] = [];
    for (const k of ORDER) {
      if (!have.has(k)) continue;
      if (!isGpu(k) || !gpus.length) lines.push({ k });
      else for (const g of gpus) if (gpuHas(k, g)) lines.push({ k, g });
    }
    const sig = lines.map((l) => `${l.k}:${l.g?.id ?? ''}:${l.g ? gpuOn(on, l.k, l.g, first) : on.has(l.k)}`).join() + '|' + this.key;
    if (sig === this.lastPick) return;
    this.lastPick = sig;
    const out: HTMLElement[] = [h('div', { class: 'mc-pop-title' }, t('Indicators on the monitor'))];
    for (const { k, g } of lines) {
      const many = gpus.filter((x) => gpuHas(k, x)).length > 1;
      const box = h('input', { type: 'checkbox', 'data-testid': g && many ? `mon-pick-${k}:${g.id}` : `mon-pick-${k}` }) as HTMLInputElement;
      box.checked = g ? gpuOn(on, k, g, first) : on.has(k);
      box.addEventListener('change', () => {
        const next = this.chosen();
        if (!g) {
          if (box.checked) next.add(k);
          else next.delete(k);
        } else {
          // from now on the cards are ticked one by one: the plain kind becomes the key of the first card
          if (next.delete(k) && first) next.add(`${k}:${first.id}`);
          if (box.checked) next.add(`${k}:${g.id}`);
          else next.delete(`${k}:${g.id}`);
        }
        this.save(next);
      });
      out.push(h('label', { class: 'mc-pick', 'data-key': `${this.key}:${k}:${g?.id ?? ''}` }, box, h('span', {}, g && many ? `${label(k)} · ${g.name}` : label(k))));
    }
    out.push(
      h('button', { class: 'tool-sm', type: 'button', 'data-testid': 'mon-pick-reset', onclick: () => {
        const cols = { ...getSettings().monitor_cols };
        delete cols[this.key];
        void updateSettings({ monitor_cols: cols });
      } }, t('Default set')),
    );
    patch(this.pop, out);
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
    const el = h('div', { class: 'mt', 'data-testid': 'mon-tile', 'data-tile': sp.id }, h('div', { class: 'mt-head' }, title, value), canvas ?? table ?? space);
    tl = { el, title, value, canvas, table, space };
    this.tiles.set(sp.id, tl);
    return tl;
  }

  private render(): void {
    const src: MonitorSource | undefined = this.watch?.src;
    if (!src) return;
    this.fillPop();
    const s = src.last;
    setText(this.down, countersDown(s));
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
    const { pts, n } = windowOf(src.history, src.intervalSec);
    const list = specs(this.chosen(), s, pts, src.space);
    const keep = new Set(list.map((x) => x.id));
    for (const [id, tl] of this.tiles) {
      if (!keep.has(id)) {
        tl.el.remove();
        this.tiles.delete(id);
      }
    }
    this.body.querySelector('.mt-empty')?.remove();
    if (!list.length) this.body.append(h('div', { class: 'muted mt-empty' }, t('Nothing is chosen: use the button above to pick the indicators.')));
    list.forEach((sp, i) => {
      const tl = this.tile(sp);
      if (this.body.children[i] !== tl.el) this.body.insertBefore(tl.el, this.body.children[i] ?? null);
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
