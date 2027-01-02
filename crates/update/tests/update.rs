// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! The fixtures are signed with a throwaway key made only for these tests (its secret half was
//! deleted); it is not the project's update key.
use base64::Engine;
use ctrlaltnotes_update::{
    capped, check_url, is_newer, offer, release_page, verify, verify_offer, Error, Offer,
    DOWNLOADS, PUBLIC_KEY,
};

use std::future::{poll_fn, Future};
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll, Waker};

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
    assert!(is_newer("0.1.0-beta.1", "0.1.0-alpha.10"));
    assert!(!is_newer("0.1.0-alpha.10", "0.1.0-beta.1"));
    assert!(is_newer("0.2.0-alpha.1", "0.1.0"));
    assert!(!is_newer("0.1.0-alpha.7", "0.1.0-alpha.7"));
    assert!(!is_newer("0.1.0-alpha.6", "0.1.0-alpha.7"));
    assert!(!is_newer("garbage", "0.1.0-alpha.7"));
    assert!(!is_newer("0.1.0-alpha.8+build", "0.1.0-alpha.7"));
    // the version is shown to the person: no room for a message in it
    assert!(!is_newer(
        "9.9.9-get-the-new-version.at.example.com",
        "0.1.0-alpha.7"
    ));
}

#[test]
fn a_newer_version_is_offered_with_its_file() {
    let u = url("0.1.0-alpha.8");
    let o = offer(&feed("0.1.0-alpha.8", &u, SIG8), "android", "0.1.0-alpha.7")
        .unwrap()
        .unwrap();
    assert_eq!(o.version, "0.1.0-alpha.8");
    assert_eq!(o.url, u);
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
fn package_installs_are_sent_to_the_project_s_own_release_page() {
    assert_eq!(
        release_page("0.1.0-alpha.8").as_deref(),
        Some("https://github.com/ctrlaltmg/ctrlaltnotes/releases/tag/v0.1.0-alpha.8")
    );
    for bad in [
        "",
        "../../../someone/else",
        "0.1.0/../x",
        "0.1.0?x",
        "v0.1.0",
    ] {
        assert_eq!(release_page(bad), None, "{bad}");
    }
}

#[test]
fn a_download_that_never_ends_is_given_up() {
    let mut cx = Context::from_waker(Waker::noop());
    let received = AtomicU64::new(0);
    // a server that keeps sending: every poll brings 10 more bytes and never finishes
    let endless = poll_fn(|_| -> Poll<()> {
        received.fetch_add(10, Ordering::Relaxed);
        Poll::Pending
    });
    let mut run = pin!(capped(endless, &received, 25));
    assert_eq!(run.as_mut().poll(&mut cx), Poll::Pending);
    assert_eq!(run.as_mut().poll(&mut cx), Poll::Pending);
    assert_eq!(run.as_mut().poll(&mut cx), Poll::Ready(None));

    let small = AtomicU64::new(25);
    let mut done = pin!(capped(std::future::ready("file"), &small, 25));
    assert_eq!(done.as_mut().poll(&mut cx), Poll::Ready(Some("file")));
}

#[test]
fn an_old_signed_file_cannot_be_passed_off_as_new() {
    // same bytes, genuinely signed, but the signature names the alpha.6 file
    let u = url("0.1.0-alpha.8");
    assert_eq!(verify(KEY, SIG6, DATA, &u), Err(Error::BadSignature));
    let o = Offer {
        version: "0.1.0-alpha.8".into(),
        url: u,
        signature: SIG6.into(),
    };
    assert_eq!(verify_offer(KEY, &o, DATA), Err(Error::BadSignature));
}

#[test]
fn without_the_update_key_nothing_is_installed() {
    let u = url("0.1.0-alpha.8");
    assert_eq!(verify("", SIG8, DATA, &u), Err(Error::NotSetUp));
    assert_eq!(
        verify("not a key", SIG8, DATA, &u),
        Err(Error::BadSignature)
    );
}

#[test]
fn this_build_carries_the_project_key_and_not_the_test_key() {
    assert_ne!(PUBLIC_KEY, KEY.trim());
    let text = base64::engine::general_purpose::STANDARD
        .decode(PUBLIC_KEY)
        .unwrap();
    assert!(String::from_utf8(text)
        .unwrap()
        .starts_with("untrusted comment: minisign public key: 803151CFCE3F0347\n"));
    // a key that could not be read would answer NotSetUp; the test key's signature is refused
    let u = url("0.1.0-alpha.8");
    assert_eq!(verify(PUBLIC_KEY, SIG8, DATA, &u), Err(Error::BadSignature));
}
