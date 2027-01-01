# Packaging and offline consumption

`packaging/build-arch.sh [output-dir]` builds the Arch packages from this
checkout with `packaging/PKGBUILD` and `makepkg`, signs them when
`LUWE_SDK_SIGNING_KEY` names a GPG key, writes `SHA256SUMS`, and creates the
local `luwe-sdk.db.tar.gz` repository with `repo-add`. It must run as a regular
user (`makepkg` refuses root) and requires `cargo`, `python3`, `makepkg`,
`repo-add`, `bsdtar`, `curl` and `zstd`.

Official support is Arch Linux (official project) `x86_64`. Arch Linux ARM is a
separate project; other distributions, derivatives and architectures are not
supported and must not be advertised as such.

## Packages

| Package | Contents |
| --- | --- |
| `luwe-sdk-cargo-source` | Shared Cargo directory source `/usr/share/luwe-sdk/cargo/vendor/` with `luwe-sdk-locale-0.1.0/`, `luwe-sdk-controls-0.1.0/` and `luwe-sdk-1.0.0/` (each with `.cargo-checksum.json`) and the source-replacement template `/usr/share/luwe-sdk/cargo/config.toml`. |
| `luwe-sdk-locale-runtime` | `/usr/share/luwe-sdk/data/cldr/<version>/` (with the generated ICU4X `blob`, `locales.txt` and manifests), `/usr/share/luwe-sdk/data/tzdb/<version>/` and `/usr/share/luwe-sdk/metadata/luwe-sdk-locale.toml`. Depends on `glibc` only. |
| `luwe-sdk-locale-dev` | Depends on the shared Cargo source and the localization runtime; installs the offline developer documentation. |
| `luwe-sdk-controls-runtime` | `/usr/share/luwe-sdk/metadata/luwe-sdk-controls.toml`; declares `gtk4>=4.8` (the minimum comes from `_gtk4_min` in the PKGBUILD). |
| `luwe-sdk-controls-dev` | Vendored crates.io dependencies needed to build `luwe-sdk-controls` (GTK 4 Rust crates and their transitive closure), the offline developer documentation, and dependencies on the shared source, controls runtime and `gtk4>=4.8`. |
| `luwe-sdk-runtime` | `/usr/share/luwe-sdk/metadata/luwe-sdk.toml`, including `ui_runtime_migration_major` and the C-38 `[[ui_runtime_migration]]` table; depends on the controls runtime and `gtk4>=4.8`. |
| `luwe-sdk-dev` | Depends on the shared source, the facade runtime and the controls dev package; installs the offline facade documentation. |

The shared source package exists because all dev packages resolve the single
fixed directory source; pacman only conflicts on duplicated files, so a shared
owner keeps the headless installation free of GTK crates.

Consumers configure their own `.cargo/config.toml` (the examples already do):

```toml
[source.crates-io]
replace-with = "luwe-sdk-local"

[source.luwe-sdk-local]
directory = "/usr/share/luwe-sdk/cargo/vendor"
```

Then build offline:

```bash
cd examples/headless_consumer
cargo build --offline
./target/debug/luwe-sdk-headless-consumer

cd ../graphical_consumer
cargo build --offline
./target/debug/luwe-sdk-graphical-consumer            # interactive window
xvfb-run -a ./target/debug/luwe-sdk-graphical-consumer --self-check
```

Headless consumers resolve only `luwe-sdk-locale`; its Cargo dependency closure
contains no GTK, graphical or session crates and it does not depend on the
controls crate. Missing crates, missing data versions, tampered manifests,
missing or invalid package/repository signatures and unsupported
platforms fail instead of silently falling back.

## Pinned data sources

Generated ICU4X CLDR blobs are deliberately absent from the repository. The
PKGBUILD declares the pinned inputs in `source=()` with `sha256sums`:

- ICU4X source tarballs for datagen tags `icu@2.3.0` (CLDR `48.2.3`) and
  `icu@2.4.0` (CLDR `49.0.0`);
- CLDR JSON full zips for `48.2.3` and `49.0.0`;
- IANA tzdata tarballs for `2024a` and `2025b`, compiled with `zic` and
  converted by `packaging/tzdb-zones.py` into the generated `zones.txt` tables
  (kept as archives via `noextract`; the tables are not committed).

`build()` builds datagen from the unpacked ICU4X sources (or reuses a cache
provided through `LUWE_SDK_DATA_CACHE`), copies the checked-in text fixtures
into `$srcdir/data`, and runs `packaging/generate-data.sh` with
`LUWE_SDK_DATA_OFFLINE=1`. The generator writes `data/cldr/<version>/blob`,
records `generator cldr-data <tag>` and per-file SHA-256 digests in
`manifest.txt`, and rewrites `manifest.sha256`. The runtime package installs
only the generated result under `/usr/share/luwe-sdk/data/`.

## Installation and signature verification

Publish the signed repository database and packages, then point pacman at it
with mandatory signature verification:

```ini
[luwe-sdk]
SigLevel = Required DatabaseRequired
Server = file:///path/to/repository
```

The signing key must be trusted first (`pacman-key --add` followed by
`pacman-key --lsign-key`). Installing or upgrading without a valid repository
database signature or package signature is refused by pacman.

Release metadata is installed under `/usr/share/luwe-sdk/metadata/` and
`Library::version()` reports the same crate/API version, `MF2 2.0` syntax
version and manifest-verified CLDR/tzdb versions discovered from the fixed
data root.

## Verification and CI

- `packaging/arch-baseline.env` records the first-install verification
  baseline: the Arch Linux Archive snapshot date, the enabled official
  repositories and the matching `archlinux:base-devel-<date>` image.
- `packaging/check-platform.sh` checks Arch Linux `x86_64`, the declared
  repository set, the baseline image/snapshot pairing, `rustc` against the
  PKGBUILD `_rust_min`, and the baseline `gtk4` package against the PKGBUILD
  `_gtk4_min` using pacman's version comparison. With
  `LUWE_SDK_REQUIRE_SNAPSHOT=1` (set in CI) it also proves that every enabled
  baseline repository is served from
  `https://archive.archlinux.org/repos/2026/12/13/` and that the installed
  `gtk4` and `rust` packages equal the candidates from that pinned snapshot.
- `packaging/verify-packages.sh` checks package identity, architecture,
  version, metadata consistency with the crate manifests and data
  directories, the headless/GTK dependency split, the Cargo directory source
  contents (including the per-crate versioned vendor directories), the
  facade metadata (`version`, `api_version`, minimum GTK/Rust versions,
  `ui_runtime_migration_major` and the five C-38 migration table rows),
  `SHA256SUMS`, package signatures and the repository database signature.
  Signature checks take `LUWE_SDK_VERIFY_KEY`, an armored public key imported
  into an isolated temporary `GNUPGHOME`, because gpg 2.4 with keyboxd ignores
  `--keyring` during verification. `--self-test` proves mismatched locale
  metadata and migration-major versions are rejected.
- `packaging/verify-failure-paths.sh` proves that an unsupported
  platform/architecture/repository set, an out-of-range Rust or GTK baseline,
  missing or invalid package signatures, an invalid repository database
  signature, a corrupt data manifest and a missing vendored crate are
  rejected.

CI runs on the declared baseline images:
`archlinux:base-20261213.0.638843` for `test` and
`archlinux:base-devel-20261213.0.638843` for `package`, and points pacman at
the Arch Linux Archive snapshot `https://archive.archlinux.org/repos/2026/12/13/`
for the official `core` and `extra` repositories before installing anything, so
the GTK 4 and Rust versions the jobs prove are the snapshot's, not the rolling
mirror's. The package job signs with an ephemeral CI key, verifies
signatures, serves the local repository, checks the headless install has no GTK
dependency, and runs both consumers offline. Both jobs cache
`.cache/luwe-sdk-data/archives` and `.cache/luwe-sdk-data/datagen`, run
`packaging/generate-data.sh` before `cargo test`/`makepkg`, and record the
measured generation wall time in the job summary.

Formal release signing with the production key, publication of the signed
package repository, supported upgrade paths and independent install/upgrade
acceptance on the Arch Linux `x86_64` baseline remain release-owner and QA
prerequisites. The CI signing job proves the mechanism only.
