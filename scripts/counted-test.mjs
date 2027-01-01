#!/usr/bin/env node
// `cargo test` that cannot come up short unnoticed: the tests found (`--list`) and the tests that ran must agree, and a
// test that does not run (ignored, or says "SKIPPED" and returns) must be named in scripts/test-skips.txt.
//   node scripts/counted-test.mjs [--log <file>] <cargo test arguments> [-- <test harness arguments>]
//   node scripts/counted-test.mjs --self-test
import { spawn, spawnSync } from 'node:child_process';
import { createWriteStream, mkdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export function skips(kind, text = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'test-skips.txt'), 'utf8')) {
  return text
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l.startsWith(`${kind} `))
    .map((l) => {
      const [name, why] = l.slice(kind.length + 1).split('|').map((s) => s.trim());
      if (!why) throw new Error(`test-skips.txt: no reason for "${name}"`);
      return name;
    });
}

/** What is wrong with a run; `listed`: output of `--list`, `ran`: output of the run, `code`: its exit code. */
export function judge(listed, ran, code, allowed) {
  const found = listed.split('\n').filter((l) => /: test\r?$/.test(l)).length;
  const sum = { passed: 0, failed: 0, ignored: 0 };
  const skipped = new Set();
  const errors = [];
  let shown = null;
  for (const line of ran.split(/\r?\n/)) {
    const result = /^test result: .*? (\d+) passed; (\d+) failed; (\d+) ignored/.exec(line);
    const section = /^---- (\S+) stdout ----$/.exec(line);
    const ignored = /^test (\S+) (?:- should panic )?\.\.\. ignored/.exec(line);
    if (result) {
      sum.passed += +result[1];
      sum.failed += +result[2];
      sum.ignored += +result[3];
      shown = null;
    } else if (section) shown = section[1];
    else if (line === 'successes:' || line === 'failures:') shown = null;
    else if (ignored) skipped.add(ignored[1]);
    else if (line.includes('SKIPPED')) {
      if (shown) skipped.add(shown);
      else errors.push(`a test skipped itself and it is not known which: ${line.trim()}`);
    }
  }
  const total = sum.passed + sum.failed + sum.ignored;
  const own = (name) => allowed.some((a) => name === a || name.endsWith(`::${a}`));
  if (code !== 0) errors.push(`cargo test ended with ${code}`);
  if (found === 0) errors.push('no test was found');
  if (total !== found) errors.push(`${found} tests found, ${total} reported`);
  if (sum.failed) errors.push(`${sum.failed} failed`);
  for (const name of skipped) if (!own(name)) errors.push(`${name} did not run and is not in scripts/test-skips.txt`);
  if (sum.ignored > [...skipped].length) errors.push(`${sum.ignored} ignored tests, not all of them named`);
  const listedSkips = [...skipped].filter(own).length;
  return { errors, summary: `count: found ${found}, passed ${total - sum.failed - sum.ignored}, failed ${sum.failed}, ignored ${sum.ignored}, listed skips ${listedSkips}` };
}

function selfTest() {
  const list = 'a: test\nb::c: test\nd: test\n';
  const ok = 'test a ... ok\ntest d ... ignored, why\ntest result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n';
  const cases = [
    ['all ran', judge(list, ok, 0, ['d']), 0],
    ['an unlisted ignored test', judge(list, ok, 0, []), 1],
    ['fewer than found', judge(list, 'test result: ok. 1 passed; 0 failed; 0 ignored;', 0, []), 1],
    ['nothing found', judge('', '', 0, []), 1],
    ['a test that skips itself', judge('b::c: test\n', 'successes:\n\n---- b::c stdout ----\nSKIPPED: x\ntest result: ok. 1 passed; 0 failed; 0 ignored;', 0, []), 1],
    ['a listed one that skips itself', judge('b::c: test\n', '---- b::c stdout ----\nSKIPPED: x\ntest result: ok. 1 passed; 0 failed; 0 ignored;', 0, ['c']), 0],
    ['a skip nobody can be named for', judge('a: test\n', 'SKIPPED: x\ntest result: ok. 1 passed; 0 failed; 0 ignored;', 0, []), 1],
    ['a failed exit', judge('a: test\n', 'test result: ok. 1 passed; 0 failed; 0 ignored;', 101, []), 1],
  ];
  const bad = cases.filter(([, r, n]) => r.errors.length !== n);
  for (const [name, r] of bad) console.log(`self-test: ${name}: ${JSON.stringify(r.errors)}`);
  console.log(`counted-test self-test: ${cases.length - bad.length} of ${cases.length}`);
  process.exit(bad.length ? 1 : 0);
}

async function main(args) {
  if (args[0] === '--self-test') return selfTest();
  let log = null;
  if (args[0] === '--log') [, log] = args.splice(0, 2);
  const at = args.indexOf('--');
  const cargo = at < 0 ? args : args.slice(0, at);
  const harness = at < 0 ? [] : args.slice(at + 1);
  const filters = harness.filter((a) => !a.startsWith('-'));
  const listed = spawnSync('cargo', ['test', ...cargo, '--', '--list', ...filters], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 64 << 20 });
  if (listed.status !== 0) process.exit(listed.status ?? 1);
  if (!harness.includes('--nocapture')) harness.push('--show-output'); // so that "SKIPPED" of a passed test is seen
  if (log) mkdirSync(dirname(log), { recursive: true });
  const file = log ? createWriteStream(log) : null;
  let ran = '';
  const child = spawn('cargo', ['test', ...cargo, '--', ...harness], { stdio: ['ignore', 'pipe', 'pipe'] });
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding('utf8');
    let rest = '';
    const take = (text) => ((ran += text), process.stdout.write(text), file?.write(text));
    // whole lines only: what the two streams say must not be cut into each other
    stream.on('data', (d) => {
      const all = rest + d;
      const end = all.lastIndexOf('\n') + 1;
      rest = all.slice(end);
      if (end) take(all.slice(0, end));
    });
    stream.on('end', () => rest && take(`${rest}\n`));
  }
  const code = await new Promise((r) => child.on('close', (c) => r(c ?? 1)));
  const { errors, summary } = judge(listed.stdout, ran, code, skips('rust'));
  const out = [summary, ...errors.map((e) => `count ERROR: ${e}`)].join('\n') + '\n';
  process.stdout.write(out);
  file?.end(out);
  process.exitCode = errors.length ? 1 : 0;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main(process.argv.slice(2));
