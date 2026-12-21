// Folders: one tree that holds anything the user keeps (servers, SFTP connections, terminals, scripts, notes).
// Only the structure is stored (encrypted in the vault); the items stay in their own sections.
// Items are put into a folder by dragging them (pointer events: the HTML5 drag does not work while Tauri's file drop is on)
// or with the folder button of an item.
import { api, ApiError, FolderRec, FoldersData, NoteItem, ScriptItem, ServerView, ShellProfile } from './api';
import { clear, confirmDialog, h, modal, promptDialog, toast } from './dom';
import { t } from './i18n';
import { iconFor, iconKey } from './iconkit';
import { icon } from './icons';
import type { Section } from './sections';
import { folderSettingsDialog, overridesChanged } from './layers';
import { getSettings } from './settings';
import { errText, pref } from './util';

export type ItemKind = 'server' | 'profile' | 'script' | 'note';
export const itemKey = (kind: ItemKind, id: string): string => `${kind}:${id}`;

// ------------------------------------------------------------------ dragging

let dropHandler: ((key: string, folder: string | null) => void) | null = null;
/** Elements that open a section when something is dragged over them for a moment (the "Folders" button of the rail). */
const springs = new Map<HTMLElement, () => void>();
export const registerSpring = (el: HTMLElement, open: () => void): void => void springs.set(el, open);

/**
 * Make `el` draggable into a folder: the drop target is any element with `data-drop-folder="<folder id>"`
 * (an empty value = out of any folder). `key` is `kind:id` or `folder:<id>`.
 */
export function attachItemDrag(el: HTMLElement, key: string, label: string): void {
  el.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('button, input, a')) return;
    const x0 = e.clientX;
    const y0 = e.clientY;
    let ghost: HTMLElement | null = null;
    let target: HTMLElement | null = null;
    let spring: HTMLElement | null = null;
    let timer = 0;
    const clearTarget = () => target?.classList.remove('drop-target');
    const move = (ev: PointerEvent) => {
      if (!ghost) {
        if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < 6) return;
        ghost = h('div', { class: 'drag-ghost', 'data-testid': 'item-ghost' }, label);
        document.body.append(ghost);
      }
      ghost.style.left = `${ev.clientX + 12}px`;
      ghost.style.top = `${ev.clientY + 12}px`;
      const under = document.elementFromPoint(ev.clientX, ev.clientY);
      clearTarget();
      target = (under?.closest('[data-drop-folder]') as HTMLElement | null) ?? null;
      if (target && target.dataset.dropFolder === key.slice(7) && key.startsWith('folder:')) target = null; // not into itself
      target?.classList.add('drop-target');
      const sp = [...springs.keys()].find((k) => under && k.contains(under)) ?? null;
      if (sp !== spring) {
        window.clearTimeout(timer);
        spring = sp;
        if (sp) timer = window.setTimeout(() => springs.get(sp)?.(), 450);
      }
    };
    const cleanup = () => {
      document.removeEventListener('pointermove', move);
      document.removeEventListener('pointerup', up);
      document.removeEventListener('pointercancel', cancel);
      window.clearTimeout(timer);
      clearTarget();
      ghost?.remove();
    };
    const cancel = () => cleanup();
    const up = () => {
      const dragged = !!ghost;
      const dest = target ? (target.dataset.dropFolder ?? '') : null;
      cleanup();
      if (!dragged) return;
      // the click that ends a drag must not open or select anything
      const stop = (ev: Event) => ev.stopPropagation();
      el.addEventListener('click', stop, { capture: true, once: true });
      setTimeout(() => el.removeEventListener('click', stop, true), 0);
      if (dest !== null) dropHandler?.(key, dest === '' ? null : dest);
    };
    document.addEventListener('pointermove', move);
    document.addEventListener('pointerup', up);
    document.addEventListener('pointercancel', cancel);
  });
}

/** Rows of a list (`li.srv[data-id]`) become draggable into a folder and get the folder button. */
export function decorateRows(list: HTMLElement, kind: ItemKind, put: (key: string, name: string) => void): void {
  for (const li of list.querySelectorAll<HTMLElement>('li.srv[data-id]')) {
    const key = itemKey(kind, li.dataset.id ?? '');
    const name = li.querySelector('.srv-name')?.textContent ?? '';
    attachItemDrag(li, key, name);
    const btn = h('button', { class: 'icon-btn', type: 'button', title: t('Put in a folder…'), 'aria-label': t('Put in a folder…'), 'data-testid': 'in-folder', onclick: (e) => (e.stopPropagation(), put(key, name)) }, icon('folders', 14));
    li.querySelector('.srv-actions')?.prepend(btn);
  }
}

// ------------------------------------------------------------------ the section

export interface FoldersCtx {
  connectServer: (s: ServerView) => void;
  openTerminal: (p: ShellProfile) => void;
  runScript: (s: ScriptItem) => void;
  openNote: (id: string) => void;
  refreshHome: () => void;
}

export interface FoldersSection extends Section {
  /** Ask for a folder and put the item into it (the folder button of an item in the other sections). */
  putInFolder: (key: string, name: string) => Promise<void>;
}

const fail = (e: unknown) => toast(errText(e), e instanceof ApiError ? e.code : undefined);

export function createFolders(ctx: FoldersCtx): FoldersSection {
  let data: FoldersData = { folders: [], placement: {} };
  let servers: ServerView[] = [];
  let profiles: ShellProfile[] = [];
  let scripts: ScriptItem[] = [];
  let notes: NoteItem[] = [];
  let selected = '';
  const open = new Set<string>(JSON.parse(pref.get('folders-open') || '[]') as string[]);
  const saveOpen = () => pref.set('folders-open', JSON.stringify([...open]));
  const tree = h('div', { class: 'ftree', 'data-testid': 'folder-tree', 'data-drop-folder': '' });

  const kids = (parent: string | null) => data.folders.filter((f) => (f.parent ?? null) === parent).sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }));
  const scriptName = (s: ScriptItem) => getSettings().script_names[s.id] || s.name;

  /** What an item of a folder is: the icon, the name, a second line and what a double click does; null = it is gone. */
  function resolve(key: string): { ico: Element; name: string; sub: string; open: () => void } | null {
    const [kind, ...rest] = key.split(':');
    const id = rest.join(':');
    if (kind === 'server') {
      const s = servers.find((x) => x.id === id);
      if (!s) return null;
      const files = s.kind === 'sftp';
      return { ico: iconFor(iconKey('server', s.id), files ? 'upload' : 'terminal', 16), name: s.name, sub: `${files ? 'SFTP · ' : ''}${s.username}@${s.host}:${s.port}`, open: () => ctx.connectServer(s) };
    }
    if (kind === 'profile') {
      const p = profiles.find((x) => x.id === id);
      return p ? { ico: iconFor(iconKey('profile', p.id), p.custom ? 'box' : 'terminal', 16), name: p.name, sub: t('Terminal'), open: () => ctx.openTerminal(p) } : null;
    }
    if (kind === 'script') {
      const s = scripts.find((x) => x.id === id);
      return s ? { ico: iconFor(iconKey('script', s.id), 'script', 16), name: scriptName(s), sub: t('Script'), open: () => (s.exists ? ctx.runScript(s) : toast(t('The file was not found: {0}', s.path))) } : null;
    }
    if (kind === 'note') {
      const n = notes.find((x) => x.id === id);
      return n ? { ico: iconFor(iconKey('note', n.id), 'note', 16), name: n.title, sub: t('Note'), open: () => ctx.openNote(n.id) } : null;
    }
    return null;
  }

  const itemsIn = (folder: string) =>
    Object.entries(data.placement)
      .filter(([, f]) => f === folder)
      .map(([key]) => ({ key, r: resolve(key) }))
      .filter((x): x is { key: string; r: NonNullable<ReturnType<typeof resolve>> } => !!x.r)
      .sort((a, b) => a.key.split(':')[0].localeCompare(b.key.split(':')[0]) || a.r.name.localeCompare(b.r.name, undefined, { numeric: true, sensitivity: 'base' }));

  const count = (f: FolderRec): number => itemsIn(f.id).length + kids(f.id).reduce((n, k) => n + count(k), 0);

  const iconBtn = (name: string, title: string, testid: string, fn: () => void) =>
    h('button', { class: 'icon-btn', title, 'aria-label': title, 'data-testid': testid, type: 'button', onclick: (e) => (e.stopPropagation(), fn()) }, icon(name, 14));

  // ---- actions
  async function reloadData(): Promise<void> {
    try {
      data = await api.foldersGet();
    } catch (e) {
      if (!(e instanceof ApiError && e.code === 'locked')) fail(e);
    }
  }
  const redraw = () => {
    render();
    ctx.refreshHome();
  };
  async function create(parent: string | null): Promise<void> {
    const name = await promptDialog(parent ? t('New subfolder') : t('New folder'), t('Folder name'), '', t('Create'));
    if (!name?.trim()) return;
    try {
      const r = await api.folderSave({ name: name.trim(), parent });
      if (parent) open.add(parent);
      saveOpen();
      selected = r.id;
      await reloadData();
      redraw();
    } catch (e) {
      fail(e);
    }
  }
  async function rename(f: FolderRec): Promise<void> {
    const name = await promptDialog(t('Rename'), t('Folder name'), f.name, 'OK');
    if (!name?.trim() || name.trim() === f.name) return;
    try {
      await api.folderSave({ id: f.id, name: name.trim() });
      await reloadData();
      redraw();
    } catch (e) {
      fail(e);
    }
  }
  async function remove(f: FolderRec): Promise<void> {
    if (!(await confirmDialog(t('Delete folder?'), t('“{0}” will be deleted. What is inside stays: it moves up one level, nothing else is deleted.', f.name), t('Delete'), true))) return;
    try {
      await api.folderDelete(f.id);
      overridesChanged();
      open.delete(f.id);
      saveOpen();
      if (selected === f.id) selected = '';
      await reloadData();
      redraw();
    } catch (e) {
      fail(e);
    }
  }
  async function place(keys: string[], folder: string | null): Promise<void> {
    try {
      if (keys.length === 1 && keys[0].startsWith('folder:')) await api.folderMove(keys[0].slice(7), folder);
      else await api.folderPlace(keys, folder);
      overridesChanged();
      if (folder) {
        open.add(folder);
        saveOpen();
      }
      await reloadData();
      redraw();
    } catch (e) {
      fail(e);
    }
  }
  dropHandler = (key, folder) => void place([key], folder);

  /** A folder to choose from: the list of all folders, "no folder", and "New folder…". Resolves with the id, null (none) or undefined (cancelled). */
  function pickFolder(current: string | null): Promise<string | null | undefined> {
    return modal<{ v: string | null }>((close) => {
      const select = h('select', { 'data-testid': 'folder-pick' }) as HTMLSelectElement;
      const fill = (want: string | null) => {
        clear(select);
        select.append(h('option', { value: '' }, '— ' + t('no folder') + ' —'));
        const walk = (parent: string | null, depth: number) => {
          for (const f of kids(parent)) {
            select.append(h('option', { value: f.id }, '  '.repeat(depth) + f.name));
            walk(f.id, depth + 1);
          }
        };
        walk(null, 0);
        select.value = want ?? '';
      };
      fill(current);
      const add = h('button', { type: 'button', class: 'btn', 'data-testid': 'folder-pick-new', onclick: async () => {
        const name = await promptDialog(t('New folder'), t('Folder name'), '', t('Create'));
        if (!name?.trim()) return;
        try {
          const r = await api.folderSave({ name: name.trim(), parent: select.value || null });
          await reloadData();
          fill(r.id);
        } catch (e) {
          fail(e);
        }
      } }, t('New folder…'));
      return h(
        'form',
        { role: 'dialog', 'data-testid': 'folder-pick-dialog', onsubmit: (e) => (e.preventDefault(), close({ v: select.value || null })) },
        h('h3', {}, t('Put in a folder')),
        h('label', {}, t('Folder'), h('div', { class: 'row' }, select, add)),
        h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'folder-pick-cancel' }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'folder-pick-ok' }, t('OK'))),
      );
    }).then((r) => (r ? r.v : undefined));
  }

  async function putInFolder(key: string, _name: string): Promise<void> {
    await reloadData();
    const v = await pickFolder(data.placement[key] ?? null);
    if (v === undefined) return;
    await place([key], v);
  }

  // ---- drawing
  function folderRow(f: FolderRec, depth: number): HTMLElement {
    const isOpen = open.has(f.id);
    const toggle = () => {
      if (open.has(f.id)) open.delete(f.id);
      else open.add(f.id);
      saveOpen();
      redraw();
    };
    const row = h(
      'div',
      {
        class: 'srv frow folder-row' + (selected === f.id ? ' selected' : ''),
        role: 'treeitem',
        'aria-expanded': String(isOpen),
        tabindex: '0',
        'data-testid': 'folder-row',
        'data-id': f.id,
        'data-name': f.name,
        'data-drop-folder': f.id,
        style: `padding-left:${8 + depth * 16}px`,
        onclick: () => {
          selected = f.id;
          render();
        },
        ondblclick: toggle,
        onkeydown: (e) => {
          const k = (e as KeyboardEvent).key;
          if (k === 'Enter') toggle();
          if (k === 'F2') void rename(f);
          if (k === 'Delete') void remove(f);
        },
      },
      h('button', { type: 'button', class: 'caret', 'aria-label': isOpen ? t('Collapse') : t('Expand'), 'data-testid': 'folder-caret', onclick: (e) => (e.stopPropagation(), toggle()) }, isOpen ? '▾' : '▸'),
      h('span', { class: 'srv-ico' }, icon('folder', 16)),
      h('div', { class: 'grow' }, h('div', { class: 'srv-name' }, f.name), h('div', { class: 'sub' }, t('Items: {0}', count(f)))),
      h('div', { class: 'srv-actions' }, iconBtn('plus', t('New subfolder'), 'folder-new-sub', () => void create(f.id)), iconBtn('rename', t('Rename (F2)'), 'folder-rename', () => void rename(f)), iconBtn('settings', t('Folder settings'), 'folder-settings', () => void folderSettingsDialog(f.id, f.name)), iconBtn('trash', t('Delete (Del)'), 'folder-delete', () => void remove(f))),
    );
    attachItemDrag(row, `folder:${f.id}`, f.name);
    return row;
  }

  function itemRow(key: string, r: NonNullable<ReturnType<typeof resolve>>, folder: string, depth: number): HTMLElement {
    const row = h(
      'div',
      {
        class: 'srv frow item-row',
        role: 'treeitem',
        tabindex: '0',
        'data-testid': 'folder-item',
        'data-key': key,
        'data-name': r.name,
        'data-drop-folder': folder,
        style: `padding-left:${8 + depth * 16 + 18}px`,
        onclick: (e) => {
          const el = e.currentTarget as HTMLElement;
          tree.querySelectorAll('.selected').forEach((x) => x.classList.remove('selected'));
          el.classList.add('selected');
        },
        ondblclick: r.open,
        onkeydown: (e) => (e as KeyboardEvent).key === 'Enter' && r.open(),
      },
      h('span', { class: 'srv-ico' }, r.ico),
      h('div', { class: 'grow' }, h('div', { class: 'srv-name' }, r.name), h('div', { class: 'sub' }, r.sub)),
      h('div', { class: 'srv-actions' }, iconBtn('close', t('Take out of the folder'), 'folder-item-out', () => void place([key], null))),
    );
    attachItemDrag(row, key, r.name);
    return row;
  }

  function fill(into: HTMLElement): void {
    clear(into);
    if (!data.folders.length) {
      into.append(h('div', { class: 'empty', 'data-testid': 'folders-empty' }, t('No folders yet. Create one, then drag servers, scripts, terminals and notes into it, or use the folder button of an item.')));
      return;
    }
    const walk = (parent: string | null, depth: number) => {
      for (const f of kids(parent)) {
        into.append(folderRow(f, depth));
        if (!open.has(f.id)) continue;
        walk(f.id, depth + 1);
        for (const it of itemsIn(f.id)) into.append(itemRow(it.key, it.r, f.id, depth + 1));
      }
    };
    walk(null, 0);
  }

  function render(): void {
    fill(tree);
  }

  async function refresh(): Promise<void> {
    const [d, s, p, sc, n] = await Promise.all([
      api.foldersGet().catch(() => null),
      api.listServers().catch(() => []),
      api.shellProfiles().then((r) => r.profiles).catch(() => []),
      api.scriptsList().then((r) => r.scripts).catch(() => []),
      api.noteList().then((r) => r.notes).catch(() => []),
    ]);
    if (d) data = d;
    servers = s;
    profiles = p;
    scripts = sc;
    notes = n;
    render();
  }

  const side = h(
    'div',
    { class: 'side-section', 'data-testid': 'section-folders' },
    h('div', { class: 'side-head' }, h('span', {}, t('Folders'))),
    h('div', { class: 'side-tools' }, h('button', { class: 'tool-sm primary', 'data-testid': 'folder-new', type: 'button', onclick: () => void create(null) }, icon('plus', 13), ' ' + t('New folder'))),
    tree,
  );
  const home = () => {
    return h(
      'div',
      { 'data-testid': 'home-folders' },
      h('div', { class: 'home-head' }, h('h1', {}, t('Folders')), h('p', {}, t('Folders hold anything: servers, SFTP connections, terminals, scripts and notes together. Drag an item onto a folder, or use the folder button of an item. Double-click an item to open it.')), h('div', { class: 'row' }, h('button', { class: 'primary', 'data-testid': 'home-folder-new', onclick: () => void create(null) }, icon('plus', 14), t('New folder')))),
    );
  };
  return { side, home, refresh, putInFolder };
}
