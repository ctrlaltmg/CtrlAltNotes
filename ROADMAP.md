# Roadmap

What CtrlAltNotes plans to do, and not do, over the next year (December 2026 to December 2027).
Dates are targets, not promises. Security and data safety always come before new features.
Ideas and questions are welcome as [issues](https://github.com/ctrlaltmg/ctrlaltnotes/issues).

## Done

* **Apps for phones and tablets** that open the same encrypted vault: Android with each release, iPhone and iPad through Apple's TestFlight.
* **macOS**: the app is signed and notarized by Apple (from 0.1.0-alpha.6).
* **Interface languages**: English, Portuguese, Spanish, French and German.

## Planned

| When | What |
|---|---|
| Early 2027 | **A signed Windows installer** (Authenticode), so the first-launch warning goes away |
| Early 2027 | **Contributor License Agreement**, so outside code contributions can be merged ([`CONTRIBUTING.md`](CONTRIBUTING.md)) |
| 2027 | **Independent security audit** of the cryptography, vault format and sync, with the report published |
| 2027 | **A second maintainer**, so releases, reviews and security reports never depend on one person ([`GOVERNANCE.md`](GOVERNANCE.md)) |
| 2027 | **Translations from the community**, once the Contributor License Agreement is published ([how translations work](docs/translations/README.md)) |
| 2027 | **Reproducible builds**, checked by building each release twice in CI and comparing the files |
| Before 1.0 | **A stable vault format**: 1.0 will read every vault made by an alpha or beta, and the format will then only change with a documented, automatic upgrade |

## Not planned

These will **not** be added, because they would weaken privacy or need a server:

* an account, a CtrlAltNotes server or a CtrlAltNotes cloud: sync stays through folders you choose;
* telemetry, analytics, ads or tracking of any kind;
* features that send note content to a third party (for example online AI or translation services);
* loading code, fonts or images from the internet in the app;
* a way for the developers to recover a vault without the password or recovery key.

This page is reviewed at every release and at least every six months.
