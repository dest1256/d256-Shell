// Which interface this is. The Android app (and `?mobile=1` in a browser, for the tests) gets the touch layout of
// `mobile/`; everything below it (API, terminal, file panel, editor, task manager, dialogs) is the same code.
const query = new URLSearchParams(location.search);

export const isMobile: boolean = query.get('mobile') === '1' || (/Android/.test(navigator.userAgent) && '__TAURI_INTERNALS__' in window);

/** The fonts of the setting as a phone can use them: Android maps "Courier New" to a thin serif face, not to what the
 * computer shows, so it is left out there and the system monospace is taken. */
export const monoFont = (family: string): string => (isMobile ? family.replace(/'Courier New',\s*/, '') : family);

/** Settings with nothing behind them on a phone (no local shells, tabs, mouse or system ssh): not offered there. */
export const PC_ONLY_SETTINGS: ReadonlySet<string> = new Set([
  'tabs_position', 'startup_profile', 'restore_tabs', 'restore_scripts', 'confirm_restart', 'check_updates', 'right_click', 'wheel_mode', 'clone_mode',
  'ssh_path', 'terminal_engine', 'sftp_engine', 'monitor_engine', 'ssh_multiplex', 'sftp_log', 'sftp_trees', 'sftp_keys', 'drag_out_limit_mb',
  'compress_uploads', 'monitor_enabled', 'monitor_windows_source', 'monitor_bar',
]);

/** A changed language is applied by loading the page again. The phone interface puts it off while sessions are open:
 * their terminals live in the program, not in the page, and a new page would leave them behind. */
export let reloadForLanguage = (): void => location.reload();
export const setLanguageReload = (f: () => void): void => void (reloadForLanguage = f);
