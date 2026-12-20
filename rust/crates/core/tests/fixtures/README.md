# Fixtures written by the OLD program

`old_data/` is a data folder created by the old (Tauri) version: invented hosts, a test master password. Put its files here
as they are (`vault.bin`, `settings.json`, optionally `known_hosts`, `vault.bin.bak`); `tests/old_files.rs` then reads them
on every run. The test works on a COPY in a temporary folder; the originals are never written.

The master password is not stored in the repository: give it to the test in the environment variable
`D256_FIXTURE_MASTER`, or (only for a throw-away test password) in `old_data/MASTER.txt`, one line. Without the folder the
test is skipped and says so.
