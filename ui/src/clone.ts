// Duplicating a terminal: a second shell on the same server that starts where the first one is: the same folder,
// the same virtualenv, the same foreground program (btop, tail -f ...). What is needed is read from the server's
// /proc over SFTP; the commands are then typed into the NEW shell, after showing them to the user.
import { api, ApiError, TermContext } from './api';
import { h, modal, toast } from './dom';
import { getSettings, updateSettings } from './settings';
import { TerminalView } from './terminal';
import { t } from './i18n';

/** Quote one word for a POSIX shell (ash, bash, zsh). */
export function shq(s: string): string {
  return /^[A-Za-z0-9_@%+=:,./-]+$/.test(s) ? s : `'${s.replace(/'/g, `'\''`)}'`;
}

/** Full-screen programs: their screen is a picture of one moment, useless (and ugly) as scrollback of a copy. */
const FULLSCREEN = new Set(['btop', 'bpytop', 'htop', 'top', 'atop', 'glances', 'nmon', 'iotop', 'iftop', 'nvtop', 'ncdu', 'mc', 'vim', 'vi', 'nvim', 'nano', 'less', 'more', 'man', 'tmux', 'screen', 'watch', 'emacs']);

const SHELLS = new Set(['sh', 'ash', 'bash', 'dash', 'zsh', 'fish', 'ksh', 'tcsh', 'csh', 'busybox']);

export interface ClonePlan {
  /** Show the old output above the new shell (off by default when a full-screen program runs). */
  prefill: boolean;
  lines: string[];
  /** Commands of an environment (venv) that stay "active" in the copy, for duplicating the copy again. */
  env: string[];
  summary: string[];
}

/** Turn what was found on the server (and what the user typed to activate a venv) into shell lines. */
export function buildPlan(ctx: TermContext, typedEnv: string[]): ClonePlan {
  const lines: string[] = [];
  const summary: string[] = [];
  let env: string[] = [];
  const nested = ctx.nested;
  const launcher = nested ? nested.launcher.map(shq).join(' ') : '';
  if (launcher) summary.push(t('login: {0}', nested!.launcher.join(' ')));
  if (ctx.cwd) {
    lines.push(`cd ${shq(ctx.cwd)}`);
    summary.push(t('folder {0}', ctx.cwd));
  }
  const e = ctx.env ?? {};
  if (e.VIRTUAL_ENV) {
    env = [`. ${shq(e.VIRTUAL_ENV + '/bin/activate')}`];
    summary.push(t('venv {0}', e.VIRTUAL_ENV));
  } else if (e.CONDA_DEFAULT_ENV) {
    env = [`conda activate ${shq(e.CONDA_DEFAULT_ENV)}`];
    summary.push(t('conda {0}', e.CONDA_DEFAULT_ENV));
  } else if (typedEnv.length) {
    env = typedEnv;
    summary.push(t('the environment you activated in this terminal'));
  }
  lines.push(...env);
  const fg = ctx.fg;
  const comm = (ctx.fg_comm ?? '').trim();
  if (fg?.length && !fg[0].startsWith('-') && !SHELLS.has(comm) && !SHELLS.has(fg[0].split('/').pop() ?? '')) {
    lines.push(fg.map(shq).join(' '));
    summary.push(t('running: {0}', fg.join(' ')));
  }
  const prog = (fg?.[0] ?? '').split('/').pop() ?? '';
  if (launcher) {
    if (ctx.root) lines.unshift(launcher);
    else {
      // su / sudo / ssh as an ordinary user ask for a password: nothing may be typed after the launcher
      summary.push(t('next (folder, environment, program) are typed manually after the password'));
      lines.splice(0, lines.length, launcher);
    }
  }
  return { prefill: !FULLSCREEN.has(prog) && !FULLSCREEN.has(comm), lines, env, summary };
}

/** Ask the user what to type into the copy. Resolves to the lines, or null for "cancel". */
function confirmPlan(ctx: TermContext, plan: ClonePlan): Promise<{ lines: string[] } | null> {
  return modal<{ lines: string[] } | null>((close) => {
    const ta = h('textarea', { rows: '5', spellcheck: 'false', 'data-testid': 'clone-lines' }) as HTMLTextAreaElement;
    ta.value = plan.lines.join('\n');
    const remember = h('input', { type: 'checkbox', 'data-testid': 'clone-remember' }) as HTMLInputElement;
    const done = async (lines: string[] | null) => {
      // saved before the dialog closes: the next Ctrl+Shift+D must already see the new mode
      if (remember.checked && lines) await updateSettings({ clone_mode: lines.length ? 'auto' : 'view' }).catch(() => undefined);
      close(lines ? { lines } : null);
    };
    const found = ctx.found
      ? plan.summary.length
        ? t('Found on the server: {0}.', plan.summary.join(' · '))
        : t('The shell was found: it is at the prompt in the home folder, nothing to repeat.')
      : t('Could not determine the state of the terminal: {0}', ctx.reason ?? '');
    return h(
      'form',
      { role: 'dialog', 'data-testid': 'clone-dialog', class: 'wide', onsubmit: (e) => (e.preventDefault(), void done(ta.value.split('\n').map((s) => s.trim()).filter(Boolean))) },
      h('h3', {}, t('Duplicate terminal')),
      h('p', {}, found),
      h('p', { class: 'muted' }, t('These commands will be typed into the copy, one per line. You can change or remove them. The state of the running program (its internal data) is not copied: it will start again.')),
      ta,
      h('label', { class: 'check' }, remember, ' ' + t('Do not ask again (can be restored in Settings)')),
      h(
        'div',
        { class: 'row end wrap' },
        h('button', { type: 'button', onclick: () => close(null), 'data-testid': 'clone-cancel' }, t('Cancel')),
        h('button', { type: 'button', onclick: () => void done([]), 'data-testid': 'clone-view' }, t('Output only, no commands')),
        h('button', { type: 'submit', class: 'primary', 'data-testid': 'clone-ok' }, t('Duplicate')),
      ),
    );
  });
}

/** Should the copy show the output of the source above its new shell? Not for a full-screen program: its screen is a
 * picture of one moment. Known at once, from the screen and from the last command typed (the server is asked later). */
export function wantsPrefill(src: TerminalView): boolean {
  const prog = (src.lastCommand.split(/\s+/)[0] ?? '').split('/').pop() ?? '';
  return !src.inAltScreen && !FULLSCREEN.has(prog);
}

export interface CloneWatch {
  /** The copy was closed (or is not needed): stop waiting and ask for nothing more. */
  cancel(): void;
}

/**
 * The copy is already open. Here the commands for it are found out in the background and typed in when they are
 * known: the source is given a moment to finish what the user typed into it (`settled`), the server is asked (it
 * waits itself for a shell that is still logging in), and then the commands are typed or, in the “ask” mode, shown.
 * Nothing is typed when the user already typed in the copy, when the copy or the source is closed.
 */
export function watchClone(src: TerminalView, copy: TerminalView): CloneWatch {
  const token = Math.random().toString(36).slice(2) + Date.now().toString(36);
  let cancelled = false;
  const gone = () => cancelled || copy.isDisposed || src.isDisposed || copy.typedSomething;
  void (async () => {
    const mode = getSettings().clone_mode;
    if (mode === 'view' || !src.id) return;
    await src.settled();
    if (gone()) return;
    let ctx: TermContext;
    try {
      ctx = await Promise.race([
        api.termContext(src.id, token),
        new Promise<never>((_, rej) => setTimeout(() => rej(new Error(t('the server takes too long to respond'))), 25_000)),
      ]);
    } catch (e) {
      if (gone()) return;
      ctx = { found: false, reason: e instanceof ApiError ? e.message : String(e) };
      if (mode === 'auto') toast(t('Copy without commands: {0}', ctx.reason));
    }
    if (gone() || (ctx as TermContext & { cancelled?: boolean }).cancelled) return;
    const plan = buildPlan(ctx, src.envCommands);
    if (mode === 'auto' || (!plan.lines.length && ctx.found)) {
      copy.setStartup(plan.lines, plan.env);
      return;
    }
    const r = await confirmPlan(ctx, plan);
    if (r === null || gone()) return;
    copy.setStartup(r.lines, plan.env);
  })();
  return {
    cancel: () => {
      cancelled = true;
      void api.termContextCancel(token).catch(() => undefined);
    },
  };
}
