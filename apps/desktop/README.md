# DevHub desktop (Tauri 2)

The DevHub app for macOS and Windows.

- `src-tauri/src/lib.rs` runs the Rust core (`crates/devhub-core`) in-process and bundles the UI
  (`apps/web`). The page reaches the core through one Tauri command (`api`) plus core events:
  no HTTP server, no listening port.
- Least privilege: `capabilities/main.json` allows only the `api` command and listening to events.
  Everything native runs in Rust: tray, notifications, opening links (https only, system
  browser), downloads (to the Downloads folder, safe file names, never overwrites).
- The Claude sidecar (`apps/sidecar`, a Node single executable) is the only other process; it runs
  the Claude Agent SDK and talks to the core over stdio.
- The tray shows the next meeting; a native reminder comes 5 minutes before a meeting starts.
- Closing the window keeps DevHub in the tray. Quit from the tray menu (or Cmd+Q).
- One instance per data folder (`devhub.lock`); a second launch brings the open window to the front. Another
  process that uses the same data folder gets an "already in use" page instead.

## Build

```bash
pnpm --filter @devhub/desktop bundle     # web + Claude sidecar + .app/.dmg (or .exe on Windows)
pnpm --filter @devhub/desktop app        # quick debug build, no installer
pnpm --filter @devhub/desktop test:rust  # Rust unit tests
```

A build made here shows its version as `X.Y.Z (pre-release)`. Only the `desktop` workflow, run on a
version tag, builds with `DEVHUB_RELEASE=1` and shows the plain number.

The Rust toolchain comes from the root `rust-toolchain.toml`. Output: `.app` + `.dmg` on macOS,
an NSIS `-setup.exe` on Windows (build each on its own OS; the sidecar can't be cross-built). On
macOS, if the DMG step hangs on "Finder got an error: AppleEvent timed out", build with `CI=true`
(skips the Finder window styling). The `desktop` GitHub Actions workflow builds both.
Step-by-step setup for each OS: [docs/INSTALL.md](../../docs/INSTALL.md).

## Signing (optional, costs money)

Builds are **unsigned** (ad-hoc on macOS). That is fine on your own machines:

- macOS: first launch → System Settings → Privacy & Security → Open Anyway (macOS 12–14: right-click
  DevHub.app → Open), or `xattr -dr com.apple.quarantine /Applications/DevHub.app`.
- Windows: SmartScreen → More info → Run anyway.

To sign later: Apple Developer Program (USD 99/year) for Developer ID + notarization — set
`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`,
`APPLE_PASSWORD`, `APPLE_TEAM_ID` in CI. Windows: a code-signing certificate or Azure Trusted Signing.
Auto-update (`tauri-plugin-updater`) is not wired yet: it needs an update signing key (free,
`tauri signer generate`) and a place to host releases (GitHub Releases is free).
