use bmir_core::{ObjectKind, Time};

use crate::compile;

const EXAMPLE: &str = r#"
title "Song #1"   # the first # is text
artist "Artist"
keys 4
offset 100ms
bpm 0 120
bpm 4 180
meter 0 4
scroll 4 1.5
od 8.5

pattern stairs {
  step 1/2
  x...
  .x..
}

at 0 {
  play stairs
  [..x
  |...
  ]..m
  repeat 2 {
    x..x
  }
}
"#;

#[test]
fn rows_patterns_and_repeats_follow_the_exact_tempo_map() {
    let chart = compile(EXAMPLE).unwrap();
    assert_eq!(chart.metadata.title, "Song #1");
    assert_eq!(chart.features.difficulty.overall_tenths, Some(85));
    let kinds: Vec<_> = chart
        .objects
        .iter()
        .map(|object| (object.lane.get(), object.kind))
        .collect();
    let tap = |time| ObjectKind::Tap { at: Time(time) };
    assert_eq!(
        kinds,
        [
            (0, tap(100_000)),
            (1, tap(350_000)),
            (
                0,
                ObjectKind::Hold {
                    start: Time(600_000),
                    end: Time(1_600_000)
                }
            ),
            (3, tap(600_000)),
            (
                3,
                ObjectKind::Mine {
                    at: Time(1_600_000)
                }
            ),
            // Beat 4 is at 2.1 s; 180 BPM is 333333.3 us per beat.
            (0, tap(2_100_000)),
            (3, tap(2_100_000)),
            (0, tap(2_433_333)),
            (3, tap(2_433_333)),
        ]
    );
    assert_eq!(chart.timing[1].at, Time(2_100_000));
}

#[test]
fn long_charts_do_not_accumulate_rounding() {
    let source = "keys 1\nbpm 0 180\nat 0 {\n step 1/3\n repeat 90001 {\n x\n }\n}";
    let chart = compile(source).unwrap();
    // Row 90000 is beat 30000, exactly 10000 seconds in.
    assert_eq!(
        chart.objects.last().unwrap().start_time(),
        Time(10_000_000_000)
    );
}

#[test]
fn beats_before_zero_use_the_first_tempo() {
    let chart = compile("keys 1\nbpm -4 60\nbpm 0 120\nat -1 {\n x\n x\n x\n}").unwrap();
    let times: Vec<_> = chart
        .objects
        .iter()
        .map(|object| object.start_time().get())
        .collect();
    assert_eq!(times, [-1_000_000, 0, 500_000]);
}

#[test]
fn mistakes_name_their_line() {
    for (source, line, text) in [
        ("keys 4\nbpm 0 120\nat 0 {\n x..\n}", 4, "4 cells"),
        ("keys 1\nbpm 0 120\nat 0 {\n [\n}", 4, "never closed"),
        ("keys 1\nbpm 0 120\nat 0 {\n ]\n}", 4, "no open hold"),
        (
            "keys 1\nbpm 0 120\nat 0 {\n play a\n}",
            4,
            "unknown pattern",
        ),
        ("keys 1\nat 0 {\n x\n}", 4, "at least one bpm"),
        ("keys 1\nbpm 0 0", 2, "greater than zero"),
        ("keys 1\nbpm 0 120\nat 0 {", 3, "never closed"),
        ("nonsense", 1, "unknown directive"),
        (
            "keys 1\nbpm 0 120\npattern a {\n play a\n}\nat 0 {\n play a\n}",
            4,
            "nested too deeply",
        ),
        (
            "keys 1\nbpm 0 120\nat 0 {\n repeat 4000000000 {\n }\n}",
            3,
            "more than",
        ),
    ] {
        let diagnostics = compile(source).unwrap_err();
        let location = diagnostics[0].location.as_ref().unwrap();
        assert_eq!(
            location.json_path.as_deref(),
            Some(format!("line {line}").as_str()),
            "{source}: {diagnostics:?}"
        );
        assert!(diagnostics[0].message.contains(text), "{diagnostics:?}");
    }
}

proptest::proptest! {
    #[test]
    fn arbitrary_text_never_panics(source in "\\PC*") {
        let _ = compile(&source);
    }

    #[test]
    fn arbitrary_directives_never_panic(
        lines in proptest::collection::vec(
            "(keys|bpm|at|step|rest|play a|pattern a|repeat|offset|preview|scroll|meter|x|\\[|\\]|\\{|\\}) ?[-0-9/.]{0,24} ?[-0-9/.{]{0,24}",
            0..12,
        )
    ) {
        let _ = compile(&lines.join("\n"));
    }
}
