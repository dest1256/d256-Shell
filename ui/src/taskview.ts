// The task manager inside the "Monitor" tab of a session: the simple view (applications, background and system
// processes; details) and the advanced one (tree or table, columns, actions). Nothing is done to a process without
// the user's word, and every action names the process by its number AND the time it started.
import { offNotice } from './commandsoff';
import { api } from './api';
import type { TaskConn } from './api';
import { openWhoUses } from './holders';
import { DetailHost, Page, ProcDetail } from './procdetail';
import { TaskLists } from './tasklists';
import { askProcess, actOnProcesses } from './taskask';
import { clear, h, modal, popupMenu, promptDialog, MenuItem, setText, toast } from './dom';
import { icon } from './icons';
import { t, locale } from './i18n';
import { COLORS, drawChart, fmtBytes, fmtRate, windowOf } from './monitor';
import { updateSettings } from './settings';
import { pref } from './util';
import { childrenOf, descendants, hasSecret, masked, Proc, shortUser, TaskSource } from './tasks';
import { Col, Grid, GridRow } from './taskgrid';

export type Mode = 'simple' | 'advanced';

export interface TaskViewOptions {
  /** The page "Performance": the graphs of the server or of this computer. */
  performance: HTMLElement;
  /** Whose tasks these are: the view and the tab looked at are remembered for each. */
  place: string;
  /** Show a folder in the file panel of the session. */
  openFolder?: (dir: string) => void;
}

const SETS: Record<string, string[]> = {
  main: ['name', 'pid', 'cpu', 'mem', 'io', 'threads', 'user', 'ctr', 'cmd'],
  memory: ['name', 'pid', 'mem', 'vram', 'threads', 'handles', 'user', 'ctr'],
  io: ['name', 'pid', 'r', 'w', 'handles', 'user', 'ctr', 'path'],
  all: ['name', 'pid', 'cpu', 'mem', 'io', 'gpu', 'vram', 'threads', 'handles', 'user', 'prio', 'ctr', 'path', 'cmd', 'start'],
};
/** Base priority of Windows → the class it belongs to (the value of the action). */
const CLASSES: Record<number, number> = { 4: 0, 6: 1, 8: 2, 10: 3, 13: 4, 24: 5 };
const classNames = () => [t('Low'), t('Below normal'), t('Normal'), t('Above normal'), t('High'), t('Realtime')];
const SIGNALS = ['TERM', 'INT', 'HUP', 'KILL', 'QUIT', 'USR1', 'USR2', 'STOP', 'CONT'];

interface Saved {
  tree: boolean;
  set: string;
  cols: string[];
  sort: Record<string, [string, number]>;
  tab: 'perf' | 'processes' | 'details' | 'start' | 'users' | 'svc';
  /** "Fewer details": only the applications. */
  less: boolean;
  /** The advanced view: its tab, and the panel under the list of processes. */
  atab: 'perf' | 'proc' | 'svc' | 'net' | 'disk';
  lower: boolean;
  lowerH: number;
  page: Page;
}

function load(): Saved {
  const d: Saved = { tree: true, set: 'main', cols: SETS.main.slice(), sort: { simple: ['cpu', -1], details: ['name', 1], table: ['cpu', -1], tree: ['pid', 1], net: ['name', 1], disk: ['w', -1] }, tab: 'processes', less: false, atab: 'proc', lower: true, lowerH: 230, page: 'gen' };
  try {
    const s = JSON.parse(pref.get('tasks') ?? '{}') as Partial<Saved>;
    return { ...d, ...s, sort: { ...d.sort, ...s.sort }, cols: Array.isArray(s.cols) && s.cols.includes('name') ? s.cols : d.cols };
  } catch {
    return d;
  }
}

/** The view and the tabs last looked at for this server. A new one starts with "Simple" and "Performance"; a choice of
 * 1.10 ("view:mode", where the view was the monitor or the task manager) is carried over: the monitor is now
 * "Performance", the task manager keeps its tab. */
function placed(place: string, saved: Saved): { mode: Mode; tab: Saved['tab']; atab: Saved['atab'] } {
  const mode = (v: string | undefined): Mode => (v === 'advanced' ? 'advanced' : 'simple');
  const own = pref.get(`taskview:${place}`);
  if (own) {
    const [m, tab, atab] = own.split(':');
    return { mode: mode(m), tab: (tab || 'perf') as Saved['tab'], atab: (atab || 'perf') as Saved['atab'] };
  }
  const [view, m] = (pref.get(`monview:${place}`) ?? '').split(':');
  if (view !== 'tasks') return { mode: mode(m), tab: 'perf', atab: 'perf' };
  return { mode: mode(m), tab: saved.tab === 'perf' ? 'processes' : saved.tab, atab: saved.atab === 'perf' ? 'proc' : saved.atab };
}

const pct = (v: number) => `${v.toLocaleString(locale(), { maximumFractionDigits: v < 10 ? 1 : 0 })} %`;
const hue = (s: string) => [...s].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 360, 7);
const key = (p: Proc) => `${p.pid}:${p.start}`;
/** A name in a title or a question. */
const short = (p: Proc) => (p.name.length > 60 ? `${p.name.slice(0, 57)}…` : p.name);
const dirOf = (path: string) => path.replace(/[\\/][^\\/]*$/, '') || '/';

function stateText(p: Proc): string {
  if (p.dead) return t('Exited');
  if (p.state === 'stop') return t('Suspended');
  if (p.state === 'zombie') return t('Zombie');
  return p.state === 'disk' ? t('Waiting for the disk') : '';
}

/** `Cpus_allowed_list` of Linux ("0-3,8") or the hexadecimal mask of Windows. */
function allowed(text: string, windows: boolean): Set<number> {
  const out = new Set<number>();
  if (windows) {
    const mask = BigInt(`0x${text}`);
    for (let i = 0; i < 64; i++) if (mask & (1n << BigInt(i))) out.add(i);
    return out;
  }
  for (const part of text.split(',')) {
    const [a, b] = part.split('-').map(Number);
    for (let i = a; i <= (b ?? a); i++) out.add(i);
  }
  return out;
}

export class TaskView {
  readonly el = h('div', { class: 'tk', 'data-testid': 'tasks' });
  private saved = load();
  mode: Mode = 'simple';
  private q = '';
  private sel = '';
  /** Applications opened in the simple view. */
  private open = new Set<string>();
  /** Groups and branches of the tree that are folded. */
  private closed = new Set<string>();
  /** Processes whose hidden words are shown. */
  private shown = new Set<string>();
  private reveal = false;
  /** A process asked for from outside, not listed yet. */
  private wanted = '';
  private raf = 0;
  private off: (() => void)[];
  private grid: Grid<Proc> | null = null;
  private panel: ProcDetail | null = null;
  private lists!: TaskLists;
  private windows: { el: HTMLElement; key: string; detail: ProcDetail }[] = [];
  private conns: TaskConn[] | null = null;
  private connsIncomplete = false;
  private writing: Record<string, string> = {};
  private asked = 0;
  private asking = false;
  private search = h('input', { type: 'search', class: 'tk-search', 'data-testid': 'tk-search', placeholder: t('Search: name, PID, user'), spellcheck: 'false', autocomplete: 'off' }) as HTMLInputElement;
  private pause = h('button', { type: 'button', class: 'tool-sm', 'data-testid': 'tk-pause' }, t('Pause'));
  private bar = h('div', { class: 'tk-bar' });
  private bannerText = h('span', {});
  private offNote = offNotice(() => this.src.target);
  private banner = h('div', { class: 'tk-banner', 'data-testid': 'tk-banner' }, this.bannerText, this.offNote.el);
  private sub = h('div', { class: 'tk-sub' });
  private page = h('div', { class: 'tk-page' });
  private perfBox = h('div', { class: 'tk-perf' });
  private tabShape = '';
  private body = h('div', { class: 'tk-body' });
  private foot = h('div', { class: 'tk-foot' });
  private redraw: () => void = () => undefined;
  private shape = '';

  constructor(
    private src: TaskSource,
    private o: TaskViewOptions,
  ) {
    this.lists = new TaskLists({ src, q: () => this.q, redraw: () => this.schedule(), properties: (p) => this.properties(p), menu: (p, x, y) => this.fullMenu(p, x, y) });
    this.search.addEventListener('input', () => {
      this.q = this.search.value;
      // what was selected is brought back into view when the search is cleared
      this.reveal = !this.q;
      this.render();
    });
    this.pause.addEventListener('click', () => {
      this.src.monitor.paused = !this.src.monitor.paused;
      this.src.monitor.restart();
      this.render();
    });
    const { mode, tab, atab } = placed(o.place, this.saved);
    this.mode = mode;
    Object.assign(this.saved, { tab, atab });
    this.page.append(this.bar, this.banner, this.body, this.foot);
    this.perfBox.append(o.performance);
    // the tabs stay where they are; under them is one page or the other, the hidden one keeps its scrolling
    this.el.append(this.sub, h('div', { class: 'tk-stage' }, this.page, this.perfBox));
    this.el.addEventListener('keydown', (e) => this.keys(e));
    this.off = [src.subscribe(() => this.schedule()), src.monitor.subscribe(() => this.schedule())];
  }

  dispose(): void {
    this.off.forEach((f) => f());
    cancelAnimationFrame(this.raf);
    for (const w of this.windows) w.el.remove();
    this.windows = [];
  }

  /** "Performance" is on screen. */
  private get perf(): boolean {
    return (this.mode === 'simple' ? this.saved.tab : this.saved.atab) === 'perf';
  }

  /** The list of processes is wanted: on screen, or behind a window of properties. "Performance" does without it. */
  listing(): boolean {
    return this.el.offsetParent !== null && (!this.perf || this.windows.length > 0);
  }

  /** "Performance", or the list of processes. */
  go(where: 'perf' | 'list'): void {
    if (this.mode === 'simple') this.saved.tab = where === 'perf' ? 'perf' : 'processes';
    else this.saved.atab = where === 'perf' ? 'perf' : 'proc';
    this.switched();
  }

  /** A switch between the views keeps "Performance" if that is what was looked at. */
  setMode(mode: Mode): void {
    if (mode === this.mode) return;
    const from = this.perf;
    this.mode = mode;
    if (from || this.perf) this.go(from ? 'perf' : 'list');
    else this.switched();
  }

  private switched(): void {
    this.asked = 0;
    this.reveal = true;
    this.save();
    this.render();
    if (this.perf) {
      if (this.el.offsetParent) this.src.monitor.restart();
    } else this.src.start();
  }

  schedule(): void {
    if (this.raf) return;
    this.raf = requestAnimationFrame(() => {
      this.raf = 0;
      if (this.el.offsetParent) this.render();
    });
  }

  private save(): void {
    pref.set('tasks', JSON.stringify(this.saved));
    pref.set(`taskview:${this.o.place}`, `${this.mode}:${this.saved.tab}:${this.saved.atab}`);
  }

  private proc(k = this.sel): Proc | undefined {
    return this.src.procs.find((p) => key(p) === k && !p.dead);
  }

  private win(): boolean {
    return this.src.os === 'windows';
  }

  // ---------------------------------------------------------------- columns

  private column(id: string): Col<Proc> {
    const num = (title: string, w: number, v: (p: Proc) => number, text: (p: Proc) => string): Col<Proc> => ({ id, title, w, num: true, v, text });
    const word = (title: string, w: number, text: (p: Proc) => string): Col<Proc> => ({ id, title, w, v: (p) => text(p).toLowerCase(), text, tip: text });
    const rate = (v: number | null) => (v === null ? '—' : v < 1024 ? '' : fmtRate(v));
    switch (id) {
      case 'name':
        return {
          id,
          title: t('Name'),
          w: 260,
          v: (p) => p.name.toLowerCase(),
          text: (p) => p.name,
          tip: (p) => p.name,
          before: (p) => h('span', { class: 'tk-ico', style: `background:hsl(${hue(p.name)} 45% 42%)` }, (p.name.replace(/^\W+/, '')[0] ?? '·').toUpperCase()),
          after: (p) => (p.noaccess ? h('span', { class: 'tk-lock', title: t('No rights: some facts are not available') }, '🔒') : null),
        };
      case 'pid':
        return num('PID', 70, (p) => p.pid, (p) => String(p.pid));
      case 'state':
        return word(t('Status'), 110, stateText);
      case 'cpu':
        return num(t('CPU'), 72, (p) => p.cpu ?? 0, (p) => (p.cpu === null || p.cpu < 0.05 ? '' : pct(p.cpu)));
      case 'mem':
        return num(t('Memory'), 92, (p) => p.mem, (p) => (p.mem ? fmtBytes(p.mem) : ''));
      case 'io':
        // Windows counts every read and write of a process, not only those of the disk
        return num(this.win() ? t('I/O') : t('Disk'), 98, (p) => (p.r ?? 0) + (p.w ?? 0), (p) => (p.r === null && p.w === null ? '—' : rate((p.r ?? 0) + (p.w ?? 0))));
      case 'r':
        return num(t('Read'), 98, (p) => p.r ?? 0, (p) => rate(p.r));
      case 'w':
        return num(t('Write'), 98, (p) => p.w ?? 0, (p) => rate(p.w));
      case 'gpu':
        return num('GPU', 66, (p) => p.gpu ?? 0, (p) => (p.gpu === null || p.gpu < 0.5 ? '' : pct(p.gpu)));
      case 'vram':
        return num(t('VRAM'), 96, (p) => p.vram ?? 0, (p) => (p.vram ? fmtBytes(p.vram) : ''));
      case 'threads':
        return num(t('Threads'), 68, (p) => p.threads, (p) => String(p.threads));
      case 'handles':
        return num(t('Handles'), 96, (p) => p.handles ?? 0, (p) => (p.handles === null ? '—' : String(p.handles)));
      case 'user':
        return { ...word(t('User'), 130, (p) => shortUser(p) || '—'), tip: (p) => p.user };
      case 'prio':
        return word(t('Priority'), 110, (p) => (this.win() ? (classNames()[CLASSES[p.prio]] ?? String(p.prio)) : `${p.prio} (nice ${p.nice})`));
      case 'ctr':
        return word(t('Container'), 100, (p) => p.ctr ?? '');
      case 'path':
        return word(t('Path'), 260, (p) => p.exe ?? '—');
      case 'cmd':
        return word(t('Command line'), 320, (p) => (p.cmd === null ? '—' : this.shown.has(key(p)) ? p.cmd : masked(p.cmd)));
      case 'start':
        return { id, title: t('Started'), w: 140, v: (p) => p.began ?? 0, text: (p) => this.started(p) };
      default:
        return word(t('Description'), 220, (p) => p.desc ?? '');
    }
  }

  private started(p: Proc): string {
    if (p.began === null) return '—';
    return new Date(p.began).toLocaleString(locale(), { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit' });
  }

  /** A column nobody has a figure for is not shown. */
  private has(id: string): boolean {
    const any = (f: (p: Proc) => boolean) => this.src.procs.some(f);
    if (id === 'io' || id === 'r') return any((p) => p.r !== null);
    if (id === 'w') return any((p) => p.w !== null);
    if (id === 'gpu') return any((p) => p.gpu !== null);
    if (id === 'vram') return any((p) => !!p.vram);
    if (id === 'handles') return any((p) => p.handles !== null);
    if (id === 'ctr') return any((p) => !!p.ctr);
    if (id === 'start') return any((p) => p.began !== null);
    return true;
  }

  private columns(ids: string[]): Col<Proc>[] {
    const narrow = this.el.clientWidth > 0 && this.el.clientWidth < 760;
    let list = ids.filter((id) => this.has(id));
    if (narrow) list = list.filter((id) => ['name', 'pid', 'cpu', 'mem', 'io', 'r', 'w'].includes(id)).slice(0, 4);
    return list.map((id) => {
      const c = this.column(id);
      if (narrow) c.w = id === 'name' ? 190 : Math.min(c.w, 84);
      return c;
    });
  }

  // ---------------------------------------------------------------- order and search

  private found = (p: Proc): boolean => {
    const q = this.q.trim().toLowerCase();
    return !q || `${p.name} ${p.pid} ${p.user} ${p.desc ?? ''} ${p.ctr ?? ''} ${p.window ?? ''}`.toLowerCase().includes(q);
  };

  /** While the pointer is over the list the rows keep their places. */
  private sorted(list: Proc[], cols: Col<Proc>[], [id, dir]: [string, number], rowKey: (p: Proc) => string = key): Proc[] {
    const grid = this.grid;
    if (grid?.hover && grid.rank.size) {
      const at = (p: Proc) => grid.rank.get(rowKey(p)) ?? 1e9;
      return list.slice().sort((a, b) => at(a) - at(b));
    }
    const c = cols.find((x) => x.id === id) ?? cols[0];
    return list
      .map((p) => [c.v(p), p] as const)
      .sort(([x, a], [y, b]) => (x < y ? -dir : x > y ? dir : a.pid - b.pid))
      .map(([, p]) => p);
  }

  private cycle(table: string, col: string): void {
    const s = this.saved.sort[table];
    this.saved.sort[table] = s[0] === col ? [col, -s[1]] : [col, ['name', 'pid', 'user', 'state'].includes(col) ? 1 : -1];
    this.save();
    this.grid?.rank.clear();
    this.render();
  }

  private cls(p: Proc, tint: boolean): string {
    // the reading command and what it runs come and go every second: listed, but not marked as new or gone
    const own = p.kind === 'd256';
    if (p.dead && !own) return 'dead';
    if (p.fresh && !own) return 'new';
    if (!tint) return '';
    return (p.gpu ?? 0) >= 0.5 || p.vram ? 'k-gpu' : p.kind ? `k-${p.kind}` : '';
  }

  private select(k: string): void {
    this.sel = k;
    this.render();
    this.grid?.el.focus({ preventScroll: true });
  }

  // ---------------------------------------------------------------- the frame

  /** Select a process and bring it into view ("Show" of "who uses it"). */
  show(pid: number, start: string): void {
    this.wanted = `${pid}:${start}`;
    this.q = this.search.value = '';
    // the list by number holds every process
    if (this.mode === 'simple') this.saved.tab = 'details';
    else this.saved.atab = 'proc';
    this.saved.less = false;
    this.switched();
  }

  render(): void {
    if (this.wanted && this.proc(this.wanted)) {
      this.sel = this.wanted;
      this.wanted = '';
      this.reveal = true;
    }
    const windows = this.win();
    const perf = this.perf;
    this.tabs();
    this.page.classList.toggle('off', perf);
    this.perfBox.classList.toggle('off', !perf);
    // behind "Performance" the list is left as it was
    if (perf) {
      for (const w of this.windows) w.detail.show(w.key, this.proc(w.key));
      return;
    }
    const shape = `${this.mode} ${this.saved.tab} ${this.saved.atab} ${this.saved.lower} ${this.saved.tree} ${this.saved.less} ${this.src.ready} ${windows}`;
    if (shape !== this.shape) this.build(shape);
    this.pause.classList.toggle('on', this.src.monitor.paused);
    setText(this.pause, this.src.monitor.paused ? t('Resume') : t('Pause'));
    const notes = [this.src.error, this.src.ready && !this.src.actions && !this.src.off ? t('View only: commands cannot be run over this login. Processes cannot be ended or changed.') : null].filter(Boolean).join(' · ');
    // the pages of services and of what starts with the system say it themselves, in place of their list
    const ownNote = this.mode === 'simple' ? this.saved.tab === 'svc' || this.saved.tab === 'start' : this.saved.atab === 'svc';
    const off = this.src.ready && this.src.off && !ownNote;
    setText(this.bannerText, notes);
    this.offNote.show(off);
    this.banner.hidden = !notes && !off;
    this.banner.classList.toggle('error', !!this.src.error);
    this.redraw();
    for (const w of this.windows) w.detail.show(w.key, this.proc(w.key));
    this.reveal = false;
  }

  /** The parts of a view are built once and then only filled, so that scrolling stays where it is. */
  private build(shape: string): void {
    this.shape = shape;
    this.grid = null;
    this.panel = null;
    for (const part of [this.bar, this.body, this.foot]) clear(part);
    this.foot.hidden = true;
    this.redraw = () => undefined;
    this.bar.append(this.search, h('span', { class: 'tk-grow' }), ...this.windowFinder(), this.pause, this.rate());
    if (!this.src.ready) {
      this.body.append(h('div', { class: 'muted tk-wait', 'data-testid': 'tk-wait' }, t('Reading the list of processes…')));
      return;
    }
    this.redraw = this.mode === 'simple' ? this.buildSimple() : this.buildAdvanced();
  }

  /** "Find by window": the button is held and dragged onto a window; its process is selected (Windows, this computer). */
  private windowFinder(): HTMLElement[] {
    if (this.src.target || !this.win()) return [];
    const title = t('Find a process by its window: hold the button and drag it onto the window');
    const button = h('button', { type: 'button', class: 'tool-sm tk-find-window', 'data-testid': 'tk-find-window', title, 'aria-label': title }, icon('crosshair', 14)) as HTMLButtonElement;
    button.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      void api.tasksWindowPick().then(({ pid }) => {
        const p = pid === null ? undefined : this.src.procs.find((x) => x.pid === pid && !x.dead);
        if (p) this.show(p.pid, String(p.start));
        else toast(t('Hold the button and drag it onto a window of the program you look for.'));
      });
    });
    return [button];
  }

  private rate(): HTMLElement {
    const sel = h('select', { 'data-testid': 'tk-rate', title: t('Refresh rate') }) as HTMLSelectElement;
    const now = this.src.monitor.intervalSec * 1000;
    const list = [500, 1000, 2000, 5000];
    if (!list.includes(now)) list.push(now);
    for (const ms of list.sort((a, b) => a - b)) sel.append(h('option', { value: String(ms) }, ms < 1000 ? t('{0} ms', ms) : ms === 1000 ? t('1 second') : t('{0} seconds', ms / 1000)));
    sel.value = String(now);
    sel.addEventListener('change', () => void updateSettings({ monitor_interval_ms: Number(sel.value) }).then(() => this.src.monitor.restart()));
    return sel;
  }

  /** The tabs of the view on screen. "Fewer details" has none, unless "Performance" is looked at. */
  private tabs(): void {
    const simple = this.mode === 'simple';
    const on: string = simple ? this.saved.tab : this.saved.atab;
    const none = simple && this.saved.less && on !== 'perf';
    const shape = `${this.mode} ${on} ${none} ${this.win()}`;
    if (shape === this.tabShape) return;
    this.tabShape = shape;
    this.sub.hidden = none;
    // no tabs: none in the page either
    if (none) return this.sub.replaceChildren();
    const list: [string, string][] = simple
      ? [['processes', t('Processes')], ['perf', t('Performance')], ['start', t('Startup')], ['users', t('Users')], ['details', t('Details|tab')], ['svc', t('Services')]]
      : [['proc', t('Processes')], ['perf', t('Performance')], ['svc', t('Services')], ['net', t('Network')], ['disk', this.win() ? t('I/O') : t('Disk')]];
    const open = (id: string) => {
      if (simple) this.saved.tab = id as Saved['tab'];
      else this.saved.atab = id as Saved['atab'];
      this.switched();
      // the buttons are made again: the keys of the tab go on working
      this.sub.querySelector<HTMLElement>('.on')?.focus({ preventScroll: true });
    };
    this.sub.replaceChildren(h('div', { class: 'tk-tabs' }, ...list.map(([id, label]) => h('button', { type: 'button', class: id === on ? 'on' : '', 'data-testid': `tk-${simple ? '' : 'a'}tab-${id}`, onclick: () => open(id) }, label))));
  }

  /** The number of processes and the button that ends the selected one. */
  private footer(): () => void {
    const count = h('span', { class: 'muted', 'data-testid': 'tk-count' });
    const end = h('button', { type: 'button', class: 'primary', 'data-testid': 'tk-end', onclick: () => this.end(false) }, t('End task')) as HTMLButtonElement;
    this.foot.append(count, h('span', { class: 'tk-grow' }), end);
    this.foot.hidden = false;
    return () => {
      setText(count, t('Processes: {0}', this.src.procs.filter((p) => !p.dead).length));
      end.disabled = !this.src.actions || !this.proc();
    };
  }

  // ---------------------------------------------------------------- simple view

  /** "Fewer details": the applications (on a server, the processes of the user) and one button. */
  private buildLess(): () => void {
    const windows = this.win();
    const grid = new Grid<Proc>({ select: (r) => this.select(key(r.p!)), menu: (r, x, y) => this.shortMenu(this.proc(key(r.p!)), x, y), open: (r) => this.properties(this.proc(key(r.p!))) }, 'tk-grid', 'less');
    this.grid = grid;
    this.body.append(grid.el);
    const foot = this.footer();
    this.foot.prepend(this.lessButton());
    return () => {
      const list = this.src.procs.filter((p) => (windows ? p.window !== null && p.kind !== 'd256' : p.kind === 'own') && this.found(p));
      const name = this.column('name');
      name.title = windows ? t('Application') : t('Process');
      if (windows) name.text = (p) => p.desc || p.name;
      grid.set([name], list.sort((a, b) => name.text(a).localeCompare(name.text(b))).map((p) => ({ key: key(p), p, cls: this.cls(p, false) })), this.sel);
      foot();
    };
  }

  private lessButton(): HTMLElement {
    return this.button('tk-less', this.saved.less ? `▾ ${t('More details')}` : `▴ ${t('Fewer details')}`, () => {
      this.saved.less = !this.saved.less;
      this.saved.tab = 'processes';
      this.save();
      this.reveal = true;
      this.render();
    });
  }

  private buildSimple(): () => void {
    if (this.saved.less) return this.buildLess();
    if (this.saved.tab === 'start' || this.saved.tab === 'users' || this.saved.tab === 'svc') {
      this.lists.fresh();
      return this.saved.tab === 'svc' ? this.lists.services(this.body, this.foot) : this.saved.tab === 'users' ? this.lists.users(this.body, this.foot) : this.lists.startup(this.body, this.foot);
    }
    const details = this.saved.tab === 'details';
    const table = details ? 'details' : 'simple';
    const grid = new Grid<Proc>(
      {
        select: (r) => this.select(key(r.p!)),
        toggle: (r) => {
          const set = r.group !== undefined ? this.closed : this.open;
          const k = r.group !== undefined ? r.key : key(r.p!);
          if (!set.delete(k)) set.add(k);
          this.render();
        },
        menu: (r, x, y) => this.shortMenu(this.proc(key(r.p!)), x, y),
        open: (r) => this.properties(this.proc(key(r.p!))),
        sort: (c) => this.cycle(table, c),
      },
      'tk-grid',
      table,
    );
    grid.anchored = details;
    // "Processes": the name takes the free width, the status stays narrow
    if (!details) grid.fillColumn = 'name';
    this.grid = grid;
    this.body.append(grid.el);
    const foot = this.footer();
    if (!details) this.foot.prepend(this.lessButton());
    return () => {
      if (details) this.fillDetails(grid);
      else this.fillGroups(grid);
      foot();
    };
  }

  private fillDetails(grid: Grid<Proc>): void {
    const cols = this.columns(['name', 'pid', 'state', 'user', 'cpu', 'mem', ...(this.win() ? ['desc'] : ['cmd'])]);
    const sort = this.saved.sort.details;
    const rows = this.sorted(this.src.procs.filter(this.found), cols, sort).map((p) => ({ key: key(p), p, cls: this.cls(p, false) }));
    grid.set(cols, rows, this.sel, sort);
    if (this.reveal) grid.reveal(this.sel);
  }

  /** Applications (with a window), background and system processes; an application is one row with its processes. */
  private fillGroups(grid: Grid<Proc>): void {
    const all = this.src.procs;
    const by = new Map(all.map((p) => [p.pid, p]));
    const root = (p: Proc) => {
      let a = p;
      for (let q = by.get(a.ppid), n = 0; q && q !== a && q.name === p.name && n < 64; q = by.get(a.ppid), n++) a = q;
      return a;
    };
    const group = (p: Proc) => {
      if (root(p).window !== null) return 0;
      if (p.kind === 'sys' || p.kind === 'svc') return 2;
      return this.win() || ['own', 'ctr', 'd256'].includes(p.kind) || (p.gpu ?? 0) >= 0.5 ? 1 : 2;
    };
    const m = this.src.monitor;
    const last = m.history[m.history.length - 1];
    const ram = this.src.ram || 1;
    const sum = (f: (p: Proc) => number) => all.reduce((a, p) => a + f(p), 0);
    const cols = this.columns(['name', 'state', 'cpu', 'mem', 'io', 'gpu']).map((c) => {
      if (c.id === 'name') c.w = Math.min(c.w, 260);
      if (c.id === 'state') c.w = Math.min(c.w, 96);
      if (c.id === 'cpu') Object.assign(c, { total: pct(last?.cpu ?? sum((p) => p.cpu ?? 0)), heat: (p: Proc) => (p.cpu ?? 0) / 12 });
      if (c.id === 'mem') Object.assign(c, { total: last?.mem != null ? pct(last.mem) : '', heat: (p: Proc) => (p.mem / ram) * 14 });
      if (c.id === 'io') Object.assign(c, { total: last ? fmtRate(last.dr + last.dw) : '', heat: (p: Proc) => ((p.r ?? 0) + (p.w ?? 0)) / 4e6 });
      if (c.id === 'gpu') Object.assign(c, { total: pct(Math.max(0, ...(last?.gpus.map((g) => g.d3 ?? 0) ?? []))), heat: (p: Proc) => (p.gpu ?? 0) / 110 });
      return c;
    });
    const sort = this.saved.sort.simple;
    const chosen = this.proc();
    // what is selected is in sight after a switch: its group and application are opened
    if (this.reveal && chosen) {
      this.closed.delete(`g${group(chosen)}`);
      if (group(chosen) === 0 && root(chosen) !== chosen) this.open.add(key(root(chosen)));
    }
    const rows: GridRow<Proc>[] = [];
    const names = [t('Applications'), t('Background processes'), t('System processes')];
    names.forEach((title, gi) => {
      const members = all.filter((p) => group(p) === gi);
      if (!members.length) return;
      const roots = gi === 0 ? members.filter((p) => root(p) === p) : members;
      const kids = (p: Proc) => (gi === 0 ? members.filter((q) => q !== p && root(q) === p) : []);
      const shown = roots.filter((p) => this.found(p) || kids(p).some(this.found));
      const open = !this.closed.has(`g${gi}`) || !!this.q;
      rows.push({ key: `g${gi}`, group: `${title} (${shown.length})`, open, cls: 'group' });
      if (!open) return;
      const summed = shown.map((p) => {
        const k = kids(p);
        const label = gi === 0 ? p.desc || p.name : p.name;
        if (!k.length) return { ...p, name: label };
        const family = [p, ...k];
        const total = (f: (x: Proc) => number) => family.reduce((a, x) => a + f(x), 0);
        const maybe = (f: (x: Proc) => number | null) => (family.every((x) => f(x) === null) ? null : total((x) => f(x) ?? 0));
        return { ...p, name: `${label} (${family.length})`, cpu: maybe((x) => x.cpu), mem: total((x) => x.mem), r: maybe((x) => x.r), w: maybe((x) => x.w), gpu: maybe((x) => x.gpu) };
      });
      for (const p of this.sorted(summed, cols, sort)) {
        const real = by.get(p.pid)!;
        const k = kids(real);
        const isOpen = this.open.has(key(real));
        rows.push({ key: key(real), p, depth: 0, expandable: k.length > 0, open: isOpen, cls: this.cls(real, false) });
        // the children carry a prefix: the application's own process is one of them
        if (isOpen && k.length) for (const x of [real, ...k]) rows.push({ key: `c${key(x)}`, p: x, depth: 1, cls: this.cls(x, false) });
      }
    });
    const sel = rows.some((r) => r.key === this.sel) ? this.sel : `c${this.sel}`;
    grid.set(cols, rows, sel, sort);
    if (this.reveal) grid.reveal(sel);
  }

  // ---------------------------------------------------------------- advanced view

  private button(testid: string, label: string, run: (e: MouseEvent) => void): HTMLButtonElement {
    return h('button', { type: 'button', class: 'tool-sm', 'data-testid': testid, onclick: (e) => run(e as MouseEvent) }, label) as HTMLButtonElement;
  }

  private buildAdvanced(): () => void {
    const find = [this.button('tk-whofile', t('Who holds a file'), () => void this.whoHolds()), this.button('tk-port', t('Who uses a port'), () => this.portDialog())];
    this.asked = 0;
    if (this.saved.atab !== 'proc') {
      this.bar.append(...find);
      if (this.saved.atab === 'svc') {
        this.lists.fresh();
        return this.lists.services(this.body, this.foot);
      }
      return this.saved.atab === 'net' ? this.buildNet() : this.buildDisk();
    }
    const button = (testid: string, label: string, run: (e: MouseEvent) => void) => this.button(testid, label, run);
    const end = button('tk-end', t('End'), () => this.end(false));
    const tree = button('tk-tree', this.saved.tree ? t('Tree') : t('Table'), () => {
      this.saved.tree = !this.saved.tree;
      this.save();
      this.reveal = true;
      this.render();
    });
    const set = h('select', { 'data-testid': 'tk-set' }, ...[['main', t('Set: main')], ['memory', t('Set: memory')], ['io', t('Set: I/O')], ['all', t('Set: all')], ['own', t('Set: custom')]].map(([v, l]) => h('option', { value: v }, l))) as HTMLSelectElement;
    set.value = this.saved.set;
    set.addEventListener('change', () => {
      this.saved.set = set.value;
      if (SETS[set.value]) this.saved.cols = SETS[set.value].slice();
      this.save();
      this.render();
    });
    const lower = button('tk-lower', this.saved.lower ? t('Hide panel') : t('Panel'), () => {
      this.saved.lower = !this.saved.lower;
      this.save();
      this.render();
    });
    this.bar.prepend(end, tree, button('tk-columns', t('Columns'), (e) => this.columnsMenu(e.clientX, e.clientY)), set, lower, ...find);
    const minis = h('div', { class: 'tk-minis' });
    const charts = this.minis(minis);
    const table = this.saved.tree ? 'tree' : 'table';
    const grid = new Grid<Proc>(
      {
        select: (r) => this.select(key(r.p!)),
        toggle: (r) => {
          const k = key(r.p!);
          if (!this.closed.delete(k)) this.closed.add(k);
          this.render();
        },
        menu: (r, x, y) => this.fullMenu(this.proc(key(r.p!)), x, y),
        open: (r) => this.properties(this.proc(key(r.p!))),
        head: (x, y) => this.columnsMenu(x, y),
        sort: (c) => this.cycle(table, c),
        reorder: (a, b) => {
          if (a === 'name' || b === 'name') return;
          const before = this.saved.cols.indexOf(a) < this.saved.cols.indexOf(b) ? 1 : 0;
          const list = this.saved.cols.filter((x) => x !== a);
          list.splice(list.indexOf(b) + before, 0, a);
          this.saved.cols = list;
          this.saved.set = set.value = 'own';
          this.save();
          this.render();
        },
      },
      'tk-grid',
      'advanced',
    );
    grid.anchored = this.saved.tree;
    this.grid = grid;
    const legend = h('div', { class: 'tk-legend' });
    this.body.append(minis, grid.el);
    if (this.saved.lower) {
      const panel = new ProcDetail(this.detailHost(), this.saved.page, (page) => ((this.saved.page = page), this.save()));
      this.panel = panel;
      panel.el.classList.add('tk-lower');
      panel.el.style.height = `${this.saved.lowerH}px`;
      this.body.append(this.splitter(panel.el), panel.el);
    }
    this.body.append(legend);
    let legendSig = '';
    return () => {
      charts();
      end.disabled = !this.src.actions || !this.proc();
      const cols = this.columns(this.saved.cols);
      const sort = this.saved.sort[table];
      let rows: GridRow<Proc>[];
      if (this.saved.tree) rows = this.tree(cols, sort);
      else rows = this.sorted(this.src.procs.filter(this.found), cols, sort).map((p) => ({ key: key(p), p, cls: this.cls(p, true) }));
      grid.set(cols, rows, this.sel, sort);
      if (this.reveal) grid.reveal(this.sel);
      this.panel?.show(this.sel, this.proc());
      const ctr = this.has('ctr');
      const sig = String(ctr);
      if (sig === legendSig) return;
      legendSig = sig;
      const mark = (cls: string, label: string) => h('span', {}, h('i', { class: cls }), label);
      legend.replaceChildren(mark('k-own', t('mine')), mark('k-svc', t('services')), mark('k-sys', t('system')), mark('k-gpu', 'GPU'), ...(ctr ? [mark('k-ctr', t('containers'))] : []), mark('k-d256', 'd256 Shell'), mark('new', t('new')), mark('dead', t('exited')), h('span', {}, `🔒 ${t('no rights')}`));
    };
  }

  // ---------------------------------------------------------------- properties and the panel

  private detailHost(): DetailHost {
    return {
      src: this.src,
      priority: (p) => this.column('prio').text(p),
      started: (p) => this.started(p),
      shown: (p) => this.shown.has(key(p)),
      toggleShown: (p) => (this.shown.delete(key(p)) || this.shown.add(key(p)), this.render()),
      redraw: () => this.schedule(),
    };
  }

  /** The line between the list and the panel: dragged to change the height of the panel. */
  private splitter(panel: HTMLElement): HTMLElement {
    const bar = h('div', { class: 'tk-split', 'data-testid': 'tk-split', role: 'separator' });
    bar.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      const from = e.clientY;
      const height = panel.offsetHeight;
      const move = (ev: PointerEvent) => {
        this.saved.lowerH = Math.round(Math.max(90, Math.min(this.el.clientHeight - 160, height + from - ev.clientY)));
        panel.style.height = `${this.saved.lowerH}px`;
        this.grid?.paint();
      };
      const up = () => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
        this.save();
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
    });
    return bar;
  }

  /** A window of its own with everything of one process; several may be open. */
  private properties(p: Proc | undefined): void {
    if (!p) return;
    const k = key(p);
    const open = this.windows.find((w) => w.key === k);
    if (open) return void this.el.append(open.el);
    const detail = new ProcDetail(this.detailHost(), 'gen', () => undefined);
    const close = () => {
      el.remove();
      this.windows = this.windows.filter((w) => w.el !== el);
    };
    const head = h('div', { class: 'tk-phead' }, h('span', {}, `${short(p)} — PID ${p.pid}`), h('button', { type: 'button', class: 'tool-sm', 'data-testid': 'tk-props-close', title: t('Close'), onclick: close }, '✕'));
    const el = h('div', { class: 'tk-props', role: 'dialog', tabindex: '-1', 'data-testid': 'tk-props' }, head, detail.el);
    const step = (this.windows.length % 5) * 28;
    // to the right: the names in the list stay in sight
    el.style.left = `${Math.max(8, this.el.clientWidth - Math.min(640, this.el.clientWidth * 0.92) - 24 - step)}px`;
    el.style.top = `${50 + step}px`;
    el.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Escape' && close()));
    head.addEventListener('pointerdown', (e) => {
      if ((e.target as Element).closest('button')) return;
      this.el.append(el);
      const x = e.clientX - el.offsetLeft;
      const y = e.clientY - el.offsetTop;
      const move = (ev: PointerEvent) => {
        el.style.left = `${Math.max(0, Math.min(this.el.clientWidth - 80, ev.clientX - x))}px`;
        el.style.top = `${Math.max(0, Math.min(this.el.clientHeight - 40, ev.clientY - y))}px`;
      };
      const up = () => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
    });
    this.windows.push({ el, key: k, detail });
    this.el.append(el);
    el.focus();
    this.render();
  }

  // ---------------------------------------------------------------- the network and the disks

  /** Ask again when the page on screen is older than two seconds. */
  private again(ask: () => Promise<boolean>): void {
    if (this.asking || (this.src.monitor.paused && this.asked) || performance.now() - this.asked < 1900) return;
    this.asking = true;
    this.asked = performance.now();
    void ask()
      .catch(() => false)
      .then((got) => {
        this.asking = false;
        if (got) this.schedule();
        // nothing to ask with just now: soon again
        else this.asked -= 1500;
      });
  }

  private async askConnections(): Promise<boolean> {
    const got = (await api.tasksConnections(this.src.target)).connections;
    if (!got) return false;
    this.conns = got.list;
    this.connsIncomplete = got.incomplete;
    return true;
  }

  private processGrid<R extends { pid: number | null }>(table: string, proc: (r: R) => Proc | undefined): Grid<R> {
    const pick = (r: GridRow<R>) => proc(r.p!);
    return new Grid<R>(
      {
        select: (r) => {
          const p = pick(r);
          this.sel = p ? key(p) : '';
          this.render();
        },
        menu: (r, x, y) => this.fullMenu(pick(r), x, y),
        open: (r) => this.properties(pick(r)),
        sort: (c) => this.cycle(table, c),
      },
      `tk-${table}`,
    );
  }

  private order<R>(rows: { r: R; k: string }[], cols: Col<R>[], [id, dir]: [string, number]): { r: R; k: string }[] {
    const c = cols.find((x) => x.id === id) ?? cols[0];
    return rows.sort((a, b) => (c.v(a.r) < c.v(b.r) ? -dir : c.v(a.r) > c.v(b.r) ? dir : a.k.localeCompare(b.k)));
  }

  private buildNet(): () => void {
    const byPid = () => new Map(this.src.procs.filter((p) => !p.dead).map((p) => [p.pid, p]));
    let procs = byPid();
    const name = (c: TaskConn) => (c.pid === null ? '—' : (procs.get(c.pid)?.name ?? String(c.pid)));
    const text = (id: string, title: string, w: number, f: (c: TaskConn) => string): Col<TaskConn> => ({ id, title, w, v: (c) => f(c).toLowerCase(), text: f, tip: f });
    const cols: Col<TaskConn>[] = [
      text('name', t('Process'), 260, name),
      { id: 'pid', title: 'PID', w: 70, num: true, v: (c) => c.pid ?? -1, text: (c) => (c.pid === null ? '—' : String(c.pid)) },
      text('proto', t('Protocol'), 70, (c) => c.proto),
      { id: 'local', title: t('Local address'), w: 210, v: (c) => c.port, text: (c) => c.local, tip: (c) => c.local },
      text('remote', t('Remote address'), 210, (c) => c.remote),
      text('state', t('State'), 120, (c) => c.state),
    ];
    const grid = this.processGrid<TaskConn>('net', (c) => (c.pid === null ? undefined : byPid().get(c.pid)));
    const note = h('div', { class: 'tk-legend', 'data-testid': 'tk-netnote' });
    this.body.append(grid.el, note);
    return () => {
      this.again(() => this.askConnections());
      procs = byPid();
      const q = this.q.trim().toLowerCase();
      const seen = new Map<string, number>();
      const list = (this.conns ?? [])
        .filter((c) => !q || `${name(c)} ${c.pid ?? ''} ${c.proto} ${c.local} ${c.remote} ${c.state}`.toLowerCase().includes(q))
        .map((r) => {
          const base = `${r.proto} ${r.local} ${r.remote} ${r.pid}`;
          const n = seen.get(base) ?? 0;
          seen.set(base, n + 1);
          return { r, k: `${base} ${n}` };
        });
      const sort = this.saved.sort.net;
      const rows = this.order(list, cols, sort);
      const chosen = this.proc();
      const sel = rows.find((x) => x.r.pid === chosen?.pid)?.k ?? '';
      grid.set(cols, rows.map((x) => ({ key: x.k, p: x.r })), sel, sort);
      setText(note, !this.conns ? t('Reading…') : this.connsIncomplete ? `🔒 ${t('Whose some of the connections are is not shown without root.')}` : '');
      note.hidden = !note.textContent;
    };
  }

  private buildDisk(): () => void {
    type Row = { pid: number; name: string; r: number; w: number; k: string };
    const windows = this.win();
    const rate = (v: number) => (v < 1024 ? '' : fmtRate(v));
    const cols: Col<Row>[] = [
      { id: 'name', title: t('Process'), w: 260, v: (p) => p.name.toLowerCase(), text: (p) => p.name, tip: (p) => p.name },
      { id: 'pid', title: 'PID', w: 70, num: true, v: (p) => p.pid, text: (p) => String(p.pid) },
      { id: 'r', title: t('Read'), w: 100, num: true, v: (p) => p.r, text: (p) => rate(p.r) },
      { id: 'w', title: t('Write'), w: 100, num: true, v: (p) => p.w, text: (p) => rate(p.w) },
    ];
    // Windows tells the open files of a process only by a long search through all of them
    if (!windows) cols.push({ id: 'file', title: t('File'), w: 320, v: (p) => this.writing[p.pid] ?? '', text: (p) => this.writing[p.pid] ?? '', tip: (p) => this.writing[p.pid] ?? '' });
    const grid = this.processGrid<Row>('disk', (r) => this.src.procs.find((p) => !p.dead && p.pid === r.pid));
    const note = h('div', { class: 'tk-legend', 'data-testid': 'tk-disknote' });
    this.body.append(grid.el, note);
    return () => {
      const busy = this.src.procs.filter((p) => !p.dead && (p.r ?? 0) + (p.w ?? 0) > 1024);
      if (!windows && busy.length)
        this.again(async () => {
          const most = busy.sort((a, b) => (b.r ?? 0) + (b.w ?? 0) - (a.r ?? 0) - (a.w ?? 0)).slice(0, 100);
          const got = (await api.tasksWriting(this.src.target, most.map((p) => p.pid))).files;
          if (got) this.writing = got;
          return !!got;
        });
      const sort = this.saved.sort.disk;
      const list = busy.filter(this.found).map((p) => ({ k: key(p), r: { pid: p.pid, name: p.name, r: p.r ?? 0, w: p.w ?? 0, k: key(p) } }));
      const rows = this.order(list, cols, sort);
      grid.set(cols, rows.map((x) => ({ key: x.k, p: x.r })), this.sel, sort);
      const known = this.src.procs.some((p) => p.r !== null || p.w !== null);
      // until the second sample nothing is known of anybody: no reason is to be given yet
      setText(note, !this.src.measured ? '' : !known ? t('This system does not tell how much processes read and write.') : rows.length ? '' : t('No process is reading or writing now.'));
      note.hidden = !note.textContent;
    };
  }

  private async whoHolds(): Promise<void> {
    const path = await promptDialog(t('Who holds a file'), t('Full path of a file or folder'), '', t('Search'));
    if (path?.trim()) openWhoUses({ session: this.src.target, paths: [path.trim()] });
  }

  private portDialog(): void {
    void modal<Proc>((close) => {
      const input = h('input', { type: 'number', min: '1', max: '65535', 'data-testid': 'tk-port-number' }) as HTMLInputElement;
      const list = h('div', { class: 'wh-list', 'data-testid': 'tk-port-list' });
      const note = (text: string) => list.replaceChildren(h('p', { class: 'muted' }, text));
      const search = async () => {
        const port = Number(input.value);
        if (!Number.isInteger(port) || port < 1 || port > 65535) return;
        note(t('Searching…'));
        try {
          let got = (await api.tasksConnections(this.src.target)).connections;
          // the list of processes may be starting just now
          if (!got) got = (await new Promise<void>((done) => setTimeout(done, 1500)), await api.tasksConnections(this.src.target)).connections;
          const found = (got?.list ?? []).filter((c) => c.port === port).sort((a, b) => Number(b.state === 'LISTEN') - Number(a.state === 'LISTEN'));
          if (!found.length) return note(t('Nobody uses port {0}.', port));
          list.replaceChildren(
            h(
              'table',
              { class: 'wh-table' },
              ...found.map((c) => {
                const p = c.pid === null ? undefined : this.src.procs.find((x) => !x.dead && x.pid === c.pid);
                const who = p ? `${p.name} (${p.pid})` : c.pid === null ? `🔒 ${t('no rights')}` : String(c.pid);
                return h('tr', {}, h('td', {}, who), h('td', {}, c.proto), h('td', {}, c.local), h('td', {}, c.remote), h('td', {}, c.state), h('td', { class: 'wh-act' }, p ? h('button', { type: 'button', 'data-testid': 'tk-port-show', onclick: () => close(p) }, t('Show')) : null));
              }),
            ),
          );
        } catch (e) {
          note((e as Error).message);
        }
      };
      return h(
        'div',
        { role: 'dialog', class: 'wh', 'data-testid': 'tk-port-dialog' },
        h('h3', {}, t('Who uses a port')),
        h('form', { class: 'row', onsubmit: (e) => (e.preventDefault(), void search()) }, h('label', {}, t('Port'), input), h('button', { type: 'submit', class: 'primary', 'data-testid': 'tk-port-ok' }, t('Search'))),
        list,
        h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null) }, t('Close'))),
      );
    }).then((p) => (p ? this.show(p.pid, p.start) : undefined));
  }

  private tree(cols: Col<Proc>[], sort: [string, number]): GridRow<Proc>[] {
    const all = this.src.procs;
    const kids = childrenOf(all);
    const children = new Set([...kids.values()].flat());
    // a chosen process is shown with its branch opened
    if (this.reveal) {
      const by = new Map(all.map((p) => [p.pid, p]));
      for (let p = this.proc(), n = 0; p && n < 64; p = by.get(p.ppid), n++) {
        const parent = by.get(p.ppid);
        if (parent && kids.get(parent.pid)?.includes(p)) this.closed.delete(key(parent));
        else break;
      }
    }
    const hit = new Map<Proc, boolean>();
    const match = (p: Proc): boolean => {
      let v = hit.get(p);
      if (v === undefined) {
        hit.set(p, false);
        const below = (kids.get(p.pid) ?? []).filter(match).length > 0;
        v = this.found(p) || below;
        hit.set(p, v);
      }
      return v;
    };
    const rows: GridRow<Proc>[] = [];
    const walk = (list: Proc[], depth: number) => {
      for (const p of this.sorted(list.filter(match), cols, sort)) {
        // while searching, a branch with nothing to show has no arrow
        const under = (kids.get(p.pid) ?? []).filter(match);
        const open = !this.closed.has(key(p)) || !!this.q;
        rows.push({ key: key(p), p, depth, expandable: under.length > 0, open, cls: this.cls(p, true) });
        if (open && under.length && depth < 64) walk(under, depth + 1);
      }
    };
    walk(all.filter((p) => !children.has(p)), 0);
    return rows;
  }

  /** The graphs of the monitor, small; a click selects the process that takes the most. */
  private minis(box: HTMLElement): () => void {
    type Mini = { id: string; title: string; color: string; value: (p: Proc) => number };
    const list: Mini[] = [
      { id: 'cpu', title: t('CPU'), color: COLORS.cpu, value: (p) => p.cpu ?? 0 },
      { id: 'mem', title: t('Memory'), color: COLORS.mem, value: (p) => p.mem },
      { id: 'disk', title: t('Disk'), color: COLORS.rx, value: (p) => (p.r ?? 0) + (p.w ?? 0) },
      // no system tells how much of the network a process takes without administrator rights
      { id: 'net', title: t('Network'), color: COLORS.tx, value: () => 0 },
      { id: 'gpu', title: 'GPU', color: '#6272ee', value: (p) => (p.gpu ?? 0) || (p.vram ?? 0) / 1e12 },
    ];
    const items = list.map((m) => {
      const figure = h('b');
      const canvas = h('canvas') as HTMLCanvasElement;
      const el = h('button', { type: 'button', class: 'tk-mini', 'data-testid': `tk-mini-${m.id}`, onclick: () => this.busiest(m.value) }, h('small', {}, h('span', {}, m.title), figure), canvas);
      box.append(el);
      return { m, el, figure, canvas };
    });
    return () => {
      const src = this.src.monitor;
      const { pts, n } = windowOf(src.history, src.intervalSec);
      const last = pts[pts.length - 1];
      for (const { m, el, figure, canvas } of items) {
        let data: (number | null)[] = [];
        let text = '';
        if (m.id === 'cpu') [data, text] = [pts.map((p) => p.cpu), last?.cpu != null ? pct(last.cpu) : ''];
        if (m.id === 'mem') [data, text] = [pts.map((p) => p.mem), last?.mem != null ? pct(last.mem) : ''];
        if (m.id === 'disk') [data, text] = [pts.map((p) => p.dr + p.dw), last ? fmtRate(last.dr + last.dw) : ''];
        if (m.id === 'net') [data, text] = [pts.map((p) => p.rx + p.tx), last ? fmtRate(last.rx + last.tx) : ''];
        if (m.id === 'gpu') {
          const load = pts.map((p) => (p.gpus.length ? Math.max(...p.gpus.map((g) => g.d3 ?? 0)) : null));
          [data, text] = [load, load.at(-1) != null ? pct(load.at(-1)!) : ''];
          el.hidden = !last?.gpus.length;
        }
        setText(figure, text);
        const percent = m.id !== 'disk' && m.id !== 'net';
        drawChart(canvas, [{ data, color: m.color, fill: true }], { max: percent ? 100 : undefined, min: percent ? undefined : 128 * 1024, points: n });
      }
    };
  }

  private busiest(value: (p: Proc) => number): void {
    const top = this.src.procs.filter((p) => !p.dead).sort((a, b) => value(b) - value(a))[0];
    if (!top || value(top) <= 0) return;
    this.sel = key(top);
    this.reveal = true;
    this.render();
  }

  private columnsMenu(x: number, y: number): void {
    const ids = ['pid', 'cpu', 'mem', 'io', 'r', 'w', 'gpu', 'vram', 'threads', 'handles', 'user', 'prio', 'ctr', 'path', 'cmd', 'start'].filter((id) => this.has(id));
    popupMenu(
      x,
      y,
      ids.map((id) => ({
        label: `${this.saved.cols.includes(id) ? '☑' : '☐'} ${this.column(id).title}`,
        testid: `tk-colbox-${id}`,
        run: () => {
          const has = this.saved.cols.includes(id);
          this.saved.cols = has ? this.saved.cols.filter((c) => c !== id) : [...this.saved.cols, id];
          this.saved.set = 'own';
          this.shape = '';
          this.save();
          this.render();
          this.columnsMenu(x, y);
        },
      })),
    );
  }

  // ---------------------------------------------------------------- menus

  private shortMenu(p: Proc | undefined, x: number, y: number): void {
    if (!p) return;
    popupMenu(x, y, [
      { label: t('End task'), hint: 'Del', disabled: !this.src.actions, testid: 'tk-m-end', run: () => this.end(false) },
      this.openItem(p),
      this.propsItem(p),
      {
        label: t('Go to details'),
        testid: 'tk-m-details',
        run: () => {
          this.saved.tab = 'details';
          this.save();
          this.reveal = true;
          this.render();
        },
      },
      this.secretItem(p),
    ]);
  }

  private propsItem(p: Proc): MenuItem {
    return { label: t('Properties'), testid: 'tk-m-props', run: () => this.properties(p) };
  }

  private openItem(p: Proc): MenuItem {
    return { label: t('Open file location'), disabled: !p.exe || !this.o.openFolder, testid: 'tk-m-open', run: () => this.o.openFolder?.(dirOf(p.exe!)) };
  }

  private secretItem(p: Proc): MenuItem | null {
    if (!hasSecret(p.cmd)) return null;
    const k = key(p);
    return { label: this.shown.has(k) ? t('Hide again') : t('Show hidden'), testid: 'tk-m-secret', run: () => (this.shown.delete(k) || this.shown.add(k), this.render()) };
  }

  private fullMenu(p: Proc | undefined, x: number, y: number): void {
    if (!p) return;
    const no = !this.src.actions;
    const sub = (items: (MenuItem | null)[]) => () => popupMenu(x + 24, y + 24, items);
    const copy = (text: string) => void navigator.clipboard.writeText(text).then(() => toast(t('Copied')));
    const cols = this.columns(this.saved.cols);
    popupMenu(x, y, [
      { label: t('End'), hint: 'Del', disabled: no, testid: 'tk-m-end', run: () => this.end(false) },
      { label: t('End tree'), hint: 'Shift+Del', disabled: no, testid: 'tk-m-tree', run: () => this.end(true) },
      p.state === 'stop'
        ? { label: t('Resume'), disabled: no, testid: 'tk-m-resume', run: () => void this.perform('resume', '', [p]) }
        : { label: t('Suspend'), disabled: no, testid: 'tk-m-suspend', run: () => this.careful(p, t('Suspend “{0}”?', short(p)), t('Suspend'), 'suspend', '') },
      null,
      this.win()
        ? {
            label: `${t('Priority')} ▸`,
            disabled: no,
            testid: 'tk-m-priority',
            run: sub(
              classNames()
                .map((name, i) => ({ label: (CLASSES[p.prio] === i ? '● ' : '') + name, testid: `tk-m-priority-${i}`, run: () => this.careful(p, t('Change the priority of “{0}”?', short(p)), name, 'priority', String(i)) }))
                .reverse(),
            ),
          }
        : { label: 'nice…', disabled: no, testid: 'tk-m-nice', run: () => void this.niceDialog(p) },
      this.win() ? null : { label: `${t('Signal')} ▸`, disabled: no, testid: 'tk-m-signal', run: sub(SIGNALS.map((s) => ({ label: `SIG${s}`, testid: `tk-m-sig-${s}`, run: () => this.signal(p, s) }))) },
      { label: t('Affinity…'), disabled: no, testid: 'tk-m-affinity', run: () => void this.affinityDialog(p) },
      null,
      this.propsItem(p),
      this.openItem(p),
      {
        label: `${t('Copy')} ▸`,
        testid: 'tk-m-copy',
        run: sub([
          { label: t('Name'), run: () => copy(p.name) },
          { label: 'PID', run: () => copy(String(p.pid)) },
          { label: t('Path'), disabled: !p.exe, run: () => copy(p.exe!) },
          { label: t('Command line'), disabled: !p.cmd, run: () => copy(this.shown.has(key(p)) ? p.cmd! : masked(p.cmd!)) },
          { label: t('Table row'), run: () => copy(cols.map((c) => c.text(p)).join('\t')) },
        ]),
      },
      this.secretItem(p),
    ]);
  }

  // ---------------------------------------------------------------- actions

  private keys(e: KeyboardEvent): void {
    if (this.perf) return;
    const field = (e.target as Element).closest('input,select');
    if (e.ctrlKey && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      this.search.focus();
      return;
    }
    if (field) return;
    if (e.key === 'Delete' && this.grid && this.src.actions && this.proc()) {
      e.preventDefault();
      this.end(e.shiftKey);
      return;
    }
    const grid = this.grid;
    if (!grid || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return;
    e.preventDefault();
    const rows = grid.rows.filter((r) => r.p);
    const at = rows.findIndex((r) => r.key === this.sel || r.key === `c${this.sel}`);
    const next = rows[Math.max(0, Math.min(rows.length - 1, at + (e.key === 'ArrowDown' ? 1 : -1)))];
    if (!next?.p) return;
    this.select(key(next.p));
    grid.reveal(next.key);
  }

  private end(tree: boolean): void {
    const p = this.proc();
    if (!p || !this.src.actions) return;
    const all = tree ? [p, ...descendants(this.src.procs.filter((x) => !x.dead), p)] : [p];
    const strict = all.some((x) => x.critical);
    const title = strict ? t('End the system process “{0}”?', short(all.find((x) => x.critical)!)) : tree ? t('End the tree of “{0}”?', short(p)) : t('End “{0}”?', short(p));
    const extra = tree ? t('With its child processes: {0}', all.length - 1) : '';
    void this.ask(title, strict ? '' : t('Unsaved data of this program will be lost.'), t('End'), all, extra).then((ok) => (ok ? this.perform('end', '', all) : undefined));
  }

  private signal(p: Proc, name: string): void {
    if (name === 'CONT') return void this.perform('signal', name, [p]);
    void this.ask(t('Send SIG{0} to “{1}”?', name, short(p)), '', t('Send|signal'), [p]).then((ok) => (ok ? this.perform('signal', name, [p]) : undefined));
  }

  /** At once for an ordinary process; a system one asks first. */
  private careful(p: Proc, title: string, label: string, action: string, value: string): void {
    if (!p.critical) return void this.perform(action, value, [p]);
    void this.ask(title, '', label, [p]).then((ok) => (ok ? this.perform(action, value, [p]) : undefined));
  }

  private ask(title: string, text: string, label: string, procs: Proc[], extra = ''): Promise<boolean> {
    return askProcess(title, text, label, procs, extra);
  }

  private async niceDialog(p: Proc): Promise<void> {
    const value = await modal<string>((close) => {
      const input = h('input', { type: 'number', min: '-20', max: '19', step: '1', value: String(p.nice), 'data-testid': 'tk-nice' }) as HTMLInputElement;
      return h(
        'form',
        { role: 'dialog', onsubmit: (e) => (e.preventDefault(), close(String(Math.max(-20, Math.min(19, Math.round(Number(input.value) || 0)))))) },
        h('h3', {}, `nice — ${short(p)}`),
        h('p', {}, t('From −20 (more important) to 19. Only root can lower the value.')),
        input,
        p.critical ? h('p', { class: 'tk-warn' }, t('The system, or your connection to it, may depend on this process: it may stop responding, restart, or the connection may break. Unsaved data will be lost.')) : null,
        h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null) }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'tk-nice-ok' }, t('Apply'))),
      );
    });
    if (value !== null) await this.perform('nice', value, [p]);
  }

  private async affinityDialog(p: Proc): Promise<void> {
    const got = await this.src.affinity(p.pid).catch(() => ({ affinity: null }));
    if (!got.affinity) return toast(t('Access is denied.'));
    const windows = this.win();
    const now = allowed(got.affinity, windows);
    const cores = Math.min(64, this.src.cores);
    const value = await modal<string>((close) => {
      const boxes = Array.from({ length: cores }, (_, i) => {
        const b = h('input', { type: 'checkbox', 'data-testid': `tk-cpu-${i}` }) as HTMLInputElement;
        b.checked = now.has(i);
        return b;
      });
      const error = h('p', { class: 'tk-warn' });
      const apply = () => {
        const mask = boxes.reduce((m, b, i) => (b.checked ? m | (1n << BigInt(i)) : m), 0n);
        if (!mask) return setText(error, t('At least one core is needed'));
        close(mask.toString(16));
      };
      return h(
        'div',
        { role: 'dialog' },
        h('h3', {}, t('Processor cores')),
        h('p', {}, short(p)),
        h('div', { class: 'tk-cpus' }, ...boxes.map((b, i) => h('label', { class: 'tk-check' }, b, h('span', {}, `CPU ${i}`)))),
        p.critical ? h('p', { class: 'tk-warn' }, t('The system, or your connection to it, may depend on this process: it may stop responding, restart, or the connection may break. Unsaved data will be lost.')) : null,
        error,
        h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null) }, t('Cancel')), h('button', { type: 'button', class: 'primary', 'data-testid': 'tk-cpus-ok', onclick: apply }, t('Apply'))),
      );
    });
    if (value !== null) await this.perform('affinity', value, [p]);
  }

  private async perform(action: string, value: string, procs: Proc[]): Promise<void> {
    await actOnProcesses({ session: this.src.target, windows: this.win(), done: () => this.src.refresh() }, action, value, procs);
  }
}
