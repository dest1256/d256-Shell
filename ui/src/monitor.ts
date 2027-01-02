// Mini task manager under the terminal: numbers first, then (after a gap) small graphs; a click opens a
// detailed pane with big graphs and the same numbers. The data is read from /proc over SFTP (nothing is
// executed on the server), so it needs SFTP and a Linux server.
import { DiskSession, readServerIo } from './diskio';
import { SPACE_EVERY, SpaceHistory } from './space';
import { api, ApiError, SmartReport } from './api';
import { clear, h } from './dom';
import { icon } from './icons';
import { getSettings } from './settings';
import { t, locale } from './i18n';

export type WinGroup = 'cpu' | 'mhz' | 'disks' | 'net' | 'procs' | 'gpu';

export interface Sample {
  /** This computer on Windows only: the chosen source, the one that gave each figure, and why one is missing. */
  windows_source?: 'auto' | 'native' | 'pdh';
  source?: Partial<Record<WinGroup, 'direct' | 'counters' | null>>;
  why?: Partial<Record<WinGroup, string>>;
  cpu: [number, number] | null;
  cores: [number, number][];
  mem: { total: number; available: number; free: number; cached: number; swap_total: number; swap_free: number } | null;
  load: { l1: number; l5: number; l15: number; running: number; procs: number } | null;
  uptime: number | null;
  net: { rx: number; tx: number } | null;
  /** Cumulative counters per physical disk: [reads, sectors read, ms reading, writes, sectors written, ms writing, ms doing I/O, in flight]. */
  /** No `c`: the computer does not say what this disk does. */
  disks?: { name: string; c?: number[] }[] | null;
  ifaces?: { name: string; rx: number; tx: number }[] | null;
  /** What every adapter is, and how the total speed was made. */
  nets?: NetFact[];
  net_by?: 'route' | 'physical';
  /** Average current core frequency, MHz (null when the kernel does not report it). */
  cpu_mhz?: number | null;
  /** This computer only: video cards, processor temperature (°C) and the busiest processes. */
  gpus?: GpuSample[];
  cpu_temp?: number | null;
  procs?: ProcSample[];
  /** This computer on Windows: threads of all processes (Linux tells them with the load). */
  threads?: number | null;
  /** A server only: the processes that hold video memory. */
  /** The video cards there are, told while they are not asked for. */
  gpu_cards?: number;
  gpu_procs?: { pid: number; name: string; vram: number | null; gpu: string }[];
  info?: {
    hostname: string | null;
    os: string | null;
    cpu_model: string | null;
    devices?: {
      disks: Record<string, { size: number | null; kind: string; model: string | null }>;
    };
  };
}

export interface NetFact {
  name: string;
  /** Windows: the name of the connection. */
  label?: string | null;
  group: 'physical' | 'bridge' | 'docker' | 'virtual' | 'vpn';
  kind: 'ethernet' | 'wifi' | 'switch_port' | 'cpu_port' | 'bridge' | 'docker_bridge' | 'veth' | 'vlan' | 'bond' | 'tunnel' | 'vpn' | 'virtual';
  state: 'up' | 'down' | 'no_cable' | 'no_link';
  speed_mbit: number | null;
  ips: string[];
  mac: string | null;
  auto_hidden: boolean;
  counted: boolean;
  under: boolean;
}

export interface GpuSample {
  id: string;
  name: string;
  /** Overall load, 0..100 (nvidia-smi / sysfs). */
  util: number | null;
  /** Load per engine type (Windows counters): 3D, Cuda, Compute (DirectCompute), Copy, VideoDecode ... */
  engines: Record<string, number>;
  vram_used: number | null;
  vram_total: number | null;
  temp: number | null;
  power: number | null;
  power_limit: number | null;
  fan: number | null;
  clock: number | null;
}

export interface ProcSample {
  pid: number;
  name: string;
  cpu: number;
  mem: number;
  gpu: number | null;
  vram: number | null;
}

/** A video card at one moment (percentages, no deltas needed). */
export interface GpuPoint {
  id: string;
  d3: number | null;
  compute: number | null;
  copy: number | null;
  video: number | null;
  vram: number | null;
  temp: number | null;
  power: number | null;
}

/** One point of the history, already converted to percentages and rates. */
/** Load of one disk between two samples. */
export interface DiskPoint {
  name: string;
  /** Bytes per second. */
  r: number;
  w: number;
  /** Operations per second. */
  ri: number;
  wi: number;
  /** Share of time the disk was busy, 0..100. `null`: no data (then the other figures mean nothing either). */
  util: number | null;
  queue: number;
  /** Average response time of one operation, ms. */
  resp: number;
}

/** Traffic of one network interface between two samples (bytes per second). */
export interface IfacePoint {
  name: string;
  rx: number;
  tx: number;
}

export interface Point {
  gpus: GpuPoint[];
  cpuTemp: number | null;
  disks: DiskPoint[];
  ifaces: IfacePoint[];
  mhz: number | null;
  dr: number;
  dw: number;
  cpu: number | null;
  cores: number[];
  mem: number | null;
  swap: number | null;
  load: number | null;
  rx: number;
  tx: number;
}

/** History cap: a minute of graph at the fastest rate (100 ms) is 600 points. */
const MAX_POINTS = 700;

/** The part of the history shown on the graphs (about a minute, like the task manager), in the bar, the column and the
 * pane alike: a whole long history squeezed into a graph stops moving to the eye. */
export function windowOf(hist: Point[], intervalSec: number): { pts: Point[]; n: number } {
  const n = Math.max(20, Math.round(60 / Math.max(0.1, intervalSec)) + 1);
  return { pts: hist.slice(-n), n };
}

const pct = (busy: number, total: number): number | null => (total > 0 ? Math.max(0, Math.min(100, (busy / total) * 100)) : null);

export function fmtBytes(n: number): string {
  const u = ['B', 'KB', 'MB', 'GB', 'TB'];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toLocaleString(locale(), { maximumFractionDigits: v >= 100 || i === 0 ? 0 : 1 })} ${u[i]}`;
}

export function fmtRate(n: number): string {
  return `${fmtBytes(n)}/s`;
}

/** Bits per second like in the Windows task manager: 112 kbit/s, 20.7 Mbit/s. */
export function fmtBits(bytesPerSec: number): string {
  const bits = bytesPerSec * 8;
  const u = ['bit/s', 'kbit/s', 'Mbit/s', 'Gbit/s'];
  let v = bits;
  let i = 0;
  while (v >= 1000 && i < u.length - 1) {
    v /= 1000;
    i++;
  }
  return `${v.toLocaleString(locale(), { maximumFractionDigits: v >= 100 || i === 0 ? 0 : 1 })} ${u[i]}`;
}

/** d:hh:mm:ss, the uptime format of the task manager. */
export function fmtDuration(sec: number | null): string {
  if (sec === null) return '—';
  const p = (n: number) => String(Math.floor(n)).padStart(2, '0');
  return `${Math.floor(sec / 86400)}:${p((sec % 86400) / 3600)}:${p((sec % 3600) / 60)}:${p(sec % 60)}`;
}

export function fmtUptime(sec: number | null): string {
  if (sec === null) return '—';
  const d = Math.floor(sec / 86400);
  const hh = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  return d ? `${d} d ${hh} h` : hh ? t('{0} h {1} min', hh, m) : t('{0} min', m);
}

/** Polls the server and keeps the history. One per SSH tab; pauses while the tab is not visible. */
export class MonitorSource {
  history: Point[] = [];
  last: Sample | null = null;
  info: Sample['info'] = undefined;
  error: string | null = null;
  /** The code of `error`. */
  errorCode: string | null = null;
  /** A sample was missed: the last figures are no longer current (`error` comes only when it lasts). */
  stale = false;
  /** Runs while a request is unanswered or failed; when it fires the reason is told instead of the figures. */
  private giveUp = 0;
  private late = 0;
  private reason = '';
  /** Total interval covered by the history, seconds. */
  private listeners = new Set<() => void>();
  private timer = 0;
  private prev: { s: Sample; at: number } | null = null;
  private running = false;
  private stopped = true;
  /** The space on the disks: asked rarely and on its own, so a disk that hangs holds no graph up. */
  readonly space = new SpaceHistory();
  private spaceAt = -Infinity;
  private spaceBusy = false;
  /** The connection the video cards were asked through, while they may still be read there. */
  private gpuSession = '';
  private gpuCheck = 0;
  /** The user paused the graphs (no polling until resumed). */
  paused = false;
  /** Interval set for the server or its folders (ms); `undefined`: the general one. */
  private intervalOverride: number | undefined;
  /** What is monitored: "local", "server:<id>" or "adhoc:<tab>". */
  target = LOCAL_TARGET;

  constructor(
    private session: () => string,
    private active: () => boolean,
    /** The monitor of THIS computer (local terminal tabs) instead of a server. */
    readonly local = false,
    /** The parts of a server sample that are on screen (null: everything); the others are not read on the server. */
    private wants: () => Part[] | null = () => null,
  ) {}

  subscribe(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  /** What the disks read and wrote since the connection (shared by the tabs of the target). */
  io = new DiskSession();

  emit(): void {
    for (const l of this.listeners) l();
  }

  private intervalMs(): number {
    return this.intervalOverride ?? getSettings().monitor_interval_ms;
  }

  /** The connection this target is asked through now; `null` for this computer. */
  currentSession(): string | null {
    return this.local ? null : this.session();
  }

  /** SMART of a disk of this target; `null`: this computer has no such disk to ask. */
  smart(disk: string): Promise<SmartReport | null> {
    return this.local ? api.localDiskSmart(disk) : api.diskSmart(this.session(), disk);
  }

  /** The interval for this server (`undefined`: the general one); applies at once. */
  setIntervalOverride(ms: number | undefined): void {
    if (ms === this.intervalOverride) return;
    this.intervalOverride = ms;
    this.restart();
  }

  get intervalSec(): number {
    return this.intervalMs() / 1000;
  }

  start(): void {
    if (!this.stopped) return;
    this.stopped = false;
    this.error = null;
    void this.tick();
  }

  /** Apply a new interval / pause at once instead of after the current wait. */
  restart(): void {
    window.clearTimeout(this.timer);
    if (!this.stopped) void this.tick();
    this.emit();
  }

  stop(): void {
    this.stopped = true;
    window.clearTimeout(this.timer);
    this.answered();
    this.stopGpu();
  }

  /** Are the video cards of this server on a screen: a monitor tab, or a bar or a column that shows them. */
  private gpuSeen(): boolean {
    return !this.paused && getSettings().monitor_enabled && !document.hidden && this.active() && (this.wants()?.includes('gpu') ?? true);
  }

  /** `nvidia-smi` on the server runs only while its figures are seen: asked for, it is watched and then stopped. */
  private stopGpu(): void {
    window.clearInterval(this.gpuCheck);
    this.gpuCheck = 0;
    const session = this.gpuSession;
    this.gpuSession = '';
    if (session) void api.monitorGpuStop(session).catch(() => {});
  }

  private schedule(): void {
    if (this.stopped) return;
    this.timer = window.setTimeout(() => void this.tick(), Math.max(100, this.intervalMs()));
  }

  /** A request goes out: the server has `patience` to answer it (or one of those that follow). */
  private expect(): void {
    this.late = window.setTimeout(() => this.missed(), Math.max(2000, this.intervalMs()));
    this.giveUp ||= window.setTimeout(() => {
      this.error = this.reason || t('The server does not answer Task Manager.');
      this.emit();
    }, Math.max(10_000, 3 * this.intervalMs()));
  }

  private missed(): void {
    if (this.stale || !this.last) return;
    this.stale = true;
    this.emit();
  }

  /** Nothing is awaited any more: an answer came, or nobody asks. */
  private answered(): void {
    window.clearTimeout(this.late);
    window.clearTimeout(this.giveUp);
    this.giveUp = 0;
    this.reason = '';
  }

  private missingDevices(): boolean {
    const dev = this.info?.devices;
    const l = this.last;
    if (!dev || !l) return false;
    return (l.disks ?? []).some((d) => !(d.name in dev.disks));
  }

  private async tick(): Promise<void> {
    if (this.stopped || this.running) return;
    const idle = this.paused || !getSettings().monitor_enabled || !this.active() || document.hidden || (!this.local && !this.session()); // nobody looks, or no connection to ask through (yet)
    if (idle) {
      this.answered(); // a silence is counted only while something is asked
      return this.schedule();
    }
    this.running = true;
    try {
      // device facts (disk size / model, link speed) are read with the first sample and again when a disk or an
      // interface shows up later (idle disks are hidden at first)
      const wantInfo = !this.info || this.missingDevices();
      const want = this.wants()?.filter((p) => p !== 'space') ?? null;
      const session = this.local ? '' : this.session();
      this.expect();
      if (!this.local && this.gpuSeen()) {
        this.gpuSession = session;
        this.gpuCheck ||= window.setInterval(() => !this.gpuSeen() && this.stopGpu(), 500);
      }
      const s = (this.local ? await api.localMonitorSample(wantInfo) : await api.monitorSample(session, wantInfo, want)) as unknown as Sample;
      // hidden while the answer was on its way
      if (this.gpuSession && (this.stopped || !this.gpuSeen())) this.stopGpu();
      const at = performance.now();
      // another data source: the figures cannot be compared, the graphs start again
      if (this.last && s.windows_source !== this.last.windows_source) {
        this.history = [];
        this.prev = null;
        this.info = undefined;
      }
      if (s.info) this.info = s.info;
      this.answered();
      this.stale = false;
      this.last = s;
      this.error = null;
      this.errorCode = null;
      void this.pollSpace();
      if (this.prev) this.history.push(this.toPoint(this.prev, { s, at }));
      if (this.history.length > MAX_POINTS) this.history.shift();
      this.prev = { s, at };
      this.emit();
    } catch (e) {
      window.clearTimeout(this.late);
      const code = e instanceof ApiError ? e.code : null;
      const message = e instanceof ApiError ? e.message : String(e);
      // nothing could be read of a server that has answered before: it is silent for now (sleep, a bad network)
      const silent = code === 'monitor_no_answer' && this.last !== null;
      const final = code === 'monitor_unavailable' || (code === 'monitor_no_answer' && !silent);
      // a clear break is told at once; a missed sample only when nothing comes for a while (`expect`)
      const broken = final || code === 'connection_lost' || code === 'no_session' || !this.last;
      this.errorCode = code;
      this.reason = silent ? t('The server does not answer Task Manager.') : message;
      if (broken) {
        this.answered();
        this.error = message;
        this.prev = null; // counters are only comparable within one connection
      }
      this.stale = this.last !== null;
      this.emit();
      if (final) {
        this.stopped = true; // not a Linux server: asking again is pointless
        return;
      }
    } finally {
      this.running = false;
    }
    this.schedule();
  }

  private async pollSpace(): Promise<void> {
    const wanted = this.wants()?.includes('space') ?? true;
    const now = performance.now();
    if (!wanted || this.spaceBusy || now - this.spaceAt < SPACE_EVERY) return;
    this.spaceBusy = true;
    this.spaceAt = now;
    try {
      const r = this.local ? await api.localDiskSpace() : await api.diskSpace(this.session());
      this.space.take(r.disks, performance.now());
      this.emit();
    } catch {
      // the monitor itself reports what is wrong with the connection
    } finally {
      this.spaceBusy = false;
    }
  }

  private toPoint(a: { s: Sample; at: number }, b: { s: Sample; at: number }): Point {
    const dt = Math.max(0.05, (b.at - a.at) / 1000);
    const delta = (x: [number, number] | null | undefined, y: [number, number] | null | undefined) => (x && y ? pct(y[0] - x[0], y[1] - x[1]) : null);
    const rate = (x: number | undefined, y: number | undefined) => (x === undefined || y === undefined || y < x ? 0 : (y - x) / dt);
    const m = b.s.mem;
    const ops = (c: number[], o: number[]) => c[0] - o[0] + (c[3] - o[3]);
    const ifaces: IfacePoint[] = (b.s.ifaces ?? []).map((i) => {
      const o = a.s.ifaces?.find((x) => x.name === i.name);
      return { name: i.name, rx: rate(o?.rx, i.rx), tx: rate(o?.tx, i.tx) };
    });
    const disks: DiskPoint[] = (b.s.disks ?? []).map((d) => {
      const o = a.s.disks?.find((x) => x.name === d.name)?.c;
      const c = d.c;
      if (!o || !c || c.some((v, i) => i < 7 && v < o[i])) return { name: d.name, r: 0, w: 0, ri: 0, wi: 0, util: null, queue: 0, resp: 0 };
      return { name: d.name, r: ((c[1] - o[1]) * 512) / dt, w: ((c[4] - o[4]) * 512) / dt, ri: (c[0] - o[0]) / dt, wi: (c[3] - o[3]) / dt, util: Math.min(100, ((c[6] - o[6]) / (dt * 1000)) * 100), queue: c[7], resp: ops(c, o) > 0 ? (c[2] - o[2] + (c[5] - o[5])) / ops(c, o) : 0 };
    });
    const gpus: GpuPoint[] = (b.s.gpus ?? []).map((g) => ({
      id: g.id,
      d3: g.engines['3D'] ?? g.util ?? null,
      // as the Task Manager: the "Cuda" engine; no such engine instance while no process uses CUDA is 0%, and without
      // the Windows counters (no engines at all) the figure is unknown
      compute: g.engines['Cuda'] ?? (Object.keys(g.engines).length ? 0 : null),
      copy: g.engines['Copy'] ?? null,
      video: Math.max(g.engines['VideoDecode'] ?? -1, g.engines['VideoEncode'] ?? -1, g.engines['VideoProcessing'] ?? -1) >= 0 ? Math.max(g.engines['VideoDecode'] ?? 0, g.engines['VideoEncode'] ?? 0, g.engines['VideoProcessing'] ?? 0) : null,
      vram: g.vram_used !== null && g.vram_total ? (g.vram_used / g.vram_total) * 100 : null,
      temp: g.temp,
      power: g.power,
    }));
    // the total speed: the counted adapters only, each by its own counters (one that joins the count brings no jump)
    const counted = b.s.nets && new Set(b.s.nets.filter((n) => n.counted).map((n) => n.name));
    const total = (f: 'rx' | 'tx') => ifaces.reduce((n, i) => n + (counted!.has(i.name) ? i[f] : 0), 0);
    return {
      gpus,
      cpuTemp: b.s.cpu_temp ?? null,
      cpu: delta(a.s.cpu, b.s.cpu),
      cores: b.s.cores.map((c, i) => delta(a.s.cores[i], c) ?? 0),
      mem: m && m.total > 0 ? ((m.total - m.available) / m.total) * 100 : null,
      swap: m && m.swap_total > 0 ? ((m.swap_total - m.swap_free) / m.swap_total) * 100 : null,
      load: b.s.load?.l1 ?? null,
      disks,
      ifaces,
      mhz: b.s.cpu_mhz ?? null,
      dr: disks.reduce((n, d) => n + d.r, 0),
      dw: disks.reduce((n, d) => n + d.w, 0),
      rx: counted ? total('rx') : rate(a.s.net?.rx, b.s.net?.rx),
      tx: counted ? total('tx') : rate(a.s.net?.tx, b.s.net?.tx),
    };
  }
}

// ------------------------------------------------------------------ monitors shared by the tabs

/** Parts of a server sample (each is one or two files of /proc): processor, memory, load average, uptime, network, disks. */
export type Part = 'cpu' | 'mem' | 'load' | 'uptime' | 'net' | 'disks' | 'space' | 'gpu';
/** What the bars of a tab show; the full "Monitor" pane needs everything (null). */

/** The target of the monitor of this computer; servers are "server:<id>" (a quick connection: "adhoc:<tab>"). */
export const LOCAL_TARGET = 'local';

interface Entry {
  name: string;
  /** Connections (one per open tab) through which the target can be asked. */
  sessions: Set<() => string>;
  /** Who looks at the data (bars, columns, panes): the target is polled while one of them is visible, and only the
   * parts the visible ones show are read on the server. */
  watchers: Map<() => boolean, () => Part[] | null>;
  src: MonitorSource | null;
  io: DiskSession;
}

const entries = new Map<string, Entry>();
const targetSubs = new Set<() => void>();
const emitTargets = () => targetSubs.forEach((f) => f());
const entryOf = (key: string): Entry => {
  let e = entries.get(key);
  if (!e) {
    entries.set(key, (e = { name: '', sessions: new Set(), watchers: new Map(), src: null, io: new DiskSession() }));
    listen(e);
  }
  return e;
};
const listen = (e: Entry): void => {
  e.io.onChange = () => e.src?.emit();
  if (e.src) e.src.io = e.io;
};
/** Count the disks from now on (a server: from the connection on), whether a monitor is on screen or not. */
const count = (e: Entry, read: () => ReturnType<typeof readServerIo>): void =>
  e.io.start(
    read,
    () => getSettings().monitor_enabled,
    () => !document.hidden && [...e.watchers.keys()].some((w) => w()),
  );
const drop = (key: string, e: Entry): void => {
  if (key === LOCAL_TARGET || e.sessions.size || e.watchers.size) return;
  e.src?.stop();
  entries.delete(key);
};

/**
 * One monitor per target, not per tab: three tabs of one server (or three scripts on this computer) share one source
 * and one history, so the target is asked once. A tab registers the connection it has to a server; bars, columns and
 * panes `watch` a target and may look at another one than their own tab.
 */
export const monitors = {
  /** A tab connected to a server: the target becomes available. Returns the function that withdraws it. */
  register(key: string, name: string, session: () => string): () => void {
    const e = entryOf(key);
    const first = e.sessions.size === 0;
    e.name = name;
    e.sessions.add(session);
    count(e, () => readServerIo([...e.sessions].map((f) => f())));
    if (first && e.watchers.size) e.src?.start();
    emitTargets();
    return () => {
      e.sessions.delete(session);
      if (!e.sessions.size) {
        e.src?.stop();
        // the tab is closed: its count is not kept
        e.io.stop();
        e.io = new DiskSession();
        listen(e);
        drop(key, e);
      }
      emitTargets();
    };
  },
  /** This computer is counted from the start of the program. */
  countLocal(): void {
    count(entryOf(LOCAL_TARGET), () => api.localDiskIo());
  },
  /** Follow a target; `active` tells whether the viewer is on screen (nobody on screen: no polling). */
  watch(key: string, active: () => boolean, parts: () => Part[] | null = () => null): { src: MonitorSource; release: () => void } {
    const e = entryOf(key);
    e.watchers.set(active, parts);
    e.src ??= new MonitorSource(
      () => [...e.sessions].map((f) => f()).find(Boolean) ?? '',
      () => [...e.watchers.keys()].some((w) => w()),
      key === LOCAL_TARGET,
      () => {
        // the union of what the visible watchers show; one that wants everything (null) makes it everything
        const on = [...e.watchers].filter(([w]) => w()).map(([, p]) => p());
        if (!on.length || on.some((p) => p === null)) return null;
        return [...new Set((on as Part[][]).flat())];
      },
    );
    e.src.target = key;
    listen(e);
    if (key === LOCAL_TARGET || e.sessions.size) e.src.start();
    const src = e.src;
    return {
      src,
      release: () => {
        e.watchers.delete(active);
        drop(key, e);
      },
    };
  },
  /** What can be monitored now: this computer first, then the servers that have a connection. */
  targets(): { key: string; name: string }[] {
    const servers = [...entries].filter(([k, e]) => k !== LOCAL_TARGET && e.sessions.size).map(([key, e]) => ({ key, name: e.name })).sort((a, b) => a.name.localeCompare(b.name));
    return [{ key: LOCAL_TARGET, name: t('This computer') }, ...servers];
  },
  onTargets(fn: () => void): () => void {
    targetSubs.add(fn);
    return () => targetSubs.delete(fn);
  },
};

// ------------------------------------------------------------------ drawing

export const COLORS = { cpu: '#60cdff', mem: '#b4a0ff', swap: '#ff9ac1', rx: '#6ccb5f', tx: '#ffb454', grid: 'rgba(255,255,255,.08)', gpu3d: 'var(--gpu)', cuda: '#f472b6', vram: '#fbbf24', temp: '#f87171' };

export interface Series {
  data: (number | null)[];
  color: string;
  fill?: boolean;
  /** Dashed line (writes / sent data, like in the Windows task manager). */
  dash?: boolean;
}

/** Line / area chart on a canvas (crisp at any DPI). `max` fixed (percent) or auto from the data. */
export function drawChart(canvas: HTMLCanvasElement, series: Series[], opts: { max?: number; grid?: boolean; min?: number; frame?: string; vgrid?: boolean; points?: number } = {}): void {
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth;
  const hgt = canvas.clientHeight;
  if (!w || !hgt) return;
  if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(hgt * dpr)) {
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(hgt * dpr);
  }
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  // a canvas does not understand theme variables: "var(--x)" is looked up here, its fill is "--x-fill"
  const css = (color: string) => (color.startsWith('var(') ? getComputedStyle(canvas).getPropertyValue(color.slice(4, -1)).trim() : color);
  ctx.clearRect(0, 0, w, hgt);
  const maxData = Math.max(0, ...series.flatMap((s) => s.data.map((v) => v ?? 0)));
  const max = opts.max ?? Math.max(opts.min ?? 1, maxData * 1.15);
  if (opts.grid) {
    ctx.strokeStyle = COLORS.grid;
    ctx.lineWidth = 1;
    if (opts.vgrid) {
      for (let i = 1; i < 10; i++) {
        const x = Math.round((w * i) / 10) + 0.5;
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.lineTo(x, hgt);
        ctx.stroke();
      }
    }
    for (const f of opts.vgrid ? [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9] : [0.25, 0.5, 0.75]) {
      const y = Math.round(hgt * (1 - f)) + 0.5;
      ctx.beginPath();
      ctx.moveTo(0, y);
      ctx.lineTo(w, y);
      ctx.stroke();
    }
  }
  // the x scale grows with the history (at least 30 points wide) so that a fresh graph is not squeezed to the edge
  const n = opts.points ?? Math.max(30, ...series.map((s) => s.data.length));
  for (const s of series) {
    const d = s.data;
    if (!d.length) continue;
    const step = w / (n - 1);
    const x0 = w - (d.length - 1) * step; // newest sample at the right edge
    const y = (v: number) => hgt - 1 - (Math.min(v, max) / max) * (hgt - 2);
    ctx.beginPath();
    let started = false;
    d.forEach((v, i) => {
      if (v === null) return;
      const px = x0 + i * step;
      if (!started) {
        ctx.moveTo(px, y(v));
        started = true;
      } else ctx.lineTo(px, y(v));
    });
    ctx.strokeStyle = css(s.color);
    ctx.lineWidth = 1.5;
    ctx.lineJoin = 'round';
    ctx.setLineDash(s.dash ? [4, 3] : []);
    ctx.stroke();
    ctx.setLineDash([]);
    if (s.fill && started) {
      ctx.lineTo(w, hgt);
      ctx.lineTo(x0, hgt);
      ctx.closePath();
      ctx.fillStyle = s.color.startsWith('var(') ? css(s.color.replace(')', '-fill)')) : s.color + '33';
      ctx.fill();
    }
  }
  if (opts.frame) {
    ctx.strokeStyle = css(opts.frame);
    ctx.lineWidth = 1;
    ctx.strokeRect(0.5, 0.5, w - 1, hgt - 1);
  }
}

export const level = (v: number | null, warn = 70, crit = 90): string => (v === null ? '' : v >= crit ? 'crit' : v >= warn ? 'warn' : '');
