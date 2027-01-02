// The touch interface (Android). The look is the program's own (`style.css`, themes, icons, dialogs, the terminal, the
// file panel, the editor, the task manager); only the arrangement is different (`mobile.css`, mockups/android.html).
import './mobile.css';
import { aboutDialog } from '../about';
import { api, ApiError, Connected, onNotices, ServerView } from '../api';
import { ConnectOpts, connectFlow, holdAnswers, serverKeyOf, setAskGate } from '../connect';
import { changeMasterDialog, serverForm, settingsDialog } from '../dialogs';
import { clear, confirmDialog, h, modal, promptDialog, toast } from '../dom';
import { EditorDraft, EditorPane } from '../editor';
import { exportFlow, importFlow } from '../exchange';
import { Explorer, useTouchRows } from '../explorer';
import { setWhoHost } from '../holders';
import { applyLanguage, t } from '../i18n';
import { iconFor, iconKey } from '../iconkit';
import { icon } from '../icons';
import { setLanguageReload } from '../platform';
import { monitors } from '../monitor';
import { MonitorPane } from '../monpane';
import { getSettings, loadSettings, onSettings, updateSettings } from '../settings';
import { TerminalView } from '../terminal';
import { applyTheme, effectiveTheme } from '../themes';
import { Titlebar } from '../titlebar';
import { errText, pref, pwField } from '../util';
import { installPicker, native, PickedFile, dropWhenUploaded } from './native';
import { push } from './nav';
import { phonePage } from './phone';
import { gestures, keyRow, ALL_KEYS, Key, keyLabel, keyOrder, setKeyOrder } from './terminal-touch';
import { installSlider, page, sheet } from './widgets';

type View = 'term' | 'files' | 'tasks';

interface Session {
  key: string;
  info: Connected;
  opts: ConnectOpts;
  el: HTMLElement;
  term: TerminalView;
  explorer: Explorer;
  view: View;
  listed: boolean;
  tasks: { pane: MonitorPane; release: () => void } | null;
  unregister: (() => void) | null;
  banner: HTMLElement;
  retry: number;
  state: 'busy' | 'ok' | 'off';
  /** While the connection is lost: what is typed for this server is kept (see `holdAnswers`). */
  release: (() => void) | null;
  reconnecting: Promise<boolean> | null;
  /** Gives up the attempt that runs now. */
  abort: (() => void) | null;
  /** Folder to open first (a session taken over after the page was loaded again). */
  startPath?: string;
  /** Unsaved files that could not be shown again yet: opened after the reconnection. */
  drafts: { path: string; draft: EditorDraft }[];
}

const wideScreen = matchMedia('(min-width: 900px)');
const app = document.getElementById('app')!;
const titlebar = new Titlebar();
const listPane = h('aside', { class: 'm-list', 'data-testid': 'm-list' });
const head = h('div', { class: 'm-head', 'data-testid': 'm-head' });
const stage = h('div', { class: 'm-stage' });
const nav = h('nav', { class: 'm-nav', 'data-testid': 'm-nav' });
const root = h('div', { class: 'm-app' }, titlebar.el, listPane, h('main', { class: 'm-main' }, head, stage), nav);
const empty = h('div', { class: 'm-empty muted' }, t('Choose a server.'));
const cover = h('div', { class: 'm-cover' });

const sessions: Session[] = [];
let current: Session | null = null;
let servers: ServerView[] = [];
let folders: { id: string; name: string; parent?: string | null }[] = [];
let placement: Record<string, string> = {};
let filter = '';
const closed = new Set<string>();
let counter = 0;
let forgetSessionLayer: (() => void) | null = null;

/** A new language waits for the open sessions to be closed (see `setLanguageReload`). */
let languagePending = false;
const keepInBackground = () => pref.get('m-background') !== '0';

// ---------------------------------------------------------------- the server list

function serverRow(s: ServerView): HTMLElement {
  const files = s.kind === 'sftp';
  const open = sessions.some((x) => x.opts.serverId === s.id);
  const row = h(
    'li',
    { class: 'srv' + (current?.opts.serverId === s.id ? ' selected' : ''), role: 'option', tabindex: '0', 'data-testid': 'server-item', 'data-id': s.id, onclick: () => void connect(s), oncontextmenu: (e) => (e.preventDefault(), serverMenu(s)) },
    h('span', { class: 'srv-ico' }, iconFor(iconKey('server', s.id), files ? 'upload' : 'terminal', 20)),
    h('div', { class: 'grow' }, h('div', { class: 'srv-name' }, s.name), h('div', { class: 'sub' }, `${s.username}@${s.host}:${s.port}`)),
    open ? h('span', { class: 'm-dot', title: t('Connected') }) : null,
    h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Actions'), 'data-testid': 'server-more', onclick: (e) => (e.stopPropagation(), serverMenu(s)) }, icon('more', 18)),
  );
  return row;
}

function renderRows(list: HTMLElement): void {
  clear(list);
  const q = filter.trim().toLowerCase();
  const match = (s: ServerView) => !q || `${s.name} ${s.username}@${s.host}`.toLowerCase().includes(q);
  const shown = servers.filter(match);
  if (!servers.length) list.append(h('li', { class: 'empty' }, t('No sessions yet.')));
  else if (!shown.length) list.append(h('li', { class: 'empty' }, t('Nothing found.')));
  const level = (parent: string | null, depth: number) => {
    for (const f of folders.filter((x) => (x.parent ?? null) === parent)) {
      const inside = (id: string): boolean => shown.some((s) => placement[`server:${s.id}`] === id) || folders.some((x) => x.parent === id && inside(x.id));
      if (q && !inside(f.id)) continue;
      const isClosed = closed.has(f.id) && !q;
      list.append(
        h(
          'li',
          { class: 'm-folder', 'data-testid': 'folder', style: `padding-left:${8 + depth * 16}px`, onclick: () => (isClosed ? closed.delete(f.id) : closed.add(f.id), renderLists()), oncontextmenu: (e) => (e.preventDefault(), folderMenu(f)) },
          h('span', { class: 'fi dir' }, icon('folder', 18)),
          h('span', { class: 'grow' }, f.name),
          h('span', { class: 'muted' }, isClosed ? '▸' : '▾'),
        ),
      );
      if (!isClosed) level(f.id, depth + 1);
    }
    for (const s of shown.filter((x) => (placement[`server:${x.id}`] ?? null) === parent)) {
      const row = serverRow(s);
      row.style.paddingLeft = `${8 + depth * 16}px`;
      list.append(row);
    }
  };
  level(null, 0);
}

function listView(): HTMLElement {
  const list = h('ul', { class: 'servers', 'data-testid': 'server-list' });
  const search = h('input', { type: 'search', placeholder: t('Search sessions'), 'aria-label': t('Search sessions'), 'data-testid': 'search', value: filter, oninput: (e) => ((filter = (e.target as HTMLInputElement).value), renderRows(list)) });
  const phone = h(
    'button',
    { type: 'button', class: 'm-phone srv', 'data-testid': 'this-phone', onclick: () => void phonePage() },
    h('span', { class: 'srv-ico' }, icon('activity', 20)),
    h('div', { class: 'grow left' }, h('div', { class: 'srv-name' }, t('This phone')), h('div', { class: 'sub' }, t('Performance and apps'))),
  );
  renderRows(list);
  return h(
    'div',
    { class: 'm-listview' },
    h(
      'div',
      { class: 'm-head m-listhead' },
      h('div', { class: 'm-brandbox' }, h('span', { class: 'm-brand' }, icon('terminal', 18), ' d256 Shell'), h('div', { class: 'sub', 'data-testid': 'open-count' }, t('Open sessions: {0}', sessions.length))),
      h('span', { class: 'grow' }),
      sessions.length ? countButton() : null,
      h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Settings'), 'data-testid': 'settings', onclick: () => settingsPage() }, icon('settings', 20)),
      h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Lock'), 'data-testid': 'lock', onclick: () => void lockNow() }, icon('lock', 20)),
    ),
    phone,
    list,
    h(
      'div',
      { class: 'm-bottom' },
      search,
      h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Notes'), 'data-testid': 'notes', onclick: () => void notesPage() }, icon('note', 20)),
      h('button', { type: 'button', class: 'primary m-ib', 'aria-label': t('New server'), 'data-testid': 'add', onclick: () => addMenu() }, icon('plus', 20)),
    ),
  );
}

/** The list beside the session: only where there is room for it (the narrow screen has the list in the middle). */
function fillSide(): void {
  if (wideScreen.matches) listPane.replaceChildren(listView());
  else listPane.replaceChildren();
}

function renderLists(): void {
  fillSide();
  if (!current) {
    stage.querySelector('.m-home')?.remove();
    stage.append(h('div', { class: 'm-home' }, wideScreen.matches ? empty : listView()));
  }
}

async function reload(): Promise<void> {
  const [s, f] = await Promise.all([api.listServers(), api.foldersGet()]);
  servers = s;
  folders = f.folders;
  placement = f.placement;
  renderLists();
}

function addMenu(): void {
  sheet(t('New'), [
    { label: t('New server'), icon: 'server', testid: 'add-server', run: () => void editServer(undefined, 'ssh') },
    { label: t('New SFTP connection'), icon: 'upload', testid: 'add-sftp', run: () => void editServer(undefined, 'sftp') },
    { label: t('New folder'), icon: 'folder-plus', testid: 'add-folder', run: () => void folderName(undefined) },
  ]);
}

async function editServer(s?: ServerView, kind: 'ssh' | 'sftp' = 'ssh'): Promise<void> {
  if (await serverForm(s, kind)) await reload();
}

async function folderName(f?: { id: string; name: string; parent?: string | null }): Promise<void> {
  const name = await promptDialog(f ? t('Rename folder') : t('New folder'), t('Name'), f?.name ?? '');
  if (!name?.trim()) return;
  await api.folderSave({ id: f?.id, name: name.trim(), parent: f?.parent }).catch((e) => toast(errText(e)));
  await reload();
}

function folderMenu(f: { id: string; name: string; parent?: string | null }): void {
  sheet(f.name, [
    { label: t('Rename'), icon: 'rename', run: () => void folderName(f) },
    { label: t('Delete'), icon: 'trash', danger: true, run: () => void confirmDialog(t('Delete folder “{0}”?', f.name), t('The items inside move one level up.'), t('Delete'), true).then(async (ok) => {
      if (!ok) return;
      await api.folderDelete(f.id);
      await reload();
    }) },
  ]);
}

function moveToFolder(s: ServerView): void {
  sheet(
    t('Move to folder'),
    [{ id: null as string | null, name: t('Without a folder') }, ...folders].map((f) => ({ label: f.name, icon: 'folder' as const, run: () => void api.folderPlace([`server:${s.id}`], f.id).then(reload) })),
  );
}

function serverMenu(s: ServerView): void {
  sheet(s.name, [
    { label: t('Connect'), icon: 'plug', testid: 'menu-connect', run: () => void connect(s, true) },
    { label: t('Edit'), icon: 'edit', testid: 'menu-edit', run: () => void editServer(s) },
    { label: t('Duplicate'), icon: 'copy', run: () => void api.duplicateServer(s.id).then(reload) },
    { label: t('Move to folder'), icon: 'folder', run: () => moveToFolder(s) },
    {
      label: t('Delete'),
      icon: 'trash',
      danger: true,
      testid: 'menu-delete',
      run: () =>
        void confirmDialog(t('Delete server “{0}”?', s.name), t('The saved password will be removed.'), t('Delete'), true).then(async (ok) => {
          if (!ok) return;
          await api.deleteServer(s.id).catch((e) => toast(errText(e)));
          await reload();
        }),
    },
  ]);
}

// ---------------------------------------------------------------- sessions

function countButton(): HTMLElement {
  return h('button', { type: 'button', class: 'm-ib m-count', 'data-testid': 'switch', 'aria-label': t('Open sessions'), onclick: () => switcher() }, h('span', {}, String(sessions.length)));
}

function switcher(): void {
  const close = sheet(
    t('Open sessions'),
    [],
    [
      ...sessions.map((s) =>
        h(
          'div',
          { class: 'srv' + (s === current ? ' selected' : ''), 'data-testid': 'open-session', onclick: () => (close(), show(s)) },
          h('span', { class: 'srv-ico' }, icon('terminal', 20)),
          h('div', { class: 'grow' }, h('div', { class: 'srv-name' }, s.info.name), h('div', { class: 'sub' }, `${s.info.username}@${s.info.host}`)),
          h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Close'), 'data-testid': 'close-session', onclick: (e) => (e.stopPropagation(), close(), closeSession(s)) }, icon('close', 16)),
        ),
      ),
      h('button', { type: 'button', class: 'm-act', 'data-testid': 'connect-more', onclick: () => (close(), toList()) }, icon('plus', 20), h('span', {}, t('Connect another'))),
      h('p', { class: 'muted m-pad' }, t('Quick switch: swipe the title to the left or right.')),
    ],
  );
}

async function connect(s: ServerView, another = false): Promise<void> {
  const open = sessions.find((x) => x.opts.serverId === s.id);
  if (open && !another) return show(open);
  const opts: ConnectOpts = { label: s.name, serverId: s.id };
  const info = await connectFlow(opts);
  if (info) await openSession(opts, info, s);
}

async function openSession(opts: ConnectOpts, info: Connected, s: Pick<ServerView, 'id' | 'kind'>, saved?: SavedSession, live?: Live): Promise<void> {
  const key = `m${++counter}`;
  const filesOnly = s.kind === 'sftp';
  const session = { key, info, opts, view: saved?.view ?? (filesOnly ? 'files' : 'term'), listed: false, tasks: null, unregister: null, retry: 0, state: 'busy', release: null, reconnecting: null, abort: null, startPath: saved?.path, drafts: [] } as unknown as Session;
  const explorer = new Explorer(info.session_id, {
    onOpenFile: (path) => void editFile(session, path, false),
    onNewFile: (path) => void editFile(session, path, true),
    onReconnect: () => reconnect(session, true),
    extraItems: (items) => (items.every((i) => i.entry.kind === 'file') ? [{ label: t('Share…'), icon: 'link' as const, run: () => void shareFiles(session, items.map((i) => i.path)) }] : []),
  });
  session.explorer = explorer;
  const term = new TerminalView(info.session_id, s.id, {
    onState: (st) => {
      session.state = st;
      renderTabs();
    },
    onClose: () => closeSession(session),
    // the shell ended by itself with an error: most often the network went away
    onExit: (code) => code !== 0 && lost(session),
    onRestart: () => back(session),
  }, { label: info.name });
  session.term = term;
  const selBar = h('div', { class: 'm-selbar', 'data-testid': 'selbar' });
  const keys = keyRow(() => term);
  session.banner = h('div', { class: 'm-lost', 'data-testid': 'lost' });
  session.el = h(
    'div',
    { class: 'm-session', 'data-testid': 'session', 'data-view': session.view },
    session.banner,
    h('div', { class: 'm-files' }, explorer.el),
    h('div', { class: 'm-term' }, selBar, term.el, keys),
    h('div', { class: 'm-tasks' }),
  );
  sessions.push(session);
  if (!info.sftp_error) session.unregister = monitors.register(`server:${s.id}:${key}`, info.name, () => session.info.session_id);
  stage.append(session.el);
  show(session);
  gestures(term, selBar);
  if (info.sftp_error) explorer.showUnavailable(info.sftp_error);
  // taken over: the connection may be gone meanwhile; then the text is empty and a reconnection is offered
  const gone = !!live && !live.sessions.includes(info.session_id);
  if (gone) dead(session);
  else if (!filesOnly) {
    requestAnimationFrame(() => {
      const running = saved?.term && live?.terms.some((x) => x.id === saved.term) ? saved.term : null;
      void (running ? term.attach(running).catch(() => term.start()) : term.start()).then(() => keys.dispatchEvent(new Event('d256-attach')));
    });
  }
  keepAlive();
}

function renderTabs(): void {
  titlebar.setTabs(
    [{ id: 'home', title: t('Home'), icon: 'home' }, ...sessions.map((s) => ({ id: s.key, title: s.info.name, icon: 'terminal', closable: true, state: s.state }))],
    current?.key ?? 'home',
    { onSelect: (id) => (id === 'home' ? toList() : show(sessions.find((s) => s.key === id)!)), onClose: (id) => closeSession(sessions.find((s) => s.key === id)!), onAdd: () => addMenu() },
  );
}

function renderHead(): void {
  clear(head);
  nav.replaceChildren();
  const s = current;
  root.classList.toggle('in-session', !!s);
  if (!s) return;
  const views: [View, Parameters<typeof icon>[0], string][] = [
    ['term', 'terminal', t('Terminal')],
    ['files', 'folder', t('Files')],
    ['tasks', 'activity', t('Task Manager')],
  ];
  const filesOnly = !!servers.find((x) => x.id === s.opts.serverId && x.kind === 'sftp');
  const button = ([v, ico, label]: [View, Parameters<typeof icon>[0], string]) =>
    h('button', { type: 'button', class: s.view === v ? 'on' : '', 'data-testid': `view-${v}`, 'aria-pressed': String(s.view === v), onclick: () => setView(s, v) }, icon(ico, 20), h('span', {}, label));
  nav.append(...views.filter(([v]) => !(filesOnly && v === 'term')).map(button));
  const title = h('div', { class: 'grow m-title', 'data-testid': 'title', onclick: () => switcher() }, h('div', { class: 'srv-name' }, `${s.info.name} ▾`), h('div', { class: 'sub' }, `${s.info.username}@${s.info.host}`));
  let from: number | null = null;
  title.addEventListener('touchstart', (e) => (from = e.touches[0].clientX), { passive: true });
  title.addEventListener('touchend', (e) => {
    if (from === null) return;
    const dx = e.changedTouches[0].clientX - from;
    from = null;
    if (Math.abs(dx) < 60 || sessions.length < 2) return;
    e.preventDefault();
    show(sessions[(sessions.indexOf(s) + (dx < 0 ? 1 : sessions.length - 1)) % sessions.length]);
  });
  // wide screens: terminal and files are side by side, the switch is between them and the task manager
  const seg = h('span', { class: 'tk-seg m-wideseg' }, h('button', { type: 'button', class: s.view !== 'tasks' ? 'on' : '', 'data-testid': 'wide-term', onclick: () => setView(s, filesOnly ? 'files' : 'term') }, filesOnly ? t('Files') : t('Terminal')), h('button', { type: 'button', class: s.view === 'tasks' ? 'on' : '', 'data-testid': 'wide-tasks', onclick: () => setView(s, 'tasks') }, t('Task Manager')));
  head.append(
    h('button', { type: 'button', class: 'm-ib m-back', 'aria-label': t('Back'), 'data-testid': 'back', onclick: () => toList() }, icon('chevron-left', 20)),
    title,
    seg,
    h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Keyboard'), 'data-testid': 'keyboard', onclick: () => s.term.term.focus() }, icon('edit', 18)),
    countButton(),
  );
}

function setView(s: Session, view: View): void {
  s.view = view;
  s.el.dataset.view = view;
  if ((view === 'files' || wideScreen.matches) && !s.listed && !s.info.sftp_error) {
    s.listed = true;
    void s.explorer.load(s.startPath ?? s.info.home ?? undefined);
  }
  if (view === 'tasks') openTasks(s);
  else if (view === 'term') setTimeout(() => s.term.show(), 0);
  renderHead();
}

function openTasks(s: Session): void {
  const host = s.el.querySelector<HTMLElement>('.m-tasks')!;
  if (!s.tasks) {
    const watch = monitors.watch(`server:${s.opts.serverId}:${s.key}`, () => current === s && s.view === 'tasks' && !document.hidden, () => null);
    const pane = new MonitorPane(watch.src, { session: () => s.info.session_id, openFolder: (dir) => (setView(s, 'files'), void s.explorer.load(dir)) });
    s.tasks = { pane, release: watch.release };
    host.append(pane.el);
  }
  s.tasks.pane.shown();
}

function show(s: Session): void {
  current = s;
  stage.querySelector('.m-home')?.remove();
  for (const x of sessions) x.el.style.display = x === s ? '' : 'none';
  forgetSessionLayer ??= push(() => {
    forgetSessionLayer = null;
    toList();
  });
  setView(s, s.view);
  renderTabs();
  fillSide();
}

/** The list of servers; the sessions stay open. */
function toList(): void {
  forgetSessionLayer?.();
  forgetSessionLayer = null;
  current = null;
  for (const x of sessions) x.el.style.display = 'none';
  renderHead();
  renderTabs();
  renderLists();
}

function closeSession(s: Session): void {
  const i = sessions.indexOf(s);
  if (i < 0) return;
  sessions.splice(i, 1);
  clearTimeout(s.retry);
  s.abort?.();
  s.release?.();
  s.release = null;
  s.explorer.cancelSizes();
  s.tasks?.pane.dispose();
  s.tasks?.release();
  s.unregister?.();
  s.term.dispose();
  s.el.remove();
  const gone = api.disconnect(s.info.session_id).catch(() => undefined);
  if (languagePending && !sessions.length) void gone.finally(() => location.reload());
  keepAlive();
  if (current === s) {
    if (sessions.length) show(sessions[Math.max(0, i - 1)]);
    else toList();
  } else {
    renderTabs();
    renderHead();
    fillSide();
  }
}

function hideBanner(s: Session): void {
  clearTimeout(s.retry);
  s.retry = 0;
  clear(s.banner);
  s.banner.classList.remove('on');
}

function banner(s: Session, text: string, buttons: Node[]): void {
  clearTimeout(s.retry);
  s.retry = 0;
  clear(s.banner);
  s.banner.classList.add('on');
  s.banner.append(h('b', {}, t('The connection is lost')), h('p', { 'data-testid': 'lost-text' }, text), h('div', { class: 'row end' }, ...buttons));
}

const stayButton = (s: Session) =>
  h('button', { type: 'button', 'data-testid': 'lost-stay', onclick: () => (s.abort?.(), (s.abort = null), hideBanner(s), s.release?.(), (s.release = null)) }, t('Do not retry'));
const againButton = (s: Session) => h('button', { type: 'button', class: 'primary', 'data-testid': 'lost-reconnect', onclick: () => void reconnect(s, true) }, t('Reconnect'));

/** Working again: nothing is kept for its sake, a moment later (ssh of a new terminal may still ask). */
function back(s: Session): void {
  hideBanner(s);
  const release = s.release;
  s.release = null;
  if (release) window.setTimeout(release, 60_000);
}

/** No reconnection by itself any more; the button stays. */
function dead(s: Session, why?: string): void {
  banner(s, why ?? t('The output of the terminal is kept.'), [stayButton(s), againButton(s)]);
}

/** The connection went away: say so and try again after a countdown (the output stays on the screen). */
function lost(s: Session, left = 5): void {
  if (!sessions.includes(s) || s.reconnecting) return;
  s.release ??= holdAnswers(serverKeyOf(s.opts));
  banner(s, navigator.onLine ? t('Trying again in {0} s. The output of the terminal is kept.', left) : t('No network. The output of the terminal is kept.'), [stayButton(s), againButton(s)]);
  if (!navigator.onLine) return;
  s.retry = window.setTimeout(() => (left > 1 ? lost(s, left - 1) : void reconnect(s)), 1000);
}

/** One reconnection of a session at a time; the questions of all of them come one by one (see `connectFlow`). */
function reconnect(s: Session, manual = false): Promise<boolean> {
  if (s.reconnecting) return s.reconnecting;
  s.release ??= holdAnswers(serverKeyOf(s.opts));
  let given = false;
  let why: string | undefined;
  banner(s, t('Reconnecting…'), [stayButton(s)]);
  const cancelled = () => given || !sessions.includes(s) || !s.release;
  s.reconnecting = connectFlow(s.opts, { manual, quiet: true, dropped: cancelled, onError: (m) => (why = m), onAttempt: (cancel) => (s.abort = () => ((given = true), cancel())) })
    .then((info) => {
      if (!info) {
        if (!cancelled()) dead(s, why);
        return false;
      }
      if (!sessions.includes(s)) {
        void api.disconnect(info.session_id).catch(() => undefined);
        return false;
      }
      const old = s.info.session_id;
      s.info = info;
      s.explorer.setSession(info.session_id);
      s.term.setSession(info.session_id);
      void api.disconnect(old).catch(() => undefined);
      back(s);
      // Enter in an ended terminal starts a new shell below the output that is there
      if (s.term.running === null) s.term.term.input('\r');
      if (s.listed) void s.explorer.load(s.explorer.currentPath || undefined);
      void openDrafts(s);
      return true;
    })
    .finally(() => {
      s.reconnecting = null;
      s.abort = null;
    });
  return s.reconnecting;
}

window.addEventListener('online', () => sessions.filter((s) => s.banner.classList.contains('on')).forEach((s) => void reconnect(s)));

let alive = -1;
/** While there are sessions, a foreground service with a notification keeps the process (and its connections). */
function keepAlive(): void {
  const count = keepInBackground() ? sessions.length : 0;
  if (count === alive) return;
  alive = count;
  void native('keepAlive', { count, title: 'd256 Shell', text: t('Open sessions: {0}', count), channel: t('Connections in the background') }).catch(() => undefined);
}

// ---------------------------------------------------------------- files

const editors = new Map<string, { pane: EditorPane; session: Session; path: string }>();

async function editFile(s: Session, path: string, isNew: boolean): Promise<void> {
  const id = `${s.key}:${path}`;
  if (editors.has(id)) return;
  const name = path.split('/').pop() ?? path;
  let view: ReturnType<typeof page> | null = null;
  const pane = new EditorPane(path, {
    session: () => s.info.session_id,
    reconnect: () => reconnect(s),
    onDirty: () => undefined,
    onClose: () => view?.close(),
  });
  try {
    await pane.load(isNew);
  } catch (e) {
    toast(errText(e));
    return;
  }
  const keys = h('div', { class: 'm-keys', 'data-testid': 'ed-keys' });
  for (const k of ['Tab', '↑', '↓', '←', '→', '{', '}', '|', '/', '~', '$', '=']) {
    const b = h('button', { type: 'button', 'data-testid': `edkey-${k}` }, k);
    b.addEventListener('pointerdown', (e) => e.preventDefault());
    b.addEventListener('click', () => pane.touchKey(k));
    keys.append(b);
  }
  view = page(name, 'editor-page', {
    onClose: () => {
      pane.dispose();
      editors.delete(id);
    },
    canClose: () => {
      if (!pane.dirty) return true;
      void confirmDialog(t('Close without saving?'), t('The changes in “{0}” will be lost.', name), t('Close'), true).then((ok) => {
        if (!ok) return;
        pane.dirty = false;
        view?.close();
      });
      return false;
    },
  });
  view.body.append(pane.el, keys);
  editors.set(id, { pane, session: s, path });
}

// ---------------------------------------------------------------- a page that is loaded again
// Android may replace the window, and the renderer of the web view may die: the connections and terminals run on in the
// core, and what the page had open is written there (memory only, no passwords) so that the new page takes it over.

interface SavedSession {
  info: Connected;
  opts: ConnectOpts;
  kind: ServerView['kind'];
  view: View;
  term: string | null;
  path?: string;
}

interface SavedState {
  sessions: SavedSession[];
  current: number;
  editors: { session: number; path: string; draft: EditorDraft | null }[];
}

interface Live {
  sessions: string[];
  terms: { id: string; session: string }[];
}

let restored = false;
let written = '';

function saveState(): void {
  if (!opened || !restored) return;
  const state: SavedState = {
    current: current ? sessions.indexOf(current) : -1,
    sessions: sessions.map((s) => {
      const { label, serverId, host, port, username } = s.opts;
      return { info: s.info, opts: { label, serverId, host, port, username }, kind: servers.find((x) => x.id === s.opts.serverId)?.kind ?? 'ssh', view: s.view, term: s.term.running, path: s.listed ? s.explorer.currentPath || undefined : s.startPath };
    }),
    editors: [
      ...[...editors.values()].filter((e) => sessions.includes(e.session)).map((e) => ({ session: sessions.indexOf(e.session), path: e.path, draft: e.pane.draft() })),
      ...sessions.flatMap((s, i) => s.drafts.map((d) => ({ session: i, path: d.path, draft: d.draft as EditorDraft | null }))),
    ],
  };
  const now = JSON.stringify(state);
  if (now === written) return;
  written = now;
  void api.pageStateSet(state).catch(() => (written = ''));
}
setInterval(saveState, 1000);

/** Open the files again whose unsaved text waits in the session. */
async function openDrafts(s: Session): Promise<void> {
  for (const d of [...s.drafts]) {
    await editFile(s, d.path, d.draft.isNew);
    const open = editors.get(`${s.key}:${d.path}`);
    if (!open) continue; // it stays waiting
    open.pane.restore(d.draft);
    s.drafts = s.drafts.filter((x) => x !== d);
  }
}

async function restore(): Promise<void> {
  const r = await api.pageStateGet<SavedState>().catch(() => null);
  if (!r) return;
  const saved = r.state?.sessions ?? [];
  const kept: (Session | undefined)[] = [];
  for (const x of saved) {
    await openSession(x.opts, x.info, { id: x.opts.serverId ?? '', kind: x.kind }, x, r);
    kept.push(sessions[sessions.length - 1]);
  }
  // what nothing of the page knows of any more is closed: no shell runs on unseen
  for (const term of r.terms) if (!saved.some((x) => x.term === term.id)) void api.termClose(term.id).catch(() => undefined);
  for (const id of r.sessions) if (!saved.some((x) => x.info.session_id === id)) void api.disconnect(id).catch(() => undefined);
  const was = kept[r.state?.current ?? -1];
  if (was) show(was);
  else toList();
  for (const e of r.state?.editors ?? []) {
    const s = kept[e.session];
    if (!s) continue;
    if (e.draft) s.drafts.push({ path: e.path, draft: e.draft });
    else await editFile(s, e.path, false);
  }
  for (const s of sessions) await openDrafts(s);
  if (sessions.some((s) => s.drafts.length)) toast(t('Unsaved changes are kept: the file opens again after the reconnection.'));
}

async function shareFiles(s: Session, paths: string[]): Promise<void> {
  const r = await native<{ dir?: string }>('pickFolder', { purpose: 'share' });
  if (!r.dir) return;
  const { transfers } = await import('../api');
  try {
    const job = await transfers.start({ session_id: s.info.session_id, kind: 'download', dest: r.dir, items: paths.map((path) => ({ path, action: 'replace' as const })) });
    const wait = window.setInterval(() => {
      void transfers.list().then((list) => {
        const j = list.find((x) => x.id === job.id);
        if (j && (j.state === 'queued' || j.state === 'running')) return;
        clearInterval(wait);
        if (j?.state === 'done') void native('share', { dir: r.dir });
        else toast(j?.error ?? t('Error'));
      });
    }, 500);
  } catch (e) {
    toast(errText(e));
  }
}

/** Files another app sent with "Share": upload them into the folder shown. */
async function takeShared(): Promise<void> {
  const r = await native<{ files?: PickedFile[] }>('takeShared').catch((e) => {
    toast(t('The shared file cannot be read: {0}', errText(e)));
    return { files: [] as PickedFile[] };
  });
  const files = r.files ?? [];
  if (!files.length) return;
  const names = files.map((f) => f.name).join(', ');
  const targets = sessions.filter((s) => !s.info.sftp_error);
  if (!targets.length) {
    sheet(t('Shared with d256 Shell: {0}', names), [], [h('p', { class: 'muted m-pad' }, t('Connect to a server, then share the file again.'))]);
    void native('discard', { paths: files.map((f) => f.path) });
    return;
  }
  sheet(
    t('Upload “{0}” to', names),
    targets.map((s) => ({
      label: `${s.info.name}: ${s.explorer.currentPath || s.info.home || '/'}`,
      icon: 'upload' as const,
      testid: 'share-target',
      run: () => {
        show(s);
        setView(s, 'files');
        const paths = files.map((f) => f.path);
        void dropWhenUploaded(paths).then(() => s.explorer.upload(paths, s.explorer.currentPath || s.info.home || '/'));
      },
    })),
  );
}

// ---------------------------------------------------------------- pages

async function notesPage(): Promise<void> {
  const view = page(t('Notes'), 'notes-page');
  const draw = async () => {
    const { notes } = await api.noteList();
    clear(view.body);
    view.body.append(
      h(
        'ul',
        { class: 'servers' },
        ...notes.map((n) => h('li', { class: 'srv', 'data-testid': 'note', onclick: () => void editNote(n.id) }, h('span', { class: 'srv-ico' }, icon('note', 20)), h('div', { class: 'grow' }, h('div', { class: 'srv-name note-title' }, n.title)))),
      ),
      h('button', { type: 'button', class: 'primary m-wide', 'data-testid': 'note-new', onclick: () => void editNote() }, icon('plus', 16), t('New note')),
    );
  };
  const editNote = async (id?: string) => {
    const note = id ? await api.noteGet(id) : { id: undefined as string | undefined, title: '', text: '' };
    const title = h('input', { type: 'text', value: note.title, placeholder: t('Title'), 'data-testid': 'note-title' }) as HTMLInputElement;
    const text = h('textarea', { class: 'm-note', 'data-testid': 'note-text', 'aria-label': t('Notes') }) as HTMLTextAreaElement;
    text.value = note.text;
    let noteId = note.id;
    let saved = title.value + '\0' + text.value;
    const save = async () => {
      if (title.value + '\0' + text.value === saved) return;
      saved = title.value + '\0' + text.value;
      noteId = (await api.noteSave({ id: noteId, title: title.value.trim() || t('Note'), text: text.value })).id;
      await draw();
    };
    const remove = h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Delete'), onclick: () => void confirmDialog(t('Delete?'), title.value, t('Delete'), true).then(async (ok) => {
      if (!ok) return;
      if (noteId) await api.noteDelete(noteId);
      saved = title.value + '\0' + text.value;
      p.close();
      await draw();
    }) }, icon('trash', 18));
    // saved when the page is left: nothing is lost by "Back"
    const p = page(t('Note'), 'note-page', { onClose: () => void save(), tools: [remove] });
    p.body.append(title, text);
  };
  await draw();
}

function row(title: string, sub: string, value: string, testid: string, run: () => void): HTMLElement {
  return h('button', { type: 'button', class: 'm-setting', 'data-testid': testid, onclick: run }, h('span', { class: 'grow left' }, h('span', { class: 'srv-name' }, title), h('span', { class: 'sub' }, sub)), h('span', { class: 'm-value' }, value));
}

/** The size of the terminal font without the settings dialog (two fingers on the terminal change it too). */
function fontRow(done: () => void): HTMLElement {
  const size = getSettings().font_size;
  const step = (by: number, label: string, testid: string) =>
    h('button', { type: 'button', class: 'm-step', 'data-testid': testid, onclick: () => void updateSettings({ font_size: Math.max(10, Math.min(24, size + by)) }).then(done) }, label);
  return h('div', { class: 'm-setting' }, h('span', { class: 'grow left' }, h('span', { class: 'srv-name' }, t('Terminal font size')), h('span', { class: 'sub' }, t('Also with two fingers on the terminal'))), step(-1, 'A−', 'font-smaller'), h('b', { 'data-testid': 'font-size' }, String(size)), step(1, 'A+', 'font-larger'));
}

async function keysDialog(): Promise<void> {
  const on = new Set(keyOrder());
  // the shown ones first, in their order
  const list: Key[] = [...keyOrder(), ...ALL_KEYS.filter((k) => !on.has(k))];
  const rows = h('div', { class: 'm-keylist' });
  const draw = () =>
    rows.replaceChildren(
      ...list.map((k, i) => {
        const box = h('input', { type: 'checkbox', checked: on.has(k), onchange: () => (box.checked ? on.add(k) : on.delete(k)) }) as HTMLInputElement;
        const up = h('button', { type: 'button', 'aria-label': t('Move up'), 'data-testid': `keyup-${k}`, disabled: i === 0, onclick: () => (([list[i - 1], list[i]] = [list[i], list[i - 1]]), draw()) }, icon('up', 16));
        return h('div', { class: 'm-keyitem', 'data-testid': 'keyitem' }, h('label', { class: 'check grow' }, box, ' ' + keyLabel(k)), up);
      }),
    );
  draw();
  const save = await modal<boolean>((close) =>
    h(
      'div',
      { role: 'dialog', 'data-testid': 'keys-dialog' },
      h('h3', {}, t('Key row')),
      rows,
      h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(false) }, t('Cancel')), h('button', { type: 'button', class: 'primary', 'data-testid': 'keys-save', onclick: () => close(true) }, t('Save'))),
    ),
  );
  if (save) setKeyOrder(list.filter((k) => on.has(k)));
}

function settingsPage(): void {
  const view = page(t('Settings'), 'settings-page');
  let bio: { available?: boolean; enrolled?: boolean } = {};
  const draw = () => {
    const s = getSettings();
    const on = (v: boolean) => (v ? t('On') : t('Off'));
    const lockName = s.auto_lock_minutes ? t('{0} min', s.auto_lock_minutes) : t('Never');
    const toggle = (key: string, def: boolean) => {
      pref.set(key, (pref.get(key) ?? (def ? '1' : '0')) === '1' ? '0' : '1');
      draw();
    };
    view.body.replaceChildren(
      row(t('Appearance and terminal'), t('Theme, colour scheme, language, font, paste warnings'), '›', 'set-all', () => void settingsDialog().then(draw)),
      fontRow(draw),
      row(t('Key row'), t('Which buttons and in what order'), t('Buttons: {0}', keyOrder().length), 'set-keys', () => void keysDialog().then(draw)),
      row(t('Fingerprint unlock'), bio.available ? t('Opens the vault without the master password. After a restart of the phone the password is needed.') : t('This phone has no fingerprint set up.'), on(!!bio.enrolled), 'set-bio', () => void toggleBio()),
      row(t('Lock after'), t('Without actions in the app'), lockName, 'set-lock', () =>
        sheet(
          t('Lock after'),
          [1, 5, 15, 60, 0].map((m) => ({ label: m ? t('{0} min', m) : t('Never'), testid: `lock-${m}`, run: () => void updateSettings({ auto_lock_minutes: m }).then(draw) })),
        ),
      ),
      row(t('Keep connections in the background'), t('A permanent notification; uses the battery'), on(keepInBackground()), 'set-background', () => {
        toggle('m-background', true);
        keepAlive();
      }),
      row(t('Forbid screenshots'), t('In the whole app. Screens with passwords always forbid them.'), on(pref.get('m-noshot') === '1'), 'set-noshot', () => {
        toggle('m-noshot', false);
        secure();
      }),
      row(t('Export servers'), t('One encrypted file, with the servers you choose'), '›', 'set-export', () => void exportFlow()),
      row(t('Import servers'), t('From an exported file or from vault.bin of the computer'), '›', 'set-import', () => void importFlow().then(async (ok) => {
        if (ok) await reload();
      })),
      row(t('Change master password…'), '', '›', 'set-master', () => void changeMasterDialog()),
      row(t('About'), 'd256 Shell', '›', 'set-about', () => void aboutDialog()),
    );
  };
  const refresh = async () => {
    bio = await native<{ available?: boolean; enrolled?: boolean }>('bioAvailable').catch(() => ({}));
    draw();
  };
  const toggleBio = async () => {
    if (!bio.available) return;
    try {
      if (bio.enrolled) await native('bioClear');
      else await native('bioEnable');
    } catch (e) {
      toast(errText(e));
    }
    await refresh();
  };
  draw();
  void refresh();
}

// ---------------------------------------------------------------- the vault

function authCard(title: string, ...kids: (Node | string | null)[]): HTMLElement {
  return h('div', { class: 'auth' }, h('div', { class: 'auth-card' }, h('div', { class: 'logo' }, icon('terminal', 28)), h('h1', {}, title), ...kids));
}

function showSetup(): void {
  const p1 = pwField('master1', t('Master password (at least 8 characters)'), 'new-password');
  const p2 = pwField('master2', t('Repeat the master password'), 'new-password');
  const err = h('div', { class: 'error', 'data-testid': 'error' });
  const create = async () => {
    err.textContent = '';
    if (p1.value !== p2.value) return void (err.textContent = t('The passwords do not match.'));
    try {
      await api.createVault(p1.value);
      p1.value = p2.value = '';
      // a phone is lost more easily than a computer
      await updateSettings({ auto_lock_minutes: 5 });
      await openApp();
    } catch (e) {
      err.textContent = errText(e);
    }
  };
  const importFirst = async () => {
    err.textContent = '';
    if (p1.value !== p2.value || p1.value.length < 8) return void (err.textContent = t('First choose the master password of this phone.'));
    try {
      await create();
      if (await importFlow()) await reload();
    } catch (e) {
      err.textContent = errText(e);
    }
  };
  cover.replaceChildren(
    authCard(
      t('Create a master password'),
      h('p', {}, t('It encrypts the passwords of your servers, which are stored on this phone only.')),
      h('p', { class: 'warn' }, t('The master password cannot be recovered: if you forget it, the saved passwords will be lost.')),
      h('form', { class: 'col', onsubmit: (e) => (e.preventDefault(), void create()) }, p1, p2, err, h('button', { class: 'primary', type: 'submit', 'data-testid': 'create' }, t('Create vault')), h('button', { type: 'button', 'data-testid': 'import-first', onclick: () => void importFirst() }, icon('download', 16), t('Create and import from the computer'))),
    ),
  );
  document.body.append(cover);
}

function showUnlock(backupExists: boolean, done: () => Promise<void>): void {
  const pw = pwField('master', t('Master password'));
  const err = h('div', { class: 'error', 'data-testid': 'error' });
  const actions = h('div', { class: 'col' });
  const finish = async () => {
    pw.value = '';
    await done();
  };
  const submit = async () => {
    err.textContent = '';
    try {
      await api.unlock(pw.value);
      void native('bioPasswordTyped').catch(() => undefined);
      await finish();
    } catch (e) {
      err.textContent = errText(e);
      if (e instanceof ApiError && (e.code === 'vault_missing' || e.code === 'vault_corrupt' || backupExists)) {
        actions.replaceChildren(
          h(
            'button',
            {
              type: 'button',
              'data-testid': 'restore',
              onclick: () => void api.restoreBackup(pw.value).then(finish, (x) => (err.textContent = errText(x))),
            },
            t('Restore from backup'),
          ),
        );
      }
    }
  };
  const finger = async () => {
    err.textContent = '';
    try {
      const r = await native<{ state?: string; reason?: string }>('bioUnlock');
      if (r.state === 'unlocked') return await finish();
      if (r.reason === 'reboot') err.textContent = t('The phone was restarted: enter the master password.');
    } catch (e) {
      err.textContent = errText(e);
    }
  };
  const fingerButton = h('button', { type: 'button', class: 'm-finger', 'aria-label': t('Fingerprint unlock'), 'data-testid': 'finger', onclick: () => void finger() }, icon('shield', 36));
  fingerButton.style.display = 'none';
  cover.replaceChildren(authCard('d256 Shell', h('p', {}, t('Enter the master password to open the vault.')), fingerButton, h('form', { class: 'col', onsubmit: (e) => (e.preventDefault(), void submit()) }, pw, err, h('button', { class: 'primary', type: 'submit', 'data-testid': 'unlock' }, t('Unlock')), actions)));
  document.body.append(cover);
  void native<{ enrolled?: boolean }>('bioAvailable').then((b) => {
    if (!b.enrolled) return;
    fingerButton.style.display = '';
    void finger();
  });
}

let locked = false;

/** By hand: like on the computer, the open sessions end. */
async function lockNow(): Promise<void> {
  if (sessions.length && !(await confirmDialog(t('Lock?'), t('The open sessions will be closed.'), t('Lock')))) return;
  for (const s of [...sessions]) closeSession(s);
  await api.lock();
  locked = true;
  showUnlock(false, async () => {
    locked = false;
    cover.remove();
    await reload();
  });
}

/** After a while without actions: the vault closes and the screen is covered; the sessions and their text stay. */
async function lockIdle(): Promise<void> {
  locked = true;
  // a question a connection waits for stays, under the cover
  document.querySelectorAll('.modal-back:not(.asks), .m-veil, .ctx-menu').forEach((e) => e.remove());
  await api.lock();
  showUnlock(false, async () => {
    locked = false;
    cover.remove();
    await reload();
  });
}

let active = Date.now();
for (const ev of ['pointerdown', 'keydown', 'touchstart']) document.addEventListener(ev, () => (active = Date.now()), true);
const idle = () => {
  const m = getSettings().auto_lock_minutes;
  if (!locked && opened && m > 0 && Date.now() - active > m * 60_000) void lockIdle();
};
setInterval(idle, 10_000);
// timers sleep while the app is in the background: look again when it returns
document.addEventListener('visibilitychange', () => {
  if (document.hidden) return;
  idle();
  if (opened && !locked) void takeShared();
});

let secured: boolean | null = null;
/** No screenshots while a password field is on the screen (or anywhere, if so chosen). */
function secure(): void {
  const on = pref.get('m-noshot') === '1' || !!document.querySelector('input[type="password"]');
  if (on === secured) return;
  secured = on;
  document.documentElement.dataset.secure = on ? '1' : '0';
  void native('secure', { on }).catch(() => undefined);
}
new MutationObserver(secure).observe(document.body, { childList: true, subtree: true });

function theme(): void {
  applyTheme();
  const { c, dark } = effectiveTheme(getSettings());
  void native('bars', { color: c[1], dark }).catch(() => undefined);
}

let opened = false;
async function openApp(): Promise<void> {
  opened = true;
  cover.remove();
  app.replaceChildren(root);
  for (const s of sessions) s.el.style.display = 'none';
  renderHead();
  renderTabs();
  await reload();
  if (!restored) {
    await restore();
    restored = true;
  }
  await takeShared();
}

export async function startMobile(): Promise<void> {
  document.documentElement.classList.add('is-mobile');
  const viewport = document.querySelector('meta[name="viewport"]');
  viewport?.setAttribute('content', 'width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no');
  await loadSettings().catch(() => undefined);
  theme();
  onSettings(theme);
  onNotices((list) => list.forEach((n) => toast(t(n.msg, ...n.args))));
  matchMedia('(prefers-color-scheme: light)').addEventListener('change', theme);
  if (applyLanguage(getSettings().language)) return location.reload();
  setLanguageReload(() => {
    if (!sessions.length) return location.reload();
    languagePending = true;
    toast(t('The language changes when the open sessions are closed.'));
  });
  installSlider();
  installPicker();
  setAskGate(
    () =>
      new Promise((resolve) => {
        const wait = () => (locked ? void setTimeout(wait, 300) : resolve());
        wait();
      }),
  );
  useTouchRows(52);
  wideScreen.addEventListener('change', () => {
    renderLists();
    if (current) setView(current, current.view);
  });
  setWhoHost({
    tabOfTerm: (term) => {
      const s = sessions.find((x) => x.term.id === term);
      return s ? { title: s.info.name, close: () => closeSession(s) } : null;
    },
    showProcess: (session, pid, start) => {
      const s = sessions.find((x) => x.info.session_id === session);
      if (!s) return null;
      return () => {
        show(s);
        setView(s, 'tasks');
        s.tasks?.pane.reveal(pid, start);
      };
    },
  });
  (window as unknown as { __d256Shared: () => void }).__d256Shared = () => void (opened && !locked && takeShared());
  // leftovers of files that went through the app
  void native('discard', {}).catch(() => undefined);
  try {
    const st = await api.status();
    if (st.state === 'no_vault') return showSetup();
    if (st.state === 'unlocked') return await openApp();
    showUnlock(st.backup_exists, openApp);
  } catch (e) {
    app.textContent = t('Start error: {0}', errText(e));
  }
}
