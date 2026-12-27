// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! One vault, every device: a computer and phones share the same vault through its sync file
//! and every device ends up with exactly the same notes, folders, flags, attachments, drawings,
//! locked notes and trash, whichever device made the vault and whichever made each change.
//!
//! The phone side does what `app/src/phone.rs` does around the service: the system picker gives a
//! link to the sync file, the app keeps a private copy of it, and every sync copies the file in,
//! syncs the copy, and copies it back out only if the sync changed it.
use ctrlaltnotes_core::KDF_MIN;
use ctrlaltnotes_service::{ApiError, Service, ServiceConfig};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::tempdir;

const PW: &str = "Tangerine Lantern Walrus Quartz 92";
const PW2: &str = "Copper Meadow Lantern Violet 47";
const NOTE_PW: &str = "a second password for one note";

/// A drawing block as the UI writes it (format in ui/ink.js and crates/core/src/ink.rs).
const DRAWING: &str = "```drawing\nv1 1000 600 3fa2c1d0\nk 6 - AAAAAgQGCA\n```";

fn call(s: &Service, cmd: &str, a: Value) -> Value {
    s.dispatch(cmd, &a, None)
        .unwrap_or_else(|e| panic!("{cmd} {a}: {e:?}"))
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

/// A computer: picks paths with the system dialog and syncs a folder or the file directly.
fn computer(dir: &Path) -> Arc<Service> {
    let mut c = ServiceConfig::new(dir.join("vault"));
    c.kdf = Some(KDF_MIN);
    c.can_pick_paths = true;
    Service::new(c)
}

/// A phone: no paths, a private copy of the sync file that is copied in and out around a sync.
struct Phone {
    svc: Arc<Service>,
    copy: PathBuf,
    link: PathBuf,
}

impl Phone {
    fn new(dir: &Path, link: &Path) -> Self {
        let mut c = ServiceConfig::new(dir.join("vault"));
        c.kdf = Some(KDF_MIN);
        let copy = dir.join("sync-file/ctrlaltnotes.canb");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        Phone {
            svc: Service::new(c),
            copy,
            link: link.to_path_buf(),
        }
    }

    fn digest(p: &Path) -> Option<Vec<u8>> {
        std::fs::read(p).ok().map(|b| Sha256::digest(b).to_vec())
    }

    /// "I already have a vault": pick the sync file, then join.
    fn join(&self, pw: &str) -> Result<Value, ApiError> {
        std::fs::copy(&self.link, &self.copy).unwrap();
        self.svc.dispatch(
            "join_vault",
            &json!({"kind": "bundle", "password": pw}),
            Some(&self.copy),
        )
    }

    /// A new vault made on the phone, then Settings → Sync → create a sync file.
    fn create(&self) {
        call(&self.svc, "create_vault", json!({"password": PW}));
        self.svc
            .dispatch(
                "set_sync",
                &json!({"kind": "bundle", "create": true}),
                Some(&self.copy),
            )
            .unwrap();
        self.sync();
    }

    fn sync(&self) -> Value {
        if self.link.exists() {
            std::fs::copy(&self.link, &self.copy).unwrap();
        }
        let before = Self::digest(&self.copy);
        let r = call(&self.svc, "sync_now", json!({}));
        let after = Self::digest(&self.copy);
        if after.is_some() && after != before {
            std::fs::copy(&self.copy, &self.link).unwrap();
        }
        r
    }
}

fn sync(s: &Service) -> Value {
    let r = call(s, "sync_now", json!({}));
    assert!(
        r["problems"].as_array().is_none_or(|p| p.is_empty()),
        "sync problems: {r}"
    );
    r
}

fn note_by_title(s: &Service, title: &str) -> String {
    let hits = call(s, "search", json!({"query": title}));
    let hits = hits.as_array().unwrap();
    hits.iter()
        .find(|h| h["title"] == title)
        .map(id)
        .unwrap_or_else(|| panic!("no note {title:?} in {hits:?}"))
}

/// Everything a person sees in a vault, without times that differ per device.
fn snapshot(s: &Service) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    let mut ids = Vec::new();
    fn walk(f: &Value, path: &str, ids: &mut Vec<String>, out: &mut BTreeMap<String, Value>) {
        for n in f["notes"].as_array().unwrap() {
            ids.push(id(n));
        }
        for d in f["folders"].as_array().unwrap() {
            let p = format!("{path}/{}", d["name"].as_str().unwrap());
            out.insert(format!("folder {}", id(d)), json!(p));
            walk(d, &p, ids, out);
        }
    }
    let tree = call(s, "tree", json!({}));
    walk(&tree, "", &mut ids, &mut out);
    for a in call(s, "archive", json!({})).as_array().unwrap() {
        ids.push(id(a));
    }
    for t in call(s, "trash", json!({})).as_array().unwrap() {
        out.insert(format!("trash {}", id(t)), t["title"].clone());
        if t.get("kind").and_then(Value::as_str) != Some("folder") {
            ids.push(id(t));
        }
    }
    ids.sort();
    ids.dedup();
    for n in ids {
        let mut note = call(s, "get_note", json!({"id": n}));
        if note["locked"] == true {
            // a locked note's text is only readable with its own password
            call(s, "open_note", json!({"id": n, "password": NOTE_PW}));
            note = call(s, "get_note", json!({"id": n}));
            call(s, "close_note", json!({"id": n}));
        }
        let m = note.as_object_mut().unwrap();
        for k in ["created", "modified", "open"] {
            m.remove(k);
        }
        let mut atts: Vec<Value> = call(s, "attachments", json!({"note": n}))
            .as_array()
            .unwrap()
            .iter()
            .map(|a| {
                let got = call(s, "get_attachment", json!({"id": id(a)}));
                let data = got["data"].as_str().unwrap();
                json!({
                    "name": got["name"],
                    "mime": got["mime"],
                    "sha256": hex(&Sha256::digest(data.as_bytes())),
                })
            })
            .collect();
        atts.sort_by_key(|a| a.to_string());
        m.insert("attachments".to_string(), Value::Array(atts));
        out.insert(format!("note {n}"), note);
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn same(label: &str, a: &Service, b: &Service) {
    let (sa, sb) = (snapshot(a), snapshot(b));
    if sa != sb {
        for k in sa.keys().chain(sb.keys()) {
            if sa.get(k) != sb.get(k) {
                eprintln!("{k}:\n  one: {:?}\n  two: {:?}", sa.get(k), sb.get(k));
            }
        }
        panic!("{label}: the two devices differ");
    }
    assert!(sa.len() > 3, "{label}: snapshot is suspiciously small");
}

/// A 1×1 PNG and a small text file, as base64 the UI sends.
fn png() -> String {
    let raw: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0,
        0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xde, 0, 0, 0, 0x0c, 0x49, 0x44,
        0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0, 0, 0x03, 0x01, 0x01, 0, 0x18, 0xdd,
        0x8d, 0xb0, 0, 0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    b64(raw)
}

fn text_file(s: &str) -> String {
    b64(s.as_bytes())
}

/// Standard base64 with padding, as the UI's `btoa` gives.
fn b64(raw: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in raw.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Fill a vault with one of everything.
fn fill(s: &Service, tag: &str) {
    let work = id(&call(
        s,
        "create_folder",
        json!({"name": format!("Work {tag}")}),
    ));
    let inner = id(&call(
        s,
        "create_folder",
        json!({"name": "Inner", "parent": work}),
    ));
    let plan = id(&call(
        s,
        "create_note",
        json!({"title": format!("Plan {tag}"), "body": "# Plan\n\n- [ ] one\n- [x] two\n\nçà ü 漢字 🙂\n\nline a\nline b\nline c\nline d\nline e", "parent": work}),
    ));
    call(
        s,
        "set_note_flags",
        json!({"id": plan, "pinned": true, "favorite": true}),
    );
    let sketch = id(&call(
        s,
        "create_note",
        json!({"title": format!("Sketch {tag}"), "body": format!("Before\n\n{DRAWING}\n\nAfter #ideas"), "parent": inner}),
    ));
    call(
        s,
        "add_attachment",
        json!({"note": sketch, "name": "dot.png", "data": png()}),
    );
    call(
        s,
        "add_attachment",
        json!({"note": sketch, "name": "list.txt", "data": text_file("milk\neggs\n")}),
    );
    let secret = id(&call(
        s,
        "create_note",
        json!({"title": format!("Secret {tag}"), "body": "the safe code is 4711"}),
    ));
    call(s, "lock_note", json!({"id": secret, "password": NOTE_PW}));
    let old = id(&call(
        s,
        "create_note",
        json!({"title": format!("Old {tag}"), "body": "archive me"}),
    ));
    call(s, "set_note_flags", json!({"id": old, "archived": true}));
    let bin = id(&call(
        s,
        "create_note",
        json!({"title": format!("Bin {tag}"), "body": "throw away"}),
    ));
    call(s, "trash_item", json!({"id": bin}));
    call(
        s,
        "create_note",
        json!({"title": format!("Links {tag}"), "body": format!("See [[Plan {tag}]].")}),
    );
}

/// Changes a phone (or a computer) makes to what is already there.
fn change(s: &Service, tag: &str, other: &str) {
    let plan = note_by_title(s, &format!("Plan {other}"));
    let body = call(s, "get_note", json!({"id": plan}))["body"]
        .as_str()
        .unwrap()
        .to_string();
    call(
        s,
        "update_note",
        json!({"id": plan, "body": format!("{body}\n\nedited on {tag}")}),
    );
    call(s, "set_note_flags", json!({"id": plan, "pinned": false}));
    let sketch = note_by_title(s, &format!("Sketch {other}"));
    call(
        s,
        "add_attachment",
        json!({"note": sketch, "name": format!("from {tag}.txt"), "data": text_file(tag)}),
    );
    let secret = note_by_title(s, &format!("Secret {other}"));
    call(s, "open_note", json!({"id": secret, "password": NOTE_PW}));
    call(
        s,
        "update_note",
        json!({"id": secret, "body": format!("the safe code is 4711, checked on {tag}")}),
    );
    call(s, "close_note", json!({"id": secret}));
    // the first device to change things moves the links note to the root and then to the trash
    let hits = call(s, "search", json!({"query": format!("Links {other}")}));
    if let Some(links) = hits.as_array().unwrap().first().map(id) {
        call(s, "move_item", json!({"id": links, "parent": Value::Null}));
        call(s, "trash_item", json!({"id": links}));
    }
    call(
        s,
        "create_note",
        json!({"title": format!("New on {tag}"), "body": DRAWING}),
    );
}

#[test]
fn a_computer_vault_opens_on_phones_and_every_change_comes_back() {
    let d = tempdir().unwrap();
    let mac = computer(&d.path().join("mac"));
    call(&mac, "create_vault", json!({"password": PW}));
    fill(&mac, "mac");

    // the common history: the computer used a cloud folder first, then a sync file for phones
    let cloud = d.path().join("cloud");
    std::fs::create_dir_all(&cloud).unwrap();
    mac.dispatch("set_sync", &json!({"kind": "folder"}), Some(&cloud))
        .unwrap();
    sync(&mac);
    let file = d.path().join("drive/CtrlAltNotes.canb");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    mac.dispatch(
        "set_sync",
        &json!({"kind": "bundle", "create": true}),
        Some(&file),
    )
    .unwrap();
    sync(&mac);

    // an Android phone and an iPad join from the same file
    let android = Phone::new(&d.path().join("android"), &file);
    assert!(android.join("wrong password entirely").is_err());
    android.join(PW).unwrap();
    same("phone after joining", &mac, &android.svc);
    let ipad = Phone::new(&d.path().join("ipad"), &file);
    ipad.join(PW).unwrap();
    same("iPad after joining", &mac, &ipad.svc);

    // the phone changes everything, the computer and the iPad get it
    change(&android.svc, "android", "mac");
    android.sync();
    sync(&mac);
    ipad.sync();
    same("computer after the phone's changes", &mac, &android.svc);
    same("iPad after the phone's changes", &mac, &ipad.svc);
    let plan = note_by_title(&mac, "Plan mac");
    assert!(call(&mac, "get_note", json!({"id": plan}))["body"]
        .as_str()
        .unwrap()
        .ends_with("edited on android"));

    // a second computer (Windows, Linux) joins from the same file
    let pc = computer(&d.path().join("pc"));
    pc.dispatch(
        "join_vault",
        &json!({"kind": "bundle", "password": PW}),
        Some(&file),
    )
    .unwrap();
    same("second computer after joining", &mac, &pc);

    // the computer and the phone edit different lines of one note at the same time: both kept
    let body = call(&mac, "get_note", json!({"id": plan}))["body"]
        .as_str()
        .unwrap()
        .to_string();
    call(
        &mac,
        "update_note",
        json!({"id": plan, "body": body.replace("line a", "line a (mac)")}),
    );
    let pplan = note_by_title(&android.svc, "Plan mac");
    call(
        &android.svc,
        "update_note",
        json!({"id": pplan, "body": body.replace("line e", "line e (phone)")}),
    );
    sync(&mac);
    android.sync();
    sync(&mac);
    ipad.sync();
    sync(&pc);
    let merged = call(&mac, "get_note", json!({"id": plan}))["body"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        merged.contains("line a (mac)") && merged.contains("line e (phone)"),
        "{merged}"
    );
    same("computer and phone after a merge", &mac, &android.svc);
    same("computer and iPad after a merge", &mac, &ipad.svc);
    same("both computers after a merge", &mac, &pc);

    // the phone changes the password: the others keep working and take the new one
    call(
        &android.svc,
        "change_password",
        json!({"old": PW, "new": PW2}),
    );
    android.sync();
    sync(&mac);
    call(&mac, "lock", json!({}));
    assert!(mac
        .dispatch("unlock", &json!({"password": PW2}), None)
        .is_ok());
    call(&mac, "lock", json!({}));
    assert!(mac
        .dispatch("unlock", &json!({"password": PW}), None)
        .is_err());
    mac.dispatch("unlock", &json!({"password": PW2}), None)
        .unwrap();
    same(
        "computer after the phone changed the password",
        &mac,
        &android.svc,
    );
}

#[test]
fn a_phone_vault_opens_on_computers_and_every_change_comes_back() {
    let d = tempdir().unwrap();
    let file = d.path().join("icloud/CtrlAltNotes.canb");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let iphone = Phone::new(&d.path().join("iphone"), &file);
    iphone.create();
    fill(&iphone.svc, "iphone");
    iphone.sync();
    assert!(file.exists(), "the phone wrote the sync file");

    let mac = computer(&d.path().join("mac"));
    mac.dispatch(
        "join_vault",
        &json!({"kind": "bundle", "password": PW}),
        Some(&file),
    )
    .unwrap();
    same("computer after joining a phone's vault", &mac, &iphone.svc);

    change(&mac, "mac", "iphone");
    sync(&mac);
    iphone.sync();
    same("phone after the computer's changes", &mac, &iphone.svc);

    let android = Phone::new(&d.path().join("android"), &file);
    android.join(PW).unwrap();
    same("another phone after joining", &mac, &android.svc);
    change(&android.svc, "android", "iphone");
    android.sync();
    iphone.sync();
    sync(&mac);
    same("all three agree (phone, phone)", &iphone.svc, &android.svc);
    same("all three agree (computer, phone)", &mac, &android.svc);

    // deleting for good on one device removes it everywhere
    let trash = call(&mac, "trash", json!({}));
    let bin = trash
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "Bin iphone")
        .map(id)
        .expect("the trashed note is in the trash");
    call(&mac, "delete_forever", json!({"id": bin}));
    sync(&mac);
    iphone.sync();
    android.sync();
    same("a deletion reaches every device", &mac, &iphone.svc);
    same("a deletion reaches every device (2)", &mac, &android.svc);
    assert!(!call(&android.svc, "trash", json!({}))
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["title"] == "Bin iphone"));
}
