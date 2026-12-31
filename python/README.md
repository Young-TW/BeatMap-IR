# bmir

用 Python 寫音遊譜面，一次輸出給 osu!mania、Quaver 與 OverKey。

```python
from fractions import Fraction as F

from bmir import Osu, Quaver, Song, rows

song = Song(
    title="Example",
    artist="Composer",
    creator="Mapper",
    audio="audio.ogg",
    bpm=180,
    offset_ms=120,
)
stairs = rows("x... .x.. ..x. ...x", step=F(1, 4))

chart = song.chart("4K Hard", keys=4, od=8)
end = chart.place(0, stairs * 4 + stairs.mirror() * 4)
chart.hold(end, lane=0, length=2)

song.build("dist", [Osu(), Quaver()])
```

`dist/` 會包含 `osu-mania-v14.osz` 與 `quaver-v1.qp`，可以直接匯入遊戲。

- 拍點以分數精確計算，不累積誤差。
- 遊戲不支援的內容不會被悄悄刪除，錯誤會指出是哪一行 Python。
- 任何一款遊戲失敗時，不寫入任何檔案。

需要 Python 3.11 以上，支援 Linux 與 macOS。

- [使用說明與 API](https://github.com/Young-TW/BeatMap-IR/blob/master/docs/python-api.md)
- [完整範例](https://github.com/Young-TW/BeatMap-IR/blob/master/python/examples/demo.py)：連音訊都由程式合成

## 開發

需要 Rust 與 [uv](https://docs.astral.sh/uv/)。在 `python/` 下執行：

```bash
uv sync
uv run ruff format --check . && uv run ruff check . && uv run mypy
uv run pytest
```

修改 Rust 程式碼後，`uv sync` 會重新編譯原生模組。

授權：`AGPL-3.0-only`
