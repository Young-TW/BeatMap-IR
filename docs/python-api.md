# Python 前端

`bmir` 套件讓一支 Python 程式產生一首歌的所有難度，並輸出成各遊戲可直接匯入的檔案。支援 Python 3.11 以上的 Linux 與 macOS。

第 1–6 節是使用說明，其中的 `python` 程式碼區塊會依序在測試中執行。第 7 節說明實作。

尚未發布到 PyPI 前，從 repo 安裝（需要 Rust）：

```bash
pip install ./python
```

## 1. 開始

```python
from fractions import Fraction as F

from bmir import Osu, Quaver, Song, rows

song = Song(
    title="Example", artist="Composer", creator="Mapper",
    audio="audio.ogg", bpm=180, offset_ms=120, preview=32,
)
stairs = rows("x... .x.. ..x. ...x", step=F(1, 4))

chart = song.chart("4K Hard", keys=4, od=8)
end = chart.place(0, stairs * 4 + stairs.mirror() * 4)
chart.hold(end, lane=0, length=2)

song.build("dist", [Osu(), Quaver()])
```

```text
dist/
  bmir-build.json        # 內容與檔案清單
  osu-mania-v14.osz
  quaver-v1.qp
```

[`python/examples/demo.py`](../python/examples/demo.py) 是完整範例，連音訊都由程式合成。

## 2. 數值與時間

位置預設是**拍點**，從 0 開始，可以是負數。數值接受：

| 寫法 | 說明 |
| --- | --- |
| `3`、`Fraction(1, 3)`、`Decimal("1.25")` | 精確值 |
| `"3"`、`"1.25"`、`"3/4"` | 精確值 |
| `0.25`、`174.5` | 分母不超過 4096 的二進位小數 |
| `1/3`、`128.03` | **錯誤**：`float` 已經捨入，改用 `F(1, 3)` 或 `"128.03"` |

絕對時間用 `ms()` 或 `us()`。它們接受任何有限的 `float`，因為量測到的時間本來就不精確：

```python
from bmir import ms

chart.tap(ms(12345.678), lane=2)
```

`Chart` 的方法都接受絕對時間，只有 `place` 例外；`Pattern` 也只能用拍點，因為樂句必須能搬移與縮放。

所有拍點保留為分數，輸出時才捨入到 1 µs，剛好一半時往正方向。

## 3. 歌曲與譜面

### 3.1 `Song`

所有參數都必須具名。必填：`title`、`artist`、`creator`、`audio`、`bpm`。測試譜面可以明確寫 `audio=None`。

| 可選參數 | 說明 |
| --- | --- |
| `offset_ms` | 第 0 拍在音訊中的時間 |
| `meter` | 每小節拍數，預設 4 |
| `preview` | 試聽起點 |
| `background`、`banner`、`video`、`video_start` | 圖片與影片 |
| `title_unicode`、`artist_unicode`、`source`、`tags`、`genre`、`description`、`map_set_id` | 其他資訊；`tags` 可以是集合或以空白分隔的字串 |
| `bank_files` | 依檔名尋找的遊戲音效，例如 `soft-hitclap2.wav` |
| `root` | 檔案路徑的起點，預設為目前目錄 |

### 3.2 `song.timeline`

同一首歌的所有難度共用。在同一拍再次設定會取代舊值。

```python
song.timeline.bpm(64, "200.5")
song.timeline.meter(64, 3)

song.timeline.time(1)                 # Time(us=453333)
song.timeline.beat(ms(453.333))       # time 的反函數
song.timeline.snap(ms(290), 4)        # 最接近的 1/4 拍：Fraction(1, 2)
```

`snap` 適合把音訊分析得到的時間變成拍點。

第 0 拍之前有音符時，需要更早的 BPM：`song.timeline.bpm(-4, 180)`。第 0 拍仍然在 `offset_ms`。

### 3.3 `Chart`

`song.chart(difficulty, keys, *, od, hp, stages, scratch, map_id)` 新增一個難度。lane 從 0 開始，由左至右。

```python
chart = song.chart("7K Special", keys=7, od="8.5", hp=7)

chart.tap(0, lane=0)
chart.hold(0, lane=1, length=2)
chart.hold(4, lane=1, end=ms(3000))
chart.mine(4, lane=3)
chart.mine(5, lane=3, length=1)       # 持續有效的地雷
```

這些方法都接受 `sound`、`group` 與 `layer`，並回傳 `Note`。`chart.notes` 是一般的 list，可以自由過濾或改寫；`Note` 不可變，用 `dataclasses.replace` 修改：

```python
from dataclasses import replace

chart.notes = [replace(note, lane=6 - note.lane) for note in chart.notes]
```

捲動倍率不受 BPM 影響，1 是第一個 BPM 的速度：

```python
chart.scroll(16, "3/2")
chart.scroll(20, 0)                   # 停止；負值是反向
chart.scroll(21, 1)
chart.speed(24, 1)                    # 縮放可見距離，到下一點之間線性變化
chart.speed(28, 2)

slow = chart.scroll_group("slow", initial="1/2")
slow.scroll(32, 1)
chart.tap(32, lane=0, group="slow")
chart.global_scroll.scroll(40, 1)     # 併入所有群組
```

完全沒有設定捲動時，使用遊戲的預設行為，速度會隨 BPM 改變。`chart.clear_scroll()` 移除所有捲動。

| 其他方法與屬性 | 說明 |
| --- | --- |
| `kiai(start, end)`、`break_(start, end)` | 高潮與休息段落 |
| `barlines(at, "omit_first" 或 "hide_all")` | 隱藏從 `at` 開始的 BPM 或拍號段落的小節線 |
| `play_sound(at, sample)` | 在固定時間播放聲音 |
| `bookmark(at, note, color)`、`layer(name, hidden=, color=)` | 編輯器資料 |
| `lead_in_ms`、`countdown`、`countdown_offset`、`epilepsy_warning` | 開場設定 |
| `extensions` | 原始 BMIR extension，例如 `osu:storyboard` |
| `copy()` | 獨立副本，包含自己的 timeline |
| `to_bmir()` | 驗證並回傳 `.bmir` 內容，格式和 `bmir import` 相同 |

## 4. 樂句

`Pattern` 不可變，有固定的長度與鍵數。

```python
from bmir import Note, Pattern, rest

phrase = rows(
    """
    [..x      # 第 0 軌開始長押
    |.x.
    ]..m      # 長押結束，第 3 軌是地雷
    """,
    step="1/2",
)
```

符號和 [`.bmdsl`](dsl.md) 相同：`.` 空、`x` 單點、`m` 地雷、`[` 長押開始、`]` 長押結束、`|` 長押中（可省略）。各列以空白或換行分隔。長押必須在同一個 `rows` 內結束；更長的長押用 `chart.hold`。

| 運算 | 結果 |
| --- | --- |
| `a + b` | 接續 |
| `a * 4` | 重複 |
| `a \| b` | 疊加，長度取較長者 |
| `a.shift(beats)` | 在樂句內移動音符，長度不變 |
| `a.stretch("1/2")` | 縮放時間與長度 |
| `a.mirror()` | 左右翻轉 |
| `a.lanes([0, 2, 4, 6], keys=7)` | 第 i 軌移到第 `map[i]` 軌 |
| `a.map(fn)` | 逐一改寫音符，回傳 `None` 表示移除 |
| `rest(beats, keys)` | 沒有音符的樂句 |

`chart.place(at, pattern)` 回傳樂句結束的拍點，方便接著寫：

```python
import random

rng = random.Random(7)                # 固定種子，輸出可以重現
stream = Pattern([Note("tap", F(i, 4), rng.randrange(4)) for i in range(0, 32, 2)], 8, keys=4)

four = song.chart("4K Easy", keys=4)
t = four.place(0, phrase)
t = four.place(t, rest(1, 4) + stream)
```

## 5. 音效與檔案

檔案參數接受相對於 `Song.root` 的路徑，或在記憶體中產生的 `Asset(name, data)`：

```python
from bmir import Asset, Sample, Sound, SoundBank

kick = Asset("kick.wav", b"...")      # 真正的 WAV 內容

four.tap(t, 0, sound=Sound("clap"))
four.tap(t + 1, 0, sound=Sound(samples=(kick, 80)))
four.tap(t + 2, 0, sound=Sound({"whistle", "finish"}, SoundBank("soft", index=2)))
four.play_sound(t + 3, Sample(kick, volume=50, unaffected_by_rate=True))
```

相同的檔案只會存一份。檔案必須在 `root` 之內，且輸出後檔名不能重複。

## 6. 輸出

### 6.1 Target

| Python | Target ID | 輸出 |
| --- | --- | --- |
| `Osu()` | `osu-mania-v14` | `.osz` |
| `OsuDual()` | `osu-mania-dual-v14` | `.osz` |
| `Quaver()` | `quaver-v1` | `.qp` |
| `OverKeyOsu()` | `overkey-osu-v1` | `.osz` |
| `OverKeyQua()` | `overkey-qua-v1` | `.qp` |
| `Bmir()` | `bmir` | `.bmir` 與檔案的目錄 |

各遊戲支援的內容見 [README](../README.md#支援的-target)，程式中可以用 `Quaver().info` 取得。

### 6.2 遊戲不支援的內容

會改變遊玩內容的差異預設是錯誤，有兩種處理方式：

- `allow` 允許直接刪除或限制：`"drop-mines"`、`"drop-scroll"`、`"clamp-scroll"`。
- `adapt` 是一個函式，改寫該 target 專用的副本，因此可以換成仍然好玩的內容。必須回傳譜面，或回傳 `SKIP` 表示不輸出這個難度。

```python
from bmir import SKIP, OverKeyQua


def mines_to_taps(chart):
    chart.notes = [
        Note("tap", note.at, note.lane) if note.kind == "mine" else note
        for note in chart.notes
    ]
    return chart


def without_special(chart):
    return SKIP if chart.difficulty == "7K Special" else mines_to_taps(chart)


targets = [
    Osu(adapt=without_special),
    Quaver(),
    OverKeyQua(allow={"drop-mines"}),
]
```

| 差異 | 做法 |
| --- | --- |
| osu／OverKey 沒有地雷 | `allow` 刪除，或用 `adapt` 改寫 |
| osu 沒有停止、反向與群組捲動 | `allow` 刪除全部捲動或限制倍率，或用 `adapt` 呼叫 `clear_scroll()` 後重寫 |
| Quaver 只有 3 或 4 拍 | 用 `adapt` 改寫 `chart.timeline.meter` |
| 11 鍵以上 | `Osu` 用 `adapt` 略過，另外輸出 `OsuDual` |

難度、kiai、音效等不影響音符的內容若無法保存，仍會成功輸出，但會列在報告中。

### 6.3 `build` 與 `check`

```python
problems = song.check(targets)        # 只檢查，不讀寫檔案
report = song.build("songs", targets, replace=True)

for output in report.outputs:
    print(output.path, [chart.file for chart in output.charts], output.skipped)
```

- 任何難度或遊戲失敗時，不會產生輸出目錄。所有譜面錯誤會一次列完。
- 輸出目錄已存在時失敗。`replace=True` 只取代**先前的建置結果**：目錄內有任何不在 `bmir-build.json` 清單中，或內容被改過的檔案，就會拒絕。
- `archive=False` 輸出目錄而不是壓縮檔。
- 相同的輸入與版本產生逐 byte 相同的輸出。

`BuildReport` 有 `path`、`outputs` 與 `diagnostics`。每個 output 的 `charts` 列出檔名、`losses`（實際無法保存的內容與相關音符）和 `quantization`（因遊戲精度而捨入的數值數量）。也可以用 `report["quaver-v1"]` 取得單一 target。

### 6.4 錯誤

參數有誤時立刻拋出 `ValueError` 或 `TypeError`。需要整張譜面才能判斷的問題以 `BuildError` 回報，並指出放置音符的那一行：

```text
bmir.build.BuildError: 1 error(s)
E_TARGET_OBJECT_KIND  osu-mania-v14 / 4K Hard
  demo.py:49  mine, beat 13, lane 1 (5.333 s)
  mine object 41 is not supported and DropMines was not allowed
```

```python
from bmir import BuildError

try:
    song.build("strict", [Osu()])
except BuildError as error:
    for found in error.errors:
        print(found.code, found.chart, found.where, found.note)
```

`Diagnostic` 的欄位為 `severity`、`code`、`message`、`target`、`chart`、`note`、`related`、`time`、`path` 與 `where`。程式應依 `code` 判斷，`message` 的文字可能改變。

## 7. 實作

```text
python/bmir/            拍點、樂句與譜面，全部是 Python
      │ BMIR JSON
crates/bmir-python/     PyO3 薄層：bmir._native
crates/bmir-bundle/     驗證、輸出、封裝與發布，和 CLI 共用
```

- **跨越邊界的只有 BMIR JSON 與帶版號的結果 JSON。** 這是已有 schema 與測試資料的介面，Python 不另外鏡像 Rust 型別。
- 譜面規則一律由 Rust 判斷。Python 只重複了拍點換算與列符號，並以測試固定：`tests/test_conformance.py` 要求和 `.bmdsl` 編譯器逐 byte 相同，包含隨機產生的譜面。
- ObjectId 依（時間、lane、加入順序）從 1 編號，因此能把診斷對應回 `Note`。
- 內容能以 v1.0 表示時輸出 v1.0，否則使用 v1.1 的 `features`。
- `replace` 以原子交換（`RENAME_EXCHANGE`／`RENAME_SWAP`）完成，交換前會再檢查一次舊目錄。
- 原生模組使用 `abi3-py311`，每個平台一個 wheel，不支援 free-threaded Python。
- `interop/run.sh` 以三款遊戲自己的程式碼讀取 `demo.py` 的輸出，並和已核對的內容比較。

推送 `python-v*` tag 會由 `.github/workflows/python-release.yml` 建置並發布到 PyPI；第一次發布前，必須先在 PyPI 將該 workflow 設為 trusted publisher。

不包含：自動作譜、難度計算、音訊編解碼、匯入既有的 `.osu`／`.qua`，以及 Windows 上的 `build`。
