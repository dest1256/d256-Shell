// "Running commands on this server is turned off": said where a page or a button needs a command, with the way to the
// setting that turned it off.
import { api } from './api';
import { confirmDialog, h, setText, toast } from './dom';
import { t } from './i18n';
import { errText } from './util';

/** Asked before commands are turned off: what stops working, what goes on. */
export const confirmCommandsOff = (): Promise<boolean> =>
  confirmDialog(
    t('Turn off running commands on servers?'),
    t('The program will stop running commands on servers. Not available: services, what starts with the system, the load of NVIDIA video cards, SMART of disks, ending processes and changing their priority. The list of processes is refreshed less often, “Who uses it” will not find everything, folder sizes are counted more slowly. The terminal, files, the editor and the graphs go on working.'),
    t('Turn off'),
  );

export const offText = (): string => t('Running commands on this server is turned off.');

/** The server's own settings when it turned them off itself, else the general ones. */
async function openSetting(session: string): Promise<void> {
  try {
    const state = await api.commandsState(session);
    const { serverForm, settingsDialog } = await import('./dialogs');
    const server = state.own ? (await api.listServers()).find((s) => s.id === state.server_id) : undefined;
    const tab = server ? 'srv-tab-settings' : 'settings-tab-security';
    void (server ? serverForm(server) : settingsDialog());
    // the dialog is built after its data has come
    const open = (tries: number) => {
      const b = document.querySelector<HTMLElement>(`[data-testid="${tab}"]`);
      if (b) b.click();
      else if (tries) setTimeout(() => open(tries - 1), 50);
    };
    open(40);
  } catch (e) {
    toast(errText(e));
  }
}

export function offButton(session: () => string | null): HTMLElement {
  return h('button', { type: 'button', class: 'btn small', 'data-testid': 'commands-off-settings', onclick: () => { const id = session(); if (id) void openSetting(id); } }, t('Settings'));
}

/** The words and the button; hidden until `show(true)`. */
export function offNotice(session: () => string | null): { el: HTMLElement; show: (on: boolean) => void } {
  const text = h('span', {}, '');
  const el = h('div', { class: 'cmd-off', 'data-testid': 'commands-off' }, text, offButton(session));
  el.style.display = 'none';
  return {
    el,
    show: (on) => {
      setText(text, offText());
      el.style.display = on ? '' : 'none';
    },
  };
}
