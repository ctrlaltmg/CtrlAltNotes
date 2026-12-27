// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Which links the app hands to the system's browser or mail app. The page has checked them
//! already (`safeHref` in ui/md.js); this check does not trust it, because the system would
//! also open files, programs and other apps' links.

/// Longer than any real link; Windows and the browsers have limits of their own.
const MAX_LINK: usize = 8192;

/// A web link with a host, or a mail link with one recipient and nothing else: no `?cc=&bcc=&body=`,
/// and none of the characters some mail helpers take for a second address or field.
/// The page sends links the way browsers write them: ASCII, everything else percent-encoded.
pub(crate) fn may_open(url: &str) -> bool {
    let plain = |b: u8| b.is_ascii_graphic() && !matches!(b, b'"' | b'<' | b'>');
    if url.len() > MAX_LINK || !url.bytes().all(plain) {
        return false;
    }
    match url.split_once(':') {
        Some(("https" | "http", rest)) => rest
            .strip_prefix("//")
            .is_some_and(|r| !r.is_empty() && !r.starts_with(['/', '\\', '?', '#'])),
        Some(("mailto", to)) => {
            !to.is_empty() && !to.contains(['?', '#', '&', ',', ';', '\\']) && percent_ok(to)
        }
        _ => false,
    }
}

/// Every `%` starts an encoded byte, and none of them hides a separator or a control character.
fn percent_ok(s: &str) -> bool {
    s.split('%').skip(1).all(|p| {
        p.get(..2)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .is_some_and(|b| b > b' ' && b != 0x7f && !b"?#&,;\\\"<>%".contains(&b))
    })
}
