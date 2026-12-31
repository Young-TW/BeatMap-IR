#![cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
//! Whole builds: several charts, several games, one published directory.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use bmir_bundle::AssetRoot;
use bmir_bundle::build::{BuildPlan, MANIFEST_NAME, PlannedTarget, build, check, normalize};
use bmir_core::{
    AssetRef, Chart, ChartObject, ExtensionKey, ExtensionValue, Lane, ObjectId, Time, to_vec_pretty,
};
use serde_json::Value;
use tempfile::{TempDir, tempdir};

fn chart(difficulty: &str, mine: bool) -> Vec<u8> {
    let mut chart = Chart::default();
    "Song".clone_into(&mut chart.metadata.title);
    difficulty.clone_into(&mut chart.metadata.difficulty);
    chart.media.audio = Some(AssetRef::new("music/audio.wav"));
    chart.objects = vec![ChartObject::tap(ObjectId(1), Lane(0), Time(0))];
    if mine {
        chart
            .objects
            .push(ChartObject::mine(ObjectId(2), Lane(1), Time(500_000)));
    }
    to_vec_pretty(&chart).unwrap()
}

fn target(id: &str, charts: &[usize]) -> PlannedTarget {
    PlannedTarget {
        id: id.to_owned(),
        allow: Vec::new(),
        charts: charts.to_vec(),
        skipped: Vec::new(),
    }
}

fn plan(targets: Vec<PlannedTarget>) -> BuildPlan {
    BuildPlan {
        archive: true,
        targets,
    }
}

fn root(temp: &TempDir) -> AssetRoot {
    let memory = BTreeMap::from([("music/audio.wav".to_owned(), b"sound".to_vec())]);
    AssetRoot::new(temp.path().to_owned(), memory)
}

fn run(temp: &TempDir, charts: &[Vec<u8>], plan: &BuildPlan, replace: bool) -> Value {
    let json = build(
        &temp.path().join("dist"),
        &root(temp),
        charts,
        plan,
        replace,
    );
    serde_json::from_str(&json).unwrap()
}

fn codes(result: &Value) -> Vec<&str> {
    result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|found| found["severity"] == "error")
        .map(|found| found["code"].as_str().unwrap())
        .collect()
}

fn names(path: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn dual() -> BuildPlan {
    plan(vec![
        target("osu-mania-v14", &[0, 1]),
        target("quaver-v1", &[0, 1, 2]),
        target("bmir", &[2]),
    ])
}

fn charts() -> Vec<Vec<u8>> {
    vec![
        chart("Hyper", false),
        chart("Hyper+", false),
        chart("Mines", true),
    ]
}

#[test]
fn one_build_publishes_every_game_with_shared_memory_assets() {
    let temp = tempdir().unwrap();
    let result = run(&temp, &charts(), &dual(), false);
    assert_eq!(result["ok"], true, "{result}");
    let dist = temp.path().join("dist");
    assert_eq!(
        names(&dist),
        ["bmir", MANIFEST_NAME, "osu-mania-v14.osz", "quaver-v1.qp"]
    );
    assert_eq!(
        fs::read(dist.join("bmir/music/audio.wav")).unwrap(),
        b"sound"
    );
    let files: Vec<_> = result["outputs"][0]["charts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|chart| chart["file"].as_str().unwrap())
        .collect();
    assert_eq!(files, ["Song-Hyper.osu", "Song-Hyper-2.osu"]);

    let mut archive =
        zip::ZipArchive::new(fs::File::open(dist.join("quaver-v1.qp")).unwrap()).unwrap();
    let mut entries: Vec<_> = archive.file_names().map(str::to_owned).collect();
    entries.sort();
    assert_eq!(
        entries,
        [
            "Song-Hyper-2.qua",
            "Song-Hyper.qua",
            "Song-Mines.qua",
            "audio.wav"
        ]
    );
    assert_eq!(archive.by_name("audio.wav").unwrap().size(), 5);
    assert_eq!(names(temp.path()), ["dist"]);
}

#[test]
fn builds_are_reproducible() {
    let (first, second) = (tempdir().unwrap(), tempdir().unwrap());
    for temp in [&first, &second] {
        assert_eq!(run(temp, &charts(), &dual(), false)["ok"], true);
    }
    for name in [MANIFEST_NAME, "osu-mania-v14.osz", "quaver-v1.qp"] {
        assert_eq!(
            fs::read(first.path().join("dist").join(name)).unwrap(),
            fs::read(second.path().join("dist").join(name)).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn a_failure_for_one_game_publishes_nothing() {
    let temp = tempdir().unwrap();
    let plan = plan(vec![
        target("quaver-v1", &[0, 1]),
        target("osu-mania-v14", &[0, 1]),
    ]);
    let result = run(
        &temp,
        &[chart("Easy", false), chart("Mines", true)],
        &plan,
        false,
    );
    assert_eq!(result["ok"], false);
    assert_eq!(codes(&result), ["E_TARGET_OBJECT_KIND"]);
    let error = result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|found| found["severity"] == "error")
        .unwrap();
    assert_eq!((&error["target"], &error["chart"]), (&1.into(), &1.into()));
    assert_eq!(error["location"]["object_id"], "2");
    assert_eq!(names(temp.path()), [""; 0]);
}

#[test]
fn allowed_losses_are_reported_per_chart() {
    let mut target = target("osu-mania-v14", &[0]);
    target.allow = vec!["drop-mines".to_owned()];
    let temp = tempdir().unwrap();
    let result = run(&temp, &[chart("Mines", true)], &plan(vec![target]), false);
    assert_eq!(result["ok"], true, "{result}");
    let loss = &result["outputs"][0]["charts"][0]["lowering"]["losses"][0];
    assert_eq!(loss["category"], "drop-mines");
    assert_eq!(loss["object_ids"][0], "2");
}

#[test]
fn core_errors_are_reported_once_and_not_per_target() {
    let bytes = String::from_utf8(to_vec_pretty(&Chart::default()).unwrap()).unwrap();
    let object = |id: u32| {
        format!(r#"{{"id":"{id}","lane":0,"kind":{{"type":"tap","at_us":"0"}},"extensions":{{}}}}"#)
    };
    let bytes = bytes.replace(
        "\"objects\": []",
        &format!("\"objects\": [{},{}]", object(1), object(2)),
    );
    let plan = plan(vec![
        target("osu-mania-v14", &[0]),
        target("quaver-v1", &[0]),
    ]);
    let result: Value = serde_json::from_str(&check(&[bytes.into_bytes()], &plan)).unwrap();
    assert_eq!(codes(&result), ["E_BMIR_OBJECT_OVERLAP"]);
    assert_eq!(result["diagnostics"][0]["target"], Value::Null);
}

#[test]
fn invalid_plans_are_errors() {
    let charts = [chart("Easy", false)];
    let mut unknown_loss = target("quaver-v1", &[0]);
    unknown_loss.allow = vec!["drop-everything".to_owned()];
    for targets in [
        vec![target("quaver-v1", &[])],
        vec![target("quaver-v1", &[1])],
        vec![target("quaver-v9", &[0])],
        vec![target("quaver-v1", &[0]), target("quaver-v1", &[0])],
        vec![unknown_loss],
    ] {
        let result: Value = serde_json::from_str(&check(&charts, &plan(targets))).unwrap();
        assert_eq!(codes(&result), ["E_CLI_BUILD_PLAN"], "{result}");
    }
}

#[test]
fn missing_assets_leave_no_directory() {
    let temp = tempdir().unwrap();
    let json = build(
        &temp.path().join("dist"),
        &temp.path().to_owned().into(),
        &[chart("Easy", false)],
        &plan(vec![target("quaver-v1", &[0])]),
        false,
    );
    let result: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(codes(&result), ["E_CLI_ASSET_NOT_FOUND"]);
    assert_eq!(
        result["diagnostics"].as_array().unwrap().last().unwrap()["target"],
        0
    );
    assert_eq!(names(temp.path()), [""; 0]);
}

#[test]
fn replacing_needs_permission_and_an_unmodified_build() {
    let temp = tempdir().unwrap();
    let dist = temp.path().join("dist");
    let first = plan(vec![target("quaver-v1", &[0]), target("bmir", &[0])]);
    let second = plan(vec![target("osu-mania-v14", &[0])]);
    let charts = [chart("Easy", false)];
    // Replacing a missing destination simply creates it.
    assert_eq!(run(&temp, &charts, &first, true)["ok"], true);
    assert_eq!(
        codes(&run(&temp, &charts, &second, false)),
        ["E_CLI_DEST_EXISTS"]
    );

    let extra = dist.join("bmir/notes.txt");
    fs::write(&extra, "mine").unwrap();
    assert_eq!(
        codes(&run(&temp, &charts, &second, true)),
        ["E_CLI_DEST_MODIFIED"]
    );
    assert_eq!(fs::read(&extra).unwrap(), b"mine");
    fs::remove_file(&extra).unwrap();

    let source = dist.join("bmir/Song-Easy.bmir");
    let original = fs::read(&source).unwrap();
    fs::write(&source, "edited").unwrap();
    assert_eq!(
        codes(&run(&temp, &charts, &second, true)),
        ["E_CLI_DEST_MODIFIED"]
    );
    fs::write(&source, original).unwrap();

    fs::write(dist.join(".DS_Store"), "system").unwrap();
    fs::remove_file(dist.join("quaver-v1.qp")).unwrap();
    assert_eq!(run(&temp, &charts, &second, true)["ok"], true);
    assert_eq!(names(&dist), [MANIFEST_NAME, "osu-mania-v14.osz"]);
    assert_eq!(names(temp.path()), ["dist"]);
}

#[test]
fn replacing_never_touches_other_directories_files_or_links() {
    let temp = tempdir().unwrap();
    let dist = temp.path().join("dist");
    let plan = plan(vec![target("quaver-v1", &[0])]);
    let charts = [chart("Easy", false)];
    fs::create_dir(&dist).unwrap();
    fs::write(dist.join("thesis.txt"), "important").unwrap();
    assert_eq!(
        codes(&run(&temp, &charts, &plan, true)),
        ["E_CLI_DEST_MODIFIED"]
    );
    assert_eq!(names(&dist), ["thesis.txt"]);

    fs::rename(&dist, temp.path().join("other")).unwrap();
    std::os::unix::fs::symlink(temp.path().join("other"), &dist).unwrap();
    assert_eq!(
        codes(&run(&temp, &charts, &plan, true)),
        ["E_CLI_DEST_MODIFIED"]
    );
    fs::remove_file(&dist).unwrap();
    fs::write(&dist, "a file").unwrap();
    assert_eq!(
        codes(&run(&temp, &charts, &plan, true)),
        ["E_CLI_DEST_MODIFIED"]
    );
    assert_eq!(fs::read(&dist).unwrap(), b"a file");
}

#[test]
fn source_output_includes_storyboard_files() {
    let temp = tempdir().unwrap();
    fs::create_dir(temp.path().join("sb")).unwrap();
    fs::write(temp.path().join("sb/a.png"), "image").unwrap();
    let mut chart = Chart {
        objects: vec![ChartObject::tap(ObjectId(1), Lane(0), Time(0))],
        ..Chart::default()
    };
    let files = ExtensionValue::Array(vec![ExtensionValue::String("sb/a.png".to_owned())]);
    chart.extensions.insert(
        ExtensionKey::new("osu:storyboard").unwrap(),
        ExtensionValue::Object(BTreeMap::from([("files".to_owned(), files)])),
    );
    let plan = plan(vec![target("bmir", &[0])]);
    let result = run(&temp, &[to_vec_pretty(&chart).unwrap()], &plan, false);
    assert_eq!(result["ok"], true, "{result}");
    assert!(temp.path().join("dist/bmir/sb/a.png").is_file());
}

#[test]
fn normalize_returns_the_chart_or_its_errors() {
    let bytes = chart("Easy", true);
    let (normalized, json) = normalize(&bytes);
    assert_eq!(normalized.unwrap(), bytes);
    assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["ok"], true);

    let (normalized, json) = normalize(b"{}");
    assert!(normalized.is_none());
    assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["ok"], false);
}
