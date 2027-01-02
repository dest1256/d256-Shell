// Main window layout (MobaXterm-like): toolbar, left rail + sessions sidebar, tabbed work area, status bar.
import { watchClone, wantsPrefill } from './clone';
import { PaneSet } from './panes';
import { api, ApiError, Connected, inTauri, ScriptItem, ServerView, ShellProfile } from './api';
import { iconFor, iconKey, pickIcon } from './iconkit';
import { createNotes, createScripts, createTerminals, Section } from './sections';
import { createFolders, decorateRows, registerSpring } from './folders';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { connectFlow, holdAnswers, serverKeyOf } from './connect';
import { changeMasterDialog, serverForm, settingsDialog } from './dialogs';
import { engineName, overridesFor, watchOverrides } from './layers';
import { clear, confirmDialog, h, modal, popupMenu, promptDialog, toast } from './dom';
import { Explorer } from './explorer';
import { SftpManager } from './sftpmgr';
import { setWhoHost } from './holders';
import type { MonitorPane } from './monpane';
import { MonitorBar, barParts } from './monbar';
import { LOCAL_TARGET, monitors } from './monitor';
import { MonitorColumn } from './moncol';
import { getSettings, onSettings, reloadSettings, updateSettings } from './settings';
import { autoCheck, dismissUpdate, openRelease } from './updates';
import { icon } from './icons';
import { TerminalView } from './terminal';
import { Titlebar } from './titlebar';
import { attachTabDrag } from './tabdrag';
import { pref } from './util';
import { t, locale } from './i18n';
import { setLanguageReload } from './platform';

declare const __APP_VERSION__: string;

export interface ShellDeps {
  screen: HTMLElement;
  titlebar: Titlebar;
  onLock: () => void;
}

const MIN_SIDEBAR = 200;
const MAX_SIDEBAR = 560;

interface Tab {
  id: string;
  title: string;
  icon: string;
  iconKey?: string;
  view: HTMLElement;
  closable: boolean;
  /** Backend sessions owned by this tab (more than one after an SFTP reconnect); all closed with the tab. */
  sessions?: string[];
  state?: 'busy' | 'ok' | 'off';
  /** Client of the terminal: shown as a badge on the tab. */
  engine?: 'openssh' | 'builtin';
  /** Clients of the files and the monitor, for the badge tooltip. */
  engineTitle?: string;
  onShow?: () => void;
  dispose?: () => void;
  /** Unsaved editor changes inside the tab. */
  dirty?: () => boolean;
  /** A local shell, script or note (no remote session: closing needs no connection warning). */
  local?: boolean;
  /** Script id of a run tab (a click on the script switches to it while it runs). */
  runKey?: string;
  /** Open a live copy of the terminal (same server, new shell, previous output shown above). */
  duplicate?: () => void | Promise<void>;
  /** Stop what runs in the terminal of this tab and start it again (a script is read from its file again). */
  restart?: () => Promise<void>;
  /** Type a line into the shell of this SSH tab (the manager's unpack command, after the user confirmed it). */
  typeLine?: (line: string) => boolean;
  /** The backend ids of the terminals of the tab. */
  terminals?: () => (string | null)[];
  /** The task manager of the tab with a process selected. */
  showProcess?: (pid: number, start: string) => void;
  /** The tab as it is written down for the next start (null: not restored). */
  saved?: () => SavedTab | null;
  /** How this SSH tab was connected: the SFTP manager of the same server logs in the same way. */
  connect?: { opts: Parameters<typeof connectFlow>[0]; initialDir?: string | null };
}

/** One tab of the last run, as written to settings.json (nothing secret: a server id, titles, folders and file names). */
export interface SavedTab {
  kind: 'ssh' | 'sftp' | 'note' | 'script' | 'run';
  /** server id (ssh, sftp), note id or script id (`run`: a script that was running, started again when Settings say so) */
  id: string;
  title: string;
  dir?: string;
  localDir?: string;
  files?: string[] | { side: 'L' | 'R'; path: string }[];
  active?: boolean;
}

/** `user@host[:port]` -> parts, or null. */
export function parseQuick(s: string): { username: string; host: string; port: number } | null {
  const m = /^([^@\s:]+)@([^:\s]+)(?::(\d{1,5}))?$/.exec(s.trim());
  if (!m) return null;
  const port = m[3] ? Number(m[3]) : 22;
  if (port < 1 || port > 65535) return null;
  return { username: m[1], host: m[2], port };
}

export async function showShell({ screen, titlebar, onLock }: ShellDeps): Promise<void> {
  monitors.countLocal();
  clear(screen);
  let servers: ServerView[] = [];
  let selected: string | null = null;
  const tabs: Tab[] = [];
  type SectionName = 'sessions' | 'terminals' | 'scripts' | 'notes' | 'sftp' | 'folders';
  let section: SectionName = 'sessions';
  let activeId = 'home';
  let counter = 0;

  const list = h('ul', { class: 'servers', 'data-testid': 'server-list', role: 'listbox' });
  const sftpList = h('ul', { class: 'servers', 'data-testid': 'sftp-list', role: 'listbox' });
  const search = h('input', { type: 'search', placeholder: t('Search sessions'), 'data-testid': 'search', 'aria-label': t('Search sessions') }) as HTMLInputElement;
  const quick = h('input', { type: 'text', placeholder: t('user@host:port: quick connect'), 'data-testid': 'quick', 'aria-label': t('Quick connect'), spellcheck: 'false' }) as HTMLInputElement;
  const home = h('div', { class: 'home', 'data-testid': 'home' });
  const work = h('main', { class: 'work' }, home);
  const statusCount = h('span', { 'data-testid': 'status-count' });
  const statusSessions = h('span', { 'data-testid': 'status-sessions' });
  const statusUpdate = h('span', { class: 'st-update', 'data-testid': 'update-banner' });
  statusUpdate.style.display = 'none';

  // ---------- remembered tabs ----------
  let lastSaved = JSON.stringify(getSettings().saved_tabs);
  let saveTimer = 0;
  /** The open tabs in a form that can be written down. */
  function snapshotTabs(): SavedTab[] {
    const out: SavedTab[] = [];
    for (const tb of tabs) {
      let rec: SavedTab | null = tb.saved?.() ?? null;
      if (!rec && tb.id.startsWith('script:')) rec = { kind: 'script', id: tb.id.slice(7), title: tb.title.replace(/ ●$/, '') };
      else if (!rec && tb.id.startsWith('note:') && !tb.id.startsWith('note:new')) rec = { kind: 'note', id: tb.id.slice(5), title: tb.title };
      if (rec) out.push({ ...rec, active: tb.id === activeId });
    }
    return out;
  }
  let saving: Promise<unknown> = Promise.resolve();
  function writeTabs(): Promise<unknown> {
    const st = getSettings();
    if (!st.restore_tabs && !st.saved_tabs.length) return saving;
    const list = st.restore_tabs ? snapshotTabs() : [];
    const text = JSON.stringify(list);
    if (text === lastSaved) return saving;
    lastSaved = text;
    saving = saving.then(() => updateSettings({ saved_tabs: list as unknown as Record<string, unknown>[] })).catch(() => undefined);
    return saving;
  }
  /** Written down at once (a tab was moved, the vault is about to be locked), else a moment later. */
  function saveNow(): Promise<unknown> {
    if (locking || !shellReady) return saving;
    window.clearTimeout(saveTimer);
    return writeTabs();
  }
  function scheduleSave(): void {
    if (locking || !shellReady) return;
    window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => void writeTabs(), 400);
  }
  let shellReady = false;

  // ---------- tabs ----------
  const homeTab: Tab = { id: 'home', title: t('Home'), icon: 'home', view: home, closable: false };
  tabs.push(homeTab);

  function renderTabs(reveal = true): void {
    for (const t of tabs) t.view.style.display = t.id === activeId ? '' : 'none';
    titlebar.setTabs(
      tabs.map((t) => ({ id: t.id, title: t.title, icon: t.icon, iconKey: t.iconKey, closable: t.closable, state: t.state, badge: t.engine ? engineName(t.engine) : undefined, badgeTitle: t.engineTitle })),
      activeId,
      { onSelect: activate, onAdd: () => void add(), onClose: (id) => void closeTab(id), onRename: (id) => void renameTab(id), onContext: (id, x, y) => tabMenu(id, x, y), onMove: (id, to) => moveTab(id, to) },
      reveal,
    );
    renderOpenTabs();
    scheduleSave();
    const n = tabs.filter((t) => t.state === 'ok').length;
    statusSessions.textContent = n ? t('Connected: {0}', n) : '';
  }
  let onActivate: (id: string) => void = () => undefined;
  setWhoHost({
    tabOfTerm: (term) => {
      const tb = tabs.find((x) => x.terminals?.().includes(term));
      return tb ? { title: tb.title, close: () => void closeTab(tb.id) } : null;
    },
    showProcess: (session, pid, start) => {
      const has = (x: Tab | undefined) => (x?.showProcess ? x : undefined);
      let tb: Tab | undefined;
      if (session === null) {
        // this computer: any local tab, the one in front first
        const local = (x: Tab) => !!x.local && !!x.showProcess;
        tb = has(tabs.find((x) => x.id === activeId && local(x))) ?? tabs.find(local);
      } else {
        const mine = tabs.find((x) => x.sessions?.includes(session));
        // the SFTP manager has a login of its own: the terminal tab of the same saved server shows it
        tb = has(mine) ?? (mine?.iconKey ? tabs.find((x) => x.iconKey === mine.iconKey && !!x.showProcess) : undefined);
      }
      if (!tb) return null;
      const found = tb;
      return () => {
        activate(found.id);
        found.showProcess!(pid, start);
      };
    },
  });

  function activate(id: string): void {
    activeId = id;
    renderTabs();
    onActivate(id);
    tabs.find((t) => t.id === id)?.onShow?.();
  }
  function switchTab(delta: number): void {
    const i = tabs.findIndex((t) => t.id === activeId);
    activate(tabs[(i + delta + tabs.length) % tabs.length].id);
  }
  /** Put a tab at the place `to` among those that can be moved (Home stays first). Only the order of the headers
   * changes: what the tab shows is not touched, and the active tab stays the active one. */
  function moveTab(id: string, to: number, reveal = false): void {
    const from = tabs.findIndex((x) => x.id === id);
    const at = Math.max(1, Math.min(tabs.length - 1, to + 1));
    if (from < 1 || from === at) return;
    const focused = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('[data-tab]')?.dataset.testid;
    tabs.splice(at, 0, ...tabs.splice(from, 1));
    renderTabs(reveal);
    if (focused) document.querySelector<HTMLElement>(`[data-testid="${CSS.escape(focused)}"]`)?.focus();
    if (reveal) openTabsEl.querySelector('.vtab.active')?.scrollIntoView({ block: 'nearest' });
    void saveNow();
  }
  /** The active tab one place towards the start (-1) or the end (+1). */
  function shiftTab(id: string, delta: number, reveal = false): void {
    const i = tabs.findIndex((x) => x.id === id);
    if (i > 0) moveTab(id, i - 1 + delta, reveal);
  }
  async function renameTab(id: string): Promise<void> {
    const tab = tabs.find((x) => x.id === id);
    if (!tab) return;
    const name = await promptDialog(t('Rename tab'), t('Name'), tab.title, 'OK');
    if (name?.trim()) {
      tab.title = name.trim();
      renderTabs();
    }
  }
  /** Restart the terminal of a tab. A running one asks first (switch off in Settings or with the check box). */
  async function restartTab(id: string): Promise<void> {
    const tab = tabs.find((x) => x.id === id);
    if (!tab?.restart) return;
    if ((tab.state ?? 'off') !== 'off' && getSettings().confirm_restart) {
      const ok = await modal<{ never: boolean }>((close) => {
        const never = h('input', { type: 'checkbox', 'data-testid': 'restart-never' }) as HTMLInputElement;
        return h(
          'form',
          { role: 'dialog', 'data-testid': 'restart-dialog', onsubmit: (e) => (e.preventDefault(), close({ never: never.checked })) },
          h('h3', {}, t('Restart “{0}”?', tab.title)),
          h('p', {}, tab.local ? t('The program running in it will be stopped and started again.') : t('The terminal will be opened again: the programs running in it are interrupted. The files and the explorer stay.')),
          h('label', { class: 'check' }, never, ' ' + t("Don't ask again")),
          h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'restart-cancel' }, t('Cancel')), h('button', { type: 'submit', class: 'danger', 'data-testid': 'restart-ok' }, t('Restart'))),
        );
      });
      if (!ok) return;
      if (ok.never) await updateSettings({ confirm_restart: false });
    }
    activate(id);
    await tab.restart();
  }

  /** The menu of a tab (right click). */
  function tabMenu(id: string, x: number, y: number): void {
    const tab = tabs.find((t) => t.id === id);
    if (!tab || !tab.closable) return;
    const i = tabs.findIndex((t) => t.id === id);
    const others = tabs.filter((t) => t.closable && t.id !== id);
    const right = tabs.slice(i + 1).filter((t) => t.closable);
    const closeMany = async (list: Tab[]) => {
      for (const t of list) {
        if (tabs.includes(t)) await closeTab(t.id);
      }
    };
    const left = getSettings().tabs_position === 'left';
    popupMenu(x, y, [
      { label: t('Restart'), hint: 'Ctrl+Shift+R', disabled: !tab.restart, testid: 'tabmenu-restart', run: () => void restartTab(id) },
      { label: t('Duplicate'), hint: tab.duplicate ? 'Ctrl+Shift+D' : '', disabled: !tab.duplicate, testid: 'tabmenu-duplicate', run: () => void tab.duplicate?.() },
      { label: t('Rename'), testid: 'tabmenu-rename', run: () => void renameTab(id) },
      { label: t('SFTP manager'), disabled: !tab.connect, testid: 'tabmenu-sftp', run: () => void openSftpManager(tab.connect!.opts, tab.connect!.initialDir, tab) },
      null,
      { label: left ? t('Move up') : t('Move left'), hint: id === activeId ? 'Ctrl+Shift+PageUp' : '', disabled: i <= 1, testid: 'tabmenu-move-back', run: () => shiftTab(id, -1) },
      { label: left ? t('Move down') : t('Move right'), hint: id === activeId ? 'Ctrl+Shift+PageDown' : '', disabled: i >= tabs.length - 1, testid: 'tabmenu-move-forward', run: () => shiftTab(id, 1) },
      null,
      { label: t('Close tab'), hint: 'Ctrl+Shift+W', testid: 'tabmenu-close', run: () => void closeTab(id) },
      { label: t('Close other tabs'), disabled: !others.length, testid: 'tabmenu-close-others', run: () => void closeMany(others) },
      { label: t('Close tabs to the right'), disabled: !right.length, testid: 'tabmenu-close-right', run: () => void closeMany(right) },
    ]);
  }

  // ---------- a new language ----------
  // The window is loaded again for it. That must not happen under open sessions: their tabs would be gone while the
  // shells run on the servers, unseen.
  let languagePending = false;
  const somethingRuns = () => tabs.some((x) => x.closable && (x.sessions?.length || (x.state ?? 'off') !== 'off' || x.dirty?.()));
  async function restartForLanguage(): Promise<void> {
    languagePending = false;
    await saveNow(); // the tabs come back when Settings say so
    locking = true;
    for (const x of tabs) x.dispose?.();
    await api.closeAll().catch(() => undefined);
    location.reload();
  }
  async function changeLanguage(): Promise<void> {
    if (!somethingRuns()) return restartForLanguage();
    const now = await confirmDialog(
      t('Change the language now?'),
      t('The window has to be loaded again: the open sessions will be closed, the programs running in them interrupted, unsaved changes lost. After “Cancel” the language changes when these tabs are closed.'),
      t('Close and change'),
      true,
    );
    if (now) await restartForLanguage();
    else languagePending = true;
  }
  setLanguageReload(() => void changeLanguage());

  async function closeTab(id: string): Promise<void> {
    const tab = tabs.find((x) => x.id === id);
    if (!tab || !tab.closable) return;
    const unsaved = tab.dirty?.() ? ' ' + t('There are UNSAVED changes in open files, they will be lost.') : '';
    if (((tab.state ?? 'off') !== 'off' || unsaved) && !(await confirmDialog(tab.local ? t('Close the tab?') : t('Close the session?'), tab.local ? t('The programs running in “{0}” will be interrupted.{1}', tab.title, unsaved) : t('Connection to “{0}” will be closed and the programs running in it will be interrupted.{1}', tab.title, unsaved), t('Close'), true))) return;
    tab.dispose?.();
    for (const s of tab.sessions ?? []) void api.disconnect(s).catch(() => undefined);
    tab.view.remove();
    tabs.splice(tabs.indexOf(tab), 1);
    if (activeId === id) activate('home');
    else renderTabs();
    if (languagePending && !somethingRuns()) await restartForLanguage();
  }

  /** The monitor column to the right of a terminal (the ticked indicators of the chosen target), folded by the button of
   * the bar and resized by its splitter; the choice is remembered. */
  function monitorColumn(own: string, active: () => boolean): { el: HTMLElement; split: HTMLElement; toggle: () => void; dispose: () => void } {
    // the details exist only while the column is shown (a folded column draws nothing and has no elements)
    let detail: MonitorColumn | null = null;
    const el = h('div', { class: 'mon-col', 'data-testid': 'mon-col' });
    const w = Number(pref.get('mon-col-width'));
    el.style.width = `${w >= 260 && w <= 900 ? w : 340}px`;
    const split = h('div', { class: 'splitter mon-col-split', role: 'separator', 'aria-orientation': 'vertical', 'data-testid': 'mon-col-splitter' });
    const show = (on: boolean) => {
      el.classList.toggle('hidden', !on);
      split.classList.toggle('hidden', !on);
      pref.set('mon-col', on ? '1' : '0');
      if (on && !detail) {
        detail = new MonitorColumn(own, active);
        el.append(detail.el);
      } else if (!on && detail) {
        detail.dispose();
        detail.el.remove();
        detail = null;
      }
    };
    show(pref.get('mon-col') === '1');
    split.addEventListener('pointerdown', (e) => {
      const x0 = e.clientX;
      const w0 = el.getBoundingClientRect().width;
      split.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => (el.style.width = `${Math.min(900, Math.max(260, w0 - (ev.clientX - x0)))}px`);
      const up = () => {
        split.removeEventListener('pointermove', move);
        split.removeEventListener('pointerup', up);
        pref.set('mon-col-width', String(Math.round(el.getBoundingClientRect().width)));
      };
      split.addEventListener('pointermove', move);
      split.addEventListener('pointerup', up);
    });
    return { el, split, toggle: () => show(el.classList.contains('hidden')), dispose: () => detail?.dispose() };
  }

  // ---------- local tabs: shells, scripts, notes ----------
  let localCounter = 0;
  const dropTab = (tb: Tab) => {
    tb.dispose?.();
    tb.view.remove();
    tabs.splice(tabs.indexOf(tb), 1);
    if (activeId === tb.id) activate('home');
    else renderTabs();
  };
  const sectionCtx = {
    openTerminal: (p: ShellProfile) => openTerminal(p),
    openScript: (it: ScriptItem) => void openScriptTab(it),
    runScript: (it: ScriptItem, copy = false) => openRunTab(it, copy),
    retitle: (sid: string) => retitleScript(sid),
    openNote: (id?: string) => void openNoteTab(id),
    closeTabs: (prefix: string) => {
      for (const tb of [...tabs]) if (tb.id.startsWith(prefix)) dropTab(tb);
    },
    refreshHome: () => renderHome(),
    putInFolder: (key: string, name: string) => void sections.folders.putInFolder(key, name),
  };
  const sections = {
    terminals: createTerminals(sectionCtx),
    scripts: createScripts(sectionCtx),
    notes: createNotes(sectionCtx),
    folders: createFolders({
      connectServer: (s) => void connectServer(s),
      openTerminal: (p) => openTerminal(p),
      runScript: (it) => openRunTab(it),
      openNote: (id) => void openNoteTab(id),
      refreshHome: () => renderHome(),
    }),
  } satisfies Record<'terminals' | 'scripts' | 'notes' | 'folders', Section>;

  function addLocalTab(tab: Tab): void {
    tab.local = true;
    work.append(tab.view);
    tabs.push(tab);
    activate(tab.id);
  }

  function localTerminal(title: string, key: string | undefined, local: { profile?: string; script?: string }, testid: string, runKey?: string): void {
    const id = `local${++localCounter}`;
    const tab: Tab = { id, title, icon: 'terminal', iconKey: key, closable: true, state: 'busy', runKey, view: h('div', { class: 'session', 'data-testid': testid }) };
    const term = new TerminalView('', undefined, {
      onClose: () => void closeTab(id),
      onState: (st) => {
        if (tab.state === st) return;
        tab.state = st;
        renderTabs();
      },
    }, { testid: 'local-terminal', local });
    // the explorer of THIS computer on the left, like the SFTP explorer of an SSH tab
    const panes = new PaneSet();
    const explorer = new Explorer('local', {
      onOpenFile: (path) => void openLocalFile(path),
      onNewFile: (path) => void createLocalFile(path),
    }, true);
    const exWrap = h('div', { class: 'session-ex', 'data-testid': 'local-ex' }, explorer.el);
    const savedW = Number(pref.get('explorer-width'));
    exWrap.style.width = `${savedW >= 240 && savedW <= 900 ? savedW : 360}px`;
    const split = h('div', { class: 'splitter', role: 'separator', 'aria-orientation': 'vertical', 'data-testid': 'local-ex-splitter' });
    split.addEventListener('pointerdown', (e) => {
      const x0 = e.clientX;
      const w0 = exWrap.getBoundingClientRect().width;
      split.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => (exWrap.style.width = `${Math.min(900, Math.max(240, w0 + ev.clientX - x0))}px`);
      const up = () => {
        split.removeEventListener('pointermove', move);
        split.removeEventListener('pointerup', up);
        pref.set('explorer-width', String(Math.round(exWrap.getBoundingClientRect().width)));
      };
      split.addEventListener('pointermove', move);
      split.addEventListener('pointerup', up);
    });
    // load of THIS computer (processor, memory, disks, network, video card): a bar under the terminal and a column on the right
    const watch = monitors.watch(LOCAL_TARGET, () => activeId === id, () => (panes.active === 'monitor' ? null : barParts()));
    const mon = watch.src;
    const mcol = monitorColumn(LOCAL_TARGET, () => activeId === id);
    const bar = new MonitorBar(mon, () => void openPerformance(), undefined, () => mcol.toggle());
    bar.setVisible(getSettings().monitor_enabled);
    const offSettings = onSettings((st) => bar.setVisible(st.monitor_enabled));
    /** The graphs: "Performance" of the task manager. */
    async function openPerformance(): Promise<void> {
      await openManager();
      monitorPane?.performance();
    }
    async function openManager(): Promise<void> {
      if (panes.has('monitor')) return panes.activate('monitor');
      const { MonitorPane } = await import('./monpane');
      if (panes.has('monitor')) return panes.activate('monitor');
      const pane = (monitorPane = new MonitorPane(mon, {
        session: null,
        openFolder: (dir) => {
          exWrap.hidden = false;
          void explorer.load(dir);
        },
      }));
      panes.add({ id: 'monitor', title: t('Task Manager'), view: pane.el, closable: true, onShow: () => pane.shown(), dispose: () => pane.dispose() });
    }
    panes.add({ id: 'term', title: t('Terminal'), view: h('div', { class: 'session-term' }, h('div', { class: 'term-col' }, term.el, bar.el)), closable: false, onShow: () => term.show() });
    tab.view.append(exWrap, split, panes.el, mcol.split, mcol.el);
    tab.onShow = () => panes.activate(panes.active || 'term');
    tab.dispose = () => {
      term.dispose();
      watch.release();
      bar.dispose();
      mcol.dispose();
      offSettings();
      panes.disposeAll();
    };
    tab.dirty = () => panes.anyDirty();
    tab.restart = () => term.restart();
    tab.duplicate = () => localTerminal(title, key, local, testid, runKey);
    let monitorPane: MonitorPane | null = null;
    tab.terminals = () => [term.id];
    tab.showProcess = (pid, start) => void openManager().then(() => monitorPane?.reveal(pid, start));
    // a script that is running is written down (a finished one and a plain shell are not)
    if (local.script) tab.saved = () => (tab.state === 'off' ? null : { kind: 'run', id: local.script as string, title: tab.title });
    addLocalTab(tab);
    requestAnimationFrame(() => void term.start());
    void explorer.load();

    /** A file chosen in the local explorer opens in the built-in editor (same codec as the remote editor). */
    async function openLocalFile(path: string): Promise<void> {
      const pid = 'f:' + path;
      if (panes.has(pid)) return panes.activate(pid);
      const name = path.slice(path.lastIndexOf('/') + 1);
      const item: ScriptItem = { id: 'file:' + path, name, ext: name.includes('.') ? name.slice(name.lastIndexOf('.') + 1).toLowerCase() : '', kind: 'file', path, exists: true };
      const { ScriptPane } = await import('./localedit'); // the editor is loaded when a file is opened
      const ed = new ScriptPane(item, { onDirty: (d) => panes.setDirty(pid, d), onClose: () => void panes.close(pid) }, () => undefined);
      if (!(await ed.open())) return;
      panes.add({
        id: pid,
        title: name,
        view: ed.el,
        closable: true,
        onShow: () => ed.focus(),
        beforeClose: async () => !ed.dirty || (await confirmDialog(t('Close without saving?'), t('“{0}” has unsaved changes. They will be lost.', path), t('Close'), true)),
      });
      ed.focus();
    }

    async function createLocalFile(path: string): Promise<void> {
      const i = path.lastIndexOf('/');
      try {
        await api.lfs('touch', { parent: path.slice(0, i) || '/', name: path.slice(i + 1) });
      } catch (e) {
        return void toast(e instanceof ApiError ? e.message : String(e), e instanceof ApiError ? e.code : undefined);
      }
      await openLocalFile(path);
    }
  }

  function openTerminal(p: ShellProfile): void {
    localTerminal(p.name, iconKey('profile', p.id), { profile: p.id }, 'local-tab');
  }
  const scriptTitle = (it: ScriptItem) => getSettings().script_names[it.id] || it.name;
  function openRunTab(it: ScriptItem, copy = false): void {
    scriptCache.set(it.id, it);
    if (!copy) {
      const live = tabs.find((x) => x.runKey === it.id && x.state !== 'off');
      if (live) return activate(live.id); // running: show it
      const ended = tabs.find((x) => x.runKey === it.id);
      if (ended) dropTab(ended); // finished: the new run replaces it
    }
    localTerminal(scriptTitle(it), iconKey('script', it.id), { script: it.id }, 'run-tab', it.id);
  }
  function retitleScript(sid: string): void {
    for (const tb of tabs) {
      if (tb.runKey === sid || tb.id === 'script:' + sid) {
        const sc = scriptCache.get(sid);
        if (sc) tb.title = tb.dirty?.() ? scriptTitle(sc) + ' ●' : scriptTitle(sc);
      }
    }
    renderTabs();
  }
  const scriptCache = new Map<string, ScriptItem>();

  async function openScriptTab(it: ScriptItem): Promise<void> {
    const id = 'script:' + it.id;
    scriptCache.set(it.id, it);
    if (tabs.some((x) => x.id === id)) return activate(id);
    const tab: Tab = { id, title: scriptTitle(it), icon: 'script', iconKey: iconKey('script', it.id), closable: true, view: h('div', { class: 'session editor-tab', 'data-testid': 'script-tab' }) };
    const { ScriptPane } = await import('./localedit');
    const pane = new ScriptPane(
      it,
      {
        onDirty: (d) => {
          tab.title = d ? scriptTitle(it) + ' ●' : scriptTitle(it);
          renderTabs();
        },
        onClose: () => void closeTab(id),
      },
      () => openRunTab(it),
    );
    if (!(await pane.open())) return;
    tab.view.append(pane.el);
    tab.dirty = () => pane.dirty;
    tab.onShow = () => pane.focus();
    addLocalTab(tab);
    pane.focus();
  }

  async function openNoteTab(noteId?: string): Promise<void> {
    if (noteId && tabs.some((x) => x.id === 'note:' + noteId)) return activate('note:' + noteId);
    let tabId = noteId ? 'note:' + noteId : `note:new${++localCounter}`;
    const tab: Tab = { id: tabId, title: t('Untitled'), icon: 'note', iconKey: noteId ? iconKey('note', noteId) : undefined, closable: true, view: h('div', { class: 'session editor-tab', 'data-testid': 'note-tab' }) };
    const { NotePane } = await import('./localedit');
    const pane = new NotePane(
      noteId,
      {
        onDirty: () => undefined,
        onClose: () => void closeTab(tabId),
        onTitle: (title, nid) => {
          tab.title = title;
          if (tab.id !== 'note:' + nid) {
            tabId = 'note:' + nid;
            tab.id = tabId;
            tab.iconKey = iconKey('note', nid);
            activeId = tabId;
          }
          renderTabs();
          void sections.notes.refresh().then(() => section === 'notes' && renderHome());
        },
      },
      async () => {
        if (!pane.id) return void dropTab(tab);
        if (!(await confirmDialog(t('Delete note?'), t('“{0}” will be deleted from the vault.', tab.title), t('Delete'), true))) return;
        await api.noteDelete(pane.id);
        dropTab(tab);
        await sections.notes.refresh();
        renderHome();
      },
    );
    try {
      await pane.load();
    } catch (e) {
      toast(e instanceof ApiError ? e.message : String(e), e instanceof ApiError ? e.code : undefined);
      return;
    }
    if (noteId) tab.title = (await api.noteGet(noteId)).title;
    tab.view.append(pane.el);
    tab.dispose = () => {
      void pane.flush().finally(() => pane.dispose());
    };
    tab.onShow = () => pane.focus();
    addLocalTab(tab);
    pane.focus();
  }

  // ---------- tabs on the left (Settings: Tabs) ----------
  function applyTabsPosition(): void {
    const left = getSettings().tabs_position === 'left';
    titlebar.setVertical(left);
    sidebar.classList.toggle('with-tabs', left);
    renderOpenTabs();
    if (left && sidebar.classList.contains('hidden')) toggleSidebar();
  }
  function renderOpenTabs(): void {
    const scrolled = openTabsEl.scrollTop;
    clear(openTabsEl);
    if (getSettings().tabs_position !== 'left') return openDrag.refresh();
    openTabsEl.append(h('div', { class: 'side-head' }, h('span', {}, t('Open tabs'))));
    for (const tb of tabs) {
      openTabsEl.append(
        h(
          'div',
          { class: 'vtab' + (tb.id === activeId ? ' active' : ''), role: 'tab', tabindex: '0', title: tb.title, 'data-testid': `vtab-${tb.id}`, 'data-tab': tb.closable ? tb.id : undefined, onclick: () => activate(tb.id), oncontextmenu: (e) => (e.preventDefault(), tabMenu(tb.id, (e as MouseEvent).clientX, (e as MouseEvent).clientY)), onkeydown: (e) => (e as KeyboardEvent).key === 'Enter' && activate(tb.id) },
          tb.state ? h('span', { class: `dot ${tb.state}` }) : null,
          tb.iconKey ? iconFor(tb.iconKey, tb.icon, 14) : icon(tb.icon, 14),
          h('span', { class: 'grow vtab-title' }, tb.title),
          tb.engine ? h('span', { class: 'tab-badge', title: tb.engineTitle, 'data-testid': `vtab-badge-${tb.id}` }, engineName(tb.engine)) : null,
          tb.closable ? h('button', { class: 'icon-btn', title: t('Close tab'), 'aria-label': t('Close tab'), 'data-testid': `vtab-close-${tb.id}`, onclick: (e) => (e.stopPropagation(), void closeTab(tb.id)) }, icon('close', 12)) : null,
        ),
      );
    }
    openTabsEl.scrollTop = scrolled;
    openDrag.refresh();
  }

  // ---------- connecting ----------

  /** While a part of a tab is without its server, what is typed for that server serves all its tabs. */
  function lostParts(opts: ConnectOpts) {
    const held = new Map<string, () => void>();
    return {
      lost(part: string): void {
        if (!held.has(part)) held.set(part, holdAnswers(serverKeyOf(opts)));
      },
      back(part?: string): void {
        for (const [k, release] of held) {
          if (part && k !== part) continue;
          release();
          held.delete(k);
        }
      },
    };
  }

  async function openSession(s: ConnectOpts, info: Connected, initialDir?: string | null, restoreFiles: string[] = []): Promise<void> {
    const id = `s${++counter}`;
    const parts = lostParts(s);
    const explorer = new Explorer(info.session_id, {
      onOpenFile: (path) => void openFile(path, false),
      onNewFile: (path) => void openFile(path, true),
      onReconnect: () => reconnect(),
      onLost: () => parts.lost('files'),
    });
    const tab: Tab = { id, title: info.name, icon: 'terminal', iconKey: s.serverId ? iconKey('server', s.serverId) : undefined, closable: true, sessions: [info.session_id], state: 'busy', view: h('div', { class: 'session', 'data-testid': 'session' }) };
    if (info.sftp_engine) tab.engineTitle = `${t('Files')}: ${engineName(info.sftp_engine)} · ${t('Task Manager')}: ${engineName(info.monitor_engine ?? 'builtin')}` + (info.engine_notes?.length ? ' — ' + info.engine_notes.map((n) => t(n)).join(' ') : '');
    const over = await overridesFor(s.serverId);
    let restarted = (): void => undefined; // set below, with the monitor it concerns
    const terminal = new TerminalView(info.session_id, s.serverId, {
      onRestart: () => {
        restarted();
        // ssh may still be logging in (and asking): the answers are kept a while longer
        window.setTimeout(() => terminal.running !== null && parts.back('term'), 60_000);
      },
      onExit: (code) => code !== 0 && parts.lost('term'),
      onEngine: (e) => {
        if (tab.engine === e) return;
        tab.engine = e;
        renderTabs();
      },
      onClose: () => void closeTab(id),
      onState: (st) => {
        if (tab.state === st) return;
        tab.state = st;
        renderTabs();
      },
    }, { over, label: info.name });
    const panes = new PaneSet();
    // mini task manager under the terminal (numbers, small graphs); a click opens the detailed pane
    // one monitor per server, shared by all its tabs; a quick connection has none to share
    const target = s.serverId ? `server:${s.serverId}` : `adhoc:${id}`;
    const sessionNow = () => tab.sessions![tab.sessions!.length - 1];
    // the terminal is started again by the user: a monitor whose connection broke gets a new one with it
    restarted = () => {
      if (mon.errorCode === 'connection_lost' || mon.errorCode === 'no_session' || mon.errorCode === 'monitor_unavailable') void reconnect();
    };
    let unregister: (() => void) | null = info.sftp_error ? null : monitors.register(target, info.name, sessionNow);
    const watch = monitors.watch(target, () => activeId === id, () => (panes.active === 'monitor' ? null : barParts()));
    const mon = watch.src;
    const offOver = watchOverrides(s.serverId, (o) => {
      terminal.setOverrides(o);
      mon.setIntervalOverride(o.monitor_interval_ms);
    });
    const mcol = monitorColumn(target, () => activeId === id);
    const bar = new MonitorBar(mon, () => void openPerformance(), info.sftp_error ? t('Monitoring is unavailable: the server has no SFTP') : undefined, () => mcol.toggle());
    bar.setVisible(getSettings().monitor_enabled);
    const offSettings = onSettings((st) => bar.setVisible(st.monitor_enabled));
    tab.onShow = () => panes.activate(panes.active || 'term');
    tab.dispose = () => {
      terminal.dispose();
      offOver();
      watch.release();
      unregister?.();
      bar.dispose();
      mcol.dispose();
      offSettings();
      side.disposeAll();
      parts.back();
    };
    tab.dirty = () => panes.anyDirty();
    tab.restart = () => terminal.restart();
    tab.connect = { opts: s, initialDir };
    tab.typeLine = (line) => terminal.typeLine(line);
    tab.saved = () => (s.serverId ? { kind: 'ssh', id: s.serverId, title: tab.title, dir: explorer.currentPath, files: panes.ids().filter((i) => i.startsWith('f:')).map((i) => i.slice(2)) } : null);
    // Duplicate: a second LIVE shell next to the first one (right column), started where the source is: same folder,
    // virtualenv and foreground program (found on the server, shown to the user before it is typed into the copy).
    const side = new PaneSet(true, () => setSide(false));
    let copies = 0;
    const copyTerms = new Set<TerminalView>();
    let monitorPane: MonitorPane | null = null;
    tab.terminals = () => [terminal.id, ...[...copyTerms].map((c) => c.id)];
    tab.showProcess = (pid, start) => void openManager().then(() => monitorPane?.reveal(pid, start));
    let source: TerminalView = terminal; // the terminal that was focused last: that one is duplicated
    terminal.el.addEventListener('focusin', () => (source = terminal));
    function setSide(on: boolean): void {
      sideCol.style.display = on ? '' : 'none';
      sideSplit.style.display = on ? '' : 'none';
    }
    tab.duplicate = async () => {
      // The copy opens at once. What to type into it is found out in the background (`watchClone`) and typed when
      // known, unless the user has started typing in the copy by then.
      const src = source;
      const prefill = wantsPrefill(src) ? src.snapshot() : '';
      const hhmm = new Date().toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' });
      const note = `\r\n\x1b[2m──── ${t('copy of the terminal from {0}: below is a new shell on the same server', hhmm)} ────\x1b[0m\r\n`;
      const pid = `dup:${++copies}`;
      const copy: TerminalView = new TerminalView(
        sessionNow(),
        s.serverId,
        { onClose: () => void side.close(pid), onState: () => undefined },
        { over: await overridesFor(s.serverId), label: info.name, prefill: prefill ? prefill + note : '', testid: copies === 1 ? 'terminal-copy' : `terminal-copy-${copies}`, startup: [], env: src.envCommands },
      );
      copy.el.addEventListener('focusin', () => (source = copy));
      copyTerms.add(copy);
      const watch = watchClone(src, copy);
      side.add({
        id: pid,
        title: t('Copy {0}', hhmm),
        view: h('div', { class: 'session-term' }, copy.el),
        closable: true,
        onShow: () => {
          copy.show();
          copy.term.focus();
        },
        dispose: () => {
          if (source === copy) source = terminal;
          watch.cancel();
          copyTerms.delete(copy);
          copy.dispose();
        },
        beforeClose: () => confirmDialog(t('Close the terminal copy?'), t('The connection of this copy will be closed and the programs running in it will be interrupted.'), t('Close'), true),
      });
      setSide(true);
      requestAnimationFrame(() => void copy.start());
    };

    const exWrap = h('div', { class: 'session-ex' }, explorer.el);
    const savedW = Number(pref.get('explorer-width'));
    exWrap.style.width = `${savedW >= 240 && savedW <= 900 ? savedW : 360}px`;
    const split = h('div', { class: 'splitter', role: 'separator', 'aria-orientation': 'vertical', 'data-testid': 'ex-splitter' });
    split.addEventListener('pointerdown', (e) => {
      const x0 = e.clientX;
      const w0 = exWrap.getBoundingClientRect().width;
      split.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => (exWrap.style.width = `${Math.min(900, Math.max(240, w0 + ev.clientX - x0))}px`);
      const up = () => {
        split.removeEventListener('pointermove', move);
        split.removeEventListener('pointerup', up);
        pref.set('explorer-width', String(Math.round(exWrap.getBoundingClientRect().width)));
      };
      split.addEventListener('pointermove', move);
      split.addEventListener('pointerup', up);
    });
    panes.add({ id: 'term', title: t('Terminal'), view: h('div', { class: 'session-term', 'data-testid': 'session-term' }, h('div', { class: 'term-col' }, terminal.el, bar.el)), closable: false, onShow: () => terminal.show() });
    // right column: copies of the terminal (hidden until the first copy), with a draggable divider
    const sideCol = h('div', { class: 'side-col', 'data-testid': 'side-col' }, side.el);
    const sideSplit = h('div', { class: 'splitter', role: 'separator', 'aria-orientation': 'vertical', 'data-testid': 'side-splitter' });
    sideSplit.addEventListener('pointerdown', (e) => {
      const x0 = e.clientX;
      const w0 = sideCol.getBoundingClientRect().width;
      sideSplit.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => (sideCol.style.flex = `0 0 ${Math.max(240, w0 - (ev.clientX - x0))}px`);
      const up = () => {
        sideSplit.removeEventListener('pointermove', move);
        sideSplit.removeEventListener('pointerup', up);
      };
      sideSplit.addEventListener('pointermove', move);
      sideSplit.addEventListener('pointerup', up);
    });
    setSide(false);
    tab.view.append(exWrap, split, panes.el, sideSplit, sideCol, mcol.split, mcol.el);
    work.append(tab.view);
    tabs.push(tab);
    activate(id);

    // The terminal is an independent ssh process: an SFTP reconnect only replaces the file panel's
    // session and keeps the old one alive for the running terminal.
    let reconnecting: Promise<boolean> | null = null;
    function reconnect(): Promise<boolean> {
      return (reconnecting ??= connectAgain().finally(() => (reconnecting = null)));
    }
    async function connectAgain(): Promise<boolean> {
      const r = await connectFlow(s, { manual: true, dropped: () => !tabs.includes(tab) });
      if (!r) return false;
      if (!tabs.includes(tab)) {
        void api.disconnect(r.session_id).catch(() => undefined);
        return false;
      }
      parts.back('files');
      tab.sessions!.push(r.session_id);
      explorer.setSession(r.session_id);
      if (!r.sftp_error) {
        bar.setUnavailable(undefined);
        unregister ??= monitors.register(target, info.name, sessionNow);
        mon.start();
      }
      if (r.sftp_error) {
        explorer.showUnavailable(r.sftp_error);
        return false;
      }
      await explorer.load(explorer.currentPath || undefined);
      return true;
    }

    /** The graphs: "Performance" of the task manager. */
    async function openPerformance(): Promise<void> {
      await openManager();
      monitorPane?.performance();
    }
    async function openManager(): Promise<void> {
      if (panes.has('monitor')) return panes.activate('monitor');
      const { MonitorPane } = await import('./monpane');
      if (panes.has('monitor')) return panes.activate('monitor');
      const pane = (monitorPane = new MonitorPane(mon, {
        session: sessionNow,
        openFolder: (dir) => {
          exWrap.hidden = false;
          void explorer.load(dir);
        },
      }));
      panes.add({ id: 'monitor', title: t('Task Manager'), view: pane.el, closable: true, onShow: () => pane.shown(), dispose: () => pane.dispose() });
    }

    // ---- built-in editor: one pane per open file next to the terminal
    async function openFile(path: string, isNew: boolean): Promise<void> {
      const pid = `f:${path}`;
      if (panes.has(pid)) return panes.activate(pid);
      const { EditorPane, pickEncoding } = await import('./editor');
      const ed = new EditorPane(path, {
        session: sessionNow,
        reconnect,
        onDirty: (d) => panes.setDirty(pid, d),
        onClose: () => void panes.close(pid),
      });
      let failure: unknown = null;
      try {
        await ed.load(isNew);
      } catch (e0) {
        failure = e0;
        // not decodable as text in the detected encoding: let the user name the encoding and try again
        if (e0 instanceof ApiError && e0.code === 'encoding') {
          const enc = await pickEncoding(e0.message);
          if (enc) {
            try {
              await ed.load(isNew, enc);
              failure = null;
            } catch (e2) {
              failure = e2;
            }
          }
        }
      }
      if (failure !== null) {
        const e = failure;
        ed.dispose();
        if (e instanceof ApiError && (e.code === 'binary' || e.code === 'too_large')) {
          if (await confirmDialog(t('The file cannot be opened in the editor'), t('{0}\n\nDownload “{1}”?', e.message, path.split('/').pop()), t('Download…'))) await explorer.downloadPaths([path]);
        } else toast(e instanceof ApiError ? e.message : String(e), e instanceof ApiError ? e.code : undefined);
        return;
      }
      ed.el.addEventListener('saved', () => void explorer.load(explorer.currentPath || undefined));
      panes.add({
        id: pid,
        title: path.split('/').pop() ?? path,
        view: ed.el,
        closable: true,
        onShow: () => ed.focus(),
        dispose: () => ed.dispose(),
        beforeClose: async () => !ed.dirty || (await confirmDialog(t('Close without saving?'), t('“{0}” has unsaved changes. They will be lost.', path), t('Close'), true)),
      });
      ed.focus();
    }

    // start the terminal after the first layout so that it opens with the right size
    requestAnimationFrame(() => void terminal.start());
    if (info.sftp_error) explorer.showUnavailable(info.sftp_error);
    else {
      await explorer.load(initialDir || undefined);
      for (const p of restoreFiles) await openFile(p, false); // the files that were open at the last run
      if (restoreFiles.length) panes.activate('term');
    }
  }

  type ConnectOpts = Parameters<typeof connectFlow>[0];

  /** The SFTP manager of a server in a tab of its own: it logs in again (a saved server shares the live connection, so no
   * second password or code is asked) and owns its session; closing the tab closes only that session. */
  let sftpCounter = 0;
  async function openSftpManager(opts: ConnectOpts, initialDir?: string | null, from?: Tab, sftpOnly = false, restore?: { local?: string; files?: { side: 'L' | 'R'; path: string }[] }): Promise<void> {
    const info = await connectFlow(opts);
    if (!info) return;
    if (info.sftp_error) {
      void api.disconnect(info.session_id).catch(() => undefined);
      return void toast(info.sftp_error);
    }
    const id = `sftp${++sftpCounter}`;
    const tab: Tab = { id, title: t('SFTP · {0}', opts.label), icon: 'upload', iconKey: opts.serverId ? iconKey('server', opts.serverId) : undefined, closable: true, sessions: [info.session_id], state: 'ok', view: h('div', { class: 'session', 'data-testid': 'sftp-tab' }) };
    let sftpOver = await overridesFor(opts.serverId);
    const offSftpOver = watchOverrides(opts.serverId, (o) => (sftpOver = o));
    const parts = lostParts(opts);
    let reconnecting: Promise<string | null> | null = null;
    const connectAgain = async (): Promise<string | null> => {
      const r = await connectFlow(opts, { manual: true, dropped: () => !tabs.includes(tab) });
      if (!r || r.sftp_error) return null;
      if (!tabs.includes(tab)) {
        void api.disconnect(r.session_id).catch(() => undefined);
        return null;
      }
      parts.back();
      tab.sessions!.push(r.session_id);
      return r.session_id;
    };
    const mgr = new SftpManager({
      onLost: () => parts.lost('files'),
      overrides: () => sftpOver,
      sessionId: info.session_id,
      initialDir,
      initialLocal: restore?.local,
      openFiles: restore?.files,
      reconnect: () => (reconnecting ??= connectAgain().finally(() => (reconnecting = null))),
      closeTab: () => void closeTab(id),
      terminalFor: () => {
        // the user's own terminal of this server (an SSH tab of the same saved server)
        const ssh = opts.serverId ? tabs.find((x) => x.typeLine && x.connect?.opts.serverId === opts.serverId) : undefined;
        return ssh ? { type: (line) => ssh.typeLine!(line), show: () => activate(ssh.id) } : null;
      },
      openTerminal: (side) => {
        if (side === 'local') {
          void api.shellProfiles().then((r) => {
            const want = getSettings().startup_profile;
            const p = r.profiles.find((x) => x.id === want) ?? r.profiles[0];
            if (p) openTerminal(p);
            else toast(t('No shells were found on this computer. Add your own profile.'));
          });
          return;
        }
        if (sftpOnly) return void toast(t('This is an SFTP-only connection: it has no terminal.'));
        // the terminal of the server: the SSH tab it came from, else a new one
        const ssh = (from && tabs.includes(from) ? from : undefined) ?? tabs.find((x) => x.connect && x.connect.opts.serverId === opts.serverId && opts.serverId);
        if (ssh) return activate(ssh.id);
        void connectFlow(opts).then((r) => r && openSession(opts, r, initialDir));
      },
    });
    tab.view.append(mgr.el);
    tab.onShow = () => mgr.show();
    tab.dispose = () => (offSftpOver(), mgr.dispose(), parts.back());
    tab.dirty = () => mgr.dirty();
    tab.saved = () => {
      if (!opts.serverId) return null;
      const sn = mgr.snapshot();
      return { kind: 'sftp', id: opts.serverId, title: tab.title, dir: sn.remote, localDir: sn.local, files: sn.files };
    };
    tabs.push(tab);
    work.append(tab.view);
    activate(id);
  }

  /** The toolbar button: the manager for the active SSH tab, else for the selected server of the list. */
  async function openSftpActive(): Promise<void> {
    const tab = tabs.find((x) => x.id === activeId);
    if (tab?.connect) return openSftpManager(tab.connect.opts, tab.connect.initialDir, tab);
    const sv = servers.find((x) => x.id === selected);
    if (sv) return openSftpManager({ label: sv.name, serverId: sv.id }, sv.initial_dir, undefined, sv.kind === 'sftp');
    toast(t('Select a server in the list or open an SSH tab first.'));
  }

  async function connectServer(s: ServerView): Promise<void> {
    // a connection for files only opens the SFTP manager, never a terminal
    if (s.kind === 'sftp') return openSftpManager({ label: s.name, serverId: s.id }, s.initial_dir, undefined, true);
    const opts: ConnectOpts = { label: s.name, serverId: s.id };
    const info = await connectFlow(opts);
    if (info) await openSession(opts, info, s.initial_dir);
  }

  async function connectQuick(): Promise<void> {
    const q = parseQuick(quick.value);
    if (!q) return void toast(t('Enter the address as user@host or user@host:port.'));
    const opts: ConnectOpts = { label: `${q.username}@${q.host}`, host: q.host, port: q.port, username: q.username };
    const info = await connectFlow(opts);
    if (info) {
      quick.value = '';
      await openSession(opts, info);
    }
  }
  quick.addEventListener('keydown', (e) => e.key === 'Enter' && void connectQuick());

  // ---------- server list ----------
  const reload = async () => {
    servers = await api.listServers();
    if (selected && !servers.some((s) => s.id === selected)) selected = null;
    renderList();
    renderHome();
    statusCount.textContent = t('Sessions: {0}', servers.filter((x) => x.kind !== 'sftp').length);
  };
  /** The "+" adds what the open section lists: an SFTP connection in the SFTP section, else a session. */
  const add = async () => (await serverForm(undefined, section === 'sftp' ? 'sftp' : 'ssh')) && (await reload());
  const edit = async (s: ServerView) => (await serverForm(s)) && (await reload());
  const dup = async (s: ServerView) => {
    await api.duplicateServer(s.id);
    await reload();
  };
  const del = async (s: ServerView) => {
    if (!(await confirmDialog(t('Delete server?'), t('“{0}” and the saved password will be deleted.', s.name), t('Delete'), true))) return;
    await api.deleteServer(s.id);
    await reload();
  };
  let locking = false;
  const lock = async (silent = false) => {
    if (!silent && tabs.some((t) => t.sessions?.length) && !(await confirmDialog(t('Lock the vault?'), t('The open sessions will be closed and the programs running in them will be interrupted.'), t('Lock'), true))) return;
    await saveNow(); // what was changed a moment ago is written down too
    locking = true; // the tabs written down stay: they come back after the unlock
    for (const t of tabs) {
      t.dispose?.();
      for (const s of t.sessions ?? []) void api.disconnect(s).catch(() => undefined);
    }
    await api.lock();
    onLock();
  };

  const iconBtn = (name: string, title: string, testid: string, fn: () => void) =>
    h('button', { class: 'icon-btn', title, 'aria-label': title, 'data-testid': testid, onclick: (e) => (e.stopPropagation(), fn()) }, icon(name, 14));

  function serverRow(s: ServerView): HTMLElement {
    const files = s.kind === 'sftp';
    return h(
      'li',
      {
        class: 'srv' + (s.id === selected ? ' selected' : ''),
        role: 'option',
        tabindex: '0',
        'data-testid': files ? 'sftp-item' : 'server-item',
        'data-id': s.id,
        onclick: () => {
          selected = s.id;
          renderList();
        },
        ondblclick: () => void connectServer(s),
        onkeydown: (e) => {
          const k = (e as KeyboardEvent).key;
          if (k === 'Enter') void connectServer(s);
          if (k === 'F2') void edit(s);
          if (k === 'Delete') void del(s);
        },
      },
      h('span', { class: 'srv-ico' }, iconFor(iconKey('server', s.id), files ? 'upload' : 'terminal', 16)),
      h('div', { class: 'grow' }, h('div', { class: 'srv-name' }, s.name), h('div', { class: 'sub' }, `${s.username}@${s.host}:${s.port}${(s.key_path || s.has_key_data) ? ' ' + t('· key') : ''}`)),
      h(
        'div',
        { class: 'srv-actions' },
        iconBtn(files ? 'upload' : 'plug', files ? t('Open (Enter)') : t('Connect (Enter)'), 'connect', () => void connectServer(s)),
        iconBtn('edit', t('Edit (F2)'), 'edit', () => void edit(s)),
        iconBtn('copy', t('Duplicate'), 'dup', () => void dup(s)),
        iconBtn('image', t('Change icon…'), 'server-icon', () => void pickIcon(iconKey('server', s.id), files ? 'upload' : 'terminal').then((c) => c && (renderList(), renderHome()))),
        iconBtn('trash', t('Delete (Del)'), 'delete', () => void del(s)),
      ),
    );
  }

  function renderList(): void {
    clear(list);
    clear(sftpList);
    const q = search.value.trim().toLowerCase();
    const match = (s: ServerView) => !q || s.name.toLowerCase().includes(q) || s.host.toLowerCase().includes(q);
    const ssh = servers.filter((s) => s.kind !== 'sftp');
    const files = servers.filter((s) => s.kind === 'sftp');
    const shown = ssh.filter(match);
    if (!shown.length) list.append(h('li', { class: 'empty' }, ssh.length ? t('Nothing found.') : t('No sessions yet. Click Session on the toolbar.')));
    for (const s of shown) list.append(serverRow(s));
    if (!files.length) sftpList.append(h('li', { class: 'empty' }, t('No SFTP connections yet. Click “New SFTP connection”.')));
    for (const s of files.filter(match)) sftpList.append(serverRow(s));
    decorateRows(list, 'server', (k, n) => void sections.folders.putInFolder(k, n));
    decorateRows(sftpList, 'server', (k, n) => void sections.folders.putInFolder(k, n));
  }

  function renderHome(): void {
    clear(home);
    if (section === 'sftp') {
      home.append(
        h('div', { class: 'home-head' }, h('h1', {}, t('SFTP connections')), h('p', {}, t('Files only: no terminal is opened for these connections. The password is kept in the encrypted vault.')), h('div', { class: 'row' }, h('button', { class: 'primary', 'data-testid': 'home-add-sftp', onclick: () => void add() }, icon('plus', 14), t('New SFTP connection')))),
      );
      const files = servers.filter((x) => x.kind === 'sftp');
      if (!files.length) return void home.append(h('div', { class: 'home-empty' }, t('Your SFTP connections will appear here.')));
      const cards = h('div', { class: 'cards' });
      for (const s of files) {
        cards.append(
          h(
            'button',
            { class: 'card-srv', 'data-testid': 'sftp-card', ondblclick: () => void connectServer(s), onclick: () => ((selected = s.id), renderList()) },
            h('span', { class: 'srv-ico big' }, iconFor(iconKey('server', s.id), 'upload', 20)),
            h('span', { class: 'grow left' }, h('strong', {}, s.name), h('span', { class: 'sub' }, `${s.username}@${s.host}:${s.port}${(s.key_path || s.has_key_data) ? ' ' + t('· key') : ''}`)),
          ),
        );
      }
      home.append(cards);
      return;
    }
    if (section !== 'sessions') {
      home.append(sections[section].home());
      return;
    }
    home.append(
      h(
        'div',
        { class: 'home-head' },
        h('h1', {}, t('Welcome to d256 Shell')),
        h('p', {}, t('Portable SSH client: terminal, file explorer and editor in one window.')),
        h('div', { class: 'row' }, h('button', { class: 'primary', 'data-testid': 'home-add', onclick: () => void add() }, icon('plus', 14), t('New session'))),
      ),
      h('h2', { class: 'section' }, t('Sessions')),
    );
    const sshServers = servers.filter((x) => x.kind !== 'sftp');
    if (!sshServers.length) {
      home.append(h('div', { class: 'home-empty' }, t('Your servers will appear here. Add the first one: its password will be kept in the encrypted vault.')));
      return;
    }
    const grid = h('div', { class: 'cards' });
    for (const s of sshServers) {
      grid.append(
        h(
          'button',
          { class: 'card-srv', 'data-testid': 'home-card', ondblclick: () => void connectServer(s), onclick: () => ((selected = s.id), renderList()) },
          h('span', { class: 'srv-ico big' }, iconFor(iconKey('server', s.id), 'terminal', 20)),
          h('span', { class: 'grow left' }, h('strong', {}, s.name), h('span', { class: 'sub' }, `${s.username}@${s.host}:${s.port}${(s.key_path || s.has_key_data) ? " " + t("· key") : ""}`)),
        ),
      );
    }
    home.append(grid);
  }

  search.addEventListener('input', renderList);

  // ---------- toolbar (MobaXterm-style big buttons) ----------
  const sidebar = h('aside', { class: 'sidebar', 'data-testid': 'sidebar' });
  const tbtn = (name: string, label: string, testid: string, fn: () => void) =>
    h('button', { class: 'tool', 'data-testid': testid, onclick: fn }, icon(name, 20), h('span', {}, label));
  /** Copy of the active terminal: a new live shell that starts with the original screen and scrollback. */
  const dupActive = () => {
    const tab = tabs.find((x) => x.id === activeId);
    if (tab?.duplicate) tab.duplicate();
    else toast(t('Open an SSH tab: its terminal is duplicated.'));
  };
  const toggleSidebar = () => {
    const hidden = sidebar.classList.toggle('hidden');
    splitter.classList.toggle('hidden', hidden);
    if (activeId === 'home') pref.set('sidebar-hidden', hidden ? '1' : '0');
  };
  const toolbar = h(
    'div',
    { class: 'toolbar', role: 'toolbar' },
    tbtn('plus', t('Session'), 'add', () => void add()),
    tbtn('plug', t('Connect'), 'toolbar-connect', () => {
      const s = servers.find((x) => x.id === selected);
      if (s) void connectServer(s);
      else toast(t('Select a session in the list on the left.'));
    }),
    tbtn('sidebar', t('Panel'), 'toggle-sidebar', toggleSidebar),
    tbtn('copy', t('Duplicate'), 'duplicate-term', () => dupActive()),
    tbtn('upload', t('SFTP'), 'sftp-open', () => void openSftpActive()),
    h('div', { class: 'tool-sep' }),
    tbtn('key', t('Master password'), 'change-master', () => void changeMasterDialog()),
    tbtn('settings', t('Settings'), 'settings', () => void settingsDialog()),
    h('div', { class: 'grow' }),
    tbtn('lock', t('Lock'), 'lock', () => void lock()),
  );

  // ---------- left rail + sidebar + splitter ----------
  const railBtns = new Map<SectionName, HTMLElement>();
  const rail = h('nav', { class: 'rail', 'aria-label': t('Sections') });
  const railBtn = (name: SectionName, title: string, glyph: string) => {
    const b = h('button', { class: 'rail-btn', title, 'aria-label': title, 'data-testid': `rail-${name}`, onclick: () => (name === section ? toggleSidebar() : showSection(name)) }, icon(glyph, 20));
    railBtns.set(name, b);
    rail.append(b);
  };
  railBtn('sessions', t('Sessions'), 'server');
  railBtn('terminals', t('Terminals'), 'terminal');
  railBtn('scripts', t('Scripts'), 'script');
  railBtn('notes', t('Notes'), 'note');
  railBtn('sftp', t('SFTP'), 'upload');
  railBtn('folders', t('Folders'), 'folders');
  // something dragged over the Folders button for a moment opens the section, so that it can be dropped into a folder
  registerSpring(railBtns.get('folders') as HTMLElement, () => showSection('folders'));
  const sessionsSide = h(
    'div',
    { class: 'side-section', 'data-testid': 'section-sessions' },
    h('div', { class: 'side-head' }, h('span', {}, t('Sessions'))),
    h('div', { class: 'search' }, icon('plug', 14), quick),
    h('div', { class: 'search' }, icon('search', 14), search),
    list,
  );
  const sftpSide = h(
    'div',
    { class: 'side-section', 'data-testid': 'section-sftp' },
    h('div', { class: 'side-head' }, h('span', {}, t('SFTP'))),
    h('div', { class: 'side-tools' }, h('button', { class: 'tool-sm primary', type: 'button', 'data-testid': 'sftp-new', onclick: () => void add() }, icon('plus', 13), ' ' + t('New SFTP connection'))),
    sftpList,
  );
  const sideBody = h('div', { class: 'side-body' });
  const openTabsEl = h('div', { class: 'open-tabs', 'data-testid': 'open-tabs' });
  sidebar.append(sideBody, openTabsEl);
  const openDrag = attachTabDrag({ root: openTabsEl, axis: 'y', move: (id, to) => moveTab(id, to) });
  function showSection(name: SectionName): void {
    section = name;
    for (const [n, b] of railBtns) b.classList.toggle('active', n === name);
    clear(sideBody);
    sideBody.append(name === 'sessions' ? sessionsSide : name === 'sftp' ? sftpSide : sections[name].side);
    if (name !== 'sessions' && name !== 'sftp') void sections[name].refresh().then(renderHome);
    if (activeId !== 'home') activate('home');
    else renderHome();
    if (sidebar.classList.contains('hidden') && activeId === 'home') toggleSidebar();
  }
  const saved = Number(pref.get('sidebar-width'));
  sidebar.style.width = `${saved >= MIN_SIDEBAR && saved <= MAX_SIDEBAR ? saved : 280}px`;

  const splitter = h('div', { class: 'splitter', role: 'separator', 'aria-orientation': 'vertical', 'data-testid': 'splitter' });
  splitter.addEventListener('pointerdown', (e) => {
    const start = e.clientX;
    const w0 = sidebar.getBoundingClientRect().width;
    splitter.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      sidebar.style.width = `${Math.min(MAX_SIDEBAR, Math.max(MIN_SIDEBAR, w0 + ev.clientX - start))}px`;
    };
    const up = () => {
      splitter.removeEventListener('pointermove', move);
      splitter.removeEventListener('pointerup', up);
      pref.set('sidebar-width', String(Math.round(sidebar.getBoundingClientRect().width)));
    };
    splitter.addEventListener('pointermove', move);
    splitter.addEventListener('pointerup', up);
  });
  if (pref.get('sidebar-hidden') === '1') {
    sidebar.classList.add('hidden');
    splitter.classList.add('hidden');
  }

  // The session list is only needed on the home tab: while working in an SSH tab it is hidden to give
  // the terminal room (the toolbar button / Ctrl+Shift+B still toggles it). The saved preference applies to home.
  const setSidebar = (hidden: boolean) => {
    sidebar.classList.toggle('hidden', hidden);
    splitter.classList.toggle('hidden', hidden);
  };
  onActivate = (id) => setSidebar(getSettings().tabs_position === 'left' ? false : id === 'home' ? pref.get('sidebar-hidden') === '1' : true);
  // ---------- status bar ----------
  const status = h(
    'footer',
    { class: 'statusbar' },
    h('span', { class: 'st' }, icon('unlock', 12), t('Vault unlocked')),
    statusCount,
    statusSessions,
    statusUpdate,
    h('div', { class: 'grow' }),
    h('span', {}, t('d256 Shell {0}', __APP_VERSION__)),
  );

  screen.append(toolbar, h('div', { class: 'body' }, rail, sidebar, splitter, work), status);
  renderTabs();

  /** A tab of a server that is not connected yet: it connects when it is opened for the first time. */
  function lazyTab(rec: SavedTab, sv: ServerView): void {
    const id = `lazy${++sftpCounter}`;
    const msg = h('div', { class: 'muted', 'data-testid': 'lazy-msg' }, t('It was open when the program was closed. It connects when you open it.'));
    const btn = h('button', { class: 'primary', type: 'button', 'data-testid': 'lazy-connect', onclick: () => void wake() }, t('Connect now'));
    const tab: Tab = {
      id,
      title: rec.title,
      icon: rec.kind === 'sftp' ? 'upload' : 'terminal',
      iconKey: iconKey('server', sv.id),
      closable: true,
      state: 'off',
      view: h('div', { class: 'session lazy', 'data-testid': 'lazy-tab' }, h('div', { class: 'ph' }, h('h3', {}, t('{0} is not connected yet', rec.title)), msg, btn)),
      saved: () => rec,
    };
    let waking = false;
    const wake = async () => {
      if (waking || !tabs.includes(tab)) return;
      waking = true;
      const before = new Set(tabs);
      const opts: ConnectOpts = { label: sv.name, serverId: sv.id };
      try {
        if (rec.kind === 'sftp') {
          const files = (rec.files ?? []) as { side: 'L' | 'R'; path: string }[];
          await openSftpManager(opts, rec.dir ?? sv.initial_dir, undefined, sv.kind === 'sftp', { local: rec.localDir, files });
        } else {
          const info = await connectFlow(opts);
          if (info) await openSession(opts, info, rec.dir ?? sv.initial_dir, (rec.files ?? []) as string[]);
        }
      } finally {
        waking = false;
      }
      const made = tabs.find((x) => !before.has(x));
      if (!made) return void (msg.textContent = t('The connection was not made.')); // the placeholder stays, the button tries again
      // the real tab takes the place of the placeholder
      tabs.splice(tabs.indexOf(made), 1);
      tabs.splice(tabs.indexOf(tab), 1, made);
      tab.view.remove();
      activate(made.id);
    };
    tab.onShow = () => void wake();
    tabs.push(tab);
    work.append(tab.view);
  }

  /** At start: the tabs of the last run come back (when Settings say so). Servers are connected to lazily. */
  async function restoreTabs(): Promise<void> {
    const st = getSettings();
    if (!st.restore_tabs) {
      if (st.saved_tabs.length) void updateSettings({ saved_tabs: [] }).catch(() => undefined); // nothing is remembered any more
      return;
    }
    const list = st.saved_tabs as unknown as SavedTab[];
    if (!list.length) return;
    let wanted = '';
    const started = new Set<string>();
    const scripts = list.some((x) => x.kind === 'script' || x.kind === 'run') ? await api.scriptsList().then((r) => r.scripts).catch(() => []) : [];
    for (const rec of list) {
      if (rec.kind === 'note') {
        await openNoteTab(rec.id);
        if (rec.active) wanted = 'note:' + rec.id;
      } else if (rec.kind === 'run') {
        // only when Settings say so, only the user's own scripts that still exist, in the order of the tabs
        const it = st.restore_scripts ? scripts.find((x) => x.id === rec.id && x.exists) : undefined;
        if (!it) continue;
        const before = tabs.length;
        openRunTab(it, started.has(it.id));
        started.add(it.id);
        if (rec.active && tabs.length > before) wanted = tabs[tabs.length - 1].id;
      } else if (rec.kind === 'script') {
        const it = scripts.find((x) => x.id === rec.id);
        if (it) {
          await openScriptTab(it);
          if (rec.active) wanted = 'script:' + it.id;
        }
      } else {
        const sv = servers.find((x) => x.id === rec.id);
        if (!sv) continue;
        const before = tabs.length;
        lazyTab(rec, sv);
        if (rec.active) wanted = tabs[before].id;
      }
    }
    renderTabs();
    if (wanted) activate(wanted);
    else activate('home');
  }

  // Keyboard shortcuts. Ctrl+T / Ctrl+W / Ctrl+B are also readline/tmux keys, so while the terminal has
  // focus they go to the server; the Ctrl+Shift variants (like Windows Terminal) work everywhere.
  const onKey = (e: KeyboardEvent) => {
    if (!e.ctrlKey || e.altKey) return;
    const inTerminal = !!(document.activeElement as HTMLElement | null)?.closest('.xterm');
    const k = e.key.toLowerCase();
    if (k === 'tab') {
      e.preventDefault();
      switchTab(e.shiftKey ? -1 : 1);
      return;
    }
    if (!e.shiftKey && inTerminal) return;
    if (k === 'b') (e.preventDefault(), toggleSidebar());
    if (k === 't') (e.preventDefault(), void add());
    if (k === 'w' && activeId !== 'home') (e.preventDefault(), void closeTab(activeId));
    if (k === 'd') (e.preventDefault(), dupActive());
    if (k === 'r' && e.shiftKey) (e.preventDefault(), void restartTab(activeId));
  };
  document.addEventListener('keydown', onKey);
  // Ctrl+Shift+PageUp / PageDown move the active tab. Caught before the terminal (which would scroll a page, as it does
  // with Shift+PageUp) and before the lists that take PageUp themselves.
  const onMoveKey = (e: KeyboardEvent) => {
    if (!e.ctrlKey || !e.shiftKey || e.altKey || e.metaKey || (e.key !== 'PageUp' && e.key !== 'PageDown') || activeId === 'home') return;
    e.preventDefault();
    e.stopPropagation();
    shiftTab(activeId, e.key === 'PageUp' ? -1 : 1, true);
  };
  document.addEventListener('keydown', onMoveKey, true);
  new MutationObserver((_, obs) => {
    if (!document.body.contains(toolbar)) {
      document.removeEventListener('keydown', onKey);
      document.removeEventListener('keydown', onMoveKey, true);
      obs.disconnect();
    }
  }).observe(screen, { childList: true });

  // Closing the window with unsaved editor changes asks first.
  const anyDirty = () => tabs.some((t) => t.dirty?.());
  const beforeUnload = (e: BeforeUnloadEvent) => {
    if (anyDirty()) e.preventDefault();
  };
  window.addEventListener('beforeunload', beforeUnload);

  // Auto-lock after N idle minutes (settings; 0 = off). Never while there are unsaved editor changes.
  let lastActive = Date.now();
  const bump = () => (lastActive = Date.now());
  const activity = ['pointerdown', 'keydown', 'wheel', 'pointermove'];
  for (const ev of activity) document.addEventListener(ev, bump, true);
  const idleTimer = window.setInterval(() => {
    const m = getSettings().auto_lock_minutes;
    if (m > 0 && Date.now() - lastActive > m * 60_000 && !anyDirty()) void lock(true);
  }, 10_000);
  new MutationObserver((_, obs) => {
    if (!document.body.contains(toolbar)) {
      clearInterval(idleTimer);
      for (const ev of activity) document.removeEventListener(ev, bump, true);
      obs.disconnect();
    }
  }).observe(screen, { childList: true });
  if (inTauri) {
    void getCurrentWindow().onCloseRequested(async (ev) => {
      if (!anyDirty()) return;
      ev.preventDefault();
      if (await confirmDialog(t('Close d256 Shell?'), t('There are unsaved changes in open files. They will be lost.'), t('Close'), true)) await getCurrentWindow().destroy();
    });
  }

  showSection('sessions');
  await reload();
  await restoreTabs();
  shellReady = true;
  // the folders and the open files change without the tab list changing: look now and then
  const saveTick = window.setInterval(scheduleSave, 3000);
  new MutationObserver((_, obs) => {
    if (!document.body.contains(toolbar)) {
      clearInterval(saveTick);
      obs.disconnect();
    }
  }).observe(screen, { childList: true });
  if (getSettings().check_updates) {
    void autoCheck().then((r) => {
      if (!r) return;
      statusUpdate.style.display = '';
      statusUpdate.append(
        icon('download', 12),
        ' ' + t('Update {0} is available', r.latest) + ' ',
        h('button', { class: 'link', 'data-testid': 'update-release', onclick: () => void openRelease(r.url) }, t('Release page')),
        ...(r.file ? [h('button', { class: 'link', 'data-testid': 'update-download', title: r.file.name, onclick: () => void openRelease(r.file!.url) }, t('Download {0}', r.file.name))] : []),
        h('button', { class: 'icon-btn', title: t('Hide'), 'aria-label': t('Hide'), 'data-testid': 'update-hide', onclick: () => (dismissUpdate(r.latest), (statusUpdate.style.display = 'none')) }, icon('close', 10)),
      );
    });
  }
  // vertical tabs (Settings) and the profile that opens at start
  applyTabsPosition();
  onSettings(() => applyTabsPosition());
  // Another copy of the program may have changed settings.json / the vault: pick that up when the window is focused.
  let syncing = false;
  let lastSync = 0;
  const syncExternal = async () => {
    if (syncing || Date.now() - lastSync < 1500) return;
    syncing = true;
    try {
      const r = await api.syncExternal();
      if (r.settings) await reloadSettings();
      if (r.vault) {
        await reload();
        await Promise.all([sections.notes.refresh(), sections.scripts.refresh(), sections.folders.refresh(), sections.terminals.refresh()]);
        renderHome();
      }
    } catch {
      /* locked or a transient error: the next focus tries again */
    } finally {
      lastSync = Date.now();
      syncing = false;
    }
  };
  window.addEventListener('focus', () => void syncExternal());
  window.addEventListener('d256-servers', () => void reload().then(() => (void sections.folders.refresh(), renderHome())));
  document.addEventListener('visibilitychange', () => document.visibilityState === 'visible' && void syncExternal());
  (window as unknown as { __syncExternal?: () => Promise<void> }).__syncExternal = () => ((lastSync = 0), syncExternal());
  const startup = getSettings().startup_profile;
  if (startup && startup !== 'home') {
    try {
      const p = (await api.shellProfiles()).profiles.find((x) => x.id === startup);
      if (p) openTerminal(p);
    } catch {
      /* the profile is gone: stay on the home tab */
    }
  }
}
