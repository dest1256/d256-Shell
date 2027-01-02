# 1.12.0 — state of the work

Branch `1.12.0`, made from `1.11.2`. Approved demo: `mockups/android.html`.

## Stages (the task)
1. Android base: same repository, core and UI; Android 7+, arm64 and x86_64; only the built-in SSH; vault in the app's
   private folder, `allowBackup=false`; CI builds a debug-signed APK and offers it (no release key).
2. Screens after the demo: servers and folders, terminal with the key row, files, editor, task manager of a server,
   "who uses it", keys, jump hosts, settings, 8 languages. Phone and tablet, rotation, Back, the keyboard does not cover
   the input; rotating or minimising loses neither session nor text.
3. Phone specifics: connections kept in the background by a service with a notification, quick reconnect; files through
   the system chooser and "Share", big files streamed; fingerprint through Android Keystore (off by default, the master
   password is stored nowhere); screenshot protection on password screens.
4. PC and Android: export / import of servers in one encrypted file, choice of servers, resolution of duplicates; the
   vault format does not change; private keys are left out unless ticked.
4a. Android only, after 4 and before 5: "This phone" beside the servers, a task manager of the phone itself.
   - Performance without special permissions: memory, storage, battery (charge, temperature, current), network (speed
     and traffic since boot), core frequencies and thermal state where available, uptime. Looks like the server's.
   - Apps: only after the user turned on "Usage access"; before that an explanation and a button to the settings page.
     Usage time, last opened, size, traffic; a button opens the system page of the app.
   - What Android does not give is not drawn: no invented percentages or zeros, CPU load is not computed from
     frequencies (nor are frequencies called load). One line explains why there are no processes.
   - Nothing of it leaves the phone or goes to a log; collected only while the screen is open.
   - No root mode and no helpers like Shizuku now (an idea in the decisions).
   - Tests and emulator screenshots; some figures of an emulator are not real: mark what to check on a phone.
5. PC only, only if 1–4 are done: window picker "find the process" (Windows); startup list: publisher, Store apps,
   shortcuts on local Linux; Users: "Disconnect session" with confirmation.

## Look of the Android interface (owner, during the night)
The style exactly as the PC program: the same themes, colours, icons, fonts, names and charts, taken from the shared
code, not redrawn copies; no Material look except system windows. Layout after `mockups/android.html`. On a tablet and
in landscape from 900 px: as close to the PC as possible (list left, tabs on top, terminal and files side by side).
The morning report has pairs of pictures: one screen on the PC and on Android.

## Rules of the night (short)
Commit after each finished piece, push only branch `1.12.0`; never main, tags, releases. `check-fast.sh` after each
piece, `check-all.sh` at the end of a stage. Android SDK/NDK/JDK only in Docker. Gradle and Rust builds never at once.
Stuck for over an hour: write why, go on.

## Done
- Stages 1-4a: Android project, Kotlin plugin, touch interface, export/import, "This phone", 7 catalogs, CI job
  `build-android`, CHANGELOG, README.
- Stage 5: find by window, publisher, Store startup tasks (Windows), desktop autostart (Linux), disconnect session
  (Windows).

## Second and third night
- Test gate: every suite runs through a counter (found = passed + listed skips), CI too. Why the e2e run of the first
  night had 28 tests is not known (decision 23).
- Test APK: `com.dest1256.d256shell.test`, "d256 Shell Test", a permanent test-only key (decision 25).
- Found on the emulator and fixed: "Who uses it" did not fit a phone; cut texts in Russian and in the task manager;
  sharing into itself did nothing; copies made for an upload stayed in the cache; a language change left shells running
  on the server; the export of the settings was lost in a temporary copy; the copy of a key file stayed in the cache;
  messages of a wrong password and a broken export file; deleting a folder with a non-UTF-8 name.
- Added after comparing with the demo: count of open sessions, "⋮" on file rows, font size, editor of the key row.

## Checked
- `check-all.sh` with the counters: green (core 312; integration 93: 91 and 2 listed skips; terminal 61; old OpenSSH
  clients 33; e2e 225: 224 and 1 listed skip).
- CI on `c880eeb`: `build` (Linux, Android, Windows x64) and `arm64` green.
- The APK built by CI on `c880eeb` on the emulator (Android 14): the whole of `scripts/android-test.sh`, 20 steps of
  20. Getting there took fixes of the scenario only (several open sessions, the chooser's preview button, waiting for
  the layout, questions asked again at a reconnection); no fault of the app showed in those runs.
- `.d256x`: the files of Windows (written by CI), Linux and Android open in the unit tests of the core; on the Android
  emulator the Linux file was imported, the Windows file opened. A wrong password, a cut and a changed file give an
  error and change nothing.
- Emulator, Android 14: keys (with and without passphrase), jump host, "who uses it", Russian interface, Cyrillic from
  the on-screen keyboard, the 8 languages on a phone, fingerprint (right and wrong finger, after a restart), "Share"
  both ways, 1 GB up and down (SHA-256 equal; app memory about 100 MB, WebView under 100 MB), tablet screens.

## Checked on `524ac36` (the latest code)
- `check-all.sh` green: core 312; integration 93 (91 and 2 listed skips); terminal 62; old OpenSSH clients 33; e2e 232
  (231 and 1 listed skip). Before that, three faults of PC browser tests were found and removed: two races in the tests
  and one in the program (a tick of the monitor column lost while it was being saved).
- CI: `build` and `arm64` green. The APK of CI on the emulator (Android 14): `scripts/android-test.sh`, 21 steps of 21;
  the byte checks of the keyboard below, Latin and Cyrillic, and the 200 repeats.

## The keyboard (decision 35)
- Emulator, Android 14, its own keyboard, the bytes that reached the test server compared: Latin and Cyrillic, fast
  typing, Backspace inside a word, Shift and punctuation, Ctrl and Alt of the key row, Enter right after a word; the
  line that failed 1 time of 8 sent 200 times with nothing repeated or lost.
- Through the input method interface of the web view: Japanese composition, a suggestion taken, voice-like phrases,
  rotation and background in the middle of a word. Paste through the button. The editor: the keyboard's typing,
  Cyrillic, composition, rotation.

## One intermittent failure, cause not found (2027-01-02)

`reconnect.spec.ts`, "a page that is loaded again…" (phone), failed once in a full run: the editor held
`unsaed-wordsv` for the typed `unsaved-words`, one letter at the end. The editor was not changed with it. Not seen again
in over 250 runs of that test alone (an event log was on). The test now also checks the text right after typing, so the
next failure tells whether the typing or the takeover did it. It may be a real fault of the editor on the phone.

## Not checked
- A real phone or tablet, a real fingerprint sensor, a real Android keyboard of another maker (Gboard, Samsung), a
  real Japanese keyboard, real voice typing.
- Windows by hand: find by window, publisher, Store tasks, disconnect session, export/import.
- Android 7: only the start (the image's WebView is too old for the interface). arm64 APK: built, never run.
- The 8 languages on the tablet layout.

## Before the release
- One question at a time after a break, answers reused for the server; a dead renderer on Android; a new language with
  open sessions (decisions 30-34). Tests: `e2e/tests/reconnect.spec.ts`, one test of the terminal suite, and the steps
  `network` and `renderer` on the emulator.

## Known
- A render process of the PC's web view that dies is not restored (decision 31).

## Next
The owner's check; then the release on "выпускай 1.12.0" (release key and APK in `release.yml` first).
