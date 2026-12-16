# Message catalog format

Catalogs use the fixed ICU MessageFormat 2.0 syntax version (`MF2 2.0`, from
UTS #35 Part 9 / CLDR 49) within the restricted subset of the LUWE SDK
contracts C-33 and C-35. The syntax version is independent of the CLDR data
version pinned by `CatalogBundle::load`.

## Document container

A single-language catalog document is plain UTF-8 text:

```text
luwe-sdk-catalog 1
syntax MF2 2.0
language en

message report.items
param count Int64
param when Instant
pattern+
.match {$count :number select=plural}
one {{One item at {$when}}}
other {{Many items at {$when}}}
* {{Many items at {$when}}}
end

message greeting
param name Text
pattern Hello, {$name}
```

Rules:

- The first non-comment line must be `luwe-sdk-catalog 1`.
- `syntax` must be present and exactly `MF2 2.0`. MF1, a missing declaration
  and any other version are rejected with `CatalogInvalid`.
- `language` must be a canonical BCP 47 tag supported by the pinned CLDR
  data version. `catalogs_by_language` keys must use the same canonical tag as
  the document's `language`.
- `message <id>` starts an entry. `param <name> <type>` declares parameters
  before the pattern; allowed types are `Text`, `Int64`, `Decimal`, `Boolean`
  and `Instant`. Duplicate parameter names are rejected.
- `pattern <text>` carries a single-line pattern. `pattern+` starts a block
  terminated by a line containing exactly `end`.
- Message IDs are stable, non-empty identifiers without whitespace.

## Allowed MF2 2.0 subset

A pattern is either plain text with simple placeholders, or a single-selector
cardinal plural matcher:

- Plain text and literal characters.
- Simple placeholders `{$name}` for `Text`, `Boolean` and `Instant` parameters.
  No function, option or formatting annotation is allowed.
- `.match {$param :number}` or `.match {$param :number select=plural}` with one
  selector referencing an `Int64` or `Decimal` parameter.
- Variant keys are cardinal category names plus the mandatory `*` catch-all.
  Variants are written as `key {{pattern}}`.

Rejected at `load` with `CatalogInvalid` (never deferred to `translate`):

- Any MF2 function or option on a placeholder, including `:datetime`,
  `:string`, `:integer`, `:currency`, `:percent`, `:unit`, `:offset`.
- `select=ordinal`, `select=exact`, or any selector option other than
  `select=plural`.
- `Int64`/`Decimal` used as output text instead of a plural selector.
- Missing or duplicate variant keys, including a missing or duplicate `*`
  catch-all.
- Syntax errors, undeclared variables, duplicate parameter names, or schema
  differences between a translation and its source entry.

The `*` catch-all is required by MF2 2.0 and is not a CLDR cardinal category.
For each language, the branch keys other than `*` must equal that language's
complete cardinal category set for the pinned CLDR version. A missing or extra
category is reported as `PluralBranchMissing` only after syntax, subset,
selectors, catch-all and schema validation pass.

## Load diagnostics and source rules

`CatalogBundle::load` returns `Err` for fatal problems:

- `DataVersionUnavailable` when the requested CLDR version is missing,
  incomplete, tampered or fails digest verification.
- `InvalidLanguageTag` / `UnsupportedLanguage` for an invalid or unsupported
  source language.
- `CatalogInvalid` when the source document header/syntax version is invalid
  or the source catalog is absent/unparseable.
- `DuplicateMessageId` when the source catalog repeats a message ID.

Otherwise it returns `Ok(CatalogLoadResult { bundle, diagnostics })`:

- An invalid source entry produces `(source, id, code)` and removes that source
  ID and its schema.
- An invalid translation document produces `(language, None, CatalogInvalid)`
  and disables that language; other languages and IDs still work.
- A translation duplicate ID produces `(language, id, DuplicateMessageId)` and
  disables only that language's ID.
- Translation entry syntax/subset/plural/schema errors produce diagnostics for
  that language and ID; translation then falls back per message to the context
  language chain and finally the source language.
- Diagnostics never contain argument values, user input or full translations.

## Typed argument rendering

`CatalogBundle::translate` requires exactly the declared parameter names and
matching types; missing, extra, duplicate or mistyped arguments return
`InvalidArgument` without partial output.

- `Text` is inserted verbatim and is never parsed as MF2.
- `Boolean` renders as lowercase `true` or `false`.
- `Instant` is formatted with the context language, region, timezone and hour
  cycle using `date_style=medium` and `time_style=short`. A repeated wall time
  caused by a DST fall-back still appends the numeric UTC offset.
- `Int64` and `Decimal` are used only for cardinal plural selection. To show a
  formatted number in a message, call `format_number` and pass the result as a
  `Text` argument.

`Decimal` values are finite exact decimals with at most 34 significant digits
and scientific exponents from -6143 to +6144; binary floating point is not
used. `Instant` values are RFC 3339 timestamps with a mandatory offset, years
0001-9999, seconds 00-59 and up to nine fractional digits.
