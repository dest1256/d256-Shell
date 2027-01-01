// "Disk space" of the monitor: a card for every disk (or volume, pool, network share, drive letter) with used of
// total, free, percent, a bar and how fast it fills up over the time it has been watched. The same figures are the
// "Space" block of the page of one disk, the rows of the monitor column and the disk items of the bottom bar.
import type { Card, Part } from './api';
import { cardIoText, DiskSession } from './diskio';
import { h, patch } from './dom';
import { fillColor, fillHex, overall, percentFull } from './fill';
import { t } from './i18n';
import { fmtBytes } from './monitor';

/** When the space is asked again, ms. */
export const SPACE_EVERY = 30_000;
/** A rate is shown after this much watching, ms. */
const RATE_AFTER = 180_000;
/** Smaller changes per hour are not worth a figure. */
const RATE_MIN = 1024 * 1024;
export const SPACE_COLOR = '#2e8b45';

type Sized = { total?: number; used?: number; free?: number };

export class SpaceHistory {
  /** `undefined`: not asked yet; `null`: the computer cannot say. */
  cards: Card[] | null | undefined;
  private first = new Map<string, { used: number; at: number }>();
  private rates = new Map<string, number>();

  take(cards: Card[] | null, now: number): void {
    this.cards = cards;
    for (const p of (cards ?? []).flatMap((c) => c.parts)) {
      if (p.used === undefined) continue;
      const base = this.first.get(p.mount);
      if (!base) this.first.set(p.mount, { used: p.used, at: now });
      else if (now - base.at >= RATE_AFTER) this.rates.set(p.mount, ((p.used - base.used) * 3_600_000) / (now - base.at));
    }
  }

  /** Bytes per hour since the file system was first seen; `undefined` while it is too early or nothing changes. */
  rate(mount: string): number | undefined {
    const r = this.rates.get(mount);
    return r !== undefined && Math.abs(r) >= RATE_MIN ? r : undefined;
  }

  cardRate(c: Card): number | undefined {
    const known = c.parts.map((p) => this.rate(p.mount)).filter((r) => r !== undefined);
    return known.length ? known.reduce((a, b) => a + b, 0) : undefined;
  }
}

export { percentFull };

const levelOf = (p: number | null): string => (p === null ? '' : p >= 95 ? ' crit-l' : p >= 80 ? ' warn-l' : '');
const pctText = (p: number | null): string => (p === null ? '—' : `${p}%`);
const rateText = (r: number | undefined): string => (r === undefined ? '' : t('{0}/h', (r > 0 ? '+' : '−') + fmtBytes(Math.abs(r))));

/** The fullest card, for the list of the "Monitor" tab. */
export const fullest = (cards: Card[]): Card | undefined => cards.filter((c) => percentFull(c) !== null).sort((a, b) => percentFull(b)! - percentFull(a)!)[0];

export const mountsOf = (c: Card): string => c.parts.map((p) => p.mount).join(', ');

/** Why a card has no figures of its own (`null`: it has them, or its rows do). */
export function stateText(c: Card): string | null {
  if (c.total !== undefined || (c.type === 'zfs' && c.parts.some((p) => p.total !== undefined))) return null;
  if (c.parts.length) return t('No answer');
  if (c.unknown) return t('No data about used space');
  return c.part_of ? t('Part of {0}', c.part_of) : t('Not mounted');
}

export const ofText = (v: Sized): string => t('{0} of {1}', fmtBytes(v.used!), fmtBytes(v.total!));
export const freeText = (v: Sized): string => t('{0} free', fmtBytes(v.free!));

const bar = (p: number | null): HTMLElement => h('div', { class: 'sp-bar' }, h('div', { class: 'sp-fill', style: p === null ? 'width:0' : `width:${p}%;background:${fillColor(p)}` }));
/** A percentage in the colour of its bar (up to half full it is a figure like the others). */
const pctSpan = (p: number | null): HTMLElement => h('span', { class: 'sp-pct', style: p !== null && p > 50 ? `color:${fillColor(p)}` : '' }, pctText(p));

const stat = (label: string, value: string, color?: string): HTMLElement => {
  const el = h('div', { class: 'tm-stat' + (color ? ' bar' : '') }, h('div', { class: 'tm-sl' }, label), h('div', { class: 'tm-sv' }, value));
  if (color) el.style.borderLeftColor = color;
  return el;
};

/** `percents`: the page of one disk says none for a partition, its bar and "used of total" say it. */
function partRows(c: Card, percents = true): HTMLElement[] {
  return c.parts.map((p: Part) => {
    const pct = percentFull(p);
    return h(
      'div',
      { class: 'sp-part' + levelOf(pct), 'data-testid': 'space-part', 'data-mount': p.mount },
      h('span', { class: 'sp-one', title: p.mount }, p.mount),
      h('span', { class: 'muted' }, p.fs),
      bar(pct),
      h('span', {}, pct === null ? t('No answer') : ofText(p)),
      percents ? pctSpan(pct) : null,
    );
  });
}

/** The line under the name of a card: where its files are, or what the device is. */
function whereText(c: Card): string {
  if (!c.parts.length) return c.members.length ? c.members.join(', ') : c.model;
  // no model on Windows: a network drive says what it is instead
  if (c.type === 'network') return `${mountsOf(c)} · ${c.model || t('Network drive')}`;
  if (c.members.length) return `${c.members.join(', ')} · ${mountsOf(c)}`;
  // a drive letter card of Windows: the letter and the model of its disk
  if (/^[A-Z]:$/.test(c.id) && c.model) return `${mountsOf(c)} · ${c.model}`;
  return mountsOf(c);
}

function card(c: Card, history: SpaceHistory, open: ((id: string) => void) | null, io: DiskSession): HTMLElement {
  const pct = percentFull(c);
  const off = stateText(c);
  const size = c.total ?? c.capacity ?? null;
  const where = whereText(c);
  const el = h(
    'div',
    // the click belongs to the element: a card that can be opened and one that cannot are not the same
    { class: 'sp-card' + (off === null ? levelOf(pct) : ' off'), 'data-testid': 'space-card', 'data-id': c.id, 'data-key': `${c.id}|${!!open && off === null}` },
    h('div', { class: 'sp-top' }, h('span', { class: 'sp-name' }, c.id), c.kind ? h('span', { class: 'sp-kind' }, c.kind) : null, size === null ? null : h('span', { class: 'muted' }, fmtBytes(size)), pctSpan(pct)),
    h('div', { class: 'sp-where sp-one', title: where }, where),
    off === null && c.total !== undefined ? bar(pct) : null,
    ...(c.type === 'zfs' ? partRows(c) : []),
    off !== null
      ? h('div', { class: 'sp-sub' }, h('span', {}, off))
      : c.total === undefined
        ? null
        : h('div', { class: 'sp-sub' }, h('span', {}, `${ofText(c)} · ${freeText(c)}`), h('span', { 'data-testid': 'space-rate' }, rateText(history.cardRate(c)))),
    h('div', { class: 'sp-sub' }, h('span', { 'data-testid': 'space-io' }, cardIoText(io, c.devices))),
  );
  if (open && off === null) el.addEventListener('click', () => open(c.id));
  return el;
}

/** The page: the totals and the cards. */
export function renderSpacePage(box: HTMLElement, history: SpaceHistory, open: (id: string) => void, io: DiskSession): void {
  const cards = history.cards ?? [];
  // shares are not disks of this computer; the total of a ZFS pool cannot be known. The overlay root of a container
  // lies on one of the disks: it counts only when no disk is there to count
  const sized = cards.filter((c) => c.type !== 'network' && c.total !== undefined);
  const disks = sized.filter((c) => c.kind !== 'overlay');
  const known = disks.length ? disks : sized;
  const sum = (f: (c: Card) => number) => known.reduce((a, c) => a + f(c), 0);
  patch(box, [
    h(
      'div',
      { class: 'sp-sum', 'data-testid': 'space-sum' },
      stat(t('Total on all disks'), fmtBytes(sum((c) => c.total!))),
      stat(t('Used'), fmtBytes(sum((c) => c.used!))),
      stat(t('Free'), fmtBytes(sum((c) => c.free!))),
      stat(t('Disks'), String(cards.length)),
    ),
    h('div', { class: 'sp-cards' }, ...cards.map((c) => card(c, history, open, io))),
  ]);
}

/** The "Space" block of the page of one disk: how full the disk is as a whole (all file systems on it, each once; a
 * partition that is not mounted has no part in it), then its partitions. */
export function renderSpaceBlock(box: HTMLElement, cards: Card[], history: SpaceHistory): void {
  const out: HTMLElement[] = cards.length ? [h('div', { class: 'sp-sec' }, t('Space'))] : [];
  const sized = cards.filter((c) => stateText(c) === null);
  const all = overall(sized);
  if (all) {
    const pct = all.percent;
    const total = sized.reduce((a, c) => a + (c.total ?? 0), 0);
    const rates = sized.map((c) => history.cardRate(c)).filter((r) => r !== undefined);
    const r = rates.length ? rates.reduce((a, b) => a + b, 0) : undefined;
    const days = r !== undefined && r > 0 ? Math.round(all.free / (r * 24)) : null;
    out.push(
      h('div', { class: 'md-pct', 'data-testid': 'md-space-pct', style: `color:${fillColor(pct)}` }, `${pct}%`),
      h('div', { class: 'md-all', 'data-testid': 'md-space-bar' }, bar(pct)),
      h(
        'div',
        { class: 'tm-stats' },
        h('div', { class: 'tm-sgrid' }, stat(t('Used'), fmtBytes(all.used), SPACE_COLOR), stat(t('Free'), fmtBytes(all.free)), stat(t('Total'), fmtBytes(total)), r === undefined ? null : stat(t('Fill rate'), rateText(r))),
      ),
    );
    if (days !== null && days < 365) out.push(h('div', { class: 'muted' }, t('full in about {0} days', String(days))));
  }
  for (const c of cards) {
    const off = stateText(c);
    if (off !== null) out.push(h('div', { class: 'muted' }, off));
    out.push(h('div', { class: 'md-parts' }, ...partRows(c, false)));
  }
  patch(box, out);
}

/** The small picture of the list: one column per card. */
export function spaceThumb(canvas: HTMLCanvasElement, cards: Card[]): void {
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth;
  const hgt = canvas.clientHeight;
  const g = canvas.getContext('2d');
  if (!w || !hgt || !g) return;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(hgt * dpr);
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  const all = cards.map((c) => percentFull(c)).filter((p) => p !== null);
  const bw = (w - 4) / Math.max(1, all.length);
  const style = getComputedStyle(canvas);
  all.forEach((p, i) => {
    g.fillStyle = fillHex(p, (name) => style.getPropertyValue(`--fill-${name}`).trim());
    const bh = Math.max(2, (hgt - 6) * (p / 100));
    g.fillRect(3 + i * bw, hgt - 3 - bh, Math.max(2, bw - 2), bh);
  });
}

/** The compact rows of the monitor column. */
export function renderSpace(box: HTMLElement, history: SpaceHistory): void {
  const rows = (history.cards ?? []).flatMap((c) =>
    c.type === 'zfs' || (c.total === undefined && c.parts.length)
      ? c.parts.map((p) => ({ mount: p.mount, size: p as Sized, rate: history.rate(p.mount) }))
      : c.total === undefined
        ? []
        : [{ mount: (c.parts.find((p) => p.mount === '/') ?? c.parts[0]).mount, size: c as Sized, rate: history.cardRate(c) }],
  );
  patch(
    box,
    rows.map((v) => {
      const pct = percentFull(v.size);
      return h(
        'div',
        { class: 'sp-row' + (pct === null ? '' : pct >= 95 ? ' crit' : pct >= 80 ? ' warn' : ''), 'data-testid': 'space-row', 'data-mount': v.mount },
        h('div', { class: 'sp-head' }, h('span', { class: 'sp-mount', title: v.mount }, v.mount), pctSpan(pct)),
        bar(pct),
        h('div', { class: 'sp-sub' }, h('span', {}, pct === null ? t('No answer') : `${ofText(v.size)} · ${freeText(v.size)}`), v.rate === undefined ? null : h('span', { class: 'sp-rate' }, rateText(v.rate))),
      );
    }),
  );
}
