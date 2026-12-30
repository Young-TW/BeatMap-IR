//! Import, transform, and packaging commands.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const OSU: &str = "osu file format v14\n\n[General]\nAudioFilename: Song.mp3\nMode: 3\n\n[Metadata]\nTitle:T\nArtist:A\nVersion:NAME\n\n[Difficulty]\nCircleSize:4\nOverallDifficulty:7\n\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\n[HitObjects]\n64,192,0,1,0,0:0:0:0:\n448,192,1000,1,0,0:0:0:0:\n";

const DSL: &str = "title \"T\"\nartist \"A\"\nkeys 4\nbpm 0 120\nat 0 {\n x..m\n}\n";

fn run(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bmir"))
        .current_dir(directory)
        .args(arguments)
        .output()
        .unwrap()
}

fn ok(directory: &Path, arguments: &[&str]) -> String {
    let output = run(directory, arguments);
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn error(directory: &Path, arguments: &[&str]) -> (Option<i32>, String) {
    let mut arguments = arguments.to_vec();
    arguments.push("--json");
    let output = run(directory, &arguments);
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    let code = report["diagnostics"][0]["code"].as_str().unwrap();
    (output.status.code(), code.to_owned())
}

/// Two difficulties whose safe filenames are equal, sharing one audio file.
fn song() -> TempDir {
    let temp = TempDir::new().unwrap();
    fs::write(temp.path().join("song.mp3"), b"audio").unwrap();
    for (file, name) in [("a.osu", "Hyper"), ("b.osu", "Hyper+")] {
        fs::write(temp.path().join(file), OSU.replace("NAME", name)).unwrap();
    }
    temp
}

#[test]
fn a_map_set_becomes_one_reproducible_archive() {
    let temp = song();
    for name in ["one.qp", "two.qp"] {
        ok(
            temp.path(),
            &[
                "compile",
                "a.osu",
                "b.osu",
                "--target",
                "quaver-v1",
                "--archive",
                "-o",
                name,
            ],
        );
    }
    let bytes = fs::read(temp.path().join("one.qp")).unwrap();
    assert_eq!(bytes, fs::read(temp.path().join("two.qp")).unwrap());
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut names: Vec<_> = archive.file_names().map(str::to_owned).collect();
    names.sort();
    assert_eq!(names, ["A-T-Hyper-2.qua", "A-T-Hyper.qua", "song.mp3"]);
    let mut audio = Vec::new();
    archive
        .by_name("song.mp3")
        .unwrap()
        .read_to_end(&mut audio)
        .unwrap();
    assert_eq!(audio, b"audio");
    // Nothing is left behind and nothing is overwritten.
    let arguments = [
        "compile",
        "a.osu",
        "--target",
        "quaver-v1",
        "--archive",
        "-o",
        "one.qp",
    ];
    assert_eq!(
        error(temp.path(), &arguments),
        (Some(3), "E_CLI_DEST_EXISTS".to_owned())
    );
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 5);

    // The archive can be imported again.
    ok(temp.path(), &["import", "one.qp"]);
    ok(temp.path(), &["validate", "one/A-T-Hyper-2.bmir"]);
    assert!(temp.path().join("one/song.mp3").is_file());
}

#[test]
fn compile_usage_mistakes_are_explained() {
    let temp = song();
    let two = [
        "compile",
        "a.osu",
        "b.osu",
        "--target",
        "osu-mania-v14",
        "-o",
    ];
    let with = |extra: &[&'static str]| [&two[..], extra].concat();
    assert_eq!(
        error(temp.path(), &with(&["out", "--chart-stem", "x"])).1,
        "E_CLI_CHART_STEM"
    );
    assert_eq!(
        error(temp.path(), &with(&["out.qp", "--archive"])).1,
        "E_CLI_ARCHIVE_SUFFIX"
    );
}

#[test]
fn import_writes_beside_the_source_and_never_overwrites() {
    let temp = song();
    ok(temp.path(), &["import", "a.osu"]);
    let text = fs::read_to_string(temp.path().join("a.bmir")).unwrap();
    assert!(text.contains("\"song.mp3\""));
    assert_eq!(
        error(temp.path(), &["import", "a.osu"]).1,
        "E_CLI_DEST_EXISTS"
    );
    fs::create_dir(temp.path().join("other")).unwrap();
    assert_eq!(
        error(temp.path(), &["import", "b.osu", "-o", "other/b.bmir"]).1,
        "E_CLI_OUTPUT_DIRECTORY"
    );
    // The original and the import compile to the same bytes.
    for (input, output) in [("a.osu", "direct"), ("a.bmir", "imported")] {
        ok(
            temp.path(),
            &["compile", input, "--target", "osu-mania-v14", "-o", output],
        );
    }
    let read = |name: &str| fs::read(temp.path().join(name).join("A-T-Hyper.osu")).unwrap();
    assert_eq!(read("direct"), read("imported"));
}

#[test]
fn unsafe_and_empty_archives_leave_nothing_behind() {
    let temp = TempDir::new().unwrap();
    for (file, entry) in [("bad.osz", "../evil.osu"), ("empty.osz", "readme.txt")] {
        let mut writer = zip::ZipWriter::new(fs::File::create(temp.path().join(file)).unwrap());
        writer
            .start_file(entry, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"x").unwrap();
        writer.finish().unwrap();
    }
    assert_eq!(
        error(temp.path(), &["import", "bad.osz"]).1,
        "E_CLI_ARCHIVE"
    );
    assert_eq!(
        error(temp.path(), &["import", "empty.osz"]).1,
        "E_CLI_ARCHIVE_EMPTY"
    );
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
}

#[test]
fn transforms_run_in_their_documented_order() {
    let temp = TempDir::new().unwrap();
    fs::write(temp.path().join("chart.bmdsl"), DSL).unwrap();
    ok(
        temp.path(),
        &[
            "transform",
            "chart.bmdsl",
            "-o",
            "out.bmir",
            "--drop-mines",
            "--mirror",
            "--remap",
            "0,1,2,4",
            "--keys",
            "5",
            "--shift-us",
            "-500",
        ],
    );
    let text = fs::read_to_string(temp.path().join("out.bmir")).unwrap();
    let chart: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(chart["key_count"], 5);
    let objects = chart["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0]["lane"], 4);
    assert_eq!(objects[0]["kind"]["at_us"], "-500");

    assert_eq!(
        error(
            temp.path(),
            &["transform", "chart.bmdsl", "-o", "none.bmir"]
        ),
        (Some(2), "E_CLI_TRANSFORM".to_owned())
    );
    assert_eq!(
        error(
            temp.path(),
            &["transform", "chart.bmdsl", "-o", "x.bmir", "--remap", "0,1"]
        )
        .1,
        "E_BMIR_LANE_MAP"
    );
}
