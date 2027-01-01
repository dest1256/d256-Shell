// Export and import of servers through one encrypted file: the same two dialogs on the computer and on the phone.
import { api, ServerView } from './api';
import { clear, h, modal, toast } from './dom';
import { native } from './native';
import { isMobile } from './platform';
import { errText, pwField } from './util';
import { t } from './i18n';

type Choice = 'skip' | 'replace' | 'both';

export async function exportFlow(): Promise<void> {
  const servers = await api.listServers();
  if (!servers.length) return toast(t('No sessions yet.'));
  const boxes = servers.map((s: ServerView) => {
    const box = h('input', { type: 'checkbox', 'data-id': s.id, 'data-testid': `ex-server` }) as HTMLInputElement;
    box.checked = true;
    return { box, el: h('label', { class: 'check' }, box, h('span', { class: 'grow' }, `${s.name} · ${s.username}@${s.host}`)) };
  });
  const keys = h('input', { type: 'checkbox', 'data-testid': 'ex-keys' }) as HTMLInputElement;
  const p1 = pwField('ex-pw1', t('Password of the file (at least 8 characters)'), 'new-password');
  const p2 = pwField('ex-pw2', t('Repeat the password'), 'new-password');
  const err = h('div', { class: 'error', 'data-testid': 'ex-error' });
  await modal<boolean>((close) => {
    const save = async () => {
      err.textContent = '';
      const ids = boxes.filter((b) => b.box.checked).map((b) => b.box.dataset.id!);
      if (!ids.length) return void (err.textContent = t('Choose at least one server.'));
      if (p1.value !== p2.value) return void (err.textContent = t('The passwords do not match.'));
      try {
        const [dir] = await native.pick('destination');
        if (!dir) return;
        const r = await api.exportServers(dir, p1.value, ids, keys.checked);
        p1.value = p2.value = '';
        // on a phone the file is still inside the app
        if (isMobile) await (await import('./mobile/native')).saveNow(dir);
        close(true);
        if (!isMobile) toast(t('Exported servers: {0}. File: {1}', r.count, r.path));
      } catch (e) {
        err.textContent = errText(e);
      }
    };
    return h(
      'form',
      { role: 'dialog', 'data-testid': 'export-dialog', onsubmit: (e) => (e.preventDefault(), void save()) },
      h('h3', {}, t('Export servers')),
      h('div', { class: 'ex-list' }, ...boxes.map((b) => b.el)),
      h('label', { class: 'check' }, keys, h('span', {}, t('Include private keys'))),
      h('p', { class: 'muted small' }, t('The file is encrypted with its own password. Saved passwords of the servers are inside it.')),
      p1,
      p2,
      err,
      h('div', { class: 'row end' }, h('button', { type: 'button', 'data-testid': 'ex-cancel', onclick: () => close(false) }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'ex-save' }, t('Export'))),
    );
  });
}

/** Resolves with true when something was imported. */
export async function importFlow(): Promise<boolean> {
  const [path] = await native.pick('files');
  if (!path) return false;
  const pw = pwField('im-pw', t('Password of the file'));
  const err = h('div', { class: 'error', 'data-testid': 'im-error' });
  const opened = await modal<Awaited<ReturnType<typeof api.importOpen>>>((close) =>
    h(
      'form',
      {
        role: 'dialog',
        'data-testid': 'import-password',
        onsubmit: (e) => {
          e.preventDefault();
          err.textContent = '';
          api.importOpen(path, pw.value).then(
            (r) => ((pw.value = ''), close(r)),
            (x) => (err.textContent = errText(x)),
          );
        },
      },
      h('h3', {}, t('Import servers')),
      h('p', {}, t('For vault.bin of a computer this is its master password.')),
      pw,
      err,
      h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(null) }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'im-open' }, t('Open'))),
    ),
  );
  if (!opened) return false;

  const duplicates = opened.servers.filter((s) => s.existing);
  const choices: Record<string, Choice> = Object.fromEntries(duplicates.map((s) => [s.id, 'skip' as Choice]));
  const names: [Choice, string][] = [['skip', t('Skip')], ['replace', t('Replace')], ['both', t('Keep both')]];
  const dups = h('div', { class: 'im-dups' });
  const seg = (on: Choice | null, set: (c: Choice) => void, testid: string) =>
    h('span', { class: 'tk-seg' }, ...names.map(([c, label]) => h('button', { type: 'button', class: on === c ? 'on' : '', 'data-testid': `${testid}-${c}`, onclick: () => set(c) }, label)));
  const draw = () => {
    clear(dups);
    if (!duplicates.length) return;
    const all = names.find(([c]) => duplicates.every((s) => choices[s.id] === c))?.[0] ?? null;
    dups.append(
      h('p', {}, t('Already here (same user, address and port): {0}', duplicates.length)),
      h('div', { class: 'im-dup' }, h('b', {}, t('For all')), seg(all, (c) => (duplicates.forEach((s) => (choices[s.id] = c)), draw()), 'dup-all')),
      ...duplicates.map((s) => h('div', { class: 'im-dup', 'data-testid': 'dup' }, h('span', { class: 'grow' }, `${s.name} · ${s.username}@${s.host}:${s.port}`), seg(choices[s.id], (c) => ((choices[s.id] = c), draw()), 'dup'))),
    );
  };
  draw();
  const done = await modal<boolean>((close) =>
    h(
      'div',
      { role: 'dialog', class: 'wide', 'data-testid': 'import-choose' },
      h('h3', {}, t('Import servers')),
      h('p', { 'data-testid': 'im-new' }, t('New servers in the file: {0}', opened.servers.length - duplicates.length)),
      dups,
      h(
        'div',
        { class: 'row end' },
        h('button', { type: 'button', onclick: () => close(false) }, t('Cancel')),
        h(
          'button',
          {
            type: 'button',
            class: 'primary',
            'data-testid': 'im-apply',
            onclick: () =>
              void api.importApply(choices, t('(imported)')).then(
                (r) => {
                  toast(t('Added: {0}, replaced: {1}, skipped: {2}.', r.added, r.replaced, r.skipped));
                  close(true);
                },
                (x) => toast(errText(x)),
              ),
          },
          t('Import'),
        ),
      ),
    ),
  );
  if (!done) void api.importCancel();
  return done === true;
}
