# 1.12.0 — decisions taken without the owner

Each is the safer choice; change any of them later.

1. The approved demo `mockups/android.html` is committed: it holds only invented data, and the screens are compared
   with it.
2. The Android image is separate (`.devcontainer/Dockerfile.android`): the dev image is not built again. JDK 17 of
   Debian, command-line tools 20.0 (checked by SHA-256), platform 36, NDK r28c (16 KB pages by default).
3. Idea, not built: a root mode and helpers such as Shizuku for "This phone" (processes, stopping apps).
4. The Android project (`src-tauri/gen/android`) is committed, with the Gradle wrapper of the Tauri template. New
   Android libraries beyond that template: `androidx.biometric` 1.1.0 (official, pinned).
5. compileSdk and targetSdk 36 (the template asks for 37): 36 is the current stable platform of the image.
6. The interface needs Android System WebView 110 or newer (what the shared interface is built for). An older one is
   told in a system dialog; Android 7 itself works once its WebView is updated.
7. "Release" APK of CI: not debuggable, signed with the debug key of the building machine. No release key is made.
8. The phone locks after 5 minutes without actions (the computer default stays). Locking by the button ends the open
   sessions, as on the computer; the idle lock covers them and keeps them.
9. Files go through the app's cache, streamed (64 KiB): from the chooser to the cache before an upload, from the cache
   to the chosen folder after a download. Only `content://` addresses of other apps are taken.
10. Fingerprint: the key of the vault (not the master password) is stored, encrypted by an Android Keystore key that
    needs a fingerprint. The key passes through Java strings, which cannot be wiped.
11. On a tablet the files stand beside the terminal. The two-pane manager "this device ↔ server" of the demo is not
    built: Android gives no free view of the phone's files without the all-files permission.
12. No local terminal, no "this computer", no system `ssh`/`sftp` on Android.
13. A connection that drops is tried again after 5 seconds; running programs on the server are not restored.
14. The export file is `.d256x`; a password of at least 8 characters; on a duplicate without a choice it is skipped.
15. CI job `build-android` offers the APK as the artifact `d256Shell-android`. It is not added to GitHub releases
    (`release.yml`): each run signs with its own debug key, so one APK would not install over another. Add it there
    once the release key exists.
16. On Android the terminal is drawn by xterm's DOM renderer: with WebGL the letters came out broken on the emulator.
17. The desktop fonts (Cascadia, Consolas) are not on phones; none is bundled (it would be a new dependency). The
    system monospace is used.
18. Tauri asks for Jackson 2.15.3, which dies at start on Android 7 (classes of Android 8). The Gradle build forces
    2.13.5, the last official line made for Android 7. Look at it again when Tauri is updated.
19. The monitor bar at the bottom of the PC window is not on the Android tablet: the approved demo has none.
20. Android may replace the app's window (a change of the system's looks, for one): the native plugin always acts on
    the window of now, not on the one it was made with.
21. "Find by window" is a button to hold and drag (as in Spy++), not a mode in which the next click anywhere is taken.
22. "Disconnect session" takes the screen away and leaves the programs running; signing a user out (which ends them)
    is not offered.

## Second night: the test gate

23. The run of 28 e2e tests instead of 224: **the cause was not found**; its log was overwritten by the next run.
    What is known: it lasted 5.2 minutes (half the usual), nothing "failed", and the gate read only "passed",
    "failed", "✘" and "Error" — a run that was interrupted or left tests "did not run" would have passed, and
    `test-e2e.sh` lost Playwright's exit status behind `| tail`. No out-of-memory message in the kernel log.
    Both holes are closed: the gate now counts.
24. Found on the way: the "SKIPPED" search of the gate could never match (Rust hides the output of a passing test), so
    a test that skipped itself was counted as passed. The counter asks for that output and wants such a test listed.
25. Test APK (owner's wish): package `com.dest1256.d256shell.test`, name "d256 Shell Test", a permanent key. The key
    (`src-tauri/gen/android/test-only.keystore`, password `android`) is **committed to the public repository**: the
    only way for CI to keep one key without adding a secret to GitHub, which is the owner's to do. The price: anyone can
    sign an APK that installs over the test app. It is never to sign a release. It replaces 7 and the debug key of 15.
    To make it private later: a repository secret, and the file removed (the old key stays in history, so a new one).
26. Cyrillic typed into a server whose locale is `C` is garbled by bash itself. The program sends no locale, on the PC
    or on Android, and does not start to: it would change the server's environment. With a UTF-8 locale it is right.
27. Settings with nothing behind them on a phone (tabs, restoring, updates, mouse, system ssh and its engines, SFTP
    manager panels, drag-out, compression before upload, the monitor bar) are not offered on Android, in the dialog,
    in its search and in the settings of a folder or server. Their values stay as they are.
28. Where Android differs from `mockups/android.html`, on purpose. The demo was a sketch; the order of the same night
    was "as the PC program", so what is shared code stays as on the PC: no separate command line under the terminal (the
    real terminal takes the typing), no search button in the files head, the PC's breadcrumbs instead of path chips, the
    PC's toolbar instead of the bottom "Upload / Folder" bar, the PC's task manager and server form (no "Login",
    "Folder", "Via host" lists in it), the PC's name "Search sessions". The server list also has "This phone" and the
    menu of each server.
29. What the demo has and the app lacked was added: the count of open sessions above the list, a "⋮" on every file row,
    the terminal font size (A−/A+) and the editor of the key row in Settings.
30. A new language needs the window loaded again. With sessions open the PC asks: close them now, or change later
    (when the last tab with a session or unsaved text is closed). Android does not ask and changes it when the sessions
    are closed. Before loading, the core closes everything, so no shell is left unseen.
31. Android: a dead render process is answered by making the activity again (a client around the one of Tauri handles
    `onRenderProcessGone`). The core keeps the sessions and terminals; the page writes what it has open into the core's
    memory every second, never a password, and the new page takes it over; a terminal shows the output of the shell that
    runs, not of shells ended before it. The old WebView is destroyed with its window. A fourth death within a minute asks before
    it draws again. Before Android 8 the system does not tell of it. On the PC nothing was done: there a dead renderer
    does not end the program, but the screen is not restored either.
32. What is typed during a reconnection is kept in the page's memory, at most 10 minutes, until the lost parts of that
    server are back and a minute more (ssh of a new terminal may still ask). JavaScript strings cannot be wiped. A
    one-time code is never reused; "save the password" is not ticked by itself.
33. While the user has not answered, no connection waits: the attempt is given up and made again with the answer, so
    the server's login time limit cannot fail it. A terminal of the system ssh is the exception: its process waits for
    the answer, and the server may end the login (`LoginGraceTime`, 2 minutes by default); Enter starts it again.
34. Connections that are made again after a break run one at a time for each server: a wrong password reaches it once,
    not once for every session.
35. Android keyboard in the terminal (`phoneKeyboard` in `ui/src/terminal.ts`). The cause of the repeated word: xterm
    left what it had sent (a space, a capital, a composed word) in its hidden field, the keyboard took the word up
    again as its composition, and it was sent once more. A second fault: for a soft key (code 229) xterm compares the
    field before and after in a timer and now and then loses a letter. On the phone the text is now taken from the
    input events and the field is emptied after each sending, except for one line break (in an empty field Backspace
    reaches nobody). Compositions stay with xterm; a word whose composition is cut by a lost focus is sent by us.
    `autocomplete="off"` gives `TYPE_TEXT_FLAG_NO_SUGGESTIONS`; "do not learn" (`IME_FLAG_NO_PERSONALIZED_LEARNING`)
    is added in `onCreateInputConnection` through wry's `WRY_RUSTWEBVIEW_CLASS_EXTENSION` (`.cargo/config.toml`).
    Events recorded on the emulator for `echo $MARK-$((30+3))`, the field holding ` MARK` after the last `)`:
    the keyboard takes the word up (`compositionstart`, `compositionupdate "MARK"`), then Enter. Good run: xterm sends
    nothing and `\r`. Bad run: the release of Shift comes between the composition and Enter, and xterm sends `K` and
    `\r`; in longer cases the whole word went again.
    No delays, no filtering of repeats. The PC is as it was. Text fields of the phone have `autocapitalize` and
    `autocorrect` off (`h` in `ui/src/dom.ts`).
36. "Allow running commands on servers": one gate in every connection (`crates/core/src/commands.rs`), set from the
    general value or the server's own (no folder level: the task asked for general and server). Quick connections follow
    the general value. Tabs of one server share a connection and so the gate. Reading commands are ended on switch-off by
    a wrapper that kills their process group when the channel input closes; actions already sent (a service restart, a
    signal) are left to finish. The owner's wording of the warning was corrected from the code: the Users page and folder
    sizes keep working over SFTP, "Who uses it" finds less, and priority and affinity are unavailable too.
