// Program themes: the colours of the window around the terminal (tabs, panels, menus, buttons). They are CSS variables set
// on the root element; the terminal has its own colour schemes (schemes.ts). A theme can follow the system (light by day,
// dark by night) or be taken from the terminal scheme.
import { t } from './i18n';
import { schemeById } from './schemes';
import type { Settings } from './api';
import { getSettings } from './settings';

export interface AppTheme {
  id: string;
  name: string;
  dark: boolean;
  /** page background, tab strip / title bar, raised surfaces, side panel, text, secondary text, accent, text on the accent */
  c: [string, string, string, string, string, string, string, string];
}

export const APP_THEMES: AppTheme[] = [
  { id: 'dark', name: 'Windows Dark', dark: true, c: ['#0c0c0c', '#202020', '#2b2b2b', '#181818', '#f2f2f2', '#a0a0a0', '#60cdff', '#00121f'] },
  { id: 'graphite', name: 'Graphite', dark: true, c: ['#16181a', '#23262a', '#2e3237', '#1c1e21', '#e6e8ea', '#9aa1a8', '#7cc4ff', '#06202f'] },
  { id: 'midnight', name: 'Midnight', dark: true, c: ['#0a1020', '#121a30', '#1b2646', '#0e1527', '#e8eefc', '#8f9cc2', '#6ea8ff', '#06142b'] },
  { id: 'nord', name: 'Nord', dark: true, c: ['#2e3440', '#3b4252', '#434c5e', '#2b303b', '#eceff4', '#a3adc2', '#88c0d0', '#1c2530'] },
  { id: 'dracula', name: 'Dracula', dark: true, c: ['#282a36', '#343746', '#3e4153', '#21222c', '#f8f8f2', '#a6accd', '#bd93f9', '#1e1033'] },
  { id: 'solarized', name: 'Solarized Dark', dark: true, c: ['#002b36', '#073642', '#0d4655', '#00212b', '#eee8d5', '#93a1a1', '#2aa198', '#00211f'] },
  { id: 'gruvbox', name: 'Gruvbox', dark: true, c: ['#282828', '#32302f', '#3c3836', '#1d2021', '#ebdbb2', '#a89984', '#fabd2f', '#2a2000'] },
  { id: 'forest', name: 'Forest', dark: true, c: ['#141c17', '#1d2a22', '#273a2e', '#101713', '#e3efe6', '#90a897', '#6cd391', '#07210f'] },
  { id: 'rosepine', name: 'Rosé Pine', dark: true, c: ['#191724', '#26233a', '#312e4a', '#14121d', '#e0def4', '#908caa', '#eb6f92', '#2d0a15'] },
  { id: 'tokyonight', name: 'Tokyo Night', dark: true, c: ['#1a1b26', '#24283b', '#2f334d', '#16161e', '#c0caf5', '#7f88b5', '#7aa2f7', '#0b1330'] },
  { id: 'contrast', name: 'High contrast', dark: true, c: ['#000000', '#000000', '#1a1a1a', '#000000', '#ffffff', '#d0d0d0', '#ffff00', '#000000'] },
  { id: 'light', name: 'Windows Light', dark: false, c: ['#ffffff', '#f3f3f3', '#e6e6e6', '#f7f7f7', '#1b1b1b', '#5c5c5c', '#005fb8', '#ffffff'] },
  { id: 'paper', name: 'Paper', dark: false, c: ['#fbf8f1', '#efe9dc', '#e4dccb', '#f5f0e4', '#2c2a25', '#6f6a5d', '#a4561c', '#ffffff'] },
  { id: 'solarizedlight', name: 'Solarized Light', dark: false, c: ['#fdf6e3', '#eee8d5', '#e3dcc4', '#f6efd9', '#073642', '#586e75', '#268bd2', '#ffffff'] },
  { id: 'ice', name: 'Ice', dark: false, c: ['#f2f7fb', '#e3edf5', '#d3e1ee', '#eaf2f8', '#10243a', '#51667c', '#0b7bd1', '#ffffff'] },
];

export const themeName = (th: AppTheme): string => (th.id === 'contrast' ? t('High contrast') : th.name);

const rgb = (hex: string): [number, number, number] => {
  const n = parseInt(hex.replace('#', '').slice(0, 6), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
const lum = (hex: string): number => {
  const [r, g, b] = rgb(hex);
  return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
};
const mix = (a: string, b: string, k: number): string => {
  const x = rgb(a);
  const y = rgb(b);
  const m = (i: number) => Math.round(x[i] * (1 - k) + y[i] * k);
  return `#${[m(0), m(1), m(2)].map((v) => v.toString(16).padStart(2, '0')).join('')}`;
};

/** The colours of a theme as CSS variables. */
export function themeVars(c: AppTheme['c'], dark: boolean): Record<string, string> {
  const [bg, chrome, chrome2, side, fg, muted, accent, accentFg] = c;
  const [ar, ag, ab] = rgb(accent);
  return {
    '--term-bg': bg,
    '--chrome': chrome,
    '--chrome-2': chrome2,
    '--side': side,
    '--fg': fg,
    '--muted': muted,
    '--faint': mix(fg, bg, 0.55),
    '--accent': accent,
    '--accent-fg': accentFg,
    '--accent-soft': `rgba(${ar}, ${ag}, ${ab}, ${dark ? 0.16 : 0.12})`,
    '--accent-mid': `rgba(${ar}, ${ag}, ${ab}, ${dark ? 0.28 : 0.2})`,
    '--line': dark ? 'rgba(255, 255, 255, 0.09)' : 'rgba(0, 0, 0, 0.13)',
    '--hover': dark ? 'rgba(255, 255, 255, 0.07)' : 'rgba(0, 0, 0, 0.06)',
    '--press': dark ? 'rgba(255, 255, 255, 0.04)' : 'rgba(0, 0, 0, 0.1)',
    '--btn-hover': mix(chrome2, fg, 0.045),
    '--btn-press': dark ? mix(chrome2, bg, 0.16) : mix(chrome2, fg, 0.09),
    '--input-hover': mix(chrome2, fg, 0.03),
    '--input-focus': mix(chrome2, bg, dark ? 0.4 : 0.6),
    '--line-strong': dark ? 'rgba(255, 255, 255, 0.35)' : 'rgba(0, 0, 0, 0.45)',
    '--scroll': dark ? 'rgba(255, 255, 255, 0.22)' : 'rgba(0, 0, 0, 0.28)',
    '--scroll-hover': dark ? 'rgba(255, 255, 255, 0.36)' : 'rgba(0, 0, 0, 0.45)',
    '--chart-bg': dark ? 'rgba(0, 0, 0, 0.35)' : 'rgba(0, 0, 0, 0.05)',
    // video cards: a dark blue, apart from the light blue of the processor; on dark themes the line is lighter than the fill
    '--gpu': dark ? '#6272ee' : '#2b3f9e',
    '--gpu-fill': dark ? 'rgba(35, 52, 140, 0.6)' : 'rgba(43, 63, 158, 0.22)',
    '--folder': dark ? '#f5c542' : '#a06a00',
    '--danger-soft': dark ? 'rgba(255, 153, 164, 0.12)' : 'rgba(196, 43, 28, 0.1)',
    '--danger': dark ? '#ff99a4' : '#c42b1c',
    '--ok': dark ? '#6ccb5f' : '#1a7f37',
    '--warn': dark ? '#fce100' : '#9a6700',
    // how full a disk is; darker on a light theme, where the percentage is read on a pale background
    '--fill-green': dark ? '#5cc258' : '#23833f',
    '--fill-yellow': dark ? '#e8cf2a' : '#a88200',
    '--fill-orange': dark ? '#f0922b' : '#c25e00',
    '--fill-red': dark ? '#ff5f6d' : '#c42b1c',
  };
}

/** The theme in effect: the chosen one, the light / dark one of the system, or the terminal scheme's colours. */
export function effectiveTheme(s: Pick<Settings, 'app_theme' | 'app_theme_auto' | 'app_theme_match' | 'scheme'>, systemLight = matchMedia('(prefers-color-scheme: light)').matches): { c: AppTheme['c']; dark: boolean } {
  if (s.app_theme_match) {
    const th = schemeById(s.scheme).theme;
    const bg = th.background ?? '#000000';
    const fg = th.foreground ?? '#cccccc';
    const dark = lum(bg) < 0.5;
    return { dark, c: [bg, mix(bg, fg, 0.09), mix(bg, fg, 0.16), mix(bg, fg, 0.04), fg, mix(fg, bg, 0.4), th.blue ?? '#60cdff', bg] };
  }
  let theme = APP_THEMES.find((x) => x.id === s.app_theme) ?? APP_THEMES[0];
  if (s.app_theme_auto) theme = systemLight ? APP_THEMES.find((x) => x.id === 'light')! : theme.dark ? theme : APP_THEMES[0];
  return { c: theme.c, dark: theme.dark };
}

/** Put the theme on the window. */
export function applyTheme(s: Pick<Settings, 'app_theme' | 'app_theme_auto' | 'app_theme_match' | 'scheme'> = getSettings()): void {
  const { c, dark } = effectiveTheme(s);
  const root = document.documentElement;
  for (const [k, v] of Object.entries(themeVars(c, dark))) root.style.setProperty(k, v);
  root.style.colorScheme = dark ? 'dark' : 'light';
}
