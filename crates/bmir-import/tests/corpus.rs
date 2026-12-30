//! Round trip of real maps. Set `BMIR_CORPUS` to a directory with `.osu` or
//! `.qua` files; without it this test does nothing.

use std::fs;
use std::path::{Path, PathBuf};

use bmir_core::{Chart, ObjectId};
use bmir_import::{Import, ImportOptions, import_osu, import_qua};
use bmir_target::{EmitOptions, OsuOptions, QuaverOptions, Target, TargetOptions};

fn visit(directory: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            visit(&path, paths);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "osu" || extension == "qua")
        {
            paths.push(path);
        }
    }
}

/// Object identity is not stored in game files, so number objects by position.
fn normalized(mut chart: Chart) -> Chart {
    let mut order: Vec<_> = chart
        .objects
        .iter()
        .map(|object| (object.start_time(), object.lane, object.id))
        .collect();
    order.sort_unstable();
    let ids: std::collections::BTreeMap<_, _> = order
        .iter()
        .zip(1..)
        .map(|((_, _, id), new)| (*id, ObjectId(new)))
        .collect();
    for object in &mut chart.objects {
        object.id = ids[&object.id];
    }
    chart.objects.sort_by_key(|object| object.id);
    let sounds = std::mem::take(&mut chart.features.sounds.objects);
    chart.features.sounds.objects = sounds
        .into_iter()
        .map(|(id, sound)| (ids[&id], sound))
        .collect();
    // Sample numbers are arbitrary, and events have no order at one time.
    let sounds = &mut chart.features.sounds;
    let mut order: Vec<_> = (0..sounds.samples.len()).collect();
    order.sort_by_key(|index| sounds.samples[*index].asset.path.clone());
    let new_index = |old: u32| {
        let new = order.iter().position(|index| *index == old as usize);
        u32::try_from(new.unwrap()).unwrap()
    };
    let plays = sounds
        .objects
        .values_mut()
        .flat_map(|sound| &mut sound.samples)
        .chain(sounds.events.iter_mut().map(|event| &mut event.play));
    for play in plays {
        play.sample = new_index(play.sample);
    }
    sounds.samples = order
        .iter()
        .map(|index| sounds.samples[*index].clone())
        .collect();
    sounds
        .events
        .sort_by_key(|event| (event.at, event.play.sample, event.play.volume));
    // Writers always store difficulty, and 5.0 is the default.
    let difficulty = &mut chart.features.difficulty;
    difficulty.overall_tenths.get_or_insert(50);
    difficulty.hp_tenths.get_or_insert(50);
    chart
}

/// Velocities pass through decimal text, so compare with a tight tolerance.
fn same_scroll(first: &Chart, second: &Chart) -> bool {
    let values = |chart: &Chart| -> Vec<(i64, f64)> {
        let Some(scroll) = &chart.scroll else {
            return Vec::new();
        };
        std::iter::once((0, scroll.initial_multiplier.get().to_f64()))
            .chain(
                scroll
                    .points
                    .iter()
                    .map(|point| (point.at.get(), point.multiplier.get().to_f64())),
            )
            .collect()
    };
    let (first, second) = (values(first), values(second));
    first.len() == second.len()
        && first
            .iter()
            .zip(&second)
            .all(|(left, right)| left.0 == right.0 && (left.1 / right.1 - 1.0).abs() < 1e-6)
}

#[test]
#[allow(clippy::too_many_lines)]
fn real_maps_survive_a_round_trip_through_their_own_format() {
    let Some(root) = std::env::var_os("BMIR_CORPUS") else {
        return;
    };
    let mut paths = Vec::new();
    visit(Path::new(&root), &mut paths);
    paths.sort();
    assert_ne!(paths, [] as [PathBuf; 0]);
    let options = ImportOptions { repair: true };
    // Pretend that every referenced file exists under its flat name.
    let find = |path: &str| Some(path.rsplit('/').next().unwrap().to_owned());
    let mut failures = Vec::new();
    let mut count = 0;
    for path in &paths {
        let text = String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned();
        let qua = path.extension().is_some_and(|extension| extension == "qua");
        let import = |text: &str| {
            if qua {
                import_qua(text, &find, options)
            } else {
                import_osu(text, &find, options)
            }
        };
        let name = path.file_name().unwrap().to_string_lossy();
        let first = match import(&text) {
            Ok(Import { chart, .. }) => chart,
            Err(failure) => {
                if failure.diagnostics[0].code.as_str() != "E_IMPORT_MODE" {
                    failures.push(format!("{name}: import {:?}", failure.diagnostics));
                }
                continue;
            }
        };
        let emission = if qua {
            bmir_quaver::QuaverBackend::new().emit(
                &first,
                &EmitOptions::new(TargetOptions::Quaver(QuaverOptions)),
            )
        } else {
            let backend = if first.key_count.get() > 10 {
                bmir_osu::OsuBackend::dual_stage()
            } else {
                bmir_osu::OsuBackend::new()
            };
            backend.emit(
                &first,
                &EmitOptions::new(TargetOptions::Osu(OsuOptions::default())),
            )
        };
        let emission = match emission {
            Ok(emission) => emission,
            Err(failure) => {
                failures.push(format!("{name}: emit {:?}", failure.diagnostics.first()));
                continue;
            }
        };
        if !emission.report.losses.is_empty() {
            failures.push(format!("{name}: losses {:?}", emission.report.losses[0]));
        }
        let output = String::from_utf8(emission.files[0].bytes.clone()).unwrap();
        let second = match import(&output) {
            Ok(import) => normalized(import.chart),
            Err(failure) => {
                failures.push(format!(
                    "{name}: reimport {:?}",
                    failure.diagnostics.first()
                ));
                continue;
            }
        };
        let first = normalized(first);
        for (part, equal) in [
            ("metadata", first.metadata == second.metadata),
            ("media", first.media == second.media),
            ("timing", first.timing == second.timing),
            ("scroll", same_scroll(&first, &second)),
            ("objects", first.objects == second.objects),
            (
                "presentation",
                first.features.presentation == second.features.presentation,
            ),
            ("sounds", first.features.sounds == second.features.sounds),
            ("editor", first.features.editor == second.features.editor),
            ("layout", first.features.layout == second.features.layout),
            (
                "difficulty",
                first.features.difficulty == second.features.difficulty,
            ),
            (
                "extra metadata",
                first.features.metadata == second.features.metadata,
            ),
        ] {
            if !equal {
                failures.push(format!("{name}: {part} changed"));
            }
        }
        count += 1;
    }
    eprintln!("{count} of {} maps completed", paths.len());
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
