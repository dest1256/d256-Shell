// What the disks have read and written since the connection (for this computer: since the program started). The core
// gives the raw counters; the subtracting happens here, one `DiskSession` per monitored computer. It lives as long as
// a tab is connected: a broken connection does not reset it, a restart of the server does.
import { api, DiskIo } from './api';
import { h } from './dom';
import { t } from './i18n';
import { fmtBytes, fmtRate, fmtUptime } from './monitor';

/** A 32-bit kernel counts sectors in 32 bits (some routers). */
const WRAP = 2 ** 32;
/** More than this between two readings (1 TB) is no overflow: the counter has started anew. */
const WRAP_STEP = 2 ** 31;

/** Reading this often while somebody looks, and this often otherwise (an overflow or a pulled disk is noticed). */
const SEEN_EVERY = 3_000;
const UNSEEN_EVERY = 30_000;

interface Disk {
  /** The counters of the last reading, in the units of the core. */
  r: number;
  w: number;
  /** Bytes since `since`. */
  read: number;
  written: number;
  since: number;
  gone: boolean;
  total: boolean;
  /** Bytes since the computer started. */
  bootRead: number;
  bootWritten: number;
}

export interface IoFigures {
  read: number;
  written: number;
  bootRead: number;
  bootWritten: number;
  since: number;
  gone: boolean;
}

/** How far a counter went. A counter that went back has started anew (the disk was plugged in again): nothing is added,
 * unless it can only be a 32-bit sector counter that ran over. */
function step(before: number, now: number, unit: number): number {
  if (now >= before) return now - before;
  const over = now + WRAP - before;
  return unit === 512 && before < WRAP && over < WRAP_STEP ? over : 0;
}

function sum(list: Disk[]): IoFigures | null {
  if (!list.length) return null;
  const out: IoFigures = { read: 0, written: 0, bootRead: 0, bootWritten: 0, since: Infinity, gone: false };
  for (const d of list) {
    out.read += d.read;
    out.written += d.written;
    out.bootRead += d.bootRead;
    out.bootWritten += d.bootWritten;
    out.since = Math.min(out.since, d.since);
    out.gone ||= d.gone;
  }
  return out;
}

export class DiskSession {
  private disks = new Map<string, Disk>();
  private boot: string | null = null;
  private since = 0;
  private timer = 0;
  private busy = false;
  private readAt = 0;
  private started = 0;
  /** Counts up with every change (a screen draws again when it differs). */
  version = 0;
  onChange: () => void = () => {};

  take(io: DiskIo, now: number): void {
    // another start of the server: its counters began again, and so does the count
    if (io.boot && this.boot && io.boot !== this.boot) this.disks.clear();
    if (io.boot) this.boot = io.boot;
    if (!this.disks.size) this.since = now;
    const here = new Set<string>();
    for (const x of io.disks) {
      here.add(x.n);
      let d = this.disks.get(x.n);
      if (!d) {
        // counted from the moment it appears
        d = { r: x.r, w: x.w, read: 0, written: 0, since: now, gone: false, total: x.p, bootRead: 0, bootWritten: 0 };
        this.disks.set(x.n, d);
      } else if (!d.gone) {
        d.read += step(d.r, x.r, io.unit) * io.unit;
        d.written += step(d.w, x.w, io.unit) * io.unit;
      }
      d.gone = false;
      d.r = x.r;
      d.w = x.w;
      d.bootRead = x.r * io.unit;
      d.bootWritten = x.w * io.unit;
    }
    // a disk that was pulled keeps what it had
    for (const [name, d] of this.disks) if (!here.has(name)) d.gone = true;
    this.version++;
    this.onChange();
  }

  /** "Reset": count from now. */
  reset(now = Date.now()): void {
    this.since = now;
    for (const [name, d] of this.disks) {
      if (d.gone) this.disks.delete(name);
      else Object.assign(d, { read: 0, written: 0, since: now });
    }
    this.version++;
    this.onChange();
  }

  /** The devices together (a card, a disk page); `null` when one of them is not known. */
  devices(names: string[]): IoFigures | null {
    const list = names.map((n) => this.disks.get(n));
    return list.some((d) => !d) ? null : sum(list as Disk[]);
  }

  /** All physical disks: partitions and volumes on them are not counted a second time. */
  total(): IoFigures | null {
    const out = sum([...this.disks.values()].filter((d) => d.total));
    if (out) out.since = this.since;
    return out;
  }

  /** Physical disks that were pulled during the session. */
  pulled(): [string, IoFigures][] {
    return [...this.disks].filter(([, d]) => d.total && d.gone).map(([n, d]) => [n, sum([d])!]);
  }

  /** Read now and then from here on; `read` gives `null` when there is nothing to read. */
  start(read: () => Promise<DiskIo | null>, wanted: () => boolean, seen: () => boolean): void {
    if (this.timer) return;
    this.started = Date.now();
    const tick = async () => {
      if (this.busy || !wanted()) return;
      const now = Date.now();
      // the first reading is the starting point: asked for every second until it comes (for a while)
      const every = !this.since ? (now - this.started < 30_000 ? 0 : UNSEEN_EVERY / 3) : seen() ? SEEN_EVERY : UNSEEN_EVERY;
      if (now - this.readAt < every) return;
      this.busy = true;
      this.readAt = now;
      try {
        const io = await read();
        if (io && this.timer) this.take(io, Date.now());
      } catch {
        // no connection just now, or a computer without these counters: what is known stays
      } finally {
        this.busy = false;
      }
    };
    this.timer = window.setInterval(() => void tick(), 1000);
    void tick();
  }

  stop(): void {
    window.clearInterval(this.timer);
    this.timer = 0;
  }
}

export const readServerIo = async (sessions: string[]): Promise<DiskIo | null> => {
  // several tabs of one server: one of their connections may be broken
  for (const id of new Set(sessions.filter(Boolean))) {
    try {
      return await api.diskIo(id);
    } catch {
      // the next one
    }
  }
  return null;
};

// ------------------------------------------------------------------ drawing

const duration = (ms: number): string => (ms < 60_000 ? t('{0} s', String(Math.floor(ms / 1000))) : fmtUptime(ms / 1000));

/** "↓ 12.4 GB  ↑ 3.1 GB this session" of a card. */
export function cardIoText(session: DiskSession, devices: string[] | undefined): string {
  const f = devices?.length ? session.devices(devices) : null;
  if (!f) return t('This session: no data');
  const text = t('↓ {0}  ↑ {1} this session', fmtBytes(f.read), fmtBytes(f.written));
  return f.gone ? `${text} · ${t('disconnected')}` : text;
}

/** The "This session" block of the disk space page and of the page of one disk. */
export function sessionBlock(testid: string, local: boolean): { el: HTMLElement; update: (session: DiskSession, figures: IoFigures | null, pulled?: [string, IoFigures][]) => void } {
  let current: DiskSession | null = null;
  const value = (id: string, label: string) => {
    const v = h('div', { class: 'tm-sv', 'data-testid': `${testid}-${id}` });
    return { el: h('div', { class: 'tm-stat' }, h('div', { class: 'tm-sl' }, label), v), v };
  };
  const read = value('read', t('Data read'));
  const written = value('written', t('Data written'));
  const time = value('time', t('Over'));
  const avg = value('avg', t('Average speed'));
  const grid = h('div', { class: 'sp-sum' }, read.el, written.el, time.el, avg.el);
  const none = h('div', { class: 'muted', 'data-testid': `${testid}-none` }, t('No data'));
  const boot = h('div', { class: 'muted sp-boot', 'data-testid': `${testid}-boot` });
  const gone = h('div', { class: 'muted sp-boot', 'data-testid': `${testid}-gone` });
  const reset = h('button', { type: 'button', class: 'sp-reset', 'data-testid': `${testid}-reset`, title: t('Count this session anew, for all disks'), onclick: () => current?.reset() }, t('Reset to zero'));
  const el = h('div', { class: 'sp-session', 'data-testid': testid }, h('div', { class: 'sp-session-head' }, h('div', { class: 'sp-sec' }, t('This session')), reset), grid, boot, gone, none);
  return {
    el,
    update(session, f, pulled = []) {
      current = session;
      none.style.display = f ? 'none' : '';
      for (const x of [grid, boot, reset]) x.style.display = f ? '' : 'none';
      gone.style.display = 'none';
      if (!f) return;
      const ms = Math.max(0, Date.now() - f.since);
      const set = (node: HTMLElement, text: string) => {
        if (node.textContent !== text) node.textContent = text;
      };
      set(read.v, fmtBytes(f.read));
      set(written.v, fmtBytes(f.written));
      set(time.v, duration(ms));
      set(avg.v, ms < 1000 ? '—' : `↓ ${fmtRate(f.read / (ms / 1000))}  ↑ ${fmtRate(f.written / (ms / 1000))}`);
      set(boot, local ? t('Since this computer started: read {0}, written {1}', fmtBytes(f.bootRead), fmtBytes(f.bootWritten)) : t('Since the server started: read {0}, written {1}', fmtBytes(f.bootRead), fmtBytes(f.bootWritten)));
      const lines = [...(f.gone && !pulled.length ? [t('The disk is disconnected: the last values are shown.')] : []), ...pulled.map(([name, p]) => `${name} · ${t('disconnected')}: ↓ ${fmtBytes(p.read)}  ↑ ${fmtBytes(p.written)}`)];
      gone.style.display = lines.length ? '' : 'none';
      set(gone, lines.join('\n'));
    },
  };
}
