#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Write update.json (docs/technical/25-updates.md) for a release, from the files in its dist
folder and their update signatures (<file>.sig, made by `cargo tauri signer sign`).

    scripts/update-feed.py dist v0.1.0-alpha.8 ctrlaltmg/ctrlaltnotes > dist/update.json

Fails unless every update file has its signature and the signature names that file (the app
refuses one that does not). Prints nothing and fails if there are no signed files at all."""
import base64, datetime, json, pathlib, re, sys

# file name pattern -> the feed keys the apps look up
KINDS = [
    (r"_universal\.app\.tar\.gz$", ["darwin-aarch64", "darwin-x86_64"]),
    (r"_x64-setup\.exe$", ["windows-x86_64"]),
    (r"_amd64\.AppImage$", ["linux-x86_64"]),
    (r"_android\.apk$", ["android"]),
]


def signed_fields(sig_b64):
    """The fields of a minisign signature's trusted (signed) comment."""
    for line in base64.b64decode(sig_b64).decode().splitlines():
        if line.startswith("trusted comment: "):
            return line[len("trusted comment: "):].split("\t")
    return []


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    dist, tag, repo = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
    if not re.fullmatch(r"v\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?", tag):
        sys.exit(f"not a version tag: {tag}")
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", repo):
        sys.exit(f"not a repository: {repo}")
    # the apps compare the download address letter for letter with DOWNLOADS (crates/update), which is
    # lowercase; GitHub accepts any capitalisation of the repository's name
    repo = repo.lower()
    version = tag[1:]
    platforms = {}
    for f in sorted(dist.iterdir()):
        for pattern, keys in KINDS:
            if not re.search(pattern, f.name):
                continue
            if not f.name.startswith(f"CtrlAltNotes_{version}_"):
                sys.exit(f"{f.name}: not named for version {version}")
            sig = f.with_name(f.name + ".sig")
            if not sig.is_file():
                sys.exit(f"{f.name}: no update signature ({sig.name})")
            text = sig.read_text().strip()
            if f"file:{f.name}" not in signed_fields(text):
                sys.exit(f"{sig.name}: the signed comment does not name {f.name}")
            entry = {"url": f"https://github.com/{repo}/releases/download/{tag}/{f.name}", "signature": text}
            for k in keys:
                if k in platforms:
                    sys.exit(f"two files for {k}")
                platforms[k] = entry
    if not platforms:
        sys.exit("no signed update files in " + str(dist))
    feed = {
        "version": version,
        "notes": f"CtrlAltNotes {version}. What changed: https://github.com/{repo}/blob/{tag}/docs/technical/18-changelog.md",
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    print(json.dumps(feed, indent=1, sort_keys=True))


if __name__ == "__main__":
    main()
