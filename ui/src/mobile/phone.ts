// "This phone": what Android tells an app about the phone itself, without special permissions, and about the apps once
// the user turned on "Usage access". Only what the system gives is drawn: no figure is invented and processor load is
// not made up from frequencies. Nothing is sent anywhere or written to a log, and it is read only while on the screen.
import { clear, h, toast } from '../dom';
import { decimal, t } from '../i18n';
import { COLORS, drawChart, fmtBytes, fmtRate, fmtUptime, Series } from '../monitor';
import { errText } from '../util';
import { native } from './native';
import { page } from './widgets';

/** Every field is missing where Android does not give it. */
export interface PhoneStats {
  mem?: { total: number; available: number };
  storage?: { total: number; free: number };
  battery?: { percent?: number; temperature?: number; current_ua?: number; charging?: boolean };
  net?: { rx: number; tx: number };
  cores_mhz?: (number | null)[];
  thermal?: number;
  uptime?: number;
}

export interface PhoneApp {
  id: string;
  name: string;
  used_ms?: number;
  last_used?: number;
  size?: number;
  traffic?: number;
}

const POINTS = 60;
const THERMAL = (): string[] => [t('Normal'), t('Light'), t('Moderate'), t('Severe'), t('Critical'), t('Emergency'), t('Shutdown')];

const duration = (ms: number): string => {
  const min = Math.round(ms / 60_000);
  return min < 1 ? t('less than a minute') : min < 60 ? t('{0} min', min) : t('{0} h {1} min', Math.floor(min / 60), min % 60);
};

interface Tile {
  el: HTMLElement;
  value: HTMLElement;
  sub: HTMLElement;
  canvas: HTMLCanvasElement | null;
  history: (number | null)[][];
}

export async function phonePage(): Promise<void> {
  let tab: 'perf' | 'apps' = 'perf';
  let timer = 0;
  let last: { at: number; rx: number; tx: number } | null = null;
  const tiles = new Map<string, Tile>();
  const grid = h('div', { class: 'm-tiles', 'data-testid': 'phone-perf' });
  const apps = h('div', { class: 'm-apps', 'data-testid': 'phone-apps' });
  const note = h('p', { class: 'muted small m-pad', 'data-testid': 'no-processes' }, t('Android does not let an app see the processes of other apps, so there is no process list.'));
  const seg = h('span', { class: 'tk-seg' });

  const tile = (id: string, title: string, chart: boolean): Tile => {
    let x = tiles.get(id);
    if (x) return x;
    const value = h('span', { class: 'mt-v' });
    const sub = h('div', { class: 'sub' });
    const canvas = chart ? (h('canvas', { class: 'mt-chart' }) as HTMLCanvasElement) : null;
    const el = h('div', { class: 'mt', 'data-testid': `tile-${id}` }, h('div', { class: 'mt-head' }, h('span', { class: 'mt-t' }, title), value), ...(canvas ? [canvas] : []), sub);
    x = { el, value, sub, canvas, history: [] };
    tiles.set(id, x);
    grid.append(el);
    return x;
  };
  const draw = (x: Tile, values: (number | null)[], colors: string[], max?: number) => {
    values.forEach((v, i) => {
      const line = (x.history[i] ??= []);
      line.push(v);
      if (line.length > POINTS) line.shift();
    });
    const series: Series[] = x.history.map((data, i) => ({ data, color: colors[i], fill: i === 0 }));
    if (x.canvas) drawChart(x.canvas, series, { max, points: POINTS, grid: true, frame: colors[0] });
  };

  const show = (s: PhoneStats) => {
    if (s.mem && s.mem.total > 0) {
      const used = s.mem.total - s.mem.available;
      const x = tile('mem', t('Memory'), true);
      x.value.textContent = `${decimal((used / s.mem.total) * 100, 0)} %`;
      x.sub.textContent = t('{0} of {1} used', fmtBytes(used), fmtBytes(s.mem.total));
      draw(x, [(used / s.mem.total) * 100], [COLORS.mem], 100);
    }
    if (s.net) {
      const now = performance.now();
      if (last) {
        const sec = (now - last.at) / 1000;
        const rx = Math.max(0, (s.net.rx - last.rx) / sec);
        const tx = Math.max(0, (s.net.tx - last.tx) / sec);
        const x = tile('net', t('Network'), true);
        x.value.textContent = `↓ ${fmtRate(rx)}  ↑ ${fmtRate(tx)}`;
        x.sub.textContent = t('Since the phone started: received {0}, sent {1}', fmtBytes(s.net.rx), fmtBytes(s.net.tx));
        draw(x, [rx, tx], [COLORS.rx, COLORS.tx]);
      }
      last = { at: now, ...s.net };
    }
    if (s.storage && s.storage.total > 0) {
      const used = s.storage.total - s.storage.free;
      const x = tile('storage', t('Storage'), false);
      x.value.textContent = `${decimal((used / s.storage.total) * 100, 0)} %`;
      x.sub.textContent = t('{0} free of {1}', fmtBytes(s.storage.free), fmtBytes(s.storage.total));
    }
    const b = s.battery;
    if (b && (b.percent !== undefined || b.temperature !== undefined || b.current_ua !== undefined)) {
      const x = tile('battery', t('Battery'), b.percent !== undefined);
      x.value.textContent = b.percent !== undefined ? `${b.percent} %` : '';
      const parts = [
        b.charging === undefined ? '' : b.charging ? t('charging') : t('not charging'),
        b.temperature !== undefined ? `${decimal(b.temperature, 1)} °C` : '',
        b.current_ua !== undefined ? t('current {0} mA', Math.round(b.current_ua / 1000)) : '',
      ];
      x.sub.textContent = parts.filter(Boolean).join(' · ');
      // the charge, the figure above it: the temperature is in the line below
      if (b.percent !== undefined) draw(x, [b.percent], [COLORS.temp], 100);
    }
    const cores = s.cores_mhz?.filter((c): c is number => c !== null) ?? [];
    if (cores.length) {
      const x = tile('freq', t('Core frequencies'), false);
      x.value.textContent = `${Math.max(...cores)} MHz`;
      x.sub.textContent = s.cores_mhz!.map((c, i) => (c === null ? '' : `${i}: ${c}`)).filter(Boolean).join(' · ') + ' MHz';
    }
    if (s.thermal !== undefined) {
      const x = tile('thermal', t('Overheating'), false);
      x.value.textContent = THERMAL()[s.thermal] ?? '';
    }
    if (s.uptime !== undefined) tile('uptime', t('Uptime'), false).value.textContent = fmtUptime(s.uptime);
  };

  const sample = async () => {
    if (document.hidden || tab !== 'perf') return;
    try {
      show(await native<PhoneStats>('phoneStats'));
    } catch (e) {
      toast(errText(e));
    }
  };

  const drawApps = async () => {
    if (tab !== 'apps' || document.hidden) return;
    const r = await native<{ access?: boolean; apps?: PhoneApp[]; days?: number; mobile?: boolean }>('phoneApps').catch((e) => (toast(errText(e)), null));
    if (!r || tab !== 'apps') return;
    clear(apps);
    if (!r.access) {
      apps.append(
        h(
          'div',
          { class: 'm-pad col', 'data-testid': 'usage-explain' },
          h('p', {}, t('To show how long each app was used, how much space and traffic it takes, Android needs you to turn on “Usage access” for d256 Shell. The figures stay on the phone.')),
          h('button', { type: 'button', class: 'primary', 'data-testid': 'usage-settings', onclick: () => void native('openUsageSettings') }, t('Open the settings')),
        ),
      );
      return;
    }
    const list = (r.apps ?? []).slice().sort((a, b) => (b.used_ms ?? 0) - (a.used_ms ?? 0) || a.name.localeCompare(b.name));
    apps.append(
      h('p', { class: 'muted small m-pad' }, t('Usage and traffic of the last {0} days.', r.days ?? 7) + (r.mobile === false ? ' ' + t('Traffic over Wi-Fi only.') : '')),
      h(
        'ul',
        { class: 'servers' },
        ...list.map((a) => {
          const facts = [
            a.used_ms !== undefined ? t('used {0}', duration(a.used_ms)) : '',
            a.last_used ? t('last opened {0}', new Date(a.last_used).toLocaleString()) : '',
            a.size !== undefined ? t('size {0}', fmtBytes(a.size)) : '',
            a.traffic !== undefined ? t('traffic {0}', fmtBytes(a.traffic)) : '',
          ];
          return h(
            'li',
            { class: 'srv', 'data-testid': 'app-row' },
            h('div', { class: 'grow' }, h('div', { class: 'srv-name' }, a.name), h('div', { class: 'sub m-wrap' }, facts.filter(Boolean).join(' · '))),
            h('button', { type: 'button', 'data-testid': 'app-open', onclick: () => void native('appSettings', { id: a.id }) }, t('Open')),
          );
        }),
      ),
    );
  };

  const setTab = (next: 'perf' | 'apps') => {
    tab = next;
    grid.style.display = note.style.display = next === 'perf' ? '' : 'none';
    apps.style.display = next === 'apps' ? '' : 'none';
    seg.replaceChildren(
      ...([['perf', t('Performance')], ['apps', t('Apps')]] as const).map(([id, label]) => h('button', { type: 'button', class: tab === id ? 'on' : '', 'data-testid': `phone-tab-${id}`, onclick: () => setTab(id) }, label)),
    );
    if (next === 'apps') void drawApps();
    else void sample();
  };

  const shown = () => {
    if (!document.hidden) void (tab === 'apps' ? drawApps() : sample());
  };
  const view = page(t('This phone'), 'phone-page', {
    onClose: () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', shown);
      window.removeEventListener('d256-resume', shown);
    },
  });
  view.body.append(h('div', { class: 'm-pad' }, seg), grid, note, apps);
  // coming back from the settings of the system: look again
  document.addEventListener('visibilitychange', shown);
  window.addEventListener('d256-resume', shown);
  setTab('perf');
  timer = window.setInterval(() => void sample(), 2000);
}
