# BMIR fixture corpus

These files are hand-authored data derived from `docs/bmir-v1.md` and
`docs/target-lowering.md`. No emitter or other implementation was used to
create them. `.bmir` files contain UTF-8 JSON; the extension is part of the
BMIR container convention.

## Core-valid inputs

Files in `core/valid/` should pass the JSON Schema. Except for the explicitly
noted warning, they are also valid core charts after semantic validation.

| File | Purpose |
| --- | --- |
| `complete.bmir` | Verbatim chart data from the complete specification example: 4K, 120→150 BPM, tap/hold/mine, explicit scroll, and 30 s preview. |
| `minimal.bmir` | Empty one-key chart with one timing point and omitted optional fields. Empty charts are legal core IR even though the initial playable targets reject them. |
| `boundaries.bmir` | Exercises both i64 endpoints, u64 maximum ID, u32 key/lane maxima (with `lane == key_count - 1`), nonzero-u16 maximum meter, reduced i128 rational endpoints, Unicode metadata, a nested asset path, and extension JSON numbers that must not pass through `f64`. Negative core times and the extreme key count are deliberately not target profiles. |
| `unsorted.bmir` | Valid noncanonical input order for objects, timing, scroll points, tags, and extension keys. A reader accepts this; a canonical writer emits sorted copies. |
| `features.bmir` | v1.1 chart which uses every optional feature once: scratch lane, `mine_hold`, sounds, signed and grouped scroll, kiai, breaks, bookmarks, and layers. |
| `coincident-mine.bmir` | Valid core objects that must produce at least the core coincident mine/playable warning. It is not an invalid-object fixture. |

`boundaries.bmir` is also the extension-number-focused valid fixture. Its
`fixture:precision` value contains an arbitrary-precision significand/exponent,
the raw number token `-0`, and `1.2300e-004`, plus a nested heterogeneous array.
A codec test should assert preservation of those original number tokens rather
than converting them through `f64`; no duplicate extension-number fixture is
needed.

## Schema-invalid inputs

Every file in `core/invalid/schema/` must fail
`schema/bmir-v1.schema.json`. Some files contain several related violations so
that a collecting validator can check multiple locations.

| File | Structural violations represented |
| --- | --- |
| `format-version.bmir` | Wrong format identifier and unsupported version. |
| `missing-and-unknown-core-fields.bmir` | Missing required root extension map; unknown root fields, including a derived note count. |
| `native-numeric-types.bmir` | JSON numbers used for Time, ObjectId, Rational, and preview instead of required strings. |
| `out-of-range-object-id.bmir` | `u64::MAX + 1` in an otherwise canonical decimal string. |
| `out-of-range-time.bmir` | `i64::MAX + 1` in a Time string. |
| `noncanonical-number-strings.bmir` | Leading zeroes, explicit plus, negative zero, and leading zeroes in a rational component. |
| `rational-syntax.bmir` | Exponent, decimal-point, and whitespace-containing Rational strings. |
| `rational-overflow.bmir` | Positive-i128 numerator overflow by one. |
| `nonpositive-rational.bmir` | Zero/negative values and a nonpositive denominator in fields requiring positive rationals. |
| `integer-ranges.bmir` | u32 key/lane overflow and zero meter. |
| `unknown-kind.bmir` | Unrecognized object tag. |
| `kind-additional-field.bmir` | Hold-only `end_us` smuggled into a tap. |
| `missing-object-extension-map.bmir` | Required per-object extension map omitted. |
| `metadata-control.bmir` | LF and NUL in metadata, including an optional Unicode field. |
| `tag-whitespace.bmir` | ASCII whitespace, Unicode NBSP, and an empty tag. |
| `duplicate-tags.bmir` | Tags represented as an array with duplicate values instead of a set. |
| `asset-paths.bmir` | Parent traversal and a Windows drive-prefixed path. |
| `asset-sha256.bmir` | Uppercase hexadecimal in a checksum. |
| `extension-keys.bmir` | Missing namespace/name separators or components and whitespace in extension keys at both map levels. |
| `timing-empty.bmir` | Empty required timing-point array. |
| `features-in-v1-0.bmir` | v1.1 `features` and `mine_hold` in a document which claims version 1.0. |
| `unknown-feature-member.bmir` | Unknown member inside `features.layout`. |
| `scroll-fields.bmir` | Nonpositive multipliers and unknown interpolation/curve fields. |

Duplicate JSON object keys need a raw-codec fixture harness rather than an
ordinary parsed JSON Schema input and therefore are not imitated here.

## Schema-valid but core-invalid inputs

Every file in `core/invalid/semantic/` should **pass JSON Schema** and then fail
core semantic validation. Marking these files as expected schema failures would
hide precisely the limits that a real `Chart::validate` must implement.

| File | Required semantic error |
| --- | --- |
| `nonreduced-rational.bmir` | `1000000/2` has legal positive i128 components but is not reduced. |
| `lane-equals-key-count.bmir` | Lane IDs are zero-based, so lane 1 is outside a one-key chart. |
| `duplicate-object-id.bmir` | Object IDs must be unique even for an otherwise legal two-lane chord. |
| `hold-end-not-after-start.bmir` | A hold must have strictly positive duration. |
| `same-lane-simultaneous-heads.bmir` | Two playable heads on one lane cannot have the same start. |
| `overlapping-hold.bmir` | A hold tail cannot extend beyond the next playable head on that lane. Unsorted input does not excuse the overlap. |
| `duplicate-timing-time.bmir` | Timing timestamps are unique even when the two states are identical. |
| `timing-does-not-cover-events.bmir` | The earliest timing point must cover both the early object and explicit scroll point. |
| `feature-unknown-object.bmir` | A sound entry refers to an object which does not exist. |
| `duplicate-scroll-time.bmir` | Scroll timestamps are unique even when multipliers match. |

## Expected target documents

`expected/` contains small reviewed references for **only** the stated lowering
conditions; fixture filenames are labels, not prescribed emitter output paths.
Target parsing and post-lowering validation remain necessary.

### `expected/complete-no-mine.osu`

Source: `core/valid/complete.bmir`, emitted as `osu-mania-v14` with default OD/HP
of 5.0 and explicit `DropMines`. The report must contain a mine-drop warning and
ObjectId `3`; the loss must not happen silently. Scroll is retained, so
`DropScroll` is not enabled or needed.

- `30_000_000 µs` becomes preview `30000 ms`.
- Lane centers in 4K are x=64 and x=192. The hold tail `1_000_000 µs` becomes
  `1000 ms`.
- Uninherited beat lengths are `500 ms` and `400 ms` at `0 ms` and `60000 ms`.
- At t=0, `SV = m·Lcur/Lref = 1·500000/500000 = 1`, hence inherited beat length
  `-100`.
- At t=60 s, the timing and scroll points coincide and are merged:
  `SV = (3/2)·400000/500000 = 6/5`, hence inherited beat length
  `-100/(6/5) = -250/3`, written as `-83.33333333333333`.
- Each timestamp writes its uninherited point before its inherited point. No
  reduction of the redundant-looking initial SV is allowed.

Without the explicit mine-loss option this source chart must fail osu!mania
lowering; this golden is not permission to omit mines by default.

### OverKey compatibility corpus (`fb73e7e`)

The inputs under `core/valid/overkey/` and outputs under `expected/overkey/`
form a self-contained success corpus for the pinned OverKey revision. The
playable key-count set is exactly **`{4, 7}`**. This is not a continuous 4–7
range: 5K and 6K charts are rejected by the current profile even if the low
level `.osu` parser can calculate their columns, so there are deliberately no
5K/6K success inputs or goldens. Every success input here has no Mine and has
`scroll: null`; no loss policy is enabled. Each covers every lane of its key
mode, includes chords, and contains a hold. Their expected `.osu` documents
therefore have one uninherited timing point and no inherited scroll points.

All three expected files use the same deterministic v14 layout as
`complete-no-mine.osu`, with default OD/HP 5.0. Numerically, their object x
arrays and parser-visible timing expectations are:

| BMIR / paired expected `.osu` | Hit-object x values in file order | OverKey note expectations |
| --- | --- | --- |
| `4k_roundtrip` | `[64, 192, 320, 448]` | Starts `[0, 0, 1000, 1000]` ms. The x=320 hold has `endTime == 2000`; every other note is a tap with `endTime == -1`. `loadBeatmapInfo().lengthMs == 1000`, not 2000. |
| `7k_roundtrip` | `[36, 109, 182, 256, 329, 402, 475]` | Starts `[500, 500, 500, 1000, 1000, 1000, 1000]` ms. The x=256 hold has `endTime == 1800`; all six taps have `endTime == -1`. The info length is 1000, not 1800. |
| `metadata_audio` | `[64, 192, 320, 448]` | Starts `[0, 0, 500, 500]` ms. The x=320 hold has `endTime == 1500`; all three taps use `-1`. The info length is 500, not 1500. |

The head-only `BeatmapInfo.lengthMs` behavior is intentional in these
compatibility expectations: current `loadBeatmapInfo` reads only each `.osu`
line's third field, while full `loadBeatmap` retains the hold tail. Tests must
not "fix" the expected info length to the full chart duration.

The roundtrip inputs have no specified preview, hence `PreviewTime: -1` in the
`.osu` text. `metadata_audio` specifies `4250000 µs`, yielding preview `4250`
ms. Its other compatibility checks are:

- `music/mix/song.ogg` becomes target/copy-plan basename `song.ogg`; neither
  `AudioFilename` nor OverKey's returned audio path contains the source
  directories.
- `images/bg/cover.jpg` becomes `cover.jpg` in the standard quoted `[Events]`
  background row and in `BeatmapInfo.backgroundFilename`. The two source→target
  asset mappings retain their distinct full BMIR source paths in the emission
  copy plan; only target filenames are flattened.
- The file deliberately distinguishes ordinary metadata from Unicode metadata:
  `Title:Display Title` versus `TitleUnicode:表示タイトル`, and
  `Artist:ASCII Artist` versus `ArtistUnicode:藝術家`. Current OverKey
  `loadBeatmapInfo` reads the ordinary `Title` and `Artist`, not the
  `*Unicode` alternatives; expected info values are exactly `Display Title`
  and `ASCII Artist` even though both Unicode fields remain in the emitted
  `.osu` for compatible tools.

#### Raw OverKey parser reference

`overkey-reference/7k_taps_and_hold.osu` mirrors the `.osu` generated by
`testMapParsing()` in `../OverKey/tests/test_core.cpp` at the pinned revision.
It is a parser reference, not an emitter golden, so it intentionally retains
that test's smaller metadata/difficulty shape and has no TimingPoints section.
It contains exactly two taps plus one hold:

- notes `(column, startTime, endTime)` are `(0, 1000, -1)`,
  `(6, 1200, -1)`, and `(3, 1400, 1800)`;
- key count 7, mode 3, and supported header status;
- note count 3, head-only info length 1400 (rather than hold tail 1800),
  preview 1500, and main audio filename `audio.mp3`;
- ordinary info metadata `Title = T`, `Artist = A`, and `Version = V`.

### `expected/complete.qua`

Source: the same complete chart, emitted losslessly as `quaver-v1`. `Mode` is
`Keys4`, lanes become 1-based, `QuaVersion` is 1 because a Mine is present, and
`HasScratchKey` is false. The preview and hit-object times are integer
milliseconds. Meter 4 becomes `Signature: Quadruple`, with `Hidden: false`.

The output uses denormalized SV (`BPMDoesNotAffectScrollVelocity: false`). The
Q values are `1` at 0 ms and `6/5 = 1.2` at 60000 ms, using the same exact
rational formulas above. The timing/scroll event union retains both entries,
including the initial Q. The tap, hold, and mine are all present in lanes 1, 2,
and 4 respectively. A compliant emitter must additionally run the specified
Quaver runtime-normalization guard on a clone without replacing this
denormalized output.

### Why there is no OverKey success golden for this chart

The complete source has both a Mine and an explicit ScrollMap. `overkey-osu-v1`
rejects it by default; `DropMines` alone is insufficient because any present
ScrollMap also requires explicit `DropScroll`. The osu! golden above retains
scroll and therefore must not be reused as an OverKey expected output.
