// Connection flow: while `api.connect` is blocked in the backend, poll for questions (host key,
// password, verification code) and show them; handle refusals (changed key, wrong password).
// The same prompt watcher serves terminals (ssh asks through askpass while logging in).
import { api, ApiError, Connected, Prompt } from './api';
import { confirmDialog, h, modal } from './dom';
import { t } from './i18n';
import { errText } from './util';

export interface ConnectOpts {
  label: string;
  serverId?: string;
  host?: string;
  port?: number;
  username?: string;
  /** Explicit password (e.g. typed in the server form); otherwise the saved one is used. */
  password?: string;
  testOnly?: boolean;
  /** Private key file / passphrase typed in the server form (before it is saved). */
  keyPath?: string;
  keyPassphrase?: string;
  keyData?: string;
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// ---------------------------------------------------------------- one question at a time

let turn: Promise<unknown> = Promise.resolve();
let gate: () => Promise<void> = () => Promise.resolve();
/** Nothing is asked until `f` resolves (the phone interface: while the vault is locked). */
export const setAskGate = (f: () => Promise<void>): void => void (gate = f);

/** Questions never lie on each other: each waits for the one before it. */
function inTurn<T>(ask: () => Promise<T>): Promise<T> {
  const r = turn.then(() => gate()).then(ask);
  turn = r.catch(() => undefined);
  return r;
}

// ---------------------------------------------------------------- answers of one reconnection

/** Typed passwords and passphrases are kept (in memory only) while connections of that server are lost, so that each
 * is asked once. Nothing of it is saved anywhere. */
const held = new Map<string, Set<object>>();
const answers = new Map<string, Map<string, { value: string; at: number }>>();
/** Questions the user closed without an answer: not asked again for the other sessions of the same reconnection. */
const refused = new Map<string, Set<string>>();
/** One connection attempt of a server at a time when reconnecting: a wrong password reaches it once, not once a tab. */
const lines = new Map<string, Promise<unknown>>();
const KEEP_MS = 10 * 60_000;
const SAVED = '\0saved password';

export const serverKeyOf = (o: { serverId?: string; host?: string; port?: number; username?: string }): string => o.serverId ?? `${o.username}@${o.host}:${o.port ?? 22}`;

/** A connection to `server` is lost: keep what is typed for it until the returned function is called. */
export function holdAnswers(server: string): () => void {
  const token = {};
  const set = held.get(server) ?? new Set<object>();
  set.add(token);
  held.set(server, set);
  return () => {
    set.delete(token);
    if (set.size || held.get(server) !== set) return;
    held.delete(server);
    answers.delete(server);
    refused.delete(server);
  };
}

function recall(server: string, question: string): string | undefined {
  const a = answers.get(server)?.get(question);
  return a && Date.now() - a.at < KEEP_MS ? a.value : undefined;
}

function remember(server: string, question: string, value: string): void {
  if (!held.has(server)) return;
  const m = answers.get(server) ?? new Map<string, { value: string; at: number }>();
  m.set(question, { value, at: Date.now() });
  answers.set(server, m);
}

/** The server did not accept `value`: forget it, unless a newer one was typed meanwhile. */
function forget(server: string, question: string, value: string): void {
  if (answers.get(server)?.get(question)?.value === value) answers.get(server)!.delete(question);
}

function refuse(server: string, question: string): void {
  const set = refused.get(server) ?? new Set<string>();
  set.add(question);
  refused.set(server, set);
}

/** Which server a question is about. */
const about = (label?: string) => (label ? h('p', { class: 'muted', 'data-testid': 'prompt-server' }, t('Server “{0}”', label)) : null);

export function rid(): string {
  const b = new Uint8Array(8);
  crypto.getRandomValues(b);
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

function overlay(text: string, onCancel: () => void): { close(): void } {
  const cancel = h('button', { 'data-testid': 'connect-cancel', onclick: onCancel }, t('Cancel'));
  const el = h(
    'div',
    { class: 'modal-back', 'data-testid': 'connecting' },
    h('div', { class: 'modal progress', role: 'status' }, h('div', { class: 'spinner' }), h('div', { class: 'grow' }, text), cancel),
  );
  // under a question that is already asked, not over it
  document.body.insertBefore(el, document.querySelector('.modal-back.asks'));
  return { close: () => el.remove() };
}

async function hostKeyDialog(p: Prompt, closers: Array<() => void>, label?: string): Promise<boolean> {
  const r = await modal<boolean>((close) => {
    closers.push(() => close(null));
    return h(
      'div',
      { role: 'dialog', 'data-testid': 'hostkey-dialog' },
      h('h3', {}, t('New server: check the key')),
      about(label),
      h('p', {}, t('You are connecting to {0}:{1} for the first time. Compare the key fingerprint with the one the server administrator gave you.', p.host, p.port)),
      h('div', { class: 'kv' }, h('span', {}, t('Key type')), h('code', {}, p.key_type ?? '')),
      h('div', { class: 'kv' }, h('span', {}, t('Fingerprint')), h('code', { class: 'fp', 'data-testid': 'fingerprint' }, p.fingerprint ?? '')),
      h(
        'div',
        { class: 'row end' },
        h('button', { onclick: () => close(false), 'data-testid': 'hostkey-reject' }, t('Cancel')),
        h('button', { class: 'primary', onclick: () => close(true), 'data-testid': 'hostkey-accept' }, t('Trust and connect')),
      ),
    );
  });
  return r === true;
}

interface InputResult {
  value: string;
  update: boolean;
}

async function inputDialog(p: Prompt, closers: Array<() => void>, canUpdate: boolean, ask: { label?: string; rejected?: boolean; again?: boolean } = {}): Promise<InputResult | null> {
  return modal<InputResult>((close) => {
    closers.push(() => close(null));
    const input = h('input', { type: p.echo ? 'text' : 'password', autocomplete: 'off', 'data-testid': 'prompt-input' }) as HTMLInputElement;
    // the passphrase of a key file is not the account password: nothing to "update" in the saved server password
    const isPassphrase = /passphrase/i.test(p.text ?? '');
    const offerUpdate = canUpdate && !!p.is_password && !!p.saved_password_rejected && !isPassphrase;
    // while reconnecting nothing is saved unless the user ticks it
    const update = h('input', { type: 'checkbox', checked: !ask.again, 'data-testid': 'prompt-update' }) as HTMLInputElement;
    return h(
      'form',
      { role: 'dialog', 'data-testid': 'prompt-dialog', onsubmit: (e) => (e.preventDefault(), close({ value: input.value, update: offerUpdate && update.checked })) },
      h('h3', {}, isPassphrase ? t('Key passphrase') : p.is_password ? t('Password required') : t('Input required')),
      about(ask.label),
      ask.rejected ? h('p', { class: 'warn' }, isPassphrase ? t('The passphrase was not accepted.') : t('The password was not accepted.')) : null,
      p.saved_password_rejected ? h('p', { class: 'warn' }, isPassphrase ? t('The saved passphrase was not accepted.') : t('The saved password was not accepted. Repeated attempts are not made automatically.')) : null,
      h('p', { 'data-testid': 'prompt-text' }, p.text ?? ''),
      input,
      offerUpdate ? h('label', { class: 'check' }, update, t('Update the saved server password')) : null,
      h(
        'div',
        { class: 'row end' },
        h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'prompt-cancel' }, t('Cancel')),
        h('button', { type: 'submit', class: 'primary', 'data-testid': 'prompt-ok' }, t('Continue')),
      ),
    );
  });
}

/** A dialog that a connection waits for: other overlays stay under it. */
function onTop(): void {
  const boxes = document.querySelectorAll('.modal-back');
  boxes[boxes.length - 1]?.classList.add('asks');
}

interface Watch {
  serverId?: string;
  /** Server key (see `serverKeyOf`) and name, for the question. */
  server?: string;
  label?: string;
  maxMs?: number;
  onAsk?: () => void;
  /** Take a question over instead of asking it here: returns true when taken. */
  take?: (p: Prompt) => boolean;
}

async function handlePrompt(p: Prompt, closers: Array<() => void>, opts: Watch, given: Set<string>, stopped: () => boolean): Promise<void> {
  const server = opts.server;
  const question = p.text ?? '';
  try {
    await inTurn(async () => {
      if (stopped()) return;
      if (p.kind === 'host_key') {
        const shown = hostKeyDialog(p, closers, opts.label);
        onTop();
        return api.answerPrompt(p.id, { accept: await shown });
      }
      // a one-time code is never reused; a password given once and asked again was wrong
      const kept = server && p.is_password ? recall(server, question) : undefined;
      if (kept !== undefined && !given.has(question)) {
        given.add(question);
        return api.answerPrompt(p.id, { value: kept });
      }
      const shown = inputDialog(p, closers, !!opts.serverId, { label: opts.label, again: !!server && held.has(server) });
      onTop();
      const r = await shown;
      // answering with nothing = the user refused; the backend then stops the login (no empty password is sent)
      await api.answerPrompt(p.id, r === null ? {} : { value: r.value });
      if (r && server && p.is_password) {
        given.add(question);
        remember(server, question, r.value);
      }
      if (r?.update && opts.serverId) await api.setServerPassword(opts.serverId, r.value);
    });
  } catch {
    /* prompt already closed by the backend (cancel/timeout) */
  }
}

/**
 * Poll the backend for questions of `attempt` (a connect attempt or a terminal id) and show dialogs.
 * Stops itself after `maxMs`; the returned function stops it earlier and closes open dialogs.
 */
export function watchPrompts(attempt: string, opts: Watch = {}): () => void {
  const closers: Array<() => void> = [];
  const shown = new Set<number>();
  const given = new Set<string>();
  let stop = false;
  const until = Date.now() + (opts.maxMs ?? 24 * 3600 * 1000);
  void (async () => {
    while (!stop && Date.now() < until) {
      try {
        for (const p of await api.pollPrompts(attempt)) {
          if (!shown.has(p.id)) {
            shown.add(p.id);
            opts.onAsk?.();
            if (!opts.take?.(p)) void handlePrompt(p, closers, opts, given, () => stop);
          }
        }
      } catch {
        /* transient */
      }
      await sleep(200);
    }
  })();
  return () => {
    stop = true;
    closers.forEach((c) => c());
  };
}

/** Returns true if the user replaced the key and the connection should be retried. */
async function changedKeyDialog(e: ApiError, attempt: string, label?: string): Promise<boolean> {
  const d = (e.details ?? {}) as { host?: string; port?: number; key_type?: string; fingerprint?: string; known_types?: string[] };
  const replace = await modal<boolean>((close) =>
    h(
      'div',
      { role: 'alertdialog', class: 'danger-box', 'data-testid': 'hostkey-changed' },
      h('h3', {}, t('⚠ The server key has changed!')),
      about(label),
      h('p', { class: 'danger-text' }, t('A man-in-the-middle attack is possible. The connection was NOT made, the password was not sent.')),
      h('div', { class: 'kv' }, h('span', {}, t('Server')), h('code', {}, `${d.host}:${d.port}`)),
      h('div', { class: 'kv' }, h('span', {}, t('New key')), h('code', { class: 'fp', 'data-testid': 'fingerprint' }, `${d.key_type} ${d.fingerprint}`)),
      h('div', { class: 'kv' }, h('span', {}, t('Previously known types')), h('code', {}, (d.known_types ?? []).join(', '))),
      h('p', {}, t('If you are sure the server key was changed on purpose (reinstall, migration), you can replace it. Otherwise close the window and contact the administrator.')),
      h(
        'div',
        { class: 'row end' },
        h('button', { class: 'primary', onclick: () => close(false), 'data-testid': 'changed-close' }, t('Close')),
        h('button', { class: 'danger', onclick: () => close(true), 'data-testid': 'changed-replace' }, t('Replace key…')),
      ),
    ),
  );
  if (!replace) return false;
  const sure = await confirmDialog(
    t('Replace the saved server key?'),
    t('Old key for {0}:{1} will be removed from known_hosts and the new one ({2}) will become trusted. This action cannot be undone.', d.host, d.port, d.fingerprint),
    t('Yes, replace the key'),
    true,
  );
  if (!sure) return false;
  await api.replaceHostKey(attempt);
  return true;
}

async function wrongPasswordDialog(canSave: boolean, label?: string, again = false): Promise<{ password: string; save: boolean } | null> {
  return modal<{ password: string; save: boolean }>((close) => {
    const input = h('input', { type: 'password', autocomplete: 'off', 'data-testid': 'retry-password' }) as HTMLInputElement;
    const save = h('input', { type: 'checkbox', checked: canSave && !again, 'data-testid': 'retry-save' }) as HTMLInputElement;
    return h(
      'form',
      { role: 'dialog', 'data-testid': 'wrong-password', onsubmit: (e) => (e.preventDefault(), close({ password: input.value, save: save.checked })) },
      h('h3', {}, t('Wrong password')),
      about(label),
      h('p', {}, t('The server rejected the saved password. To avoid locking the account, it was not retried automatically. Enter the password manually.')),
      input,
      canSave ? h('label', { class: 'check' }, save, t('Save this password after a successful login')) : null,
      h(
        'div',
        { class: 'row end' },
        h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'retry-cancel' }, t('Cancel')),
        h('button', { type: 'submit', class: 'primary', 'data-testid': 'retry-ok' }, t('Connect')),
      ),
    );
  });
}

export async function errorDialog(title: string, e: unknown): Promise<void> {
  const err = e instanceof ApiError ? e : null;
  const detail = err ? `${err.code}${err.details ? '\n' + JSON.stringify(err.details, null, 2) : ''}` : String(e);
  await modal<boolean>((close) => {
    const pre = h('pre', { class: 'detail' }, detail);
    pre.style.display = 'none';
    return h(
      'div',
      { role: 'alertdialog', 'data-testid': 'error-dialog' },
      h('h3', {}, title),
      h('p', { 'data-testid': 'error-message' }, err ? err.message : String(e)),
      h('button', { class: 'link left', onclick: () => (pre.style.display = pre.style.display === 'none' ? 'block' : 'none') }, t('Details')),
      pre,
      h('div', { class: 'row end' }, h('button', { class: 'primary', onclick: () => close(true), 'data-testid': 'error-ok' }, 'OK')),
    );
  });
}

/** A connection made again after it was lost. */
export interface Again {
  /** Asked by the user (a button), not by the countdown: what was refused before is asked again. */
  manual?: boolean;
  /** No "Connecting…" overlay and no error dialog: the caller shows the state itself. */
  quiet?: boolean;
  onError?: (message: string) => void;
  /** Hands out the way to give up the attempt that runs now. */
  onAttempt?: (cancel: () => void) => void;
  /** True: the caller no longer wants this connection. */
  dropped?: () => boolean;
}

const authFailed = (e: ApiError) => e.code === 'auth_failed' || /authentication failed/i.test(e.message);

/** Run the whole connection procedure. Resolves with the session, or null when cancelled/failed (already reported). */
export function connectFlow(o: ConnectOpts, again?: Again): Promise<Connected | null> {
  if (!again) return attempts(o);
  const server = serverKeyOf(o);
  if (again.manual) refused.delete(server);
  const release = holdAnswers(server);
  const run = (lines.get(server) ?? Promise.resolve()).then(() => gate()).then(() => (again.dropped?.() ? null : attempts(o, again)));
  const done = run.catch(() => null).finally(release);
  lines.set(server, done);
  return done;
}

async function attempts(o: ConnectOpts, again?: Again): Promise<Connected | null> {
  const server = serverKeyOf(o);
  let password = o.password;
  let save = false;
  /** Questions whose answer the server did not accept. */
  const wrong = new Set<string>();
  const report = async (title: string, e: unknown) => (again?.quiet ? again.onError?.(errText(e)) : await errorDialog(title, e));
  for (;;) {
    const attempt = rid();
    /** What this attempt was given from the answers of this reconnection. */
    const sent = new Map<string, string>();
    let toAsk: Prompt | null = null;
    const ov = again?.quiet ? { close: () => undefined } : overlay(t('Connecting to {0}…', o.label), () => void api.cancelConnect(attempt));
    again?.onAttempt?.(() => void api.cancelConnect(attempt));
    // While reconnecting, a password is not asked with a connection waiting for it: the attempt is given up, the user
    // answers whenever they like, and the next attempt is made with the answer.
    const take = (p: Prompt): boolean => {
      if (p.kind !== 'input' || !p.is_password) return false;
      const question = p.text ?? '';
      const kept = recall(server, question);
      if (kept !== undefined && !sent.has(question)) {
        sent.set(question, kept);
        void api.answerPrompt(p.id, { value: kept }).catch(() => undefined);
        return true;
      }
      if (kept !== undefined) {
        forget(server, question, kept);
        wrong.add(question);
      }
      toAsk = p;
      void api.cancelConnect(attempt);
      return true;
    };
    const stopWatch = watchPrompts(attempt, { server, serverId: o.serverId, label: o.label, take: again ? take : undefined });
    try {
      const r = await api.connect({
        attempt,
        server_id: o.serverId,
        host: o.host,
        port: o.port,
        username: o.username,
        password,
        save_password: save,
        test_only: o.testOnly,
        key_path: o.keyPath,
        key_passphrase: o.keyPassphrase,
        key_data: o.keyData,
      });
      return r;
    } catch (e) {
      stopWatch();
      ov.close();
      if (again?.dropped?.()) return null;
      const asked = toAsk as Prompt | null;
      if (asked) {
        const question = asked.text ?? '';
        const ok = await inTurn(async () => {
          if (again?.dropped?.() || refused.get(server)?.has(question)) return false;
          if (recall(server, question) !== undefined) return true;
          const shown = inputDialog(asked, [], !!o.serverId, { label: o.label, rejected: wrong.has(question), again: true });
          onTop();
          const r = await shown;
          if (!r) {
            refuse(server, question);
            return false;
          }
          remember(server, question, r.value);
          if (r.update && o.serverId) await api.setServerPassword(o.serverId, r.value);
          return true;
        });
        if (!ok) return null;
        continue;
      }
      if (!(e instanceof ApiError)) {
        await report(t('Could not connect'), e);
        return null;
      }
      if (e.code === 'cancelled' || e.code === 'host_key_rejected' || e.code === 'auth_cancelled') return null;
      if (sent.size && authFailed(e)) {
        for (const [question, value] of sent) {
          forget(server, question, value);
          wrong.add(question);
        }
        continue;
      }
      if (e.code === 'host_key_changed') {
        if (await inTurn(() => changedKeyDialog(e, attempt, o.label))) continue;
        return null;
      }
      if (e.code === 'auth_failed' && (e.details as { saved_password_used?: boolean } | undefined)?.saved_password_used) {
        const kept = again ? recall(server, SAVED) : undefined;
        if (kept !== undefined && kept !== password) {
          password = kept;
          continue;
        }
        if (kept !== undefined) forget(server, SAVED, kept);
        const r = await inTurn(async () => {
          if (refused.get(server)?.has(SAVED)) return null;
          const newer = again ? recall(server, SAVED) : undefined;
          if (newer !== undefined) return { password: newer, save: false };
          const shown = wrongPasswordDialog(!!o.serverId, o.label, !!again);
          onTop();
          const typed = await shown;
          if (!typed) refuse(server, SAVED);
          else remember(server, SAVED, typed.password);
          return typed;
        });
        if (!r) return null;
        password = r.password;
        save = r.save;
        continue;
      }
      await report(e.code === 'host_key_revoked' ? t('Server key revoked') : e.code === 'key_error' || e.code === 'key_rejected' ? t('Key login failed') : t('Could not connect'), e);
      return null;
    } finally {
      stopWatch();
      ov.close();
    }
  }
}
