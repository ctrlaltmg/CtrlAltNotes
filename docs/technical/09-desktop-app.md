---
title: Desktop app (Tauri)
description: The native shell for macOS, Windows, Linux, iOS and Android, its permissions, events and how to build it.
order: 9
---
# Desktop app (Tauri 2)

`app/` is a thin shell. It serves `ui/` from the app bundle, holds one `Service`, and exposes one command plus one event channel. The same code is the desktop app and, built for a phone, the iOS and Android app (`src/lib.rs`, with `src/main.rs` as the desktop entry point).

```rust
#[tauri::command]
async fn rpc(app, svc, cmd: String, args: Value) -> Result<Value, String>
```

* Native dialogs (`join_vault`, `set_sync`, `export_markdown`) are opened **in Rust**; the chosen path goes straight to the service and is never visible to the page.
* The vault lives under the OS app-data directory, derived from the identifier `app.ctrlaltnotes.desktop` (macOS `~/Library/Application Support/`, Windows `%APPDATA%\\`, Linux `~/.local/share/`).
* The window locks on close and on exit.
* Files in the app-data directory: `vault/` (default vault), `settings.json` (its preferences and sync target), `app.json` (theme and the vault folder chosen on the lock screen), `vaults/<sha256(path)[:16]>.json` (preferences and sync target of each chosen vault). The vault folder also holds `.in-use`, an empty file that the running app keeps locked so that a second one cannot open the same vault; the operating system releases it when the app ends, however it ends. None of these is secret, and none is authenticated: everything read from them is re-validated (a stored vault folder must still be empty or hold `vault.json`, a stored sync target must be outside the vault), otherwise it is ignored.
* `open_vault_folder` is refused while a vault is unlocked, both in the shell (before the dialog opens) and in the service.
* The async command keeps blocking dialogs off the UI thread.

## Events

The page subscribes once with `events(onEvent: Channel)`, a channel to the app's own command, so the window still needs no core Tauri permission (`core:event` is not granted). The service pushes:

| Event | When | UI |
|---|---|---|
| `locked` {reason: `idle`, `away` or `app`} | the idle lock fired, the phone app was away from the screen longer than “Lock when leaving the app” allows, or the window closed | wipes the screen, shows the lock screen |
| `background` | phones: another app or the home screen came to the front | covers the window, saves, syncs |
| `foreground` | phones: back in front (after the idle check below) | uncovers, syncs |

Events carry no note content. A lock the page asked for sends no event. The app still checks `status` every 30 s in case an event was lost; the test host has no events and the page checks every 3 s.

**Idle lock and sleep.** The idle time is measured on two clocks: the monotonic one (cannot be moved by changing the time) and the wall clock. On macOS and iOS the monotonic clock stops while the device sleeps, so a laptop closed for an hour used to wake with the vault still open; now the lock fires when either clock says the limit passed. Coming back to the front on a phone runs this check before the page is shown.

## Phones (iOS and Android)

* Same `ui/`, service and vault format. `tauri.ios.conf.json` and `tauri.android.conf.json` set the identifier `app.ctrlaltnotes` (the desktop app keeps `app.ctrlaltnotes.desktop`, so its data folder does not move) and the minimum systems (iOS 16, Android 9).
* **No path pickers.** Phone pickers give links into other apps, not paths, so path-taking commands are refused (the service reports `can_pick: false` and `mobile: true`, and the UI hides those features).
* **Export and saving attachments** (`export_markdown`, `save_attachment`). The person picks the place in the system's file screen, and the unencrypted copy is written there through a file in the app's private cache (never part of a backup) that is removed as soon as the copy ends, whether it worked or not (if the app is ended in the middle, at its next start). Nothing decrypted is held while the file screen is open: the text is read again afterwards, so a vault that locked meanwhile saves nothing. No lasting access to the chosen place is kept. An export is one file of at most 32 MiB.
* **The sync file and fingerprint or face unlock** (`app/src/phone.rs`, handled before a command reaches the service, after the same contract check). `join_vault` and `set_sync` with `kind: bundle` open the system's file picker through the app's own plugin (`app/plugins/files`): on Android the chosen `content://` link and a lasting read/write permission, on iOS a security-scoped bookmark, are kept in `sync-file.json` in the app's data folder, and the service works on a private copy, `sync-file/ctrlaltnotes.canb` (iOS: complete file protection). `sync_now` points the service at the copy's current path (iOS moves the app's container on reinstall or update), copies the file in, runs the bundle sync on the copy and writes it back only if its SHA-256 changed; one sync runs at a time. `clear_sync` gives the permission back and deletes the copy. Fingerprint or face unlock uses the Android Keystore or the iOS Keychain (see [Quick unlock](06-quick-unlock.md#phones)). `status` adds `can_pick_file`, `device_quick`, `device_quick_kind` (`fingerprint`, `face`, `touch`) and `ink_text` (true on iOS). **Handwriting to text**: on iOS, `recognize_ink` is answered here while the vault is open, by the plugin's `recognizeText` (Apple Vision, on the device); on Android it goes on to the service, which refuses it (see [Drawing and handwriting](23-drawing.md)). The plugins have no commands for the page: only the Rust side calls them, and the Kotlin and Swift sides refuse local paths outside the app's own data folder or container.
* **Updates** (`app/src/update.rs`, before a command reaches the service): `check_update` and `install_update` on computers (Tauri's updater, registered only in builds that carry the update key, with the feed address set in Rust and no permission for the page) and on Android (the files plugin fetches the feed and the APK over HTTPS from the two update addresses only, and hands the APK to Android's `PackageInstaller`). Both check the offer and the download with `crates/update` before installing, and lock the vault first. `status.updates` says what this build can do. See [Updates](25-updates.md).
* **Coming back to the front.** On iOS, "resigned active" (also a Face ID sheet or Control Center) counts as leaving, and the matching "active again" (`Focused(true)`) as coming back, so the page's cover is lifted after a Face ID prompt; Android uses pause and resume.
* **The projects** (`app/gen/android`, `app/gen/apple`) are generated by `scripts/mobile-project.sh`, which then applies the app's settings with `scripts/mobile-harden.py` and fails if one cannot be applied. Android: `FLAG_SECURE` (no screenshots, blank app-switcher preview), no cloud backup (`allowBackup="false"`), plain HTTP only in debug builds, release signing read only from the release workflow's environment. iOS: the page covers itself when the app leaves the front.
* CI (`.github/workflows/mobile.yml`) builds a debug APK (arm64 and x86_64) and an iOS simulator app on every pull request, kept 7 days.
* Releases (`.github/workflows/release.yml`) attach a signed APK (arm64, armv7, x86_64) and upload the iOS build to TestFlight; see [Building](11-building.md#official-releases-and-verifying-a-download).

## Configuration highlights (`tauri.conf.json`)

| Key | Value |
|---|---|
| `productName` | `CtrlAltNotes` |
| `identifier` | `app.ctrlaltnotes.desktop` |
| `app.security.csp` | `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; connect-src ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'; frame-ancestors 'none'` |
| `bundle.icon` | generated by `brand/make_brand.py` |

## Capabilities

`capabilities/default.json` grants **no permission at all**, neither Tauri's own nor a plugin's: the page reaches the backend only through the app's own `rpc` and `events` commands.

**Links in notes** open in the system's browser or mail app through `open_link`. The service checks the link again (`crates/service/src/links.rs`: web links with a host and mail links with one recipient and nothing else, never files, programs or other apps' links, and only while the vault is open), then the app shell opens it: the `open` crate on computers, the files plugin on phones. The window itself never leaves the bundled page (`navigation_allowed` in `app/src/lib.rs`).

## Building

See [Building](11-building.md). Output:

* macOS: `target/release/bundle/macos/CtrlAltNotes.app` and `dmg/…`
* Windows: `bundle/nsis/…-setup.exe`
* Linux: `bundle/deb/…_amd64.deb`, `bundle/rpm/…x86_64.rpm` and `bundle/appimage/…_amd64.AppImage`

## Signing

The released Mac app is signed and notarized by Apple, and the released Android app is signed with the project's key. The Windows installer is not signed yet, so SmartScreen warns. A build you make yourself is unsigned; see [Building](11-building.md#official-releases-and-verifying-a-download).

## Status

The macOS app is built and used on macOS 14+. The Windows installer and the Linux packages are built on those systems for every release, but have had less day-to-day use. Each release also has a signed Android app and uploads the iPhone and iPad app to TestFlight; neither is in an app store. CI builds debug versions of both on every pull request.
