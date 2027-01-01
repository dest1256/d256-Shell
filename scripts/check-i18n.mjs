// Every t('...') / tr('...') key used by the UI must exist in every language catalog with the same {n} placeholders.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { backendStrings } from './backend-strings.mjs';

const root = join(fileURLToPath(import.meta.url), '..', '..');
const src = join(root, 'ui', 'src');
const langs = ['ru', 'es', 'de', 'fr', 'pt-BR', 'zh-CN', 'ja'];
const unesc = (s) => s.replace(/\\(.)/g, (m, c) => (c === 'n' ? '\n' : c === 't' ? '\t' : c));
const ph = (s) => (s.match(/\{\d+\}/g) ?? []).sort().join(',');

const keys = new Set();
for (const f of readdirSync(src, { recursive: true }).map(String).filter((f) => f.endsWith('.ts') && !f.startsWith('locales'))) {
  if (f === 'i18n.ts') continue;
  const text = readFileSync(join(src, f), 'utf8');
  for (const m of text.matchAll(/(?<![A-Za-z0-9_$.])tr?\(\s*(?:'((?:[^'\\]|\\.)*)'|"((?:[^"\\]|\\.)*)")/g)) keys.add(unesc(m[1] ?? m[2]));
}

// Messages of the Rust backend (errors, notices) are translated by the UI with tm(): they need entries too.
const backend = backendStrings();
let problems = 0;
for (const lang of langs) {
  const text = readFileSync(join(src, 'locales', lang + '.ts'), 'utf8');
  const body = text.slice(text.indexOf('{\n') + 1, text.lastIndexOf('};'));
  const cat = JSON.parse('{' + body.trim().replace(/,\s*$/, '') + '}');
  let missing = 0;
  for (const k of keys) {
    if (!(k in cat)) { missing++; problems++; console.log(`${lang}: missing "${k.slice(0, 80)}"`); }
    else if (ph(k) !== ph(cat[k])) { problems++; console.log(`${lang}: placeholders differ in "${k.slice(0, 60)}"`); }
  }
  let bmissing = 0;
  for (const [k, where] of backend) {
    if (!(k in cat)) { bmissing++; problems++; console.log(`${lang}: backend message not translated (${where}): "${k.slice(0, 80)}"`); }
    else if (ph(k) !== ph(cat[k])) { problems++; console.log(`${lang}: placeholders differ in backend message "${k.slice(0, 60)}"`); }
  }
  console.log(`${lang}: ${Object.keys(cat).length} entries, ${missing} UI keys missing, ${bmissing} backend messages missing`);
}
console.log(`i18n: ${keys.size} UI keys and ${backend.size} backend messages checked in ${langs.length} languages, ${problems} problems`);
process.exit(problems ? 1 : 0);
