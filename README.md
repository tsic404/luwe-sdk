# luwe-sdk

`luwe-sdk` is the application development kit for LUWE: shared visual language
and controls, plus localization and regional formatting for numbers, dates, and
times. The controls and the formatting library can be used separately.

## Where it sits

- Linked by LUWE applications for common controls, high-contrast and
  reduced-motion behavior, and keyboard operation.
- Used by headless tools that only need localization and formatting, without a
  graphical connection.
- Has no desktop entry of its own: there is no SDK application, only a library
  that consumers link.

## Design intent

- Let a consumer format a date, number, or plural using explicit language,
  region, and time-zone context, without reading mutable global settings.
- Format with a versioned region and time data set, and follow an explicit
  fallback or report invalid input when data is missing rather than silently
  using the host's settings.
- Keep controls identifiable under high contrast, reduced animation, and
  keyboard-only operation.
- Route cross-source transient feedback through the shell's trusted top-level
  toast path instead of drawing a trusted surface inside an ordinary
  application.

## What it will not do

- Run a resident theme or translation service, or authorize devices.
- Write formatting context into process-wide or system-wide settings.
- Turn an application toast request into a global always-on-top or trusted
  presentation.

## Status

**Design only.** This repository contains no code, no build, no package, and no
release, so there is nothing to install or call yet. The authoritative behavior
is the design in the project design repository (`tsic/lume-design`, private;
ask a maintainer for access), under `luwe-sdk/`:

- `01-scope.md` — position, goals, scope, and forbidden behavior.
- `design/contracts.md` and `design/modules.md` — external contracts and module
  responsibilities.
- `usage/scenarios.md` and `usage/prototype.md` — consumer scenarios for a
  desktop application and a headless tool.
- `verification/criteria.md` and `verification/uat.md` — acceptance criteria and
  consumer acceptance steps.

## Contributing

There is no contribution guide, test suite, release process, or security
policy published yet; open an issue here for now. No license has been declared.
