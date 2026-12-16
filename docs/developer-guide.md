# Developer guide

## Layout and module ownership

| Path | Responsibility |
| --- | --- |
| `crates/luwe-sdk-locale/src/bcp47.rs` | BCP 47 parsing, canonicalization, extension stripping and ordered supported-language resolution (C-34). |
| `crates/luwe-sdk-locale/src/context.rs` | Immutable `LocaleContext`: explicit language chain, region, timezone, hour cycle and pinned data versions; number/date/time/plural entry points (M-9, C-32, C-36). |
| `crates/luwe-sdk-locale/src/decimal.rs` | Exact decimal parsing, 34-significant-digit bounds, ties-to-even rounding and plural operands (C-35, C-36). |
| `crates/luwe-sdk-locale/src/format.rs` | Number styles with exact ties-to-even rounding, ICU4X decimal/date-time formatting, pinned percent/currency composition, DST fold detection and numeric offsets, ICU4X cardinal plural rules (C-35, C-36). |
| `crates/luwe-sdk-locale/src/mf2.rs` | MF2 2.0 subset parser/validator and catalog document parser (M-8, C-33, C-35). |
| `crates/luwe-sdk-locale/src/catalog.rs` | `CatalogBundle::load`/`translate`, per-message fallback, diagnostics, typed arguments (M-8, C-33–C-35, C-37). |
| `crates/luwe-sdk-locale/src/data.rs` | Fixed data root discovery, manifest and SHA-256 verification, cached ICU4X blob providers, pinned percent/currency table and cardinals, tzdb pack parsing (M-10, C-38, C-39). |
| `crates/luwe-sdk-locale/src/version.rs` | `Library::version()` metadata (C-38). |
| `crates/luwe-sdk-controls/src/model.rs` | Host-owned control models, availability/business status, display tokens and accessibility preferences (M-7, C-26–C-31, C-58). |
| `crates/luwe-sdk-controls/src/view.rs` | `Control::bind`, `View::update`, `View::user_events`, GTK 4 widget rendering, revision checks and event revision capture (M-7, C-32). |
| `data/` | Released versioned CLDR/tzdb data packs and manifests (M-10). |
| `packaging/` | Arch `PKGBUILD`, `makepkg` build script, signed repository, baseline/platform checks and package verification. |
| `examples/` | Independent headless and graphical consumers used for offline install checks. |

## Ownership, threading and errors

- Public locations are always the caller's explicit values. `LocaleContext`
  owns its normalized language chain, region, timezone, hour cycle and loaded
  data packs. No API writes process or system locale/timezone settings.
- `LocaleContext` and `CatalogBundle` are immutable and can be read from
  multiple threads concurrently. Rust lifetimes replace explicit
  `destroy` operations; results own their `text` strings.
- `View` wraps GTK 4 widgets, which must be created, updated and dropped on the
  GTK UI thread. The core revision/event state is mutex-protected; an event
  captures the revision bound when the user acted, even if the host updates
  the view before consuming the event.
- Errors use stable categories: `InvalidArgument`, `InvalidLanguageTag`,
  `UnsupportedLanguage`, `InvalidRegion`, `InvalidContext`, `MissingMessage`,
  `CatalogInvalid`, `DuplicateMessageId`, `PluralBranchMissing`,
  `DataVersionUnavailable`, `InvalidTimeZone`, `InvalidInstant`,
  `ResourceUnavailable`. Diagnostics never echo argument values.
- Control models require non-empty control/action identifiers; a negative
  initial revision or a non-increasing update returns `InvalidArgument` and
  leaves the bound model, revision and rendered widgets unchanged.

## Data packs and versioning

`LocaleContext::create` and `CatalogBundle::load` require explicit
`locale_data_version` / `tzdb_version` values. Packaged data lives only under
`/usr/share/luwe-sdk/data/{cldr,tzdb}/<version>/`.

A CLDR pack directory contains:

```text
manifest.txt
manifest.sha256
locales.txt     percent sign and currency symbols/positions
blob            generated ICU4X CLDR blob (not committed)
```

A tzdb pack directory contains `manifest.txt`, `manifest.sha256` and
`zones.txt`.

`manifest.txt` starts with `luwe-sdk-data 1`, declares `kind`, `version`, an
optional `generator <source> <tag>` line (CLDR packs record the pinned datagen
tag, e.g. `generator cldr-data icu@2.4.0`), and one `file <name> <sha256>` line
per data file. `manifest.sha256` contains the SHA-256 digest of `manifest.txt`.
Loading verifies the manifest digest first, then every listed file digest; any
failure returns `DataVersionUnavailable` without activating the version or
changing other installed versions. Only after verification does the CLDR blob
become an ICU4X `BlobDataProvider`; providers are cached per verified content
digest so repeated context creation does not reparse or grow memory.

`packaging/generate-data.sh` is the only producer of `blob` files. It embeds
the frozen datagen marker/locale matrix, builds or reuses the pinned datagen
per CLDR release (`icu@2.3.0` for `48.2.3`, `icu@2.4.0` for `49.0.0`), writes
the blob, and rewrites `manifest.txt`/`manifest.sha256`. `LUWE_SDK_DATA_CACHE`
selects an offline cache; `LUWE_SDK_DATA_OFFLINE=1` forbids network access.
The repository never commits blobs; tests fail with a clear message when a
blob is absent.

The shipped first-release data covers CLDR `48.2.3` and `49.0.0` for `en`,
`de`, `fr`, `zh-Hans` and `zh-Hans-CN`, and tzdb `2024a`/`2025b` for `UTC`,
`Asia/Shanghai`, `America/New_York`, `Europe/Berlin`, `Africa/Cairo` and
`America/Asuncion` (transitions covering years 0001-9999, generated from the
pinned IANA tarballs by `packaging/tzdb-zones.py`). Both CLDR versions render
identically for the supported matrix, which is intended: they coexist so
published output stays fixed. The tzdb pair carries a real IANA change:
`2024a` ends Paraguay DST on 2025-03-23, while `2025b` keeps `-03`
permanently (tzdata 2025a), so a fixed instant formats differently. Data is
immutable once published; updates arrive as new version directories in a new
formal release.

## Catalog format

See `docs/catalog-format.md`. Example plural message:

```text
message report.items
param count Int64
param when Instant
pattern+
.match {$count :number select=plural}
one {{One item at {$when}}}
other {{Many items at {$when}}}
* {{Many items at {$when}}}
end
```

That `*` catch-all is mandatory MF2 syntax and is excluded from cardinal
category-set comparisons. A translation entry is rejected at load, never at
translate time, when it adds functions/options, uses a non-cardinal selector,
references `Int64`/`Decimal` as text, omits `*`, or has a mismatched schema.

## Controls and accessibility

- `Theme::{Light, Dark, HighContrast}` maps to semantic CSS classes following
  the Fluent 2 mapping colors; high contrast uses GTK system colors and a
  thicker focus outline.
- `AccessibilityPreferences::reduced_motion` disables CSS transitions and
  animations; model direction maps to GTK RTL/LTR text direction.
- Controls expose accessible labels, descriptions, disabled/checked states and
  selected markers. Disabled/read-only controls show the host-provided reason.
- Only enabled actions emit events. Disabled, read-only and navigation-focus
  changes emit nothing. Events carry `model_revision`, `action_id` and a
  `UserEventKind` (`Activated`, `SelectionRequested`, `SwitchRequested`,
  `FieldEditRequested`).
- `ConfirmationDialog` is presented by the SDK in a real modal window that is
  transient for the host window the view is embedded in, so GTK blocks input
  to the background. The dialog places the safe action before the confirmation
  action, focuses the safe action, traps `Tab`/`Shift+Tab`, maps `Esc` to the
  safe action, and disables confirmation when `confirm_enabled` is false. When
  the host applies the next model, the modal closes and focus returns to the
  control that opened it, or to the visible heading when that control is gone.
- The SDK never calls settings, devices, authorization or session backends and
  never changes host-confirmed values.

## Frozen clause to test map

| Clause / TC | Tests (`crates/luwe-sdk-locale/src/tests/`, `crates/luwe-sdk-controls/`) |
| --- | --- |
| AC-54 / TC-tech-54 language chain, isolation, ownership, number/date fields | `context_format::resolves_language_chain_and_rejects_invalid_context_input`, `formats_numbers_with_explicit_locale_and_region`, `formats_region_specific_numbers_and_dates`, `maps_the_three_allowed_hour_cycles_at_midnight_and_noon`, `renders_shanghai_times_in_the_context_hour_cycle`, `renders_the_decimal_base_from_the_pinned_cldr_blob`, `keeps_contexts_isolated_and_thread_safe` |
| AC-57 / TC-tech-57 DST folds, offsets, host isolation | `context_format::formats_dates_and_times_across_dst_folds`, `data_versions::ignores_host_time_zone_and_current_directory` |
| AC-55 / TC-tech-55 catalog fallback, diagnostics, plural branches, MF2 subset, typed arguments | `catalogs::resolves_catalog_fallback_per_message`, `rejects_malformed_catalogs_at_load`, `validates_plural_branch_sets`, `validates_mf2_subset_and_schema_at_load`, `renders_typed_arguments_and_rejects_invalid_arguments` |
| AC-56 / TC-tech-56 dev/runtime layout, offline Cargo source, independent consumers, Arch baseline, signature checks, failure paths | `packaging/PKGBUILD` + `packaging/build-arch.sh` (`makepkg`/`repo-add`), `packaging/verify-packages.sh` (including `--self-test`), `packaging/verify-failure-paths.sh`, `packaging/check-platform.sh`, `examples/headless_consumer`, `examples/graphical_consumer`, CI `package` job on the declared Arch Linux `x86_64` baseline |
| AC-58 / TC-tech-58 revision monotonicity, events, disabled actions, GTK presentation, C-29 disabled reasons, C-31 dialog focus trap/restore | controls `src/tests.rs` (revision/event core), `tests/display.rs` (real GTK widgets under Xvfb with `LUWE_SDK_REQUIRE_DISPLAY=1`; a real transient modal `GtkWindow` for the confirmation, real X pointer/keyboard events via `xdotool` proving background taps and clicks are blocked, update focus retention, disabled option reason) |
| AC-59 / TC-tech-59 MF2 syntax/version and data compatibility | `catalogs::rejects_malformed_catalogs_at_load`, `data_versions::reports_library_and_installed_data_versions`, `data_versions::keeps_published_data_versions_immutable` |
| AC-55 / TC-tech-55 exact decimal plural operands | `context_format::selects_plural_categories_from_exact_decimal_operands` |
| AC-60 / TC-tech-60 immutable data versions, tamper detection, fixed root, rules differ | `data_versions::rejects_tampered_manifest_content_and_digest`, `data_versions::keeps_published_data_versions_immutable`, `data_versions::keeps_tzdb_versions_distinct_while_both_installed`, `data_versions::ignores_host_time_zone_and_current_directory` |

Localization integration is optional: `cargo check -p luwe-sdk-controls
--features localization` verifies the optional dependency and
`localized_text` helper; a consumer that does not enable it builds and uses the
controls without `luwe-sdk-locale`.

## Test-only data root injection

Production APIs always use `/usr/share/luwe-sdk/data`. Unit tests call internal
`create_with_root`, `load_with_root` and `version_with_root` helpers so they can
exercise fixture and tampered copies without a public alternate-root API.

## Known scope of this release

- First-release example locales and tzdb transitions are the fixed sets listed
  above; adding a locale or extending tzdb transitions requires a new data
  version directory and manifest. CLDR blobs are generated, never committed:
  run `packaging/generate-data.sh` (or `makepkg`, which runs it from
  `build()`).
- Official support is Arch Linux (official project) `x86_64`; Arch Linux ARM,
  other distributions, derivatives and architectures are not supported.
- Formal release signing, package repository publishing and independent QA
  installation/run evidence on the Arch Linux `x86_64` baseline are release
  and acceptance prerequisites outside this code PR.
