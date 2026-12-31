# Python 前端 API 設計

狀態：**設計，尚未實作**。第 10 節列出已用原型確認的假設，第 11 節是已決定的事項。

## 1. 目標

一支 Python 程式就能產生一首歌的所有難度，並輸出成各遊戲可直接匯入的檔案。使用者不需要另外寫 `.bmdsl`、呼叫 CLI 或手動複製音檔。

- 用拍點寫譜，精確度與 `.bmdsl` 相同。
- 迴圈、函式、亂數與音訊分析直接用 Python，不另外發明語法。
- 遊戲之間的差異必須明確處理，不靜默刪除內容。
- 錯誤指出是哪一行 Python 造成的。

不包含：自動作譜演算法、難度計算、音訊解碼與編碼、編輯既有的 `.osu`／`.qua`（見第 9 節）。

## 2. 範例

這支程式連音訊都自行合成，產生兩個難度，輸出給三款遊戲：

```python
import io, math, struct, sys, wave
from fractions import Fraction as F

from bmir import Asset, Osu, OverKeyQua, Quaver, Song, Sound, rows


def clicks(seconds, times, rate=44100):
    data = [0.0] * int(seconds * rate)
    for start in times:
        for i in range(2000):
            data[int(start * rate) + i] += 0.5 * math.sin(i * 0.12) * (1 - i / 2000)
    out = io.BytesIO()
    with wave.open(out, "wb") as f:
        f.setparams((1, 2, rate, 0, "NONE", ""))
        f.writeframes(b"".join(struct.pack("<h", int(x * 32767)) for x in data))
    return out.getvalue()


song = Song(
    title="Python Demo", artist="Composer", creator="Mapper", tags={"demo"},
    audio=Asset("audio.wav", clicks(16, [1 + i / 3 for i in range(40)])),
    bpm=180, offset_ms=1000, preview=8,
)
kick = Asset("kick.wav", clicks(0.1, [0]))
stairs = rows("x... .x.. ..x. ...x", step=F(1, 4))

hard = song.chart("4K Hard", keys=4, od=8, hp="7.5")
t = hard.place(0, stairs * 2 + stairs.mirror() * 2)
t = hard.place(t, stairs * 4)
hard.tap(t, lane=0, sound=Sound(samples=((kick, 80),)))
hard.hold(t, lane=3, length=2)
for i in range(6):
    hard.tap(t + 2 + F(i, 3), lane=i % 4)
hard.mine(t + 5, lane=1)
hard.scroll(16, "1.5")
hard.kiai(8, 16)

wide = song.chart("7K Hard", keys=7, od=8)
wide.place(0, stairs.lanes([0, 2, 4, 6], keys=7) * 8)


def without_mines(chart):
    chart.notes = [note for note in chart.notes if note.kind != "mine"]
    return chart


song.build(sys.argv[1], [
    Osu(adapt=without_mines),
    Quaver(),
    OverKeyQua(allow={"drop-mines"}),
])
```

輸出：

```text
dist/
  bmir-build.json        # 建置報告與檔案清單
  osu-mania-v14.osz
  quaver-v1.qp
  overkey-qua-v1.qp
```

## 3. 架構

```text
Song / Chart / Pattern     純 Python：拍點、樂句、內容
        │ lower：Fraction → 1 µs，只捨入一次
        ▼
   canonical 前的 BMIR JSON（bytes）
        │ bmir._native（PyO3）
        ▼
   validate → target lowering → 發布      既有的 Rust 程式碼
```

**跨越邊界的只有 BMIR JSON。** 不為每個 Rust 型別建立 Python class，理由：

- 這是已有版號、schema 與測試資料的介面，不會多出第二份契約。
- Python 端可用無上限的 `Fraction`，`i128` 只在輸出時檢查。
- 核心增加欄位時，原生模組不必改動。

不採用以 subprocess 呼叫 `bmir` 執行檔：使用者得自行安裝並對齊版本，而且多張譜面一起編譯時，診斷只在訊息文字中標示來源，無法可靠對應回音符。

Python 端只做兩件 Rust 也會做的事：拍點換算，以及解析列符號。兩者以第 8 節的一致性測試固定。其他規則一律由 Rust 判定，不在 Python 重寫。

## 4. 數值與時間

```python
Beat = int | Fraction | Decimal | str | float
Position = Beat | Time

ms(value) -> Time        # 音訊中的絕對毫秒，四捨五入到 1 µs
us(value: int) -> Time
```

- 字串接受 `"3"`、`"1.25"`、`"3/4"`。
- **`float` 只接受分母不超過 4096 的二進位小數。** `0.25` 與 `174.5` 可以；`1/3` 與 `128.03` 會立刻失敗，並提示改用 `Fraction(1, 3)` 或 `"128.03"`。這避免 Python 的除法悄悄帶入誤差。
- `ms()` 接受任何有限的 `float`，因為音訊分析的結果本來就是量測值。
- `Time` 可用於 `Chart` 的所有位置參數，但不能用在 `Pattern` 內，因為樂句必須能搬移與縮放。
- `bool`、NaN 與無限大一律拒絕。

所有拍點都保留為 `Fraction`，輸出時才以 `floor(x + 1/2)` 捨入一次。

## 5. 內容 API

### 5.1 `Song`

```python
Song(*, title, artist, creator, audio, bpm,
     offset_ms=0, meter=4, preview=None, background=None,
     title_unicode=None, artist_unicode=None, source="", tags=(),
     genre=None, description=None, banner=None, video=None, root=".")

song.timeline: Timeline
song.charts: list[Chart]
song.chart(difficulty, keys, *, od=None, hp=None, stages=(), scratch=None) -> Chart
song.check(targets) -> list[Diagnostic]
song.build(dest, targets, *, archive=True, replace=False) -> BuildReport
```

`audio` 必填。測試譜面可以明確傳入 `None`，但不會因為忘記填寫而產生無聲的譜面。

### 5.2 `Timeline`

同一首歌的所有難度共用一份：

```python
timeline.bpm(beat, value)
timeline.meter(beat, count)
timeline.time(beat) -> Time
timeline.beat(time) -> Fraction                 # 精確反函數
timeline.snap(time, divisor=4) -> Fraction      # 最接近的 1/divisor 拍
```

`offset_ms` 是第 0 拍的時間。`snap` 用來把音訊分析得到的 onset 變成拍點：

```python
for onset in onsets_ms:
    chart.tap(song.timeline.snap(ms(onset)), lane=pick_lane())
```

### 5.3 `Chart`

```python
chart.tap(at, lane, *, sound=None, group=None, layer=None) -> Note
chart.hold(at, lane, length=None, *, end=None, ...) -> Note
chart.mine(at, lane, length=None, *, end=None, ...) -> Note
chart.place(at, pattern) -> Fraction            # 回傳樂句結束的拍點
chart.notes: list[Note]                         # 可直接過濾或改寫
```

`length` 與 `end` 只能擇一；`at` 是 `Time` 時必須用 `end`。`Note` 是不可變的 dataclass，用 `dataclasses.replace` 修改。

捲動：

```python
chart.scroll(at, multiplier)                    # 可為 0 或負值
chart.speed(at, factor)                         # 線性內插
slow = chart.scroll_group("slow", initial="1/2")
slow.scroll(at, multiplier)
chart.tap(8, 0, group="slow")
chart.global_scroll.scroll(at, multiplier)
```

倍率不受 BPM 影響，1 是第一個 BPM 的速度，與 `.bmdsl` 相同。沒有呼叫任何捲動方法時輸出 `scroll: null`。內容能用 v1.0 `ScrollMap` 表示時就使用它，否則使用 `features.scroll`；使用者不需要知道版本差異。

其他：

```python
chart.kiai(start, end)
chart.break_(start, end)
chart.barlines(at, "omit_first" | "hide_all")
chart.play_sound(at, asset, volume=100)
chart.bookmark(at, note=None, color=None)
chart.layer(name, hidden=False, color=None)
chart.extensions: dict[str, JSON]               # 例如 "osu:storyboard"
chart.copy() -> Chart                           # 含獨立的 timeline
chart.to_bmir() -> bytes                        # canonical .bmir
```

`lead_in_ms`、`countdown` 與 `epilepsy_warning` 是 `Chart` 的屬性。

### 5.4 `Pattern`

不可變的樂句，位置從 0 開始，有固定的 `length` 與 `keys`：

```python
rows(text, step=1) -> Pattern                   # 符號與 .bmdsl 相同
rest(beats, keys) -> Pattern
Pattern(notes, length, keys)                    # 由程式產生

a + b            # 接續
a * 4            # 重複
a | b            # 疊加，長度取較長者
a.shift(beats)
a.stretch("1/2") # 縮放時間
a.mirror()
a.lanes([0, 2, 4, 6], keys=7)                   # 第 i 軌移到 map[i]
a.map(fn)        # fn(Note) -> Note | None；None 表示移除
```

- `rows` 以空白或換行分隔各列，`#` 之後是註解。
- 和 `.bmdsl` 不同，長押必須在同一個樂句內結束，否則 `+`、`*` 的意義會不明確。跨樂句的長押用 `chart.hold`。
- 放入鍵數不同的 `Chart` 是錯誤，必須先用 `lanes` 明確對應。

套件不提供亂數函式。需要時使用 `random.Random(seed)`，輸出就能重現。

### 5.5 音效與資產

```python
Asset(name, data: bytes)                        # 記憶體中的檔案
Sound(flags=frozenset(), bank=None, samples=()) # samples: (asset, volume)
```

所有資產參數都接受 `Asset` 或相對於 `Song.root` 的路徑字串。取樣索引由套件分配，相同資產只存一份。依音效庫檔名尋找的檔案以 `song.bank_files` 列出。

路徑檢查、symlink 限制與檔名衝突由既有的發布程式處理；`Asset` 的名稱遵守相同規則，與 `root` 下的檔案同名時報錯。

## 6. 多遊戲輸出

### 6.1 Target

| Python | Target ID | 壓縮檔 |
| --- | --- | --- |
| `Osu()` | `osu-mania-v14` | `.osz` |
| `OsuDual()` | `osu-mania-dual-v14` | `.osz` |
| `Quaver()` | `quaver-v1` | `.qp` |
| `OverKeyOsu()` | `overkey-osu-v1` | `.osz` |
| `OverKeyQua()` | `overkey-qua-v1` | `.qp` |
| `Bmir()` | 無 | 不壓縮；`.bmir` 與資產的目錄 |

共同參數：

- `allow={"drop-mines", "drop-scroll", "clamp-scroll"}`：允許後端造成的損失，意義與 CLI 相同。
- `adapt=fn`：`fn(Chart) -> Chart | None`，在輸出前改寫**這個 target 專用的副本**。回傳 `None` 表示這個難度不輸出到此 target。

能力資料來自 Rust：`Quaver().info` 的內容和 `bmir targets --json` 相同，Python 不另外維護能力表。

### 6.2 該用 `allow` 還是 `adapt`

後端只能刪除或限制內容。若要保持可玩性，應該用 `adapt` 決定替代方案：

| 差異 | `allow` | `adapt` 可以做的事 |
| --- | --- | --- |
| osu／OverKey 沒有地雷 | 刪除 | 改成 tap，或重新配置該段 |
| osu 沒有停止與反向捲動 | 刪除全部捲動，或限制在 0.01–10 | 換成一組正向捲動 |
| Quaver 只有 3／4 拍 | 無法允許 | 改寫副本的 `chart.timeline.meter` |
| 7K+1 的 scratch | 不需要；lane 仍在，標記會列入報告 | 移除該軌，改成 7K |
| 16K 不能進單舞台 osu | 無法允許 | 回傳 `None`，另外用 `OsuDual()` |

### 6.3 `build` 的保證

1. 先在記憶體中完成所有難度與 target。任何錯誤都會一次收集完，以 `BuildError` 回報，不寫入任何檔案。
2. 全部成功後寫入同層的 staging 目錄，驗證後一次更名成 `dest`。不會出現只有部分遊戲完成的 `dest`。
3. `dest` 已存在時失敗，與 CLI 相同。
4. `replace=True` 讓同一支程式可以反覆執行：只有當 `dest` 內含 `bmir-build.json`，且目錄內容和其中的檔案清單完全一致時，才以原子交換取代。使用者放進去或改過的檔案不會被刪除，而是報錯。
5. 某個 target 的所有難度都被 `adapt` 略過時是錯誤。

相同的輸入與套件版本產生逐 byte 相同的輸出；報告不含時間戳記或絕對路徑。

## 7. 錯誤與報告

參數本身有問題時，在該行立刻拋出 `ValueError` 或 `TypeError`。需要整張譜面才能判定的問題由 `BuildError.diagnostics` 一次列出：

```text
E_TARGET_OBJECT_KIND  osu-mania-v14 / 4K Hard
  demo.py:34  mine, beat 13, lane 1 (5.333 s)
  target osu-mania-v14 does not support mines
```

```python
class Diagnostic:
    severity: "error" | "warning" | "info"
    code: str                 # 穩定，程式應依此判斷
    message: str
    target: str | None
    chart: str | None
    note: Note | None
    where: str | None         # "demo.py:34"
```

每個音符記錄呼叫 `tap`／`hold`／`mine`／`place` 的檔名與行號，不參與相等比較。ObjectId 在輸出時依 `(時間, lane, 加入順序)` 從 1 編號，與 `.bmdsl` 一致；`Chart` 保留編號到音符的對照表來還原診斷。

`BuildReport` 依 target 列出輸出路徑、略過的難度、實際損失、量化統計與警告。

## 8. 實作

### 8.1 檔案配置

```text
crates/bmir-bundle/        從 bmir-cli 移出：target 清單、診斷與報告 JSON、發布與壓縮
crates/bmir-python/        PyO3 薄層，產生 bmir._native
python/
  pyproject.toml           maturin；套件名 bmir
  bmir/                    純 Python，附型別標註與 py.typed
  tests/
```

`bmir-cli` 改為使用 `bmir-bundle`，行為與錯誤碼不變。`bmir-bundle` 需要新增兩項能力：來自記憶體的資產，以及 `replace` 的原子交換。

### 8.2 原生邊界

```python
def targets() -> str: ...
def canonical(chart: bytes) -> tuple[bytes | None, str]: ...
def check(chart: bytes, target: str, options: str) -> str: ...
def build(dest: str, root: str, plan: str, charts: list[bytes],
          assets: dict[str, bytes], replace: bool) -> str: ...
```

- 字串都是帶版號的 JSON，沿用 CLI 的 diagnostics 格式。
- 每筆診斷都帶有譜面索引與 target，不需要解析訊息文字。
- 譜面錯誤放在回傳值；例外只用於內部錯誤。
- 執行期間釋放 GIL。

支援 Python 3.11 以上，使用 `abi3-py311`，每個平台一個 wheel。

### 8.3 測試

- **與 `.bmdsl` 一致**：同一份內容以兩種方式撰寫，canonical `.bmir` 必須逐 byte 相同，涵蓋變速、三連音、負拍點與小數 offset。
- 拍點換算以 property test 檢查單調性，以及 `beat(time(b))` 的誤差不超過捨入量。
- 每個公開方法至少有一個案例通過所有宣告支援的 target。
- `interop/run.sh` 增加第 2 節的範例，由遊戲自己的程式碼讀取輸出。
- `build` 失敗、競爭與 `replace` 拒絕時，檔案系統維持原狀。

## 9. 實作順序

1. 抽出 `bmir-bundle`，CLI 測試全部維持通過。
2. `Song`、`Timeline`、`Chart`、`Pattern` 的音符部分，加上 `to_bmir` 與一致性測試。
3. `_native`、`check`、`build` 與診斷對應。完成後第 2 節的範例除了捲動、kiai 與音效以外都能執行。
4. 捲動、音效、presentation、editor 與 extensions。
5. wheel、CI 與 PyPI 發布。

之後再考慮 `Chart.load("x.osu")`。匯入的譜面只有絕對時間，會成為 `Time` 位置的音符，現有 API 不需改變。

## 10. 已確認的假設

以 repo 外的拋棄式原型確認（macOS arm64、Python 3.15、PyO3 0.30.1、目前的 `bmir` release build）：

| 假設 | 結果 |
| --- | --- |
| 第 2 節的程式能輸出到三款遊戲 | 每個 target 都產生兩個難度與兩個音檔 |
| Python lowering 與 `.bmdsl` 一致 | 164 個音符，含變速、三連音與小數 offset，canonical 輸出逐 byte 相同 |
| JSON 邊界夠快 | 5 萬個音符：放置 0.19 秒，轉成 JSON 0.44 秒，Rust 驗證 0.10 秒 |
| PyO3 可保留 `unsafe_code = "forbid"` | 可編譯並從 Python 載入；最低 Rust 版本同為 1.85 |
| 原子目錄交換可用 | 現有的 `rustix` 在 Linux 與 macOS 都提供 `EXCHANGE`；尚未實際執行 |

這裡的「輸出成功」是指通過 BMIR 的檢查，尚未在遊戲中試玩。原型以 CLI 編譯，沒有經過第 8.2 節的邊界。

## 11. 已決定

1. **Windows** 暫不支援。`build` 在 Windows 回報不支援，`check` 與 `to_bmir` 仍可使用。
2. **授權** 沿用 `AGPL-3.0-only`。
3. **套件名稱** 為 `bmir`；2026-12-31 查詢時在 PyPI 上尚未被使用。
