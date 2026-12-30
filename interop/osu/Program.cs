// Prints what osu!(lazer) plays for each .osu file.
using System.Globalization;
using osu.Game.Audio;
using osu.Game.Beatmaps;
using osu.Game.Beatmaps.Formats;
using osu.Game.Rulesets;
using osu.Game.Rulesets.Mania;
using osu.Game.Rulesets.Mania.Beatmaps;
using osu.Game.Rulesets.Mania.Objects;

CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
Decoder.RegisterDependencies(new AssemblyRulesetStore());
foreach (var path in args)
{
    var working = new FlatWorkingBeatmap(path);
    var source = working.Beatmap;
    var map = (ManiaBeatmap)working.GetPlayableBeatmap(new ManiaRuleset().RulesetInfo);
    var metadata = source.Metadata;
    Console.WriteLine($"stages {string.Join("+", map.Stages.Select(stage => stage.Columns))} special {source.SpecialStyle}");
    Console.WriteLine($"text {metadata.Title}|{Fallback(metadata.TitleUnicode, metadata.Title)}|{metadata.Artist}|{Fallback(metadata.ArtistUnicode, metadata.Artist)}|{metadata.Author.Username}|{source.BeatmapInfo.DifficultyName}|{metadata.Source}|{string.Join(' ', metadata.Tags.Split(' ').OrderBy(tag => tag, StringComparer.Ordinal))}");
    Console.WriteLine($"files {metadata.AudioFile}|{metadata.BackgroundFile}|{metadata.PreviewTime}");
    Console.WriteLine($"settings od {source.Difficulty.OverallDifficulty} hp {source.Difficulty.DrainRate} lead {source.AudioLeadIn} countdown {source.Countdown} {source.CountdownOffset} epilepsy {source.EpilepsyWarning}");
    Console.WriteLine($"bookmarks {string.Join(',', source.Bookmarks)}");
    foreach (var pause in source.Breaks)
        Console.WriteLine($"break {pause.StartTime} {pause.EndTime}");
    // BMIR may start the first tempo earlier by whole measures, which changes nothing.
    var first = source.ControlPointInfo.TimingPoints.FirstOrDefault();
    foreach (var point in source.ControlPointInfo.TimingPoints)
        Console.WriteLine($"timing {(point == first ? "phase " + Phase(point) : Round(point.Time).ToString())} {Round(point.BeatLength)} {point.TimeSignature} omit {point.OmitFirstBarLine}");
    double? speed = null;
    var kiai = false;
    foreach (var point in source.ControlPointInfo.EffectPoints)
    {
        // BMIR writes explicit points which repeat the previous state.
        if (speed != null && Math.Abs(point.ScrollSpeed - speed.Value) < 1e-9 && point.KiaiMode == kiai)
            continue;
        Console.WriteLine($"effect {(first != null && point.Time <= first.Time ? "start" : Round(point.Time).ToString())} {Round(point.ScrollSpeed)} kiai {point.KiaiMode}");
        (speed, kiai) = (point.ScrollSpeed, point.KiaiMode);
    }
    foreach (var note in map.HitObjects.OrderBy(note => note.StartTime).ThenBy(note => note.Column))
    {
        var end = note is HoldNote hold ? hold.EndTime : -1;
        // osu!(lazer) reads the sample settings of a hold at its end, osu!(stable)
        // and OverKey at its start. BMIR follows the latter.
        var samples = note is HoldNote ? "hold" : string.Join(",", note.Samples.Select(Describe));
        Console.WriteLine($"note {note.Column} {note.StartTime} {end} [{samples}]");
    }
}

// Volumes are limited like in gameplay.
static string Describe(HitSampleInfo sample) => sample.LookupNames.First() + "@" + Math.Clamp(sample.Volume, 5, 100);

static string Fallback(string value, string other) => string.IsNullOrEmpty(value) ? other : value;

static double Phase(osu.Game.Beatmaps.ControlPoints.TimingControlPoint point)
{
    var measure = point.BeatLength * point.TimeSignature.Numerator;
    var phase = (point.Time % measure + measure) % measure;
    return measure - phase < 0.01 ? 0 : Math.Round(phase, 2);
}

static double Round(double value) => Math.Round(value, 6);
