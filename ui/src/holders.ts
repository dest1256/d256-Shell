// "Who uses it": the processes that hold a file or anything inside a folder, and what can be done about it. Opened from
// the menu of a file panel, or from the message of a delete, rename or overwrite that did not work.
import { offButton } from './commandsoff';
import { api, ApiError, Holder, HoldersFound } from './api';
import { clear, h, modal, toast } from './dom';
import { t } from './i18n';
import { actOnProcesses, askProcess } from './taskask';

/** What the window needs from the tabs of the program. */
export interface WhoHost {
  /** The tab that owns a terminal. */
  tabOfTerm(term: string): { title: string; close: () => void } | null;
  /** Shows the process in the task manager; null: there is no tab to show it in. */
  showProcess(session: string | null, pid: number, start: string): (() => void) | null;
}

let host: WhoHost | null = null;
export const setWhoHost = (h: WhoHost): void => void (host = h);

export interface WhoOptions {
  /** Null: this computer. */
  session: string | null;
  paths: string[];
  /** What the system said when the operation did not work. */
  failed?: string;
  /** Do the operation again. */
  retry?: () => void;
}

/** A message of a failed delete, rename or overwrite that looking for the holder may explain. */
export function mayBeBusy(message: string): boolean {
  return !/no such file|already exists|invalid name|home folder|into itself|connection/i.test(message);
}

const toastAction = () => t('Who uses it');

/** The message of a failed operation, with the button. */
export function toastBusy(message: string, detail: string | undefined, o: WhoOptions): void {
  if (!mayBeBusy(message)) return toast(message, detail);
  toast(message, detail, { label: toastAction(), run: () => void openWhoUses({ ...o, failed: o.failed ?? message }) });
}

const how = (kind: Holder['how'][number]['kind']) => ({ open: t('open'), cwd: t('working folder'), run: t('running from here'), map: t('loaded or mapped') })[kind];

function reasonText(r: NonNullable<HoldersFound['reason']>): string {
  switch (r.code) {
    case 'readonly':
      return t('The file system is mounted read-only: {0}', r.path);
    case 'mount':
      return t('A mount point, it has to be unmounted first: {0}', r.path);
    case 'immutable':
      return t('The attribute “immutable” is set (chattr +i): {0}', r.path);
    case 'append':
      return t('The attribute “append only” is set (chattr +a): {0}', r.path);
    case 'permission':
      return t('No right to change the folder {0}.', r.path);
    default:
      return t('In {0} only the owner of a file may remove or rename it.', r.path);
  }
}

export function openWhoUses(o: WhoOptions): Promise<unknown> {
  const names = o.paths.map((p) => p.split(/[\\/]/).filter(Boolean).pop() ?? p);
  const title = o.paths.length === 1 ? t('Who uses “{0}”', names[0]) : t('Who uses {0} objects', o.paths.length);
  return modal((close) => {
    const list = h('div', { class: 'wh-list', 'data-testid': 'who-list' });
    const notes = h('div', { 'data-testid': 'who-notes' });
    let token = '';
    let gone = false;

    const cancel = () => token && void api.holdersCancel(token).catch(() => undefined);
    const leave = () => {
      gone = true;
      cancel();
      close(null);
    };

    const search = async (): Promise<void> => {
      const mine = (token = Math.random().toString(36).slice(2));
      clear(notes);
      clear(list);
      list.append(h('div', { class: 'wh-wait' }, h('span', { class: 'spinner' }), h('span', {}, t('Searching…')), h('button', { type: 'button', 'data-testid': 'who-cancel', onclick: cancel }, t('Cancel'))));
      let found: HoldersFound;
      try {
        found = await api.holdersFind(o.session, o.paths, mine);
      } catch (e) {
        if (mine !== token || gone) return;
        clear(list);
        list.append(h('p', { class: 'tk-warn' }, e instanceof ApiError ? e.message : String(e)));
        return;
      }
      if (mine === token && !gone) show(found);
    };

    const show = (f: HoldersFound) => {
      clear(list);
      clear(notes);
      const note = (text: string, cls = 'muted') => notes.append(h('p', { class: cls }, text));
      // why it was refused matters only when something was refused
      if (o.failed && f.reason) note(reasonText(f.reason), 'tk-warn');
      if (f.cancelled) note(t('The search was cancelled.'));
      else if (!f.holders.length) note(f.incomplete ? t('No process that uses it was found.') : t('Nothing uses it.'));
      if (f.holders.length) list.append(table(f));
      if (f.timed_out) note(t('The search was stopped after its time limit: the list may be incomplete.'));
      if (f.incomplete) note(f.os === 'windows' ? t('Without administrator rights processes of the system and of other users may be missing.') : t('Without root only your processes are seen: the list may be incomplete.'));
      if (f.commands_off) {
        note(t('Running commands on this server is turned off.'));
        notes.append(offButton(() => o.session));
      }
      if (f.remote) note(t('This is a network drive: the file may also be held on another computer.'));
    };

    const table = (f: HoldersFound) => {
      const head = h('tr', {}, h('th', {}, t('Process')), h('th', {}, 'PID'), h('th', {}, t('User')), h('th', {}, t('What and how')), h('th', {}));
      const rows = f.holders.map((p) => {
        const tab = p.term ? host?.tabOfTerm(p.term) : null;
        const own = p.own === 'tab' ? t('d256 Shell: tab “{0}”', tab?.title ?? '?') : p.own === 'session' ? t('d256 Shell: file operations of this connection') : p.own === 'app' ? t('d256 Shell itself') : '';
        const what = h('td', { class: 'wh-how' }, ...p.how.map((w) => h('div', { title: w.path }, h('b', {}, how(w.kind)), ' ', w.path)), p.more ? h('div', { class: 'muted' }, t('and {0} more', p.more)) : null);
        const actions = h('td', { class: 'wh-act' });
        const button = (testid: string, label: string, run: () => void, off = false) => actions.append(h('button', { type: 'button', 'data-testid': testid, disabled: off, onclick: run }, label));
        const reveal = host?.showProcess(o.session, p.pid, p.start);
        if (reveal) button('who-show', t('Show'), () => (leave(), reveal()));
        if (p.own === 'tab' && tab) button('who-close-tab', t('Close the tab'), () => (tab.close(), setTimeout(() => void search(), 1000)));
        else if (!p.own && !f.commands_off) {
          button('who-close-app', t('Close the program'), () => void end(f, p, false), f.os === 'windows' && !p.window);
          button('who-end', t('End by force'), () => void end(f, p, true));
        }
        return h('tr', { 'data-testid': 'who-row' }, h('td', {}, p.name, own ? h('div', { class: 'wh-own', 'data-testid': 'who-own' }, own) : null), h('td', {}, String(p.pid)), h('td', {}, p.user || '—'), what, actions);
      });
      return h('table', { class: 'wh-table' }, h('thead', {}, head), h('tbody', {}, ...rows));
    };

    const end = async (f: HoldersFound, p: Holder, force: boolean): Promise<void> => {
      const windows = f.os === 'windows';
      const ok = force
        ? await askProcess(t('End “{0}” by force?', p.name), t('Unsaved data of this program will be lost.'), t('End by force'), [p])
        : await askProcess(t('Close “{0}”?', p.name), windows ? t('The program is asked to close, as by its cross; it may ask to save first.') : t('The program is asked to end (SIGTERM).'), t('Close the program'), [p]);
      if (!ok) return;
      const [action, value] = !force ? ['close', ''] : windows ? ['end', ''] : ['signal', 'KILL'];
      // a program that was asked to close takes a moment
      await actOnProcesses({ session: o.session, windows, done: () => setTimeout(() => !gone && void search(), 1000) }, action, value, [p]);
    };

    void search();
    const box = h(
      'div',
      { role: 'dialog', class: 'wh', 'data-testid': 'who' },
      h('h3', {}, title),
      h('p', { class: 'wh-path', title: o.paths.join('\n') }, o.paths.slice(0, 3).join('\n') + (o.paths.length > 3 ? t('\n… plus {0}', o.paths.length - 3) : '')),
      o.failed ? h('p', { class: 'tk-warn', 'data-testid': 'who-failed' }, t('The operation failed: {0}', o.failed)) : null,
      list,
      notes,
      h(
        'div',
        { class: 'row end' },
        h('button', { type: 'button', 'data-testid': 'who-again', onclick: () => void search() }, t('Search again')),
        o.retry ? h('button', { type: 'button', 'data-testid': 'who-retry', onclick: () => (leave(), o.retry!()) }, t('Try again')) : null,
        h('button', { type: 'button', class: 'primary', 'data-testid': 'who-done', onclick: leave }, t('Close')),
      ),
    );
    box.addEventListener('keydown', (e) => e.key === 'Escape' && cancel());
    return box;
  });
}
