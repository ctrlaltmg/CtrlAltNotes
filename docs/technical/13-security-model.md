---
title: Security model
description: What is protected, from whom, and by which control.
order: 13
---
# Security model

## What CtrlAltNotes protects

Note titles, bodies, folder names and the folder structure, **at rest** and **in the cloud**.

## Adversaries

| Adversary | Can do | Cannot do |
|---|---|---|
| **Cloud provider / anyone with the synced folder** | See the number, rounded size and modification time of files; delete, replace or replay files | Read content; forge a file that authenticates; silently change a note |
| **Someone who steals the vault folder** | Try passwords offline (Argon2id 64 MiB, t=3, p=4 slows this) | Read notes without the password or recovery key |
| **Other local users or processes** (test host, during tests) | Connect to localhost | Use the API without the 256-bit token; read it from `ps`; rebind DNS |
| **Malicious note content** | Attempt XSS, ReDoS, huge input | Execute script, load remote content, freeze the UI |
| **Malware on the unlocked computer** | Everything | Out of scope |

## Controls

* Key hierarchy and AEAD binding: see [Cryptography](03-cryptography.md) and [Vault format](02-vault-format.md).
* Unlock back-off after 3 failures on every path that tests a secret.
* Idle auto-lock (5 min), lock on close and quit; keys in `Zeroizing`; the DOM is cleared on lock.
* `#![forbid(unsafe_code)]` in all crates, including the desktop shell and the test host.
* Vault folder switching: the path comes only from a native dialog; refused while unlocked; only empty folders or existing vaults; never the current sync target; symlinks refused; the stored choice is re-validated at start; the unlock throttle is kept across switches.
* Release gate (`scripts/check.sh`, also in CI): `rustfmt`, `clippy --all-targets -D warnings`, release tests, the desktop app starts, `cargo audit` (RustSec), JavaScript syntax check.
* Private file permissions; atomic writes.
* App window CSP: see [Desktop app](09-desktop-app.md); test host: see [Test host](07-test-host.md).
* Desktop: no server, no open port, two IPC commands of the app's own (`rpc` and `events`) and no Tauri or plugin permission for the page, native dialogs in Rust. Links in notes are checked again in Rust before the system opens them: web and mail links only, and only while the vault is open. The Rust side cannot tell a real click from a scripted one, so keeping scripts out of the page (the CSP, no HTML from strings) is what stops a note from opening a link by itself.
* Updates ([details](25-updates.md)): the only network request, off until the person agrees; a plain request to the project's website; an update is installed only if it is newer, on the project's own release page for that version, and signed by the update key for that exact file; the vault locks first.
* Password policy (NIST SP 800-63B-4): [details](05-password-policy.md).
* Selection-based export; destination chosen natively; exported plaintext is the user's responsibility. Locked notes are exported as a placeholder, never as text.
* Note features ([details](20-note-features.md)): photo location data removed before an attachment is stored; attachment type taken from the bytes; images shown only through in-memory `blob:` URLs (CSP `img-src 'self' blob:`), revoked on lock; tags, links and the graph built in memory only; locked notes never indexed; a separate back-off for note passwords; trash emptied after 30 days; charts and math drawn without HTML strings, inline styles or third-party code. Imports are read on the device only: zips are unpacked in memory within fixed limits (a zip bomb is stopped), XML and HTML go through `DOMParser`'s inert documents (no scripts, no network, no external entities), and paths in an export are never used as file-system paths.

## Standards followed

NIST SP 800-63B-4 (passwords), OWASP password storage guidance (Argon2id minimums), RFC 9106, RFC 8439, RFC 5869, WebAuthn Level 3 PRF / CTAP2 hmac-secret, and the OWASP ASVS ideas for the local web surface.

!!! warning "Not independently audited"
    The project follows current standards and was penetration-tested by the project itself ([report](14-pentest-report.md)), but it has **not** been audited by a third party.

## Recovery

The password and recovery key cannot be reset by anyone. Losing both loses the vault.
