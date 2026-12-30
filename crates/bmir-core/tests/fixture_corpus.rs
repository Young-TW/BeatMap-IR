//! Repository fixture acceptance tests. The corpus is independent of this
//! implementation and intentionally spans valid, schema-only, and semantic
//! failures.

use bmir_core::*;
use std::fs;
use std::path::{Path, PathBuf};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/core")
}

fn bmir_files(directory: &Path) -> Vec<PathBuf> {
    fn visit(directory: &Path, paths: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = fs::read_dir(directory)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()))
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                visit(&path, paths);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "bmir")
            {
                paths.push(path);
            }
        }
    }
    let mut paths = Vec::new();
    visit(directory, &mut paths);
    assert_ne!(
        paths,
        [] as [PathBuf; 0],
        "missing corpus at {}",
        directory.display()
    );
    paths
}

fn stem(path: &Path) -> &str {
    path.file_stem().unwrap().to_str().unwrap()
}

#[test]
fn every_valid_fixture_parses_validates_and_has_deterministic_canonical_bytes() {
    for path in bmir_files(&corpus().join("valid")) {
        let text = fs::read_to_string(&path).unwrap();
        let chart = read_str(&text).unwrap_or_else(|error| {
            panic!("valid fixture {} failed to decode: {error}", path.display())
        });
        let report = chart.validate();
        assert!(
            !report.has_errors(),
            "valid fixture {} failed validation: {:#?}",
            path.display(),
            report.diagnostics
        );
        let before = chart.clone();
        let canonical = to_string_canonical(&chart).unwrap_or_else(|error| {
            panic!("valid fixture {} failed to encode: {error}", path.display())
        });
        let repeated = to_string_canonical(&chart).unwrap();
        assert_eq!(chart, before, "writer mutated {}", path.display());
        assert_eq!(
            canonical,
            repeated,
            "nondeterministic writer for {}",
            path.display()
        );
        assert!(canonical.ends_with('\n'));
        assert!(!canonical.starts_with('\u{feff}'));

        let decoded = read_str(&canonical).unwrap();
        assert!(!decoded.validate().has_errors());
        let reparsed_canonical = to_string_canonical(&decoded).unwrap();
        assert_eq!(
            canonical,
            reparsed_canonical,
            "non-idempotent {}",
            path.display()
        );
        assert_eq!(
            decoded,
            read_str(&to_string_pretty(&chart).unwrap()).unwrap()
        );
    }
}

#[test]
fn coincident_mine_fixture_warns_without_becoming_an_error() {
    let path = corpus().join("valid/coincident-mine.bmir");
    let chart = read_str(&fs::read_to_string(path).unwrap()).unwrap();
    let report = chart.validate();
    assert!(!report.has_errors());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == codes::W_BMIR_MINE_PLAYABLE)
    );
}

#[test]
fn boundary_extension_numbers_keep_their_exact_raw_tokens() {
    let path = corpus().join("valid/boundaries.bmir");
    let original = fs::read_to_string(path).unwrap();
    let chart = read_str(&original).unwrap();
    let encoded = to_string_canonical(&chart).unwrap();
    for token in [
        "14411518807585587212345678901234567890e-999",
        "-0",
        "1.2300e-004",
    ] {
        assert!(encoded.contains(token), "lost raw extension token {token}");
    }
    let key = ExtensionKey::new("fixture:precision").unwrap();
    let Some(ExtensionValue::Object(precision)) = chart.extensions.get(&key) else {
        panic!("missing extension object")
    };
    assert_eq!(
        precision["negative_zero"]
            .as_number_token()
            .unwrap()
            .as_str(),
        "-0"
    );
    assert_eq!(
        precision["decimal_token"]
            .as_number_token()
            .unwrap()
            .as_str(),
        "1.2300e-004"
    );
    assert_eq!(
        precision["huge"].as_number_token().unwrap().as_str(),
        "14411518807585587212345678901234567890e-999"
    );
}

#[test]
fn every_semantic_invalid_fixture_is_rejected_by_codec_or_validation() {
    for path in bmir_files(&corpus().join("invalid/semantic")) {
        let text = fs::read_to_string(&path).unwrap();
        match read_str(&text) {
            Err(error) => {
                // A nonreduced Rational is intentionally legal to the JSON
                // Schema's lexical rule; rejecting it in the canonical-value
                // deserializer is also a valid core implementation boundary.
                assert_eq!(
                    stem(&path),
                    "nonreduced-rational",
                    "unexpected codec failure in {}: {error}",
                    path.display()
                );
                assert_eq!(error.kind, ReadErrorKind::Numeric);
            }
            Ok(chart) => {
                let report = chart.validate();
                assert!(
                    report.has_errors(),
                    "semantic-invalid fixture passed: {}",
                    path.display()
                );
                let expected = match stem(&path) {
                    "lane-equals-key-count" => codes::E_BMIR_LANE_RANGE,
                    "duplicate-object-id" => codes::E_BMIR_DUP_ID,
                    "hold-end-not-after-start" => codes::E_BMIR_HOLD_DURATION,
                    "same-lane-simultaneous-heads" | "overlapping-hold" => {
                        codes::E_BMIR_OBJECT_OVERLAP
                    }
                    "duplicate-timing-time" => codes::E_BMIR_TIMING_DUPLICATE,
                    "timing-does-not-cover-events" => codes::E_BMIR_FIRST_TIMING,
                    "duplicate-scroll-time" => codes::E_BMIR_SCROLL_DUPLICATE,
                    "feature-unknown-object" => codes::E_BMIR_FEATURE,
                    other => panic!("unclassified semantic fixture {other}"),
                };
                assert!(
                    report
                        .diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.code == expected),
                    "wrong diagnostics for {}: {:#?}",
                    path.display(),
                    report.diagnostics
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum SchemaFixtureOutcome {
    CodecError,
    SemanticError,
}

#[test]
fn schema_invalid_fixtures_have_explicitly_reviewed_core_classifications() {
    use SchemaFixtureOutcome::{CodecError, SemanticError};
    let classifications = [
        ("format-version", CodecError),
        ("missing-and-unknown-core-fields", CodecError),
        ("native-numeric-types", CodecError),
        ("out-of-range-object-id", CodecError),
        ("out-of-range-time", CodecError),
        ("noncanonical-number-strings", CodecError),
        ("rational-syntax", CodecError),
        ("rational-overflow", CodecError),
        ("nonpositive-rational", CodecError),
        ("integer-ranges", CodecError),
        ("unknown-kind", CodecError),
        ("kind-additional-field", CodecError),
        ("missing-object-extension-map", CodecError),
        ("metadata-control", SemanticError),
        ("tag-whitespace", SemanticError),
        ("duplicate-tags", CodecError),
        ("asset-paths", SemanticError),
        ("asset-sha256", SemanticError),
        ("extension-keys", SemanticError),
        ("timing-empty", SemanticError),
        ("scroll-fields", CodecError),
        ("features-in-v1-0", CodecError),
        ("unknown-feature-member", CodecError),
    ];
    let files = bmir_files(&corpus().join("invalid/schema"));
    assert_eq!(
        files.len(),
        classifications.len(),
        "new schema fixture needs review"
    );
    for path in files {
        let expected = classifications
            .iter()
            .find_map(|(name, outcome)| (stem(&path) == *name).then_some(*outcome))
            .unwrap_or_else(|| panic!("unclassified schema fixture {}", path.display()));
        let text = fs::read_to_string(&path).unwrap();
        match (expected, read_str(&text)) {
            (CodecError, Err(_)) => {}
            (CodecError, Ok(chart)) => panic!(
                "expected codec rejection for {}, got chart with validation {:#?}",
                path.display(),
                chart.validate().diagnostics
            ),
            (SemanticError, Ok(chart)) => {
                assert!(
                    chart.validate().has_errors(),
                    "schema/semantic invalid passed {}",
                    path.display()
                );
            }
            (SemanticError, Err(error)) => panic!(
                "expected semantic rejection for {}, got codec {error}",
                path.display()
            ),
        }
    }
}
