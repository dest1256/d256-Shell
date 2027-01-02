// Settings store: mirrors settings.json (owned by the backend), notifies subscribers on change.
import { api, Settings } from './api';

const DEFAULTS: Settings = {
  terminal_engine: 'auto',
  sftp_engine: 'auto',
  monitor_engine: 'auto',
  ssh_multiplex: true,
  ssh_args: '',
  ssh_path: '',
  auto_password: 'auto',
  font_family: "'Cascadia Mono', Consolas, 'Courier New', monospace",
  font_size: 14,
  scheme: 'campbell',
  cursor_style: 'bar',
  scrollback: 5000,
  right_click: 'copy-paste',
  wheel_mode: 'arrows',
  parallel_transfers: 2,
  keep_mtime: true,
  drag_out_limit_mb: 200,
  editor_limit_mb: 5,
  auto_lock_minutes: 0,
  clone_mode: 'ask',
  monitor_enabled: true,
  monitor_interval_ms: 2000,
  language: 'auto',
  shell_profiles: [],
  startup_profile: 'home',
  script_links: [],
  script_names: {},
  icons: {},
  tabs_position: 'top',
  check_updates: true,
  monitor_cols: {}, monitor_order: {}, monitor_side_order: {},
  monitor_col_target: 'auto',
  confirm_restart: true,
  server_commands: true,
  sftp_log: true,
  sftp_trees: true,
  sftp_keys: true,
  app_theme: 'dark',
  app_theme_auto: false,
  app_theme_match: false,
  restore_tabs: false,
  restore_scripts: false,
  saved_tabs: [],
  compress_uploads: true,
  monitor_windows_source: 'auto', monitor_bar: [],
  paste_warn_lines: 2,
  paste_warn_bytes: 5 * 1024,
};

let current: Settings = { ...DEFAULTS };
const subs = new Set<(s: Settings) => void>();

export const getSettings = (): Settings => current;

export async function loadSettings(): Promise<Settings> {
  try {
    current = { ...DEFAULTS, ...(await api.getSettings()) };
  } catch {
    current = { ...DEFAULTS };
  }
  return current;
}

export async function updateSettings(patch: Partial<Settings>): Promise<Settings> {
  current = { ...DEFAULTS, ...(await api.setSettings(patch)) };
  subs.forEach((f) => f(current));
  return current;
}

let orderSaves = 0;
/** The order of the indicators: taken at once, so that a key pressed again moves on from the new place. */
export async function updateOrder(patch: Partial<Pick<Settings, 'monitor_cols' | 'monitor_order' | 'monitor_side_order'>>): Promise<void> {
  current = { ...current, ...patch };
  subs.forEach((f) => f(current));
  const mine = ++orderSaves;
  const saved = await api.setSettings(patch);
  if (mine !== orderSaves) return;
  current = { ...DEFAULTS, ...saved };
  subs.forEach((f) => f(current));
}

/** Re-read the settings after another copy of the program changed the file; subscribers apply them. */
export async function reloadSettings(): Promise<void> {
  await loadSettings();
  subs.forEach((f) => f(current));
}

export function onSettings(cb: (s: Settings) => void): () => void {
  subs.add(cb);
  return () => subs.delete(cb);
}
