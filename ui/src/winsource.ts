// The source of the figures of "This computer" on Windows: what the sample says about it, in words.
import { t } from './i18n';
import type { Sample, WinGroup } from './monitor';

/** Why a figure is missing ("direct", "direct:video", "counters:<code>"), for a tooltip. */
export function whyText(why: string | undefined): string {
  if (!why) return '';
  // the video card of a server
  if (why === 'off') return t('Running commands on this server is turned off.');
  if (why === 'no_command') return t('The program cannot run commands on this server here. Choose the built-in engine for Task Manager: “Task Manager engine” on the “Settings” tab of the server (or Settings → Security).');
  if (why === 'no_program') return t('nvidia-smi was not found on the server.');
  if (why === 'failed') return t('nvidia-smi on the server ended with an error. It is started again in a minute.');
  if (why === 'silent') return t('nvidia-smi on the server does not answer.');
  if (why === 'direct') return t('Windows did not answer the direct call');
  if (why === 'direct:video') return t('The load of a video card is only given by the performance counters');
  return t('The performance counters answered {0}', why.slice(why.indexOf(':') + 1));
}

/** "Performance counters" is chosen and they give nothing: what to say above the monitor ('' when all is well). */
export function countersDown(s: Sample | null): string {
  if (s?.windows_source !== 'pdh') return '';
  const down = (['cpu', 'disks', 'net', 'procs'] as const).some((k) => s.why?.[k]);
  return down ? t('Windows counters do not respond. Choose "Automatic".') : '';
}

/** "Now: direct calls; video cards: performance counters" (the groups that differ from the most are named). */
export function sourceNow(source: NonNullable<Sample['source']>): string {
  const name = (u: string | null | undefined) => (u === 'direct' ? t('direct calls') : u === 'counters' ? t('performance counters') : t('No data'));
  const groups: [WinGroup, string][] = [['cpu', 'CPU'], ['mhz', t('Speed')], ['procs', t('Processes')], ['disks', t('Disks')], ['net', t('Network')], ['gpu', t('Video cards')]];
  const count = (u: string | null) => groups.filter(([k]) => source[k] === u).length;
  const most = (['direct', 'counters', null] as const).reduce((a, b) => (count(b) > count(a) ? b : a));
  const others = groups.filter(([k]) => (source[k] ?? null) !== most).map(([k, label]) => `${label}: ${name(source[k])}`);
  return t('Now: {0}', [name(most), ...others].join('; '));
}
