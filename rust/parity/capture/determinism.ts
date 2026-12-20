// Fixed browser clock + synthetic monitor numbers: the real /proc values and the host's clock vary between runs.
import type { Page } from '@playwright/test';

export const FIXED_TIME = new Date('2026-03-15T10:30:00Z');

export async function determinism(page: Page) {
  await page.clock.setFixedTime(FIXED_TIME);
  const t0 = Date.now();
  await page.route('**/rpc', async (route) => {
    let body: { method?: string } = {};
    try {
      body = JSON.parse(route.request().postData() ?? '{}');
    } catch {
      /* not JSON */
    }
    if (body.method !== 'monitor_sample' && body.method !== 'local_monitor_sample') return route.fallback();
    const real = await route.fetch();
    let j: { ok?: boolean; result?: Record<string, unknown> };
    try {
      j = await real.json();
    } catch {
      return route.fulfill({ response: real });
    }
    if (!j.ok || !j.result) return route.fulfill({ response: real, json: j });
    const r = j.result;
    const t = (Date.now() - t0) / 1000; // counters grow linearly: the same rates in every run
    const jiff = 400 * t; // 4 cores x 100 Hz
    if (r.cpu) r.cpu = [Math.round(jiff * 0.37), Math.round(jiff)];
    if (Array.isArray(r.cores)) r.cores = [0.12, 0.55, 0.31, 0.62].map((f) => [Math.round(100 * t * f), Math.round(100 * t)]);
    if (r.mem) r.mem = { total: 16_000_000_000, available: 9_600_000_000, free: 4_200_000_000, cached: 3_800_000_000, swap_total: 2_000_000_000, swap_free: 1_900_000_000 };
    if (r.load) r.load = { l1: 0.42, l5: 0.37, l15: 0.31, running: 2, procs: 214 };
    if (r.uptime != null) r.uptime = 12 * 86400 + 3 * 3600 + 25 * 60 + Math.round(t);
    if (r.net) r.net = { rx: Math.round(1_200_000 * t), tx: Math.round(340_000 * t) };
    if (Array.isArray(r.disks)) r.disks = [{ name: 'sda', c: [Math.round(40 * t), Math.round(8192 * t), Math.round(120 * t), Math.round(25 * t), Math.round(3072 * t), Math.round(60 * t), Math.round(180 * t), 0] }];
    if (Array.isArray(r.ifaces)) r.ifaces = [{ name: 'eth0', rx: Math.round(1_200_000 * t), tx: Math.round(340_000 * t) }];
    if ('cpu_mhz' in r) r.cpu_mhz = 2994;
    if ('cpu_temp' in r && r.cpu_temp != null) r.cpu_temp = 51;
    if (Array.isArray(r.procs) && r.procs.length)
      r.procs = [
        { pid: 1204, name: 'nginx', cpu: 6.4, mem: 412_000_000, gpu: null, vram: null },
        { pid: 3310, name: 'python3', cpu: 4.1, mem: 285_000_000, gpu: null, vram: null },
        { pid: 877, name: 'sshd', cpu: 0.8, mem: 18_000_000, gpu: null, vram: null },
        { pid: 2290, name: 'postgres', cpu: 0.5, mem: 160_000_000, gpu: null, vram: null },
        { pid: 1, name: 'init', cpu: 0, mem: 5_000_000, gpu: null, vram: null },
      ];
    if (r.info) {
      r.info = {
        hostname: 'ref-host',
        os: 'Debian GNU/Linux 12 (bookworm)',
        cpu_model: 'Reference CPU @ 3.0 GHz',
        devices: { disks: { sda: { size: 512_110_190_592, kind: 'ssd', model: 'REF SSD 512' } }, ifaces: { eth0: { speed_mbit: 1000, state: 'up', mac: '02:00:00:00:00:01' } } },
      };
    }
    return route.fulfill({ response: real, json: j });
  });
}
