// The phone keyboard in the terminal: what reaches the shell is what was typed, once. The browser stands for the web
// view of Android; compositions (Japanese, voice typing, a suggestion) are made through its input method interface.
// What needs the real keyboard of Android is checked on the emulator.
import { test, expect, Page } from '@playwright/test';
import { Bridge, startBridge } from '../fixtures';
import { acceptHostKey, createVault, PASS, rpc } from '../helpers';

let bridge: Bridge;
test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });
test.afterEach(async () => bridge?.stop());

async function terminal(page: Page): Promise<void> {
  bridge = await startBridge();
  await page.addInitScript(() => {
    (window as unknown as { __d256Native: (m: string) => unknown }).__d256Native = (m) => (m === 'bioAvailable' ? { available: false, enrolled: false } : {});
  });
  await page.goto(`${bridge.url}/?mobile=1`);
  await createVault(page);
  await rpc(bridge.url, 'save_server', { name: 'Keys', host: 'sshd-password', port: 22, username: 'tester', password: PASS });
  await page.reload();
  await page.getByTestId('server-item').first().click();
  await acceptHostKey(page);
  await page.locator('.m-session .term-host').click();
  await expect.poll(() => page.evaluate(() => (document.querySelector('.m-session [data-testid="terminal"]') as unknown as { __term: { buffer: { active: { cursorX: number } } } }).__term.buffer.active.cursorX)).toBeGreaterThan(0);
  await page.evaluate(() => {
    const w = window as unknown as { __sent: string };
    w.__sent = '';
    (document.querySelector('.m-session [data-testid="terminal"]') as unknown as { __term: { onData(f: (d: string) => void): void } }).__term.onData((d) => (w.__sent += d));
  });
}

/** What the terminal sent since the last call, once it is quiet. */
async function sent(page: Page): Promise<string> {
  await page.waitForTimeout(200);
  return page.evaluate(() => {
    const w = window as unknown as { __sent: string };
    const s = w.__sent;
    w.__sent = '';
    return s;
  });
}

test('phone keyboard: the field is not suggested to, and what is sent does not stay in it', async ({ page }) => {
  await terminal(page);
  const field = page.locator('.m-session textarea.xterm-helper-textarea');
  await expect(field).toHaveAttribute('autocomplete', 'off');
  await expect(field).toHaveAttribute('autocorrect', 'off');
  await expect(field).toHaveAttribute('autocapitalize', 'off');
  // a space and capital letters are what xterm leaves behind
  await page.keyboard.type('echo $MARK-$((30+3))');
  expect(await sent(page)).toBe('echo $MARK-$((30+3))');
  await expect(field).toHaveValue('\n');
  await page.keyboard.press('Enter');
  expect(await sent(page)).toBe('\r');
  await expect(field).toHaveValue('\n');
});

test('phone keyboard: compositions, commits without a key and deleting each arrive once', async ({ page }) => {
  await terminal(page);
  const ime = await page.context().newCDPSession(page);
  const compose = (text: string) => ime.send('Input.imeSetComposition', { text, selectionStart: text.length, selectionEnd: text.length });
  const commit = (text: string) => ime.send('Input.insertText', { text });
  const field = page.locator('.m-session textarea.xterm-helper-textarea');

  // Japanese: kana while composing, the chosen word at the end
  await compose('に');
  await compose('にほん');
  await compose('日本');
  await commit('日本');
  expect(await sent(page)).toBe('日本');
  await compose('ご');
  await commit('語');
  expect(await sent(page)).toBe('語');
  // a suggestion taken instead of the word being typed
  await compose('hel');
  await commit('hello ');
  expect(await sent(page)).toBe('hello ');
  // voice typing: whole phrases with no key
  await commit('list the files');
  expect(await sent(page)).toBe('list the files');
  await commit(' and Привет');
  expect(await sent(page)).toBe(' and Привет');
  await expect(field).toHaveValue('\n');
  // Enter while a word is being composed: the word, then Enter
  await compose('word');
  await page.keyboard.press('Enter');
  expect(await sent(page)).toBe('word\r');
  // a key with its own code ends a composition
  await compose('abc');
  await page.keyboard.press('Digit7');
  expect(await sent(page)).toBe('abc7');
  // the window loses the focus in the middle of a word
  await compose('half');
  await field.blur();
  await field.focus();
  expect(await sent(page)).toBe('half');
  // deleting by a soft keyboard, with nothing typed before
  await page.evaluate(() => document.execCommand('delete'));
  expect(await sent(page)).toBe('\x7f');
  await page.evaluate(() => document.execCommand('delete'));
  expect(await sent(page)).toBe('\x7f');
});

test('phone keyboard: a field is not capitalized or corrected on the phone, and left as it was on a computer', async ({ page }) => {
  bridge = await startBridge();
  await page.goto(`${bridge.url}/?mobile=1`);
  await createVault(page);
  await page.getByTestId('add').click();
  await page.getByTestId('add-server').click();
  for (const id of ['f-name', 'f-host', 'f-user']) {
    await expect(page.getByTestId(id)).toHaveAttribute('autocapitalize', 'off');
    await expect(page.getByTestId(id)).toHaveAttribute('autocorrect', 'off');
  }
  await page.goto(bridge.url);
  await page.getByTestId('add').click();
  await expect(page.getByTestId('f-host')).not.toHaveAttribute('autocapitalize', 'off');
});
