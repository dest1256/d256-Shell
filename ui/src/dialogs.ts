import { exportFlow, importFlow } from './exchange';
import { icon } from './icons';
import { isMobile, reloadForLanguage } from './platform';
import { api, ServerView, Settings, SshInfo } from './api';
import { connectFlow } from './connect';
import { clear, h, modal, toast } from './dom';
import { SCHEMES } from './schemes';
import { APP_THEMES, applyTheme, themeName } from './themes';
import { getSettings, updateSettings } from './settings';
import { aboutDialog, aboutText } from './about';
import { native } from './native';
import { pwField, errText } from './util';
import { applyLanguage, LANGUAGES, t, tm } from './i18n';
import { fetchLatest, openRelease } from './updates';
import type { Sample } from './monitor';
import { sourceNow } from './winsource';
import { exportSettings, importSettings, layerPanel, resetSections, searchResults } from './layers';
import { confirmCommandsOff } from './commandsoff';

export async function serverForm(existing?: ServerView, kind: 'ssh' | 'sftp' = 'ssh'): Promise<boolean> {
  /** A connection for files only: no terminal, no ssh arguments. */
  const sftpOnly = (existing?.kind ?? kind) === 'sftp';
  const f = (id: string, label: string, value = '', type = 'text') =>
    h('label', {}, label, h('input', { id, type, value, 'data-testid': id, autocomplete: 'off' }));
  const val = (id: string) => (document.getElementById(id) as HTMLInputElement).value;
  const err = h('div', { class: 'error', 'data-testid': 'form-error' });
  let pwShown = false;

  const res = await modal<boolean>((close) => {
    const pwInput = h('input', {
      id: 'f-password',
      type: 'password',
      'data-testid': 'f-password',
      autocomplete: 'new-password',
      placeholder: existing?.has_password ? t('•••••••• (do not change)') : '',
    }) as HTMLInputElement;
    const eye = h(
      'button',
      {
        type: 'button',
        class: 'btn',
        'data-testid': 'eye',
        onclick: async () => {
          pwShown = !pwShown;
          if (pwShown && existing && !pwInput.value) {
            pwInput.value = (await api.getPassword(existing.id).catch(() => null)) ?? '';
          }
          pwInput.type = pwShown ? 'text' : 'password';
          eye.textContent = pwShown ? t('Hide') : t('Show');
        },
      },
      t('Show'),
    );
    // private key login (like "Use private key" in MobaXterm): a checkbox, the key file and, if wanted, its passphrase
    const useKey = h('input', { type: 'checkbox', 'data-testid': 'f-usekey' }) as HTMLInputElement;
    useKey.checked = !!existing?.key_path || !!existing?.has_key_data;
    const keyPath = h('input', { id: 'f-keypath', type: 'text', 'data-testid': 'f-keypath', value: existing?.key_path ?? '', spellcheck: 'false', placeholder: t('Private key file (id_ed25519, id_rsa, *.pem)'), autocomplete: 'off' }) as HTMLInputElement;
    const keyPass = h('input', { id: 'f-keypass', type: 'password', 'data-testid': 'f-keypass', autocomplete: 'new-password', placeholder: existing?.has_key_passphrase ? t('•••••••• (do not change)') : t('Key passphrase (optional)') }) as HTMLInputElement;
    // the key can also live inside the program: its text is kept encrypted in the vault (never shown again)
    const keyText = h('textarea', { id: 'f-keytext', 'data-testid': 'f-keytext', class: 'key-text', rows: '4', spellcheck: 'false', autocomplete: 'off', placeholder: existing?.has_key_data ? t('A key is stored in the vault (encrypted). Paste another one to replace it.') : t('…or paste the private key here (-----BEGIN … PRIVATE KEY-----)') }) as HTMLTextAreaElement;
    const keyNote = h('p', { class: 'muted small', 'data-testid': 'key-stored-note' }, existing?.has_key_data ? t('The key is kept inside the program, encrypted with the vault.') : '');
    keyText.addEventListener('input', () => {
      if (keyText.value.trim()) keyPath.value = ''; // a file and a pasted key never mix
    });
    keyPath.addEventListener('input', () => {
      if (keyPath.value.trim()) keyText.value = '';
    });
    const browse = h('button', { type: 'button', class: 'btn', 'data-testid': 'f-keybrowse', onclick: async () => {
      const [p] = await native.pick('files');
      if (p) {
        keyPath.value = p;
        keyText.value = '';
        useKey.checked = true;
        syncKey();
      }
    } }, t('Browse…'));
    const load = h('button', { type: 'button', class: 'btn', 'data-testid': 'f-keyload', title: t('Read the key from a file and keep it inside the program, encrypted in the vault'), onclick: async () => {
      const [p] = await native.pick('files');
      if (!p) return;
      err.textContent = '';
      try {
        keyText.value = await api.keyRead(p);
        // the phone gave a copy of the key file: it does not stay in the app
        if (isMobile) await (await import('./mobile/native')).native('discard', { paths: [p] });
        keyPath.value = '';
        useKey.checked = true;
        syncKey();
      } catch (e) {
        err.textContent = errText(e);
      }
    } }, t('Load into the vault…'));
    const keyBox = h('div', { class: 'col key-box', 'data-testid': 'key-box' }, isMobile ? null : h('div', { class: 'row' }, keyPath, browse), h('div', { class: 'row' }, h('span', { class: 'muted small grow' }, isMobile ? t('The key is kept inside the program, encrypted with the vault.') : t('The file stays where it is. Or take the key into the program:')), load), keyText, keyNote, keyPass, h('p', { class: 'muted small' }, t('PuTTY files (.ppk) are not supported: export the key to OpenSSH format. The password, if given, is used only if the server rejects the key.')));
    const syncKey = () => (keyBox.style.display = useKey.checked ? '' : 'none');
    useKey.addEventListener('change', syncKey);
    syncKey();
    // tabs: the connection and (for a saved server) its own settings, which override those of its folders
    const srvSettings = h('div', { 'data-testid': 'srv-pane-settings', style: 'display:none' });
    const showPane = (settings: boolean) => {
      (document.getElementById('srv-pane-conn') as HTMLElement).style.display = settings ? 'none' : '';
      srvSettings.style.display = settings ? '' : 'none';
      srvTabs.querySelectorAll('button').forEach((b, i) => b.classList.toggle('on', (i === 1) === settings));
      if (settings && !srvSettings.firstChild) srvSettings.append(layerPanel('host', existing!.id));
    };
    const srvTabs = existing
      ? h('div', { class: 'set-tabs', role: 'tablist' }, h('button', { type: 'button', class: 'set-tab on', role: 'tab', 'data-testid': 'srv-tab-conn', onclick: () => showPane(false) }, t('Connection')), h('button', { type: 'button', class: 'set-tab', role: 'tab', 'data-testid': 'srv-tab-settings', onclick: () => showPane(true) }, t('Settings')))
      : h('div', { style: 'display:none' });
    const save = async () => {
      err.textContent = '';
      try {
        const password = pwInput.value;
        await api.saveServer({
          id: existing?.id,
          name: val('f-name'),
          host: val('f-host').trim(),
          port: Number(val('f-port')),
          username: val('f-user').trim(),
          // empty field while editing => keep the stored password
          password: existing && password === '' ? undefined : password,
          kind: existing ? undefined : sftpOnly ? 'sftp' : 'ssh',
          initial_dir: val('f-dir'),
          ssh_extra_args: val('f-args'),
          // unchecked = no key (the saved passphrase is dropped by the backend)
          key_path: useKey.checked ? keyPath.value.trim() : '',
          key_passphrase: useKey.checked && keyPass.value !== '' ? keyPass.value : undefined,
          // a pasted / loaded key goes into the vault; no key or a file path removes a stored one; otherwise it stays
          key_data: !useKey.checked || keyPath.value.trim() ? '' : keyText.value.trim() ? keyText.value : undefined,
        });
        close(true);
      } catch (e) {
        err.textContent = errText(e);
      }
    };
    return h(
      'form',
      { 'data-testid': 'server-form', onsubmit: (e) => (e.preventDefault(), void save()) },
      h('h3', {}, sftpOnly ? (existing ? t('Edit SFTP connection') : t('New SFTP connection')) : existing ? t('Edit server') : t('New server')),
      srvTabs,
      h('div', { 'data-testid': 'srv-pane-conn', id: 'srv-pane-conn' },
      f('f-name', t('Name'), existing?.name),
      h('div', { class: 'row' }, f('f-host', t('Address'), existing?.host), f('f-port', t('Port'), String(existing?.port ?? 22), 'number')),
      f('f-user', t('User'), existing?.username),
      h('label', {}, t('Password'), h('div', { class: 'row' }, pwInput, eye)),
      h('label', { class: 'check' }, useKey, ' ' + t('Use a private key')),
      keyBox,
      f('f-dir', t('Start folder (optional)'), existing?.initial_dir ?? ''),
      f('f-args', t('Extra ssh arguments (optional)'), existing?.ssh_extra_args ?? ''),
      sftpOnly ? h('p', { class: 'muted small', 'data-testid': 'sftp-only-note' }, t('Files only: no terminal is opened for this connection.')) : null,
      ),
      srvSettings,
      err,
      h(
        'div',
        { class: 'row end' },
        h(
          'button',
          {
            type: 'button',
            class: 'btn left-auto',
            'data-testid': 'form-test',
            title: t('Check the SFTP login without opening a terminal'),
            onclick: async () => {
              err.textContent = '';
              const host = val('f-host').trim();
              const username = val('f-user').trim();
              const port = Number(val('f-port'));
              if (!host || !username || !port) return void (err.textContent = t('Fill in the address, port and user.'));
              const password = pwInput.value || (existing ? ((await api.getPassword(existing.id).catch(() => null)) ?? '') : '');
              // a key kept in the vault is used from the vault when nothing new was typed
              const stored = useKey.checked && !!existing?.has_key_data && !keyText.value.trim() && !keyPath.value.trim();
              const r = await connectFlow({ label: `${username}@${host}`, host, port, username, password: password || undefined, testOnly: true, serverId: stored ? existing!.id : undefined, keyPath: useKey.checked ? keyPath.value.trim() : undefined, keyData: useKey.checked && keyText.value.trim() ? keyText.value : undefined, keyPassphrase: useKey.checked && keyPass.value ? keyPass.value : undefined });
              if (r) toast(t('Connection successful: {0}@{1}', username, host));
            },
          },
          t('Test connection'),
        ),
        h('button', { type: 'button', class: 'btn', onclick: () => close(false), 'data-testid': 'form-cancel' }, t('Cancel')),
        h('button', { type: 'submit', class: 'btn primary', 'data-testid': 'form-save' }, t('Save')),
      ),
    );
  });
  return res === true;
}

export async function changeMasterDialog(): Promise<void> {
  const err = h('div', { class: 'error', 'data-testid': 'cm-error' });
  await modal<boolean>((close) => {
    const o = pwField('cm-old', t('Current master password'));
    const n1 = pwField('cm-new1', t('New master password'), 'new-password');
    const n2 = pwField('cm-new2', t('Repeat the new password'), 'new-password');
    return h(
      'form',
      {
        onsubmit: async (e) => {
          e.preventDefault();
          if (n1.value !== n2.value) return void (err.textContent = t('The passwords do not match.'));
          try {
            await api.changeMaster(o.value, n1.value);
            toast(t('Master password changed.'));
            close(true);
          } catch (x) {
            err.textContent = errText(x);
          }
        },
      },
      h('h3', {}, t('Change master password')),
      o,
      n1,
      n2,
      err,
      h(
        'div',
        { class: 'row end' },
        h('button', { type: 'button', class: 'btn', onclick: () => close(false) }, t('Cancel')),
        h('button', { type: 'submit', class: 'btn primary', 'data-testid': 'cm-ok' }, t('Edit')),
      ),
    );
  });
}

const AUTO_MODES: Array<[string, string]> = [
  ['auto', t('Automatic (askpass for ssh 8.4+, otherwise careful typing into the terminal)')],
  ['askpass', t('Only askpass (SSH_ASKPASS)')],
  ['expect', t('Only careful typing into the terminal (for old ssh)')],
  ['off', t('Do not fill in the password automatically')],
];

/** Sections of the table that each tab of the settings window shows (for "reset the section"). */
const SECTION_OF: Record<string, string[]> = { general: ['General'], appearance: ['Appearance'], terminal: ['Terminal'], files: ['Files and SFTP'], monitor: ['Monitor'], security: ['Security', 'Connection'] };

/** Settings: ssh location and password mode, terminal appearance and behaviour. */
export async function settingsDialog(): Promise<void> {
  const [info, cur] = await Promise.all([api.sshInfo().catch(() => ({ found: false }) as SshInfo), Promise.resolve(getSettings())]);
  const field = (label: string, el: HTMLElement) => h('label', {}, label, el);
  const sel = (id: string, opts: Array<[string, string]>, value: string) => {
    const s = h('select', { id, 'data-testid': id }) as HTMLSelectElement;
    for (const [v, t] of opts) s.append(h('option', { value: v, selected: v === value }, t));
    return s;
  };
  const num = (id: string, v: number) => h('input', { id, type: 'number', value: String(v), 'data-testid': id }) as HTMLInputElement;
  const text = (id: string, v: string) => h('input', { id, type: 'text', value: v, 'data-testid': id, spellcheck: 'false' }) as HTMLInputElement;

  const lang = sel('set-lang', [['auto', t('System default')], ...LANGUAGES.map((l) => [l.code, l.name] as [string, string])], cur.language);
  const profs = await api.shellProfiles().then((r) => r.profiles).catch(() => []);
  const tabsPos = sel('set-tabs', [['top', t('Top')], ['left', t('Left (vertical)')]], cur.tabs_position);
  const startup = sel('set-startup', [['home', t('Home')], ...profs.map((p) => [p.id, p.name] as [string, string])], cur.startup_profile);
  const sshPath = text('set-ssh-path', cur.ssh_path);
  sshPath.placeholder = t('empty: detect automatically');
  const mode = sel('set-auto', AUTO_MODES, cur.auto_password);
  const engine = sel('set-engine', [['auto', t('Automatic')], ['openssh', t('System OpenSSH')], ['builtin', t('Built-in')]], cur.terminal_engine);
  const sftpEngine = sel('set-sftp-engine', [['auto', t('Automatic')], ['openssh', t('System OpenSSH')], ['builtin', t('Built-in')]], cur.sftp_engine);
  const monEngine = sel('set-monitor-engine', [['auto', t('Automatic')], ['openssh', t('System OpenSSH')], ['builtin', t('Built-in')]], cur.monitor_engine);
  const muxOn = h('input', { type: 'checkbox', id: 'set-ssh-multiplex', 'data-testid': 'set-ssh-multiplex' }) as HTMLInputElement;
  muxOn.checked = cur.ssh_multiplex;
  const sshArgs = text('set-ssh-args', cur.ssh_args);
  sshArgs.placeholder = '-o Compression=yes';
  // the check is the backend's (the same as for the arguments of a server); the error stays at the field and Save waits
  const sshArgsErr = h('p', { class: 'warn', 'data-testid': 'set-ssh-args-error', hidden: true });
  let sshArgsBad = false;
  const checkArgs = async (): Promise<boolean> => {
    const r = await api.sshArgsCheck(sshArgs.value.trim()).catch(() => ({ error: null }));
    sshArgsBad = !!r.error;
    sshArgsErr.textContent = r.error ? tm(r.error) : '';
    sshArgsErr.hidden = !r.error;
    sshArgs.classList.toggle('invalid', !!r.error);
    sshArgs.setAttribute('aria-invalid', r.error ? 'true' : 'false');
    return !r.error;
  };
  sshArgs.addEventListener('input', () => void checkArgs());
  // appearance: the cards set these (the program theme is previewed at once, a cancel puts the saved one back)
  let pickedScheme = cur.scheme;
  let pickedTheme = cur.app_theme;
  const themeAuto = h('input', { type: 'checkbox', id: 'set-theme-auto', 'data-testid': 'set-theme-auto' }) as HTMLInputElement;
  themeAuto.checked = cur.app_theme_auto;
  const themeMatch = h('input', { type: 'checkbox', id: 'set-theme-match', 'data-testid': 'set-theme-match' }) as HTMLInputElement;
  themeMatch.checked = cur.app_theme_match;
  const preview = () => applyTheme({ app_theme: pickedTheme, app_theme_auto: themeAuto.checked, app_theme_match: themeMatch.checked, scheme: pickedScheme });
  const themeGrid = h('div', { class: 'themes', 'data-testid': 'theme-grid' });
  const drawThemes = () => {
    clear(themeGrid);
    for (const th of APP_THEMES) {
      const [bg, chrome, , , fg, muted, accent] = th.c;
      themeGrid.append(
        h(
          'button',
          { type: 'button', class: 'theme-card' + (th.id === pickedTheme ? ' on' : ''), 'data-testid': `theme-${th.id}`, 'aria-pressed': String(th.id === pickedTheme), onclick: () => ((pickedTheme = th.id), (themeMatch.checked = false), drawThemes(), preview()) },
          h('div', { class: 'pv', style: `background:${bg}` }, h('i', { style: `background:${chrome}` }), h('b', {}, h('u', { style: `background:${fg};opacity:.8` }), h('u', { style: `background:${accent};width:45%` }), h('u', { style: `background:${muted};width:60%` }))),
          h('span', {}, themeName(th)),
        ),
      );
    }
  };
  const schemeFind = h('input', { type: 'search', class: 'scheme-find', 'data-testid': 'scheme-find', placeholder: t('Search: dark, light, nord, solarized …'), 'aria-label': t('Search: dark, light, nord, solarized …') }) as HTMLInputElement;
  const schemeGrid = h('div', { class: 'schemes', 'data-testid': 'scheme-grid' });
  const drawSchemes = () => {
    clear(schemeGrid);
    const q = schemeFind.value.trim().toLowerCase();
    for (const sc of SCHEMES.filter((x) => !q || x.name.toLowerCase().includes(q) || (q === 'light' && lightScheme(x.theme.background)) || (q === 'dark' && !lightScheme(x.theme.background)))) {
      const th = sc.theme;
      const sw = [th.red, th.green, th.yellow, th.blue, th.magenta, th.cyan, th.brightRed, th.brightGreen, th.brightYellow, th.brightBlue, th.brightMagenta, th.brightCyan];
      schemeGrid.append(
        h(
          'button',
          { type: 'button', class: 'scheme-card' + (sc.id === pickedScheme ? ' on' : ''), 'data-testid': `scheme-${sc.id}`, 'aria-pressed': String(sc.id === pickedScheme), onclick: () => ((pickedScheme = sc.id), drawSchemes(), themeMatch.checked && preview()) },
          h('div', { class: 'sc-top' }, h('b', {}, sc.name), h('small', {}, lightScheme(th.background) ? t('light') : t('dark'))),
          h('div', { class: 'sw', style: `background:${th.background}` }, ...sw.map((c) => h('i', { style: `background:${c}` }))),
        ),
      );
    }
  };
  schemeFind.addEventListener('input', drawSchemes);
  themeAuto.addEventListener('change', preview);
  themeMatch.addEventListener('change', preview);
  drawThemes();
  drawSchemes();
  const cursor = sel('set-cursor', [['bar', t('Bar')], ['block', t('Block')], ['underline', t('Underline')]], cur.cursor_style);
  const rclick = sel('set-rclick', [['copy-paste', t('Copy the selection / paste')], ['menu', t('Browser context menu')]], cur.right_click);
  const wheel = sel('set-wheel', [['arrows', t('Up/down arrows (btop, htop, mc)')], ['mouse', t('Mouse events (tmux, vim with mouse)')]], cur.wheel_mode);
  const cloneMode = sel('set-clone', [['ask', t('Show the commands and ask')], ['auto', t('Repeat the folder, environment and program at once')], ['view', t('Output only, no commands')]], cur.clone_mode);
  const size = num('set-font-size', cur.font_size);
  const scroll = num('set-scrollback', cur.scrollback);
  const family = text('set-font', cur.font_family);
  const parallel = num('set-parallel', cur.parallel_transfers);
  const dragLimit = num('set-dragout', cur.drag_out_limit_mb);
  const editLimit = num('set-editlimit', cur.editor_limit_mb);
  const autoLock = num('set-autolock', cur.auto_lock_minutes);
  const commands = h('input', { type: 'checkbox', id: 'set-commands', 'data-testid': 'set-commands' }) as HTMLInputElement;
  commands.checked = cur.server_commands;
  commands.addEventListener('change', async () => {
    if (commands.checked) return;
    // it goes off only when confirmed
    commands.checked = true;
    if (await confirmCommandsOff()) commands.checked = false;
  });
  const monInterval = num('set-mon-interval', cur.monitor_interval_ms);
  const monOn = h('input', { type: 'checkbox', id: 'set-mon', 'data-testid': 'set-mon' }) as HTMLInputElement;
  monOn.checked = cur.monitor_enabled;
  const updOn = h('input', { type: 'checkbox', id: 'set-updates', 'data-testid': 'set-updates' }) as HTMLInputElement;
  updOn.checked = cur.check_updates;
  const updMsg = h('span', { class: 'muted', 'data-testid': 'update-result' }, '');
  const updBtn = h('button', { type: 'button', 'data-testid': 'update-check', onclick: async () => {
    updMsg.textContent = t('Checking…');
    const r = await fetchLatest();
    clear(updMsg);
    if (r.state === 'current') updMsg.textContent = t('You have the latest version ({0}).', r.latest);
    else if (r.state === 'error') updMsg.textContent = t('Could not check for updates: {0}', r.message);
    else updMsg.append(t('Version {0} is available.', r.latest) + ' ', h('button', { type: 'button', class: 'link', 'data-testid': 'update-open', onclick: () => void openRelease(r.url) }, t('Release page')), r.file ? h('button', { type: 'button', class: 'link', 'data-testid': 'update-file', onclick: () => void openRelease(r.file!.url) }, t('Download {0}', r.file.name)) : '');
  } }, t('Check now'));
  const startClean = h('input', { type: 'radio', name: 'set-start', id: 'set-start-clean', 'data-testid': 'set-start-clean' }) as HTMLInputElement;
  const startRemember = h('input', { type: 'radio', name: 'set-start', id: 'set-start-remember', 'data-testid': 'set-start-remember' }) as HTMLInputElement;
  const startScripts = h('input', { type: 'checkbox', id: 'set-start-scripts', 'data-testid': 'set-start-scripts' }) as HTMLInputElement;
  startScripts.checked = cur.restore_scripts;
  const syncScripts = () => (startScripts.disabled = !startRemember.checked);
  startClean.addEventListener('change', syncScripts);
  startRemember.addEventListener('change', syncScripts);
  startClean.checked = !cur.restore_tabs;
  startRemember.checked = cur.restore_tabs;
  syncScripts();
  const compress = h('input', { type: 'checkbox', id: 'set-compress', 'data-testid': 'set-compress' }) as HTMLInputElement;
  compress.checked = cur.compress_uploads;
  const askRestart = h('input', { type: 'checkbox', id: 'set-ask-restart', 'data-testid': 'set-ask-restart' }) as HTMLInputElement;
  askRestart.checked = cur.confirm_restart;
  const sftpLog = h('input', { type: 'checkbox', id: 'set-sftp-log', 'data-testid': 'set-sftp-log' }) as HTMLInputElement;
  sftpLog.checked = cur.sftp_log;
  const sftpTrees = h('input', { type: 'checkbox', id: 'set-sftp-trees', 'data-testid': 'set-sftp-trees' }) as HTMLInputElement;
  sftpTrees.checked = cur.sftp_trees;
  const sftpKeys = h('input', { type: 'checkbox', id: 'set-sftp-keys', 'data-testid': 'set-sftp-keys' }) as HTMLInputElement;
  sftpKeys.checked = cur.sftp_keys;
  const keepMtime = h('input', { type: 'checkbox', id: 'set-mtime', 'data-testid': 'set-mtime' }) as HTMLInputElement;
  keepMtime.checked = cur.keep_mtime;
  const err = h('div', { class: 'error', 'data-testid': 'settings-error' });

  // Windows only: a sample of this computer says which source gave its figures
  const winSource = sel('set-win-source', [['auto', t('Automatic')], ['native', t('Direct calls')], ['pdh', t('Performance counters')]], cur.monitor_windows_source);
  const winBox = h('div', { 'data-testid': 'set-win-box' });
  void api.localMonitorSample(false).then((r) => {
    const sample = r as unknown as Sample;
    if (!sample.source) return;
    winBox.append(
      field(t('Windows data source'), winSource),
      h('p', { class: 'muted small' }, t('Where the figures of “This computer” come from: CPU, frequency, processes, disks, network and video cards. Automatic asks Windows directly and uses the performance counters only for what that does not give.')),
      h('p', { class: 'muted small', 'data-testid': 'set-win-now' }, sourceNow(sample.source)),
    );
  }, () => {});

  const sshLine = info.found
    ? t('Found: {0}\n{1}\nAuto password: {2}', info.path, info.version, info.mode === 'askpass' ? 'askpass (SSH_ASKPASS)' : info.mode === 'expect' ? t('careful typing into the terminal') : 'off')
    : t('ssh not found: {0}', tm(info.error ?? ''));

  /** The settings are grouped in tabs; every field stays in the form (all of them are saved together). */
  const panels = new Map<string, HTMLElement>();
  const buttons = new Map<string, HTMLElement>();
  const names: [string, string][] = [['general', t('General')], ['appearance', t('Appearance')], ['terminal', t('Terminal')], ['files', t('Files and SFTP')], ['monitor', t('Task Manager')], ['security', t('Security')], ['about', t('About')]];
  const show = (id: string) => {
    for (const [k, p] of panels) p.classList.toggle('on', k === id);
    for (const [k, b] of buttons) b.classList.toggle('on', k === id);
  };
  const tabs = {
    bar: h('div', { class: 'set-tabs', role: 'tablist', 'data-testid': 'settings-tabs' }, ...names.map(([id, label]) => {
      const b = h('button', { type: 'button', class: 'set-tab', role: 'tab', 'data-testid': `settings-tab-${id}`, onclick: () => show(id) }, label);
      buttons.set(id, b);
      return b;
    })),
    panel: (id: string, ...kids: (HTMLElement | null)[]) => {
      const sec = SECTION_OF[id];
      const reset = sec
        ? h('div', { class: 'row end' }, h('button', { type: 'button', class: 'btn small', 'data-testid': `reset-section-${id}`, onclick: async () => ((await resetSections(sec)) && ((reopen = true), closeDlg(false))) }, t('Reset the section to defaults')))
        : null;
      const p = h('div', { class: 'set-panel', role: 'tabpanel', 'data-testid': `settings-panel-${id}` }, ...kids, reset);
      panels.set(id, p);
      return p;
    },
  };
  queueMicrotask(() => show('general'));
  // search over all settings: the results replace the tabs while there is a query
  let reopen = false;
  let closeDlg: (v: boolean | null) => void = () => undefined;
  let seq = 0;
  const results = h('div', { class: 'set-results', 'data-testid': 'settings-results', style: 'display:none' });
  const search = h('input', { type: 'search', class: 'set-search', 'data-testid': 'settings-search', placeholder: t('Search settings…'), 'aria-label': t('Search settings…') }) as HTMLInputElement;
  const runSearch = async () => {
    const q = search.value.trim();
    const mine = ++seq;
    const body = document.querySelector('[data-testid="settings-body"]') as HTMLElement | null;
    tabs.bar.style.display = q ? 'none' : '';
    if (body) body.style.display = q ? 'none' : '';
    results.style.display = q ? '' : 'none';
    if (!q) return;
    const found = await searchResults(q, getSettings, () => void runSearch());
    if (mine === seq) {
      clear(results);
      results.append(found);
    }
  };
  search.addEventListener('input', () => void runSearch());

  const done = await modal<boolean>((close) => {
    closeDlg = close;
    return h(
      'form',
      {
        'data-testid': 'settings-dialog',
        onsubmit: async (e) => {
          e.preventDefault();
          // an argument that is not allowed is shown at its field; nothing is saved until it is fixed
          if (!(await checkArgs())) {
            show('security');
            sshArgs.focus();
            return;
          }
          try {
            const patch: Partial<Settings> = {
              ssh_path: sshPath.value.trim(),
              auto_password: mode.value as Settings['auto_password'],
              terminal_engine: engine.value as Settings['terminal_engine'],
              sftp_engine: sftpEngine.value as Settings['sftp_engine'],
              monitor_engine: monEngine.value as Settings['monitor_engine'],
              ssh_multiplex: muxOn.checked,
              ssh_args: sshArgs.value.trim(),
              scheme: pickedScheme,
              app_theme: pickedTheme,
              app_theme_auto: themeAuto.checked,
              app_theme_match: themeMatch.checked,
              cursor_style: cursor.value as Settings['cursor_style'],
              right_click: rclick.value as Settings['right_click'],
              wheel_mode: wheel.value as Settings['wheel_mode'],
              clone_mode: cloneMode.value as Settings['clone_mode'],
              font_size: Number(size.value),
              scrollback: Number(scroll.value),
              font_family: family.value.trim() || getSettings().font_family,
              parallel_transfers: Number(parallel.value),
              drag_out_limit_mb: Number(dragLimit.value),
              editor_limit_mb: Number(editLimit.value),
              auto_lock_minutes: Number(autoLock.value),
              server_commands: commands.checked,
              keep_mtime: keepMtime.checked,
              monitor_enabled: monOn.checked,
              monitor_windows_source: winSource.value as Settings['monitor_windows_source'],
              monitor_interval_ms: Number(monInterval.value),
              language: lang.value,
              tabs_position: tabsPos.value,
              check_updates: updOn.checked,
              confirm_restart: askRestart.checked,
              restore_tabs: startRemember.checked,
              restore_scripts: startScripts.checked,
              compress_uploads: compress.checked,
              sftp_log: sftpLog.checked,
              sftp_trees: sftpTrees.checked,
              sftp_keys: sftpKeys.checked,
              startup_profile: startup.value,
            };
            // only what this form changed: a value edited through the search (saved at once) is not overwritten by the old one
            const cs = cur as unknown as Record<string, unknown>;
            const changed = Object.fromEntries(Object.entries(patch).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(cs[k])));
            if (Object.keys(changed).length) await updateSettings(changed as Partial<Settings>);
            close(true);
            if (applyLanguage(lang.value)) reloadForLanguage();
          } catch (x) {
            err.textContent = String(x instanceof Error ? x.message : x);
          }
        },
      },
      h('h3', {}, t('Settings')),
      search,
      results,
      tabs.bar,
      h(
        'div',
        { class: 'set-body', 'data-testid': 'settings-body' },
      tabs.panel(
        'general',
        field(t('Language'), lang),
        ...(isMobile ? [] : [
          h('h4', {}, t('Tabs and start')),
          h('div', { class: 'row' }, field(t('Tabs'), tabsPos), field(t('Open at start'), startup)),
          h('h4', {}, t('At start')),
          h('label', { class: 'check' }, startClean, ' ' + t('Start with a clean slate')),
          h('label', { class: 'check' }, startRemember, ' ' + t('Remember the tabs, like a browser')),
          h('p', { class: 'muted small' }, t('Remembered: SSH sessions and SFTP managers (the folder and the open files), notes and scripts. A server is connected to when you open its tab, not all at once. Local terminals are never started by themselves.')),
          h('label', { class: 'check' }, startScripts, ' ' + t('Start again the scripts that were running')),
          h('p', { class: 'muted small' }, t('The scripts (.bat, .ps1, .sh …) that were running when the program was closed are started again at the next start, in the order of their tabs. A script that had finished is not started. Only your own scripts are run, never anything else.')),
          h('label', { class: 'check' }, askRestart, ' ' + t('Ask before restarting a running tab')),
          h('h4', {}, t('Updates')),
          h('label', { class: 'check' }, updOn, ' ' + t('Check for updates at start')),
          h('p', { class: 'muted small' }, t('One request to GitHub (api.github.com) when the program starts; nothing about you is sent. Updates are never installed by themselves.')),
          h('div', { class: 'row' }, updBtn, updMsg),
        ]),
        h('h4', {}, t('Export and import')),
        h('p', { class: 'muted small' }, t('The file holds the settings of the program and of folders and servers. Passwords and keys are never in it.')),
        h('div', { class: 'row' }, h('button', { type: 'button', class: 'btn', 'data-testid': 'settings-export', onclick: () => void exportSettings() }, t('Export…')), h('button', { type: 'button', class: 'btn', 'data-testid': 'settings-import', onclick: async () => ((await importSettings()) && ((reopen = true), closeDlg(false))) }, t('Import…'))),
      ),
      tabs.panel(
        'appearance',
        h('h4', {}, t('Program theme')),
        h('label', { class: 'check' }, themeAuto, ' ' + t('Follow the system (light by day, dark by night)')),
        themeGrid,
        h('h4', {}, t('Terminal colour scheme')),
        schemeFind,
        schemeGrid,
        h('label', { class: 'check' }, themeMatch, ' ' + t('Take the program theme from the terminal scheme')),
        h('p', { class: 'muted small' }, t('The tabs, the panels and the accent follow the colours of the chosen scheme.')),
      ),
      tabs.panel(
        'terminal',
        field(t('Cursor'), cursor),
        h('div', { class: 'row' }, field(t('Font size'), size), field(t('Scrollback lines'), scroll)),
        field(t('Font'), family),
        ...(isMobile ? [] : [field(t('Right mouse button'), rclick), field(t('Wheel in full-screen programs'), wheel), field(t('Duplicate terminal (Ctrl+Shift+D)'), cloneMode)]),
      ),
      tabs.panel(
        'files',
        ...(isMobile ? [] : [
          h('h4', {}, t('SFTP manager')),
          h('label', { class: 'check' }, sftpLog, ' ' + t('Show the status log')),
          h('label', { class: 'check' }, sftpTrees, ' ' + t('Show the folder trees')),
          h('label', { class: 'check' }, sftpKeys, ' ' + t('Show the function key bar (F2 … F9)')),
        ]),
        h('h4', {}, t('Transfers and editor')),
        h('div', { class: 'row' }, field(t('Parallel transfers'), parallel), isMobile ? null : field(t('Drag-out limit, MB'), dragLimit)),
        field(t('File size limit in the editor, MB'), editLimit),
        h('label', { class: 'check' }, keepMtime, ' ' + t('Keep the modification time of files on transfer')),
        isMobile ? null : h('label', { class: 'check' }, compress, ' ' + t('Offer to compress folders and many files into one tar.gz before sending')),
      ),
      tabs.panel(
        'monitor',
        isMobile ? null : h('label', { class: 'check' }, monOn, ' ' + t('Show server load under the terminal (reads /proc over SFTP, no commands are run)')),
        field(t('Refresh interval, ms (from 100)'), monInterval),
        winBox,
      ),
      tabs.panel(
        'security',
        ...(isMobile ? [] : [
          h('h4', {}, t('Terminal engine')),
          field(t('Terminal engine'), engine),
          h('p', { class: 'muted small' }, t('Automatic: the system OpenSSH when it is found, otherwise the built-in client. The built-in terminal finds its shell on the server by a variable (LC_D256_TERM) that the server must accept; without it the copy of a terminal shows the output only. A folder or a server can choose its own engine in its Settings tab.')),
          field(t('Files engine'), sftpEngine),
          field(t('Task Manager engine'), monEngine),
          h('p', { class: 'muted small' }, info.login_sharing === false
            ? t('Files and Task Manager: Automatic is the built-in client. System OpenSSH starts its own ssh process for the files, and one long-lived process for Task Manager, which never asks questions (use the built-in client for hosts that ask for a code). It needs OpenSSH 8.4 or newer.')
            : t('Files and Task Manager: Automatic is the system OpenSSH 8.4 or newer when it is found (the ssh of Git for Windows is never taken by itself), otherwise the built-in client; a server that asked for a code before gets the built-in client. OpenSSH starts its own ssh process for the files and one long-lived process for Task Manager, which never asks questions. The tab badge tells the reason when Automatic took the built-in client.')),
          ...(info.login_sharing === false ? [] : [
            h('label', { class: 'check' }, muxOn, ' ' + t('One login for the system ssh of a session')),
            h('p', { class: 'muted small' }, t('Linux and macOS: the files and Task Manager of a session share one login of the system ssh (ControlMaster), so a password or a code is asked once. The terminal always logs in by itself.')),
          ]),
        ]),
        field(t('Additional OpenSSH arguments (for all servers)'), sshArgs),
        sshArgsErr,
        h('p', { class: 'muted small' }, t('Added to every ssh process of the program, in front of the arguments of the server (the same checks: -o, -J, -i, -L … are allowed; -F, -E, -S … are not).')),
        ...(isMobile ? [] : [h('h4', {}, t('System ssh')), h('pre', { class: 'detail', style: 'display:block', 'data-testid': 'ssh-info' }, sshLine), field(t('Path to ssh (ssh.exe on Windows)'), sshPath)]),
        field(t('Fill in the password automatically'), mode),
        h('h4', {}, t('Commands on servers')),
        h('label', { class: 'check' }, commands, ' ' + t('Allow running commands on servers')),
        h('p', { class: 'muted small' }, t('Off: the program runs no command on the server, neither by itself nor on a click. The terminal you open yourself is not affected.')),
        h('h4', {}, t('Vault')),
        field(t('Auto-lock, minutes (0 = off)'), autoLock),
        isMobile
          ? null
          : h(
              'div',
              { class: 'row' },
              h('button', { type: 'button', 'data-testid': 'set-export', onclick: () => void exportFlow() }, icon('upload', 14), t('Export servers')),
              h('button', { type: 'button', 'data-testid': 'set-import', onclick: () => void importFlow().then((ok) => ok && window.dispatchEvent(new Event('d256-servers'))) }, icon('download', 14), t('Import servers')),
            ),
      ),
      tabs.panel('about', h('p', {}, aboutText()), h('button', { type: 'button', onclick: () => void aboutDialog(), 'data-testid': 'open-about' }, t('About'))),
      ),
      err,
      h('div', { class: 'row end' }, h('button', { type: 'button', onclick: () => close(false), 'data-testid': 'settings-cancel' }, t('Cancel')), h('button', { type: 'submit', class: 'primary', 'data-testid': 'settings-save' }, t('Save'))),
    );
  });
  if (!done) applyTheme(); // a cancel puts the saved theme back
  if (reopen) return settingsDialog(); // after a reset or an import the form shows the new values
}

/** Is the scheme light (its background)? */
const lightScheme = (bg?: string): boolean => {
  const n = parseInt((bg ?? '#000000').replace('#', '').slice(0, 6), 16);
  return (0.2126 * ((n >> 16) & 255) + 0.7152 * ((n >> 8) & 255) + 0.0722 * (n & 255)) / 255 > 0.5;
};
