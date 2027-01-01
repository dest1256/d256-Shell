# How to publish an update

Work goes on in a branch named after the version (`X.Y.Z`), made from the newest version branch or from `main`.

1. **Raise the version** (rules in [VERSIONING.md](VERSIONING.md)):
   `bash scripts/bump-version.sh patch` (fixes) · `minor` (new features) · `major` (incompatible changes).
   The script changes the number everywhere and adds a heading to `CHANGELOG.md`.
2. **Describe the changes** in `CHANGELOG.md` under the new heading (Added / Changed / Fixed); the date is that of the release.
3. **Review the ignored advisories** (`.cargo/audit.toml`, `deny.toml`): remove an ID as soon as the audit passes without it.
4. **Check** (on the host, needs only Docker): `bash scripts/check-all.sh`
5. **Push the branch** `X.Y.Z`. Two workflows run on every push to it:

   | Workflow | Jobs |
   |---|---|
   | `build` (build.yml) | `build-windows-x64`, `build-linux-x64` |
   | `arm64` (arm64.yml, also by hand) | `arm64-windows`, `arm64-terminal-windows-x64`, `arm64-linux` |

   The Windows x64 program to try by hand is `d256Shell.zip` in the artifact `d256Shell-windows-x64` of `build`.
6. **Say what was not tried by hand on Windows**, then look at every condition without sending anything:
   `bash scripts/release.sh X.Y.Z --dry-run`
7. **Release**, after the owner's decision: `bash scripts/release.sh X.Y.Z --windows-unchecked "..."`.
   It repeats the checks, moves `main` to the commit of the branch (fast-forward only), pushes the tag `vX.Y.Z`, waits for
   `release.yml` and compares the files of the release and their checksums. Interrupted, it can be started again.

`release.yml` checks the same by itself (`scripts/ci/release-gate.sh`): it builds nothing for a tag whose commit is not in
`main`, or has no green `build` and `arm64` run on its version branch.

`release.sh` needs `git`, `curl` and `jq`, and a token that may read the Actions of the repository in `GH_TOKEN` or in the file
`~/.d256_gh_token` (without one the public API allows only 60 requests an hour).

Rules: never force-push, never move or delete a published tag, never rewrite pushed commits; a mistake in a release is corrected by
a new version.
