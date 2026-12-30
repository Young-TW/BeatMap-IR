// Prints what OverKey reads from each chart and plays it perfectly.
#include <algorithm>
#include <cstdio>
#include <vector>

#include "hitsounds.h"
#include "map.h"
#include "play.h"
#include "scroll.h"

int main(int argc, char** argv) {
    // BMIR's capability tables are compared with this line.
    std::printf("supported keys");
    for (int keys = 1; keys <= 20; ++keys) {
        BeatmapHeader header;
        header.mode = 3;
        header.keyCount = keys;
        if (header.isSupported()) std::printf(" %d", keys);
    }
    std::printf("\n");
    for (int i = 1; i < argc; ++i) {
        const auto header = probeBeatmap(argv[i]);
        const auto info = loadBeatmapInfo(argv[i]);
        Beatmap map = loadBeatmap(argv[i]);
        std::printf("keys %d supported %d od %g\n", map.keyCount, header.isSupported(),
                    map.overallDifficulty);
        std::printf("text %s\nfiles %s|%s|%d\n", header.label().c_str(),
                    map.audioFilename.c_str(), info.backgroundFilename.c_str(), info.previewTimeMs);
        std::stable_sort(map.notes.begin(), map.notes.end(), [](const auto& a, const auto& b) {
            return a.startTime != b.startTime ? a.startTime < b.startTime : a.column < b.column;
        });
        const ScrollField scroll(map);
        const NotePositions positions(map.notes, scroll);
        const SampleFolder folder(std::filesystem::path(argv[i]).parent_path());
        std::vector<ScrollField::View> views;
        for (std::size_t n = 0; n < map.notes.size(); ++n) {
            const auto& note = map.notes[n];
            // Distance to the judgment line two seconds before the note.
            scroll.viewAt(note.startTime - 2000.0, views);
            const double distance =
                views[scroll.groupOf(note)].distance(positions.head[n]);
            std::printf("note %d %d %d distance %.2f", note.column, note.startTime, note.endTime,
                        distance);
            for (const auto& sample : folder.head(note.sound, map))
                std::printf(" %s@%d", sample.path.filename().string().c_str(), sample.volume);
            std::printf("\n");
        }

        PlaySession session(map.notes);
        struct Event {
            int time;
            bool press;
            int lane;
        };
        std::vector<Event> events;
        for (const auto& note : map.notes) {
            events.push_back({note.startTime, true, note.column});
            events.push_back({std::max(note.startTime, note.endTime), false, note.column});
        }
        // At equal times a hold is released before the next note is pressed.
        std::stable_sort(events.begin(), events.end(), [](const Event& a, const Event& b) {
            return a.time != b.time ? a.time < b.time : false;
        });
        for (const auto& event : events) {
            session.advance(event.time);
            if (event.press) session.press(event.lane, event.time);
            else session.release(event.lane, event.time);
        }
        session.advance(session.songEndMs() + 1000);
        std::printf("autoplay perfect %d miss %d accuracy %.2f\n", session.count(Judgment::Perfect),
                    session.count(Judgment::Miss), session.accuracy());
    }
}
