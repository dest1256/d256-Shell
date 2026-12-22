// "Disk space" of the monitor: one row per disk (mount point, used of total, free, percent, bar) and how fast it fills
// up over the time it has been watched. Shared by the monitor column and the "Monitor" tab.
import type { Volume } from './api';
import { clear, h } from './dom';
import { t } from './i18n';
import { fmtBytes } from './monitor';

/** When the space is asked again, ms. */
export const SPACE_EVERY = 30_000;
/** A rate is shown after this much watching, ms. */
const RATE_AFTER = 180_000;
/** Smaller changes per hour are not worth a figure. */
const RATE_MIN = 1024 * 1024;

export class SpaceHistory {
  /** `undefined`: not asked yet; `null`: the computer cannot say. */
  volumes: Volume[] | null | undefined;
  private first = new Map<string, { used: number; at: number }>();
  private rates = new Map<string, number>();

  take(volumes: Volume[] | null, now: number): void {
    this.volumes = volumes;
    for (const v of volumes ?? []) {
      if (v.used === undefined) continue;
      const base = this.first.get(v.mount);
      if (!base) this.first.set(v.mount, { used: v.used, at: now });
      else if (now - base.at >= RATE_AFTER) this.rates.set(v.mount, ((v.used - base.used) * 3_600_000) / (now - base.at));
    }
  }

  /** Bytes per hour since the disk was first seen; `undefined` while it is too early or nothing changes. */
  rate(mount: string): number | undefined {
    const r = this.rates.get(mount);
    return r !== undefined && Math.abs(r) >= RATE_MIN ? r : undefined;
  }
}

/** Percent full, as `df` says it: of what an ordinary user can have at all, rounded up. */
export function percentFull(v: Volume): number | null {
  if (v.used === undefined || v.free === undefined) return null;
  const all = v.used + v.free;
  return all > 0 ? Math.min(100, Math.ceil((v.used * 100) / all)) : 100;
}

/** The fullest disk, for the list of the "Monitor" tab. */
export const fullest = (volumes: Volume[]): Volume | undefined =>
  volumes.filter((v) => percentFull(v) !== null).sort((a, b) => percentFull(b)! - percentFull(a)!)[0];

/** Fill `box` with the rows. */
export function renderSpace(box: HTMLElement, history: SpaceHistory): void {
  clear(box);
  for (const v of history.volumes ?? []) {
    const pct = percentFull(v);
    const rate = history.rate(v.mount);
    const level = pct === null ? '' : pct >= 95 ? ' crit' : pct >= 80 ? ' warn' : '';
    box.append(
      h(
        'div',
        { class: 'sp-row' + level, 'data-testid': 'space-row', 'data-mount': v.mount },
        h('div', { class: 'sp-head' }, h('span', { class: 'sp-mount', title: v.mount }, v.mount), h('span', { class: 'sp-pct' }, pct === null ? '—' : `${pct}%`)),
        h('div', { class: 'sp-bar' }, h('div', { class: 'sp-fill', style: `width:${pct ?? 0}%` })),
        h(
          'div',
          { class: 'sp-sub' },
          pct === null
            ? h('span', {}, t('No answer'))
            : h('span', {}, t('{0} of {1}', fmtBytes(v.used!), fmtBytes(v.total!)) + ' · ' + t('{0} free', fmtBytes(v.free!))),
          rate === undefined ? null : h('span', { class: 'sp-rate', 'data-testid': 'space-rate' }, t('{0}/h', (rate > 0 ? '+' : '−') + fmtBytes(Math.abs(rate)))),
        ),
      ),
    );
  }
}
