// The pages of the task manager that are not lists of processes: services, what starts with the system, users.
// Nothing is changed without the user's word; for the login, the network and the firewall a box is ticked too.
import { offNotice } from './commandsoff';
import { api, ApiError } from './api';
import type { TaskDone, TaskService, TaskServices, TaskStartup, UserSession } from './api';
import { h, modal, popupMenu, MenuItem, setText, toast } from './dom';
import { t, locale } from './i18n';
import { fmtBytes } from './monitor';
import { Col, Grid, GridRow } from './taskgrid';
import { Proc, shortUser, TaskSource } from './tasks';

export interface ListsHost {
  src: TaskSource;
  /** What is typed into the search box. */
  q: () => string;
  redraw: () => void;
  properties: (p: Proc) => void;
  menu: (p: Proc, x: number, y: number) => void;
}

type Op = 'start' | 'stop' | 'restart' | 'auto' | 'manual' | 'disabled';

/** How often services are asked for while they are on screen. */
const EVERY = 5000;

const stateName = (s: TaskService['state']) => (s === 'running' ? t('Running|service') : s === 'stopped' ? t('Stopped|service') : s === 'failed' ? t('Failed|service') : '—');
const startName = (s: TaskService['startup']) => (s === 'auto' ? t('Automatic') : s === 'manual' ? t('Manual') : s === 'disabled' ? t('Disabled') : '');
const sourceName = (s: string) => ({ user: t('Registry (this user)'), machine: t('Registry (all users)'), folder: t('Startup folder'), commonFolder: t('Startup folder (all users)'), store: t('Microsoft Store app'), autostart: t('Desktop autostart (this user)'), autostartAll: t('Desktop autostart (all users)') })[s] ?? s;
const share = (v: number) => (v < 0.05 ? '' : `${v.toLocaleString(locale(), { maximumFractionDigits: v < 10 ? 1 : 0 })} %`);

export class TaskLists {
  private data: TaskServices | null = null;
  /** Commands cannot be run over this login. */
  private unavailable = false;
  private asked = 0;
  private asking = false;
  private sel = '';
  /** Users whose processes are shown. */
  private open = new Set<string>();
  /** The sessions of this computer (Windows): the users page can disconnect one. */
  private sessions: UserSession[] = [];
  private sessionsAsked = 0;
  private sort: Record<string, [string, number]> = { svc: ['name', 1], start: ['name', 1] };

  constructor(private host: ListsHost) {}

  /** The page is built anew: what it shows is asked for at once. */
  fresh(): void {
    this.asked = 0;
    this.sel = '';
  }

  /** Commands are turned off for this server: there is nothing to ask for the list with. */
  private off = false;
  private offNote: ReturnType<typeof offNotice> | null = null;

  private load(): void {
    if (this.asking || performance.now() - this.asked < EVERY) return;
    this.asking = true;
    this.asked = performance.now();
    void api
      .tasksServices(this.host.src.target)
      .then((got) => {
        this.off = false;
        this.data = got.services;
        this.unavailable = !got.services;
      })
      .catch((e) => {
        if (!(e instanceof ApiError) || e.code !== 'commands_off') return;
        this.off = true;
        this.data = null;
      })
      .finally(() => {
        this.asking = false;
        this.host.redraw();
      });
  }

  private order<T>(list: T[], cols: Col<T>[], [id, dir]: [string, number]): T[] {
    const c = cols.find((x) => x.id === id) ?? cols[0];
    return list.sort((a, b) => (c.v(a) < c.v(b) ? -dir : c.v(a) > c.v(b) ? dir : 0));
  }

  private cycle(page: string, col: string): void {
    const s = this.sort[page];
    this.sort[page] = [col, s[0] === col ? -s[1] : 1];
    this.host.redraw();
  }

  private parts(body: HTMLElement, foot: HTMLElement, grid: HTMLElement, buttons: HTMLElement[]): HTMLElement {
    const note = h('span', { class: 'muted tk-grow', 'data-testid': 'tk-note' });
    foot.append(note, ...buttons);
    foot.hidden = false;
    this.offNote = offNotice(() => this.host.src.target);
    body.append(this.offNote.el, grid);
    return note;
  }

  private button(testid: string, label: string, run: (e: MouseEvent) => void): HTMLButtonElement {
    return h('button', { type: 'button', class: 'tool-sm', 'data-testid': testid, onclick: (e) => run(e as MouseEvent) }, label) as HTMLButtonElement;
  }

  private missing(): string {
    this.offNote?.show(this.off);
    // said above the list, with the way to the setting
    if (this.off) return '';
    if (this.unavailable) return t('Commands cannot be run over this login: there is nothing to list.');
    if (!this.data) return t('Reading…');
    return this.data.system ? '' : t('Neither systemd nor /etc/init.d scripts were found on this system.');
  }

  // ---------------------------------------------------------------- services

  services(body: HTMLElement, foot: HTMLElement): () => void {
    const current = () => this.data?.services.find((s) => s.name === this.sel);
    const run = (op: Op) => () => {
      const s = current();
      if (s) void this.change(s, op);
    };
    const start = this.button('tk-svc-start', t('Start'), run('start'));
    const stop = this.button('tk-svc-stop', t('Stop'), run('stop'));
    const restart = this.button('tk-svc-restart', t('Restart'), run('restart'));
    const kind = this.button('tk-svc-type', t('Startup type'), (e) => popupMenu(e.clientX, e.clientY, this.types(current())));
    const grid = new Grid<TaskService>(
      {
        select: (r) => ((this.sel = r.p!.name), this.host.redraw()),
        menu: (r, x, y) => {
          const s = r.p!;
          const item = (op: Op, label: string, disabled: boolean): MenuItem => ({ label, disabled, testid: `tk-m-svc-${op}`, run: () => void this.change(s, op) });
          popupMenu(x, y, [item('start', t('Start'), s.state === 'running'), item('stop', t('Stop'), s.state === 'stopped'), item('restart', t('Restart'), s.state === 'stopped'), ...(this.data?.system === 'windows' ? [null, ...this.types(s)] : [])]);
        },
        sort: (c) => this.cycle('svc', c),
      },
      'tk-svc',
    );
    const note = this.parts(body, foot, grid.el, [start, stop, restart, kind]);
    return () => {
      this.load();
      const word = (id: string, title: string, w: number, f: (s: TaskService) => string): Col<TaskService> => ({ id, title, w, v: (s) => f(s).toLowerCase(), text: f, tip: f });
      const windows = this.data?.system === 'windows';
      const cols: Col<TaskService>[] = [
        word('name', t('Name'), 260, (s) => s.name),
        { id: 'pid', title: 'PID', w: 70, num: true, v: (s) => s.pid ?? 0, text: (s) => String(s.pid ?? '') },
        word('desc', t('Description'), 240, (s) => s.desc),
        word('state', t('Status'), 110, (s) => stateName(s.state)),
        word('startup', t('Startup type'), 120, (s) => startName(s.startup)),
      ];
      const q = this.host.q().trim().toLowerCase();
      const list = (this.data?.services ?? []).filter((s) => !q || `${s.name} ${s.desc}`.toLowerCase().includes(q));
      const sort = this.sort.svc;
      grid.set(cols, this.order(list, cols, sort).map((p) => ({ key: p.name, p })), this.sel, sort);
      const s = current();
      start.disabled = !s || s.state === 'running';
      stop.disabled = restart.disabled = !s || s.state === 'stopped';
      kind.hidden = !windows;
      kind.disabled = !s;
      setText(note, this.missing() || (!this.data ? '' : this.data.system === 'initd' ? t('No systemd: /etc/init.d scripts and procd.') : t('Services: {0}', list.length)));
    };
  }

  private types(s: TaskService | undefined): MenuItem[] {
    return (['auto', 'manual', 'disabled'] as const).map((op) => ({ label: (s?.startup === op ? '● ' : '') + startName(op), disabled: !s, testid: `tk-m-type-${op}`, run: () => s && void this.change(s, op) }));
  }

  private async change(s: TaskService, op: Op): Promise<void> {
    const titles: Record<Op, string> = {
      start: t('Start “{0}”?', s.name),
      stop: t('Stop “{0}”?', s.name),
      restart: t('Restart “{0}”?', s.name),
      auto: t('Start “{0}” with the system?', s.name),
      manual: t('Start “{0}” only when asked?', s.name),
      disabled: t('Do not start “{0}” with the system?', s.name),
    };
    const labels: Record<Op, string> = { start: t('Start'), stop: t('Stop'), restart: t('Restart'), auto: startName('auto'), manual: startName('manual'), disabled: startName('disabled') };
    const risky = s.critical && op !== 'start' && op !== 'auto';
    if (!(await this.ask(titles[op], labels[op], risky))) return;
    const session = this.host.src.target;
    await this.apply((elevated) => api.tasksService(session, op, s.name, elevated));
  }

  private loadSessions(): void {
    if (this.host.src.target || this.host.src.os !== 'windows' || performance.now() - this.sessionsAsked < EVERY) return;
    this.sessionsAsked = performance.now();
    void api
      .tasksSessions()
      .then((got) => {
        this.sessions = got.sessions;
        this.host.redraw();
      })
      .catch(() => undefined);
  }

  /** The session of a user that somebody looks at now; one that is not ours first. */
  private sessionOf(user: string | undefined): UserSession | undefined {
    if (!user) return undefined;
    const name = user.toLowerCase();
    const short = (s: string) => s.slice(s.indexOf('\\') + 1);
    const same = (s: UserSession) => s.user.toLowerCase() === name || (!name.includes('\\') && short(s.user.toLowerCase()) === name);
    const found = this.sessions.filter((s) => s.connected && same(s));
    return found.find((s) => !s.current) ?? found[0];
  }

  private async disconnect(s: UserSession): Promise<void> {
    const note = s.current ? t('This is your own session: the screen will be locked out until you sign in again. Programs go on.') : t('The programs of this session go on; signing in again brings the screen back.');
    if (!(await this.ask(t('Disconnect the session of “{0}”?', s.user), t('Disconnect session'), false, note))) return;
    await this.apply((elevated) => api.tasksDisconnect(s.id, elevated));
    this.sessionsAsked = 0;
  }

  private ask(title: string, label: string, risky: boolean, note = ''): Promise<boolean> {
    return modal<boolean>((close) => {
      const go = h('button', { type: 'button', class: 'danger', 'data-testid': 'tk-confirm-ok', onclick: () => close(true) }, label) as HTMLButtonElement;
      const box = h('input', { type: 'checkbox', 'data-testid': 'tk-confirm-check' }) as HTMLInputElement;
      box.addEventListener('change', () => (go.disabled = !box.checked));
      go.disabled = risky;
      return h(
        'div',
        { role: 'dialog', 'data-testid': 'tk-confirm', class: risky ? 'tk-strict' : '' },
        h('h3', {}, title),
        note ? h('p', {}, note) : null,
        risky ? h('p', {}, t('The login, the network or the firewall depends on this: you may lose the connection to the server and not get it back.')) : null,
        risky ? h('label', { class: 'tk-check' }, box, h('span', {}, t('I understand that I may be cut off'))) : null,
        h('div', { class: 'row end' }, h('button', { type: 'button', 'data-testid': 'tk-confirm-cancel', onclick: () => close(false) }, t('Cancel')), go),
      );
    }).then((v) => v === true);
  }

  private async apply(call: (elevated: boolean) => Promise<{ done: TaskDone | null }>, elevated = false): Promise<void> {
    let done: TaskDone | null;
    try {
      done = (await call(elevated)).done;
    } catch (e) {
      return toast(e instanceof ApiError ? e.message : String(e));
    }
    // the list is read again, whatever was said
    this.asked = 0;
    this.host.redraw();
    if (!done) return toast(t('Commands cannot be run over this login: there is nothing to list.'));
    if (done.code === 'ok') return toast(t('Done'));
    if (done.code === 'cancelled') return;
    if (done.code !== 'denied') return toast(t('The action failed.'), done.message || undefined);
    // Windows can be asked for administrator rights for this one action
    if (!this.host.src.target && this.host.src.os === 'windows' && !elevated) {
      const ok = await modal<boolean>((close) =>
        h(
          'div',
          { role: 'dialog', 'data-testid': 'tk-elevate' },
          h('h3', {}, t('Access is denied.')),
          h('p', {}, t('Do this once with administrator rights? Windows will ask you to confirm. The program itself is not restarted.')),
          h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(false) }, t('Cancel')), h('button', { type: 'button', class: 'primary', 'data-testid': 'tk-elevate-ok', onclick: () => close(true) }, t('Run as administrator'))),
        ),
      );
      if (ok) await this.apply(call, true);
      return;
    }
    toast(t('Not permitted: this needs root or administrator rights.'), done.message || undefined);
  }

  // ---------------------------------------------------------------- what starts with the system

  startup(body: HTMLElement, foot: HTMLElement): () => void {
    const current = () => this.data?.startup.find((s) => s.id === this.sel);
    const flip = async (s: TaskStartup) => {
      const on = !s.enabled;
      const title = on ? t('Start “{0}” with the system?', s.name) : t('Do not start “{0}” with the system?', s.name);
      if (!(await this.ask(title, on ? t('Enable') : t('Disable'), s.critical && !on))) return;
      const session = this.host.src.target;
      await this.apply((elevated) => api.tasksStartup(session, s.id, on, elevated));
    };
    const toggle = this.button('tk-start-toggle', t('Disable'), () => {
      const s = current();
      if (s?.changeable) void flip(s);
    });
    const grid = new Grid<TaskStartup>(
      {
        select: (r) => ((this.sel = r.p!.id), this.host.redraw()),
        menu: (r, x, y) => popupMenu(x, y, [{ label: r.p!.enabled ? t('Disable') : t('Enable'), disabled: !r.p!.changeable, testid: 'tk-m-start', run: () => void flip(r.p!) }]),
        sort: (c) => this.cycle('start', c),
      },
      'tk-start',
    );
    const note = this.parts(body, foot, grid.el, [toggle]);
    return () => {
      this.load();
      const word = (id: string, title: string, w: number, f: (s: TaskStartup) => string): Col<TaskStartup> => ({ id, title, w, v: (s) => f(s).toLowerCase(), text: f, tip: f });
      const cols: Col<TaskStartup>[] = [
        word('name', t('Name'), 260, (s) => s.name),
        word('source', t('Source'), 190, (s) => sourceName(s.source)),
        word('state', t('Status'), 110, (s) => (s.enabled ? t('Enabled') : t('Disabled'))),
        word('command', t('Command line'), 280, (s) => s.command),
      ];
      // only Windows names who made a program
      if (this.data?.startup.some((s) => s.publisher)) cols.splice(1, 0, word('publisher', t('Publisher'), 190, (s) => s.publisher));
      const q = this.host.q().trim().toLowerCase();
      const list = (this.data?.startup ?? []).filter((s) => !q || `${s.name} ${s.command}`.toLowerCase().includes(q));
      const sort = this.sort.start;
      grid.set(cols, this.order(list, cols, sort).map((p) => ({ key: p.id, p })), this.sel, sort);
      const s = current();
      setText(toggle, s && !s.enabled ? t('Enable') : t('Disable'));
      toggle.disabled = !s?.changeable;
      setText(note, this.missing() || (this.off ? '' : s && !s.changeable ? t('Lines of crontab are only shown.') : t('What starts with the system. Entries are switched off and on, never removed.')));
    };
  }

  // ---------------------------------------------------------------- users

  users(body: HTMLElement, foot: HTMLElement): () => void {
    type Row = { name: string; full: string; cpu: number; mem: number; count: string; proc?: Proc };
    const grid: Grid<Row> = new Grid<Row>(
      {
        select: (r) => ((this.sel = r.key), this.host.redraw()),
        toggle: (r) => {
          if (!this.open.delete(r.p!.full)) this.open.add(r.p!.full);
          this.host.redraw();
        },
        open: (r) => r.p!.proc && this.host.properties(r.p!.proc),
        menu: (r, x, y) => {
          if (r.p!.proc) return this.host.menu(r.p!.proc, x, y);
          const s = this.sessionOf(r.p!.full);
          if (s) popupMenu(x, y, [{ label: t('Disconnect session'), testid: 'tk-m-disconnect', run: () => void this.disconnect(s) }]);
        },
      },
      'tk-users',
    );
    // the row of a user is `u<name>`
    const picked = () => this.sessionOf(this.sel.startsWith('u') && !this.sel.includes(' ') ? this.sel.slice(1) : undefined);
    const off = this.button('tk-disconnect', t('Disconnect session'), () => {
      const s = picked();
      if (s) void this.disconnect(s);
    });
    const windows = !this.host.src.target && this.host.src.os === 'windows';
    const note = this.parts(body, foot, grid.el, windows ? [off] : []);
    return () => {
      this.loadSessions();
      off.disabled = !picked();
      const cols: Col<Row>[] = [
        { id: 'name', title: t('User'), w: 260, v: (r) => r.name.toLowerCase(), text: (r) => r.name, tip: (r) => r.full },
        { id: 'cpu', title: t('CPU'), w: 90, num: true, v: (r) => r.cpu, text: (r) => share(r.cpu) },
        { id: 'mem', title: t('Memory'), w: 100, num: true, v: (r) => r.mem, text: (r) => (r.mem ? fmtBytes(r.mem) : '') },
        { id: 'count', title: t('Processes'), w: 90, num: true, v: (r) => r.count, text: (r) => r.count },
      ];
      const by = new Map<string, Proc[]>();
      for (const p of this.host.src.procs) {
        if (p.dead) continue;
        const list = by.get(p.user || '—');
        if (list) list.push(p);
        else by.set(p.user || '—', [p]);
      }
      const sum = (l: Proc[], f: (p: Proc) => number) => l.reduce((a, p) => a + f(p), 0);
      const q = this.host.q().trim().toLowerCase();
      const rows: GridRow<Row>[] = [];
      const users = [...by].filter(([u]) => !q || u.toLowerCase().includes(q)).sort((a, b) => sum(b[1], (p) => p.mem) - sum(a[1], (p) => p.mem));
      for (const [user, list] of users) {
        const open = this.open.has(user);
        rows.push({ key: `u${user}`, depth: 0, expandable: true, open, p: { name: list[0].user ? shortUser(list[0]) : user, full: user, cpu: sum(list, (p) => p.cpu ?? 0), mem: sum(list, (p) => p.mem), count: String(list.length) } });
        if (open) for (const p of list.slice().sort((a, b) => (b.cpu ?? 0) - (a.cpu ?? 0) || b.mem - a.mem).slice(0, 50)) rows.push({ key: `u${user} ${p.pid}:${p.start}`, depth: 1, p: { name: p.name, full: p.name, cpu: p.cpu ?? 0, mem: p.mem, count: '', proc: p } });
      }
      grid.set(cols, rows, this.sel);
      setText(note, t('Users: {0}', by.size));
    };
  }
}
