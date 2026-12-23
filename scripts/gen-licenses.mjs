// Builds ui/src/licenses.txt: licence texts of every library that ends up in the app (Rust via cargo-about,
// npm via the installed production dependencies). Run in the dev container: node scripts/gen-licenses.mjs
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(new URL('..', import.meta.url).pathname);
const out = [];
out.push('THIRD-PARTY software in d256 Shell\n\nd256 Shell (c) 2026 dest1256, GPL-3.0-only (LICENSE, NOTICE). The components below are distributed under their own\nlicenses. The source of every Rust crate is at https://crates.io, of every npm package at https://www.npmjs.com.\nThe Rust standard library: (c) The Rust Project Contributors, MIT OR Apache-2.0.\n');

// not packages of cargo or npm: kept as files
const other = (title, file) => out.push(`\n================================================================================\n${title}\n\n${readFileSync(join(root, 'packaging', 'third-party', file), 'utf8')}`);
other('Microsoft Edge WebView2 SDK: the loader linked into the Windows build (BSD-3-Clause)', 'webview2-sdk.txt');
other('Windows Terminal: the values of terminal colour schemes (MIT)', 'windows-terminal.txt');

out.push('\n######## Rust ########\n');
out.push(execFileSync('cargo', ['about', 'generate', '--locked', 'about.hbs'], { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'ignore'] }));

out.push('\n######## npm (production) ########\n');
const ui = join(root, 'ui');
const dirs = execFileSync('npm', ['ls', '--omit=dev', '--all', '--parseable'], { cwd: ui, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }).split('\n').map((s) => s.trim()).filter((p) => p && p !== ui);
const seen = new Set();
for (const d of [...new Set(dirs)].sort()) {
  const pj = join(d, 'package.json');
  if (!existsSync(pj)) continue;
  const p = JSON.parse(readFileSync(pj, 'utf8'));
  const id = `${p.name}@${p.version}`;
  if (seen.has(id)) continue;
  seen.add(id);
  const file = readdirSync(d).find((f) => /^(licen[cs]e|copying)/i.test(f));
  const lic = typeof p.license === 'string' ? p.license : JSON.stringify(p.license ?? p.licenses ?? 'see package.json');
  const repo = typeof p.repository === 'string' ? p.repository : (p.repository?.url ?? '');
  out.push(`\n================================================================================\n${id}  —  ${lic}${repo ? `\n${repo}` : ''}\n`);
  out.push(file ? readFileSync(join(d, file), 'utf8') : `(no license file in the package; license: ${lic})`);
}
writeFileSync(join(ui, 'src', 'licenses.txt'), out.join('\n'));
console.log(`licenses.txt: ${seen.size} npm packages`);
