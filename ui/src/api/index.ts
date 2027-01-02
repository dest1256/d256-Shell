// The only way the UI talks to the backend. Transport is chosen at runtime:
// Tauri `invoke` inside the app, HTTP JSON-RPC against devbridge in a plain browser (e2e tests).
import { Channel, invoke } from '@tauri-apps/api/core';

import { tm } from '../i18n';

export class ApiError extends Error {
  constructor(
    public code: string,
    message: string,
    public details?: Record<string, unknown>,
  ) {
    super(tm(message));
  }
}

export interface Prompt {
  id: number;
  kind: 'host_key' | 'input';
  // host_key
  host?: string;
  port?: number;
  key_type?: string;
  fingerprint?: string;
  // input
  text?: string;
  echo?: boolean;
  is_password?: boolean;
  saved_password_rejected?: boolean;
}

export interface ConnectParams {
  attempt: string;
  server_id?: string;
  host?: string;
  port?: number;
  username?: string;
  password?: string;
  save_password?: boolean;
  test_only?: boolean;
  key_path?: string;
  key_passphrase?: string;
  /** The text of a private key (a pasted one or one read from a file): used instead of key_path. */
  key_data?: string;
}

export interface Connected {
  session_id: string;
  /** null when the server has no SFTP (the terminal still works). */
  home: string | null;
  sftp_error: string | null;
  /** The client that carries the files and the monitor of this session. */
  sftp_engine?: 'openssh' | 'builtin';
  monitor_engine?: 'openssh' | 'builtin';
  /** Why Automatic did not take the system OpenSSH for the files or the monitor. */
  engine_notes?: string[];
  name: string;
  host: string;
  port: number;
  username: string;
}

export interface DirEntry {
  name: string;
  kind: 'file' | 'dir' | 'symlink' | 'other';
  target_is_dir: boolean | null;
  size: number;
  mtime: number | null;
  mode: number | null;
  uid: number | null;
  gid: number | null;
  owner: string | null;
  group: string | null;
  name_lossy: boolean;
}

export interface Listing {
  path: string;
  entries: DirEntry[];
}

export interface ServerView {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  /** "ssh" (terminal and files) or "sftp" (files only). */
  kind: 'ssh' | 'sftp';
  initial_dir: string | null;
  ssh_extra_args: string | null;
  has_password: boolean;
  key_path: string | null;
  has_key_passphrase: boolean;
  /** The private key is kept (encrypted) in the vault. */
  has_key_data: boolean;
}

export interface ServerInput {
  id?: string;
  name: string;
  host: string;
  port: number;
  username: string;
  password?: string; // omitted = keep stored password
  /** Only for a new server. */
  kind?: 'ssh' | 'sftp';
  initial_dir?: string;
  ssh_extra_args?: string;
  /** Private key file for key login; empty = no key. */
  key_path?: string;
  /** omitted = keep the stored passphrase, empty = clear it */
  key_passphrase?: string;
  /** The text of a private key to keep in the vault: omitted = keep the stored one, empty = remove it. */
  key_data?: string;
}

export interface Settings {
  /** Windows: where the figures of "This computer" come from. */
  monitor_windows_source: 'auto' | 'native' | 'pdh';
  /** Which client runs the terminal (kept in settings.v2.json, unknown to 1.9.x). */
  terminal_engine: 'auto' | 'openssh' | 'builtin';
  /** Which client carries SFTP of the file panel / the monitor. */
  sftp_engine: 'auto' | 'openssh' | 'builtin';
  monitor_engine: 'auto' | 'openssh' | 'builtin';
  /** Unix: the system ssh processes of a session share one login. */
  ssh_multiplex: boolean;
  /** Arbitrary OpenSSH arguments for every ssh process of the program. */
  ssh_args: string;
  ssh_path: string;
  auto_password: 'auto' | 'askpass' | 'expect' | 'off';
  font_family: string;
  font_size: number;
  scheme: string;
  cursor_style: 'bar' | 'block' | 'underline';
  scrollback: number;
  right_click: 'menu' | 'copy-paste';
  wheel_mode: 'arrows' | 'mouse';
  parallel_transfers: number;
  keep_mtime: boolean;
  drag_out_limit_mb: number;
  editor_limit_mb: number;
  auto_lock_minutes: number;
  clone_mode: 'ask' | 'auto' | 'view';
  monitor_enabled: boolean;
  monitor_interval_ms: number;
  language: string;
  shell_profiles: CustomProfile[];
  startup_profile: string;
  script_links: string[];
  script_names: Record<string, string>;
  icons: Record<string, string>;
  tabs_position: string;
  check_updates: boolean;
  monitor_cols: Record<string, string[]>;
  monitor_order: Record<string, string[]>;
  monitor_side_order: Record<string, string[]>;
  monitor_col_target: string;
  confirm_restart: boolean;
  /** "Allow running commands on servers": general; a server may have its own answer. */
  server_commands: boolean;
  sftp_log: boolean;
  sftp_trees: boolean;
  sftp_keys: boolean;
  app_theme: string;
  app_theme_auto: boolean;
  app_theme_match: boolean;
  restore_tabs: boolean;
  /** Start again the scripts that were running when the program was closed (needs restore_tabs). */
  restore_scripts: boolean;
  /** Tabs of the last run (see tabstate.ts). */
  saved_tabs: Record<string, unknown>[];
  compress_uploads: boolean;
  monitor_bar: Record<string, unknown>[];
  paste_warn_lines: number;
  paste_warn_bytes: number;
}

/** A file system of a disk card; no sizes: it was not asked or did not answer. */
export interface Part {
  mount: string;
  fs: string;
  role?: 'boot' | 'recovery';
  total?: number;
  used?: number;
  free?: number;
}

/** The size of a folder being counted. */
export interface DirSize {
  bytes: number;
  /** Files and folders inside, where the folder was walked (`du` does not tell them). */
  files?: number | null;
  folders?: number | null;
  /** Something inside could not be read. */
  partial: boolean;
  done: boolean;
  failed: boolean;
  /** `bytes` is the space used on the disk (`du`); else the sizes of the files added up. */
  disk: boolean;
  /** Why nothing could be counted. */
  error?: string | null;
}

/** A card of "Disk space": a disk, a volume on several disks, a ZFS pool, a network share or a drive letter. */
/** What the disks have read and written since their computer started. */
/** One way a process holds something. */
export interface HolderHow {
  kind: 'open' | 'cwd' | 'run' | 'map';
  path: string;
}

export interface Holder extends TaskTarget {
  name: string;
  user: string;
  how: HolderHow[];
  more: number;
  critical: boolean;
  /** It has a window that can be asked to close. */
  window: boolean;
  /** d256 Shell itself: the program, a terminal tab, or the file operations of this connection. */
  own: '' | 'app' | 'tab' | 'session';
  term: string | null;
}

export interface HoldersFound {
  os: 'linux' | 'windows';
  holders: Holder[];
  /** Why the system does not let it be removed (Linux). */
  reason: { code: 'readonly' | 'mount' | 'immutable' | 'append' | 'permission' | 'sticky'; path: string } | null;
  incomplete: boolean;
  timed_out: boolean;
  remote: boolean;
  cancelled: boolean;
  commands_off?: boolean;
}

export interface TaskFacts {
  pid: number;
  start: string;
  /** When it was started, ms since 1970. */
  began: number | null;
  name: string;
  user: string;
  cmd: string | null;
  exe: string | null;
  ctr: string | null;
  kind: 'own' | 'svc' | 'sys' | 'ctr' | 'd256' | '';
  desc: string | null;
  critical: boolean;
  noaccess: boolean;
  /** An account of this computer (Windows). */
  local: boolean;
}

export interface TaskRow {
  pid: number;
  ppid: number;
  start: string;
  state: string;
  cpu: number | null;
  mem: number;
  threads: number;
  prio: number;
  nice: number;
  r: number | null;
  w: number | null;
  handles?: number;
  window?: string;
  gpu?: number;
  vram?: number;
}

export interface TaskSnapshot {
  os: 'linux' | 'windows';
  actions: boolean;
  /** Commands are turned off for this server: why `actions` is false. */
  off: boolean;
  cores: number;
  ram: number;
  full: boolean;
  procs: TaskRow[];
  facts: TaskFacts[];
}

export interface TaskTarget {
  pid: number;
  start: string;
}

export interface TaskOutcome {
  pid: number;
  code: 'ok' | 'gone' | 'changed' | 'denied' | 'failed' | 'cancelled' | 'nowindow';
  message: string;
}

export interface TaskDetails {
  /** The process has ended. */
  gone: boolean;
  /** The rights of this user do not give this page. */
  denied: boolean;
  cwd?: string;
  service?: string;
  threads: { tid: number; time_ms: number; state: string; name: string }[];
  modules: { name: string; size: number; path: string }[];
  files: { fd: string; kind: string; path: string }[];
  memory: [string, number][];
  env: [string, string][];
  perm: { code: string; value: string }[];
}

export interface TaskConn {
  proto: 'TCP' | 'UDP';
  local: string;
  port: number;
  remote: string;
  state: string;
  /** Null: the rights of this user do not tell whose it is. */
  pid: number | null;
}

export interface TaskService {
  name: string;
  desc: string;
  /** Empty: the system does not tell. */
  state: 'running' | 'stopped' | 'failed' | '';
  pid: number | null;
  startup: 'auto' | 'manual' | 'disabled' | '';
  /** Stopping it may cut the user off. */
  critical: boolean;
}

export interface TaskStartup {
  id: string;
  name: string;
  source: string;
  command: string;
  enabled: boolean;
  changeable: boolean;
  critical: boolean;
  publisher: string;
}

/** A session of a person on this computer (Windows). */
export interface UserSession {
  id: number;
  user: string;
  current: boolean;
  connected: boolean;
}

export interface TaskServices {
  system: 'systemd' | 'initd' | 'windows' | '';
  services: TaskService[];
  startup: TaskStartup[];
}

export interface TaskDone {
  code: 'ok' | 'denied' | 'failed' | 'cancelled';
  message: string;
}

export interface SmartReport {
  /** Bytes over the whole life of the disk. */
  read: number | null;
  written: number | null;
  /** Hours powered on. */
  hours: number | null;
  /** The disk says 0 hours beside written data. */
  bad_hours: boolean;
  /** "" | "root" | "tools" | "silent" | "asleep" | "commands". */
  why: string;
  /** The command that installs smartmontools there. */
  install: string | null;
}

export interface DiskIo {
  /** The start of the computer; `null`: it does not say. */
  boot: string | null;
  /** Bytes in one unit of `r` and `w` (512: sectors of /proc/diskstats). */
  unit: number;
  /** `p`: a physical disk, counted into the total. */
  disks: { n: string; r: number; w: number; p: boolean }[];
}

export interface Card {
  id: string;
  type: 'disk' | 'volume' | 'btrfs' | 'zfs' | 'network' | 'other';
  kind: string;
  model: string;
  capacity: number | null;
  members: string[];
  /** The devices whose counters are what this card read and wrote (empty: unknown). */
  devices?: string[];
  part_of: string;
  /** May belong to a ZFS pool: without udev nothing tells. */
  unknown?: boolean;
  temp: number | null;
  total?: number;
  used?: number;
  free?: number;
  parts: Part[];
}

export interface SshInfo {
  found: boolean;
  error?: string;
  path?: string;
  version?: string;
  askpass_supported?: boolean;
  mode?: 'askpass' | 'expect' | 'off';
  /** False on Windows: the processes of the system ssh cannot share one login there. */
  login_sharing?: boolean;
}

export interface TermOpened {
  term_id: string;
  mode: 'askpass' | 'expect' | 'off';
  ssh_version: string;
  /** Which client runs the terminal. */
  engine?: 'openssh' | 'builtin';
  /** This ssh may stay silent here (Windows, through a jump host): say what to do when nothing comes. */
  silence_hint?: boolean;
  /** The built-in terminal was chosen and the arguments ask for port forwarding, which it does not do. */
  forwarding_ignored?: boolean;
}

export interface Status {
  state: 'no_vault' | 'locked' | 'unlocked';
  backup_exists: boolean;
}

export const inTauri = '__TAURI_INTERNALS__' in window;

export interface Notice {
  msg: string;
  args: string[];
}
let noticeHandler: ((n: Notice[]) => void) | null = null;
/** Messages the backend attaches to results (e.g. a save merged with a change made by another copy of the program). */
export const onNotices = (f: (n: Notice[]) => void): void => {
  noticeHandler = f;
};

/** What the running copy is: "windows" / "linux", "x86_64" / "aarch64", the kind of package. */
export interface BuildTarget { os: string; arch: string; package: string }

async function call<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  const r = await callRaw<T>(method, params);
  const n = (r as { notices?: Notice[] } | null)?.notices;
  if (Array.isArray(n) && n.length) noticeHandler?.(n);
  return r;
}

async function callRaw<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  if (inTauri) {
    try {
      return (await invoke('api', { method, params })) as T;
    } catch (e) {
      const err = e as { code?: string; message?: string; details?: Record<string, unknown> };
      throw new ApiError(err.code ?? 'internal', err.message ?? String(e), err.details);
    }
  }
  const r = await fetch('/rpc', { method: 'POST', body: JSON.stringify({ method, params }) });
  const j = await r.json();
  if (!j.ok) throw new ApiError(j.error.code, j.error.message, j.error.details);
  return j.result as T;
}

export const api = {
  status: () => call<Status>('status'),
  createVault: (master: string) => call<Status>('create_vault', { master }),
  unlock: (master: string) => call<Status>('unlock', { master }),
  restoreBackup: (master: string) => call<Status>('restore_backup', { master }),
  lock: () => call<Status>('lock'),
  changeMaster: (old: string, nw: string) => call<object>('change_master', { old, new: nw }),
  /** Picks up changes other copies of the program made to settings.json / the vault. */
  syncExternal: () => call<{ settings: boolean; vault: boolean; notices: Notice[] }>('sync_external'),
  commandsState: (session_id: string) => call<{ allowed: boolean; own: boolean; server_id: string | null }>('commands_state', { session_id }),
  listServers: () => call<ServerView[]>('list_servers'),
  exportServers: (dir: string, password: string, ids: string[], include_keys: boolean) => call<{ path: string; count: number }>('exchange_export', { dir, password, ids, include_keys }),
  importOpen: (path: string, password: string) =>
    call<{ servers: { id: string; name: string; host: string; port: number; username: string; existing: { name: string } | null }[] }>('exchange_open', { path, password }),
  importApply: (choices: Record<string, string>, copy_mark: string) => call<{ added: number; replaced: number; skipped: number }>('exchange_apply', { choices, copy_mark }),
  importCancel: () => call<object>('exchange_cancel'),
  getPassword: (id: string) => call<string | null>('get_password', { id }),
  /** The text of a private key file (checked), to put into the server form. */
  keyRead: (path: string) => call<string>('key_read', { path }),
  saveServer: (s: ServerInput) => call<{ id: string }>('save_server', { ...s }),
  duplicateServer: (id: string) => call<{ id: string } | null>('duplicate_server', { id }),
  deleteServer: (id: string) => call<object>('delete_server', { id }),
  connect: (p: ConnectParams) => call<Connected>('connect', { ...p }),
  pollPrompts: (attempt: string) => call<Prompt[]>('poll_prompts', { attempt }),
  answerPrompt: (id: number, a: { accept?: boolean; value?: string }) => call<object>('answer_prompt', { id, ...a }),
  cancelConnect: (attempt: string) => call<object>('cancel_connect', { attempt }),
  replaceHostKey: (attempt: string) => call<object>('replace_host_key', { attempt }),
  listDir: (session_id: string, path?: string) => call<Listing>('list_dir', { session_id, path }),
  fs: <T = Record<string, never>>(session_id: string, op: string, params: Record<string, unknown> = {}) => call<T>('fs', { session_id, op, ...params }),
  /** Checks the “additional OpenSSH arguments”: null = allowed, otherwise what is wrong. */
  sshArgsCheck: (value: string) => call<{ error: string | null }>('ssh_args_check', { value }),
  disconnect: (session_id: string) => call<object>('disconnect', { session_id }),
  getSettings: () => call<Settings>('get_settings'),
  settingsRegistry: () => call<{ defs: SettingDef[] }>('registry').then((r) => r.defs),
  netsGet: (target: string) => call<{ prefs: unknown }>('nets_get', { target }),
  netsSet: (target: string, prefs: Record<string, unknown> | null) => call<Record<string, never>>('nets_set', { target, prefs }),
  layerGet: (kind: 'folder' | 'host', id: string) => call<LayerView>('layer_get', { kind, id }),
  layerSet: (kind: 'folder' | 'host', id: string, key: string, value: unknown) => call<object>('layer_set', { kind, id, key, value }),
  /** Remove one override (`key`), those of a section (`section`) or all of them. */
  layerReset: (kind: 'folder' | 'host', id: string, what: { key?: string; section?: string } = {}) => call<object>('layer_reset', { kind, id, ...what }),
  /** What the folders and the server override for a connection (nothing for a quick connection). */
  settingsFor: (server_id: string) => call<{ settings: Settings; overrides: Partial<Settings> }>('settings_for', { server_id }),
  settingsReset: (what: { key?: string; section?: string } = {}) => call<Settings>('settings_reset', { ...what }),
  settingsExport: (folder?: string) => call<{ doc: unknown; path?: string }>('settings_export', { folder }),
  settingsFileRead: (path: string) => call<{ doc: unknown }>('settings_file_read', { path }),
  settingsImportPreview: (doc: unknown, mode: 'merge' | 'replace') => call<ImportPreviewView>('settings_import_preview', { doc, mode }),
  settingsImportApply: (doc: unknown, mode: 'merge' | 'replace') => call<{ applied: number }>('settings_import_apply', { doc, mode }),
  setSettings: (patch: Partial<Settings>) => call<Settings>('set_settings', { ...patch }),
  sshInfo: () => call<SshInfo>('ssh_info'),
  termContext: (term_id: string, token?: string) => call<TermContext>('term_context', { term_id, token }),
  /** Give up a context lookup that is still waiting for a shell (the copy that asked was closed). */
  termContextCancel: (token: string) => call<object>('term_context_cancel', { token }),
  /** The video cards of the server are on no screen any more: its `nvidia-smi` ends. */
  /** The processes of this computer (no session) or of a session's server. */
  tasksSample: (session_id: string | null, full: boolean) => call<TaskSnapshot>('tasks_sample', session_id ? { session_id, full } : { full }),
  /** The task manager is on no screen any more: the reading command on the server ends. */
  tasksStop: (session_id: string) => call<unknown>('tasks_stop', { session_id }),
  tasksDetails: (session_id: string | null, pid: number, start: string, section: string) => call<{ details: TaskDetails | null }>('tasks_details', { ...(session_id ? { session_id } : {}), pid, start, section }),
  tasksConnections: (session_id: string | null) => call<{ connections: { list: TaskConn[]; incomplete: boolean } | null }>('tasks_connections', session_id ? { session_id } : {}),
  tasksWriting: (session_id: string | null, pids: number[]) => call<{ files: Record<string, string> | null }>('tasks_writing', { ...(session_id ? { session_id } : {}), pids }),
  tasksServices: (session_id: string | null) => call<{ services: TaskServices | null }>('tasks_services', session_id ? { session_id } : {}),
  tasksService: (session_id: string | null, op: string, name: string, elevated = false) => call<{ done: TaskDone | null }>('tasks_service', { ...(session_id ? { session_id } : {}), op, name, elevated }),
  tasksStartup: (session_id: string | null, id: string, on: boolean, elevated = false) => call<{ done: TaskDone | null }>('tasks_startup', { ...(session_id ? { session_id } : {}), id, on, elevated }),
  tasksSessions: () => call<{ sessions: UserSession[] }>('tasks_sessions'),
  tasksDisconnect: (id: number, elevated = false) => call<{ done: TaskDone | null }>('tasks_disconnect', { id, elevated }),
  tasksWindowPick: () => call<{ pid: number | null }>('tasks_window_pick'),
  tasksAct: (session_id: string | null, action: string, value: string, targets: TaskTarget[], elevated = false) => call<{ results: TaskOutcome[] }>('tasks_act', { ...(session_id ? { session_id } : {}), action, value, targets, elevated }),
  holdersFind: (session_id: string | null, paths: string[], token: string) => call<HoldersFound>('holders_find', { ...(session_id ? { session_id } : {}), paths, token }),
  holdersCancel: (token: string) => call<unknown>('holders_cancel', { token }),
  tasksAffinity: (session_id: string | null, pid: number) => call<{ affinity: string | null }>('tasks_affinity', session_id ? { session_id, pid } : { pid }),
  monitorGpuStop: (session_id: string) => call<unknown>('monitor_gpu_stop', { session_id }),
  monitorSample: (session_id: string, info = false, want: string[] | null = null) => call<Record<string, unknown>>('monitor_sample', want ? { session_id, info, want } : { session_id, info }),
  setServerPassword: (id: string, password: string) => call<object>('set_server_password', { id, password }),
  termOpen: (session_id: string, cols: number, rows: number) => call<TermOpened>('term_open', { session_id, cols, rows }),
  termWrite: (term_id: string, bytes: Uint8Array) => call<object>('term_write', { term_id, data_b64: toBase64(bytes) }),
  termResize: (term_id: string, cols: number, rows: number) => call<object>('term_resize', { term_id, cols, rows }),
  termClose: (term_id: string) => call<object>('term_close', { term_id }),
  /** Take a running terminal over in a page that was loaded again: what it said so far, and the number to read on with. */
  termAttach: async (term_id: string) => {
    const r = await call<{ reader: number; data: string }>('term_attach', { term_id });
    return { reader: r.reader, data: fromBase64(r.data) };
  },
  pageStateSet: (state: unknown) => call<object>('page_state_set', { state }),
  pageStateGet: <T>() => call<{ state: T | null; sessions: string[]; terms: { id: string; session: string }[] }>('page_state_get'),
  closeAll: () => call<object>('close_all'),
  /** Pack files / folders of this computer (UI paths) into one tar.gz in the temporary folder. */
  archiveCreate: (paths: string[], name: string) => call<{ path: string; dir: string; files: number; dirs: number; skipped: number; bytes_in: number; bytes_out: number }>('archive_create', { paths, name }),
  lfsList: (path?: string) => call<Listing>('lfs_list', { path }),
  lfs: <T = Record<string, never>>(op: string, params: Record<string, unknown> = {}) => call<T>('lfs', { op, ...params }),
  /** `disks: null`: the server cannot say (no `/proc` or no `statvfs` over SFTP). */
  diskSpace: (session_id: string) => call<{ disks: Card[] | null }>('disk_space', { session_id }),
  /** `session_id: null`: folders of this computer. */
  dirsizeStart: (session_id: string | null, paths: string[]) => call<{ id: number }>('dirsize_start', { session_id, paths }),
  dirsizePoll: (id: number) => call<{ folders: DirSize[]; finished: boolean }>('dirsize_poll', { id }),
  dirsizeCancel: (id: number) => call<unknown>('dirsize_cancel', { id }),
  /** Raw disk counters; `null`: this computer does not give them. */
  diskIo: (session_id: string) => call<DiskIo>('disk_io', { session_id }),
  localDiskIo: () => call<DiskIo | null>('local_disk_io'),
  /** SMART of one disk over its whole life, only read. */
  diskSmart: (session_id: string, disk: string) => call<SmartReport>('disk_smart', { session_id, disk }),
  localDiskSmart: (disk: string) => call<SmartReport | null>('local_disk_smart', { disk }),
  localDiskSpace: () => call<{ disks: Card[] | null }>('local_disk_space'),
  buildTarget: () => call<BuildTarget>('build_target'),
  localMonitorSample: (info = false) => call<Record<string, unknown>>('local_monitor_sample', { info }),
  shellProfiles: () => call<{ profiles: ShellProfile[]; startup: string }>('shell_profiles'),
  localOpen: (profile_id: string, cols: number, rows: number) => call<{ term_id: string }>('local_term_open', { profile_id, cols, rows }),
  scriptsList: () => call<{ scripts: ScriptItem[]; migrated: number }>('scripts_list'),
  scriptRead: (id: string, encoding?: string) => call<ScriptText>('script_read', { id, encoding }),
  scriptWrite: (p: { id: string; text: string; eol: string; bom: boolean; encoding: string }) => call<object>('script_write', p),
  scriptCreate: (name: string, text: string) => call<{ id: string }>('script_create', { name, text }),
  scriptDelete: (id: string) => call<object>('script_delete', { id }),
  scriptLinkAdd: (paths: string[]) => call<{ added: number; skipped: string[] }>('script_link_add', { paths }),
  scriptLinkMove: (old: string, next: string) => call<{ id: string }>('script_link_move', { old, new: next }),
  scriptRun: (id: string, cols: number, rows: number) => call<{ term_id: string }>('script_run', { id, cols, rows }),
  foldersGet: () => call<FoldersData>('folders_get'),
  folderSave: (p: { id?: string; name: string; parent?: string | null }) => call<{ id: string }>('folder_save', { ...p }),
  folderDelete: (id: string) => call<{ ok: boolean }>('folder_delete', { id }),
  folderMove: (id: string, parent: string | null) => call<{ id: string }>('folder_move', { id, parent: parent ?? '' }),
  /** Put items (`kind:id`) into a folder; `null` takes them out of any folder. */
  folderPlace: (keys: string[], folder: string | null) => call<{ ok: boolean }>('folder_place', { keys, folder: folder ?? '' }),
  noteList: () => call<{ notes: NoteItem[] }>('note_list'),
  noteGet: (id: string) => call<NoteFull>('note_get', { id }),
  noteSave: (p: { id?: string; title: string; text: string }) => call<{ id: string; updated: number }>('note_save', p),
  noteDelete: (id: string) => call<object>('note_delete', { id }),
  iconImport: (path: string) => call<{ name: string }>('icon_import', { path }),
  iconGet: (name: string) => call<{ data_url: string }>('icon_get', { name }),
};

function toBase64(b: Uint8Array): string {
  let s = '';
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
}

function fromBase64(s: string): Uint8Array {
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/**
 * Receive terminal output. In the app: raw bytes over a Tauri channel. In a browser (e2e via devbridge):
 * long polling. Returns a function that stops the stream.
 */
export function termStream(termId: string, onData: (b: Uint8Array) => void, onExit: (code: number) => void, reader = 0): () => void {
  let stopped = false;
  if (inTauri) {
    const ch = new Channel<ArrayBuffer | { exit: number }>();
    ch.onmessage = (m) => {
      if (stopped) return;
      if (m instanceof ArrayBuffer) onData(new Uint8Array(m));
      else if (m && typeof (m as { exit?: number }).exit === 'number') onExit((m as { exit: number }).exit);
    };
    void invoke('term_stream', { termId, reader, onData: ch }).catch(() => undefined);
    return () => {
      stopped = true;
    };
  }
  void (async () => {
    while (!stopped) {
      try {
        const r = await call<{ data: string | null; exit: number | null }>('term_read', { term_id: termId, reader, wait_ms: 300 });
        if (r.data) onData(fromBase64(r.data));
        if (r.exit !== null) {
          onExit(r.exit);
          return;
        }
      } catch {
        return; // terminal closed
      }
    }
  })();
  return () => {
    stopped = true;
  };
}

export interface TransferView {
  id: string;
  kind: 'upload' | 'download';
  label: string;
  state: 'queued' | 'running' | 'done' | 'error' | 'cancelled';
  done: number;
  total: number;
  speed: number;
  current: string;
  error_code: string | null;
  error: string | null;
  files: number;
  skipped: string[];
  dest: string;
  session_id: string;
  item_paths: string[];
}

export interface PlanItem {
  path: string;
  name: string;
  exists: boolean;
  is_dir: boolean;
}

export type ConflictAction = 'replace' | 'skip' | 'rename';

export interface EditBase {
  sha256: string;
  size: number;
  mtime: number | null;
  mode: number | null;
  uid: number | null;
}

export interface EditOpened {
  path: string;
  text: string;
  bom: boolean;
  eol: 'lf' | 'crlf' | 'mixed';
  /** Encoding the file was read in (WHATWG name) and whether it was only guessed. */
  encoding: string;
  guessed: boolean;
  base: EditBase | null;
  new: boolean;
}

export interface EditSaveOpts {
  path: string;
  text: string;
  bom: boolean;
  eol: 'lf' | 'crlf';
  encoding: string;
  base: EditBase | null;
  force?: boolean;
  allow_foreign?: boolean;
  in_place?: boolean;
}

export const transfers = {
  plan: (session_id: string, kind: 'upload' | 'download', paths: string[], dest: string) => call<PlanItem[]>('transfer_plan', { session_id, kind, paths, dest }),
  start: (p: { session_id: string; kind: 'upload' | 'download'; items: { path: string; action: ConflictAction }[]; dest?: string; stage?: boolean }) => call<{ id: string; dest: string }>('transfer_start', { ...p }),
  list: () => call<TransferView[]>('transfer_list'),
  cancel: (id: string) => call<object>('transfer_cancel', { id }),
  retry: (id: string, o?: { session_id?: string; allow_foreign?: boolean; in_place?: boolean }) => call<{ id: string; dest: string }>('transfer_retry', { id, ...o }),
  clear: () => call<object>('transfer_clear'),
  stageClear: (path: string) => call<object>('stage_clear', { path }),
};

export const editor = {
  open: (session_id: string, path: string, isNew = false, encoding?: string) => call<EditOpened>('edit_open', { session_id, path, new: isNew, encoding }),
  save: (session_id: string, o: EditSaveOpts) => call<{ base: EditBase }>('edit_save', { session_id, ...o }),
};

export interface Native {
  /** Native file / folder picker (in a browser: a text prompt, used by the e2e tests). */
  pick(kind: 'files' | 'folder' | 'destination'): Promise<string[]>;
  /** Native drag of staged files into Explorer (Tauri only). */
  dragOut(paths: string[]): Promise<void>;
  /** Files dropped from Windows Explorer onto the window; positions are CSS pixels. */
  onFileDrop(handlers: { enter: (x: number, y: number) => void; over: (x: number, y: number) => void; leave: () => void; drop: (paths: string[], x: number, y: number) => void }): Promise<() => void>;
  readonly isTauri: boolean;
}

/** What the shell of a terminal is doing, found on the server (`/proc` over SFTP). */
export interface TermContext {
  found: boolean;
  reason?: string;
  shell?: string;
  cwd?: string | null;
  /** argv of the foreground program (null at an idle prompt). */
  fg?: string[] | null;
  fg_comm?: string | null;
  env?: Record<string, string>;
  /** The login shell runs as root (so `su - user` needs no password). */
  root?: boolean;
  /** The user went deeper (su, sudo -i, bash ...): the command that started the nested shell. */
  nested?: { launcher: string[]; shell: string } | null;
}

export interface ShellProfile {
  id: string;
  name: string;
  kind: string;
  program: string;
  args: string[];
  cwd: string;
  custom: boolean;
}
export interface CustomProfile {
  id: string;
  name: string;
  program: string;
  args: string[];
  cwd: string;
}
export interface ScriptItem {
  id: string;
  name: string;
  ext: string;
  kind: 'own' | 'link' | 'file';
  path: string;
  exists: boolean;
}
export interface ScriptText {
  id: string;
  path: string;
  text: string;
  eol: 'lf' | 'crlf';
  bom: boolean;
  encoding: string;
  /** The encoding was guessed (not announced by a BOM, not plain UTF-8). */
  guessed: boolean;
}
export interface FolderRec {
  id: string;
  name: string;
  parent: string | null;
}

/** The folders of the user and which folder each item (`server:<id>`, `profile:<id>`, `script:<id>`, `note:<id>`) is in. */
export interface FoldersData {
  folders: FolderRec[];
  placement: Record<string, string>;
}

export interface NoteItem {
  id: string;
  title: string;
  updated: number;
  size: number;
}
export interface NoteFull {
  id: string;
  title: string;
  text: string;
  updated: number;
}

// ------------------------------------------------------------------------------------------------ settings registry (stage C)

/** One row of the table of settings (from the core): what the screens draw. */
export interface SettingDef {
  key: string;
  kind: { type: 'bool' } | { type: 'int'; min: number; max: number } | { type: 'enum'; values: string[] } | { type: 'str'; max_len: number; nonempty: boolean } | { type: 'list' | 'objects' | 'map' | 'listmap'; max_items: number };
  default: unknown;
  label: string;
  hint: string;
  /** English title of the section (a catalog key). */
  section: string;
  /** May be set for a folder / for a host. */
  folder: boolean;
  host: boolean;
  apply: 'live' | 'new_sessions' | 'restart';
  widget: 'auto' | 'scheme_cards' | 'theme_cards' | 'path' | 'profile_picker';
  visible: boolean;
  keywords: string[];
}

/** Where a value comes from. */
export interface SettingSource {
  type: 'default' | 'global' | 'folder' | 'host';
  id?: string;
  name?: string;
}

export interface LayerItem {
  key: string;
  /** Set on this folder / host itself. */
  own: boolean;
  value: unknown;
  source: SettingSource;
  /** What it would be without the own value. */
  inherited: { value: unknown; source: SettingSource } | null;
}

export interface LayerView {
  layer: { kind: string; id: string; name: string };
  chain: { id: string; name: string }[];
  items: LayerItem[];
  warnings: string[];
}

export interface ImportPreviewView {
  changes: { layer: { kind: string; id?: string; name?: string }; key: string; label: string | null; old: unknown; new: unknown }[];
  rejected: { place: string; key: string; reason: string }[];
  unchanged: number;
}
