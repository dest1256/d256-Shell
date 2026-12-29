// The t("Monitor") tab: a resource list on the left and the details of the selected resource on the right, laid out
// like the "Performance" tab of the Windows 10 task manager (CPU, memory, every disk, every network interface).
import { fullest, percentFull, renderSpaceBlock, renderSpacePage, spaceThumb, SPACE_COLOR, SpaceHistory } from './space';
import { clear, h, patch, setText } from './dom';
import { cardIoText, sessionBlock } from './diskio';
import { getSettings, onSettings, updateOrder, updateSettings } from './settings';
import { COLORS, drawChart, fmtBits, fmtBytes, fmtDuration, fmtRate, MonitorSource, Point, Sample, windowOf } from './monitor';
import { countersDown, whyText } from './winsource';
import { attachReorder, Grouping, keepFocus, mergeOrder, moveKeys } from './reorder';
import { t, locale } from './i18n';
import { countedText, factsOf, kindName, linkText, NET, netMenu, netsPage, NetStore, realName, stateName } from './nets';

/** Resource colours, as in the task manager: blue CPU, purple memory, green disks, orange network. */
const C = { cpu: '#4aa8e8', mem: '#b072e8', disk: '#5cc258', net: NET, gpu: COLORS.gpu3d, cuda: '#f472b6', vram: '#fbbf24', temp: '#f87171', proc: '#94a3b8', space: SPACE_COLOR };

type Key = 'cpu' | 'mem' | 'procs' | 'space' | 'nets' | 'hidden' | `gpu:${string}` | `disk:${string}` | `net:${string}` | `none:${string}`;

export const fmt1 = (v: number) => v.toLocaleString(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
/** `undefined`: not measured yet; `null`: the computer does not say. */
export const fmtPct = (v: number | null | undefined) => (v === undefined ? '…' : v === null ? t('No data') : `${Math.round(v)}%`);
/** Windows names a disk by its number and letters ("0 C: D:"); elsewhere it is the device name. */
export const diskTitle = (name: string, idx: number) => {
  const win = /^(\d+)(?: (.*))?$/.exec(name);
  if (!win) return t('Disk {0} ({1})', idx, name);
  return win[2] ? t('Disk {0} ({1})', win[1], win[2]) : t('Disk {0}', win[1]);
};
/** Empty where the computer does not tell its frequency: nothing is shown then, no dash. */
export const fmtGhz = (mhz: number | null | undefined) => (mhz ? `${(mhz / 1000).toLocaleString(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 })} GHz` : '');

interface View {
  el: HTMLElement;
  update(s: Sample, hist: Point[], intervalSec: number, info: Sample['info']): void;
}

function stat(id: string, label: string, color?: string): { el: HTMLElement; set: (v: string) => void } {
  const v = h('div', { class: 'tm-sv', 'data-testid': `stat-${id}` }, '—');
  const el = h('div', { class: 'tm-stat' + (color ? ' bar' : '') }, h('div', { class: 'tm-sl' }, label), v);
  if (color) el.style.borderLeftColor = color;
  return { el, set: (t) => setText(v, t) };
}

function table(rows: [string, string][]): { el: HTMLElement; set: (i: number, v: string) => void } {
  const vals = rows.map(([, v]) => h('span', { class: 'tm-tv' }, v));
  const el = h('div', { class: 'tm-table' });
  rows.forEach(([k], i) => el.append(h('span', { class: 'tm-tk' }, `${k}:`), vals[i]));
  return { el, set: (i, v) => setText(vals[i], v) };
}

function chartBox(id: string, caption: string, color: string, height: number): { el: HTMLElement; canvas: HTMLCanvasElement; peak: HTMLElement } {
  const canvas = h('canvas', { class: 'tm-chart', style: `height:${height}px;border-color:${color}`, 'data-testid': `md-chart-${id}` }) as HTMLCanvasElement;
  const peak = h('span', { class: 'tm-peak' });
  return { el: h('div', { class: 'tm-cbox' }, h('div', { class: 'tm-cap' }, h('span', {}, caption), peak), canvas), canvas, peak };
}

function head(title: string, right: string): { el: HTMLElement; setRight: (t: string) => void } {
  const r = h('div', { class: 'tm-model' }, right);
  return { el: h('div', { class: 'tm-head' }, h('h2', { 'data-testid': 'md-title' }, title), r), setRight: (t) => setText(r, t) };
}

// ------------------------------------------------------------------ CPU

function cpuView(onToggle: () => void, total: boolean): View {
  const hd = head('CPU', '');
  const cap = h('div', { class: 'tm-cap' });
  const toggle = h('button', { class: 'tool-sm' + (total ? ' on' : ''), 'data-testid': 'md-cpu-total', title: t('One combined chart instead of one per core'), onclick: onToggle }, t('Total load'));
  const grid = h('div', { class: 'tm-cores', 'data-testid': 'md-cores' });
  const one = chartBox('cpu', '', C.cpu, 280);
  const util = stat('cpu-util', t('Usage'));
  const speed = stat('cpu-speed', t('Speed'));
  const threads = stat('cpu-threads', t('Threads (tasks)'));
  const up = stat('cpu-uptime', t('Uptime'));
  const ctemp = stat('cpu-temp', t('CPU temp.'), C.temp);
  ctemp.el.style.display = 'none';
  const tb = table([
    [t('Logical processors'), '—'],
    [t('Load over 1 / 5 / 15 min'), '—'],
    [t('Running now'), '—'],
  ]);
  const canv: HTMLCanvasElement[] = [];
  const el = h(
    'div',
    { class: 'tm-pane' },
    hd.el,
    h('div', { class: 'tm-row' }, cap, toggle),
    total ? one.el : grid,
    h('div', { class: 'tm-stats' }, h('div', { class: 'tm-sgrid' }, util.el, speed.el, threads.el, up.el, ctemp.el), tb.el),
  );
  return {
    el,
    update(s, hist, iv, info) {
      const { pts, n } = windowOf(hist, iv);
      const last = pts[pts.length - 1];
      hd.setRight(info?.cpu_model ?? '');
      ctemp.el.style.display = s.cpu_temp != null ? '' : 'none';
      if (s.cpu_temp != null) ctemp.set(`${Math.round(s.cpu_temp)} °C`);
      setText(cap, t('% used over {0} s', Math.round((n - 1) * iv)));
      setText(one.peak, '100%');
      util.set(fmtPct(last?.cpu));
      speed.set(s.why?.mhz ? t('No data') : fmtGhz(s.cpu_mhz));
      speed.el.title = whyText(s.why?.mhz);
      speed.el.style.display = s.cpu_mhz || s.why?.mhz ? '' : 'none';
      util.el.title = whyText(s.why?.cpu);
      threads.set(s.load ? String(s.load.procs) : '—');
      up.set(fmtDuration(s.uptime));
      tb.set(0, String(s.cores.length || '—'));
      tb.set(1, s.load ? [s.load.l1, s.load.l5, s.load.l15].map((x) => x.toLocaleString(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 })).join(' / ') : '—');
      tb.set(2, s.load ? String(s.load.running) : '—');
      if (total || s.cores.length <= 1) {
        if (grid.parentNode) grid.replaceWith(one.el); // one processor: the grid of cores was put there before it was known
        drawChart(one.canvas, [{ data: pts.map((p) => p.cpu), color: C.cpu, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.cpu, points: n });
        return;
      }
      // like the task manager: all cores fit on the screen (more columns for more cores)
      const cols = s.cores.length <= 4 ? 2 : s.cores.length <= 9 ? 3 : s.cores.length <= 16 ? 4 : 8;
      grid.style.gridTemplateColumns = `repeat(${cols}, 1fr)`;
      while (canv.length < s.cores.length) {
        const c = h('canvas', { class: 'tm-core', style: `border-color:${C.cpu}`, title: t('Logical processor {0}', canv.length) }) as HTMLCanvasElement;
        canv.push(c);
        grid.append(c);
      }
      canv.forEach((c, i) => drawChart(c, [{ data: pts.map((p) => p.cores[i] ?? null), color: C.cpu, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.cpu, points: n }));
    },
  };
}

// ------------------------------------------------------------------ memory

function memView(): View {
  const hd = head(t('Memory'), '');
  const cu = chartBox('mem', t('Memory usage'), C.mem, 240);
  const bar = h('div', { class: 'tm-membar', 'data-testid': 'md-membar' });
  const segs = [h('div', { class: 'seg used', title: t('Used') }), h('div', { class: 'seg cache', title: t('Cache and buffers') }), h('div', { class: 'seg free', title: t('Free') })];
  bar.append(...segs);
  const used = stat('mem-used', t('Used'));
  const avail = stat('mem-avail', t('Available'));
  const cached = stat('mem-cached', t('Cached'));
  const free = stat('mem-free', t('Free'));
  const tb = table([
    [t('Total'), '—'],
    [t('Swap used'), '—'],
    [t('Swap total'), '—'],
  ]);
  const el = h(
    'div',
    { class: 'tm-pane' },
    hd.el,
    cu.el,
    h('div', { class: 'tm-cap' }, h('span', {}, t('Memory layout: used, cache, free'))),
    bar,
    h('div', { class: 'tm-stats' }, h('div', { class: 'tm-sgrid' }, used.el, avail.el, cached.el, free.el), tb.el),
  );
  return {
    el,
    update(s, hist, iv, info) {
      const { pts, n } = windowOf(hist, iv);
      const m = s.mem;
      if (!m) return;
      const usedB = m.total - m.available;
      const cacheB = Math.max(0, m.available - m.free);
      hd.setRight(fmtBytes(m.total));
      setText(cu.peak, fmtBytes(m.total));
      drawChart(cu.canvas, [{ data: pts.map((p) => p.mem), color: C.mem, fill: true }, { data: pts.map((p) => p.swap), color: '#ff9ac1', dash: true }], { max: 100, grid: true, vgrid: true, frame: C.mem, points: n });
      segs[0].style.flexGrow = String(usedB);
      segs[1].style.flexGrow = String(cacheB);
      segs[2].style.flexGrow = String(m.free);
      used.set(`${fmtBytes(usedB)} (${fmtPct((usedB / m.total) * 100)})`);
      avail.set(fmtBytes(m.available));
      cached.set(fmtBytes(m.cached));
      free.set(fmtBytes(m.free));
      tb.set(0, fmtBytes(m.total));
      tb.set(1, m.swap_total ? fmtBytes(m.swap_total - m.swap_free) : 'none');
      tb.set(2, m.swap_total ? fmtBytes(m.swap_total) : 'none');
    },
  };
}

// ------------------------------------------------------------------ disk space

function spaceView(history: SpaceHistory, open: (id: string) => void, src: MonitorSource): View {
  const hd = head(t('Disk space'), '');
  const box = h('div', { class: 'tm-pane', 'data-testid': 'md-space' });
  const session = sessionBlock('md-session', src.local);
  let drawn = '';
  return {
    el: h('div', { class: 'tm-pane' }, hd.el, session.el, box),
    update: () => {
      const io = src.io;
      session.update(io, io.total(), io.pulled());
      // drawn again only when a figure changed, so a click is not lost under the pointer
      const now = JSON.stringify([history.cards, (history.cards ?? []).map((c) => [history.cardRate(c), cardIoText(io, c.devices)])]);
      if (now !== drawn) renderSpacePage(box, history, open, io);
      drawn = now;
    },
  };
}

/** The cards of a disk of the list: by its name; on Windows by the drive letters in the name ("0 C: D:"). */
const cardsOf = (history: SpaceHistory, name: string) => {
  const letters: string[] = name.match(/[A-Z]:/g) ?? [];
  return (history.cards ?? []).filter((c) => c.id === name || letters.includes(c.id));
};

// ------------------------------------------------------------------ disk

function diskView(name: string, history: SpaceHistory, src: MonitorSource): View {
  const windows = /^\d/.test(name);
  const hd = head(windows ? diskTitle(name, 0) : t('Disk {0}', name), '');
  const act = chartBox(`disk-${name}-active`, t('Active time'), C.disk, 200);
  const io = chartBox(`disk-${name}-io`, t('Disk transfer rate (solid: read, dashed: write)'), C.disk, 110);
  const active = stat('disk-active', t('Active time'), C.disk);
  const resp = stat('disk-resp', t('Average response time'));
  const rd = stat('disk-read', t('Read speed'), C.disk);
  const wr = stat('disk-write', t('Write speed'), C.disk);
  wr.el.classList.add('dashed');
  const tb = table([
    [t('Capacity'), '—'],
    [t('Type'), '—'],
    [t('Model'), '—'],
    [t('Operations per second (r / w)'), '—'],
    [t('Request queue'), '—'],
    [t('Device'), windows ? '—' : `/dev/${name}`],
    [t('Temperature'), '—'],
  ]);
  // the rows a disk may not have: "Device" on Windows, the temperature where the kernel does not give it
  const optional = (i: number, show: boolean) => {
    for (const x of [tb.el.children[2 * i], tb.el.children[2 * i + 1]]) (x as HTMLElement).style.display = show ? '' : 'none';
  };
  optional(5, !windows);
  optional(6, false);
  const space = h('div', { class: 'tm-pane', 'data-testid': 'md-disk-space' });
  let drawn = '';
  const session = sessionBlock('md-disk-session', src.local);
  // the counters name a disk of Windows by its number alone
  const device = windows ? name.split(' ')[0] : name;
  const el = h('div', { class: 'tm-pane' }, hd.el, act.el, io.el, h('div', { class: 'tm-stats' }, h('div', { class: 'tm-sgrid' }, active.el, resp.el, rd.el, wr.el), tb.el), session.el, space);
  return {
    el,
    update(s, hist, iv, info) {
      const { pts, n } = windowOf(hist, iv);
      const dev = info?.devices?.disks?.[name];
      const d = (p: Point | undefined) => p?.disks.find((x) => x.name === name);
      const last = d(pts[pts.length - 1]);
      hd.setRight(dev?.model ?? '');
      setText(act.peak, '100%');
      const series = (f: (x: NonNullable<ReturnType<typeof d>>) => number) => pts.map((p) => (d(p)?.util != null ? f(d(p)!) : null));
      const peak = Math.max(0, ...series((x) => x.r).map((v) => v ?? 0), ...series((x) => x.w).map((v) => v ?? 0));
      setText(io.peak, fmtRate(Math.max(peak * 1.15, 100 * 1024))); // the same scale as the chart
      drawChart(act.canvas, [{ data: series((x) => x.util!), color: C.disk, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.disk, points: n });
      drawChart(io.canvas, [{ data: series((x) => x.r), color: C.disk, fill: true }, { data: series((x) => x.w), color: C.disk, dash: true }], { min: 100 * 1024, grid: true, vgrid: true, frame: C.disk, points: n });
      // one "no data" for all figures of a disk that gives none
      const shown = (text: (x: NonNullable<typeof last>) => string) => (!last ? '…' : last.util === null ? t('No data') : text(last));
      active.set(fmtPct(last?.util));
      resp.set(shown((x) => `${fmt1(x.resp)} ms`));
      rd.set(shown((x) => fmtRate(x.r)));
      wr.set(shown((x) => fmtRate(x.w)));
      tb.set(0, dev?.size ? fmtBytes(dev.size) : '—');
      tb.set(1, dev?.kind || '—');
      tb.set(2, dev?.model || '—');
      tb.set(3, shown((x) => `${Math.round(x.ri)} / ${Math.round(x.wi)}`));
      tb.set(4, shown((x) => String(x.queue)));
      session.update(src.io, src.io.devices([device]));
      const cards = cardsOf(history, name);
      const temp = cards.find((c) => c.temp !== null)?.temp ?? null;
      optional(6, temp !== null);
      if (temp !== null) tb.set(6, `${temp} °C`);
      const now = JSON.stringify([cards, cards.map((c) => history.cardRate(c))]);
      if (now !== drawn) renderSpaceBlock(space, cards, history);
      drawn = now;
    },
  };
}

/** A group the data source gives nothing about. */
function noneView(title: string, group: 'disks' | 'net'): View {
  const why = h('p', { class: 'muted' });
  const el = h('div', { class: 'tm-pane' }, head(title, '').el, h('p', {}, t('No data')), why);
  return { el, update: (s) => setText(why, whyText(s.why?.[group])) };
}

// ------------------------------------------------------------------ network

function netView(name: string, store: NetStore): View {
  const hd = head(name, '');
  const title = hd.el.querySelector('h2')!;
  title.addEventListener('contextmenu', (e) => {
    const n = fact;
    if (!n) return;
    e.preventDefault();
    netMenu(store, n, e.clientX, e.clientY);
  });
  let fact: ReturnType<typeof factsOf>[number] | undefined;
  const ch = chartBox(`net-${name}`, t('Throughput (solid: receive, dashed: send)'), C.net, 300);
  const send = stat('net-send', t('Send'), C.net);
  send.el.classList.add('dashed');
  const recv = stat('net-recv', t('Receive'), C.net);
  const tb = table([
    [t('Adapter'), name],
    [t('Type'), '—'],
    [t('State'), '—'],
    [t('Link speed'), '—'],
    [t('IP address'), '—'],
    [t('MAC address'), '—'],
    [t('Total received'), '—'],
    [t('Total sent'), '—'],
  ]);
  const el = h('div', { class: 'tm-pane' }, hd.el, ch.el, h('div', { class: 'tm-stats' }, h('div', { class: 'tm-sgrid' }, send.el, recv.el), tb.el));
  return {
    el,
    update(s, hist, iv) {
      const { pts, n } = windowOf(hist, iv);
      const i = (p: Point | undefined) => p?.ifaces.find((x) => x.name === name);
      const last = i(pts[pts.length - 1]);
      fact = factsOf(s).find((x) => x.name === name);
      const cur = s.ifaces?.find((x) => x.name === name);
      setText(title, store.title(name));
      title.title = fact ? realName(fact) : '';
      hd.setRight(fact?.speed_mbit ? linkText(fact.speed_mbit) : '');
      const rx = pts.map((p) => i(p)?.rx ?? null);
      const tx = pts.map((p) => i(p)?.tx ?? null);
      setText(ch.peak, fmtBits(Math.max(125 * 1024, 1.15 * Math.max(0, ...rx.map((v) => v ?? 0), ...tx.map((v) => v ?? 0)))));
      drawChart(ch.canvas, [{ data: rx, color: C.net, fill: true }, { data: tx, color: C.net, dash: true }], { min: 125 * 1024, grid: true, vgrid: true, frame: C.net, points: n });
      send.set(last ? fmtBits(last.tx) : '…');
      recv.set(last ? fmtBits(last.rx) : '…');
      tb.set(1, fact ? kindName(fact) : '—');
      tb.set(2, fact ? stateName(fact) : '—');
      tb.set(3, linkText(fact?.speed_mbit));
      tb.set(4, fact?.ips.join(', ') || '—');
      tb.set(5, fact?.mac ?? '—');
      tb.set(6, cur ? fmtBytes(cur.rx) : '—');
      tb.set(7, cur ? fmtBytes(cur.tx) : '—');
    },
  };
}

// ------------------------------------------------------------------ video card (this computer only)

const fmtW = (v: number | null | undefined) => (v == null ? '—' : `${Math.round(v)} W`);
const fmtC = (v: number | null | undefined) => (v == null ? '—' : `${Math.round(v)} °C`);

function gpuView(id: string): View {
  const hd = head('GPU', '');
  const eng = chartBox(`gpu-${id}-eng`, t('Engines: 3D, CUDA (Compute), Copy'), C.gpu, 180);
  const mem = chartBox(`gpu-${id}-vram`, t('Video memory (VRAM)'), C.vram, 110);
  const tmp = chartBox(`gpu-${id}-temp`, t('Temperature'), C.temp, 80);
  const d3 = stat('gpu-3d', '3D', C.gpu);
  const cu = stat('gpu-cuda', 'CUDA (Compute)', C.cuda);
  const cp = stat('gpu-copy', t('Copy'));
  const vd = stat('gpu-video', t('Video engine'));
  const vr = stat('gpu-vram', t('VRAM'), C.vram);
  const tp = stat('gpu-temp', t('Temperature'), C.temp);
  const pw = stat('gpu-power', t('Power'));
  const fn = stat('gpu-fan', t('Fan'));
  const tb = table([
    [t('Clock'), '—'],
    [t('Power limit'), '—'],
    [t('Overall load'), '—'],
  ]);
  const el = h('div', { class: 'tm-pane' }, hd.el, eng.el, mem.el, tmp.el, h('div', { class: 'tm-stats' }, h('div', { class: 'tm-sgrid' }, d3.el, cu.el, cp.el, vd.el, vr.el, tp.el, pw.el, fn.el), tb.el));
  return {
    el,
    update(s, hist, iv) {
      const { pts, n } = windowOf(hist, iv);
      const g = s.gpus?.find((x) => x.id === id);
      if (!g) return;
      const gp = (p: Point | undefined) => p?.gpus.find((x) => x.id === id);
      const last = gp(pts[pts.length - 1]);
      hd.setRight(g.name);
      setText(eng.peak, '100%');
      setText(mem.peak, g.vram_total ? fmtBytes(g.vram_total) : '');
      setText(tmp.peak, '100 °C');
      const ser = (f: (x: NonNullable<ReturnType<typeof gp>>) => number | null) => pts.map((p) => (gp(p) ? f(gp(p)!) : null));
      drawChart(eng.canvas, [{ data: ser((x) => x.d3), color: C.gpu, fill: true }, { data: ser((x) => x.compute), color: C.cuda, fill: true }, { data: ser((x) => x.copy), color: C.vram, dash: true }], { max: 100, grid: true, vgrid: true, frame: C.gpu, points: n });
      drawChart(mem.canvas, [{ data: ser((x) => x.vram), color: C.vram, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.vram, points: n });
      drawChart(tmp.canvas, [{ data: ser((x) => x.temp), color: C.temp, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.temp, points: n });
      d3.set(fmtPct(last?.d3));
      cu.set(last?.compute == null ? '—' : fmtPct(last.compute));
      cp.set(last?.copy == null ? '—' : fmtPct(last.copy));
      vd.set(last?.video == null ? '—' : fmtPct(last.video));
      vr.set(g.vram_used === null ? '—' : g.vram_total ? `${fmtBytes(g.vram_used)} / ${fmtBytes(g.vram_total)}` : fmtBytes(g.vram_used));
      tp.set(fmtC(g.temp));
      pw.set(fmtW(g.power));
      fn.set(g.fan == null ? '—' : `${Math.round(g.fan)}%`);
      tb.set(0, g.clock == null ? '—' : `${Math.round(g.clock)} MHz`);
      tb.set(1, fmtW(g.power_limit));
      tb.set(2, g.util == null ? '—' : fmtPct(g.util));
    },
  };
}

/** The video card of a server: what `nvidia-smi` (or `/sys`) says and the processes that hold its memory. */
function serverGpuView(id: string): View {
  const hd = head('GPU', '');
  const load = chartBox(`gpu-${id}-load`, t('Load'), C.gpu, 180);
  const mem = chartBox(`gpu-${id}-vram`, t('Video memory (VRAM)'), C.vram, 110);
  const tmp = chartBox(`gpu-${id}-temp`, t('Temperature'), C.temp, 80);
  const ld = stat('gpu-load', t('Load'), C.gpu);
  const vr = stat('gpu-vram', t('VRAM'), C.vram);
  const tp = stat('gpu-temp', t('Temperature'), C.temp);
  const pw = stat('gpu-power', t('Power'));
  const ck = stat('gpu-clock', t('Clock'));
  const fn = stat('gpu-fan', t('Fan'));
  const tb = table([[t('Power limit'), '—']]);
  const body = h('tbody');
  const cap = h('div', { class: 'tm-cap' }, h('span', {}, t('Processes on the video card')));
  const procs = h('table', { class: 'tm-procs', 'data-testid': 'md-gpu-procs' }, h('thead', {}, h('tr', {}, h('th', {}, t('Name')), h('th', {}, 'PID'), h('th', {}, t('VRAM')))), body);
  const figures = h('div', { class: 'tm-pane' }, load.el, mem.el, tmp.el, h('div', { class: 'tm-stats' }, h('div', { class: 'tm-sgrid' }, ld.el, vr.el, tp.el, pw.el, ck.el, fn.el), tb.el), cap, procs);
  const why = h('p', { class: 'muted', 'data-testid': 'md-gpu-why' });
  const none = h('div', { class: 'tm-pane', 'data-testid': 'md-gpu-none' }, h('p', {}, t('No data')), why);
  none.style.display = 'none';
  return {
    el: h('div', { class: 'tm-pane' }, hd.el, none, figures),
    update(s, hist, iv) {
      const { pts, n } = windowOf(hist, iv);
      const g = s.gpus?.find((x) => x.id === id);
      if (!g) return;
      hd.setRight(g.name);
      // what /sys gives does not depend on nvidia-smi
      const off = !id.startsWith('sys') && !!s.why?.gpu;
      none.style.display = off ? '' : 'none';
      figures.style.display = off ? 'none' : '';
      setText(why, off ? whyText(s.why?.gpu) : '');
      if (off) return;
      const gp = (p: Point | undefined) => p?.gpus.find((x) => x.id === id);
      const ser = (f: (x: NonNullable<ReturnType<typeof gp>>) => number | null) => pts.map((p) => (gp(p) ? f(gp(p)!) : null));
      setText(load.peak, '100%');
      setText(mem.peak, g.vram_total ? fmtBytes(g.vram_total) : '');
      setText(tmp.peak, '100 °C');
      drawChart(load.canvas, [{ data: ser((x) => x.d3), color: C.gpu, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.gpu, points: n });
      drawChart(mem.canvas, [{ data: ser((x) => x.vram), color: C.vram, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.vram, points: n });
      drawChart(tmp.canvas, [{ data: ser((x) => x.temp), color: C.temp, fill: true }], { max: 100, grid: true, vgrid: true, frame: C.temp, points: n });
      ld.set(g.util == null ? '—' : fmtPct(g.util));
      vr.set(g.vram_used === null ? '—' : g.vram_total ? `${fmtBytes(g.vram_used)} / ${fmtBytes(g.vram_total)}` : fmtBytes(g.vram_used));
      tp.set(fmtC(g.temp));
      pw.set(fmtW(g.power));
      ck.set(g.clock == null ? '—' : `${Math.round(g.clock)} MHz`);
      fn.set(g.fan == null ? '—' : `${Math.round(g.fan)}%`);
      tb.set(0, fmtW(g.power_limit));
      // only nvidia-smi tells the processes
      cap.style.display = procs.style.display = id.startsWith('sys') ? 'none' : '';
      const rows = (s.gpu_procs ?? []).filter((p) => p.gpu === id).map((p) => h('tr', { 'data-testid': 'md-gpu-proc', 'data-pid': String(p.pid) }, h('td', {}, p.name), h('td', {}, String(p.pid)), h('td', {}, p.vram == null ? '—' : fmtBytes(p.vram))));
      patch(body, rows.length ? rows : [h('tr', {}, h('td', { colspan: '3', class: 'muted' }, t('Nothing is busy right now.')))]);
    },
  };
}

function procsView(): View {
  const hd = head(t('Processes'), '');
  const body = h('tbody');
  const el = h(
    'div',
    { class: 'tm-pane' },
    hd.el,
    h('div', { class: 'muted' }, t('The busiest processes: processor, video card and memory.')),
    h('table', { class: 'tm-procs', 'data-testid': 'md-procs' }, h('thead', {}, h('tr', {}, h('th', {}, t('Name')), h('th', {}, 'PID'), h('th', {}, 'CPU'), h('th', {}, 'GPU'), h('th', {}, t('VRAM')), h('th', {}, t('Memory')))), body),
  );
  return {
    el,
    update(s) {
      const rows: HTMLElement[] = [];
      const list = s.procs ?? [];
      hd.setRight(String(list.length));
      for (const p of list) {
        rows.push(
          h(
            'tr',
            { 'data-testid': 'md-proc', 'data-pid': String(p.pid) },
            h('td', {}, p.name),
            h('td', {}, String(p.pid)),
            h('td', {}, fmtPct(p.cpu)),
            h('td', { class: p.gpu != null && p.gpu >= 50 ? 'hot' : '' }, p.gpu == null ? '—' : fmtPct(p.gpu)),
            h('td', {}, p.vram ? fmtBytes(p.vram) : '—'),
            h('td', {}, fmtBytes(p.mem)),
          ),
        );
      }
      if (!list.length) rows.push(h('tr', {}, h('td', { colspan: '6', class: 'muted' }, t('Nothing is busy right now.'))));
      patch(body, rows);
    },
  };
}

// ------------------------------------------------------------------ the tab

/** The disks, the networks and the video cards of the list move as groups; every one of them is also an item alone. */
const SIDE_GROUPS: Grouping = {
  group: (key) => {
    if (key.startsWith('disk:') || key === 'none:disks') return 'disk';
    if (key.startsWith('net:') || key === 'nets' || key === 'none:net') return 'net';
    return key.startsWith('gpu:') ? 'gpu' : key;
  },
  unit: () => null,
};
/** A disk in the order: Windows names it by number and letters, and the letters come and go. */
const orderKey = (key: string): string => key.replace(/^disk:(\d+) .*$/, 'disk:$1');

export class MonitorDetail {
  readonly el: HTMLElement;
  private side = h('div', { class: 'tm-side', role: 'listbox', 'data-testid': 'md-side' });
  private main = h('div', { class: 'tm-main', 'data-testid': 'md-main' });
  private selected: Key = 'cpu';
  private view: { key: string; v: View } | null = null;
  private cpuTotal = false;
  private off: () => void;
  private raf = 0;
  private nets: NetStore;
  /** The keys of what there is now, in the default order. */
  private have: string[] = [];
  private resetOrder = h('button', { class: 'tool-sm tm-order-reset', type: 'button', 'data-testid': 'md-order-reset', onclick: () => (this.saveOrder(undefined), this.nets.resetOrder()) }, t('Default order'));

  constructor(private src: MonitorSource) {
    this.el = h('div', { class: 'monitor tm', 'data-testid': 'monitor' }, h('div', { class: 'tm-left', 'data-netlist': '' }, this.side, this.resetOrder, this.rateBox()), this.main);
    this.nets = NetStore.of(src.target);
    const offSrc = src.subscribe(() => this.schedule());
    const offNets = this.nets.subscribe(() => this.schedule());
    this.off = () => (offSrc(), offNets());
    void this.nets.load();
    this.resetOrder.hidden = true;
    attachReorder({
      root: this.side,
      scroller: this.side,
      // the page "Networks" stands for all of them
      moving: (key, shift) => (shift || key === 'nets' ? this.order().filter((k) => SIDE_GROUPS.group(k) === SIDE_GROUPS.group(key)) : [key]),
      move: (keys, target, after) => this.moved(keys, target, after),
      // a network does not leave its group of the page "Networks"
      accepts: (keys, target) => {
        const s = this.src.last;
        if (!s || keys.length !== 1 || !keys[0].startsWith('net:') || !target.startsWith('net:')) return true;
        const groups = this.nets.blocks(s, undefined);
        const of = (key: string) => groups.findIndex((b) => b.nets.some((n) => n.name === key.slice(4)));
        const veth = factsOf(s).some((n) => `net:${n.name}` === keys[0] && n.kind === 'veth');
        return of(keys[0]) === of(target) && !veth;
      },
      place: (key) => this.order().indexOf(key),
    });
    this.off = ((off) => {
      const offSettings = onSettings(() => this.schedule());
      return () => (off(), offSettings());
    })(this.off);
    this.side.addEventListener('contextmenu', (e) => {
      const name = (e.target as Element).closest<HTMLElement>('[data-net]')?.dataset.net;
      const n = this.src.last && factsOf(this.src.last).find((x) => x.name === name);
      if (!n) return;
      e.preventDefault();
      netMenu(this.nets, n, e.clientX, e.clientY);
    });
    new ResizeObserver(() => this.schedule()).observe(this.el);
    this.render();
  }

  /** "Update speed" like the task manager: pause, a preset (from 250 ms) or your own value in ms (from 100). */
  private rateBox(): HTMLElement {
    const PRESETS: [string, string][] = [250, 500, 1000, 2000, 5000, 10000, 30000].map((ms) => [String(ms), ms < 1000 ? t('{0} ms', ms) : ms === 1000 ? t('1 second') : t('{0} seconds', ms / 1000)]);
    const sel = h('select', { 'data-testid': 'md-rate', title: t('How often to refresh the charts') }) as HTMLSelectElement;
    sel.append(h('option', { value: 'pause' }, t('Pause')));
    for (const [v, label] of PRESETS) sel.append(h('option', { value: v }, t('Every: {0}', label)));
    sel.append(h('option', { value: 'custom' }, t('Custom rate…')));
    const input = h('input', { type: 'number', min: '100', max: '60000', step: '50', 'data-testid': 'md-rate-ms', title: t('Interval in milliseconds, from 100 to 60000') }) as HTMLInputElement;
    const unit = h('span', { class: 'muted' }, 'ms');
    const custom = h('div', { class: 'tm-rate-custom' }, input, unit);
    const err = h('div', { class: 'tm-rate-err', 'data-testid': 'md-rate-err' });
    const showCustom = (on: boolean) => (custom.style.display = on ? '' : 'none');
    const apply = async (ms: number) => {
      this.src.paused = false;
      await updateSettings({ monitor_interval_ms: ms });
      this.src.restart();
    };
    const sync = () => {
      const ms = getSettings().monitor_interval_ms;
      if (this.src.paused) sel.value = 'pause';
      else if (PRESETS.some(([v]) => Number(v) === ms)) sel.value = String(ms);
      else sel.value = 'custom';
      input.value = String(ms);
      showCustom(sel.value === 'custom');
    };
    sync();
    sel.addEventListener('change', () => {
      err.textContent = '';
      showCustom(sel.value === 'custom');
      if (sel.value === 'pause') {
        this.src.paused = true;
        this.src.restart();
      } else if (sel.value === 'custom') input.focus();
      else void apply(Number(sel.value));
    });
    const commit = () => {
      const ms = Math.round(Number(input.value));
      if (!Number.isFinite(ms) || ms < 100 || ms > 60000) {
        err.textContent = t('From 100 to 60000 ms');
        return;
      }
      err.textContent = '';
      void apply(ms);
    };
    input.addEventListener('change', commit);
    input.addEventListener('keydown', (e) => e.key === 'Enter' && commit());
    return h('div', { class: 'tm-rate' }, h('label', {}, t('Refresh rate'), sel), custom, err);
  }

  dispose(): void {
    this.off();
  }

  private schedule(): void {
    if (this.raf) return;
    this.raf = requestAnimationFrame(() => {
      this.raf = 0;
      this.render();
    });
  }

  /** "The counters do not respond" above the details. */
  private down = h('div', { class: 'error', 'data-testid': 'md-counters-down' });

  private items(s: Sample, hist: Point[], iv: number, info: Sample['info']): { key: Key; title: string; sub: string; sub2?: string; color: string; data: (number | null)[]; max?: number; data2?: (number | null)[]; tip?: string; net?: string }[] {
    const { pts } = windowOf(hist, iv);
    const last = pts[pts.length - 1];
    const m = s.mem;
    const out: ReturnType<MonitorDetail['items']> = [
      { key: 'cpu', title: 'CPU', sub: `${fmtPct(last?.cpu)} ${fmtGhz(s.cpu_mhz)}`.trim(), tip: whyText(s.why?.cpu), color: C.cpu, data: pts.map((p) => p.cpu), max: 100 },
      { key: 'mem', title: t('Memory'), sub: m ? `${fmt1((m.total - m.available) / 1073741824)}/${fmt1(m.total / 1073741824)} GB (${fmtPct(last?.mem ?? null)})` : '', color: C.mem, data: pts.map((p) => p.mem), max: 100 },
    ];
    const full = fullest(this.src.space.cards ?? []);
    if (this.src.space.cards?.length) out.push({ key: 'space', title: t('Disk space'), sub: full ? `${full.id} ${percentFull(full)}%` : '', color: C.space, data: [], max: 100 });
    (s.disks ?? []).forEach((d, idx) => {
      const dev = info?.devices?.disks?.[d.name];
      const dp = last?.disks.find((x) => x.name === d.name);
      out.push({ key: `disk:${d.name}`, title: diskTitle(d.name, idx), sub: `${dev?.kind ? dev.kind + ' ' : ''}${fmtPct(dp?.util)}`, color: C.disk, data: pts.map((p) => p.disks.find((x) => x.name === d.name)?.util ?? null), max: 100 });
    });
    // the source gives nothing at all about a group: one line that says so
    const none = (id: 'disks' | 'net', title: string, color: string) => {
      if (s.why?.[id]) out.push({ key: `none:${id}`, title, sub: t('No data'), tip: whyText(s.why[id]), color, data: [], max: 100 });
    };
    none('disks', t('Disks'), C.disk);
    const facts = factsOf(s);
    if (facts.length) {
      out.push({ key: 'nets', title: t('Networks'), sub: last ? `↓ ${fmtBits(last.rx)}` : '…', sub2: last ? `↑ ${fmtBits(last.tx)}` : '\u00a0', tip: countedText(s, this.nets, last), color: C.net, data: pts.map((p) => p.rx), data2: pts.map((p) => p.tx) });
    }
    const shown = facts.filter((n) => this.nets.visible(n));
    for (const n of shown) {
      const ip = last?.ifaces.find((x) => x.name === n.name);
      const title = this.nets.title(n.name);
      out.push({ key: `net:${n.name}`, net: n.name, title, tip: title !== n.name ? realName(n) : undefined, sub: ip ? `Tx: ${fmtBits(ip.tx)} Rx: ${fmtBits(ip.rx)}` : '…', color: C.net, data: pts.map((p) => p.ifaces.find((x) => x.name === n.name)?.rx ?? null), data2: pts.map((p) => p.ifaces.find((x) => x.name === n.name)?.tx ?? null) });
    }
    if (facts.length > shown.length) out.push({ key: 'hidden', title: t('Hidden: {0}', facts.length - shown.length), sub: '', color: C.net, data: [] });
    none('net', t('Network'), C.net);
    (s.gpus ?? []).forEach((g) => {
      const gp = last?.gpus.find((x) => x.id === g.id);
      if (s.gpu_procs !== undefined) {
        // a server: one load, no engines
        const off = !g.id.startsWith('sys') && !!s.why?.gpu;
        out.push({ key: `gpu:${g.id}`, title: g.name || 'GPU', tip: off ? whyText(s.why?.gpu) : undefined, sub: off ? t('No data') : `3D ${fmtPct(gp?.d3)}${g.temp != null ? ` · ${Math.round(g.temp)} °C` : ''}`, color: C.gpu, data: off ? [] : pts.map((p) => p.gpus.find((x) => x.id === g.id)?.d3 ?? null), max: 100 });
        return;
      }
      out.push({ key: `gpu:${g.id}`, title: g.name || 'GPU', tip: whyText(s.why?.gpu), sub: `3D ${fmtPct(gp?.d3)}${gp?.compute != null ? ` · CUDA ${fmtPct(gp.compute)}` : ''}`, color: C.gpu, data: pts.map((p) => p.gpus.find((x) => x.id === g.id)?.d3 ?? null), max: 100, data2: pts.map((p) => p.gpus.find((x) => x.id === g.id)?.compute ?? null) });
    });
    if (s.procs) out.push({ key: 'procs', title: t('Processes'), sub: s.procs[0] ? `${s.procs[0].name} ${fmtPct(s.procs[0].cpu)}` : s.why?.procs ? t('No data') : '', tip: whyText(s.why?.procs), color: C.proc, data: [], max: 100 });
    return out;
  }

  /** The list as it stands: its own order, with the places of the networks filled in the order of the page "Networks". */
  private order(): string[] {
    const out = mergeOrder(getSettings().monitor_side_order[this.src.target], this.have, SIDE_GROUPS);
    const s = this.src.last;
    if (!s) return out;
    const here = new Set(this.have);
    const hist = this.src.history;
    const nets = this.nets.names(s, hist[hist.length - 1]).map((n) => `net:${n}`).filter((k) => here.has(k));
    const known = new Set(nets);
    let next = 0;
    return out.map((k) => (known.has(k) ? nets[next++] : k));
  }

  /** A move in the list: the sequence of the networks in it is theirs on the page "Networks" too. */
  private moved(keys: string[], target: string, after: boolean): void {
    const s = this.src.last;
    if (!s) return;
    const order = this.order();
    const next = moveKeys(order, keys, target, after);
    const netsOf = (l: string[]) => l.filter((k) => k.startsWith('net:')).map((k) => k.slice(4));
    const was = netsOf(order);
    const now = netsOf(next);
    if (now.join('\n') !== was.join('\n')) {
      // the hidden networks stay where they are between the ones the list shows
      const shown = new Set(now);
      let at = 0;
      const hist = this.src.history;
      const all = this.nets.names(s, hist[hist.length - 1]).map((n) => (shown.has(n) ? now[at++] : n));
      this.nets.change((p) => this.nets.arrange(s, all, p));
    }
    if (next.join('\n') !== order.join('\n')) this.saveOrder(next);
  }

  private saveOrder(order: string[] | undefined): void {
    const all = { ...getSettings().monitor_side_order };
    if (order) all[this.src.target] = order;
    else delete all[this.src.target];
    void updateOrder({ monitor_side_order: all });
  }

  private viewFor(key: Key): View {
    if (key === 'nets') {
      const page = netsPage(
        this.nets,
        () => this.src.info?.hostname ?? '',
        (name) => ((this.selected = `net:${name}`), this.schedule()),
        () => this.schedule(),
      );
      return { el: page.el, update: (s, hist, iv) => page.update(s, windowOf(hist, iv).pts, windowOf(hist, iv).n) };
    }
    if (key === 'cpu') return cpuView(() => ((this.cpuTotal = !this.cpuTotal), (this.view = null), this.schedule()), this.cpuTotal);
    if (key === 'mem') return memView();
    if (key === 'procs') return procsView();
    if (key === 'space')
      return spaceView(this.src.space, (id) => {
        const disk = (this.src.last?.disks ?? []).find((d) => cardsOf(this.src.space, d.name).some((c) => c.id === id));
        if (!disk) return;
        this.selected = `disk:${disk.name}`;
        this.schedule();
      }, this.src);
    if (key.startsWith('none:')) return noneView(key === 'none:net' ? t('Network') : t('Disks'), key.slice(5) as 'disks' | 'net');
    if (key.startsWith('gpu:')) return this.src.local ? gpuView(key.slice(4)) : serverGpuView(key.slice(4));
    if (key.startsWith('disk:')) return diskView(key.slice(5), this.src.space, this.src);
    return netView(key.slice(4), this.nets);
  }

  private render(): void {
    const s = this.src.last;
    if (!s) {
      // the graphs start again (another interval or data source): what is shown stays until the next figures
      if (this.view && !this.src.error) return;
      clear(this.side);
      clear(this.main);
      this.view = null;
      this.down.hidden = true;
      this.main.append(h('div', { class: 'muted tm-wait', 'data-testid': 'md-wait' }, this.src.error ?? t('Collecting data… (a second sample is needed, it takes a couple of seconds)')));
      return;
    }
    const iv = this.src.intervalSec;
    let items = this.items(s, this.src.history, iv, this.src.info);
    // the user's order; "Hidden: N" stays under the last network
    const hidden = items.find((x) => x.key === 'hidden');
    this.have = items.filter((x) => x.key !== 'hidden').map((x) => orderKey(x.key));
    const order = this.order();
    items = items.filter((x) => x.key !== 'hidden').sort((a, b) => order.indexOf(orderKey(a.key)) - order.indexOf(orderKey(b.key)));
    if (hidden) {
      let at = items.length;
      while (at > 0 && SIDE_GROUPS.group(items[at - 1].key) !== 'net') at--;
      items.splice(at || items.length, 0, hidden);
    }
    this.resetOrder.hidden = !getSettings().monitor_side_order[this.src.target] && !this.nets.reordered;
    // an adapter that is hidden from the list can still be looked at (opened from the page "Networks")
    if (!items.some((x) => x.key === this.selected) && !(this.selected.startsWith('net:') && factsOf(s).some((n) => `net:${n.name}` === this.selected))) this.selected = 'cpu';

    // left: the list of resources, each with a small live graph; updated in place, so that it stays scrolled
    keepFocus(this.side, () => patch(
      this.side,
      items.map((it) =>
        it.key === 'hidden'
          ? h('button', { class: 'tm-item x-hidden', 'data-key': 'hidden', 'data-testid': 'md-item-hidden', onclick: () => ((this.selected = 'nets'), this.schedule()) }, it.title)
          : h(
              'button',
              { class: 'tm-item' + (it.key === this.selected ? ' active' : ''), title: it.tip || undefined, role: 'option', 'aria-selected': String(it.key === this.selected), 'data-testid': `md-item-${it.key.replace(':', '-')}`, 'data-net': it.net, 'data-key': it.key, 'data-order': orderKey(it.key), 'data-label': it.title, onclick: () => ((this.selected = it.key), this.schedule()) },
              h('canvas', { class: 'tm-thumb', style: `border-color:${it.color}` }),
              h('div', { class: 'tm-it' }, h('div', { class: 'tm-name' }, it.title), h('div', { class: 'tm-sub' }, it.sub), it.sub2 !== undefined ? h('div', { class: 'tm-sub' }, it.sub2) : null),
            ),
      ),
    ));
    const { n } = windowOf(this.src.history, iv);
    items.forEach((it, i) => {
      if (it.key === 'hidden') return;
      const th = this.side.children[i].firstElementChild as HTMLCanvasElement;
      if (it.key === 'space') spaceThumb(th, this.src.space.cards ?? []);
      else drawChart(th, [{ data: it.data, color: it.color, fill: true }, ...(it.data2 ? [{ data: it.data2, color: it.color, dash: true }] : [])], { max: it.max, min: it.max ? undefined : 125 * 1024, frame: it.color, points: n });
    });

    // right: details of the selected resource (built once per selection, then only updated)
    const down = this.src.error ?? countersDown(s); // with an error the figures below are old
    setText(this.down, down);
    this.down.hidden = !down;
    if (this.down.parentElement !== this.main) this.view = null;
    if (!this.view || this.view.key !== this.selected) {
      this.view = { key: this.selected, v: this.viewFor(this.selected) };
      clear(this.main);
      this.main.append(this.down, this.view.v.el);
    }
    this.view.v.update(s, this.src.history, iv, this.src.info);
    for (const part of [this.side, this.main]) part.classList.toggle('mon-stale', this.src.stale);
  }
}
