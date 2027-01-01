// The system "Back": Android asks the page (`window.__d256Back`, from MainActivity), and only when nothing here is left
// to close does the app go to the background (the sessions stay).
type Layer = () => void | boolean | Promise<void>;

const layers: Layer[] = [];

/** Something was opened above the current screen; `close` is what "Back" does. Returns the function that forgets it. */
export function push(close: Layer): () => void {
  layers.push(close);
  return () => {
    const i = layers.lastIndexOf(close);
    if (i >= 0) layers.splice(i, 1);
  };
}

export function back(): boolean {
  // what the shared code opens on its own: a menu, then a dialog
  const menu = document.querySelector('.ctx-menu');
  if (menu) {
    menu.remove();
    return true;
  }
  const dialogs = document.querySelectorAll<HTMLElement>('.modal-back');
  const top = dialogs[dialogs.length - 1];
  if (top) {
    const cancel = top.querySelector<HTMLElement>('[data-testid="connect-cancel"]');
    if (cancel) cancel.click();
    else top.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    return true;
  }
  const close = layers.pop();
  if (!close) return false;
  // a layer that refuses to close (unsaved text) stays
  if (close() === false) layers.push(close);
  return true;
}

(window as unknown as { __d256Back: () => boolean }).__d256Back = back;
