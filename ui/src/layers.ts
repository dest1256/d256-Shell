// Settings of folders and hosts (stage C): the panel with the overrides ("inherited from …", reset), the search over all
// settings, and the export / import of settings with a preview. Everything is drawn from the table of the core
// (`api.settingsRegistry()`): a new key needs no new screen code.
import { api, ImportPreviewView, LayerItem, SettingDef, SettingSource, Settings } from './api';
import { clear, confirmDialog, h, modal, toast } from './dom';
import { isMobile, PC_ONLY_SETTINGS } from './platform';
import { t, tm } from './i18n';
import { confirmCommandsOff } from './commandsoff';
import { native } from './native';
import { SCHEMES } from './schemes';
import { reloadSettings, updateSettings } from './settings';
import { errText } from './util';

let defsCache: Promise<SettingDef[]> | null = null;
/** The table of settings (read once). */
export const settingDefs = (): Promise<SettingDef[]> => (defsCache ??= api.settingsRegistry());

// ------------------------------------------------------------------------------------------------ overrides of a server

const cache = new Map<string, Promise<Partial<Settings>>>();
const watchers = new Set<() => void>();

/** What the folders of a server and the server itself override (nothing for a quick connection). */
export function overridesFor(serverId?: string): Promise<Partial<Settings>> {
  if (!serverId) return Promise.resolve({});
  let p = cache.get(serverId);
  if (!p) {
    p = api.settingsFor(serverId).then((r) => r.overrides).catch(() => ({}));
    cache.set(serverId, p);
  }
  return p;
}

/** An override (or a folder placement) changed: open terminals and monitors read the values again. */
export function overridesChanged(): void {
  cache.clear();
  watchers.forEach((f) => f());
}

/** Call `cb` with the current overrides of the server now and after each change. Returns the function that stops it. */
export function watchOverrides(serverId: string | undefined, cb: (o: Partial<Settings>) => void): () => void {
  let alive = true;
  const run = () => void overridesFor(serverId).then((o) => alive && cb(o));
  watchers.add(run);
  return () => {
    alive = false;
    watchers.delete(run);
  };
}

// ------------------------------------------------------------------------------------------------ one setting

const ENUM_TEXT: Record<string, string> = { bar: 'Bar', block: 'Block', underline: 'Underline', auto: 'Automatic', openssh: 'System OpenSSH', builtin: 'Built-in' };

/** Name of a terminal engine for the badge of a tab. */
export const engineName = (e: 'openssh' | 'builtin'): string => (e === 'builtin' ? t('Built-in') : t('OpenSSH'));

/** Words for the values of enumerations (the others are shown as they are). */
const enumText = (v: string): string => (ENUM_TEXT[v] ? t(ENUM_TEXT[v]) : v);

/** Is this key one the generic screens can edit? (Lists and maps have their own screens.) */
export const editable = (d: SettingDef): boolean => d.visible && !(isMobile && PC_ONLY_SETTINGS.has(d.key)) && ['bool', 'int', 'enum', 'str'].includes(d.kind.type);

const sectionText = (s: string): string => tm(s);

/** The input for the value of `d`; `onChange` gets the new value when the user finished editing. */
function control(d: SettingDef, value: unknown, onChange: (v: unknown) => void): HTMLElement {
  const id = `ov-in-${d.key}`;
  if (d.kind.type === 'bool') {
    const c = h('input', { type: 'checkbox', 'data-testid': id }) as HTMLInputElement;
    c.checked = value === true;
    c.addEventListener('change', async () => {
      if (d.key === 'server_commands' && !c.checked) {
        c.checked = true;
        if (!(await confirmCommandsOff())) return;
        c.checked = false;
      }
      onChange(c.checked);
    });
    return c;
  }
  if (d.widget === 'scheme_cards') {
    const s = h('select', { 'data-testid': id }) as HTMLSelectElement;
    for (const sc of SCHEMES) s.append(h('option', { value: sc.id, selected: sc.id === value }, sc.name));
    s.addEventListener('change', () => onChange(s.value));
    return s;
  }
  if (d.kind.type === 'enum') {
    const s = h('select', { 'data-testid': id }) as HTMLSelectElement;
    for (const v of d.kind.values) s.append(h('option', { value: v, selected: v === value }, enumText(v)));
    s.addEventListener('change', () => onChange(s.value));
    return s;
  }
  if (d.kind.type === 'int') {
    const i = h('input', { type: 'number', value: String(value ?? ''), min: String(d.kind.min), max: String(d.kind.max), 'data-testid': id }) as HTMLInputElement;
    i.addEventListener('change', () => i.value !== '' && onChange(Number(i.value)));
    return i;
  }
  const i = h('input', { type: 'text', value: String(value ?? ''), spellcheck: 'false', 'data-testid': id }) as HTMLInputElement;
  i.addEventListener('change', () => onChange(i.value));
  return i;
}

/** "Inherited from folder “Production”" and the like. */
function sourceText(own: boolean, s: SettingSource | undefined): string {
  if (own) return t('Set here');
  switch (s?.type) {
    case 'folder':
      return t('Inherited from the folder “{0}”', s.name ?? '');
    case 'host':
      return t('Inherited from the server “{0}”', s.name ?? '');
    case 'global':
      return t('Inherited from the general settings');
    default:
      return t('Inherited: the default value');
  }
}

interface RowOpts {
  own: boolean;
  source?: SettingSource;
  /** Texts such as "applies to new sessions". */
  onSet: (v: unknown) => void;
  onReset: () => void;
  /** Label of the reset button. */
  resetLabel: string;
}

function row(d: SettingDef, value: unknown, o: RowOpts): HTMLElement {
  const note = d.apply === 'new_sessions' ? t('Applies to new connections.') : d.apply === 'restart' ? t('Applies after the program is restarted.') : '';
  return h(
    'div',
    { class: 'ov-row' + (o.own ? ' own' : ''), 'data-testid': `ov-${d.key}`, 'data-own': String(o.own) },
    h('label', { class: 'ov-main' }, h('span', { class: 'ov-label' }, tm(d.label)), control(d, value, o.onSet)),
    h(
      'div',
      { class: 'ov-meta' },
      h('small', { class: 'muted', 'data-testid': `ov-src-${d.key}` }, sourceText(o.own, o.source)),
      d.hint ? h('small', { class: 'muted' }, tm(d.hint)) : null,
      note ? h('small', { class: 'muted' }, note) : null,
    ),
    o.own ? h('button', { type: 'button', class: 'btn small', 'data-testid': `ov-reset-${d.key}`, onclick: o.onReset }, o.resetLabel) : null,
  );
}

/** A server answers for itself in three ways: as in the general settings, allow, forbid. */
function commandsRow(d: SettingDef, it: LayerItem, onChange: (v: boolean | null) => void, redraw: () => void): HTMLElement {
  const now = it.own ? (it.value ? 'allow' : 'forbid') : 'general';
  const s = h('select', { 'data-testid': 'ov-in-server_commands' }) as HTMLSelectElement;
  for (const [v, label] of [['general', t('As in the general settings')], ['allow', t('Allow')], ['forbid', t('Forbid')]]) s.append(h('option', { value: v, selected: v === now }, label));
  s.addEventListener('change', async () => {
    if (s.value === 'forbid' && !(await confirmCommandsOff())) return redraw();
    onChange(s.value === 'general' ? null : s.value === 'allow');
  });
  return h(
    'div',
    { class: 'ov-row' + (it.own ? ' own' : ''), 'data-testid': `ov-${d.key}`, 'data-own': String(it.own) },
    h('label', { class: 'ov-main' }, h('span', { class: 'ov-label' }, tm(d.label)), s),
    h('div', { class: 'ov-meta' }, d.hint ? h('small', { class: 'muted' }, tm(d.hint)) : null),
  );
}

// ------------------------------------------------------------------------------------------------ panel of a folder / host

/** The "Settings" tab of a folder or a server: every setting that may be set there, with where it comes from. */
export function layerPanel(kind: 'folder' | 'host', id: string): HTMLElement {
  const box = h('div', { class: 'ov-panel', 'data-testid': `ov-panel-${kind}` });
  const fail = (e: unknown) => toast(errText(e));
  const draw = async () => {
    const [defs, view] = await Promise.all([settingDefs(), api.layerGet(kind, id)]);
    const byKey = new Map(view.items.map((i) => [i.key, i] as const));
    clear(box);
    const chain = view.chain.filter((c) => c.id !== id).map((c) => c.name);
    box.append(
      h('p', { class: 'muted small' }, kind === 'host' ? t('These values apply to this server only. Everything else is taken from its folders and from the general settings.') : t('These values apply to everything in this folder and its subfolders, unless a subfolder or a server sets its own.')),
    );
    if (chain.length) box.append(h('p', { class: 'muted small', 'data-testid': 'ov-chain' }, t('Folders above: {0}', chain.join(' › '))));
    const sections = new Map<string, SettingDef[]>();
    for (const d of defs.filter((x) => editable(x) && byKey.has(x.key))) sections.set(d.section, [...(sections.get(d.section) ?? []), d]);
    const set = async (key: string, v: unknown) => {
      try {
        await api.layerSet(kind, id, key, v);
        overridesChanged();
        await draw();
      } catch (e) {
        fail(e);
        await draw();
      }
    };
    const reset = async (what: { key?: string; section?: string }) => {
      try {
        await api.layerReset(kind, id, what);
        overridesChanged();
        await draw();
      } catch (e) {
        fail(e);
      }
    };
    for (const [section, list] of sections) {
      const anyOwn = list.some((d) => byKey.get(d.key)?.own);
      box.append(
        h('div', { class: 'ov-head' }, h('h4', {}, sectionText(section)), anyOwn ? h('button', { type: 'button', class: 'btn small', 'data-testid': `ov-reset-section-${section}`, onclick: () => void reset({ section }) }, t('Reset the section')) : null),
      );
      for (const d of list) {
        const it = byKey.get(d.key) as LayerItem;
        if (d.key === 'server_commands') {
          box.append(commandsRow(d, it, (v) => void (v === null ? reset({ key: d.key }) : set(d.key, v)), () => void draw()));
          continue;
        }
        box.append(row(d, it.value, { own: it.own, source: it.inherited?.source, onSet: (v) => void set(d.key, v), onReset: () => void reset({ key: d.key }), resetLabel: t('Reset to inherited') }));
      }
    }
    if (view.items.some((i) => i.own)) box.append(h('div', { class: 'row end' }, h('button', { type: 'button', class: 'btn', 'data-testid': 'ov-reset-all', onclick: () => void reset({}) }, t('Reset all'))));
  };
  void draw().catch((e) => box.append(h('div', { class: 'error' }, errText(e))));
  return box;
}

/** A window with the settings of one folder. */
export async function folderSettingsDialog(folderId: string, name: string): Promise<void> {
  await modal<boolean>((close) =>
    h(
      'div',
      { 'data-testid': 'folder-settings-dialog', class: 'ov-dialog' },
      h('h3', {}, t('Folder settings: {0}', name)),
      h('div', { class: 'ov-scroll' }, layerPanel('folder', folderId)),
      h('div', { class: 'row end' }, h('button', { type: 'button', class: 'btn primary', 'data-testid': 'folder-settings-close', onclick: () => close(true) }, t('Close'))),
    ),
  );
}

// ------------------------------------------------------------------------------------------------ search in the general settings

/** Does `d` match all words of `q` (caption, hint, key, keywords, section; in the language of the screen and in English)? */
export function matches(d: SettingDef, q: string): boolean {
  const hay = [tm(d.label), d.label, tm(d.hint), d.hint, d.key, d.keywords.join(' '), sectionText(d.section)].join('\n').toLowerCase();
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => hay.includes(w));
}

/** Results of a search over all settings: each one is edited at once (saved on change) and can be reset to its default. */
export async function searchResults(query: string, current: () => Settings, onChanged: () => void): Promise<HTMLElement> {
  const defs = (await settingDefs()).filter((d) => editable(d) && matches(d, query));
  const box = h('div', { class: 'ov-panel', 'data-testid': 'settings-search-results' });
  if (!defs.length) return h('div', { class: 'muted', 'data-testid': 'settings-search-empty' }, t('Nothing found.'));
  for (const d of defs) {
    const v = (current() as unknown as Record<string, unknown>)[d.key];
    const own = JSON.stringify(v) !== JSON.stringify(d.default);
    box.append(
      h('small', { class: 'muted' }, sectionText(d.section)),
      row(d, v, {
        own,
        source: { type: 'global' },
        onSet: (nv) => void updateSettings({ [d.key]: nv } as Partial<Settings>).then(onChanged, (e) => toast(errText(e))),
        onReset: () => void api.settingsReset({ key: d.key }).then(() => reloadSettings()).then(onChanged, (e) => toast(errText(e))),
        resetLabel: t('Reset to default'),
      }),
    );
  }
  // here "own" means "differs from the default": the text says so
  box.querySelectorAll('[data-own="true"] small.muted:first-child').forEach((s) => (s.textContent = t('Changed from the default')));
  box.querySelectorAll('[data-own="false"] small.muted:first-child').forEach((s) => (s.textContent = t('The default value')));
  return box;
}

/** Back to the defaults for the keys of these sections; the caller reopens its screen. */
export async function resetSections(titles: string[]): Promise<boolean> {
  if (!(await confirmDialog(t('Reset the section?'), t('All settings of this section go back to their default values.'), t('Reset'), true))) return false;
  try {
    for (const s of titles) await api.settingsReset({ section: s });
    await reloadSettings();
    overridesChanged();
    return true;
  } catch (e) {
    toast(errText(e));
    return false;
  }
}

// ------------------------------------------------------------------------------------------------ export / import

const shown = (v: unknown): string => (v === null || v === undefined ? t('(default)') : typeof v === 'string' ? v : JSON.stringify(v));

function placeText(l: { kind: string; name?: string; id?: string }): string {
  return l.kind === 'folder' ? t('Folder “{0}”', l.name ?? l.id ?? '') : l.kind === 'host' ? t('Server “{0}”', l.name ?? l.id ?? '') : t('General');
}

/** Write the settings to a file in a folder the user picks. */
export async function exportSettings(): Promise<void> {
  // on a phone a picked folder is only a copy: write into the app and hand the file over, as for the export of servers
  const [dir] = await native.pick(isMobile ? 'destination' : 'folder');
  if (!dir) return;
  try {
    const r = await api.settingsExport(dir);
    if (isMobile) await (await import('./mobile/native')).saveNow(dir);
    else toast(t('Settings saved: {0}', r.path ?? ''));
  } catch (e) {
    toast(errText(e));
  }
}

/** Pick a file, show what it would change, apply on confirmation. Returns true when something was applied. */
export async function importSettings(): Promise<boolean> {
  const [file] = await native.pick('files');
  if (!file) return false;
  let doc: unknown;
  try {
    doc = (await api.settingsFileRead(file)).doc;
  } catch (e) {
    toast(errText(e));
    return false;
  }
  return importPreviewDialog(doc);
}

async function importPreviewDialog(doc: unknown): Promise<boolean> {
  let mode: 'merge' | 'replace' = 'merge';
  let preview: ImportPreviewView;
  try {
    preview = await api.settingsImportPreview(doc, mode);
  } catch (e) {
    toast(errText(e));
    return false;
  }
  const list = h('div', { class: 'imp-list', 'data-testid': 'import-changes' });
  const info = h('p', { class: 'muted small', 'data-testid': 'import-summary' });
  const okBtn = h('button', { type: 'submit', class: 'btn primary', 'data-testid': 'import-apply' }, t('Apply')) as HTMLButtonElement;
  const draw = () => {
    clear(list);
    for (const c of preview.changes) {
      list.append(h('div', { class: 'imp-row', 'data-testid': 'import-change' }, h('span', { class: 'muted small' }, placeText(c.layer)), h('b', {}, c.label ? tm(c.label) : c.key), h('span', {}, `${shown(c.old)} → ${shown(c.new)}`)));
    }
    for (const r of preview.rejected) list.append(h('div', { class: 'imp-row err', 'data-testid': 'import-rejected' }, h('span', { class: 'muted small' }, r.place), h('b', {}, r.key), h('span', {}, tm(r.reason))));
    info.textContent = t('Changes: {0}. Already the same: {1}. Skipped: {2}.', preview.changes.length, preview.unchanged, preview.rejected.length);
    okBtn.disabled = preview.changes.length === 0;
  };
  draw();
  const choose = (m: 'merge' | 'replace') => async () => {
    mode = m;
    try {
      preview = await api.settingsImportPreview(doc, mode);
      draw();
    } catch (e) {
      toast(errText(e));
    }
  };
  const radio = (m: 'merge' | 'replace', label: string) => {
    const r = h('input', { type: 'radio', name: 'imp-mode', 'data-testid': `import-mode-${m}`, onchange: choose(m) }) as HTMLInputElement;
    r.checked = m === mode;
    return h('label', { class: 'check' }, r, ' ' + label);
  };
  const res = await modal<boolean>((close) =>
    h(
      'form',
      {
        'data-testid': 'import-dialog',
        class: 'ov-dialog',
        onsubmit: async (e) => {
          e.preventDefault();
          try {
            const r = await api.settingsImportApply(doc, mode);
            await reloadSettings();
            overridesChanged();
            toast(t('Settings imported: {0}', r.applied));
            close(true);
          } catch (x) {
            toast(errText(x));
          }
        },
      },
      h('h3', {}, t('Import settings')),
      h('div', { class: 'col' }, radio('merge', t('Take the values of the file, keep the rest')), radio('replace', t('Make the settings exactly like the file (the rest goes back to the defaults)'))),
      info,
      h('div', { class: 'ov-scroll' }, list),
      h('div', { class: 'row end' }, h('button', { type: 'button', class: 'btn', 'data-testid': 'import-cancel', onclick: () => close(false) }, t('Cancel')), okBtn),
    ),
  );
  return res === true;
}
