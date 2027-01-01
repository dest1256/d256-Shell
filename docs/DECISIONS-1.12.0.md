# 1.12.0 — decisions taken without the owner

Each is the safer choice; change any of them later.

1. The approved demo `mockups/android.html` is committed: it holds only invented data, and the screens are compared
   with it.
2. The Android image is separate (`.devcontainer/Dockerfile.android`): the dev image is not built again. JDK 17 of
   Debian, command-line tools 20.0 (checked by SHA-256), platform 36, NDK r28c (16 KB pages by default).
3. Idea, not built: a root mode and helpers such as Shizuku for "This phone" (processes, stopping apps).
