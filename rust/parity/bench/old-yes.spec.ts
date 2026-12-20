// Benchmark of the OLD terminal (xterm.js in Chromium + system ssh in a PTY via devbridge) on the same tests as the Rust one:
// `yes | head -c 50000000` and `cat` of a 50 MB text file against the test container sshd-password.
// Reports wall time and the CPU time of all processes of the container (chromium, devbridge, ssh) during the run.
import { test, expect, Page } from '@playwright/test';
import { readdirSync, readFileSync } from 'node:fs';
import { Bridge, startBridge } from '/workspaces/shellport/e2e/fixtures';
import { acceptHostKey, addServer, connectFirst, createVault, PASS } from '/workspaces/shellport/e2e/helpers';

let bridge: Bridge;
test.afterEach(async () => bridge?.stop());

type XTerm = import('@xterm/xterm').Terminal;

/** The last lines of the terminal buffer (cheap: the whole scrollback is not copied). */
const tail = (page: Page) =>
  page.evaluate(() => {
    const t = (document.querySelector('[data-testid="terminal"]') as unknown as { __term: XTerm }).__term;
    const b = t.buffer.active;
    const out: string[] = [];
    for (let i = Math.max(0, b.length - 60); i < b.length; i++) out.push(b.getLine(i)?.translateToString(true) ?? '');
    return out.join('\n');
  });

/** utime+stime (seconds) of every process in this container. */
function cpuSeconds(): number {
  let total = 0;
  for (const pid of readdirSync('/proc').filter((d) => /^\d+$/.test(d))) {
    try {
      const st = readFileSync(`/proc/${pid}/stat`, 'utf8');
      const f = st.slice(st.lastIndexOf(')') + 2).split(' ');
      total += (Number(f[11]) + Number(f[12])) / 100;
    } catch {
      /* the process ended */
    }
  }
  return total;
}

async function run(page: Page, name: string, command: string, marker: string) {
  const c0 = cpuSeconds();
  const t0 = Date.now();
  await page.keyboard.type(`${command}; echo ${marker}`);
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await tail(page)).split('\n').some((l) => l.trim() === marker), { timeout: 240_000, intervals: [100] }).toBe(true);
  const wall = (Date.now() - t0) / 1000;
  const cpu = cpuSeconds() - c0;
  console.log(`MEASURE-OLD ${name}: wall ${wall.toFixed(2)} s, cpu ${cpu.toFixed(2)} s (${((100 * cpu) / wall).toFixed(0)} % of one core, all processes of the container)`);
}

test('old terminal: yes and cat of a big file', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(bridge.url);
  await createVault(page);
  await addServer(page, { name: 'T', host: 'sshd-password', password: PASS });
  await connectFirst(page);
  await acceptHostKey(page);
  await expect(page.getByTestId('tab-s1')).toBeVisible();
  await expect.poll(() => tail(page), { timeout: 30_000 }).toMatch(/\$ $/m);
  await page.getByTestId('terminal').click();
  await run(page, 'yes | head -c 50M', 'yes | head -c 50000000', 'DONE-YES');
  await run(page, 'make big file', 'head -c 37000000 /dev/urandom | base64 > /tmp/d256-big-old.txt', 'DONE-MK');
  await run(page, 'cat 50 MB text file', 'cat /tmp/d256-big-old.txt', 'DONE-CAT');
  await page.keyboard.type('rm -f /tmp/d256-big-old.txt');
  await page.keyboard.press('Enter');
});
