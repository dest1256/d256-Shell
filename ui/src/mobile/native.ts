// What the page asks of Android (`NativePlugin.kt`, through the one command `native`). In a browser (the tests, with
// `?mobile=1`) there is no Android: a test may put its own `window.__d256Native`.
import { invoke } from '@tauri-apps/api/core';
import { ApiError, inTauri, transfers } from '../api';
import { setPicker } from '../native';
import { toast } from '../dom';
import { t } from '../i18n';

export interface PickedFile {
  path: string;
  name: string;
}

type Stub = (method: string, args: Record<string, unknown>) => unknown;

export async function native<T = Record<string, never>>(method: string, args: Record<string, unknown> = {}): Promise<T> {
  if (inTauri) {
    try {
      return (await invoke('native', { method, args })) as T;
    } catch (e) {
      const err = e as { code?: string; message?: string };
      throw new ApiError(err.code ?? 'native', err.message ?? String(e));
    }
  }
  const stub = (window as unknown as { __d256Native?: Stub }).__d256Native;
  return ((await stub?.(method, args)) ?? {}) as T;
}

/** Downloads go to a folder of the app first and from there to the place chosen in the system chooser. */
const waiting = new Set<string>();
let timer = 0;

/** Copies of the phone's files made for an upload: removed once the uploads queued after them have all succeeded (a
 * failed one may be retried from the copy). What is left is removed at the next start. */
let sent: { paths: string[]; before: Set<string> }[] = [];

export async function dropWhenUploaded(paths: string[]): Promise<void> {
  if (!paths.length) return;
  const before = new Set((await transfers.list().catch(() => [])).map((j) => j.id));
  sent.push({ paths, before });
  watch();
}

function watch(): void {
  timer ||= window.setInterval(() => void afterTransfers(), 1000);
}

async function afterTransfers(): Promise<void> {
  const list = await transfers.list().catch(() => []);
  sent = sent.filter(({ paths, before }) => {
    const mine = list.filter((j) => j.kind === 'upload' && !before.has(j.id));
    if (!mine.length || mine.some((j) => j.state !== 'done')) return true;
    void native('discard', { paths }).catch(() => undefined);
    return false;
  });
  for (const dir of [...waiting]) {
    const jobs = list.filter((j) => j.kind === 'download' && j.dest === dir);
    if (!jobs.length || jobs.some((j) => j.state === 'queued' || j.state === 'running')) continue;
    waiting.delete(dir);
    try {
      const r = await native<{ count?: number }>('exportFiles', { dir });
      if (r.count) toast(t('Saved to the chosen folder (files: {0}).', r.count));
    } catch (e) {
      toast(t('Could not save to the chosen folder.'), String(e));
    }
  }
  if (!waiting.size && !sent.length) {
    clearInterval(timer);
    timer = 0;
  }
}

/** The export file is written at once (it is not a transfer): it goes to the chosen folder right away. */
export async function saveNow(dir: string): Promise<void> {
  waiting.delete(dir);
  const r = await native<{ count?: number }>('exportFiles', { dir });
  if (!r.count) throw new ApiError('export', t('Could not save to the chosen folder.'));
  toast(t('Saved to the chosen folder (files: {0}).', r.count));
}

export function installPicker(): void {
  setPicker(async (kind) => {
    if (kind === 'destination') {
      const r = await native<{ dir?: string }>('pickFolder', { purpose: 'save' });
      if (!r.dir) return [];
      waiting.add(r.dir);
      // the transfer is queued right after this answer
      watch();
      return [r.dir];
    }
    if (kind === 'folder') {
      const r = await native<{ dir?: string }>('pickFolder', { purpose: 'upload' });
      if (r.dir) await dropWhenUploaded([r.dir]);
      return r.dir ? [r.dir] : [];
    }
    const r = await native<{ files?: PickedFile[] }>('pickFiles');
    const paths = (r.files ?? []).map((f) => f.path);
    await dropWhenUploaded(paths);
    return paths;
  });
}
