// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! The fixtures are signed with a throwaway key made only for these tests (its secret half was
//! deleted); it is not the project's update key.
use ctrlaltnotes_update::{
    check_url, is_newer, offer, verify, verify_offer, Error, Offer, DOWNLOADS, PUBLIC_KEY,
};

const KEY: &str = include_str!("fixtures/test-key.pub");
const SIG8: &str = include_str!("fixtures/alpha8.sig");
const SIG6: &str = include_str!("fixtures/alpha6.sig");
const DATA: &[u8] = include_bytes!("fixtures/update.bin");

fn url(v: &str) -> String {
    format!("{DOWNLOADS}v{v}/CtrlAltNotes_{v}_android.apk")
}

fn feed(v: &str, u: &str, sig: &str) -> Vec<u8> {
    serde_json::json!({
        "version": v,
        "notes": "Fixes.\u{7}",
        "pub_date": "2026-12-21T00:00:00Z",
        "platforms": { "android": { "url": u, "signature": sig } }
    })
    .to_string()
    .into_bytes()
}

#[test]
fn versions_compare_as_releases_do() {
    assert!(is_newer("0.1.0-alpha.8", "0.1.0-alpha.7"));
    assert!(is_newer("0.1.0-alpha.10", "0.1.0-alpha.9"));
    assert!(is_newer("0.1.0", "0.1.0-alpha.9"));
    assert!(is_newer("0.2.0-alpha.1", "0.1.0"));
    assert!(!is_newer("0.1.0-alpha.7", "0.1.0-alpha.7"));
    assert!(!is_newer("0.1.0-alpha.6", "0.1.0-alpha.7"));
    assert!(!is_newer("garbage", "0.1.0-alpha.7"));
    assert!(!is_newer("0.1.0-alpha.8+build", "0.1.0-alpha.7"));
}

#[test]
fn a_newer_version_is_offered_with_its_file() {
    let u = url("0.1.0-alpha.8");
    let o = offer(&feed("0.1.0-alpha.8", &u, SIG8), "android", "0.1.0-alpha.7")
        .unwrap()
        .unwrap();
    assert_eq!(o.version, "0.1.0-alpha.8");
    assert_eq!(o.url, u);
    assert_eq!(o.notes, "Fixes.", "control characters are dropped");
    verify_offer(KEY, &o, DATA).unwrap();
}

#[test]
fn nothing_is_offered_for_the_same_or_an_older_version_or_another_platform() {
    let u = url("0.1.0-alpha.8");
    let f = feed("0.1.0-alpha.8", &u, SIG8);
    assert_eq!(offer(&f, "android", "0.1.0-alpha.8"), Ok(None));
    assert_eq!(offer(&f, "android", "0.1.0-alpha.9"), Ok(None));
    assert_eq!(offer(&f, "windows-x86_64", "0.1.0-alpha.7"), Ok(None));
}

#[test]
fn a_bad_feed_is_refused() {
    assert!(matches!(
        offer(b"not json", "android", "0.1.0"),
        Err(Error::BadFeed(_))
    ));
    assert!(matches!(
        offer(&vec![b' '; 70_000], "android", "0.1.0"),
        Err(Error::BadFeed(_))
    ));
    assert!(matches!(
        offer(br#"{"version":"soon"}"#, "android", "0.1.0"),
        Err(Error::BadFeed(_))
    ));
    assert!(matches!(
        offer(
            br#"{"version":"0.2.0","platforms":{"android":{"url":""}}}"#,
            "android",
            "0.1.0"
        ),
        Err(Error::BadFeed(_))
    ));
}

#[test]
fn files_from_anywhere_else_are_refused() {
    let v = "0.1.0-alpha.8";
    assert!(check_url(&url(v), v).is_ok());
    for bad in [
        "https://example.com/CtrlAltNotes_0.1.0-alpha.8_android.apk".to_string(),
        "http://github.com/ctrlaltmg/ctrlaltnotes/releases/download/v0.1.0-alpha.8/CtrlAltNotes_0.1.0-alpha.8_android.apk".to_string(),
        "https://github.com/someone/ctrlaltnotes/releases/download/v0.1.0-alpha.8/CtrlAltNotes_0.1.0-alpha.8_android.apk".to_string(),
        // another version's folder or file
        url("0.1.0-alpha.6"),
        format!("{DOWNLOADS}v{v}/CtrlAltNotes_0.1.0-alpha.6_android.apk"),
        format!("{DOWNLOADS}v{v}/../v0.1.0-alpha.6/CtrlAltNotes_0.1.0-alpha.8_android.apk"),
        format!("{DOWNLOADS}v{v}/CtrlAltNotes_{v}_android.apk?x=1"),
        format!("{DOWNLOADS}v{v}/"),
    ] {
        assert_eq!(check_url(&bad, v), Err(Error::BadUrl), "{bad}");
        assert!(matches!(
            offer(&feed(v, &bad, SIG8), "android", "0.1.0-alpha.7"),
            Err(Error::BadUrl)
        ));
    }
}

#[test]
fn a_changed_file_or_a_foreign_signature_is_refused() {
    let u = url("0.1.0-alpha.8");
    assert_eq!(verify(KEY, SIG8, DATA, &u), Ok(()));
    let mut changed = DATA.to_vec();
    changed[0] ^= 1;
    assert_eq!(verify(KEY, SIG8, &changed, &u), Err(Error::BadSignature));
    assert_eq!(verify(KEY, "bm9wZQ==", DATA, &u), Err(Error::BadSignature));
    assert_eq!(verify(KEY, "", DATA, &u), Err(Error::BadSignature));
}

#[test]
fn an_old_signed_file_cannot_be_passed_off_as_new() {
    // same bytes, genuinely signed, but the signature names the alpha.6 file
    let u = url("0.1.0-alpha.8");
    assert_eq!(verify(KEY, SIG6, DATA, &u), Err(Error::BadSignature));
    let o = Offer {
        version: "0.1.0-alpha.8".into(),
        notes: String::new(),
        url: u,
        signature: SIG6.into(),
    };
    assert_eq!(verify_offer(KEY, &o, DATA), Err(Error::BadSignature));
}

#[test]
fn without_the_update_key_nothing_is_installed() {
    let u = url("0.1.0-alpha.8");
    assert_eq!(verify("", SIG8, DATA, &u), Err(Error::NotSetUp));
    if PUBLIC_KEY.is_empty() {
        assert_eq!(verify(PUBLIC_KEY, SIG8, DATA, &u), Err(Error::NotSetUp));
    } else {
        // the project's key did not sign the test fixtures
        assert_eq!(verify(PUBLIC_KEY, SIG8, DATA, &u), Err(Error::BadSignature));
    }
}
