// The few controls the touch interface adds to the shared ones: a sheet of actions, a slider for dangerous actions and
// a page over the whole screen.
import { h, setDangerControl } from '../dom';
import { icon } from '../icons';
import { t } from '../i18n';
import { push } from './nav';

export interface Action {
  label: string;
  icon?: Parameters<typeof icon>[0];
  testid?: string;
  danger?: boolean;
  run: () => void;
}

export function sheet(title: string, actions: Action[], extra: Node[] = []): () => void {
  const veil = h('div', { class: 'm-veil', 'data-testid': 'sheet' });
  const forget = push(() => veil.remove());
  const close = () => {
    forget();
    veil.remove();
  };
  veil.addEventListener('click', (e) => e.target === veil && close());
  veil.append(
    h(
      'div',
      { class: 'm-sheet', role: 'dialog', 'aria-label': title },
      h('h3', {}, title),
      ...actions.map((a) => h('button', { type: 'button', class: 'm-act' + (a.danger ? ' m-danger' : ''), 'data-testid': a.testid ?? 'act-' + a.label, onclick: () => (close(), a.run()) }, a.icon ? icon(a.icon, 20) : h('span', { class: 'm-noico' }), h('span', {}, a.label))),
      ...extra,
    ),
  );
  document.body.append(veil);
  return close;
}

/** A dangerous action: slide the knob to the end. With a screen reader or a keyboard the knob is a button. */
function slideConfirm(title: string, text: string, okLabel: string): Promise<boolean> {
  return new Promise((resolve) => {
    const back = h('div', { class: 'modal-back' });
    const done = (v: boolean) => {
      back.remove();
      resolve(v);
    };
    const knob = h('button', { type: 'button', class: 'm-knob', 'data-testid': 'slide-knob', 'aria-label': okLabel }, '»');
    const track = h('div', { class: 'm-slide' }, h('span', {}, t('Slide to confirm: {0}', okLabel)), knob);
    let from: number | null = null;
    let moved = 0;
    knob.addEventListener('pointerdown', (e) => {
      from = e.clientX;
      moved = 0;
      knob.setPointerCapture(e.pointerId);
    });
    knob.addEventListener('pointermove', (e) => {
      if (from === null) return;
      moved = Math.max(0, Math.min(track.clientWidth - knob.offsetWidth - 6, e.clientX - from));
      knob.style.transform = `translateX(${moved}px)`;
    });
    const end = (e: PointerEvent) => {
      if (from === null) return;
      from = null;
      if (e.type === 'pointerup' && moved >= (track.clientWidth - knob.offsetWidth - 6) * 0.92) return done(true);
      knob.style.transform = '';
    };
    knob.addEventListener('pointerup', end);
    knob.addEventListener('pointercancel', end);
    // a click without a pointer (TalkBack, a keyboard): there is nothing to slide with
    knob.addEventListener('click', (e) => e.detail === 0 && done(true));
    back.addEventListener('keydown', (e) => e.key === 'Escape' && done(false));
    back.append(
      h(
        'div',
        { class: 'modal', role: 'alertdialog', 'data-testid': 'confirm' },
        h('h3', {}, title),
        h('p', {}, text),
        track,
        h('div', { class: 'row end' }, h('button', { type: 'button', 'data-testid': 'confirm-cancel', onclick: () => done(false) }, t('Cancel'))),
      ),
    );
    document.body.append(back);
  });
}

export const installSlider = (): void => setDangerControl(slideConfirm);

export interface Page {
  el: HTMLElement;
  body: HTMLElement;
  close: () => void;
}

/** A page above everything, with a title bar and a back button. `canClose` may refuse (unsaved text). */
export function page(title: string, testid: string, opts: { onClose?: () => void; canClose?: () => boolean; tools?: Node[]; secret?: boolean } = {}): Page {
  const body = h('div', { class: 'm-page-body' });
  const el = h('div', { class: 'm-page', 'data-testid': testid });
  const remove = () => {
    el.remove();
    opts.onClose?.();
  };
  const closing = () => {
    if (opts.canClose && !opts.canClose()) return false;
    remove();
    return true;
  };
  const forget = push(closing);
  const close = () => {
    forget();
    remove();
  };
  el.append(
    h('div', { class: 'm-head' }, h('button', { type: 'button', class: 'm-ib', 'aria-label': t('Back'), 'data-testid': 'back', onclick: () => closing() && forget() }, icon('chevron-left', 20)), h('div', { class: 'grow' }, h('div', { class: 'srv-name' }, title)), ...(opts.tools ?? [])),
    body,
  );
  document.body.append(el);
  return { el, body, close };
}
