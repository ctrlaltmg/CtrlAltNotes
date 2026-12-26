// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Updates (docs/technical/25-updates.md): `check_update` and `install_update`, answered here
//! rather than by the service, on computers (Tauri's updater) and on Android (the system
//! installer). iPhone and iPad update through Apple and never get here.
//!
//! * A check is a plain GET of the feed on the project's website: nothing about the person or
//!   their notes is sent. Scheduled checks (`auto`) happen only when the person said yes.
//! * Before anything is installed, the file must be on the project's release page for the
//!   offered version and carry the project's update signature, whose signed comment names that
//!   same file (`ctrlaltnotes_update::verify`). Tauri checks the signature too; Android also
//!   checks that the APK is signed with the app's own key and is not older.
//! * The vault locks before the installer runs.
use ctrlaltnotes_service::{ApiError, Service};
use ctrlaltnotes_update as upd;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::Bad(msg.into())
}

/// What this build can do about updates (`status.updates`). Nothing without the update key.
pub fn mode() -> Option<&'static str> {
    if upd::PUBLIC_KEY.trim().is_empty() {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        // only the AppImage can replace itself; .deb and .rpm belong to the package manager
        if std::env::var_os("APPIMAGE").is_some() {
            Some("install")
        } else {
            Some("notify")
        }
    }
    #[cfg(not(target_os = "linux"))]
    Some("install")
}

/// May this call go to the network? Refused where updates are off for this build; a scheduled
/// check (`auto`) only when the person turned automatic checks on.
fn allowed(svc: &Service, args: &Value) -> Result<bool, ApiError> {
    let st = svc.dispatch("status", &json!({}), None)?;
    if st.get("updates").is_none_or(Value::is_null) {
        return Err(bad("updates are not available here"));
    }
    let auto = args.get("auto").and_then(Value::as_bool) == Some(true);
    Ok(!auto || st.get("update_check").and_then(Value::as_bool) == Some(true))
}

fn none() -> Value {
    json!({ "available": false })
}

// ------------------------------------------------------------------------------- computers
#[cfg(desktop)]
mod desktop {
    use super::*;
    use std::time::Duration;
    use tauri_plugin_updater::{Update, UpdaterExt};

    /// The update found by the last check, waiting for "Update now".
    #[derive(Default)]
    pub struct Pending(pub Mutex<Option<Update>>);

    pub async fn check(
        app: &AppHandle,
        svc: &Arc<Service>,
        args: &Value,
    ) -> Result<Value, ApiError> {
        if !allowed(svc, args)? {
            return Ok(none());
        }
        let feed = upd::FEED_URL
            .parse()
            .map_err(|_| bad("bad update address"))?;
        let updater = app
            .updater_builder()
            .endpoints(vec![feed])
            .map_err(|e| bad(e.to_string()))?
            .timeout(Duration::from_secs(30))
            .version_comparator(|current, release| {
                upd::is_newer(&release.version.to_string(), &current.to_string())
            })
            .build()
            .map_err(|e| bad(e.to_string()))?;
        let found = updater
            .check()
            .await
            .map_err(|e| bad(format!("could not check for updates: {e}")))?;
        let pending = app.state::<Pending>();
        let mut slot = pending.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(u) = found else {
            *slot = None;
            return Ok(none());
        };
        upd::check_url(u.download_url.as_str(), &u.version).map_err(|e| bad(e.to_string()))?;
        let out = json!({
            "available": true,
            "version": u.version,
            "notes": u.body.clone().unwrap_or_default().chars().take(2000).collect::<String>(),
        });
        *slot = Some(u);
        Ok(out)
    }

    pub async fn install(app: &AppHandle, svc: &Arc<Service>) -> Result<Value, ApiError> {
        allowed(svc, &json!({}))?;
        if super::mode() == Some("notify") {
            // .deb / .rpm: the package manager installs it; show where to get it
            use tauri_plugin_opener::OpenerExt;
            app.opener()
                .open_url("https://ctrlaltnotes.com/#download", None::<&str>)
                .map_err(|e| bad(e.to_string()))?;
            return Ok(json!({ "status": "opened" }));
        }
        let u = app
            .state::<Pending>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(|| bad("check for updates first"))?;
        // Tauri checks the signature while downloading; the extra check is that the signed
        // comment names this very file (its version), so an older signed file is refused
        let bytes = u
            .download(|_, _| {}, || {})
            .await
            .map_err(|e| bad(format!("could not download the update: {e}")))?;
        upd::verify(
            upd::PUBLIC_KEY,
            &u.signature,
            &bytes,
            u.download_url.as_str(),
        )
        .map_err(|e| bad(e.to_string()))?;
        svc.lock_now();
        u.install(bytes)
            .map_err(|e| bad(format!("could not install the update: {e}")))?;
        app.restart()
    }
}

#[cfg(desktop)]
pub use desktop::Pending;

/// Computers: the update commands, or `None` for any other command.
#[cfg(desktop)]
pub async fn handle(
    app: &AppHandle,
    svc: &Arc<Service>,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, ApiError>> {
    match cmd {
        "check_update" => Some(desktop::check(app, svc, args).await),
        "install_update" => Some(desktop::install(app, svc).await),
        _ => None,
    }
}

// ------------------------------------------------------------------------------- Android
#[cfg(target_os = "android")]
mod android {
    use super::*;
    use std::fs;
    use tauri_plugin_can_files::FilesExt;

    /// The update found by the last check, waiting for "Update now".
    #[derive(Default)]
    pub struct Pending(pub Mutex<Option<upd::Offer>>);

    /// The APK is about 40 MB; refuse anything far larger.
    const MAX_APK_BYTES: u64 = 300 * 1024 * 1024;

    pub fn check(app: &AppHandle, svc: &Arc<Service>, args: &Value) -> Result<Value, ApiError> {
        if !allowed(svc, args)? {
            return Ok(none());
        }
        let feed = app
            .can_files()
            .fetch_text(upd::FEED_URL, upd::MAX_FEED_BYTES as u64)
            .map_err(|e| bad(format!("could not check for updates: {e}")))?;
        let current = app.package_info().version.to_string();
        let offer =
            upd::offer(feed.as_bytes(), "android", &current).map_err(|e| bad(e.to_string()))?;
        let pending = app.state::<Pending>();
        let mut slot = pending.0.lock().unwrap_or_else(|e| e.into_inner());
        let out = match &offer {
            Some(o) => json!({ "available": true, "version": o.version, "notes": o.notes }),
            None => none(),
        };
        *slot = offer;
        Ok(out)
    }

    pub fn install(app: &AppHandle, svc: &Arc<Service>) -> Result<Value, ApiError> {
        allowed(svc, &json!({}))?;
        let offer = app
            .state::<Pending>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| bad("check for updates first"))?;
        let dir = app
            .path()
            .app_data_dir()
            .map_err(|_| bad("no app data folder"))?
            .join("update");
        let apk = dir.join("CtrlAltNotes.apk");
        let path = apk.to_str().ok_or_else(|| bad("unsupported path"))?;
        let _ = fs::remove_file(&apk);
        app.can_files()
            .download(&offer.url, path, MAX_APK_BYTES)
            .map_err(|e| bad(format!("could not download the update: {e}")))?;
        let checked = fs::read(&apk)
            .map_err(|_| bad("could not read the update"))
            .and_then(|b| {
                upd::verify_offer(upd::PUBLIC_KEY, &offer, &b).map_err(|e| bad(e.to_string()))
            });
        if let Err(e) = checked {
            let _ = fs::remove_file(&apk);
            return Err(e);
        }
        let started = app
            .can_files()
            .install_apk(path)
            .map_err(|e| bad(format!("could not install the update: {e}")))?;
        if started {
            // Android now asks to confirm, then replaces the app: lock first
            svc.lock_now();
        }
        Ok(json!({ "status": if started { "started" } else { "permission" } }))
    }
}

#[cfg(target_os = "android")]
pub use android::Pending;

/// Android: the update commands, or `None` for any other command.
#[cfg(target_os = "android")]
pub fn handle(
    app: &AppHandle,
    svc: &Arc<Service>,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, ApiError>> {
    match cmd {
        "check_update" => Some(android::check(app, svc, args)),
        "install_update" => Some(android::install(app, svc)),
        _ => None,
    }
}
