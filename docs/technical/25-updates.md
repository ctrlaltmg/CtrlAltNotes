---
title: Updates
description: How the apps find, check and install new versions, what is sent, and what an attacker on the network or the website can and cannot do.
order: 25
---
# Updates

Computers and Android phones can update themselves. iPhone and iPad update through Apple (TestFlight
now, the App Store later), which already installs new versions automatically.

| Platform | What happens when a new version exists |
|---|---|
| macOS, Windows, Linux AppImage | The app offers it; **Update now** downloads it, checks it, locks the vault, installs it and restarts |
| Linux `.deb`, `.rpm` | The app says so and opens that release's page on GitHub; the system's package manager installs it |
| Android | The app offers it; **Update now** downloads it, checks it and hands it to Android's installer, which asks to confirm. The first time, Android asks to allow CtrlAltNotes to install updates |
| iPhone, iPad | Nothing in the app: Apple updates it |

## The only network request

Checking is the app's only network request, and it is **off until the person says yes**: after the
first unlock the app asks once, "Check for updates automatically?", and **Settings → Updates**
changes the answer at any time. **Check now** works either way.

* A check is a plain `GET https://ctrlaltnotes.com/update.json`: no cookies, no account, no device
  id, no version or platform in the address. Like any website, the server sees the IP address and
  the time.
* Automatic checks happen after unlocking and then once a day while the app is open.
* The download comes from the project's GitHub releases.
* The window's content security policy is unchanged: the page itself cannot reach the network.
  The app shell (Rust on computers, the Android plugin on phones) does the requests, starting only
  from those two addresses. GitHub redirects a download to its file servers; every step must be
  HTTPS. HTTPS uses the system's own TLS and certificate store (macOS,
  Windows, OpenSSL on Linux, Android), so it gets the system's security updates.

## The feed

The release workflow writes `update.json` and attaches it to the draft release. The maintainer
publishes it with the website (`site/update.json`), so a release reaches the apps only when the
website is published for it:

```json
{
  "version": "0.1.0-alpha.8",
  "notes": "…",
  "pub_date": "2026-12-28T10:00:00Z",
  "platforms": {
    "darwin-aarch64": { "url": "https://github.com/ctrlaltmg/ctrlaltnotes/releases/download/v0.1.0-alpha.8/CtrlAltNotes_0.1.0-alpha.8_universal.app.tar.gz", "signature": "…" },
    "darwin-x86_64":  { "url": "…same file…", "signature": "…" },
    "windows-x86_64": { "url": "…/CtrlAltNotes_0.1.0-alpha.8_x64-setup.exe", "signature": "…" },
    "linux-x86_64":   { "url": "…/CtrlAltNotes_0.1.0-alpha.8_amd64.AppImage", "signature": "…" },
    "android":        { "url": "…/CtrlAltNotes_0.1.0-alpha.8_android.apk", "signature": "…" }
  }
}
```

## Checks before anything is installed

The feed is not signed; the files are. Every update file is signed with the project's **update
key** (minisign, Ed25519), whose public half is built into the app (`crates/update`). Before
installing, the app requires all of these, and installs nothing if any fails:

1. **Newer**: the offered version is newer than the running one (versions compare as releases do:
   `0.1.0-alpha.10` is newer than `0.1.0-alpha.9`). No downgrades.
2. **The project's own file**: the address is
   `https://github.com/ctrlaltmg/ctrlaltnotes/releases/download/v<version>/<file>`, for exactly the
   offered version, and the file name contains that version.
3. **Signed**: the downloaded bytes verify against the update key.
4. **Signed for this version**: the signature's signed comment names that same file (and so its
   version). Without this, someone who could change the feed could offer an older, genuinely
   signed file as if it were new.
5. **Android**: Android itself refuses an APK that is not signed with the app's own signing key,
   or whose version is lower than the installed one.

On computers Tauri's updater checks the signature while downloading, and the app repeats the full
check (including step 4) before installing. The vault locks before the installer runs. Both
commands are refused while the vault is locked, and a download over 300 MB is given up. On Android
the feed is limited to 64 KB; on computers Tauri reads it, for at most 30 seconds.

Nothing written in the feed is shown except the version number: the feed is not signed, so its
notes could carry someone else's text.

## What an attacker can and cannot do

| Attacker | Can | Cannot |
|---|---|---|
| On the network | See that a check happened; block it (no update is offered) | Read anything (HTTPS); change the file (signature) |
| Controls the website or the feed | Withhold updates; offer an update that does not exist (the download fails its checks, and for `.deb` and `.rpm` the GitHub page does not exist) | Make the app install anything not signed by the update key, or an older signed version |
| Controls the GitHub release page | Replace files (they fail the signature check). A `.deb` or `.rpm` is installed by hand, so there only the [checks people make themselves](11-building.md#official-releases-and-verifying-a-download) would show it | Sign a file |
| Holds the update key | Sign a malicious update | Get it past Android's own signing-key check; the key lives only in the protected `release` environment and is used only by the release workflow |

## Keys

* The update key pair is made once by the maintainer. The secret half and its password are
  secrets of the GitHub environment `release`, used only by the release workflow's build jobs to
  sign the finished files (after code signing and notarization, so the signature covers the
  exact bytes people download). The public half is `PUBLIC_KEY` in `crates/update/src/lib.rs`
  (key id `803151CFCE3F0347`).
* `tauri.conf.json` has an empty `plugins.updater` section because Tauri's updater refuses to start
  without one; the key and the address are set in Rust. `scripts/launch-check.py` starts the built
  app to make sure it opens.
* A build without the public key offers no updates at all (the Settings section is hidden).
* The test fixtures are signed with a throwaway key made only for the tests.
