# BMIR v1 JSON Schema

`bmir-v1.schema.json` is a JSON Schema Draft 2020-12 description of the
**BMIR v1.0 and v1.1 core JSON shape**. Its normative source is
[`docs/bmir-v1.md`](../docs/bmir-v1.md). It is intended for external frontends,
fixture checks, and CI; passing it is necessary but not sufficient for a valid
BMIR chart.

## Structurally covered rules

- `format` is exactly `"bmir"` and `version` is `"1.0"` or `"1.1"`. The optional
  `features` object and `mine_hold` objects are accepted only with `"1.1"`.
- Required fields are checked and every named core object uses
  `additionalProperties: false`. This includes each alternative of `kind`, so a
  tap cannot acquire a hold's `end_us` (or any unknown core field).
- Required, non-nullable maps such as chart/object `extensions` must be present,
  including when empty. Optional chart `scroll`, optional Unicode metadata,
  media assets, `preview_time_us`, and `sha256` may be omitted or may be `null`
  as appropriate.
- `Time` and `ObjectId` are decimal **strings**, with exact signed-i64 and u64
  bounds. The patterns reject signs other than a necessary minus, leading
  zeroes, `-0`, decimal points, exponents, whitespace, and unit suffixes.
- Rational patterns enforce canonical decimal component spelling, exact signed
  i128 numerator and positive-i128 denominator bounds, and the special `0/1`
  zero spelling where zero is allowed. Every rational-valued core field in v1
  uses `PositiveRational`, which rejects zero and negative values. The general
  `Rational` and `NonNegativeRational` definitions are also supplied for
  frontend reuse.
- `key_count`, `lane`, and `meter` are JSON integers with their independent u32,
  u32, and nonzero-u16 ranges. `timing` has at least one item.
- The object `kind` tag is a closed `tap` / `hold` / `mine` / `mine_hold` union.
- Metadata Cc control characters, empty/whitespace-containing tags, and
  duplicate tag values are rejected. Unicode text is not normalized.
- Asset references reject empty or absolute paths, controls, backslashes, empty
  segments, `.` and `..` segments, and drive/UNC-style prefixes. SHA-256 is
  exactly 64 lowercase hexadecimal characters.
- Scroll maps contain only their specified fields and positive rational values.
- Extension-map keys match exactly
  `[A-Za-z0-9._-]+:[A-Za-z0-9._-]+`. Extension values deliberately accept every
  JSON type.

The integer/rational regular expressions are deliberately explicit rather than
dependent on a host CPU integer type. They use ordinary Draft 2020-12 regex
features, without implementation-specific `$data`, lookbehind, or numeric
extensions.

Run `python3 schema/check.py` (needs the `jsonschema` package) to check every
fixture against the schema; CI does the same.

## Rules that still require codec or core semantic validation

JSON Schema operates on an already parsed data model and cannot express the
whole chart contract. A conforming BMIR reader and `Chart::validate` equivalent
must additionally enforce all of the following.

### Raw JSON and extension preservation

1. Reject duplicate object keys, including keys inside nested extension values.
   In particular, `propertyNames` cannot detect two identical keys that a JSON
   parser has already collapsed.
2. Reject invalid UTF-8, trailing second JSON values, and invalid raw JSON
   number tokens. Canonical writers must not emit a BOM and end output with LF;
   those byte-level writer rules likewise sit outside instance schema checks.
3. Preserve extension number tokens exactly, with arbitrary precision and
   exponent text; do not route them through `f64`. Preserve extension array
   order and all values recursively. Extension values are not core semantics
   merely because the schema accepts them.
4. JSON Schema's `integer` assertion is mathematical: after parsing, some
   implementations treat `1`, `1.0`, and `1e0` identically. The BMIR codec must
   enforce the core JSON-integer token grammar where required rather than
   relying on that assertion to preserve number-token distinctions.

### Canonical rational values

5. Check `gcd(numerator, denominator) == 1` after parsing. For example,
   `1000000/2` matches the numeric string shape but is not a canonical BMIR
   Rational. Keep the denominator positive and zero exactly `0/1` as further
   enforced by the lexical definitions.
6. Evaluate later rational arithmetic with arbitrary-precision intermediates
   or complete cross-cancellation. Whether an arithmetic result overflows is
   determined by its final reduced numerator/denominator, not intermediate
   products.

### Chart relationships and temporal rules

7. Enforce `lane < key_count`; independent maximum constraints cannot relate
   two instance values in standard JSON Schema.
8. Require every `ObjectId` to be unique and every hold to satisfy
   `end_us > start_us`.
9. On each lane, reject equal playable heads and a hold whose tail extends past
   the next playable head. Sorting a mental validation view is fine; input array
   order itself is not a validity rule. A coincident mine and playable object
   produces at least a core warning, not this interval rule's automatic error.
10. Require unique timing `at_us` values and unique scroll `at_us` values. The
    earliest timing point must cover every object head, every hold end, and
    every explicit scroll point. Timing points that only change meter remain
    significant and cannot merely be deduplicated away.
11. Validate the full timing/scroll definitions from the core specification;
    neither array sorting nor target quantization is a substitute for this
    validation.

### Assets, canonical output, and targets

12. Check actual asset existence/checksums and path-traversal-safe copying at
    the packaging boundary. The schema checks lexical paths only. Target output
    names, collisions, reserved device names, and symlink policy are separate
    target/CLI rules.
13. Canonical writers sort objects by `(start_us, lane, id)`, controls by time,
    maps/sets deterministically, and tags by their specified ordering. Readers
    must not reject a chart merely because these arrays are not pre-sorted.
14. Target capabilities are not core constraints. Empty charts, mines, large
    key counts, meters other than 3/4, negative times, and explicit scroll can
    be legal core data while being rejected by a particular target. Millisecond
    rounding, float lowering, post-quantization collisions, range limits,
    `DropMines`, and `DropScroll` all belong to target validation in
    `target-lowering.md`.

A useful local smoke test with a Draft 2020-12 validator is to accept every
`.bmir` under `fixtures/core/valid/`, reject those under
`fixtures/core/invalid/schema/`, and **accept** those under
`fixtures/core/invalid/semantic/` at the schema layer. The semantic fixture
README explains the subsequent required rejection.

### Optional v1.1 features

Semantic validation also checks references between members of `features`:
objects, samples, editor layers, and scroll groups must exist; stage sizes must
add up to `key_count`; intervals of one kind must not overlap; barline entries
need a timing point at the same time; `tag_text` must contain exactly the words
in `tags`; and `features.scroll` excludes the top-level `scroll`.
