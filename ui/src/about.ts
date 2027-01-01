// "About": version, author, and the offline list of open-source licences (generated, embedded in the exe).
import { isMobile } from './platform';
import { h, modal } from './dom';
import { t } from './i18n';

declare const __APP_VERSION__: string;

const SOURCE_URL = 'https://github.com/dest1256/d256-Shell';

/** The GNU GPL asks that the program tells how to view its license: the texts are inside it. */
async function licenseDialog(): Promise<void> {
  const [notice, license] = await Promise.all([import('../../NOTICE?raw'), import('../../LICENSE?raw')]);
  await textDialog('license', t('License'), `${notice.default}\n\n${license.default}`);
}

async function openSource(): Promise<void> {
  if ('__TAURI_INTERNALS__' in window) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(SOURCE_URL);
  } else {
    window.open(SOURCE_URL, '_blank', 'noopener,noreferrer');
  }
}

async function textDialog(id: string, title: string, text: string): Promise<void> {
  await modal<boolean>((close) =>
    h(
      'div',
      { role: 'dialog', class: 'wide', 'data-testid': `${id}-dialog` },
      h('h3', {}, title),
      h('pre', { class: 'detail lic', style: 'display:block', 'data-testid': `${id}-text` }, text),
      h('div', { class: 'row end' }, h('button', { class: 'primary', onclick: () => close(true), 'data-testid': `${id}-close` }, t('Close'))),
    ),
  );
}

async function licensesDialog(): Promise<void> {
  await textDialog('licenses', t('Open-source library licences'), (await import('./licenses.txt?raw')).default);
}

export const aboutText = (): string =>
  isMobile
    ? t('SSH client for Android: terminal, SFTP file explorer and built-in editor. Data is stored on this phone, in the private storage of the app.')
    : t('Portable SSH client for Windows and Linux: terminal, SFTP file explorer and built-in editor. Data is stored in the data folder next to the program (in Linux, when installed from a package, in ~/.local/share/d256shell).');

export async function aboutDialog(): Promise<void> {
  await modal<boolean>((close) =>
    h(
      'div',
      { role: 'dialog', 'data-testid': 'about-dialog' },
      h('h3', {}, 'd256 Shell'),
      h('p', {}, aboutText()),
      h('div', { class: 'prop-row' }, h('span', { class: 'muted' }, t('Version')), h('span', { 'data-testid': 'about-version' }, __APP_VERSION__)),
      h('div', { class: 'prop-row' }, h('span', { class: 'muted' }, t('Original author')), h('span', { 'data-testid': 'about-author' }, 'dest1256')),
      h('div', { class: 'prop-row' }, h('span', { class: 'muted' }, t('License')), h('span', { 'data-testid': 'about-license' }, t('© 2026 dest1256. GNU General Public License version 3 (GPL-3.0-only).'))),
      h('div', { class: 'prop-row' }, h('span', { class: 'muted' }, t('Source code')), h('button', { type: 'button', class: 'link left', 'data-testid': 'about-source', onclick: () => void openSource() }, SOURCE_URL)),
      h('p', { class: 'muted small', 'data-testid': 'about-warranty' }, t('This program comes with ABSOLUTELY NO WARRANTY. It is free software: you may redistribute it under the terms of its license.')),
      h('div', { class: 'row end' }, h('button', { onclick: () => void licenseDialog(), 'data-testid': 'open-license' }, t('License text')), h('button', { onclick: () => void licensesDialog(), 'data-testid': 'open-licenses' }, t('Library licences')), h('button', { class: 'primary', onclick: () => close(true), 'data-testid': 'about-close' }, t('Close'))),
    ),
  );
}
