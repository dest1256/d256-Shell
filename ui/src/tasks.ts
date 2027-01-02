// The processes of one target for the task manager: asked only while the manager is on screen.
import { api } from './api';
import type { TaskFacts, TaskOutcome, TaskSnapshot, TaskTarget } from './api';
import { MonitorSource } from './monitor';

export interface Proc {
  pid: number;
  ppid: number;
  /** When it started, as the system counts: a string (too big for a number on Windows). */
  start: string;
  began: number | null;
  name: string;
  user: string;
  cmd: string | null;
  exe: string | null;
  ctr: string | null;
  kind: TaskFacts['kind'];
  desc: string | null;
  critical: boolean;
  noaccess: boolean;
  /** An account of this computer (Windows). */
  local: boolean;
  state: string;
  cpu: number | null;
  mem: number;
  threads: number;
  prio: number;
  nice: number;
  r: number | null;
  w: number | null;
  handles: number | null;
  /** The title of its window (Windows): an application. */
  window: string | null;
  gpu: number | null;
  vram: number | null;
  /** Appeared while the list was watched: shown as new for a while. */
  fresh: boolean;
  /** Ended: shown for one more interval. */
  dead: boolean;
}

export interface History {
  cpu: (number | null)[];
  mem: number[];
  io: (number | null)[];
}

const push = <T>(list: T[], v: T) => {
  list.push(v);
  if (list.length > 60) list.shift();
};

/** A second of the view-only mode (no commands): over SFTP every process is a file of its own. */
const VIEW_ONLY_MS = 5000;
/** How long a new process stays marked. */
const FRESH_MS = 4000;

export class TaskSource {
  procs: Proc[] = [];
  os: 'linux' | 'windows' = 'linux';
  /** False: only looking. */
  actions = true;
  /** Commands are turned off for this server. */
  off = false;
  cores = 1;
  ram = 0;
  error: string | null = null;
  /** A list has arrived. */
  ready = false;
  /** Two samples have been taken: shares and rates, which are differences, are there where the system tells them. */
  measured = false;
  /** The figures of the processes whose graphs were looked at, from then on. */
  private tracked = new Map<string, History>();
  private facts = new Map<string, TaskFacts>();
  private born = new Map<string, number>();
  private timer = 0;
  private asking = false;
  private due = 0;
  private asked = false;
  private session = '';
  private listeners = new Set<() => void>();

  constructor(
    readonly monitor: MonitorSource,
    /** Null: this computer. */
    private sessionId: (() => string) | null,
    private visible: () => boolean,
  ) {}

  get local(): boolean {
    return !this.sessionId;
  }

  subscribe(f: () => void): () => void {
    this.listeners.add(f);
    return () => this.listeners.delete(f);
  }

  private emit(): void {
    this.listeners.forEach((f) => f());
  }

  start(): void {
    if (!this.timer) this.timer = window.setInterval(() => void this.tick(), 200);
    this.due = 0;
    void this.tick();
  }

  dispose(): void {
    clearInterval(this.timer);
    this.timer = 0;
    this.stop();
  }

  /** At once, after an action. */
  refresh(): void {
    this.due = 0;
    void this.tick();
  }

  /** The list is on no screen: the command on the server ends. */
  private stop(): void {
    if (!this.asked) return;
    this.asked = false;
    if (this.session) void api.tasksStop(this.session).catch(() => undefined);
  }

  private async tick(): Promise<void> {
    if (!this.visible() || document.hidden) return this.stop();
    if (this.asking || (this.monitor.paused && this.ready) || performance.now() < this.due) return;
    const session = this.sessionId?.() ?? '';
    // another connection (reconnected), or asked again after a stop: everything anew
    const full = !this.asked || session !== this.session;
    this.session = session;
    this.asking = true;
    const began = performance.now();
    try {
      const s = await api.tasksSample(this.sessionId ? session : null, full);
      this.asked = true;
      this.measured = !full;
      this.error = null;
      this.take(s);
      // the second sample follows soon: only it has shares of the processor
      const every = this.actions ? Math.max(500, this.monitor.intervalSec * 1000) : VIEW_ONLY_MS;
      this.due = began + (full ? Math.min(every, 1000) : every) - 50;
    } catch (e) {
      this.error = (e as Error).message;
      this.asked = false;
      this.due = began + 3000;
    } finally {
      this.asking = false;
      this.emit();
    }
  }

  private take(s: TaskSnapshot): void {
    this.os = s.os;
    this.actions = s.actions;
    this.off = s.off;
    this.cores = s.cores;
    this.ram = s.ram;
    if (s.full) this.facts.clear();
    for (const f of s.facts) this.facts.set(`${f.pid}:${f.start}`, f);
    const now = performance.now();
    const was = new Map(this.procs.filter((p) => !p.dead).map((p) => [`${p.pid}:${p.start}`, p]));
    // video memory of a server: of nvidia-smi, which the monitor already runs
    const vram = new Map((this.monitor.last?.gpu_procs ?? []).map((g) => [g.pid, g.vram]));
    const first = !this.ready || s.full;
    const list: Proc[] = s.procs.map((r) => {
      const key = `${r.pid}:${r.start}`;
      const f = this.facts.get(key);
      if (!was.delete(key) && !first) this.born.set(key, now);
      const born = this.born.get(key);
      if (born !== undefined && now - born > FRESH_MS) this.born.delete(key);
      return {
        ...r,
        began: f?.began ?? null,
        name: f?.name ?? String(r.pid),
        user: f?.user ?? '',
        cmd: f?.cmd ?? null,
        exe: f?.exe ?? null,
        ctr: f?.ctr ?? null,
        kind: f?.kind ?? '',
        desc: f?.desc ?? null,
        critical: f?.critical ?? false,
        noaccess: f?.noaccess ?? false,
        local: f?.local ?? false,
        handles: r.handles ?? null,
        window: r.window ?? null,
        gpu: r.gpu ?? null,
        vram: r.vram ?? vram.get(r.pid) ?? null,
        fresh: this.born.has(key),
        dead: false,
      };
    });
    if (!first) for (const p of was.values()) list.push({ ...p, dead: true, fresh: false, cpu: 0, r: 0, w: 0 });
    this.procs = list;
    this.ready = true;
    for (const [key, hist] of this.tracked) {
      const p = list.find((x) => !x.dead && `${x.pid}:${x.start}` === key);
      if (!p) continue;
      push(hist.cpu, p.cpu);
      push(hist.mem, p.mem);
      push(hist.io, p.r === null && p.w === null ? null : (p.r ?? 0) + (p.w ?? 0));
    }
  }

  track(key: string): History {
    let hist = this.tracked.get(key);
    if (!hist) {
      hist = { cpu: [], mem: [], io: [] };
      this.tracked.set(key, hist);
      // only the last ones looked at are followed
      if (this.tracked.size > 16) this.tracked.delete(this.tracked.keys().next().value!);
    }
    return hist;
  }

  /** Where actions go: the session of the server, or null for this computer. */
  get target(): string | null {
    return this.sessionId?.() ?? null;
  }

  affinity(pid: number): Promise<{ affinity: string | null }> {
    return api.tasksAffinity(this.sessionId?.() ?? null, pid);
  }
}

/** The user as the tables show it: an account of this computer without the computer's name. */
export const shortUser = (p: Proc): string => (p.local ? p.user.slice(p.user.indexOf('\\') + 1) : p.user);

/** Looks like a password or a key: hidden until asked for. */
const SECRET = /((?:--?(?:api-?key|token|pass(?:word|wd)?|requirepass|secret)[= ])|(?:(?:PASS|PASSWORD|TOKEN|SECRET|KEY)[A-Z_]*=)|(?::\/\/[^/\s:@]+:(?=[^/\s@]+@)))([^\s@]+)/gi;

export const masked = (cmd: string): string => cmd.replace(SECRET, '$1••••••');
export const hasSecret = (cmd: string | null): boolean => !!cmd && masked(cmd) !== cmd;

/** The processes under `p` (a child cannot be older than its parent: numbers are reused). */
export function descendants(all: Proc[], p: Proc): Proc[] {
  const kids = childrenOf(all);
  const out: Proc[] = [];
  const walk = (x: Proc) => {
    for (const k of kids.get(x.pid) ?? []) {
      if (out.includes(k) || k === p) continue;
      out.push(k);
      walk(k);
    }
  };
  walk(p);
  return out;
}

/** The living children of every process. */
export function childrenOf(all: Proc[]): Map<number, Proc[]> {
  const by = new Map(all.map((p) => [p.pid, p]));
  const out = new Map<number, Proc[]>();
  for (const p of all) {
    const parent = by.get(p.ppid);
    if (!parent || parent === p || BigInt(parent.start) > BigInt(p.start)) continue;
    const list = out.get(parent.pid);
    if (list) list.push(p);
    else out.set(parent.pid, [p]);
  }
  return out;
}
