"""One program: synthesized audio, two difficulties, three games.

python demo.py dist
"""

import io
import math
import struct
import sys
import wave
from collections.abc import Iterable
from fractions import Fraction as F

from bmir import Asset, Chart, Osu, OverKeyQua, Quaver, Song, Sound, rows


def clicks(seconds: float, times: Iterable[float], rate: int = 44100) -> bytes:
    data = [0.0] * int(seconds * rate)
    for start in times:
        for i in range(2000):
            data[int(start * rate) + i] += 0.5 * math.sin(i * 0.12) * (1 - i / 2000)
    out = io.BytesIO()
    with wave.open(out, "wb") as file:
        file.setparams((1, 2, rate, 0, "NONE", ""))
        file.writeframes(b"".join(struct.pack("<h", int(x * 32767)) for x in data))
    return out.getvalue()


song = Song(
    title="Python Demo",
    artist="Composer",
    creator="Mapper",
    tags={"demo"},
    audio=Asset("audio.wav", clicks(16, [1 + i / 3 for i in range(40)])),
    bpm=180,
    offset_ms=1000,
    preview=8,
)
kick = Asset("kick.wav", clicks(0.1, [0]))
stairs = rows("x... .x.. ..x. ...x", step=F(1, 4))

hard = song.chart("4K Hard", keys=4, od=8, hp="7.5")
t = hard.place(0, stairs * 2 + stairs.mirror() * 2)
t = hard.place(t, stairs * 4)
hard.tap(t, lane=0, sound=Sound(samples=(kick, 80)))
hard.hold(t, lane=3, length=2)
for i in range(6):
    hard.tap(t + 2 + F(i, 3), lane=i % 4)
hard.mine(t + 5, lane=1)
hard.scroll(16, "1.5")
hard.kiai(8, 16)

wide = song.chart("7K Hard", keys=7, od=8)
wide.place(0, stairs.lanes([0, 2, 4, 6], keys=7) * 8)


def without_mines(chart: Chart) -> Chart:
    chart.notes = [note for note in chart.notes if note.kind != "mine"]
    return chart


if __name__ == "__main__":
    report = song.build(
        sys.argv[1],
        [
            Osu(adapt=without_mines),
            Quaver(),
            OverKeyQua(allow={"drop-mines"}),
        ],
        replace=True,
    )
    for output in report.outputs:
        print(output.path)
