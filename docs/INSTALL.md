# Install and build DevHub

DevHub is a desktop app for **macOS** and **Windows**. This guide covers:

1. [Installing a ready-made build](#1-install-a-ready-made-build) (no tools needed)
2. [First run: connecting your accounts](#2-first-run-connect-your-accounts)
3. [Building the installers yourself](#3-build-from-source) on [macOS](#build-on-macos) and [Windows](#build-on-windows)
4. [Building both installers with GitHub Actions](#4-build-both-installers-with-github-actions) (no local setup)
5. [Troubleshooting](#5-troubleshooting)

> [!NOTE]
> Builds are **unsigned** (no paid Apple or Windows certificate). macOS and Windows will warn you
> the first time you open the app. That is expected; the steps below show how to get past it.

---

## At a glance

|                     | macOS                                   | Windows                                        |
| ------------------- | --------------------------------------- | ---------------------------------------------- |
| Supported versions  | macOS 12 Monterey or newer              | Windows 10 or Windows 11, 64-bit               |
| Installer           | `DevHub_<version>_aarch64.dmg` (Apple Silicon) | `DevHub_<version>_x64-setup.exe` |
| Installs to         | `/Applications/DevHub.app`              | your user folder (no admin rights needed)      |
| Your data           | `~/Library/Application Support/DevHub/` | `%APPDATA%\DevHub\`                            |
| Tokens and secrets  | macOS Keychain                          | Windows Credential Manager                     |
| Logs                | `~/Library/Logs/tech.devhub.app/`       | `%LOCALAPPDATA%\tech.devhub.app\logs\`         |

Everything stays on your computer: there is no DevHub server and no account to create.

---

## 1. Install a ready-made build

Download the installer from the [latest release](https://github.com/lyfer-bob/devhub/releases/latest)
(under **Assets**).

### macOS

1. Open `DevHub_<version>_<arch>.dmg` and drag **DevHub** into **Applications**.
   - Releases are for Apple Silicon (M1 and newer). On an Intel Mac, [build it yourself](#build-on-macos).
     Not sure? Apple menu → About This Mac → "Chip" (Apple M…) or "Processor" (Intel).
2. Open DevHub from Applications. Because the app is unsigned, macOS blocks the first launch:
   - **macOS 15 Sequoia and newer:** open **System Settings → Privacy & Security**, scroll down to
     _"DevHub" was blocked_, click **Open Anyway**, then confirm.
   - **macOS 12–14:** right-click (or Control-click) DevHub.app → **Open** → **Open**.
   - Or, from Terminal, in one step:

     ```bash
     xattr -dr com.apple.quarantine /Applications/DevHub.app
     ```

3. You only need to do this once. After that DevHub opens normally.

### Windows

1. Run `DevHub_<version>_x64-setup.exe`.
2. Windows SmartScreen shows _"Windows protected your PC"_ because the installer is unsigned.
   Click **More info → Run anyway**.
3. The installer puts DevHub in your user folder and adds it to the Start menu. No admin rights
   are needed.
4. DevHub uses Microsoft Edge WebView2, which is already part of Windows 10 and 11. If it is
   missing, the installer downloads it for you.

### Updating and uninstalling

- **Update:** install the new version over the old one. Your data and connections are kept.
  (There is no auto-update yet.)
- **Uninstall on macOS:** choose **Quit DevHub** in the tray menu, then move DevHub.app to the Trash. To
  remove your data too, delete `~/Library/Application Support/DevHub/` and the Keychain items
  named `dev.devhub.app`.
- **Uninstall on Windows:** Settings → Apps → DevHub → Uninstall. To remove your data too, delete
  `%APPDATA%\DevHub\` and the Credential Manager entries named `dev.devhub.app`.

---

## 2. First run: connect your accounts

Open the **Connections** page and connect the services you want, in any order. Each one is
optional, and **Open setup wizard** there walks you through all five. Nothing pops up by itself. DevHub never sees your passwords: tokens
go straight into the OS keychain, and the UI only ever shows "connected / not connected".

### What to install first

| Tool | Needed for | How to get it |
| ---- | ---------- | ------------- |
| **Git** | Git viewer, starting work on a task | macOS: `xcode-select --install` · Windows: [git-scm.com](https://git-scm.com/download/win) |
| **GitHub CLI** (`gh`) | PR and CI status | macOS: `brew install gh` · Windows: `winget install GitHub.cli` — then run `gh auth login` |
| **Claude Code** | The Claude page | Install it from [claude.com/claude-code](https://claude.com/claude-code) and sign in once in a terminal (run `claude`). On Windows, Claude Code also needs Git for Windows. DevHub keeps it up to date after that. |

You do **not** need Node.js, Rust or anything else to _run_ DevHub: the Claude helper is bundled
inside the app.

### The five connections

| Service | What you do | Notes |
| ------- | ----------- | ----- |
| **Notion** | Create an internal integration at [notion.so/my-integrations](https://www.notion.so/my-integrations), paste its token, then share your tasks database with the integration (database **⋯ → Connections**). | DevHub then asks which column is the title, status, due date, and so on. Any database layout works. |
| **Google Calendar** | Click **Sign in with Google** and pick your account in the browser. | Read-only access to your calendar. Needs a Google OAuth client ID ([see below](#google-oauth-client)). |
| **GitHub** | Click **Sign in with GitHub**. | Reuses your `gh auth login`; DevHub stores no GitHub token of its own. |
| **Claude Code** | Nothing, if you are signed in to Claude Code on this computer. | Each person uses their own Claude account (or pastes their own Anthropic API key). |
| **Telegram** | Create a bot with [@BotFather](https://t.me/BotFather), paste its token, then send the 6-digit pairing code DevHub shows to your bot. | Only your paired Telegram account can use the bot. A kill switch is on the Telegram page. |

### Google OAuth client

Google sign-in needs an OAuth **client ID** of type _Desktop app_ (free):

1. In [Google Cloud Console](https://console.cloud.google.com/), create a project (or pick one).
2. **APIs & Services → Library**: enable the **Google Calendar API**.
3. **OAuth consent screen**: choose _External_ (or _Internal_ for a Google Workspace organisation),
   add the scope `.../auth/calendar.readonly`, and add yourself under **Test users**.
4. **Credentials → Create credentials → OAuth client ID → Desktop app**.
5. In DevHub, **Connections → Google → Change OAuth client**, paste the client ID and client secret
   (the secret is kept in the keychain), then **Sign in with Google**.

> [!TIP]
> While the consent screen is in **Testing**, only the test users you list can sign in, and Google
> asks them to sign in again every 7 days. To share one client with your team, add each person as a
> test user, or have each person create their own client (it takes about five minutes).

### Optional settings file

Plain settings — sprint length, which statuses count for points, leave names, "Break Down"
keywords, company holidays, statuses only your lead may change — can go in a `.env` file in the data folder (see
[At a glance](#at-a-glance)). Copy [`.env.example`](../.env.example), keep only the lines you need,
then press **Reload** on **Connections → Settings file (.env)**. Never put tokens in it: DevHub
refuses anything that looks like a secret.

### Language

DevHub is in English by default. Switch to Thai with the **EN | ไทย** button in the top bar (or
**⌘K / Ctrl+K → "language"**). The Telegram bot and the tray follow the same setting.

---

## 3. Build from source

You need the same tools on both systems:

| Tool | Version | Notes |
| ---- | ------- | ----- |
| [Rust](https://rustup.rs) via rustup | picked automatically | `rust-toolchain.toml` pins the exact version; rustup installs it on first build. |
| [Node.js](https://nodejs.org) | 24 or newer | Also used to build the bundled Claude helper. |
| pnpm | from `package.json` | Run `corepack enable` once; Node then provides the right pnpm. |
| Git | any recent | To clone the repo. |

> [!IMPORTANT]
> Build each installer **on its own operating system**: the `.dmg` on a Mac, the `.exe` on Windows.
> The bundled Claude helper is a native Node executable and cannot be cross-compiled. If you only
> have one of the two, use [GitHub Actions](#4-build-both-installers-with-github-actions) for the
> other.

### Build on macOS

**1. Install the build tools** (once):

```bash
xcode-select --install                                           # Apple compilers + git
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh   # Rust
brew install node                                                # Node 24+ (or use nvm / fnm / the nodejs.org installer)
corepack enable                                                  # pnpm
```

**2. Get the code and install dependencies:**

```bash
git clone https://github.com/lyfer-bob/devhub.git devhub
cd devhub
pnpm install
```

**3. Build the installer:**

```bash
pnpm --filter @devhub/desktop bundle
```

This builds the UI, the Claude helper and the Rust app, then packs them. It takes about 5–10
minutes the first time and much less after that. The results:

```text
target/release/bundle/macos/DevHub.app
target/release/bundle/dmg/DevHub_<version>_aarch64.dmg   # or _x64.dmg on an Intel Mac
```

**4. Install it:** open the `.dmg` and drag DevHub into Applications, or copy the app directly:

```bash
ditto target/release/bundle/macos/DevHub.app /Applications/DevHub.app
```

> [!TIP]
> A Mac builds for its own chip: Apple Silicon makes an `aarch64` build, an Intel Mac makes an
> `x64` build. To support both, build once on each kind of Mac (the GitHub Actions workflow builds
> for Apple Silicon only).

### Build on Windows

**1. Install the build tools** (once). In **PowerShell**:

```powershell
# Microsoft C++ Build Tools (the Rust compiler needs them)
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"

# Rust, Node.js 24+ and Git
winget install Rustlang.Rustup
winget install OpenJS.NodeJS
winget install Git.Git
```

Close and reopen PowerShell so the new tools are on your `PATH`, then:

```powershell
corepack enable
```

<details>
<summary>Prefer installers you click through?</summary>

- **C++ Build Tools:** download _Build Tools for Visual Studio_ from
  [visualstudio.microsoft.com/downloads](https://visualstudio.microsoft.com/downloads/) and tick
  **Desktop development with C++**.
- **Rust:** run `rustup-init.exe` from [rustup.rs](https://rustup.rs) and accept the defaults
  (the MSVC toolchain).
- **Node.js:** the LTS installer from [nodejs.org](https://nodejs.org) (version 24 or newer).
- **Git:** [git-scm.com/download/win](https://git-scm.com/download/win).

</details>

**2. Get the code and install dependencies:**

```powershell
git clone https://github.com/lyfer-bob/devhub.git devhub
cd devhub
pnpm install
```

**3. Build the installer:**

```powershell
pnpm --filter @devhub/desktop bundle
```

The first build downloads the NSIS installer tool by itself. The result:

```text
target\release\bundle\nsis\DevHub_<version>_x64-setup.exe
```

**4. Install it:** double-click the `.exe` (SmartScreen → **More info → Run anyway**).

> [!TIP]
> Long paths can break Windows builds. Clone into a short folder such as `C:\src\devhub`.

### Other useful commands

```bash
pnpm --filter @devhub/desktop app        # quick debug build of the app, no installer
pnpm --filter @devhub/desktop test:rust  # desktop unit tests
pnpm check                               # format, secret scan, docs, lint, typecheck, unit tests and E2E
```

---

## 4. Build both installers with GitHub Actions

The repository includes a workflow, [`.github/workflows/desktop.yml`](../.github/workflows/desktop.yml),
that builds the macOS `.dmg` and the Windows `.exe` on GitHub's own machines, runs the desktop
tests, and starts each app once as a smoke test. It uses no secrets and is free on public
repositories.

1. Push the code to your GitHub repository (or fork it).
2. Open the **Actions** tab → **desktop** → **Run workflow**.
   Pushing a version tag (`vX.Y.Z`) starts it as well.
3. When the run is green (about 15–20 minutes), scroll to **Artifacts** at the bottom of the run
   page and download:
   - `devhub-macos-latest` → the `.dmg` (Apple Silicon)
   - `devhub-windows-latest` → the `-setup.exe`
4. Unzip, then install as in [step 1](#1-install-a-ready-made-build).

To share a version with others, create a **Release** on GitHub (Releases → Draft a new release)
and attach the `.dmg` and `.exe`. Anyone can then download them without signing in to GitHub.

---

## 5. Troubleshooting

<details>
<summary><b>macOS says "DevHub is damaged and can't be opened"</b></summary>

The download got the quarantine flag. Run:

```bash
xattr -dr com.apple.quarantine /Applications/DevHub.app
```

</details>

<details>
<summary><b>"Another DevHub is using this data", or the window does not come back</b></summary>

Closing the window keeps DevHub running in the menu bar (macOS) or system tray (Windows). Use the
tray icon or open the app again to show it. If the page says another DevHub is using this data, choose
**Quit DevHub** in the tray first, then start it again.

</details>

<details>
<summary><b>macOS asks for your password after an update, or the Telegram bot says "Can't connect"</b></summary>

The builds are unsigned, so macOS treats each new version as a new app and asks again before it may
read your tokens from the Keychain. Enter your Mac password and choose **Always Allow** (it can ask
once per service). The bot starts by itself after that. If you pressed Deny, open the Telegram page
or press **Test** on the Connections page, and macOS asks again.

</details>

<details>
<summary><b>The macOS build hangs at "Finder got an error: AppleEvent timed out"</b></summary>

The DMG step styles a Finder window, which can time out. Build with that step skipped:

```bash
CI=true pnpm --filter @devhub/desktop bundle
```

</details>

<details>
<summary><b>The Windows build fails with "link.exe not found" or "MSVC"</b></summary>

The C++ Build Tools are missing. Install them (see
[Build on Windows](#build-on-windows)), open a **new** PowerShell window and build again.

</details>

<details>
<summary><b>The Claude page says Claude Code is not signed in or is too old</b></summary>

To sign in, open a terminal and run `claude` once. To update, click **Update now** on the Claude
card of the Connections page (or run `claude update` in a terminal). Then go back to the Claude page.

</details>

<details>
<summary><b>A new Claude model is missing from the model picker</b></summary>

The list comes from the Claude Code on your computer. Click **Update now** on the Claude card of
the Connections page, then reopen DevHub.

</details>

<details>
<summary><b>Stop DevHub from updating Claude Code</b></summary>

DevHub runs `claude update` in the background about 15 seconds after it starts, and once a day while
it stays open, but never while Claude is working. Turn off **Update by itself when DevHub starts** on
the Claude card of the Connections page to do it yourself. A new version is a download of about 300 MB.

</details>

<details>
<summary><b>Google sign-in says "access blocked" or keeps asking again</b></summary>

Your Google account is not a test user of the OAuth client, or the consent screen is still in
Testing (sign-in lasts 7 days). See [Google OAuth client](#google-oauth-client).

</details>

<details>
<summary><b>Where are the logs?</b></summary>

- macOS: `~/Library/Logs/tech.devhub.app/desktop.log`
- Windows: `%LOCALAPPDATA%\tech.devhub.app\logs\desktop.log`

Logs never contain tokens. Please attach them (or the relevant lines) when you open an issue.

</details>

---

Back to the [README](../README.md) · Security model: [SECURITY.md](SECURITY.md) ·
Contributing: [CONTRIBUTING.md](../CONTRIBUTING.md)
