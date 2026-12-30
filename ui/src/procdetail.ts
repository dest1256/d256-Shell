// Everything known of one process, for the lower panel and the properties windows. A page is asked for only while it
// is on screen. Names, paths and variables are chosen by others: everything goes in as text.
import { api } from './api';
import type { TaskConn, TaskDetails } from './api';
import { h, patch, setText } from './dom';
import { t, locale } from './i18n';
import { COLORS, drawChart, fmtBytes, fmtRate } from './monitor';
import { hasSecret, masked, Proc, TaskSource } from './tasks';

export type Page = 'gen' | 'graph' | 'thr' | 'mod' | 'files' | 'net' | 'mem' | 'env' | 'perm';

const pages = (): [Page, string][] => [
  ['gen', t('General')],
  ['graph', t('Graphs')],
  ['thr', t('Threads')],
  ['mod', t('Modules')],
  ['files', t('Files')],
  ['net', t('Network')],
  ['mem', t('Memory')],
  ['env', t('Variables')],
  ['perm', t('Permissions')],
];

/** How often a page is asked for again. */
const EVERY = 2000;

/** A variable whose value is not shown until asked for. */
const SECRET_NAME = /(pass|secret|token|key|auth|cred|cookie|session)/i;

export const threadState = (s: string): string =>
  ({ run: t('Running|thread'), sleep: t('Sleeping'), disk: t('Waiting for the disk'), stop: t('Suspended'), zombie: t('Zombie'), idle: t('Idle') })[s] ?? s;

const memoryName = (code: string): string =>
  ({ resident: t('Resident'), private: t('Private'), shared: t('Shared'), committed: t('Committed'), virtual: t('Virtual'), swapped: t('Swapped'), peak: t('Peak') })[code] ?? code;

const fileKind = (k: string): string => ({ file: t('File'), folder: t('Folder'), socket: t('Socket'), pipe: t('Pipe'), device: t('Device') })[k] ?? t('Other');

const share = (v: number) => `${v.toLocaleString(locale(), { maximumFractionDigits: v < 10 ? 1 : 0 })} %`;

export interface DetailHost {
  src: TaskSource;
  /** The priority as the list shows it. */
  priority: (p: Proc) => string;
  started: (p: Proc) => string;
  /** Hidden words of this process are shown (shared with the list). */
  shown: (p: Proc) => boolean;
  toggleShown: (p: Proc) => void;
  /** Draw again: something has arrived. */
  redraw: () => void;
}

export class ProcDetail {
  readonly el = h('div', { class: 'tk-detail' });
  private tabs = h('div', { class: 'tk-dtabs' });
  private title = h('span', { class: 'muted tk-dname' });
  private gone = h('div', { class: 'tk-banner', 'data-testid': 'tk-exited' });
  private body = h('div', { class: 'tk-dbody', 'data-testid': 'tk-detail' });
  /** The process as it was last seen. */
  private proc: Proc | null = null;
  private data: TaskDetails | null = null;
  private conns: TaskConn[] | null = null;
  /** Processor time of threads at the question before, for their shares. */
  private before = new Map<number, number>();
  private shares = new Map<number, number>();
  private beforeAt = 0;
  private asked = 0;
  private busy = false;
  private ended = false;
  private drawn = '';
  private charts: HTMLCanvasElement[] = [];

  constructor(
    private host: DetailHost,
    public page: Page,
    private choose: (p: Page) => void,
  ) {
    this.el.append(this.tabs, this.gone, this.body);
    setText(this.gone, t('The process has exited. What was known last is shown.'));
  }

  /** `live`: the process if it is still there; `last`: what was chosen. */
  show(key: string, live: Proc | undefined): void {
    const same = this.proc && `${this.proc.pid}:${this.proc.start}` === key;
    if (!same) {
      this.proc = live ?? null;
      this.data = this.conns = null;
      this.before.clear();
      this.shares.clear();
      this.asked = 0;
      this.ended = false;
      this.drawn = '';
    }
    if (live) this.proc = live;
    else if (this.proc && this.host.src.ready) this.ended = true;
    this.gone.hidden = !this.ended;
    setText(this.title, this.proc ? `${this.proc.name} · PID ${this.proc.pid}` : '');
    this.drawTabs();
    this.draw();
    if (this.proc && !this.ended) void this.ask();
  }

  private drawTabs(): void {
    patch(this.tabs, [
      ...pages().map(([id, label]) =>
        h('button', { type: 'button', 'data-key': id, class: id === this.page ? 'on' : '', 'data-testid': `tk-page-${id}`, onclick: () => this.turn(id) }, label),
      ),
      h('span', { class: 'tk-grow', 'data-key': 'grow' }),
    ]);
    if (this.title.parentElement !== this.tabs) this.tabs.append(this.title);
  }

  private turn(id: Page): void {
    this.page = id;
    this.data = this.conns = null;
    this.asked = 0;
    this.drawn = '';
    this.choose(id);
    this.host.redraw();
  }

  private async ask(): Promise<void> {
    const p = this.proc!;
    const page = this.page;
    if (page === 'graph' || this.busy || performance.now() - this.asked < EVERY) return;
    this.busy = true;
    this.asked = performance.now();
    const session = this.host.src.target;
    const same = () => this.page === page && this.proc?.pid === p.pid && this.proc.start === p.start;
    try {
      if (page === 'net') {
        const got = (await api.tasksConnections(session)).connections;
        if (same() && got) this.conns = got.list.filter((c) => c.pid === p.pid);
      } else {
        const got = (await api.tasksDetails(session, p.pid, p.start, page)).details;
        if (same() && got) {
          if (got.gone) this.ended = true;
          else {
            this.count(got);
            this.data = got;
          }
        }
      }
    } catch {
      // the list says what is wrong with the connection; asked again with the next list
    } finally {
      this.busy = false;
      if (!same() || (page === 'net' ? this.conns : this.data)) this.host.redraw();
      else this.asked -= EVERY / 2;
    }
  }

  private count(d: TaskDetails): void {
    if (this.page !== 'thr') return;
    const now = performance.now();
    const passed = now - this.beforeAt;
    const cores = this.host.src.cores || 1;
    this.shares.clear();
    for (const th of d.threads) {
      const was = this.before.get(th.tid);
      if (was !== undefined && passed > 0) this.shares.set(th.tid, Math.max(0, ((th.time_ms - was) / passed / cores) * 100));
    }
    this.before = new Map(d.threads.map((th) => [th.tid, th.time_ms]));
    this.beforeAt = now;
  }

  private draw(): void {
    const p = this.proc;
    if (!p) return this.note(t('Select a process.'));
    if (this.page === 'graph') return this.graphs(p);
    if (this.page === 'net') {
      if (!this.conns) return this.note(t('Reading…'));
      return this.table(
        ['net', t('Protocol'), t('Local address'), t('Remote address'), t('State')].slice(1),
        this.conns.map((c, i) => [`${c.proto}${c.local}${c.remote}${i}`, c.proto, c.local, c.remote || '—', c.state]),
      );
    }
    const d = this.data;
    if (this.page === 'gen') return this.general(p, d);
    if (!d) return this.note(t('Reading…'));
    if (d.denied) return this.note(`🔒 ${t('Not enough rights to see this.')}`);
    switch (this.page) {
      case 'thr':
        return this.table(
          ['TID', t('CPU'), t('State'), this.host.src.os === 'windows' ? t('Start address') : t('Name')],
          d.threads.map((th) => {
            const s = this.shares.get(th.tid);
            return [String(th.tid), String(th.tid), s === undefined || s < 0.05 ? '' : share(s), threadState(th.state), th.name];
          }),
        );
      case 'mod':
        return this.table([t('Module'), t('Size'), t('Path')], d.modules.map((m) => [m.path, m.name, fmtBytes(m.size), m.path]));
      case 'files': {
        const fd = d.files.some((f) => f.fd);
        return this.table(
          [...(fd ? ['fd'] : []), t('Type'), t('Path')],
          d.files.map((f) => [f.fd + f.path, ...(fd ? [f.fd] : []), fileKind(f.kind), f.path]),
        );
      }
      case 'mem':
        return this.pairs(d.memory.map(([c, v]) => [memoryName(c), fmtBytes(v)]));
      case 'env': {
        const all = this.host.shown(p);
        const hidden = (k: string, v: string) => SECRET_NAME.test(k) || hasSecret(`${k}=${v}`);
        const any = d.env.some(([k, v]) => hidden(k, v));
        return this.table(
          [t('Name'), t('Value')],
          d.env.map(([k, v], i) => [`${k}${i}`, k, !all && hidden(k, v) ? '••••••' : v]),
          any ? this.secretButton(p) : null,
        );
      }
      default:
        return this.pairs(this.permissions(d));
    }
  }

  private permissions(d: TaskDetails): [string, string][] {
    const yes = (v: string) => (v === '1' ? t('Yes') : t('No'));
    const levels: Record<string, string> = { untrusted: t('Untrusted'), low: t('Low'), medium: t('Medium'), high: t('High'), system: t('System') };
    const out: [string, string][] = [];
    const on: string[] = [];
    const off: string[] = [];
    for (const { code, value } of d.perm) {
      if (code.startsWith('privilege:')) (value === '1' ? on : off).push(code.slice(10));
      else if (code === 'user') out.push([t('User'), value]);
      else if (code === 'group') out.push([t('Group'), value]);
      else if (code === 'groups') out.push([t('Groups'), value]);
      else if (code === 'capabilities') out.push([t('Capabilities'), value || '—']);
      else if (code === 'namespaces') out.push([t('Own namespaces'), value || '—']);
      else if (code === 'seccomp') out.push(['seccomp', value === '0' ? t('No') : t('Yes')]);
      else if (code === 'nnp') out.push(['no_new_privs', yes(value)]);
      else if (code === 'integrity') out.push([t('Integrity level'), levels[value] ?? value]);
      else if (code === 'elevated') out.push([t('Elevated'), yes(value)]);
      else out.push([code, value]);
    }
    if (on.length || off.length) out.push([t('Privileges'), on.join(', ') || '—'], [t('Privileges that are off'), off.join(', ') || '—']);
    return out;
  }

  private general(p: Proc, d: TaskDetails | null): void {
    const windows = this.host.src.os === 'windows';
    const parent = this.host.src.procs.find((x) => x.pid === p.ppid && !x.dead);
    const locked = `🔒 ${t('no rights')}`;
    const missing = !d ? '…' : p.noaccess || d.denied ? locked : '—';
    const cmd = p.cmd === null ? null : this.host.shown(p) ? p.cmd : masked(p.cmd);
    const rows: [string, string][] = [
      [t('Name'), p.name],
      [t('Description'), p.desc ?? ''],
      ['PID', String(p.pid)],
      [t('Parent'), parent ? `${parent.name} (${parent.pid})` : p.ppid ? String(p.ppid) : ''],
      [t('Status'), threadState(p.state === 'stop' ? 'stop' : p.state === 'zombie' ? 'zombie' : p.state === 'disk' ? 'disk' : p.state === 'idle' ? 'idle' : p.state === 'sleep' ? 'sleep' : 'run')],
      [t('User'), p.user || locked],
      [t('Path'), p.exe ?? (p.noaccess ? locked : '—')],
      [t('Command line'), cmd ?? (p.noaccess ? locked : '—')],
      [t('Working folder'), d?.cwd ?? missing],
      [t('Started'), this.host.started(p)],
      [t('Priority'), this.host.priority(p)],
      [windows ? '' : t('Docker container'), p.ctr ?? ''],
      [t('Service'), d?.service ?? ''],
    ];
    this.pairs(
      rows.filter(([name, v]) => name && v),
      hasSecret(p.cmd) ? this.secretButton(p) : null,
    );
  }

  private secretButton(p: Proc): HTMLElement {
    const on = this.host.shown(p);
    return h('button', { type: 'button', class: 'tool-sm', 'data-testid': 'tk-reveal', 'data-key': `reveal${on}`, onclick: () => this.host.toggleShown(p) }, on ? t('Hide again') : t('Show hidden'));
  }

  private graphs(p: Proc): void {
    const hist = this.host.src.track(`${p.pid}:${p.start}`);
    if (this.drawn !== 'graph') {
      this.drawn = 'graph';
      const box = (id: string) => h('div', { class: 'tk-graph', 'data-testid': `tk-graph-${id}` }, h('small', {}, h('span', {}), h('b')), h('canvas'));
      this.body.replaceChildren(h('div', { class: 'tk-graphs' }, box('cpu'), box('mem'), box('io')));
      this.charts = [...this.body.querySelectorAll('canvas')] as HTMLCanvasElement[];
    }
    const io = this.host.src.os === 'windows' ? t('I/O') : t('Disk');
    const last = <T>(a: T[]) => a[a.length - 1];
    const cpu = last(hist.cpu);
    const rate = last(hist.io);
    const list: [string, string, (number | null)[], string, number | undefined][] = [
      [t('CPU'), cpu == null ? '—' : share(cpu), hist.cpu, COLORS.cpu, undefined],
      [t('Memory'), hist.mem.length ? fmtBytes(last(hist.mem)) : '—', hist.mem, COLORS.mem, undefined],
      [io, rate == null ? '—' : fmtRate(rate), hist.io, COLORS.rx, undefined],
    ];
    list.forEach(([title, figure, data, color], i) => {
      const canvas = this.charts[i];
      const head = canvas.previousElementSibling!;
      setText(head.firstElementChild!, title);
      setText(head.lastElementChild!, figure);
      drawChart(canvas, [{ data, color, fill: true }], { min: i === 0 ? 5 : i === 1 ? 1 << 20 : 64 * 1024, points: 60, grid: true });
    });
  }

  private note(text: string): void {
    this.drawn = `note ${text}`;
    this.body.replaceChildren(h('div', { class: 'muted tk-wait' }, text));
  }

  private pairs(rows: [string, string][], extra: HTMLElement | null = null): void {
    this.fill(`pairs ${this.page}`, () => h('table', { class: 'tk-pairs' }, h('tbody')), rows.map(([k, v]) => h('tr', { 'data-key': k }, h('th', {}, k), h('td', {}, v))), extra);
  }

  /** The first value of a row is its key. */
  private table(head: string[], rows: string[][], extra: HTMLElement | null = null): void {
    this.fill(
      `table ${this.page} ${head.join()}`,
      () => h('table', { class: 'tk-table' }, h('thead', {}, h('tr', {}, ...head.map((x) => h('th', {}, x)))), h('tbody')),
      rows.map(([key, ...cells]) => h('tr', { 'data-key': key }, ...cells.map((c) => h('td', { title: c }, c)))),
      extra,
    );
    if (!rows.length) this.body.querySelector('tbody')!.append(h('tr', {}, h('td', { class: 'muted' }, t('Nothing here.'))));
  }

  /** Rows are kept and only what changed in them is rewritten, so that the page stays where it was scrolled to. */
  private fill(shape: string, make: () => HTMLElement, rows: HTMLElement[], extra: HTMLElement | null): void {
    if (this.drawn !== shape) {
      this.drawn = shape;
      this.body.replaceChildren(h('div', { class: 'tk-dextra' }), make());
    }
    patch(this.body.firstElementChild!, extra ? [extra] : []);
    patch(this.body.querySelector('tbody')!, rows);
  }
}
