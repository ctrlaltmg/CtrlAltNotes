// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Two devices edit the same note: edits in different places are combined; edits in the same
//! place still keep both versions (conflict copy). The text both last agreed on is kept per
//! device in `bases/`, sealed, never synced, and only used if it matches the sealed state.
mod common;
use common::*;
use ctrlaltnotes_core::{sync_folder, Vault};
use std::path::PathBuf;
use tempfile::tempdir;

const BODY: &str = "# Plan\n\nfirst line\nsecond line\nthird line\nfourth line\nfifth line\n";

fn two() -> (tempfile::TempDir, Vault, Vault, PathBuf, String) {
    let d = tempdir().unwrap();
    let cloud = d.path().join("cloud");
    let (mut a, _) = new_vault(&d.path().join("a"));
    let id = a.create_note("Plan", BODY, None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let mut b = Vault::join(&d.path().join("b"), &cloud, pw()).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    (d, a, b, cloud, id)
}

fn notes(v: &Vault) -> usize {
    v.list_tree().unwrap().notes.len()
}

#[test]
fn edits_in_different_places_are_combined_on_both_devices() {
    let (_d, mut a, mut b, cloud, id) = two();
    a.update_note(
        &id,
        Some(&BODY.replace("first line", "first line, edited on A")),
        None,
    )
    .unwrap();
    b.update_note(
        &id,
        Some(&BODY.replace("fifth line", "fifth line, edited on B")),
        None,
    )
    .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert_eq!(rep.merged, vec![id.clone()], "{rep:?}");
    assert!(rep.conflicts.is_empty(), "no conflict copy: {rep:?}");
    sync_folder(&mut a, &cloud).unwrap();
    let want = BODY
        .replace("first line", "first line, edited on A")
        .replace("fifth line", "fifth line, edited on B");
    assert_eq!(a.get_note(&id).unwrap().body, want);
    assert_eq!(b.get_note(&id).unwrap().body, want);
    assert_eq!((notes(&a), notes(&b)), (1, 1));
}

#[test]
fn title_on_one_device_and_text_on_the_other_are_combined() {
    let (_d, mut a, mut b, cloud, id) = two();
    a.update_note(&id, None, Some("Plan for June")).unwrap();
    b.update_note(&id, Some(&format!("{BODY}sixth line\n")), None)
        .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(rep.conflicts.is_empty(), "{rep:?}");
    sync_folder(&mut a, &cloud).unwrap();
    for v in [&a, &b] {
        let n = v.get_note(&id).unwrap();
        assert_eq!(n.title, "Plan for June");
        assert!(n.body.ends_with("sixth line\n"));
    }
}

#[test]
fn edits_of_the_same_line_still_keep_both_versions() {
    let (_d, mut a, mut b, cloud, id) = two();
    a.update_note(&id, Some(&BODY.replace("third line", "third: A")), None)
        .unwrap();
    b.update_note(&id, Some(&BODY.replace("third line", "third: B")), None)
        .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(rep.merged.is_empty());
    assert_eq!(rep.conflicts.len(), 1, "{rep:?}");
    sync_folder(&mut a, &cloud).unwrap();
    let bodies: Vec<String> = a
        .list_tree()
        .unwrap()
        .notes
        .iter()
        .map(|n| a.get_note(&n.id).unwrap().body)
        .collect();
    assert!(bodies.iter().any(|b| b.contains("third: A")));
    assert!(bodies.iter().any(|b| b.contains("third: B")));
}

#[test]
fn bases_stay_on_the_device_and_are_sealed() {
    let (d, _a, _b, cloud, id) = two();
    let base = d.path().join("b").join("bases").join(format!("{id}.can"));
    let raw = std::fs::read(&base).unwrap();
    assert!(
        !String::from_utf8_lossy(&raw).contains("second line"),
        "sealed"
    );
    assert!(!cloud.join("bases").exists(), "never in the sync folder");
}

#[test]
fn a_base_that_does_not_match_the_sealed_state_is_not_used() {
    let (d, mut a, mut b, cloud, id) = two();
    // B's base is replaced by the base of another note (a valid sealed file, wrong text)
    let other = b
        .create_note("Other", "completely\ndifferent\n", None)
        .unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let bases = d.path().join("b").join("bases");
    std::fs::copy(
        bases.join(format!("{other}.can")),
        bases.join(format!("{id}.can")),
    )
    .unwrap();
    a.update_note(&id, Some(&BODY.replace("first line", "A")), None)
        .unwrap();
    b.update_note(&id, Some(&BODY.replace("fifth line", "B")), None)
        .unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    let rep = sync_folder(&mut b, &cloud).unwrap();
    assert!(rep.merged.is_empty(), "a swapped base must not be trusted");
    assert_eq!(rep.conflicts.len(), 1);
    // an old base of the same note (restored from a backup) is refused the same way
    let (d2, mut a2, mut b2, cloud2, id2) = two();
    let p = d2.path().join("b").join("bases").join(format!("{id2}.can"));
    let old = std::fs::read(&p).unwrap();
    a2.update_note(&id2, Some("agreed\n"), None).unwrap();
    sync_folder(&mut a2, &cloud2).unwrap();
    sync_folder(&mut b2, &cloud2).unwrap();
    std::fs::write(&p, old).unwrap();
    a2.update_note(&id2, Some("agreed\nA\n"), None).unwrap();
    b2.update_note(&id2, Some("B\nagreed\n"), None).unwrap();
    sync_folder(&mut a2, &cloud2).unwrap();
    let rep = sync_folder(&mut b2, &cloud2).unwrap();
    assert!(rep.merged.is_empty() && rep.conflicts.len() == 1, "{rep:?}");
}

#[test]
fn locked_notes_are_never_merged_and_keep_no_base() {
    let (d, mut a, mut b, cloud, id) = two();
    a.lock_note(&id, &fresh_password()).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    for dev in ["a", "b"] {
        assert!(
            !d.path()
                .join(dev)
                .join("bases")
                .join(format!("{id}.can"))
                .exists(),
            "{dev}: a locked note's text must not sit in a base file"
        );
    }
}

#[test]
fn replacing_the_key_drops_the_bases_and_the_next_sync_writes_new_ones() {
    let (d, mut a, _b, cloud, id) = two();
    let bases = d.path().join("a").join("bases");
    assert!(bases.join(format!("{id}.can")).exists());
    a.rotate_master_key(pw(), None).unwrap();
    assert!(!bases.exists());
    sync_folder(&mut a, &cloud).unwrap();
    assert!(bases.join(format!("{id}.can")).exists());
}

#[test]
fn an_edit_never_overwrites_what_a_sync_brought_in_meanwhile() {
    let (_d, mut v, _b, _cloud, id) = two();
    v.update_note(&id, Some("one\ntwo\nthree\nfour\n"), None)
        .unwrap();
    let base = v.get_note(&id).unwrap().body;
    let before = notes(&v);
    // the other device changed the last line while the editor still showed `base`
    v.update_note(&id, Some("one\ntwo\nthree\nFOUR\n"), None)
        .unwrap();
    assert!(v
        .save_edit(&id, "ONE\ntwo\nthree\nfour\n", None, &base, None)
        .unwrap());
    assert_eq!(v.get_note(&id).unwrap().body, "ONE\ntwo\nthree\nFOUR\n");
    assert_eq!(notes(&v), before, "combined: no copy needed");
    // the same line on both sides: the typed text stays, the other version becomes a note
    assert!(!v
        .save_edit(&id, "uno\ntwo\nthree\nfour\n", None, &base, None)
        .unwrap());
    assert_eq!(v.get_note(&id).unwrap().body, "uno\ntwo\nthree\nfour\n");
    assert_eq!(notes(&v), before + 1);
}

#[test]
fn the_copy_of_a_locked_note_edited_twice_stays_locked() {
    let (_d, mut v, _b, _cloud, id) = two();
    let pw = "a separate note passphrase 42";
    v.lock_note(&id, pw).unwrap();
    assert!(
        v.save_edit(&id, "x", None, "", None).is_err(),
        "closed: refused"
    );
    v.open_locked_note(&id, pw).unwrap();
    v.update_note(&id, Some("theirs"), None).unwrap();
    v.save_edit(&id, "mine", None, "first", None).unwrap();
    assert_eq!(v.get_note(&id).unwrap().body, "mine");
    let t = v.list_tree().unwrap();
    let copy = t.notes.iter().find(|n| n.title.contains("(conflict"));
    let c = v.get_note(&copy.unwrap().id).unwrap();
    assert!(c.locked && c.body.is_empty());
}

/// The editor tries a refused save again and again: it must not leave a copy behind each time.
#[test]
fn a_refused_save_leaves_no_copies() {
    let d = tempdir().unwrap();
    let (mut v, _) = new_vault(d.path());
    let id = v.create_note("Plan", "from another device", None).unwrap();
    let big = "x".repeat(ctrlaltnotes_core::vault::MAX_BODY_BYTES + 1);
    for _ in 0..2 {
        assert!(v.save_edit(&id, &big, None, "base", None).is_err());
        assert!(v
            .save_edit(&id, "mine", Some("bad\u{7}title"), "base", None)
            .is_err());
    }
    assert_eq!(notes(&v), 1);
    assert_eq!(v.get_note(&id).unwrap().body, "from another device");
    v.trash(&id).unwrap();
    assert!(v.save_edit(&id, "mine", None, "base", None).is_err());
}

/// Each edit fits, both together do not: kept as two notes instead of failing for ever.
#[test]
fn a_combined_text_that_is_too_large_becomes_two_notes() {
    let d = tempdir().unwrap();
    let (mut v, _) = new_vault(d.path());
    let max = ctrlaltnotes_core::vault::MAX_BODY_BYTES;
    let base = "top\nmiddle\nend";
    let theirs = format!("top\nmiddle\n{}", "b".repeat(max - 100));
    let mine = format!("{}\nmiddle\nend", "a".repeat(max - 100));
    let id = v.create_note("Plan", &theirs, None).unwrap();
    assert!(!v.save_edit(&id, &mine, None, base, None).unwrap());
    assert!(v.get_note(&id).unwrap().body == mine);
    assert_eq!(notes(&v), 2);
    // exactly at the limit is still a normal save
    let full = "c".repeat(max);
    assert!(!v.save_edit(&id, &full, None, &mine, None).unwrap());
}

/// A note can be live inside a folder that another device moved to the trash.
#[test]
fn a_conflict_inside_a_trashed_folder_is_still_kept() {
    let (_d, mut a, mut b, cloud, _) = two();
    let f = a.create_folder("Trips", None).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    let id = b.create_note("Rome", "theirs", Some(&f)).unwrap();
    a.trash(&f).unwrap();
    sync_folder(&mut a, &cloud).unwrap();
    sync_folder(&mut b, &cloud).unwrap();
    assert!(!b.get_note(&id).unwrap().trashed);
    let before = notes(&b);
    assert!(!b.save_edit(&id, "mine", None, "base", None).unwrap());
    assert_eq!(b.get_note(&id).unwrap().body, "mine");
    assert_eq!(notes(&b), before + 1);
}

/// Rewriting a whole long note is an ordinary save when nobody else changed it (too large a
/// difference for the merge, which must not be asked), and so is saving the same text twice.
#[test]
fn rewriting_a_long_note_is_not_a_conflict() {
    let d = tempdir().unwrap();
    let (mut v, _) = new_vault(d.path());
    let lines = |w: &str| (0..3000).map(|i| format!("{w} {i}\n")).collect::<String>();
    let (old, new) = (lines("old"), lines("new"));
    let id = v.create_note("Long", &old, None).unwrap();
    assert!(!v.save_edit(&id, &new, None, &old, None).unwrap());
    assert!(!v.save_edit(&id, &new, Some("Renamed"), &old, None).unwrap());
    assert_eq!(notes(&v), 1);
    let n = v.get_note(&id).unwrap();
    assert!(n.body == new && n.title == "Renamed");
}

/// A disk that is full at the wrong moment: nothing changes, and nothing piles up.
#[test]
fn a_save_that_fails_half_way_changes_nothing() {
    let d = tempdir().unwrap();
    let (mut v, _) = new_vault(d.path());
    let id = v.create_note("Plan", "theirs", None).unwrap();
    let state = d.path().join("state.can");
    let kept = std::fs::read(&state).unwrap();
    std::fs::remove_file(&state).unwrap();
    std::fs::create_dir_all(state.join("in the way")).unwrap(); // cannot be replaced by a file
    for _ in 0..2 {
        assert!(v.save_edit(&id, "mine", None, "base", None).is_err());
        assert!(v.save_edit(&id, "mine", None, "theirs", None).is_err());
        assert_eq!(v.get_note(&id).unwrap().body, "theirs");
        assert_eq!(notes(&v), 1);
    }
    std::fs::remove_dir_all(&state).unwrap();
    std::fs::write(&state, kept).unwrap();
    assert!(!v.save_edit(&id, "mine", None, "base", None).unwrap());
    assert_eq!(v.get_note(&id).unwrap().body, "mine");
    assert_eq!(notes(&v), 2);
}

#[test]
fn two_new_names_for_a_note_are_both_kept() {
    let d = tempdir().unwrap();
    let (mut v, _) = new_vault(d.path());
    let id = v.create_note("Plan", "text", None).unwrap();
    // only here, or the same name on both: an ordinary save
    v.save_edit(&id, "text", Some("Trip "), "text", Some("Plan"))
        .unwrap();
    v.save_edit(&id, "text", Some("Trip"), "text", Some("Plan"))
        .unwrap();
    v.save_edit(&id, "text", Some("Trip 2"), "text", Some("Trip "))
        .unwrap();
    assert_eq!(notes(&v), 1);
    // another device called it "Trip 2" meanwhile
    v.save_edit(&id, "text", Some("Holiday"), "text", Some("Trip"))
        .unwrap();
    assert_eq!(v.get_note(&id).unwrap().title, "Holiday");
    let all = v.list_tree().unwrap().notes;
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|n| n.title.starts_with("Trip 2 (conflict")));
}
