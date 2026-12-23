// Dialogs and helpers used by the explorer: permissions, properties, delete confirmation.
import { DirEntry, DirSize } from './api';
import { h, modal } from './dom';
import { formatSize, modeString, sizeKind } from './explorer';
import { t, tm, locale } from './i18n';

export interface ChmodResult {
  mode: number;
  recursive: boolean;
  files: boolean;
  dirs: boolean;
}

/** Permissions dialog: rwx checkboxes, octal field, optional recursion (never touches symlinks). */
export function chmodDialog(name: string, isDir: boolean, current: number | null): Promise<ChmodResult | null> {
  return modal<ChmodResult>((close) => {
    let mode = current === null ? 0o644 : current & 0o7777;
    const octal = h('input', { type: 'text', value: mode.toString(8).padStart(3, '0'), 'data-testid': 'chmod-octal', maxlength: '4', spellcheck: 'false' }) as HTMLInputElement;
    const boxes: HTMLInputElement[] = [];
    const labels = [t('Read'), t('Write'), t('Running')];
    const who = [t('Owner'), t('Group'), t('Others')];
    const grid = h('div', { class: 'chmod-grid' }, h('span', {}));
    for (const l of labels) grid.append(h('span', { class: 'muted' }, l));
    for (let g = 0; g < 3; g++) {
      grid.append(h('span', { class: 'muted' }, who[g]));
      for (let b = 0; b < 3; b++) {
        const bit = 1 << (8 - (g * 3 + b));
        const cb = h('input', { type: 'checkbox', 'data-testid': `chmod-${g}${b}` }) as HTMLInputElement;
        cb.checked = (mode & bit) !== 0;
        cb.addEventListener('change', () => {
          mode = cb.checked ? mode | bit : mode & ~bit;
          octal.value = mode.toString(8).padStart(3, '0');
        });
        boxes.push(cb);
        grid.append(cb);
      }
    }
    octal.addEventListener('input', () => {
      if (!/^[0-7]{3,4}$/.test(octal.value)) return;
      mode = parseInt(octal.value, 8);
      boxes.forEach((cb, i) => (cb.checked = (mode & (1 << (8 - i))) !== 0));
    });
    const rec = h('input', { type: 'checkbox', 'data-testid': 'chmod-recursive' }) as HTMLInputElement;
    const kind = h('select', { 'data-testid': 'chmod-kind' }, h('option', { value: 'both' }, t('files and folders')), h('option', { value: 'files' }, 'files only'), h('option', { value: 'dirs' }, 'folders only')) as HTMLSelectElement;
    kind.disabled = true;
    rec.addEventListener('change', () => (kind.disabled = !rec.checked));
    return h(
      'form',
      {
        role: 'dialog',
        'data-testid': 'chmod-dialog',
        onsubmit: (e) => {
          e.preventDefault();
          if (!/^[0-7]{3,4}$/.test(octal.value)) return;
          const k = kind.value;
          close({ mode: parseInt(octal.value, 8), recursive: rec.checked, files: !rec.checked || k !== 'dirs', dirs: !rec.checked || k !== 'files' });
        },
      },
      h('h3', {}, t('Permissions: {0}', name)),
      grid,
      h('label', {}, t('Octal value'), octal),
      isDir
        ? h('div', { class: 'col' }, h('label', { class: 'check' }, rec, ' ' + t('Apply recursively (symbolic links are not touched)')), h('label', {}, t('Apply'), kind))
        : null,
      h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'chmod-cancel' }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'chmod-ok' }, t('Apply'))),
    );
  });
}

export interface OwnerResult {
  user: string;
  group: string;
  recursive: boolean;
}

/** Owner and group of the selection: a name (suggested from the server) or a number; an empty field leaves it as it is. */
export function ownerDialog(label: string, hasDir: boolean, owner: string | null, group: string | null, users: string[], groups: string[]): Promise<OwnerResult | null> {
  return modal<OwnerResult>((close) => {
    const err = h('div', { class: 'error', 'data-testid': 'owner-error' });
    const list = (id: string, names: string[]) => h('datalist', { id }, ...names.map((n) => h('option', { value: n })));
    const user = h('input', { type: 'text', list: 'owner-users', 'data-testid': 'owner-user', spellcheck: 'false', autocomplete: 'off', placeholder: owner ?? '', 'aria-label': t('Owner') }) as HTMLInputElement;
    const grp = h('input', { type: 'text', list: 'owner-groups', 'data-testid': 'owner-group', spellcheck: 'false', autocomplete: 'off', placeholder: group ?? '', 'aria-label': t('Group') }) as HTMLInputElement;
    const rec = h('input', { type: 'checkbox', 'data-testid': 'owner-recursive' }) as HTMLInputElement;
    return h(
      'form',
      {
        role: 'dialog',
        'data-testid': 'owner-dialog',
        onsubmit: (e) => {
          e.preventDefault();
          if (!user.value.trim() && !grp.value.trim()) return void (err.textContent = t('Give a user, a group or both.'));
          close({ user: user.value.trim(), group: grp.value.trim(), recursive: rec.checked });
        },
      },
      h('h3', {}, t('Owner and group: {0}', label)),
      list('owner-users', users),
      list('owner-groups', groups),
      h('label', {}, t('Owner (user)'), user),
      h('label', {}, t('Group'), grp),
      h('p', { class: 'muted small' }, t('A name or a number. An empty field leaves it as it is. Names are taken from the server; the right to change the owner is usually only root’s.')),
      hasDir ? h('label', { class: 'check' }, rec, ' ' + t('Include everything inside the folders (symbolic links are not touched)')) : null,
      err,
      h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'owner-cancel' }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'owner-ok' }, t('Apply'))),
    );
  });
}

/** The folder sizes of the file list the window was opened from. */
export interface SizeSource {
  get(name: string): DirSize | undefined;
  /** Count these folders; the result gives this count up. */
  count(names: string[]): () => void;
  /** Be told when a figure changes; the result ends that. */
  watch(fn: () => void): () => void;
}

const exact = (n: number): string => `${formatSize(n)} (${t('{0} bytes', n.toLocaleString(locale()))})`;

/** Properties of one entry (`path` is its path) or of several (`path` is their folder). Folders are counted while the
 * window is open; closing it gives up what the window itself started. */
export function propertiesDialog(path: string, list: DirEntry[], sizes: SizeSource): Promise<void> {
  const row = (k: string, v: string | Node, id?: string) => h('div', { class: 'prop-row' }, h('span', { class: 'muted' }, k), h('span', { class: 'sel', 'data-testid': id ?? '' }, v));
  const one = list.length === 1 ? list[0] : null;
  const dirs = list.filter((e) => e.kind === 'dir');
  const names = dirs.filter((e) => !e.name_lossy).map((e) => e.name);
  const fileBytes = list.reduce((sum, e) => sum + (e.kind === 'file' ? e.size : 0), 0);

  const size = h('span', {});
  const busy = h('span', { class: 'muted', 'data-testid': 'props-busy' });
  const why = h('div', { class: 'error small', 'data-testid': 'props-why' });
  const sizeRow = row(t('Size'), h('span', {}, size, ' ', busy, why), 'props-size');
  const contains = row(t('Contains'), '', 'props-contains');
  const counted = row(t('Counted'), '', 'props-kind');
  const again = h('button', { type: 'button', 'data-testid': 'props-recalc' }, t('Recalculate'));

  const update = () => {
    let bytes = fileBytes;
    let running = false;
    let partial = dirs.length > names.length; // a name that cannot be asked for
    let known = 0;
    const failures: string[] = [];
    const kinds = new Set<string>();
    let files = 0;
    let folders = 0;
    let insideKnown = names.length === dirs.length;
    for (const name of names) {
      const d = sizes.get(name);
      if (d?.files == null || d.folders == null || d.failed) insideKnown = false;
      else (files += d.files), (folders += d.folders);
      if (!d) {
        partial = true;
        continue;
      }
      if (!d.done) running = true;
      if (d.failed) {
        partial = true;
        failures.push(one ? tm(d.error ?? '') : `${name}: ${tm(d.error ?? '')}`);
        continue;
      }
      if (d.partial) partial = true;
      if (d.done || d.bytes) {
        known++;
        bytes += d.bytes;
        kinds.add(sizeKind(d));
      }
    }
    if (!one && list.some((e) => e.kind === 'file')) kinds.add(t('Sum of file sizes'));
    let text: string;
    if (one && one.kind !== 'dir') text = one.kind === 'file' ? exact(one.size) : '—';
    else if (one && !names.length) text = '—';
    else if (one && !known) text = failures.length ? t('Error') : '';
    else if (!known && !list.some((e) => e.kind === 'file')) text = failures.length && !running ? t('Error') : '';
    else text = partial && !running ? t('at least {0}', exact(bytes)) : exact(bytes);
    size.textContent = text;
    busy.textContent = running ? t('counting…') : '';
    why.textContent = failures.slice(0, 3).join('\n');
    why.style.display = failures.length ? '' : 'none';
    contains.style.display = dirs.length && insideKnown ? '' : 'none';
    contains.lastElementChild!.textContent = t('files {0}, folders {1}', files.toLocaleString(locale()), folders.toLocaleString(locale()));
    const kind = dirs.length ? [...kinds].filter(Boolean).join(' + ') : '';
    counted.style.display = kind ? '' : 'none';
    counted.lastElementChild!.textContent = kind;
    again.style.display = names.length && !running ? '' : 'none';
  };

  const own: (() => void)[] = [];
  const unwatch = sizes.watch(update);
  // what is counted already (or being counted) is shown as it is
  const missing = names.filter((n) => !sizes.get(n) || sizes.get(n)!.failed);
  if (missing.length) own.push(sizes.count(missing));

  return modal<boolean>((close) => {
    const ok = h('button', { type: 'button', class: 'primary', onclick: () => close(true), 'data-testid': 'props-close' }, t('Close'));
    again.addEventListener('click', () => {
      ok.focus(); // the button that was pressed goes away: Esc must still reach the window
      own.push(sizes.count(names));
    });
    const kindOf = (e: DirEntry) => (e.kind === 'dir' ? t('Folder') : e.kind === 'symlink' ? (e.target_is_dir ? t('Link to a folder') : t('Symbolic link')) : e.kind === 'file' ? t('File') : t('Special file'));
    const head = one
      ? [row(t('Name'), one.name), row(t('Path'), path), row(t('Type'), kindOf(one))]
      : [row(t('Path'), path), row(t('Selected'), t('files {0}, folders {1}', (list.length - dirs.length).toLocaleString(locale()), dirs.length.toLocaleString(locale())), 'props-selected')];
    const tail = one
      ? [
          row(t('Permissions'), one.mode === null ? '—' : `${modeString(one.mode, one.kind)} (${(one.mode & 0o7777).toString(8)})`),
          row(t('Owner'), one.owner ?? (one.uid === null ? '—' : String(one.uid))),
          row(t('Group'), one.group ?? (one.gid === null ? '—' : String(one.gid))),
          row(t('Modified'), one.mtime === null ? '—' : new Date(one.mtime * 1000).toLocaleString(locale())),
        ]
      : [];
    update();
    // the focus is inside from the start (the first button may be hidden), else Esc would not reach the window
    queueMicrotask(() => ok.focus());
    // focusable itself: a click on its text keeps Esc working
    return h('div', { role: 'dialog', tabindex: '-1', 'data-testid': 'props-dialog' }, h('h3', {}, t('Properties')), ...head, sizeRow, contains, counted, ...tail, h('div', { class: 'row end' }, again, ok));
  }).then(() => {
    unwatch();
    for (const give of own) give();
  });
}
