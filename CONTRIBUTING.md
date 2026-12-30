# Contributing

Thanks for taking a look. DevHub is a personal, local-first desktop app, so the scope stays
small, but bug reports and focused pull requests are welcome.

## Setup

Requirements: macOS or Windows, Rust via rustup (toolchain pinned in `rust-toolchain.toml`),
Node 24+ and pnpm (`corepack enable`).

```bash
pnpm install
pnpm --filter @devhub/web exec playwright install chromium webkit   # first E2E run only
pnpm dev                                                            # UI + dev-only test server
pnpm --filter @devhub/desktop app                                   # the desktop app (debug)
```

## Before opening a pull request

```bash
pnpm check      # format, secret scan, docs check, lint, typecheck, unit tests, E2E (Chromium + WebKit)
cargo test -p devhub-core && cargo clippy --workspace --all-targets -- -D warnings
```

- Write tests with each change (Rust: `crates/devhub-core/tests`, UI: Vitest next to the file,
  flows: `apps/web/e2e`). Tests use the fakes in `packages/fakes`, never real services.
- Prove that it works, and put the proof in the pull request: for a bug, how to make it happen and
  that it is gone; for anything on a screen, captures before and after (made-up data only); what you
  tested, and what you did not.
- Code, comments and commit messages are in English. UI text is English with Thai as a second
  language, so write both: `t('Save', 'บันทึก')` from `@devhub/shared` in the UI, and `t(...)` /
  `tr!(...)` from `crates/devhub-core/src/i18n.rs` in Rust. Produce the text at render time (not
  in module-level constants) so it follows the language switch.
- A change users can see also updates `docs/demo.html` and the docs that describe it.
- Keep commits small, with clear messages, and add a line to `CHANGELOG.md` for user-visible
  changes.
- Never commit secrets, `.env`, databases or real personal/company data. Use made-up names
  (Acme, Northwind, Alex) in tests and docs.
- Changes to the security rules (`docs/SECURITY.md`, `CLAUDE.md` → "Non-negotiable security
  rules") need a test that proves them and a note in the pull request.

## Releasing

The version rules and the checks before a release are in [docs/RELEASING.md](docs/RELEASING.md).

## Where things are

See the layout table in [README.md](README.md) and the architecture notes in
[CLAUDE.md](CLAUDE.md). Performance budgets are checked by `pnpm perf`.
