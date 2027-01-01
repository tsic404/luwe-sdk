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
| `crates/luwe-sdk-controls/src/model.rs` | Host-owned control models, availability/business status, display tokens, accessibility preferences, `SwitchStateLabels`, `ButtonIcon`, `NavigationItemIcon` and symbolic icon name validation (M-7, C-26–C-31, C-50, C-52, C-58). |
| `crates/luwe-sdk-controls/src/view.rs` | `Control::bind`, `Control::bind_switch`, `Control::bind_button`, `Control::bind_navigation_group`, `View::update`, `View::update_switch`, `View::update_button`, `View::update_navigation_group`, `View::user_events`, GTK 4 widget rendering, revision checks and event revision capture (M-7, C-32, C-50, C-52). |
| `crates/luwe-sdk-controls/src/extended_model.rs` | Extended models and events: `FieldStatus`, `TextareaModel`, `CheckboxModel`, `SliderModel`, `CollectionViewModel`, `FieldStateModel`, `ExtendedControlModel` and `ExtendedUserEvent`; validation, selection and step rules (C-45–C-48). |
| `crates/luwe-sdk-controls/src/extended_view.rs` | `Control::bind_extended`, `ExtendedView::update`, `ExtendedEventStream`, extended GTK 4 rendering, focus/keyboard handling and event capture (C-45–C-49). |
| `crates/luwe-sdk-controls/src/password.rs` | Dedicated secret-input binding (`PasswordBinding`), `PasswordModel`, `PasswordState`, `PasswordSubmission`, `PasswordError`, and exclusive `SecretValue` (C-47). |
| `crates/luwe-sdk/src/lib.rs` | Backend-neutral facade exports: neutral models, handles, errors, events, capabilities, presentation, runtime contexts and the public `HeadlessRuntime` (C-76, C-38). |
| `crates/luwe-sdk/src/ids.rs` | Runtime, surface, window, view, resource and control identifiers plus opaque handles (C-76). |
| `crates/luwe-sdk/src/model.rs` | `ViewModel`, `ContainerModel`, `LayoutSpec` and tree validation (C-76). |
| `crates/luwe-sdk/src/error.rs` | Non-exhaustive `UiError` with a stable variant set and non-sensitive error context (C-76). |
| `crates/luwe-sdk/src/capability.rs` | `BackendCapabilities`, required/optional capability negotiation and neutral fallbacks (C-76). |
| `crates/luwe-sdk/src/presentation.rs` | Presentation intent, resolved values, scoped snapshots and presentation events (C-76, AC-132). |
| `crates/luwe-sdk/src/events.rs` | Normalized `UserEvent` and single-view event streams with terminal errors (C-76). |
| `crates/luwe-sdk/src/runtime.rs` | Application, application context, surface/window lifecycle, revisions, resource handles, protected input and runtime snapshots (C-76, C-38). |
| `crates/luwe-sdk/src/controls.rs` | Facade `Control`, `View`, `ExtendedView` and `PasswordBinding` wrappers exposing only neutral handles (C-38). |
| `crates/luwe-sdk/src/gtk_adapter.rs` | SDK-private GTK 4 adapter. Native windows, widgets and rendering stay behind the runtime boundary (C-76). |
| `crates/luwe-sdk/src/headless.rs` | Deterministic display-free runtime and its adapter for tests and resource-backed consumers (C-76). |
| `crates/luwe-sdk/tests/headless.rs` | Headless lifecycle, revision, event, resource, capability, presentation, protected-input and snapshot tests run without GTK initialization. |
| `crates/luwe-sdk-controls/examples/controls_showcase.rs` | Runnable GTK 4 showcase and capture entry for the Controls, Shell, Settings, Files, 200% Drawer and conflict-dialog samples; renders the 35-image theme/RTL/scale/reduced-motion matrix. |
| `crates/luwe-sdk-controls/examples/controls_showcase/fixtures/` | Host-owned composition fixtures. They own state, action targets, availability reasons, focus return and readback for the N1–N10, C1, I4 and L2 scenarios. |
| `crates/luwe-sdk-controls/tests/showcase_display.rs` | Display-backed composition tests driving real X pointer and keyboard input for Shell, Settings and Files (N2–N10, L2, 200% narrow Drawer and dialog). |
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
- The facade keeps UI objects on one UI executor. Handles, streams and runtime
  state never cross a thread boundary; use the appropriate event pump for the
  runtime instead of sharing a handle.
- Errors use stable categories: `InvalidArgument`, `InvalidLanguageTag`,
  `UnsupportedLanguage`, `InvalidRegion`, `InvalidContext`, `MissingMessage`,
  `CatalogInvalid`, `DuplicateMessageId`, `PluralBranchMissing`,
  `DataVersionUnavailable`, `InvalidTimeZone`, `InvalidInstant`,
  `ResourceUnavailable`. Diagnostics never echo argument values.
- The extended entry reuses `ErrorCode` without adding variants; the dedicated
  `password` binding uses its own `PasswordErrorCode`
  (`InvalidArgument`, `SecureInputUnavailable`) so the original error enum
  stays exhaustive for existing consumers.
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
  the 26H2 shared tokens (`controls-1.1.md`): light frame `#F3F5FB`, content
  `#F8F9FC`, card/popup `#FFFFFF`, subtle border `#D7DCE8`, text `#1B1B1F` /
  secondary `#5D6470`; dark frame `#1C1D20`, content `#202124`, card/popup
  `#2B2D31`, border `#4A4D54`, text `#F5F5F5` / secondary `#C4C7CC`; high
  contrast uses GTK system colors. Control roots are transparent so the host
  owns the frame/content/card surfaces; buttons, inputs, lists, selections and
  message bars style themselves with `radius.control` 8, `radius.surface` 12,
  48px target heights, a distinct focus ring and `state.selected` (`#E8F1FF` /
  `#303F52`, or system `Highlight`/`HighlightText` in high contrast).
- `Switch` keeps the 48×48 target box and draws a centered 40×20 track with a
  10px radius and a 14×14 knob inset 3px at the leading (off) or trailing (on)
  end. Light and dark use `surface.card`/`border.subtle`/`text.secondary` when
  off and `accent.action`/`action.foreground` when on; high contrast uses the
  GTK system Canvas/CanvasText and Highlight/HighlightText roles. RTL mirrors
  the knob direction and row order.
- `Switch` state text comes from `Control::bind_switch` / `View::update_switch`
  with an optional `SwitchStateLabels { on, off }` pair, shown verbatim for the
  confirmed `checked` value. `None` and the legacy `Control::bind` /
  `View::update` entries do not carry labels and show `On` / `Off`; a NUL or
  all-whitespace entry rejects the whole bind or update with
  `InvalidArgument`, leaving the bound snapshot, revision, focus and labels
  intact. Label changes emit no event, work without the optional `localization`
  feature and leave `status_text` stage copy unchanged.
- `Button` and `NavigationGroup` icons come from `Control::bind_button` /
  `View::update_button` (`Option<ButtonIcon>`) and
  `Control::bind_navigation_group` / `View::update_navigation_group`
  (`&[NavigationItemIcon]`, keyed by the existing stable
  `NavigationItem::target_id`). Names are ASCII symbolic icon names of at most
  128 bytes, starting with a lowercase letter or digit, using only lowercase
  letters, digits and hyphens, and ending in `-symbolic`; paths, URIs, unknown
  item IDs, duplicate associations and invalid names reject the whole bind or
  update with `InvalidArgument` while keeping the bound snapshot, revision,
  focus, icons and event queue unchanged. The icon is resolved on each render
  from the current GTK icon theme and host-registered local resources through
  `GtkImage::from_icon_name`; a missing asset falls back to the label. Each
  icon, decorative layout box and visual label is a `Presentation` node inside
  the existing button or row, so the operation keeps one hit area, one
  accessible operation node, one focus stop and the original activation event.
  Navigation hit rows enforce a 48×48 minimum size independent of host width,
  and expose the host-confirmed current page as the `Selected` accessible
  state on the same named row node. `None`, an empty association list, or the
  legacy `Control::bind` / `View::update` entries clear previous icons instead
  of inheriting them.
- Labels wrap at word or character boundaries and buttons wrap instead of
  ellipsizing; checkboxes wrap their label through a child label so long names
  stay readable at 200% text. RTL mirrors layout order and the slider track
  while literal paths and file names keep their own order. The
  `luwe-reduced-motion` class disables transitions and animations.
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

## Extended controls (C-45–C-49)

- **Compatibility (C-45).** `Control::bind`, `View`, `ControlModel` and
  `UserEventKind` keep their original fields, exhaustive enum branches and
  event semantics. New controls use `Control::bind_extended(model, tokens,
  accessibility, model_revision)` and `ExtendedView::update(...)`;
  `ExtendedControlModel::Existing` wraps any original model and forwards its
  original `UserEventKind` inside `ExtendedUserEventKind::Existing`.
  `ExtendedView::user_events()` returns `ExtendedEventStream`; every event
  carries the triggering revision, control ID, action ID and payload.
  Non-negative revisions must increase strictly per view; invalid updates are
  rejected atomically and leave the previous model, focus, candidate, revision
  and queued events unchanged.
- **Field status (C-46).** `FieldStatus::{Idle, Checking { text }, Invalid {
  reason, correction }, Validated { text }}` drives staging feedback for
  `TextareaModel`, `CheckboxModel`, `SliderModel` and `FieldStateModel`.
  `Checking` freezes candidate edits and moves focus to the status heading when
  the previous focus is lost; `Invalid` keeps the host reason alongside the
  edit surface; `Validated` is host feedback, not an applied or submitted
  result. `FieldStateModel` wraps an original single-line `Field` with a
  `FieldStatus` and keeps `FieldEditRequested`.
- **Textarea (I4).** `TextareaModel` uses LF line endings, normalizes pasted
  CRLF/CR to LF before validation, and enforces `max_bytes` as a UTF-8 byte
  limit. NUL or oversized edits are rejected as a whole: the previous candidate
  and focus stay in place, an inline explanation is shown, and no event is
  emitted until a later valid edit clears it. `Enter` inserts a newline; `Tab`
  leaves the field (`accepts_tab(false)`); Clear is reachable only while
  editable and non-empty and returns focus to the input. Valid changes emit
  one `TextEditRequested { value }`, with no business submission.
- **Checkbox (C1).** `CheckboxModel` toggles its candidate on Space, pointer
  click or assistive activation and emits `CheckRequested { desired }`.
  Auto-repeat while Space is held is suppressed; explicit apply is a separate
  `Button`/`Activated` action. GTK exposes checkbox role, checked state and
  disabled/read-only reasons.
- **Slider (N1).** `SliderModel` separates `actual` from `candidate`; keys move
  by `step` (Up/Down) or toward the maximum/minimum end (Left/Right, mirrored
  for RTL), and Home/End jump to the bounds. Pointer release clamps and snaps
  to the nearest step with ties choosing the larger value. Changing the value
  emits `SliderValueRequested { value }`; repeated boundary actions and
  unavailable states emit nothing. `actual` stays independently readable.
- **Collection view (L2, C-48).** `CollectionViewModel` supports `Single` /
  `Multiple` selection and `List` / `Grid` views, with focus separate from the
  host-owned `selected_item_ids`. Arrow keys only move focus and skip disabled
  items; Space toggles the focused item in multiple mode and selects it in
  single mode; plain click replaces selection; Ctrl+click toggles in multiple
  mode. Selection changes wait for the host snapshot before rendering selected
  state, preserve surviving IDs across view/sort changes, drop IDs that leave
  the result, and emit `CollectionSelectionRequested { selected_item_ids,
  item_id }`. Menus emit `CollectionMenuRequested { origin, target }` with
  selected items for a selected row, a single item for an unselected row, and
  `Collection` for blank/heading targets; loading, failed and disabled groups
  render no menu. Selected counts are announced by assistive technology only
  when the count changes.
- **Composition boundaries (C-49).** N2–N10 add no SDK composite models; hosts
  compose the existing `Control` / `ExtendedView` controls with GTK 4 layout
  and supply every action target, availability reason, status and backend
  result. Pure presentation, focus movement, menu open/close and Esc produce no
  business event; explicit activations produce only the defined `Activated` or
  collection menu events.

### Public API surface

- The `luwe-sdk` 1.0.0 facade is the application-facing runtime boundary. It
  accepts neutral `ViewModel` trees and returns runtime-scoped handles and
  events; it does not expose GTK, GDK, GLib, Cairo or Pango types and does not
  provide an application-callable `widget()` entry point (C-38, C-76).
- `Application::run(config, handler)` initializes the private GTK adapter,
  negotiates capabilities, gives the handler an `ApplicationContext`, closes all
  surfaces and windows on completion and returns a stable `ExitStatus` or
  `UiError`.
- `ApplicationContext::create_surface`, `get_surface`, `open_window`,
  `presentation`, `presentation_events`, `register_resource`,
  `resolve_resource`, `pump_events`, `accessible_state` and
  `snapshot` operate on runtime-scoped handles. `SurfaceHandle::close`,
  `WindowHandle::set_root`, `WindowHandle::close`, `ViewHandle::update`,
  `ViewHandle::events` and `ViewHandle::id` follow the frozen lifecycle and
  revision rules.
- `HeadlessRuntime` is the display-free counterpart with the same surface,
  window and revision semantics. Its `inject` and `inject_presentation` seams
  keep tests deterministic without a platform presentation source, while
  graphical-only operations return `UnsupportedCapability`.
- `Control::bind_extended(model, tokens, accessibility, model_revision) ->
  Result<ExtendedView>` and `ExtendedView::update(model, tokens,
  accessibility, model_revision) -> Result<()>` are the extended entry points.
  They accept `ExtendedControlModel::{Existing, Textarea, Checkbox, Slider,
  CollectionView, FieldState}`. Revisions must be non-negative and strictly
  increasing per view; an invalid update leaves the bound model, candidate,
  focus, revision and queued events unchanged.
- `ExtendedView::user_events() -> ExtendedEventStream` exposes `recv`,
  `try_recv` and `recv_timeout`. Each `ExtendedUserEvent` carries
  `model_revision`, `control_id`, `action_id` and one `ExtendedUserEventKind`:
  `Existing(UserEventKind)`, `TextEditRequested { value }`,
  `CheckRequested { desired }`, `SliderValueRequested { value }`,
  `CollectionSelectionRequested { selected_item_ids, item_id }` or
  `CollectionMenuRequested { origin, target }`, where `MenuOrigin` is
  `Item(ItemId)` / `Collection` and `MenuTarget` is `Items(Vec<ItemId>)` /
  `Collection`. `ExtendedView` also exposes `widget()`, `model()`,
  `model_revision()` and `destroy()`.
- Extended models are `TextareaModel`, `CheckboxModel`, `SliderModel`,
  `CollectionViewModel` and `FieldStateModel`, plus `FieldStatus` and
  `SelectionMode::{Single, Multiple}`, `ViewMode::{List, Grid}` and
  `CollectionState::{Ready, Empty, Loading, Failed}`. Collection items use the
  opaque `ItemId` rather than display names.
- The dedicated secret entry is `PasswordBinding::bind(model, tokens,
  accessibility, model_revision, submit_handler)`,
  `PasswordBinding::update(...)`, `widget()`, `model_revision()` and
  `destroy()`. `PasswordModel` pairs with `PasswordState`, `PasswordError` and
  `PasswordErrorCode::{InvalidArgument, SecureInputUnavailable}`. The only
  secret output is `PasswordSubmission.secret: SecretValue`, which is
  non-cloneable, redacted in `Debug` and wiped on drop.

### Composition samples and showcase entry

The N2–N10 boundary is implemented as host GTK 4 composition rather than an SDK
model. `crates/luwe-sdk-controls/examples/controls_showcase.rs` is the runnable
entry point:

```bash
cargo run -p luwe-sdk-controls --example controls_showcase -- --list
cargo run -p luwe-sdk-controls --example controls_showcase -- \
  --scenario files --theme dark --direction rtl --text-scale 200 --viewport narrow
xvfb-run -a -s '-screen 0 1280x1024x24' cargo run -p luwe-sdk-controls \
  --example controls_showcase -- --capture ./target/showcase
```

`--scenario` selects `controls`, `shell`, `settings`, `files`, `files-drawer`
or `files-dialog`; `--theme`, `--direction`, `--text-scale`, `--viewport`,
`--reduced-motion` and `--long-text` open that scenario interactively.
`--capture` writes the 35-image matrix (light, dark, high contrast, LTR, RTL,
long text, 200% text in a 360x640 viewport, reduced motion, the 200% Drawer and
the conflict dialog) into the chosen directory. The Controls fixture covers
I4, C1, N1, L2, `FieldStateModel` and the B-family rows; Shell covers N6–N9,
progress, status, toast and quick switch; Settings covers categories, N1
slider, explicit apply and host readback/failure/retry; Files covers N2–N5,
N10, the 200% narrow Drawer and the conflict dialog. The shared fixtures live
in `examples/controls_showcase/fixtures/` and are also imported by
`tests/showcase_display.rs`, whose `showcase_composition_scenarios` drives real
X pointer and keyboard input (via `xdotool`) to assert focus entry/return,
modal trapping, zero-event boundaries and the 360x640 200% Drawer.

### Dedicated secret-input binding (C-47)

The facade wrappers `Control::bind_extended`, `ExtendedView::update`,
`ExtendedView::user_events` and `ExtendedView::handle` are the migrated
application entry points (C-38). `PasswordBinding::bind(model, tokens,
accessibility, model_revision, submit_handler)` and
`PasswordBinding::update(...)` are separate from `ExtendedView`;
`PasswordBinding::handle()` returns the facade `ControlHandle`. `PasswordModel`
contains only `field_id`, `submit_action_id`, `name`, optional `help` and
`PasswordState::{Editable, Checking { text }, Error { reason }, ReadOnly
{ reason }, Disabled { reason }}`. It has no event stream, no secret field and
no readback API; the only output is the synchronous submit handler's
`PasswordSubmission { view_id, field_id, submit_action_id, model_revision,
secret }`. `SecretValue` is exclusive (not `Clone`/`Copy` or serializable), its
`Debug` output is redacted, and its storage is wiped on drop and on
clear/replace. Invalid models or revisions return
`PasswordErrorCode::InvalidArgument`; missing protected-input capability
returns `PasswordErrorCode::SecureInputUnavailable`. Inputs over 4096 UTF-8
bytes or containing NUL/line-break/control characters are rejected as whole
edits without leaking values; the widget disables peek, undo and
copy/cut/navigation shortcuts, exposes no accessible value/mask/length, and
closes the submitted revision until a higher revision reopens it.

## Frozen clause to test map

| Clause / TC | Tests (`crates/luwe-sdk-locale/src/tests/`, `crates/luwe-sdk-controls/`) |
| --- | --- |
| AC-54 / TC-tech-54 language chain, isolation, ownership, number/date fields | `context_format::resolves_language_chain_and_rejects_invalid_context_input`, `formats_numbers_with_explicit_locale_and_region`, `formats_region_specific_numbers_and_dates`, `maps_the_three_allowed_hour_cycles_at_midnight_and_noon`, `renders_shanghai_times_in_the_context_hour_cycle`, `renders_the_decimal_base_from_the_pinned_cldr_blob`, `keeps_contexts_isolated_and_thread_safe` |
| AC-57 / TC-tech-57 DST folds, offsets, host isolation | `context_format::formats_dates_and_times_across_dst_folds`, `data_versions::ignores_host_time_zone_and_current_directory` |
| AC-55 / TC-tech-55 catalog fallback, diagnostics, plural branches, MF2 subset, typed arguments | `catalogs::resolves_catalog_fallback_per_message`, `rejects_malformed_catalogs_at_load`, `validates_plural_branch_sets`, `validates_mf2_subset_and_schema_at_load`, `renders_typed_arguments_and_rejects_invalid_arguments` |
| AC-56 / TC-tech-56 dev/runtime layout, offline Cargo source, independent consumers, Arch baseline, signature checks, failure paths | `packaging/PKGBUILD` + `packaging/build-arch.sh` (`makepkg`/`repo-add`), `packaging/verify-packages.sh` (including `--self-test`), `packaging/verify-failure-paths.sh`, `packaging/check-platform.sh`, `examples/headless_consumer`, `examples/graphical_consumer`, CI `package` job on the declared Arch Linux `x86_64` baseline |
| AC-58 / TC-tech-58 revision monotonicity, events, disabled actions, GTK presentation, C-29 disabled reasons, C-31 dialog focus trap/restore | controls `src/tests.rs` (revision/event core), `tests/display.rs` (real GTK widgets under Xvfb with `LUWE_SDK_REQUIRE_DISPLAY=1`; a real transient modal `GtkWindow` for the confirmation, real X pointer/keyboard events via `xdotool` proving background taps and clicks are blocked, update focus retention, disabled option reason) |
| AC-59 / TC-tech-59 MF2 syntax/version and data compatibility | `catalogs::rejects_malformed_catalogs_at_load`, `data_versions::reports_library_and_installed_data_versions`, `data_versions::keeps_published_data_versions_immutable` |
| C-38 / AC-59 / TC-tech-59 UI runtime migration major, widget containment and queryable migration metadata | `crates/luwe-sdk/src/controls.rs` (facade wrappers expose only handles), `packaging/check-boundaries.py sdk-api` (public API has no `widget()` or backend names), `packaging/PKGBUILD` + `packaging/verify-packages.sh` (`ui_runtime_migration_major` and `[[ui_runtime_migration]]` rows are emitted and verified), `examples/graphical_consumer` (the installed consumer builds against `luwe-sdk` 1.0.0) |
| C-76 / AC-76 / TC-tech-76 backend-neutral public API, runtime boundaries and adapter conformance | `packaging/check-boundaries.py sdk-api` + `--self-test`, `crates/luwe-sdk/tests/headless.rs` (headless lifecycle, revision, event, resource, capability and protected-input semantics without GTK initialization), `crates/luwe-sdk/src/conformance.rs` (GTK and alternative adapters share one fixture and produce identical neutral events, accessible state, presentation, resource and locale evidence under `LUWE_SDK_REQUIRE_DISPLAY=1`), `examples/graphical_consumer --self-check` |
| AC-132 / TC-tech-132 scoped presentation propagation and Files decoration inputs | `crates/luwe-sdk/tests/headless.rs` (`presentation_fields_map_one_by_one_with_decorations`, `presentation_propagates_changes_without_crossing_overrides`, `presentation_stream_terminates_when_scope_closes`) |
| AC-55 / TC-tech-55 exact decimal plural operands | `context_format::selects_plural_categories_from_exact_decimal_operands` |
| AC-60 / TC-tech-60 immutable data versions, tamper detection, fixed root, rules differ | `data_versions::rejects_tampered_manifest_content_and_digest`, `data_versions::keeps_published_data_versions_immutable`, `data_versions::keeps_tzdb_versions_distinct_while_both_installed`, `data_versions::ignores_host_time_zone_and_current_directory` |
| AC-65 / TC-tech-65 extended validation, atomic revisions, source compatibility | controls `src/tests.rs` (`extended_bind_rejects_negative_revision_and_incomplete_models`, `extended_updates_reject_non_increasing_revisions_and_invalid_models_atomically`, `rejects_equal_or_decreasing_revision_and_keeps_state`, `rejects_negative_initial_revision_without_a_view`, `existing_models_wrap_old_events_and_keep_legacy_enums_exhaustive`), `tests/extended_display.rs` (`legacy_and_existing_scenario`) |
| AC-66 / TC-tech-66 Textarea byte boundaries, CRLF normalization, status staging, FieldStateModel | controls `src/tests.rs` (`textarea_normalizes_line_endings_and_enforces_utf8_byte_limit`, `extended_updates_reject_non_increasing_revisions_and_invalid_models_atomically`), `tests/extended_display.rs` (`textarea_scenario`) |
| AC-67 / TC-tech-67 Checkbox candidate and explicit apply | `tests/extended_display.rs` (`checkbox_scenario`); `src/tests.rs` (`emits_one_event_with_bound_revision_and_ignores_disabled_actions`) |
| AC-68 / TC-tech-68 Slider range, step, pointer and RTL | `src/tests.rs` (`slider_step_pointer_and_validation_rules`), `tests/extended_display.rs` (`slider_scenario`) |
| AC-69 / TC-tech-69 Collection selection, sorting, view switching, menu targets and counts | `src/tests.rs` (`collection_selection_focus_navigation_and_menu_rules`), `tests/extended_display.rs` (`collection_scenario`) |
| AC-70 / TC-tech-70 N2–N10 composition boundaries, focus return and zero events | `tests/extended_display.rs` (`combination_scenario`: N2 tabs, N3 breadcrumb, N4 menu/popover, N5 popover focus escape, N10 confirmation focus trap/restore); `tests/showcase_display.rs` (`showcase_composition_scenarios`: Shell N6–N9, Settings readback, Files wide/narrow N2–N5/N10/L2 and 360x640 200% Drawer) |
| AC-71 / TC-tech-71 dedicated password entry, capability errors, exclusive SecretValue and no secret readback | controls `src/password.rs` tests (`rejects_negative_revision_and_incomplete_models`, `test_capability_flag_forces_unavailability`, `capability_loss_discards_the_candidate_without_advancing_revision`, `secret_value_is_redacted_and_borrows_bytes`, `wiping_clears_the_whole_allocated_buffer`, `secret_input_boundaries_reject_whole_edits`, `rejection_blocks_submit_until_a_valid_change_or_clear`, `clearing_candidate_keeps_host_error_reason_and_submission_closes_revision`, `accepted_update_discards_the_candidate_and_invalid_update_preserves_it`, `descriptions_never_include_the_candidate_and_replacement_zeroes_the_tail`, `view_ids_are_never_reused`), `tests/extended_display.rs` (`password_scenario`) |
| AC-72 / TC-tech-72 switch state labels from explicit input, per-view isolation, locale independence, verbatim text, `None`/legacy fallback and unchanged status copy | controls `src/tests.rs` (`switch_state_label_uses_host_pair_or_defaults_to_english`, `switch_bind_and_update_validate_label_pairs_atomically`, `switch_label_updates_keep_state_and_clear_on_none_or_legacy_entry`, `switch_status_copy_is_independent_of_state_labels`), `tests/switch_labels_catalog.rs` (`renders_switch_labels_from_app_catalogs`: pinned CLDR/tzdb contexts and application-owned catalogs resolve the Chinese/English pairs, interleaved views stay isolated, missing Chinese message falls back to English source and requires the complete host pair, process-locale child reruns under `en_US`/`zh_CN`), `tests/switch_labels_display.rs` (`renders_switch_state_labels_from_host_input`: default-features consumer without localization or data package, direct labels, literal labels, legacy/`None` fallback, loading/confirmed copy, process-locale child) |
| AC-73 / TC-tech-73 confirmed values, atomic rejection, reusable revisions, label-only updates, focus and zero events | controls `tests/switch_labels_display.rs` (`renders_switch_state_labels_from_host_input`: revision 10–18 sequence driven by real `Space`, pre-readback assertions, accessible checked, knob end, focus and event count), `src/tests.rs` (`switch_bind_and_update_validate_label_pairs_atomically`, `switch_label_updates_keep_state_and_clear_on_none_or_legacy_entry`) |
| AC-74 / TC-tech-74 formal host checks the shared Switch through the C-50 entry | No developer unit test; `tests/switch_labels_display.rs` and `tests/switch_labels_catalog.rs` verify the SDK control contract only, and the installed Shell notification-center check remains the formal host acceptance evidence |
| AC-75 / TC-tech-75 optional symbolic icons for Button and NavigationGroup, mapping by item ID, missing asset fallback, atomic rejection/reuse and unchanged legacy semantics | controls `src/tests.rs` (`symbolic_icon_names_follow_the_grammar_and_byte_limit`, `button_icon_bindings_validate_and_replace_atomically`, `navigation_item_icons_bind_by_item_id_and_reject_whole_updates`, `legacy_button_and_navigation_structs_keep_their_original_fields`), `tests/icon_display.rs` (`renders_optional_symbolic_icons_without_changing_legacy_semantics`: real GTK 4 host under Xvfb with an installed `folder-symbolic`-inheriting test theme, registered `folder-symbolic`, absent and restored icon assets, 128-byte compliant names, invalid path/no-suffix/129-byte names, unknown and duplicate item IDs, icon/label/keyboard activation, disabled reason, current marker, RTL mirroring, actual accessible tree for icon/no-icon/fallback/disabled states, explicit icon removal, unread-event preservation, and narrow-host 48×48 row measurement) |

Localization integration is optional: `cargo check -p luwe-sdk-controls
--features localization` verifies the optional dependency and
`localized_text` helper; a consumer that does not enable it builds and uses the
controls without `luwe-sdk-locale`. `tests/switch_labels_catalog.rs` is the
integration consumer that uses `luwe-sdk-locale` as a dev-dependency with
generated pinned data staged at `/usr/share/luwe-sdk/data`;
`tests/switch_labels_display.rs` exercises the default-features plain consumer
without the localization crate or data package.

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
