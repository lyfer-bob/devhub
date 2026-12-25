# Releasing a version

A version goes to GitHub only after every check below has passed. If one fails, stop, fix it and
start again from step 2. Never skip a check, lower a limit or push first and check later.

## 0. Wait until all work is in

A release takes everything at once. Before step 1, every working session on this project (Claude
sessions, other checkouts and worktrees) is finished, its work is committed and merged, and nothing
is still being edited:

```bash
git worktree list && git status --short && git branch --no-merged
```

If one is still working, wait for it. Do not release without its work and do not commit it half done;
only the owner can decide to leave something out. Look again right before the push: a new commit or
edit since the review means going back to step 3.

## 1. Pick the number

`MAJOR.MINOR.PATCH`, always higher than the last one. A published number is never reused.

| Part  | When                                                                                      | Example       |
| ----- | ----------------------------------------------------------------------------------------- | ------------- |
| MAJOR | People must do something: data or settings are not carried over, an OS is no longer supported | 1.4.2 → 2.0.0 |
| MINOR | A feature was added, changed or removed                                                    | 1.4.2 → 1.5.0 |
| PATCH | Only fixes, speed or docs                                                                  | 1.4.2 → 1.4.3 |

## 2. Update the version everywhere

- `apps/desktop/package.json`, `apps/desktop/src-tauri/tauri.conf.json`
- `version` in `apps/desktop/src-tauri/Cargo.toml`, `crates/devhub-core/Cargo.toml` and
  `crates/devhub-testserver/Cargo.toml`, then `cargo metadata --offline > /dev/null` to update
  `Cargo.lock`
- the version badge in `README.md`, and the version under the name in the sidebar of
  `docs/demo.html` (the app itself reads its version from the core; until the tag is built, a local
  build shows it as `X.Y.Z (pre-release)`)
- `CHANGELOG.md`: rename **Unreleased** to `X.Y.Z — YYYY-MM-DD`. Write what changed for the
  person using the app, including anything removed.

## 3. Look through everything

The version bump is not the release. Read `git diff vLAST..HEAD` (in the public copy: the last tag)
and go through each part below **with that list of changes in hand**. "Nothing changed here" is an
answer only after looking. Fix what is behind first; do not write it down for later.

| Part          | What to look at                                                                                                                                                                                       |
| ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `source`      | No leftovers: dead code, debug output, unused dependencies, texts that name something that is gone. Both languages for every new text. No branch, repo, ticket, customer or person from real work in tests and samples: add such names to `.private-terms`.                                                                |
| `demo`        | `docs/demo.html` shows every feature, page, wording and style of the app. Open it next to the app, in both themes.                                                                                    |
| `screenshots` | `pnpm --filter @devhub/web screenshots`, then look at every picture: today's UI, made-up data only, nothing cut off.                                                                                  |
| `comments`    | Comments that name files, functions or behaviour that changed.                                                                                                                                        |
| `docs`        | `README.md`, `docs/INSTALL.md`, `docs/PLAN.md`, `docs/POINTS.md`, `docs/TASKS.md`, `CONTRIBUTING.md`, `CLAUDE.md`, `apps/desktop/README.md`: every statement is true for this version.                 |
| `config`      | `.env.example`, `tauri.conf.json`, capabilities, `package.json` files, the workflows: names, versions, minimum OS and tools.                                                                          |
| `security`    | `docs/SECURITY.md` row by row, and `SECURITY.md`.                                                                                                                                                     |

Something found that cannot be fixed now goes into the work log as `OPEN: …` and is told to the
owner. A release is blocked while an `OPEN:` is left, so either fix it or let the owner decide, then
reword the note.

Commit, then record what you looked through and commit that file too:

```bash
node scripts/check-release.mjs --reviewed source,demo,screenshots,comments,docs,config,security
```

It writes `docs/release-review.json` with a fingerprint of the source. Any later change to the source
makes it invalid, and the release check fails until everything was looked through again.

## 4. Check

```bash
pnpm check
```

```bash
cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings
```

```bash
pnpm perf
```

Commit, then:

```bash
pnpm check:release --release
```

It fails when a file still has another version, the changelog is not ready, something is not
committed, the review of step 3 is missing or older than the source, or an `OPEN:` note is left. In
every run (also in `pnpm check` and CI) it compares the demo, the docs and `.env.example` with the
source: pages, colours, text sizes, bot commands, settings keys, links and `pnpm` commands. Do not pipe these commands (`| tail`): that hides a failure.

Then build the app (`cd apps/desktop && pnpm bundle`), open it, and try what changed.
Highlights, scrolling and anything else drawn by WebKit are judged in this app, with a long session:
the WebKit of Playwright did not show the old colours that find once left on the page.

## 5. Push and wait for CI

Push the release commit and wait until **CI** is green on GitHub. A red run means no release: fix it
in a new commit first.

## 6. Tag and publish

Only with green CI, on that same commit:

```bash
git tag vX.Y.Z && git push origin vX.Y.Z
```

The tag starts the **desktop** workflow. It checks that the tag matches the version, builds the macOS
and Windows installers and starts each app once. When it is green, create the GitHub Release from the
tag, use the changelog section as its text, and attach the `.dmg` and `-setup.exe`.

If something is wrong after publishing, release a new PATCH version. Do not move or reuse the tag.
