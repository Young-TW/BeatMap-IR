// Prints what the official Quaver.API reads from each .qua file.
using Quaver.API.Enums;
using Quaver.API.Maps;
using Quaver.API.Maps.Structures;

foreach (var path in args)
{
    var map = Qua.Parse(path);
    var normalized = map.WithNormalizedSVs();
    Console.WriteLine($"keys {map.GetKeyCount()} scratch {map.HasScratchKey}");
    Console.WriteLine($"text {map.Title}|{map.Artist}|{map.Creator}|{map.DifficultyName}|{map.Source}|{map.Tags}");
    Console.WriteLine($"extra {map.Genre}|{map.Description?.Replace("\n", "\\n")}|{map.MapId}|{map.MapSetId}");
    Console.WriteLine($"files {map.AudioFile}|{map.BackgroundFile}|{map.BannerFile}|{map.SongPreviewTime}");
    foreach (var point in map.TimingPoints)
        Console.WriteLine($"timing {point.StartTime} {point.Bpm} {point.Signature} hidden {point.Hidden}");
    PrintTrack("default", normalized.InitialScrollVelocity, normalized.SliderVelocities, map.ScrollSpeedFactors);
    foreach (var (name, group) in map.TimingGroups.OrderBy(pair => pair.Key, StringComparer.Ordinal))
        if (name != Qua.DefaultScrollGroupId && group is ScrollGroup scroll && (name != Qua.GlobalScrollGroupId || scroll.ScrollVelocities.Count > 0))
            PrintTrack($"{name} {scroll.ColorRgb}", scroll.InitialScrollVelocity, scroll.ScrollVelocities, scroll.ScrollSpeedFactors);
    foreach (var note in map.HitObjects.OrderBy(note => note.StartTime).ThenBy(note => note.Lane))
    {
        var keySounds = string.Join(",", note.KeySounds.Select(sound => $"{sound.Sample}@{sound.Volume}"));
        Console.WriteLine($"note {note.Lane - 1} {note.StartTime} {(note.IsLongNote ? note.EndTime : -1)} {note.Type} [{note.HitSound}] [{keySounds}] layer {note.EditorLayer} group {note.TimingGroup}");
    }
    foreach (var sample in map.CustomAudioSamples)
        Console.WriteLine($"sample {sample.Path} {sample.UnaffectedByRate}");
    foreach (var effect in map.SoundEffects)
        Console.WriteLine($"effect {effect.StartTime} {effect.Sample} {effect.Volume}");
    foreach (var layer in map.EditorLayers)
        Console.WriteLine($"layer {layer.Name} {layer.Hidden} {layer.ColorRgb}");
    foreach (var bookmark in map.Bookmarks)
        Console.WriteLine($"bookmark {bookmark.StartTime} {bookmark.Note} {bookmark.ColorRgb}");
}

static void PrintTrack(string name, float initial, List<SliderVelocityInfo> velocities, List<ScrollSpeedFactorInfo> factors)
{
    Console.WriteLine($"scroll {name} initial {initial}");
    foreach (var point in velocities)
        Console.WriteLine($"  sv {point.StartTime} {point.Multiplier}");
    foreach (var point in factors)
        Console.WriteLine($"  factor {point.StartTime} {point.Multiplier}");
}
