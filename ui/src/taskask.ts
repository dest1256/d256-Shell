// The question before something is done to a process, and doing it: shared by the task manager and "Who uses it".
import { api, ApiError, TaskOutcome, TaskTarget } from './api';
import { h, modal, toast } from './dom';
import { t } from './i18n';

/** A process as far as the question and the answer need it. */
export interface Asked extends TaskTarget {
  user: string;
  critical: boolean;
}

/** The question before an action; for what the system or the connection depends on, a box has to be ticked too. */
export function askProcess(title: string, text: string, label: string, procs: Asked[], extra = ''): Promise<boolean> {
  const critical = procs.find((x) => x.critical);
  const p = procs[0];
  return modal<boolean>((close) => {
    const go = h('button', { type: 'button', class: 'danger', 'data-testid': 'tk-confirm-ok', onclick: () => close(true) }, label) as HTMLButtonElement;
    const box = h('input', { type: 'checkbox', 'data-testid': 'tk-confirm-check' }) as HTMLInputElement;
    box.addEventListener('change', () => (go.disabled = !box.checked));
    go.disabled = !!critical;
    return h(
      'div',
      { role: 'dialog', 'data-testid': 'tk-confirm', class: critical ? 'tk-strict' : '' },
      h('h3', {}, title),
      critical ? h('p', {}, t('The system, or your connection to it, may depend on this process: it may stop responding, restart, or the connection may break. Unsaved data will be lost.')) : text ? h('p', {}, text) : null,
      h('p', { class: 'muted' }, [`PID ${p.pid}`, p.user, extra].filter(Boolean).join(' · ')),
      critical ? h('label', { class: 'tk-check' }, box, h('span', {}, t('I understand that the system may stop working'))) : null,
      h('div', { class: 'row end' }, h('button', { type: 'button', 'data-testid': 'tk-confirm-cancel', onclick: () => close(false) }, t('Cancel')), go),
    );
  }).then((v) => v === true);
}

export interface ActOptions {
  /** Null: this computer. */
  session: string | null;
  /** This computer runs Windows: a refused action can be repeated with administrator rights. */
  windows: boolean;
  /** Called when the system has answered, whatever it said. */
  done?: () => void;
}

/** Do what the user has confirmed and say how it went. */
export async function actOnProcesses(o: ActOptions, action: string, value: string, procs: Asked[], elevated = false): Promise<void> {
  let results: TaskOutcome[];
  try {
    results = (await api.tasksAct(o.session, action, value, procs.map((p) => ({ pid: p.pid, start: p.start })), elevated)).results;
  } catch (e) {
    return toast(e instanceof ApiError ? e.message : String(e));
  }
  o.done?.();
  const failed = results.filter((r) => r.code !== 'ok' && !(r.code === 'gone' && results.length > 1));
  if (!failed.length) return toast(results.length > 1 ? t('Processes ended: {0}', results.filter((r) => r.code === 'ok').length) : t('Done'));
  const denied = failed.filter((r) => r.code === 'denied');
  // Windows can be asked for administrator rights for this one action
  if (denied.length && !o.session && o.windows && !elevated) {
    const again = procs.filter((p) => denied.some((r) => r.pid === p.pid));
    const ok = await modal<boolean>((close) =>
      h(
        'div',
        { role: 'dialog', 'data-testid': 'tk-elevate' },
        h('h3', {}, t('Access is denied.')),
        h('p', {}, t('Do this once with administrator rights? Windows will ask you to confirm. The program itself is not restarted.')),
        h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(false) }, t('Cancel')), h('button', { type: 'button', class: 'primary', 'data-testid': 'tk-elevate-ok', onclick: () => close(true) }, t('Run as administrator'))),
      ),
    );
    if (ok) await actOnProcesses(o, action, value, again, true);
    return;
  }
  const f = failed[0];
  if (f.code === 'cancelled') return;
  const who = procs.find((p) => p.pid === f.pid);
  const reason =
    f.code === 'gone'
      ? t('The process has already exited.')
      : f.code === 'changed'
        ? t('This number now belongs to another process: nothing was done.')
        : f.code === 'nowindow'
          ? t('This program has no window: it can only be ended.')
          : f.code === 'denied'
            ? t('Not permitted: the process belongs to {0}.', who?.user || '—')
            : t('The action failed.');
  toast(reason, f.message || undefined);
}
