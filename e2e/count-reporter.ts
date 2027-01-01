// A run that comes up short fails: every test Playwright found must have run and passed, and one that is skipped must
// be named (by its file) in scripts/test-skips.txt. "did not run" and "interrupted" are failures here.
import type { FullConfig, Reporter, Suite } from '@playwright/test/reporter';
import { readFileSync } from 'node:fs';
import { basename, join } from 'node:path';

export default class CountReporter implements Reporter {
  private suite?: Suite;

  onBegin(_: FullConfig, suite: Suite) {
    this.suite = suite;
  }

  printsToStdio() {
    return false;
  }

  async onEnd() {
    if (process.argv.includes('--list')) return;
    const allowed = readFileSync(join(__dirname, '..', 'scripts', 'test-skips.txt'), 'utf8')
      .split('\n')
      .filter((l) => l.startsWith('e2e '))
      .map((l) => l.slice(4).split('|')[0].trim());
    const tests = this.suite?.allTests() ?? [];
    let passed = 0;
    let listed = 0;
    const bad: string[] = [];
    for (const test of tests) {
      const name = `${basename(test.location.file)} › ${test.title}`;
      const last = test.results.at(-1);
      if (!last) bad.push(`did not run: ${name}`);
      else if (last.status === 'skipped' && test.expectedStatus === 'skipped') {
        if (allowed.includes(basename(test.location.file))) listed++;
        else bad.push(`skipped and not in scripts/test-skips.txt: ${name}`);
      } else if (test.outcome() === 'expected' && last.status === test.expectedStatus) passed++;
      else bad.push(`${test.outcome() === 'flaky' ? 'flaky' : last.status}: ${name}`);
    }
    if (!tests.length) bad.push('no test was found');
    for (const line of bad.slice(0, 40)) console.log(`count ERROR: ${line}`);
    console.log(`e2e count: found ${tests.length}, passed ${passed}, listed skips ${listed}, wrong ${bad.length}`);
    if (bad.length) return { status: 'failed' as const };
  }
}
