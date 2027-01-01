// Which interface this is. The Android app (and `?mobile=1` in a browser, for the tests) gets the touch layout of
// `mobile/`; everything below it (API, terminal, file panel, editor, task manager, dialogs) is the same code.
const query = new URLSearchParams(location.search);

export const isMobile: boolean = query.get('mobile') === '1' || (/Android/.test(navigator.userAgent) && '__TAURI_INTERNALS__' in window);
