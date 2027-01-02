// What the disks have read and written since the connection (for this computer: since the program started). The core
// gives the raw counters; the subtracting happens here, one `DiskSession` per monitored computer. It lives as long as
// a tab is connected: a broken connection does not reset it, a restart of the server does.
import { offButton } from './commandsoff';
import { api, DiskIo, SmartReport } from './api';
import { h, toast } from './dom';
import { locale, t } from './i18n';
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

// ------------------------------------------------------------------ the page of one disk

/** SMART is read when the page of a disk is opened, and not again for this long. */
const SMART_EVERY = 600_000;
/** After a request that failed (no connection just then) it is asked again sooner. */
const SMART_RETRY = 15_000;

interface Smart {
  next: number;
  /** `undefined`: not answered yet. */
  report?: SmartReport | null;
}
/** Per monitored computer (its count of the disks lives as long as the connection), then per disk. */
const smarts = new WeakMap<DiskSession, Map<string, Smart>>();

function smartOf(session: DiskSession, disk: string, read: () => Promise<SmartReport | null>, changed: () => void): Smart {
  let disks = smarts.get(session);
  if (!disks) smarts.set(session, (disks = new Map()));
  let e = disks.get(disk);
  if (!e) disks.set(disk, (e = { next: 0 }));
  const entry = e;
  if (Date.now() >= entry.next) {
    entry.next = Date.now() + SMART_EVERY;
    read().then(
      (r) => {
        entry.report = r;
        if (r?.why === 'off') entry.next = Date.now() + SMART_RETRY / 5;
        changed();
      },
      () => {
        entry.next = Date.now() + SMART_RETRY;
        entry.report ??= null;
        changed();
      },
    );
  }
  return entry;
}

function whyLine(r: SmartReport): string {
  switch (r.why) {
    case 'off':
      return t('Running commands on this server is turned off.');
    case 'root':
      return t('Over the whole life of the disk: root is needed.');
    case 'tools':
      return t('Over the whole life of the disk: smartmontools 7.0 or newer is needed.');
    case 'asleep':
      return t('The disk is asleep: it is not woken for this.');
    case 'silent':
      return t('The disk does not tell all of it.');
    case 'commands':
      return t('No commands can be run over this login.');
    default:
      return '';
  }
}

export interface IoTable {
  el: HTMLElement;
  update: (session: DiskSession, figures: IoFigures | null, uptime: number | null, disk: string, read: () => Promise<SmartReport | null>) => void;
}

/** "Read and written" of the page of one disk: this session, since the computer started, over the life of the disk. */
export function ioTable(local: boolean, commands: () => string | null): IoTable {
  const testid = 'md-disk-session';
  let current: DiskSession | null = null;
  let again: () => void = () => {};
  const heads = [t('Data read'), t('Data written'), t('Time'), t('Average')];
  const row = (id: string, label: string) => {
    // in a narrow window a row is a block of its own, and each figure says what it is
    const cells = heads.map((title, i) => h('span', { class: 'io-v', 'data-label': title, 'data-testid': `${testid}-${id}${['read', 'written', 'time', 'avg'][i]}` }, '—'));
    const name = h('span', { class: 'io-name' }, label);
    return { el: h('div', { class: 'io-row' }, name, ...cells), cells };
  };
  const now = row('', t('This session'));
  const boot = row('boot-', local ? t('Since this computer started') : t('Since the server started'));
  const life = row('life-', t('Over the life of the disk'));
  const head = h('div', { class: 'io-row io-head' }, h('span'), ...heads.map((title) => h('span', {}, title)));
  const grid = h('div', { class: 'io-grid' }, head, now.el, boot.el, life.el);
  const why = h('span', { 'data-testid': `${testid}-why` });
  const command = h('code', { 'data-testid': `${testid}-install` });
  const copy = h('button', { type: 'button', class: 'sp-reset', onclick: () => void navigator.clipboard.writeText(command.textContent ?? '').then(() => toast(t('Copied'))) }, t('Copy'));
  const install = h('span', { class: 'io-install' }, command, copy);
  const to = offButton(commands);
  const note = h('div', { class: 'muted sp-boot io-why' }, why, install, to);
  const none = h('div', { class: 'muted', 'data-testid': `${testid}-none` }, t('No data'));
  const gone = h('div', { class: 'muted sp-boot', 'data-testid': `${testid}-gone` });
  const reset = h('button', { type: 'button', class: 'sp-reset', 'data-testid': `${testid}-reset`, title: t('Count this session anew, for all disks'), onclick: () => (current?.reset(), again()) }, t('Reset session'));
  const el = h('div', { class: 'sp-session', 'data-testid': testid }, h('div', { class: 'sp-session-head' }, h('div', { class: 'sp-sec' }, t('Read and written')), reset), h('div', { class: 'io-box' }, grid), note, gone, none);
  const set = (node: HTMLElement, text: string, title = '') => {
    if (node.textContent !== text) node.textContent = text;
    if (node.title !== title) node.title = title;
  };
  const speed = (read: number, written: number, seconds: number) => (seconds < 1 ? '—' : `↓ ${fmtRate(read / seconds)}  ↑ ${fmtRate(written / seconds)}`);
  const bytes = (v: number | null | undefined) => (v === undefined ? '…' : v === null ? '—' : fmtBytes(v));
  const update: IoTable['update'] = (session, f, uptime, disk, read) => {
    current = session;
    again = () => update(session, session.devices([disk]), uptime, disk, read);
    const s = smartOf(session, disk, read, () => again());
    const r = s.report;
    const pending = r === undefined;
    none.style.display = f ? 'none' : '';
    reset.style.display = f ? '' : 'none';
    for (const x of [now.el, boot.el]) x.style.visibility = f ? '' : 'hidden';
    if (f) {
      const ms = Math.max(0, Date.now() - f.since);
      [fmtBytes(f.read), fmtBytes(f.written), duration(ms), speed(f.read, f.written, ms < 1000 ? 0 : ms / 1000)].forEach((v, i) => set(now.cells[i], v));
      [fmtBytes(f.bootRead), fmtBytes(f.bootWritten), uptime === null ? '—' : fmtUptime(uptime), uptime === null ? '—' : speed(f.bootRead, f.bootWritten, uptime)].forEach((v, i) => set(boot.cells[i], v));
    }
    set(life.cells[0], bytes(pending ? undefined : r?.read));
    set(life.cells[1], bytes(pending ? undefined : r?.written));
    const hours = r?.hours;
    set(
      life.cells[2],
      pending ? '…' : hours === null || hours === undefined ? '—' : t('{0} h', hours.toLocaleString(locale())),
      r?.bad_hours ? t('The disk reports 0 hours beside written data: its counter of hours is not to be believed.') : hours === null || hours === undefined ? '' : t('Hours powered on. Some disks do not count the time they sleep.'),
    );
    set(life.cells[3], '—');
    set(why, r ? whyLine(r) : '');
    to.style.display = r?.why === 'off' ? '' : 'none';
    set(command, r?.install ?? '');
    install.style.display = r?.install ? '' : 'none';
    note.style.display = why.textContent ? '' : 'none';
    const lines = f?.gone ? [t('The disk is disconnected: the last values are shown.')] : [];
    gone.style.display = lines.length ? '' : 'none';
    set(gone, lines.join('\n'));
  };
  return { el, update };
}
