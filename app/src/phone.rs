// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Phones (Android and iOS): fingerprint / face unlock and the sync file. Both are handled here,
//! in the app's Rust side, before a command reaches the service, so the page never sees a secret
//! or a link.
//!
//! **Fingerprint / face unlock.** Setting it up makes 32 random bytes (the quick-unlock secret,
//! the same slot the desktop fills from a security key) and gives them to the system to keep
//! behind a biometric check:
//!   * Android: the Keystore encrypts them with an AES-256-GCM key that only a strong biometric
//!     can use, every time, and that Android wipes when a fingerprint or face is added
//!     (`tauri-plugin-biometric`, `biometric_cipher`). The ciphertext is the slot's credential id.
//!   * iOS: a Keychain item readable only on this device, only with a passcode set, and only after
//!     Face ID / Touch ID with the current enrolment (`.biometryCurrentSet`). Its random account
//!     name is the slot's credential id.
//!
//! The slot lives in the local, never-synced `quick.json`. The phone's PIN or passcode is not
//! accepted instead; the vault password and recovery key always work.
//!
//! **The sync file.** A phone picker gives a link (Android `content://`, iOS a security-scoped
//! bookmark), not a path. The link is kept in `sync-file.json` in the app's data folder; the sync
//! engine works on a private copy, `sync-file/ctrlaltnotes.canb`. Every sync copies the file in,
//! runs the usual bundle sync on the copy, and writes the result back only when it changed.
use ctrlaltnotes_core::crypto::{b64d, b64e, random_bytes};
use ctrlaltnotes_service::{ApiError, Service};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, TryLockError};
use tauri::{AppHandle, Manager};
use tauri_plugin_can_files::{FilesExt, Picked};
use zeroize::Zeroizing;

/// Why the system did not give the secret.
enum BioErr {
    /// the person closed the prompt
    Cancelled,
    /// not recognised, or the key is gone (a fingerprint or face was added)
    Failed,
}

/// The system prompt's words, in the UI's language (`lang`, checked here; English otherwise).
/// iOS shows only the reason and the cancel button, and adds the Keychain item without a prompt.
pub struct Words {
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    pub setup_title: &'static str,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    pub setup_reason: &'static str,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    pub unlock_title: &'static str,
    pub unlock_reason: &'static str,
    pub cancel: &'static str,
}

fn words(args: &Value) -> Words {
    let w = |setup_title, setup_reason, unlock_title, unlock_reason, cancel| Words {
        setup_title,
        setup_reason,
        unlock_title,
        unlock_reason,
        cancel,
    };
    match args.get("lang").and_then(Value::as_str) {
        Some("de") => w(
            "Entsperren per Fingerabdruck einrichten",
            "Entsperren Sie CtrlAltNotes mit Fingerabdruck oder Gesicht",
            "CtrlAltNotes entsperren",
            "Ihre Notizen entsperren",
            "Abbrechen",
        ),
        Some("es") => w(
            "Configurar el desbloqueo con huella",
            "Use su huella o su cara para desbloquear CtrlAltNotes",
            "Desbloquear CtrlAltNotes",
            "Desbloquear sus notas",
            "Cancelar",
        ),
        Some("fr") => w(
            "Configurer le déverrouillage par empreinte",
            "Utilisez votre empreinte ou votre visage pour déverrouiller CtrlAltNotes",
            "Déverrouiller CtrlAltNotes",
            "Déverrouiller vos notes",
            "Annuler",
        ),
        Some("pt") => w(
            "Configurar o desbloqueio com impressão digital",
            "Use a impressão digital ou o rosto para desbloquear o CtrlAltNotes",
            "Desbloquear o CtrlAltNotes",
            "Desbloquear as suas notas",
            "Cancelar",
        ),
        _ => w(
            "Set up fingerprint unlock",
            "Use your fingerprint or face to unlock CtrlAltNotes",
            "Unlock CtrlAltNotes",
            "Unlock your notes",
            "Cancel",
        ),
    }
}

#[cfg(target_os = "android")]
mod bio {
    use super::{BioErr, Words};
    use tauri::AppHandle;
    use tauri_plugin_biometric::{AuthOptions, BiometricExt};
    use zeroize::Zeroizing;

    /// The quick-unlock slot's `rp_id` when its secret lives in the Android Keystore.
    pub const RP: &str = "android-keystore";

    fn err(e: tauri_plugin_biometric::Error) -> BioErr {
        let s = format!("{e:?}");
        if ["userCancel", "systemCancel", "appCancel"]
            .iter()
            .any(|c| s.contains(c))
        {
            BioErr::Cancelled
        } else {
            BioErr::Failed
        }
    }

    fn prompt(title: &str, cancel: &str, enc: Option<String>, dec: Option<String>) -> AuthOptions {
        AuthOptions {
            allow_device_credential: false,
            title: Some(title.to_string()),
            cancel_title: Some(cancel.to_string()),
            data_to_encrypt: enc,
            data_to_decrypt: dec,
            ..Default::default()
        }
    }

    /// Whether a strong biometric is set up, and its kind for the UI's wording.
    pub fn available(app: &AppHandle) -> (bool, &'static str) {
        let ok = app
            .biometric()
            .status()
            .map(|s| s.is_available)
            .unwrap_or(false);
        (ok, "fingerprint")
    }

    /// Returns the credential id to store (the Keystore ciphertext).
    pub fn seal(app: &AppHandle, secret: &str, w: &Words) -> Result<String, BioErr> {
        app.biometric()
            .biometric_cipher(
                w.setup_reason.to_string(),
                prompt(w.setup_title, w.cancel, Some(secret.to_string()), None),
            )
            .map(|r| r.data)
            .map_err(err)
    }

    pub fn open(app: &AppHandle, cred: &str, w: &Words) -> Result<Zeroizing<String>, BioErr> {
        app.biometric()
            .biometric_cipher(
                w.unlock_reason.to_string(),
                prompt(w.unlock_title, w.cancel, None, Some(cred.to_string())),
            )
            .map(|r| Zeroizing::new(r.data))
            .map_err(err)
    }

    /// Nothing to delete: the Keystore key is shared and useless without `quick.json`.
    pub fn forget(_app: &AppHandle, _cred: &str) {}
}

#[cfg(target_os = "ios")]
mod bio {
    use super::{BioErr, Words};
    use ctrlaltnotes_core::crypto::random_bytes;
    use tauri::AppHandle;
    use tauri_plugin_can_files::FilesExt;
    use zeroize::Zeroizing;

    /// The quick-unlock slot's `rp_id` when its secret lives in the iOS Keychain.
    pub const RP: &str = "ios-keychain";

    /// Whether Face ID or Touch ID is set up, and which one.
    pub fn available(app: &AppHandle) -> (bool, &'static str) {
        match app.can_files().quick_status() {
            Ok((ok, kind)) => (ok, if kind == "touch" { "touch" } else { "face" }),
            Err(_) => (false, "face"),
        }
    }

    /// Returns the credential id to store (the Keychain item's random account name).
    pub fn seal(app: &AppHandle, secret: &str, _w: &Words) -> Result<String, BioErr> {
        let account: String = random_bytes::<16>()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        app.can_files()
            .quick_seal(&account, secret)
            .map(|_| account)
            .map_err(|_| BioErr::Failed)
    }

    pub fn open(app: &AppHandle, cred: &str, w: &Words) -> Result<Zeroizing<String>, BioErr> {
        app.can_files()
            .quick_open(cred, w.unlock_reason, w.cancel)
            .map(Zeroizing::new)
            .map_err(|e| {
                if e.contains("userCancel") {
                    BioErr::Cancelled
                } else {
                    BioErr::Failed
                }
            })
    }

    pub fn forget(app: &AppHandle, cred: &str) {
        let _ = app.can_files().quick_delete(cred);
    }
}

const LINK_FILE: &str = "sync-file.json";
const COPY_DIR: &str = "sync-file";
const COPY_NAME: &str = "ctrlaltnotes.canb";

/// One sync at a time (the automatic one and a manual one share the local copy).
#[derive(Default)]
pub struct SyncLock(Mutex<()>);

/// One export or attachment is saved at a time: the system has one file screen, and the copy on its
/// way out one place.
#[derive(Default)]
pub struct SaveLock(Mutex<()>);

/// The system shows one file screen at a time; a second one would take the first one's answer.
static FILE_SCREEN: Mutex<()> = Mutex::new(());

/// Open the system's file screen. `keep`: access to the chosen file lasts (the sync file).
fn choose(
    app: &AppHandle,
    svc: &Service,
    create: bool,
    name: &str,
    mime: &str,
    keep: bool,
) -> Result<Picked, ApiError> {
    let _one = match FILE_SCREEN.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => return Err(ApiError::Cancelled), // a second tap
    };
    let _sheet = Sheet::open(svc);
    app.can_files()
        .pick(create, name, mime, keep)
        .map_err(|_| bad("could not open the file picker"))?
        .ok_or(ApiError::Cancelled)
}

fn bad(msg: &str) -> ApiError {
    ApiError::Bad(msg.to_string())
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, ApiError> {
    app.path()
        .app_data_dir()
        .map_err(|_| bad("the app's data folder is not available"))
}

/// Private to the app like its data folder, but never part of a backup.
fn cache_dir(app: &AppHandle) -> Result<PathBuf, ApiError> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| bad("the app's data folder is not available"))?;
    fs::create_dir_all(&dir).map_err(|_| bad("could not prepare the local copy"))?;
    Ok(dir)
}

fn copy_path(app: &AppHandle) -> Result<PathBuf, ApiError> {
    let dir = data_dir(app)?.join(COPY_DIR);
    fs::create_dir_all(&dir).map_err(|_| bad("could not prepare the local copy"))?;
    Ok(dir.join(COPY_NAME))
}

fn path_str(p: &Path) -> Result<&str, ApiError> {
    p.to_str().ok_or_else(|| bad("unsupported location"))
}

fn load_link(app: &AppHandle) -> Option<Picked> {
    let raw = fs::read(data_dir(app).ok()?.join(LINK_FILE)).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn save_link(app: &AppHandle, p: &Picked) -> Result<(), ApiError> {
    let raw = serde_json::to_vec(p).map_err(|_| bad("could not save the sync file"))?;
    fs::write(data_dir(app)?.join(LINK_FILE), raw).map_err(|_| bad("could not save the sync file"))
}

fn forget_link(app: &AppHandle) {
    if let Some(p) = load_link(app) {
        let _ = app.can_files().release(&p.uri);
    }
    if let Ok(d) = data_dir(app) {
        let _ = fs::remove_file(d.join(LINK_FILE));
        let _ = fs::remove_file(d.join(COPY_DIR).join(COPY_NAME));
    }
}

/// SHA-256 of a file, read in pieces (the sync file can be large). `None` = no file.
fn digest(p: &Path) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().into())
}

fn status(svc: &Service) -> Result<Value, ApiError> {
    svc.dispatch("status", &Value::Object(Map::new()), None)
}

/// Commands this module answers itself (or wraps). `None` = pass straight to the service.
pub fn handle(
    app: &AppHandle,
    svc: &Arc<Service>,
    cmd: &str,
    args: &Value,
) -> Option<Result<Value, ApiError>> {
    const MINE: &[&str] = &[
        "status",
        "quick_enroll_device",
        "unlock_quick_device",
        "quick_remove",
        "join_vault",
        "set_sync",
        "sync_now",
        "clear_sync",
        "recognize_ink",
        "export_markdown",
        "save_attachment",
    ];
    if !MINE.contains(&cmd) {
        return None;
    }
    // the same argument check as the service, before any system prompt or picker opens
    let checked = args
        .as_object()
        .ok_or_else(|| bad("invalid input"))
        .and_then(|a| ctrlaltnotes_service::contract::check(cmd, a));
    if let Err(e) = checked {
        return Some(Err(e));
    }
    match cmd {
        "status" => Some(status_with_device(app, svc)),
        "quick_enroll_device" => Some(enroll(app, svc, args)),
        "unlock_quick_device" => Some(unlock(app, svc, args)),
        "quick_remove" => Some(remove_quick(app, svc, args)),
        "join_vault" | "set_sync" => Some(pick_sync_file(app, svc, cmd, args)),
        "sync_now" => Some(sync_now(app, svc, args)),
        "clear_sync" => Some(svc.dispatch(cmd, args, None).inspect(|_| forget_link(app))),
        "recognize_ink" => Some(recognize_ink(app, svc, args)),
        "export_markdown" | "save_attachment" => Some(save_copy(app, svc, cmd, args)),
        _ => None,
    }
}

/// Handwriting to text: iOS reads it with Apple Vision on the device; Android refuses (the
/// service's answer). Only while the vault is open, like the notes it comes from.
fn recognize_ink(app: &AppHandle, svc: &Service, args: &Value) -> Result<Value, ApiError> {
    let st = status(svc)?;
    if st.get("unlocked").and_then(Value::as_bool) != Some(true) {
        return Err(ApiError::Locked);
    }
    #[cfg(target_os = "ios")]
    {
        let image = args.get("image").and_then(Value::as_str).unwrap_or("");
        if image.len() > 12 * 1024 * 1024 {
            return Err(bad("the picture is too large"));
        }
        let lang = args.get("lang").and_then(Value::as_str);
        let lang = lang
            .filter(|l| ["de", "es", "fr", "pt"].contains(l))
            .unwrap_or("en");
        app.can_files()
            .recognize_text(image, lang)
            .map(|text| json!({ "text": text }))
            .map_err(|_| bad("Could not read the handwriting."))
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        svc.dispatch("recognize_ink", args, None)
    }
}

/// A decrypted file on its way to the place the person chose. It exists only while the system
/// copies it, inside the app's private folder, and is removed when that ends (`remove_leftover` if the
/// app itself was ended).
struct Passing(PathBuf);

const PASSING_FILE: &str = "saving.tmp";

/// At start: a copy the system left behind by ending the app in the middle of a save.
pub fn remove_leftover(cache_dir: &Path) {
    let _ = fs::remove_file(cache_dir.join(PASSING_FILE));
}

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The file to save: its bytes, name, type and how many notes are in it.
struct Outgoing {
    bytes: Zeroizing<Vec<u8>>,
    name: String,
    mime: String,
    count: Value,
}

fn outgoing(svc: &Service, cmd: &str, args: &Value) -> Result<Outgoing, ApiError> {
    let mut from = if cmd == "export_markdown" {
        svc.dispatch("export_download", args, None)?
    } else {
        let id = args.get("id").cloned().unwrap_or_default();
        svc.dispatch("get_attachment", &json!({ "id": id }), None)?
    };
    let Some(Value::String(data)) = from.as_object_mut().and_then(|o| o.remove("data")) else {
        return Err(bad("could not save the file"));
    };
    let data = Zeroizing::new(data);
    let text = |k: &str| from.get(k).and_then(Value::as_str).unwrap_or_default();
    Ok(Outgoing {
        bytes: Zeroizing::new(b64d(&data).map_err(|_| bad("could not save the file"))?),
        name: match text("name") {
            "" => "attachment".into(),
            n => n.into(),
        },
        mime: text("mime").into(),
        count: from.get("count").cloned().unwrap_or_default(),
    })
}

/// Export and "save attachment": the person picks the place with the system's own file screen
/// (a web view cannot save files itself), then the unencrypted copy is written there. Nothing
/// decrypted is held while that screen is open, and a vault that locked meanwhile gives nothing.
fn save_copy(app: &AppHandle, svc: &Service, cmd: &str, args: &Value) -> Result<Value, ApiError> {
    let lock = app.state::<SaveLock>();
    let _one = match lock.0.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return Err(match FILE_SCREEN.try_lock() {
                Err(TryLockError::WouldBlock) => ApiError::Cancelled, // a second tap
                _ => bad("another file is still being saved: try again in a moment"),
            });
        }
    };
    let Outgoing { name, mime, .. } = outgoing(svc, cmd, args)?;
    let sync_file = load_link(app);
    // iOS puts the new file in place before the app hears of it: do not suggest the sync file's name
    let name = match &sync_file {
        Some(l) if l.name.eq_ignore_ascii_case(&name) => format!("copy of {name}"),
        _ => name,
    };
    let picked = choose(app, svc, true, &name, &mime, false)?;
    if sync_file.is_some_and(|l| l.uri == picked.uri) {
        return Err(bad("this is your sync file: choose another name or place"));
    }
    svc.tick(); // the time spent in the file screen counts, before the next call resets the clock
    let file = outgoing(svc, cmd, args)?;
    if file.mime != mime {
        // a sync turned one note into several, or the reverse
        return Err(bad("could not save the file"));
    }
    if !(file.bytes.is_empty() && cfg!(target_os = "ios")) {
        // (an empty note: iOS has placed the new, empty file already)
        let copy = Passing(cache_dir(app)?.join(PASSING_FILE));
        fs::write(&copy.0, &file.bytes[..]).map_err(|_| bad("could not save the file"))?;
        app.can_files()
            .copy_out(path_str(&copy.0)?, &picked.uri)
            .map_err(|_| bad("could not save the file"))?;
    }
    Ok(json!({ "ok": true, "count": file.count }))
}

/// `status`, plus what this phone can do and the sync file's real name.
fn status_with_device(app: &AppHandle, svc: &Service) -> Result<Value, ApiError> {
    let mut st = status(svc)?;
    if let Some(o) = st.as_object_mut() {
        let (ok, kind) = bio::available(app);
        o.insert("device_quick".into(), Value::Bool(ok));
        o.insert("device_quick_kind".into(), Value::String(kind.into()));
        o.insert("can_pick_file".into(), Value::Bool(true));
        o.insert("can_save_file".into(), Value::Bool(true));
        // handwriting to text on the device: iOS (Apple Vision). Android: no recognizer that
        // works without Google's servers (see docs/technical/23-drawing.md)
        o.insert("ink_text".into(), Value::Bool(cfg!(target_os = "ios")));
        if o.get("sync").and_then(Value::as_str) == Some("bundle") {
            if let Some(p) = load_link(app) {
                o.insert("sync_label".into(), Value::String(p.name));
            }
        }
    }
    Ok(st)
}

/// The phone's own slot (`rp_id` of this platform), as its credential id.
fn device_slot(svc: &Service) -> Result<Option<String>, ApiError> {
    let info = svc.dispatch("quick_info", &Value::Object(Map::new()), None)?;
    if info.get("enrolled").and_then(Value::as_bool) != Some(true)
        || info.get("rp_id").and_then(Value::as_str) != Some(bio::RP)
    {
        return Ok(None);
    }
    info.get("cred_id")
        .and_then(Value::as_str)
        .and_then(|c| b64d(c).ok())
        .and_then(|b| String::from_utf8(b).ok())
        .map(Some)
        .ok_or_else(|| bad("invalid input"))
}

/// While alive, the app's own system sheet (picker, biometric prompt) is open: the system
/// may count that as leaving the app, which must not lock the vault.
struct Sheet<'a>(&'a Service);

impl<'a> Sheet<'a> {
    fn open(svc: &'a Service) -> Self {
        svc.system_sheet(true);
        Sheet(svc)
    }
}

impl Drop for Sheet<'_> {
    fn drop(&mut self) {
        self.0.system_sheet(false);
    }
}

fn enroll(app: &AppHandle, svc: &Service, args: &Value) -> Result<Value, ApiError> {
    let password = args
        .get("password")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("password required"))?;
    let label = args
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or("Fingerprint");
    if status(svc)?.get("unlocked").and_then(Value::as_bool) != Some(true) {
        return Err(ApiError::Locked);
    }
    let old = device_slot(svc).ok().flatten();
    let secret = Zeroizing::new(b64e(&random_bytes::<32>()));
    let sheet = Sheet::open(svc);
    let cred = bio::seal(app, &secret, &words(args)).map_err(|e| match e {
        BioErr::Cancelled => ApiError::Cancelled,
        BioErr::Failed => bad("fingerprint or face unlock could not be set up on this device"),
    })?;
    drop(sheet);
    let a = json!({
        "password": password,
        "secret": secret.as_str(),
        "cred_id": b64e(cred.as_bytes()),
        "salt": b64e(&random_bytes::<32>()),
        "rp_id": bio::RP,
        "label": label,
    });
    match svc.dispatch("quick_enroll", &a, None) {
        Ok(v) => {
            if let Some(o) = old.filter(|o| *o != cred) {
                bio::forget(app, &o);
            }
            Ok(v)
        }
        Err(e) => {
            bio::forget(app, &cred);
            Err(e)
        }
    }
}

fn unlock(app: &AppHandle, svc: &Service, args: &Value) -> Result<Value, ApiError> {
    let cred = device_slot(svc)?
        .ok_or_else(|| bad("fingerprint or face unlock is not set up on this device"))?;
    let secret = bio::open(app, &cred, &words(args)).map_err(|e| match e {
        BioErr::Cancelled => ApiError::Cancelled,
        BioErr::Failed => bad("fingerprint or face unlock did not work. Use your password. If you added a fingerprint or face to this device, set it up again."),
    })?;
    let mut a = Map::new();
    a.insert("secret".into(), Value::String(secret.to_string()));
    svc.dispatch("unlock_quick", &Value::Object(a), None)
}

fn remove_quick(app: &AppHandle, svc: &Service, args: &Value) -> Result<Value, ApiError> {
    let cred = device_slot(svc).ok().flatten();
    let r = svc.dispatch("quick_remove", args, None)?;
    if let Some(c) = cred {
        bio::forget(app, &c);
    }
    Ok(r)
}

/// `join_vault` and `set_sync` on a phone: a sync file chosen with the system picker.
fn pick_sync_file(
    app: &AppHandle,
    svc: &Arc<Service>,
    cmd: &str,
    args: &Value,
) -> Result<Value, ApiError> {
    if args.get("kind").and_then(Value::as_str) != Some("bundle") {
        return Err(bad(
            "phones sync with a single file: choose your vault's sync file",
        ));
    }
    let create = cmd == "set_sync" && args.get("create").and_then(Value::as_bool) == Some(true);
    let lock = app.state::<SyncLock>();
    let _guard = lock.0.lock().unwrap_or_else(|e| e.into_inner());
    let picked = choose(app, svc, create, COPY_NAME, "", true)?;
    let previous = load_link(app);
    let give_back = |p: &Picked| {
        if previous.as_ref().map(|x| &x.uri) != Some(&p.uri) {
            let _ = app.can_files().release(&p.uri);
        }
    };
    let copy = copy_path(app)?;
    let _ = fs::remove_file(&copy);
    let exists = match app.can_files().copy_in(&picked.uri, path_str(&copy)?) {
        Ok(e) => e,
        Err(_) => {
            give_back(&picked);
            return Err(bad("could not read the chosen file"));
        }
    };
    if cmd == "join_vault" && !exists {
        give_back(&picked);
        return Err(bad(
            "this file is empty: choose your vault's sync file (.canb)",
        ));
    }
    match svc.dispatch(cmd, args, Some(&copy)) {
        Ok(v) => {
            if let Some(old) = previous.as_ref().filter(|o| o.uri != picked.uri) {
                let _ = app.can_files().release(&old.uri);
            }
            save_link(app, &picked)?;
            Ok(v)
        }
        Err(e) => {
            give_back(&picked);
            if previous.is_none() {
                let _ = fs::remove_file(&copy);
            }
            Err(e)
        }
    }
}

/// Copy the sync file in, sync, and write it back if the merge changed it.
fn sync_now(app: &AppHandle, svc: &Arc<Service>, args: &Value) -> Result<Value, ApiError> {
    let st = status(svc)?;
    let link = load_link(app);
    let (Some(link), Some("bundle")) = (link, st.get("sync").and_then(Value::as_str)) else {
        return svc.dispatch("sync_now", args, None);
    };
    let lock = app.state::<SyncLock>();
    let _guard = lock.0.lock().unwrap_or_else(|e| e.into_inner());
    let copy = copy_path(app)?;
    let p = path_str(&copy)?.to_string();
    // the container's path may have changed since the target was saved (reinstall, update)
    svc.repoint_bundle(&copy)?;
    // the platform's reason is a short error code, never file contents
    let exists = app.can_files().copy_in(&link.uri, &p).map_err(|e| {
        bad(&format!(
            "the sync file cannot be reached (offline, or the file was moved or deleted): {e}"
        ))
    })?;
    let before = if exists { digest(&copy) } else { None };
    let r = svc.dispatch("sync_now", args, None)?;
    let after = digest(&copy);
    if after.is_some() && after != before {
        app.can_files()
            .copy_out(&p, &link.uri)
            .map_err(|e| bad(&format!("the sync file cannot be written: {e}")))?;
    }
    Ok(r)
}
