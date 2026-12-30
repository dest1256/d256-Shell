// Interface translation. English text is the key: t('Save') returns the English text unless the selected language
// has a catalog entry for it. Placeholders are {0}, {1} ... and are filled from the extra arguments.
// The language is read synchronously (before any module builds its UI), so a change is applied by reloading the page.

export const LANGUAGES: { code: string; name: string }[] = [
  { code: 'en', name: 'English' },
  { code: 'ru', name: 'Русский' },
  { code: 'es', name: 'Español' },
  { code: 'de', name: 'Deutsch' },
  { code: 'fr', name: 'Français' },
  { code: 'pt-BR', name: 'Português (Brasil)' },
  { code: 'zh-CN', name: '简体中文' },
  { code: 'ja', name: '日本語' },
];

// Only the catalog of the language in use is loaded (each is its own chunk): the other six are never read into memory.
const CATALOGS: Record<string, () => Promise<{ default: Record<string, string> }>> = {
  ru: () => import('./locales/ru'),
  es: () => import('./locales/es'),
  de: () => import('./locales/de'),
  fr: () => import('./locales/fr'),
  'pt-BR': () => import('./locales/pt-BR'),
  'zh-CN': () => import('./locales/zh-CN'),
  ja: () => import('./locales/ja'),
};
const CACHE_KEY = 'd256shell.lang';

/** "auto" or an unknown code -> the best supported language for this system. */
export function resolveLanguage(pref: string): string {
  if (LANGUAGES.some((l) => l.code === pref)) return pref;
  const sys = (navigator.language || 'en').toLowerCase();
  if (sys.startsWith('pt')) return 'pt-BR';
  if (sys.startsWith('zh')) return 'zh-CN';
  return LANGUAGES.find((l) => sys.startsWith(l.code.toLowerCase()))?.code ?? 'en';
}

function cached(): string {
  try {
    return localStorage.getItem(CACHE_KEY) ?? 'auto';
  } catch {
    return 'auto';
  }
}

let lang = resolveLanguage(cached());
// top-level await: every module that imports this one starts after the catalog is there, so t() works at once
let catalog: Record<string, string> = lang in CATALOGS ? (await CATALOGS[lang]()).default : {};
document.documentElement.lang = lang;

export const currentLanguage = (): string => lang;

/** Remember the preference (from settings.json). Returns true when the active language changed: the caller reloads. */
export function applyLanguage(pref: string): boolean {
  try {
    localStorage.setItem(CACHE_KEY, pref);
  } catch {
    /* storage can be unavailable: the preference is then applied on the next start from settings */
  }
  return resolveLanguage(pref) !== lang;
}

/** A key may end with "|where" when one English word needs different translations ("Running|service"): the ending is
 * never shown. */
export function t(key: string, ...args: (string | number | undefined | null)[]): string {
  const s = catalog[key] ?? key.replace(/\|[a-z]+$/, '');
  return args.length ? s.replace(/\{(\d+)\}/g, (m, i) => (+i >= args.length ? m : String(args[+i] ?? ""))) : s;
}

/** Number formatting and dates follow the interface language. */
export const locale = (): string => lang;

// Messages that come from the core are English with variable parts ("Could not read the key /a/b: denied").
// A catalog key may contain {0}, {1}: it then matches such a message as a pattern.
let patterns: { re: RegExp; to: string }[] | null = null;
export function tm(message: string): string {
  if (lang === 'en') return message;
  const direct = catalog[message];
  if (direct !== undefined) return direct;
  patterns ??= Object.entries(catalog)
    .filter(([k]) => /\{\d+\}/.test(k))
    .map(([k, to]) => ({
      re: new RegExp('^' + k.replace(/[.*+?^$()|[\]\\]/g, '\\$&').replace(/\{\d+\}/g, '(.+?)') + '$', 's'),
      to,
    }));
  for (const { re, to } of patterns) {
    const m = re.exec(message);
    if (m) return to.replace(/\{(\d+)\}/g, (x, i) => m[+i + 1] ?? x);
  }
  // "<what failed>: <system detail>" (the backend appends the operating system's text): translate the first part.
  const cut = message.indexOf(': ');
  if (cut > 0) {
    const head = catalog[message.slice(0, cut)];
    if (head !== undefined) return head + message.slice(cut);
  }
  return message;
}

/** A number with the given digits after the separator of the language of the program (`6,5`). */
export const decimal = (v: number, digits: number): string => v.toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false });
