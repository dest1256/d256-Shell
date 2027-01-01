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
- Stages 1-4a: code written (Android project, Kotlin plugin, touch interface, export/import, "This phone", 7 catalogs).
- Debug APK (x86_64) builds in the Android image: `bash scripts/android.sh bash scripts/build-android.sh --debug`.

## Checked
- `check-fast.sh`: green (306 unit tests of the core).
- `e2e/tests/mobile.spec.ts` (browser, `?mobile=1`, Android stubbed): 2 passed.
- Not run yet: anything on an emulator or a phone, `check-all.sh`, the Windows build.

## Next
Emulator tests; CI job for the APK; CHANGELOG, README; `check-all.sh`; stage 5 if time is left.
