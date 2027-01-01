// How full a disk is: the percentage and its colour. Kept without imports, so that the tests can call it as it is.

export type Used = { used?: number; free?: number };

/** Percent full, as `df` says it: of what an ordinary user can have at all, rounded up. */
export function percentFull(v: Used): number | null {
  if (v.used === undefined || v.free === undefined) return null;
  const all = v.used + v.free;
  return all > 0 ? Math.min(100, Math.ceil((v.used * 100) / all)) : 100;
}

/** The file systems of a disk together (each is given once); what gave no figures is left out. */
export function overall(list: Used[]): { used: number; free: number; percent: number } | null {
  const known = list.filter((v): v is Required<Used> => v.used !== undefined && v.free !== undefined);
  if (!known.length) return null;
  const used = known.reduce((a, v) => a + v.used, 0);
  const free = known.reduce((a, v) => a + v.free, 0);
  return { used, free, percent: percentFull({ used, free })! };
}

export type FillName = 'green' | 'yellow' | 'orange' | 'red';
const STOPS: [number, FillName][] = [
  [50, 'green'],
  [75, 'yellow'],
  [90, 'orange'],
  [100, 'red'],
];

/** Between which two colours `p` percent lies, and how far towards the second (0 … 1). */
export function fillMix(p: number): { from: FillName; to: FillName; share: number } {
  const i = STOPS.findIndex(([at]) => p <= at);
  if (i === 0) return { from: 'green', to: 'green', share: 0 };
  if (i < 0) return { from: 'red', to: 'red', share: 0 };
  const [a, from] = STOPS[i - 1];
  const [b, to] = STOPS[i];
  return { from, to, share: (p - a) / (b - a) };
}

/** The colour for a style: the four colours are variables of the theme (`--fill-green` …). */
export function fillColor(p: number): string {
  const { from, to, share } = fillMix(p);
  if (share <= 0) return `var(--fill-${from})`;
  if (share >= 1) return `var(--fill-${to})`;
  return `color-mix(in srgb, var(--fill-${to}) ${Math.round(share * 100)}%, var(--fill-${from}))`;
}

/** The same for a canvas, which takes no variables: `colour` gives the four as `#rrggbb`. */
export function fillHex(p: number, colour: (name: FillName) => string): string {
  const { from, to, share } = fillMix(p);
  const [a, b] = [colour(from), colour(to)].map((c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16)));
  return '#' + a.map((v, i) => Math.round(v + (b[i] - v) * share).toString(16).padStart(2, '0')).join('');
}
