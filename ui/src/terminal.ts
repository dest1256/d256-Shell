// Terminal view: xterm.js attached to a backend PTY session (system ssh).
import { SearchAddon } from '@xterm/addon-search';
import { SerializeAddon } from '@xterm/addon-serialize';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { WebLinksAddon } from '@xterm/addon-web-links';
import { WebglAddon } from '@xterm/addon-webgl';
import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
import { api, ApiError, inTauri, termStream } from './api';
import { watchPrompts } from './connect';
import { h, modal, toast } from './dom';
import { icon } from './icons';
import { schemeById } from './schemes';
import { getSettings, onSettings, updateSettings } from './settings';
import type { Settings } from './api';
import { decimal, t } from './i18n';
import { isMobile, monoFont } from './platform';

export type TermState = 'busy' | 'ok' | 'off';

/** How long a terminal that may stay silent is waited for. */
const SILENCE_MS = 20_000;
/** Servers already told that their port forwarding does not work with the built-in terminal (once per program run). */
const forwardingTold = new Set<string>();
/** The output without its complete escape sequences (ConPTY sends some at once); an unfinished one stays at the end. */
const withoutEscapes = (s: string) => s.replace(/\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|\x1b[^[\]]/g, '');
/** Is there anything to read before the unfinished sequence? */
const readable = (s: string) => /[^\s\x00-\x1f\x7f]/.test(s.split('\x1b')[0]);

export interface TerminalHooks {
  /** Esc after the session ended: close the tab. */
  onClose: () => void;
  onState: (s: TermState) => void;
  /** Which client runs this SSH terminal (for the badge of the tab). */
  onEngine?: (engine: 'openssh' | 'builtin') => void;
  /** The shell ended (before the message in the terminal). */
  onExit?: (code: number) => void;
  /** The user started the terminal again (Enter after it ended, or from the menu). */
  onRestart?: () => void;
}

const enc = new TextEncoder();

async function openLink(uri: string): Promise<void> {
  if (inTauri) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(uri);
  } else {
    window.open(uri, '_blank', 'noopener,noreferrer');
  }
}

export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text;
    document.body.append(ta);
    ta.select();
    document.execCommand('copy');
    ta.remove();
  }
}

/**
 * Confirmation for multi-line / very large pastes: they may execute as commands. The text is shown in an editable
 * box (remove a dangerous line, fix a command) and what is left is what gets pasted. null = cancelled.
 */
async function confirmPaste(text: string, lines: number): Promise<string | null> {
  const count = (str: string) => {
    const n = str.split(/\r\n|\r|\n/).length;
    const size = str.length > 1024 ? `${decimal(str.length / 1024, 1)} KB` : t('{0} chars', str.length);
    return { n, size };
  };
  const r = await modal<string | null>((close) => {
    const ta = h('textarea', { class: 'paste-edit', 'data-testid': 'paste-text', spellcheck: 'false', rows: String(Math.min(14, Math.max(5, lines + 1))), wrap: 'off', 'aria-label': t('Pasted text') }) as HTMLTextAreaElement;
    ta.value = text;
    const title = h('h3', {}, lines > 1 ? t('Paste {0} lines?', lines) : t('Paste a large fragment?'));
    const warn = h('p', { class: 'warn', 'data-testid': 'paste-warning' }, t('The pasted text may run as commands ({0}). It can be edited.', count(text).size));
    const done = () => close(ta.value.length ? ta.value : null);
    ta.addEventListener('input', () => {
      const c = count(ta.value);
      title.textContent = c.n > 1 ? t('Paste {0} lines?', c.n) : t('Paste text?');
      warn.textContent = t('The pasted text may run as commands ({0}). It can be edited.', c.size);
    });
    ta.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) (e.preventDefault(), done());
    });
    queueMicrotask(() => {
      ta.focus();
      ta.setSelectionRange(ta.value.length, ta.value.length);
    });
    return h(
      'div',
      { role: 'alertdialog', class: 'wide', 'data-testid': 'paste-confirm' },
      title,
      warn,
      ta,
      h(
        'div',
        { class: 'row end wrap' },
        isMobile ? null : h('span', { class: 'muted small paste-hint' }, 'Ctrl+Enter pastes'),
        h('button', { onclick: () => close(null), 'data-testid': 'paste-cancel' }, t('Cancel')),
        // a phone: the lines joined into one command that is not run yet
        isMobile && lines > 1 ? h('button', { 'data-testid': 'paste-join', onclick: () => close(ta.value.split(/\r\n|\r|\n/).map((l) => l.trim()).filter(Boolean).join('; ')) }, t('Into one line')) : null,
        h('button', { class: 'primary', onclick: done, 'data-testid': 'paste-ok' }, t('Paste')),
      ),
    );
  });
  return r;
}

/**
 * The phone keyboard. It types into xterm's hidden field, and xterm's own reading of that field fails there twice:
 * - what it has sent stays in the field (a space, a capital letter, composed words); the keyboard sees a word, takes it
 *   up again as its composition, and it is sent a second time;
 * - a soft key has no code (229): xterm compares the field before and after in a timer, and now and then loses a letter.
 * So here the text is taken from the input events, one sending for each, and nothing sent stays in the field. The
 * keyboard is asked for no suggestions (`autocomplete="off"` is what Android's web view turns into that; the
 * application adds "do not learn the words"). One line break always stays in the field: in an empty one Backspace changes
 * nothing and reaches nobody. No keyboard takes a line break for a word.
 * A composition (Japanese, voice typing) is xterm's, which sends the word when it ends.
 * xterm's handling of code 229 is turned off by the caller (`onKey`).
 */
function phoneKeyboard(field: HTMLTextAreaElement, around: HTMLElement, send: (data: string) => void): void {
  field.setAttribute('autocomplete', 'off');
  const REST = '\n';
  let composing = false;
  /** A key with its own code is held: what it puts into the field was already sent by xterm. */
  let sentByKey = false;
  const reset = () => {
    if (!composing && field.value !== REST) field.value = REST;
  };
  // after the event and what xterm does with it in zero timeouts (a composition that ends)
  const resetLater = () => void window.setTimeout(reset, 0);
  field.addEventListener('compositionstart', () => (composing = true));
  // A focus taken away ends the composition and empties the field before xterm has read the word from it.
  let ended = '';
  field.addEventListener('compositionend', (e) => {
    composing = false;
    ended = e.data;
    window.setTimeout(() => (ended = ''), 0);
    resetLater();
  });
  field.addEventListener('blur', () => {
    if (ended) send(ended);
    ended = '';
  });
  for (const type of ['focus', 'paste']) field.addEventListener(type, resetLater);
  field.addEventListener('keyup', () => ((sentByKey = false), resetLater()));
  field.addEventListener(
    'keydown',
    (e) => {
      sentByKey = e.keyCode !== 229;
      if (!sentByKey || [16, 17, 18, 20].includes(e.keyCode)) return;
      // A key with its own code ends a composition in xterm, which sends the word at once and would send it again at
      // the keyboard's compositionend. xterm also empties the field on Enter and Ctrl+C: this runs after it.
      composing = false;
      reset();
    },
    true,
  );
  // on the element around the field: before xterm's listener on the field itself, which must not see these events
  around.addEventListener(
    'input',
    (e) => {
      const ev = e as InputEvent;
      if (ev.target !== field) return;
      if (composing || ev.isComposing || ev.inputType === 'insertCompositionText') return;
      ev.stopPropagation();
      if (!sentByKey) {
        if (ev.inputType.startsWith('delete')) send('\x7f');
        else if (ev.inputType === 'insertLineBreak' || ev.inputType === 'insertParagraph') send('\r');
        else if (ev.data) send(ev.data.replace(/\r?\n/g, '\r'));
      }
      resetLater();
    },
    true,
  );
  reset();
}

export class TerminalView {
  readonly el: HTMLElement;
  private host: HTMLElement;
  private prefill: string | null;
  /** Lines to type into the shell of a copy once it is ready (folder, virtualenv, foreground program). */
  private startup: string[] = [];
  private startupTimer = 0;
  private startedAt = 0;
  private lastOutput = 0;
  /** Runs while a terminal that may stay silent has shown nothing and asked nothing. */
  private silenceTimer = 0;
  private typedByUser = false;
  /** The last line the user submitted (to tell a full-screen program before the server says anything). */
  private lastCmd = '';
  /** Time of the last real key press or paste (see `onInput`). */
  private lastUserInput = -1000;
  /** Last virtualenv activation typed in this terminal (heuristic for an idle shell, see `track`). */
  envCommands: string[] = [];
  private line = '';
  private lineDirty = false;
  private searchBar: HTMLElement;
  private searchInput: HTMLInputElement;
  readonly term: Terminal;
  private fit = new FitAddon();
  private search = new SearchAddon();
  private serializer = new SerializeAddon();
  private termId: string | null = null;
  private stopStream: (() => void) | null = null;
  private stopPrompts: (() => void) | null = null;
  private exited = true;
  /** Counts the starts of the backend terminal: events of an earlier one (stopped by a restart) are ignored. */
  private gen = 0;
  private starting = false;
  private disposed = false;
  private wheelAcc = 0;
  private pending: Uint8Array[] = [];
  private flushing = false;
  private raf = 0;
  private fontSave: number | undefined;
  private unsub: () => void;
  /** What the folders of the server and the server itself set for the terminal (font, scheme, scrollback, cursor). */
  private over: Partial<Settings> = {};
  /** Name of the server, for a question asked while ssh logs in. */
  private label: string | undefined;
  /** Set for a local shell / script: no SSH session behind this terminal. */
  private local: { profile?: string; script?: string } | null;

  constructor(
    private sessionId: string,
    private serverId: string | undefined,
    private hooks: TerminalHooks,
    opts: { over?: Partial<Settings>; prefill?: string; testid?: string; startup?: string[]; env?: string[]; local?: { profile?: string; script?: string }; label?: string } = {},
  ) {
    this.local = opts.local ?? null;
    this.label = opts.label;
    this.over = opts.over ?? {};
    this.host = h('div', { class: 'term-host', 'data-testid': opts.testid ?? 'terminal' });
    this.prefill = opts.prefill ?? null;
    this.startup = opts.startup ?? [];
    this.envCommands = opts.env ?? [];
    const s = this.eff();
    this.term = new Terminal({
      allowProposedApi: true,
      fontFamily: monoFont(s.font_family),
      fontSize: s.font_size,
      cursorStyle: s.cursor_style,
      cursorBlink: true,
      scrollback: s.scrollback,
      theme: schemeById(s.scheme).theme,
      macOptionIsMeta: true,
      convertEol: false,
    });
    this.term.loadAddon(this.fit);
    this.term.loadAddon(this.search);
    this.term.loadAddon(this.serializer);
    this.term.loadAddon(new Unicode11Addon());
    this.term.unicode.activeVersion = '11';
    this.term.loadAddon(new WebLinksAddon((_e, uri) => void openLink(uri)));

    this.searchInput = h('input', { type: 'text', placeholder: t('Search in the output'), 'data-testid': 'term-search-input', spellcheck: 'false' }) as HTMLInputElement;
    this.searchBar = h(
      'div',
      { class: 'term-search', 'data-testid': 'term-search' },
      this.searchInput,
      h('button', { class: 'icon-btn', title: t('Previous (Shift+Enter)'), onclick: () => this.search.findPrevious(this.searchInput.value) }, icon('up', 14)),
      h('button', { class: 'icon-btn', title: t('Next (Enter)'), onclick: () => this.search.findNext(this.searchInput.value) }, icon('down', 14)),
      h('button', { class: 'icon-btn', title: t('Close (Esc)'), onclick: () => this.toggleSearch(false) }, icon('close', 12)),
    );
    this.searchBar.style.display = 'none';
    this.searchInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') (e.shiftKey ? this.search.findPrevious(this.searchInput.value) : this.search.findNext(this.searchInput.value), e.preventDefault());
      if (e.key === 'Escape') this.toggleSearch(false);
    });
    this.searchInput.addEventListener('input', () => this.search.findNext(this.searchInput.value, { incremental: true }));

    this.el = h('div', { class: 'term-wrap' }, this.host, this.searchBar);
    this.applyScheme();

    this.term.open(this.host);
    if (isMobile && this.term.textarea) phoneKeyboard(this.term.textarea, this.host, (d) => this.term.input(d, true));
    // WebGL renderer with automatic fallback to the DOM renderer (e.g. no GPU, headless). Only a terminal that is on
    // screen has one: a hidden tab gives its GPU context and glyph atlas back (each costs tens of megabytes with
    // several tabs open) and takes a new one when it is shown again.
    this.setGl(true);
    new IntersectionObserver((entries) => this.setGl(entries[entries.length - 1].isIntersecting)).observe(this.host);
    (this.host as HTMLElement & { __term?: Terminal }).__term = this.term; // handle for tests

    this.term.onData((d) => this.onInput(d));
    this.term.onBinary((d) => !this.replaying && this.send(Uint8Array.from(d, (c) => c.charCodeAt(0))));
    this.term.onResize(({ cols, rows }) => {
      if (this.termId && !this.exited) void api.termResize(this.termId, cols, rows).catch(() => undefined);
    });
    this.term.attachCustomKeyEventHandler((e) => this.onKey(e));
    // text entered through an input method (no key events) is the user typing as well
    this.host.addEventListener('beforeinput', () => (this.lastUserInput = performance.now()), true);

    // Paste: intercept to warn about multi-line text. Capture phase, before xterm's own handler.
    this.host.addEventListener(
      'paste',
      (e) => {
        e.preventDefault();
        e.stopPropagation();
        void this.paste(e.clipboardData?.getData('text') ?? '');
      },
      true,
    );
    this.host.addEventListener('contextmenu', (e) => {
      if (getSettings().right_click !== 'copy-paste') return;
      e.preventDefault();
      const sel = this.term.getSelection();
      if (sel) {
        void copyText(sel);
        this.term.clearSelection();
      } else {
        void navigator.clipboard.readText().then((t) => this.paste(t)).catch(() => toast(t('Could not read the clipboard.')));
      }
    });
    this.host.addEventListener(
      'wheel',
      (e) => {
        if (e.ctrlKey) {
          e.preventDefault();
          this.zoom(e.deltaY < 0 ? 1 : -1);
          return;
        }
        // Full-screen programs with mouse tracking (btop, htop, mc): ConPTY + ssh.exe on Windows may drop
        // mouse reports, so by default the wheel is sent as arrow keys, which these programs always understand.
        const t = this.term;
        if (getSettings().wheel_mode !== 'arrows' || this.exited || t.modes.mouseTrackingMode === 'none' || t.buffer.active.type !== 'alternate') return;
        e.preventDefault();
        e.stopPropagation();
        this.wheelAcc += e.deltaMode === 0 ? e.deltaY / 40 : e.deltaY * 3;
        const steps = Math.trunc(this.wheelAcc);
        if (!steps) return;
        this.wheelAcc -= steps;
        const arrow = (steps < 0 ? 'A' : 'B');
        const seq = (t.modes.applicationCursorKeysMode ? '\x1bO' : '\x1b[') + arrow;
        this.send(enc.encode(seq.repeat(Math.min(Math.abs(steps), 10))));
      },
      { passive: false, capture: true },
    );
    new ResizeObserver(() => this.scheduleFit()).observe(this.host);
    this.unsub = onSettings(() => this.applySettings());
  }

  // ------------------------------------------------------------ lifecycle

  async start(): Promise<void> {
    if (this.starting || this.disposed) return;
    this.starting = true;
    this.hooks.onState('busy');
    try {
      this.fitNow();
      if (this.prefill) {
        // a copy of another terminal: its screen and scrollback first, then the new shell continues below
        this.term.write(this.prefill);
        this.prefill = null;
      }
      const r = this.local?.script
        ? await api.scriptRun(this.local.script, this.term.cols, this.term.rows)
        : this.local
          ? await api.localOpen(this.local.profile ?? '', this.term.cols, this.term.rows)
          : await api.termOpen(this.sessionId, this.term.cols, this.term.rows);
      const gen = ++this.gen;
      if ('engine' in r && (r.engine === 'openssh' || r.engine === 'builtin')) this.hooks.onEngine?.(r.engine);
      this.termId = r.term_id;
      this.exited = false;
      this.startedAt = Date.now();
      this.armStartup();
      // askpass may ask questions (2FA code, a second password) while ssh logs in
      this.stopPrompts?.();
      this.stopPrompts = this.local ? null : watchPrompts(r.term_id, { serverId: this.serverId, server: this.serverId, label: this.label, maxMs: 120_000, onAsk: () => this.heard() });
      this.heard();
      if ('forwarding_ignored' in r && r.forwarding_ignored && !forwardingTold.has(this.serverId ?? this.sessionId)) {
        forwardingTold.add(this.serverId ?? this.sessionId);
        toast(t('Port forwarding from the additional OpenSSH arguments does not work with the “Built-in” terminal engine. Choose “System OpenSSH” to use it.'));
      }
      if ('silence_hint' in r && r.silence_hint) {
        this.silenceTimer = window.setTimeout(() => {
          this.silenceTimer = 0;
          this.term.write(`\r\n\x1b[33m${t('No answer from ssh for 20 seconds: no output and no question. The “Built-in” terminal engine works through a jump host named in the arguments of the server (-J); it applies neither global nor other additional arguments, port forwarding among them.')}\x1b[0m\r\n`);
        }, SILENCE_MS);
      }
      this.listen(r.term_id, gen, 0);
      this.hooks.onState('ok');
    } catch (e) {
      this.exited = true;
      this.hooks.onState('off');
      const msg = e instanceof ApiError ? e.message : String(e);
      this.term.write(`\r\n\x1b[31m${msg}\x1b[0m\r\n\x1b[90m[${t('Enter retries, Esc closes the tab')}]\x1b[0m\r\n`);
    } finally {
      this.starting = false;
    }
  }

  private listen(termId: string, gen: number, reader: number): void {
    let start = '';
    this.stopStream?.();
    this.stopStream = termStream(
      termId,
      (b) => {
        if (gen !== this.gen) return;
        if (this.silenceTimer) {
          start = withoutEscapes(start + new TextDecoder().decode(b));
          if (readable(start)) this.heard();
          else start = start.slice(start.indexOf('\x1b') < 0 ? start.length : start.indexOf('\x1b'));
        }
        this.term.write(b);
        this.hooks.onState('ok');
        this.lastOutput = Date.now();
        this.armStartup();
      },
      (code) => gen === this.gen && this.onExit(code),
      reader,
    );
  }

  /** True while old output is written again: the questions a program asked then are not answered twice. */
  private replaying = false;

  /** Take over a terminal that runs on: in a page that was loaded again. Throws when it is gone. */
  async attach(termId: string): Promise<void> {
    const r = await api.termAttach(termId);
    const gen = ++this.gen;
    this.termId = termId;
    this.exited = false;
    this.startedAt = Date.now();
    this.fitNow();
    this.replaying = true;
    await new Promise<void>((done) => this.term.write(r.data, done));
    this.replaying = false;
    this.listen(termId, gen, r.reader);
    this.hooks.onState('ok');
    // a full-screen program draws itself again when the size changes
    const { cols, rows } = this.term;
    await api.termResize(termId, Math.max(2, cols - 1), rows).catch(() => undefined);
    await api.termResize(termId, cols, rows).catch(() => undefined);
  }

  /** The id of the terminal that runs here, for `attach` after the page is loaded again. */
  get running(): string | null {
    return this.exited ? null : this.termId;
  }

  /** Stop what runs in this terminal and start it again in the same place: a script is read from its file again, a
   * shell or an SSH terminal is opened anew (the screen and the scrollback are cleared). */
  async restart(): Promise<void> {
    if (this.disposed || this.starting) return;
    this.stopStream?.();
    this.stopStream = null;
    this.stopPrompts?.();
    this.stopPrompts = null;
    const id = this.termId;
    this.heard();
    this.gen++;
    this.termId = null;
    this.exited = true;
    this.pending = [];
    if (id) await api.termClose(id).catch(() => undefined);
    this.typedByUser = false;
    this.line = '';
    this.term.reset();
    await this.start();
    this.term.focus();
    if (!this.exited) this.hooks.onRestart?.();
  }

  /** Something came from this terminal, or it is over: no message about silence. */
  private heard(): void {
    window.clearTimeout(this.silenceTimer);
    this.silenceTimer = 0;
  }

  /** After a reconnect: the next start opens the terminal in the new session. */
  setSession(id: string): void {
    this.sessionId = id;
  }

  /** Changes what is typed before it is sent (the sticky Ctrl and Alt of the touch key row). */
  transform: ((data: string) => string) | null = null;

  private onExit(code: number): void {
    this.hooks.onExit?.(code);
    this.heard();
    this.exited = true;
    this.stopPrompts?.();
    this.stopPrompts = null;
    this.hooks.onState('off');
    this.term.write(`\r\n\x1b[90m[${t('Session ended, code {0}. Enter reconnects, Esc closes the tab', code)}]\x1b[0m\r\n`);
  }

  /** The tab became visible: refit and focus. */
  /** Screen + scrollback as escape sequences (colours kept) to pre-fill a copy of this terminal. The alternate
   * screen and mouse modes are left out: a copy must not start inside a half-drawn full-screen program. */
  snapshot(): string {
    return this.serializer.serialize({ excludeAltBuffer: true, excludeModes: true });
  }

  private gl: WebglAddon | null = null;
  private setGl(on: boolean): void {
    if (this.disposed) return;
    if (!on) {
      this.gl?.dispose();
      this.gl = null;
      this.host.dataset.gl = '0';
      return;
    }
    // Not on a phone: in the WebView the glyphs of the WebGL atlas came out broken (seen on the emulator), and the
    // DOM renderer draws the same text with the same colours
    if (this.gl || isMobile) return;
    try {
      const gl = new WebglAddon();
      gl.onContextLoss(() => {
        gl.dispose();
        if (this.gl === gl) this.gl = null;
        this.host.dataset.gl = '0';
      });
      this.term.loadAddon(gl);
      this.gl = gl;
      this.host.dataset.gl = '1'; // (read by the tests)
    } catch {
      /* DOM renderer stays */
    }
  }

  show(): void {
    this.scheduleFit();
    setTimeout(() => this.term.focus(), 0);
  }

  dispose(): void {
    this.disposed = true;
    window.clearTimeout(this.startupTimer);
    this.heard();
    this.unsub();
    this.stopStream?.();
    this.stopPrompts?.();
    if (this.termId) void api.termClose(this.termId).catch(() => undefined);
    this.gl = null;
    this.term.dispose();
  }

  // ------------------------------------------------------------ input

  /** The id of the backend terminal (null before it is opened). */
  get id(): string | null {
    return this.termId;
  }

  /**
   * Follow what the user types, line by line, only to notice virtualenv activation (an idle shell keeps no trace
   * of it on the server). Anything that makes the real line uncertain (Tab completion, arrows, paste) is ignored.
   */
  private track(d: string): void {
    if (d.length > 1 && d.startsWith('\x1b')) {
      this.lineDirty = true;
      return;
    }
    for (const ch of d) {
      if (ch === '\r' || ch === '\n') {
        if (this.line.trim()) this.lastCmd = this.line.trim();
        if (!this.lineDirty) this.noteEnvCommands(this.line.trim());
        this.line = '';
        this.lineDirty = false;
      } else if (ch === '\x7f' || ch === '\b') this.line = this.line.slice(0, -1);
      else if (ch === '\x15' || ch === '\x03' || ch === '\x04') {
        this.line = '';
        this.lineDirty = false;
      } else if (ch < ' ') this.lineDirty = true;
      else this.line += ch;
    }
  }

  /**
   * `cd ~/App && source .venv/bin/activate` in one line is common: look at every command of the line. A `cd` just
   * before the activation is kept with it, because the path of the activation script is usually relative to it.
   */
  private noteEnvCommands(line: string): void {
    let lastCd: string | null = null;
    for (const seg of line.split(/\s*(?:&&|;)\s*/)) {
      if (/^cd(\s|$)/.test(seg)) lastCd = seg;
      else if (/^(source|\.)\s+\S*activate\S*\s*$/.test(seg) || /^(conda|mamba|micromamba)\s+activate\b/.test(seg)) {
        this.envCommands = lastCd && !seg.startsWith('conda') ? [lastCd, seg] : [seg];
      } else if (/^(deactivate|(conda|mamba|micromamba)\s+deactivate)\s*$/.test(seg)) this.envCommands = [];
    }
  }

  get lastCommand(): string {
    return this.lastCmd;
  }
  /** A full-screen program (an alternate screen) is showing. */
  get inAltScreen(): boolean {
    return this.term.buffer.active.type === 'alternate';
  }
  /** The user typed in this terminal (as opposed to answers of the terminal to the shell's queries). */
  get typedSomething(): boolean {
    return this.typedByUser;
  }
  get isDisposed(): boolean {
    return this.disposed;
  }

  /** Wait until the shell of this terminal has shown its first output and then been quiet for a moment (what the user
   * typed while it was starting has run by then). Never longer than `maxMs`. */
  async settled(maxMs = 12_000): Promise<void> {
    const t0 = Date.now();
    while (!this.disposed && Date.now() - t0 < maxMs && (this.lastOutput === 0 || Date.now() - this.lastOutput < 500)) {
      await new Promise((r) => setTimeout(r, 100));
    }
  }

  /** Commands for the new shell of a copy, found later than the copy was opened. Ignored (false) when the user already
   * typed in it, it closed or ended: what the user does wins. */
  setStartup(lines: string[], env: string[]): boolean {
    if (this.typedByUser || this.exited || this.disposed) return false;
    this.envCommands = env;
    this.startup = lines;
    if (lines.length && this.termId) this.armStartup();
    return true;
  }

  /** Type the startup lines once the new shell has finished printing its banner and prompt. */
  private armStartup(): void {
    if (!this.startup.length) return;
    window.clearTimeout(this.startupTimer);
    const waited = Date.now() - this.startedAt;
    // quiet for 500 ms = the prompt is there; never wait longer than 12 s
    this.startupTimer = window.setTimeout(() => void this.runStartup(), waited > 12_000 ? 0 : 500);
  }

  /** Wait until the terminal printed nothing for `quietMs` (at most `maxMs`). */
  private async waitQuiet(quietMs: number, maxMs: number): Promise<void> {
    const t0 = Date.now();
    while (Date.now() - this.lastOutput < quietMs && Date.now() - t0 < maxMs) await new Promise((r) => setTimeout(r, 100));
  }

  private async runStartup(): Promise<void> {
    const lines = this.startup;
    this.startup = [];
    if (!lines.length || this.typedByUser || this.exited || this.disposed) return; // the user already took over: do not mix
    for (const l of lines) {
      // after `su -` or a slow profile the shell needs a moment before it can take the next line
      await this.waitQuiet(400, 6000);
      if (this.typedByUser || this.exited || this.disposed) return;
      this.send(enc.encode(l + '\r'));
      await new Promise((r) => setTimeout(r, 150)); // let the echo start, so that "quiet" is measured after it
    }
  }

  private onInput(d: string): void {
    if (this.replaying) return;
    if (this.transform) d = this.transform(d);
    if (this.exited) {
      if (this.starting) return;
      if (d === '\r') void this.start().then(() => void (this.exited || this.hooks.onRestart?.()));
      else if (d === '\x1b') this.hooks.onClose();
      return;
    }
    // xterm also answers the shell's own queries (e.g. BusyBox asks for the cursor position at start) through
    // onData: those are not the user typing and must neither stop the startup commands nor be tracked as a line
    if (performance.now() - this.lastUserInput < 80) {
      this.typedByUser = true;
      this.track(d);
    }
    this.send(enc.encode(d));
  }

  /** Type a line into the shell as if the user typed it (the caller has shown it and got a confirmation). False when the
   * terminal is not running. */
  typeLine(text: string): boolean {
    if (!this.termId || this.exited) return false;
    this.send(enc.encode(text + '\r'));
    return true;
  }

  /** Input is queued and sent strictly in order (IPC calls may otherwise overtake each other). */
  private send(b: Uint8Array): void {
    if (!this.termId || this.exited) return;
    this.pending.push(b);
    if (!this.flushing) void this.flush();
  }

  private async flush(): Promise<void> {
    this.flushing = true;
    try {
      while (this.pending.length && this.termId) {
        const parts = this.pending.splice(0);
        const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
        let o = 0;
        for (const p of parts) (all.set(p, o), (o += p.length));
        await api.termWrite(this.termId, all).catch(() => undefined);
      }
    } finally {
      this.flushing = false;
    }
  }

  async paste(text: string): Promise<void> {
    if (!text || this.exited) return;
    const s = getSettings();
    const lines = text.split(/\r\n|\r|\n/).length;
    if (lines >= s.paste_warn_lines || text.length > s.paste_warn_bytes) {
      const edited = await confirmPaste(text, lines);
      if (edited === null) {
        this.term.focus();
        return;
      }
      text = edited; // the user may have changed it
    }
    this.lastUserInput = performance.now();
    this.term.paste(text); // honours bracketed paste mode
    this.term.focus();
  }

  private onKey(e: KeyboardEvent): boolean {
    if (e.type !== 'keydown') return true;
    if (isMobile && e.keyCode === 229) return false; // a soft key: read from the input event (`phoneKeyboard`)
    if (!['Shift', 'Control', 'Alt', 'Meta', 'CapsLock'].includes(e.key)) this.lastUserInput = performance.now();
    const k = e.key.toLowerCase();
    if (e.ctrlKey && e.shiftKey && !e.altKey) {
      if (k === 'c') {
        const sel = this.term.getSelection();
        if (sel) void copyText(sel);
        return false;
      }
      if (k === 'v') {
        void navigator.clipboard.readText().then((t) => this.paste(t)).catch(() => toast(t('Could not read the clipboard.')));
        return false;
      }
      if (k === 'f') {
        this.toggleSearch(true);
        return false;
      }
      // application shortcuts (handled by the shell): let them bubble
      if (['t', 'w', 'b', 'd'].includes(k)) return false;
    }
    if (e.ctrlKey && !e.shiftKey && !e.altKey) {
      if (e.key === '=' || e.key === '+') return (this.zoom(1), false);
      if (e.key === '-') return (this.zoom(-1), false);
      if (e.key === '0') return (this.zoomReset(), false);
      if (e.key === 'Tab') return false; // tab switching
      // Ctrl+C, Ctrl+W, Ctrl+B, Ctrl+T ... go to the server unchanged (readline, tmux, ^C)
    }
    return true;
  }

  // ------------------------------------------------------------ view

  private toggleSearch(on: boolean): void {
    this.searchBar.style.display = on ? 'flex' : 'none';
    if (on) {
      this.searchInput.focus();
      this.searchInput.select();
    } else {
      this.search.clearDecorations();
      this.term.focus();
    }
  }

  private zoom(delta: number): void {
    const n = Math.max(6, Math.min(48, this.term.options.fontSize! + delta));
    this.term.options.fontSize = n;
    this.scheduleFit();
    window.clearTimeout(this.fontSave);
    // a size set for the server/folder is not the general one: the zoom then lasts for this terminal only
    if (this.over.font_size === undefined) this.fontSave = window.setTimeout(() => void updateSettings({ font_size: n }).catch(() => undefined), 500);
  }

  private zoomReset(): void {
    this.term.options.fontSize = this.over.font_size ?? 14;
    this.scheduleFit();
    if (this.over.font_size === undefined) void updateSettings({ font_size: 14 }).catch(() => undefined);
  }

  private applyScheme(): void {
    const t = schemeById(this.eff().scheme).theme;
    this.el.style.background = t.background ?? '#000';
  }

  /** The general settings with this server's overrides on top. */
  private eff(): Settings {
    return { ...getSettings(), ...this.over };
  }

  /** The overrides of the server or its folders changed: apply them. */
  setOverrides(o: Partial<Settings>): void {
    if (this.disposed || JSON.stringify(o) === JSON.stringify(this.over)) return;
    this.over = o;
    this.applySettings();
  }

  private applySettings(): void {
    const s = this.eff();
    const o = this.term.options;
    o.fontFamily = monoFont(s.font_family);
    if (o.fontSize !== s.font_size) o.fontSize = s.font_size;
    o.cursorStyle = s.cursor_style;
    o.scrollback = s.scrollback;
    o.theme = schemeById(s.scheme).theme;
    this.applyScheme();
    this.scheduleFit();
  }

  private scheduleFit(): void {
    if (this.raf) return;
    this.raf = requestAnimationFrame(() => {
      this.raf = 0;
      this.fitNow();
    });
  }

  private fitNow(): void {
    if (this.disposed || this.host.clientWidth < 20 || this.host.clientHeight < 20) return; // hidden tab
    try {
      this.fit.fit();
    } catch {
      /* not laid out yet */
    }
  }

  /** Visible text of the whole buffer (tests and diagnostics). */
  bufferText(): string {
    const b = this.term.buffer.active;
    const out: string[] = [];
    for (let i = 0; i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? '');
    return out.join('\n');
  }
}

