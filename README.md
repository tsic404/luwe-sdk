# luwe-sdk

`luwe-sdk` is the application development kit for LUWE: a backend-neutral UI
runtime and controls facade, plus headless localization and regional formatting
for numbers, dates and times.

## Crates

- `luwe-sdk` — backend-neutral application facade (1.0.0). It owns the UI
  runtime boundary: surfaces, windows, views, runtime-scoped handles, revisions,
  neutral events, capabilities, presentation values, protected input and the
  display-free `HeadlessRuntime`. The public API accepts neutral `ViewModel`
  trees and never exposes GTK, GDK, GLib, Cairo or Pango types, nor an
  application-callable `widget()` entry point (C-38, C-76). Its private GTK 4
  adapter renders the controls, so applications depend on `luwe-sdk` instead
  of touching the graphical stack.
- `luwe-sdk-locale` — headless localization crate. Provides explicit
  `LocaleContext` values, exact decimal handling, ICU MessageFormat 2.0
  (`MF2 2.0`) catalogs, typed arguments, per-message language fallback,
  diagnostics and versioned CLDR/tzdb data discovery. Formatting runs on ICU4X
  (ADR-002): the decimal base comes from `icu_decimal`, date/time patterns from
  `icu_datetime`, and cardinal plural rules from `icu_plurals`. Percent and
  currency compose the pinned percent/currency table around that decimal base
  (C-36). The crate is headless: it never links GTK, a session bus or a
  graphical stack.
- `luwe-sdk-controls` — GTK 4 controls crate. Presents Fluent 2 semantic
  controls (`NavigationGroup`, `Button`, `SelectionList`, `Switch`, `Field`,
  `MessageBar`, `ConfirmationDialog`) for host-owned models, plus the extended
  controls (`Textarea`, `Checkbox`, `Slider`, `CollectionView`,
  `FieldStateModel`) through `Control::bind_extended` / `ExtendedView`, and a
  dedicated secret-input binding whose only output is an exclusive `SecretValue`
  handed to the host submit handler. Controls follow theme, reduced-motion,
  text direction and accessibility preferences, and return user events carrying
  the bound `model_revision`. The `localization` Cargo feature optionally adds
  `luwe-sdk-locale`; it is off by default.

All crates expose Rust APIs only. There is no C ABI or stable shared-library
ABI. `luwe-sdk-controls` remains the pinned 0.1.0 widget-level crate for
unmigrated consumers; new applications use the 1.0.0 `luwe-sdk` facade.

## Data root

`luwe-sdk-locale` reads versioned data only from the fixed root
`/usr/share/luwe-sdk/data`:

- CLDR data: `/usr/share/luwe-sdk/data/cldr/<locale_data_version>/`
- IANA tzdb data: `/usr/share/luwe-sdk/data/tzdb/<tzdb_version>/`

Each version directory contains immutable data files, a `manifest.txt` with the
data version, file list, per-file SHA-256 digests and (for CLDR) the pinned
datagen provenance (`generator cldr-data icu@2.x.y`), and `manifest.sha256`
verifying the manifest itself. Missing, incomplete, tampered or unverifiable
versions return `DataVersionUnavailable`; the library never falls back to host
ICU data, system timezone data, environment variables or the current
directory. The loader verifies every digest before the CLDR blob is handed to
ICU4X.

CLDR packs contain a generated `blob` (a postcard ICU4X data blob) plus
`locales.txt` with the percent sign and currency symbols/positions. The blob is
generated from pinned CLDR JSON by `packaging/generate-data.sh`; it is not
committed to the repository. The release repository ships CLDR `48.2.3` and
`49.0.0` (blobs generated with datagen `icu@2.3.0` and `icu@2.4.0`
respectively) and tzdb `2024a` and `2025b` under `data/`. Both CLDR versions
render identically for the supported matrix; they coexist so published output
stays fixed. The tzdb pair carries a real IANA change (Paraguay permanently at
−03 from 2025a, present in `2025b`) so rules-differ evidence is reproducible.
tzdb `zones.txt` is likewise generated at build time: the pinned IANA archives
are compiled with `zic` and scanned by `packaging/tzdb-zones.py` over the whole
public `Instant` range (years 0001-9999), reading both the TZif table and its
POSIX rule footer, so historical Local Mean Time offsets and far-future seasons
(for example `America/New_York` in year 5000) resolve like the pinned tzdata.

`Library::version()` reports the crate/API version, the fixed `MF2 2.0` syntax
version, and the CLDR/tzdb versions that are installed and pass verification.

## Build and test

Requirements: Rust 1.88 or newer, Cargo, `pkg-config`, GTK 4 development
headers (4.8 or newer) for the graphical facade, and `curl`/`bsdtar` to fetch
and unpack the pinned CLDR sources when generating data.

Generate the pinned ICU4X blobs once, then build and test:

```bash
packaging/generate-data.sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

`packaging/generate-data.sh` builds or downloads the pinned datagen binary per
CLDR release and needs network access the first time. Set
`LUWE_SDK_DATA_CACHE` to a pre-populated cache directory (or
`LUWE_SDK_DATA_OFFLINE=1` with a complete cache) for offline runs. Tests fail
with an explicit message naming `packaging/generate-data.sh` when a blob is
missing.

The controls integration test creates real GTK 4 widgets. Without a display it
skips unless `LUWE_SDK_REQUIRE_DISPLAY=1` is set:

```bash
xvfb-run -a env LUWE_SDK_REQUIRE_DISPLAY=1 cargo test --workspace
```

The facade crate adds display-free and display-backed tests:

```bash
cargo test -p luwe-sdk --test headless
xvfb-run -a env LUWE_SDK_REQUIRE_DISPLAY=1 cargo test -p luwe-sdk
```

The controls crate ships a runnable showcase and reproducible capture matrix
for the Controls, Shell, Settings and Files composition samples:

```bash
cargo run -p luwe-sdk-controls --example controls_showcase -- --help
cargo run -p luwe-sdk-controls --example controls_showcase -- \
  --scenario files --theme dark --direction rtl --text-scale 200 --viewport narrow
xvfb-run -a cargo run -p luwe-sdk-controls --example controls_showcase -- \
  --capture ./controls-captures
```

`--capture` renders 35 PNG files covering light, dark, high contrast, LTR, RTL,
long text, 200% text in a 360x640 viewport, reduced motion, the 200% Drawer and
the conflict dialog. The display-backed composition tests
(`tests/display.rs`, `tests/extended_display.rs`, `tests/showcase_display.rs`)
also need `xdotool` to drive real X pointer and keyboard input.

## Consumers and packaging

- `examples/headless_consumer` uses only `luwe-sdk-locale`.
- `examples/graphical_consumer` uses only the backend-neutral `luwe-sdk`
  facade; run it normally for an interactive window or with `--self-check` for
  a display-backed smoke check.
- `crates/luwe-sdk-controls/examples/controls_showcase.rs` renders the
  shared-control and host-composition samples (Controls, Shell, Settings,
  Files, the 200% Drawer and the conflict dialog) interactively or as a PNG
  capture matrix.
- `packaging/check-boundaries.py sdk-api` scans the facade public API and
  generated documentation for backend names and exposed `widget()` entries.
  The same script scans a consumer path (`check-boundaries.py consumer
  <path>`) or all four LUWE consumers (`check-boundaries.py all`);
  `--self-test` proves both modes reject a backend violation.
- `packaging/build-arch.sh` builds the Arch packages (`PKGBUILD` + `makepkg`)
  for the shared Cargo directory source, the localization library and the
  GTK 4 controls library; it writes `SHA256SUMS`, signs packages and the
  repository database with `LUWE_SDK_SIGNING_KEY`, and creates the local
  `luwe-sdk.db.tar.gz` repository. The packages install the fixed layout
  `/usr/share/luwe-sdk/cargo/vendor/`, `/usr/share/luwe-sdk/cargo/config.toml`
  and `/usr/share/luwe-sdk/data/`. The `PKGBUILD` declares the pinned ICU4X,
  CLDR JSON and IANA tzdb sources with `sha256sums` and runs the generator from
  `build()`, so packages never depend on blobs committed to the repository.

Official support is Arch Linux (official project) on `x86_64`. Arch Linux ARM,
other distributions, derivatives and architectures are not supported.

See `docs/developer-guide.md`, `docs/catalog-format.md` and
`docs/packaging.md` for API, catalog, data and release details.

## Design

Authoritative behavior lives in the project design repository
(`tsic/lume-design`, path `luwe-sdk/`), frozen for this implementation at
`3710c5ac0774091af73d75d1166e6f4eb1367d30`:

- `01-scope.md` — position, goals, scope, forbidden behavior.
- `adr/ADR-002.md` — Rust / GTK 4 / ICU4X, MF2 2.0 catalogs, Arch
  `.pkg.tar.zst` dev/runtime split and signed repository, data updates.
- `design/contracts.md` C-32–C-39 and C-45–C-49, `design/modules.md` M-7–M-10,
  `design/fluent-2.md` C-27–C-31, `design/controls-1.1.md` (v1.1,
  `7969cef`), `design/secure-text.md`.
- `design/ui-runtime.md` and `design/contracts.md` C-76 / C-38: the
  `luwe-sdk` 1.0.0 facade, surface/window lifecycle, revisions, capabilities,
  presentation values, headless runtime, GTK adapter boundary and the
  queryable UI-runtime migration table.
- `usage/scenarios.md` SCN-12/13, `verification/criteria.md` AC-54–AC-71 /
  TC-tech-54–TC-tech-71, AC-76 / TC-tech-76, AC-59 / TC-tech-59,
  `verification/uat.md`.

## Status

Implemented on branch `multica/TSI-5665`, extending the localization and
control baseline from `multica/TSI-5394` and `multica/TSI-5238`; see the PR and
`docs/developer-guide.md` for clause-to-test mapping and remaining release
prerequisites. ADR-002 selects ICU4X as the localization engine and the
migration is implemented: CLDR blobs are generated at build/package time from
pinned sources and verified before use, and the `hour_cycle` allow list is
`h11`/`h12`/`h23` as frozen in the design. Formal release signing, package
repository publication and QA installation evidence on the Arch Linux
`x86_64` baseline remain release and acceptance prerequisites.

No license file has been declared in this repository yet.
