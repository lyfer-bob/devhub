# Security policy

## Reporting a vulnerability

Please **do not open a public issue** for a security problem. Use GitHub's private
vulnerability reporting instead: the repository's **Security** tab → **Report a vulnerability**.
Include what you found, how to reproduce it and the version or commit. You should get a reply
within a week.

## Supported versions

Only the latest release (and `main`) gets security fixes.

## How DevHub protects your data

- Tokens and API keys live only in the OS keychain (macOS Keychain, Windows Credential Manager),
  never in files, the database, logs or the UI. The optional `.env` settings file refuses them.
- The app opens no listening port: the UI talks to the core over Tauri IPC only.
- Claude runs with deny rules that read the real shell commands, and git commands that change a
  repo get an undo point first. Notion tasks in a status you lock are never changed.

The full checklist, with the tests behind each item, is in [docs/SECURITY.md](docs/SECURITY.md).
