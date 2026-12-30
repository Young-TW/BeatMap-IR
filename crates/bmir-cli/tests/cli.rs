use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};
use tempfile::TempDir;

fn run(arguments: &[&str], stdin_bytes: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bmir"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn bmir");
    // A command can reject its arguments before consuming piped stdin, notably
    // `compile -`. Its asserted exit status distinguishes that expected early
    // close from an unexpected command result.
    match child.stdin.take().unwrap().write_all(stdin_bytes) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
        Err(error) => panic!("write bmir stdin: {error}"),
    }
    child.wait_with_output().expect("wait for bmir")
}

fn run_ok(arguments: &[&str]) -> Output {
    let output = run(arguments, b"");
    assert!(
        output.status.success(),
        "bmir {arguments:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[allow(clippy::needless_pass_by_value)] // Own each generated JSON object fixture.
fn object(id: u64, lane: u32, kind: Value) -> Value {
    json!({
        "id": id.to_string(),
        "lane": lane,
        "kind": kind,
        "extensions": {}
    })
}

fn tap(id: u64, lane: u32, at_us: i64) -> Value {
    object(
        id,
        lane,
        json!({ "type": "tap", "at_us": at_us.to_string() }),
    )
}

fn hold(id: u64, lane: u32, start_us: i64, end_us: i64) -> Value {
    object(
        id,
        lane,
        json!({
            "type": "hold",
            "start_us": start_us.to_string(),
            "end_us": end_us.to_string()
        }),
    )
}

fn mine(id: u64, lane: u32, at_us: i64) -> Value {
    object(
        id,
        lane,
        json!({ "type": "mine", "at_us": at_us.to_string() }),
    )
}

#[allow(clippy::needless_pass_by_value)] // Own the generated JSON object vector fixture.
fn chart(objects: Value) -> Value {
    json!({
        "format": "bmir",
        "version": "1.0",
        "metadata": {
            "title": "Title",
            "title_unicode": null,
            "artist": "Artist",
            "artist_unicode": null,
            "creator": "Creator",
            "difficulty": "Hard",
            "source": "",
            "tags": ["command-test"]
        },
        "key_count": 4,
        "media": {
            "audio": null,
            "background": null,
            "preview_time_us": "0"
        },
        "timing": [{
            "at_us": "0",
            "beat_length_us": "500000/1",
            "meter": 4
        }],
        "scroll": null,
        "objects": objects,
        "extensions": {}
    })
}

fn write_chart(parent: &Path, name: &str, value: &Value) -> PathBuf {
    let path = parent.join(name);
    fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    path
}

fn assert_no_staging(parent: &Path) {
    let residue = fs::read_dir(parent)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".bmir-staging-"))
        .collect::<Vec<_>>();
    assert_eq!(residue, Vec::<String>::new());
}

fn compile_arguments(chart: &Path, target: &str, destination: &Path) -> Vec<String> {
    vec![
        "compile".to_owned(),
        chart.to_string_lossy().into_owned(),
        "--target".to_owned(),
        target.to_owned(),
        "-o".to_owned(),
        destination.to_string_lossy().into_owned(),
        "--json".to_owned(),
    ]
}

fn compile_ok(chart: &Path, target: &str, destination: &Path) -> (Output, Value) {
    let arguments = compile_arguments(chart, target, destination);
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    let output = run_ok(&arguments);
    let json: Value = serde_json::from_slice(&output.stdout).expect("compile JSON");
    assert_eq!(json["ok"], true);
    assert_eq!(json["target"], target);
    assert!(destination.is_dir());
    (output, json)
}

#[test]
fn validate_and_inspect_accept_stdin_and_separate_diagnostics() {
    let value = chart(json!([
        tap(1, 0, 0),
        hold(2, 1, 1_000_000, 2_500_000),
        mine(3, 3, 1_000_000),
        tap(4, 3, 1_000_000)
    ]));
    let bytes = serde_json::to_vec(&value).unwrap();
    let validated = run(&["validate", "-", "--json"], &bytes);
    assert_eq!(
        validated.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&validated.stderr)
    );
    let report: Value = serde_json::from_slice(&validated.stdout).unwrap();
    assert_eq!(report["ok"], true);
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| {
                diagnostic["code"] == "W_BMIR_MINE_PLAYABLE"
                    && diagnostic["source"]["kind"] == "core"
            })
    );
    assert_eq!(validated.stderr, [] as [u8; 0]);

    let inspected = run(&["inspect", "-", "--json"], &bytes);
    assert_eq!(inspected.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(report["key_count"], 4);
    assert_eq!(report["tap_count"], 2);
    assert_eq!(report["hold_count"], 1);
    assert_eq!(report["mine_count"], 1);
    assert_eq!(report["first_object_time_us"], "0");
    assert_eq!(report["last_object_time_us"], "1000000");
    assert_eq!(report["last_hold_tail_time_us"], "2500000");
    assert_eq!(report["last_object_or_tail_time_us"], "2500000");
    assert_eq!(report["timing_count"], 1);
    assert_eq!(report["has_scroll"], false);
    assert_eq!(report["warning_count"], 1);

    let human = run(&["inspect", "-"], &bytes);
    assert_eq!(human.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&human.stdout).contains("Key count: 4"));
    assert!(String::from_utf8_lossy(&human.stderr).contains("W_BMIR_MINE_PLAYABLE"));
}

#[test]
fn suffix_rules_and_compile_stdin_are_explicit() {
    let temp = TempDir::new().unwrap();
    let wrong = write_chart(temp.path(), "chart.json", &chart(json!([tap(1, 0, 0)])));
    let output = run(&["validate", wrong.to_str().unwrap(), "--json"], b"");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, [] as [u8; 0]);
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["code"], "E_CLI_INPUT_SUFFIX");
    assert_eq!(report["diagnostics"][0]["source"]["kind"], "cli");

    let uppercase = write_chart(temp.path(), "chart.BMIR", &chart(json!([tap(1, 0, 0)])));
    assert_eq!(
        run(&["inspect", uppercase.to_str().unwrap()], b"")
            .status
            .code(),
        Some(2)
    );
    let compile = run(
        &[
            "compile",
            "-",
            "--target",
            "osu-mania-v14",
            "-o",
            temp.path().join("out").to_str().unwrap(),
        ],
        &serde_json::to_vec(&chart(json!([tap(1, 0, 0)]))).unwrap(),
    );
    assert_eq!(compile.status.code(), Some(2));
    assert!(!temp.path().join("out").exists());
}

#[test]
fn parse_and_semantic_failures_have_distinct_sources() {
    let temp = TempDir::new().unwrap();
    let parse_path = temp.path().join("parse.bmir");
    fs::write(&parse_path, b"{not json").unwrap();
    let parsed = run(&["validate", parse_path.to_str().unwrap(), "--json"], b"");
    assert_eq!(parsed.status.code(), Some(1));
    let parsed: Value = serde_json::from_slice(&parsed.stderr).unwrap();
    assert_eq!(parsed["diagnostics"][0]["source"]["kind"], "codec");

    let mut duplicate = chart(json!([tap(1, 0, 0)]));
    duplicate["objects"]
        .as_array_mut()
        .unwrap()
        .push(tap(1, 1, 1_000_000));
    let semantic_path = write_chart(temp.path(), "semantic.bmir", &duplicate);
    let destination = temp.path().join("out");
    let arguments = compile_arguments(&semantic_path, "osu-mania-v14", &destination);
    let semantic = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(semantic.status.code(), Some(1));
    let semantic: Value = serde_json::from_slice(&semantic.stderr).unwrap();
    assert!(
        semantic["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| {
                diagnostic["code"] == "E_BMIR_DUP_ID" && diagnostic["source"]["kind"] == "core"
            })
    );
    assert!(!destination.exists());
}

#[test]
fn duplicate_metadata_tags_are_not_silently_deduplicated() {
    let temp = TempDir::new().unwrap();
    let mut value = chart(json!([tap(1, 0, 0)]));
    value["metadata"]["tags"] = json!(["same", "other", "same"]);
    let path = write_chart(temp.path(), "duplicate-tags.bmir", &value);

    let validated = run(&["validate", path.to_str().unwrap(), "--json"], b"");
    assert_eq!(validated.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&validated.stderr).unwrap();
    assert_eq!(report["ok"], false);
    assert_eq!(report["diagnostics"][0]["source"]["kind"], "codec");
    assert_eq!(
        report["diagnostics"][0]["location"]["json_path"],
        "$.metadata.tags[2]"
    );

    let destination = temp.path().join("out");
    let arguments = compile_arguments(&path, "osu-mania-v14", &destination);
    let compiled = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(compiled.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&compiled.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["source"]["kind"], "codec");
    assert!(!destination.exists());
    assert_no_staging(temp.path());
}

#[test]
fn targets_json_is_complete_sorted_and_deterministic() {
    let first = run_ok(&["targets", "--json"]);
    let second = run_ok(&["targets", "--json"]);
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, [] as [u8; 0]);
    let document: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(document["schema_version"], "1.0");
    let targets = document["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 5);
    let ids = targets
        .iter()
        .map(|target| target["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "osu-mania-dual-v14",
            "osu-mania-v14",
            "overkey-osu-v1",
            "overkey-qua-v1",
            "quaver-v1"
        ]
    );
    for target in targets {
        for field in [
            "name",
            "backend_version",
            "profile",
            "extension",
            "backend",
            "key_count",
            "object_kinds",
            "scroll",
            "object_time_precision",
            "control_time_precision",
            "object_time_range",
            "control_time_range",
            "tempo_precision",
            "scroll_multiplier_precision",
            "control_value_range",
            "allow_empty",
            "features",
            "known_extensions",
            "beat_length_range_ms",
            "scroll_multiplier_range",
        ] {
            assert!(target.get(field).is_some(), "missing {field}");
        }
    }
    assert_eq!(targets[1]["key_count"]["type"], "range");
    assert_eq!(targets[1]["key_count"]["min"], 1);
    assert_eq!(targets[1]["key_count"]["max"], 10);
}

#[test]
fn valid_charts_compile_to_every_real_target() {
    let temp = TempDir::new().unwrap();
    let value = chart(json!([tap(1, 0, 0), hold(2, 1, 500_000, 1_500_000)]));
    let chart_path = write_chart(temp.path(), "chart.bmir", &value);
    let mut chart_bytes = Vec::new();
    for target in ["osu-mania-v14", "quaver-v1", "overkey-osu-v1"] {
        let destination = temp.path().join(target);
        let (_, report) = compile_ok(&chart_path, target, &destination);
        assert_eq!(report["publication"]["files"].as_array().unwrap().len(), 1);
        let extension = if target == "quaver-v1" { "qua" } else { "osu" };
        let output = destination.join(format!("Artist-Title-Hard.{extension}"));
        assert!(output.is_file(), "missing {}", output.display());
        assert_eq!(
            report["publication"]["files"][0]["sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        chart_bytes.push(fs::read(output).unwrap());
    }
    assert!(String::from_utf8_lossy(&chart_bytes[0]).contains("osu file format v14"));
    assert!(String::from_utf8_lossy(&chart_bytes[0]).contains("OverallDifficulty:5.0"));
    assert!(String::from_utf8_lossy(&chart_bytes[1]).contains("Mode: Keys"));
    assert!(String::from_utf8_lossy(&chart_bytes[2]).contains("CircleSize:4"));
    assert_no_staging(temp.path());
}

#[test]
fn stems_and_exact_difficulty_options_are_forwarded() {
    let temp = TempDir::new().unwrap();
    let chart_path = write_chart(temp.path(), "chart.bmir", &chart(json!([tap(1, 0, 0)])));
    let destination = temp.path().join("out");
    let mut arguments = compile_arguments(&chart_path, "osu-mania-v14", &destination);
    arguments.extend([
        "--chart-stem".to_owned(),
        "chosen".to_owned(),
        "--od".to_owned(),
        "8.50".to_owned(),
        "--hp".to_owned(),
        "0.0".to_owned(),
    ]);
    run_ok(&arguments.iter().map(String::as_str).collect::<Vec<_>>());
    let text = fs::read_to_string(destination.join("chosen.osu")).unwrap();
    assert!(text.contains("OverallDifficulty:8.5"));
    assert!(text.contains("HPDrainRate:0.0"));

    let bad_destination = temp.path().join("bad");
    let mut bad = compile_arguments(&chart_path, "osu-mania-v14", &bad_destination);
    bad.extend(["--od".to_owned(), "8.55".to_owned()]);
    let output = run(&bad.iter().map(String::as_str).collect::<Vec<_>>(), b"");
    assert_eq!(output.status.code(), Some(2));
    assert!(!bad_destination.exists());

    let quaver_destination = temp.path().join("quaver");
    let mut quaver = compile_arguments(&chart_path, "quaver-v1", &quaver_destination);
    quaver.extend(["--hp".to_owned(), "5".to_owned()]);
    let output = run(&quaver.iter().map(String::as_str).collect::<Vec<_>>(), b"");
    assert_eq!(output.status.code(), Some(2));
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["code"], "E_TARGET_OPTIONS");
    assert!(!quaver_destination.exists());
}

#[test]
fn loss_flags_are_explicit_repeatable_and_audited() {
    let temp = TempDir::new().unwrap();
    let mine_chart = write_chart(
        temp.path(),
        "mine.bmir",
        &chart(json!([tap(1, 0, 0), mine(2, 1, 1_000_000)])),
    );
    let denied = temp.path().join("denied");
    let arguments = compile_arguments(&mine_chart, "osu-mania-v14", &denied);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(!denied.exists());

    let allowed = temp.path().join("allowed");
    let mut arguments = compile_arguments(&mine_chart, "osu-mania-v14", &allowed);
    arguments.extend(["--allow-loss".to_owned(), "drop-mines".to_owned()]);
    let report = {
        let args = arguments.iter().map(String::as_str).collect::<Vec<_>>();
        let output = run_ok(&args);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(report["lowering"]["losses"][0]["category"], "drop-mines");
    assert_eq!(report["lowering"]["losses"][0]["object_ids"], json!(["2"]));
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["code"] == "W_DROP_MINES")
    );

    let mut scrolling = chart(json!([tap(1, 0, 0)]));
    scrolling["scroll"] = json!({
        "reference_beat_length_us": "500000/1",
        "initial_multiplier": "1/1",
        "points": []
    });
    let scroll_chart = write_chart(temp.path(), "scroll.bmir", &scrolling);
    let destination = temp.path().join("scroll-out");
    let mut arguments = compile_arguments(&scroll_chart, "overkey-osu-v1", &destination);
    arguments.extend([
        "--allow-loss".to_owned(),
        "drop-scroll".to_owned(),
        "--allow-loss".to_owned(),
        "drop-scroll".to_owned(),
    ]);
    run_ok(&arguments.iter().map(String::as_str).collect::<Vec<_>>());
}

#[test]
fn empty_chart_inspects_but_playable_targets_do_not_publish() {
    let temp = TempDir::new().unwrap();
    let empty = write_chart(temp.path(), "empty.bmir", &chart(json!([])));
    let inspected = run_ok(&["inspect", empty.to_str().unwrap(), "--json"]);
    let report: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(report["object_count"], 0);
    assert_eq!(report["first_object_time_us"], Value::Null);
    assert_eq!(report["last_object_or_tail_time_us"], Value::Null);
    for target in ["osu-mania-v14", "quaver-v1", "overkey-osu-v1"] {
        let destination = temp.path().join(target);
        let arguments = compile_arguments(&empty, target, &destination);
        let output = run(
            &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
            b"",
        );
        assert_eq!(output.status.code(), Some(1), "target {target}");
        let diagnostics: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert!(
            diagnostics["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|diagnostic| { diagnostic["code"] == "E_TARGET_EMPTY_CHART" })
        );
        assert!(!destination.exists());
    }
}

#[test]
fn missing_second_asset_and_checksum_mismatch_leave_no_output() {
    let temp = TempDir::new().unwrap();
    fs::write(temp.path().join("audio.ogg"), b"audio").unwrap();
    let mut value = chart(json!([tap(1, 0, 0)]));
    value["media"]["audio"] = json!({"path": "audio.ogg", "sha256": null});
    value["media"]["background"] = json!({"path": "missing.png", "sha256": null});
    let path = write_chart(temp.path(), "assets.bmir", &value);
    let destination = temp.path().join("out");
    let arguments = compile_arguments(&path, "osu-mania-v14", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| { diagnostic["code"] == "E_CLI_ASSET_NOT_FOUND" })
    );
    assert!(!destination.exists());
    assert_no_staging(temp.path());

    let mut checksum_chart = chart(json!([tap(1, 0, 0)]));
    checksum_chart["media"]["audio"] = json!({"path": "audio.ogg", "sha256": "0".repeat(64)});
    let path = write_chart(temp.path(), "checksum.bmir", &checksum_chart);
    let destination = temp.path().join("checksum-out");
    let arguments = compile_arguments(&path, "osu-mania-v14", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        report["diagnostics"][0]["code"],
        "E_CLI_ASSET_CHECKSUM_MISMATCH"
    );
    assert!(!destination.exists());
    assert_no_staging(temp.path());
}

#[test]
fn multiple_independent_asset_failures_are_all_reported_before_staging() {
    let temp = TempDir::new().unwrap();
    let mut value = chart(json!([tap(1, 0, 0)]));
    value["media"]["audio"] = json!({"path": "missing-audio.ogg", "sha256": null});
    value["media"]["background"] = json!({"path": "missing-background.png", "sha256": null});
    let path = write_chart(temp.path(), "chart.bmir", &value);
    let destination = temp.path().join("out");
    let arguments = compile_arguments(&path, "osu-mania-v14", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    let locations = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["code"] == "E_CLI_ASSET_NOT_FOUND")
        .map(|diagnostic| diagnostic["location"]["output_path"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(locations.len(), 2);
    assert!(locations.contains(&"missing-audio.ogg"));
    assert!(locations.contains(&"missing-background.png"));
    assert!(!destination.exists());
    assert_no_staging(temp.path());
}

#[test]
fn every_asset_in_the_copy_plan_is_published_with_a_verified_checksum() {
    use sha2::{Digest, Sha256};

    let temp = TempDir::new().unwrap();
    fs::create_dir(temp.path().join("nested")).unwrap();
    let audio = b"audio bytes\0\xff";
    let background = b"image bytes";
    fs::write(temp.path().join("nested/audio.ogg"), audio).unwrap();
    fs::write(temp.path().join("nested/background.png"), background).unwrap();
    let mut value = chart(json!([tap(1, 0, 0)]));
    value["media"]["audio"] = json!({
        "path": "nested/audio.ogg",
        "sha256": format!("{:x}", Sha256::digest(audio))
    });
    value["media"]["background"] = json!({
        "path": "nested/background.png",
        "sha256": format!("{:x}", Sha256::digest(background))
    });
    let path = write_chart(temp.path(), "chart.bmir", &value);
    let destination = temp.path().join("out");
    let (_, report) = compile_ok(&path, "quaver-v1", &destination);
    assert_eq!(report["publication"]["assets"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read(destination.join("audio.ogg")).unwrap(), audio);
    assert_eq!(
        fs::read(destination.join("background.png")).unwrap(),
        background
    );
    assert_no_staging(temp.path());
}

#[cfg(unix)]
#[test]
fn asset_symlink_escape_and_nonregular_files_are_rejected() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new().unwrap();
    let root = temp.path().join("root");
    fs::create_dir(&root).unwrap();
    let outside = temp.path().join("outside.ogg");
    fs::write(&outside, b"outside").unwrap();
    symlink(&outside, root.join("escape.ogg")).unwrap();
    let mut value = chart(json!([tap(1, 0, 0)]));
    value["media"]["audio"] = json!({"path": "escape.ogg", "sha256": null});
    let path = write_chart(&root, "chart.bmir", &value);
    let destination = root.join("out");
    let arguments = compile_arguments(&path, "osu-mania-v14", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["code"], "E_CLI_ASSET_ESCAPE");
    assert!(!destination.exists());

    fs::create_dir(root.join("directory.ogg")).unwrap();
    value["media"]["audio"] = json!({"path": "directory.ogg", "sha256": null});
    let path = write_chart(&root, "directory.bmir", &value);
    let destination = root.join("directory-out");
    let arguments = compile_arguments(&path, "osu-mania-v14", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["code"], "E_CLI_ASSET_NOT_REGULAR");
    assert!(!destination.exists());
    assert_no_staging(&root);
}

#[test]
fn chart_asset_case_and_asset_asset_collisions_are_preflighted() {
    let temp = TempDir::new().unwrap();
    let mut value = chart(json!([tap(1, 0, 0)]));
    value["media"]["audio"] = json!({"path": "chart.osu", "sha256": null});
    fs::write(temp.path().join("chart.osu"), b"not an osu chart").unwrap();
    let path = write_chart(temp.path(), "collision.bmir", &value);
    let destination = temp.path().join("out");
    let mut arguments = compile_arguments(&path, "osu-mania-v14", &destination);
    arguments.extend(["--chart-stem".to_owned(), "Chart".to_owned()]);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["code"], "E_CLI_OUTPUT_COLLISION");
    assert!(!destination.exists());

    fs::create_dir(temp.path().join("one")).unwrap();
    fs::create_dir(temp.path().join("two")).unwrap();
    fs::write(temp.path().join("one/same.ogg"), b"one").unwrap();
    fs::write(temp.path().join("two/same.ogg"), b"two").unwrap();
    value["media"]["audio"] = json!({"path": "one/same.ogg", "sha256": null});
    value["media"]["background"] = json!({"path": "two/same.ogg", "sha256": null});
    let path = write_chart(temp.path(), "assets.bmir", &value);
    let destination = temp.path().join("assets-out");
    let arguments = compile_arguments(&path, "quaver-v1", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(!destination.exists());
    assert_no_staging(temp.path());
}

#[test]
fn existing_destination_and_case_equivalent_sibling_are_untouched() {
    let temp = TempDir::new().unwrap();
    let chart_path = write_chart(temp.path(), "chart.bmir", &chart(json!([tap(1, 0, 0)])));
    let destination = temp.path().join("existing");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("sentinel"), b"original").unwrap();
    let arguments = compile_arguments(&chart_path, "osu-mania-v14", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(fs::read(destination.join("sentinel")).unwrap(), b"original");
    assert!(!destination.join("Artist-Title-Hard.osu").exists());

    let file_destination = temp.path().join("existing-file");
    fs::write(&file_destination, b"original file").unwrap();
    let arguments = compile_arguments(&chart_path, "osu-mania-v14", &file_destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(fs::read(&file_destination).unwrap(), b"original file");

    let sibling = temp.path().join("BUSY");
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("keep"), b"yes").unwrap();
    let destination = temp.path().join("busy");
    let arguments = compile_arguments(&chart_path, "osu-mania-v14", &destination);
    let output = run(
        &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        b"",
    );
    assert_eq!(output.status.code(), Some(3));
    // On a case-insensitive filesystem "busy" resolves to the sibling.
    assert!(
        fs::read_dir(temp.path())
            .unwrap()
            .all(|entry| entry.unwrap().file_name() != "busy")
    );
    assert_eq!(fs::read(sibling.join("keep")).unwrap(), b"yes");
    assert_no_staging(temp.path());
}

#[test]
fn diagnostics_and_error_documents_are_byte_deterministic() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("bad.bmir");
    fs::write(&path, b"{\"format\":\"bmir\"").unwrap();
    let first = run(&["validate", path.to_str().unwrap(), "--json"], b"");
    let second = run(&["validate", path.to_str().unwrap(), "--json"], b"");
    assert_eq!(first.status.code(), second.status.code());
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(first.stderr, second.stderr);
    assert_eq!(first.stdout, [] as [u8; 0]);
    let report: Value = serde_json::from_slice(&first.stderr).unwrap();
    assert_eq!(report["schema"], "bmir-cli-diagnostics");
    assert!(report["diagnostics"][0].get("location").is_some());
    assert!(report["diagnostics"][0].get("related").is_some());
}
