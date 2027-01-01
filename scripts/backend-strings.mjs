// Collects the user-visible English messages of the Rust backend (errors, notices). Shared by check-i18n and the translator helpers.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(fileURLToPath(import.meta.url), '..', '..');
const dirs = [join(root, 'crates', 'core', 'src'), join(root, 'src-tauri', 'src')];

function* walk(d) {
  for (const n of readdirSync(d)) {
    const p = join(d, n);
    if (statSync(p).isDirectory()) yield* walk(p);
    else if (n.endsWith('.rs')) yield p;
  }
}

/** Rust string literal -> the catalog key: {name}, {} and {:?} become {0}, {1}, ... */
export function toKey(raw) {
  let n = 0;
  const s = raw
    .replace(/\{\{/g, '\u0001')
    .replace(/\}\}/g, '\u0002')
    .replace(/\{[A-Za-z_][A-Za-z0-9_.]*(?::[^}]*)?\}|\{(?::[^}]*)?\}/g, () => `{${n++}}`)
    .replace(/\u0001/g, '{')
    .replace(/\u0002/g, '}');
  return s.replace(/\\u\{([0-9a-fA-F]+)\}/g, (m, h) => String.fromCodePoint(parseInt(h, 16))).replace(/\\(.)/g, (m, c) => (c === 'n' ? '\n' : c === 't' ? '\t' : c === '"' ? '"' : c === '\\' ? '\\' : c === "'" ? "'" : m));
}

// Technical strings that only look like messages (markers inside key files, registry paths, shell names).
const NOT_MESSAGES = new Set(['PUBLIC KEY', 'PRIVATE KEY-----', 'Windows PowerShell', 'Command Prompt', 'Memory Compression', 'Secure System', 'TaiShan v110', 'CPU implementer', 'C:\\Program Files', 'HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion', 'Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel']);
const looksLikeMessage = (s) => !NOT_MESSAGES.has(s) && looksLikeMessage0(s);
const looksLikeMessage0 = (s) => /^[A-Z][^\n]{9,}$/.test(s) && /[a-z]{2,} [a-z{]/i.test(s) && !/^[A-Z_]+$/.test(s);

export function backendStrings() {
  const out = new Map(); // key -> "file:line"
  for (const d of dirs) {
    for (const f of walk(d)) {
      if (f.endsWith('tests.rs')) continue; // test files are not shown to users
      if (f.endsWith('smart.rs')) continue; // what other programs write and what is looked for in it: nothing is shown
      let text = readFileSync(f, 'utf8');
      const cut = text.search(/#\[cfg\(test\)\]/); // unit tests are not shown to users
      if (cut >= 0) text = text.slice(0, cut);
      const lines = text.split('\n');
      for (let i = 0; i < lines.length; i++) {
        const line = lines[i];
        if (/^\s*\/\//.test(line)) continue;
        if (/\b(log|debug|trace|assert\w*|panic|expect|unreachable|println|eprintln|write_all|include_str|env|concat)!?\s*\(/.test(line) && !/ApiError|invalid\(/.test(line)) continue;
        for (const m of line.matchAll(/"((?:[^"\\]|\\.)*)"/g)) {
          const key = toKey(m[1]);
          if (looksLikeMessage(key)) out.set(key, `${f.slice(root.length + 1)}:${i + 1}`);
        }
      }
    }
  }
  return out;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const m = backendStrings();
  for (const [k, w] of m) console.log(w + '\t' + k);
  console.error(m.size + ' strings');
}
