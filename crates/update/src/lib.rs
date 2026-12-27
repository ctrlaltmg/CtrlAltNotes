// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Updates (design: docs/technical/25-updates.md). The app asks one fixed address,
//! [`FEED_URL`], whether a newer version exists. The answer names a file on the project's GitHub
//! releases and the signature of that file. Before anything is installed:
//!
//! * the version must be newer than the running one (no downgrades);
//! * the file must be on the project's own release page for exactly that version ([`check_url`]);
//! * the file must carry a valid signature by the project's update key ([`PUBLIC_KEY`]), and
//!   the signed comment must name that same file, version included ([`verify`]). The feed itself
//!   is not signed, so this is what stops a changed feed from offering an older, genuinely
//!   signed file as if it were new.
//!
//! Nothing about the person or their notes is sent: the request is a plain GET of [`FEED_URL`].
#![forbid(unsafe_code)]

use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde_json::Value;
use std::fmt;

/// The update feed. Published with the website, so an update reaches people only when the
/// maintainer publishes the site for that release.
pub const FEED_URL: &str = "https://ctrlaltnotes.com/update.json";

/// Every update file must be under this address, in the folder of its own version tag.
pub const DOWNLOADS: &str = "https://github.com/ctrlaltmg/ctrlaltnotes/releases/download/";

/// The project's update key (public half; base64 of the minisign public key file, as
/// `cargo tauri signer generate` writes it). Empty until the key exists: then nothing is ever
/// offered or installed.
pub const PUBLIC_KEY: &str = "";

/// The feed is a few hundred bytes; anything far bigger is refused unread.
pub const MAX_FEED_BYTES: usize = 64 * 1024;

/// An update the feed offers for this platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub signature: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No update key in this build.
    NotSetUp,
    /// The feed is not what the release workflow writes.
    BadFeed(&'static str),
    /// The file is not on the project's release page for that version.
    BadUrl,
    /// The signature does not verify, or names another file.
    BadSignature,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotSetUp => f.write_str("updates are not set up in this build"),
            Error::BadFeed(why) => write!(f, "the update information is not valid ({why})"),
            Error::BadUrl => f.write_str("the update is not on the project's release page"),
            Error::BadSignature => f.write_str("the update's signature is not valid"),
        }
    }
}

impl std::error::Error for Error {}

fn version(s: &str) -> Option<semver::Version> {
    let v = semver::Version::parse(s).ok()?;
    v.build.is_empty().then_some(v)
}

/// Is `remote` a newer version than `current`? Both must be plain versions (`0.1.0-alpha.8`).
pub fn is_newer(remote: &str, current: &str) -> bool {
    match (version(remote), version(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

/// Read the feed and return the update for `platform` (`darwin-aarch64`, `windows-x86_64`,
/// `linux-x86_64`, `android`…) if it is newer than `current`.
pub fn offer(feed: &[u8], platform: &str, current: &str) -> Result<Option<Offer>, Error> {
    if feed.len() > MAX_FEED_BYTES {
        return Err(Error::BadFeed("too large"));
    }
    let v: Value = serde_json::from_slice(feed).map_err(|_| Error::BadFeed("not JSON"))?;
    let ver = v
        .get("version")
        .and_then(Value::as_str)
        .ok_or(Error::BadFeed("no version"))?;
    let ver = ver.strip_prefix('v').unwrap_or(ver);
    if version(ver).is_none() {
        return Err(Error::BadFeed("not a version number"));
    }
    if !is_newer(ver, current) {
        return Ok(None);
    }
    let Some(p) = v.get("platforms").and_then(|p| p.get(platform)) else {
        return Ok(None); // nothing for this platform in this release
    };
    let field = |k: &'static str| {
        p.get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or(Error::BadFeed(k))
    };
    let (url, signature) = (field("url")?, field("signature")?);
    check_url(url, ver)?;
    let notes: String = v
        .get("notes")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(2000)
        .collect();
    Ok(Some(Offer {
        version: ver.to_string(),
        notes,
        url: url.to_string(),
        signature: signature.to_string(),
    }))
}

/// The file's name, if `url` is a file on the project's release page for `version` exactly.
pub fn check_url<'a>(url: &'a str, version: &str) -> Result<&'a str, Error> {
    let folder = format!("{DOWNLOADS}v{version}/");
    let name = url.strip_prefix(&folder).ok_or(Error::BadUrl)?;
    let ok = !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        && name.contains(&format!("_{version}_"));
    if ok {
        Ok(name)
    } else {
        Err(Error::BadUrl)
    }
}

fn unbase64(s: &str) -> Result<String, Error> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|_| Error::BadSignature)?;
    String::from_utf8(raw).map_err(|_| Error::BadSignature)
}

/// Check that `data`, downloaded from `url`, is signed by `public_key` and that the signed
/// comment names the file at `url` (so its version), and nothing else.
pub fn verify(public_key: &str, signature: &str, data: &[u8], url: &str) -> Result<(), Error> {
    if public_key.trim().is_empty() {
        return Err(Error::NotSetUp);
    }
    let name = url.rsplit('/').next().unwrap_or("");
    let pk = PublicKey::decode(&unbase64(public_key)?).map_err(|_| Error::NotSetUp)?;
    let sig = Signature::decode(&unbase64(signature)?).map_err(|_| Error::BadSignature)?;
    // checks the file and the signed comment; prehashed (`ED`) signatures only, as Tauri makes
    pk.verify(data, &sig, false)
        .map_err(|_| Error::BadSignature)?;
    let named = sig
        .trusted_comment()
        .split('\t')
        .any(|part| part.strip_prefix("file:") == Some(name));
    if name.is_empty() || !named {
        return Err(Error::BadSignature);
    }
    Ok(())
}

/// The whole check before installing: the file is the one the offer names, on the release page
/// of the offer's version, and signed by the project's key.
pub fn verify_offer(public_key: &str, offer: &Offer, data: &[u8]) -> Result<(), Error> {
    check_url(&offer.url, &offer.version)?;
    verify(public_key, &offer.signature, data, &offer.url)
}
