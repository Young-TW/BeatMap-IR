# BMIR v1 target lowering 規格

本文件描述設計基準日 **2026-12-19** 的三個後端。表中的「初版支援」是本專案第一個可測試 emitter 的承諾範圍，不是宣稱遊戲永遠不能支援更多功能；能力常數與測試需隨實際支援版本調整。

## 1. Target contract

每個後端必須提供：

1. 穩定名稱與版本／profile，例如 `osu-mania-v14`、`quaver-v1`、`overkey-osu-v1`。
2. 靜態能力描述：key-count predicate、支援物件、時間精度、scroll、metadata 與輸出副檔名。
3. 動態 `check`：某些限制必須看整張圖，例如 meter、負時間、空譜面、同時間控制點順序。
4. `emit`：先完成 core validation、capability checking、target quantization 與量化後 validation，成功時才回傳完整輸出檔及 warnings。
5. 可重現輸出：相同 Chart、options、backend version 必產生相同 bytes。
6. 不得讀寫任意 filesystem path；emitter 回傳虛擬相對輸出檔，CLI／caller 才處理資產複製與實際落盤。

Target capability 不只是 `bool supports_sv`。例如 OverKey 可以解析 `.osu`，但不代表它實作該格式的所有視覺效果；Quaver `.qua` 可以有 timing group，也不代表 BMIR v1 全域模型能表達任意 group 配置。

## 2. 初版能力矩陣

| 能力 | osu!mania `.osu` | Quaver `.qua` | OverKey compatibility |
|---|---|---|---|
| 初版 key count | 1–10 single-stage | 1–10，不啟用 scratch | 4–7 |
| 超過範圍的 IR | 預設錯誤；日後新增 dual profile | 預設錯誤；不自動加／拆 scratch | 預設錯誤 |
| Tap / Hold | 原生 | 原生 | 原生，透過 `.osu` |
| Mine | 無共通語義，預設錯誤 | `Type: Mine` | 預設錯誤 |
| 判定時間 | 整數 ms | 整數 ms | 整數 ms |
| BPM／meter | Uninherited TimingPoint | TimingPoint | 寫入 `.osu`，但依 OverKey profile 驗證支援程度 |
| 明確全域正向 step ScrollMap | BPM-compensated inherited points | normalized SV | 目前核心沒有 SV，預設拒絕非平凡明確 scroll |
| `scroll: null` | 原生預設 SV 1，速度可隨 BPM | 原生預設 denormalized 行為 | 原生固定捲動行為 |
| 多 scroll group／SSF／stop／reverse | 不屬於 BMIR v1 | 不屬於 BMIR v1 | 不屬於 BMIR v1 |
| Hitsound 全保真 | 非 v1 核心，先輸出預設 | 非 v1 核心，先輸出預設 | 非 v1 核心 |

補充：

- osu!(lazer) 目前還定義雙欄位舞台，但初版先保證 single-stage 1–10。dual-stage 需要明確的 stage 排列與 stable／lazer compatibility profile，不能只把 `CircleSize` 寫大就視為測試通過。
- Quaver API 目前定義 `Keys1` 至 `Keys10`，另有 `HasScratchKey`。初版僅對應無 scratch 的 1–10，不將一般 lane 偷偷指定成 scratch。
- OverKey 初版沒有獨立譜面副檔名，後端是 **輸出其實際支援子集的 `.osu` compatibility profile**，共用 osu encoder 的純格式元件但做更嚴格檢查。它不是假稱 OverKey 已能直接載入 `.bmir`。
- Mine 在 Quaver 是有效物件，但在 osu／OverKey 譜面中刪掉它會改變遊玩內容，所以必須顯示 opt-in。
- Empty Chart 是合法 IR，但初版三個 playable profile 都回報 `E_TARGET_EMPTY_CHART`。Quaver 官方 `Qua.Validate()` 本就拒絕無 HitObjects；其他 target 若日後需要空測試譜面，另以明確的 non-playable／test profile 開放，不影響核心格式。

## 3. 共同 time lowering

### 3.1 Playable object 與 preview：整數毫秒

三個首批 target 的 **HitObject head／tail** 都落在整數毫秒欄位，preview 也是整數毫秒。IR 時間 `t_us` 對這些欄位依下列規則轉換：

```text
t_ms = floor((t_us + 500) / 1000)
```

除法以數學 floor 定義，不是 Rust 對負數向零截斷。此規則是「無條位進位到最近毫秒，剛好 0.5 ms 時向 timeline 正方向」：

| IR µs | Target ms |
|---:|---:|
| 1499 | 1 |
| 1500 | 2 |
| -1499 | -1 |
| -500 | 0 |
| -501 | -1 |
| -1500 | -1 |

正負數都使用同一函式，確保單調不減，且同時間的 chord 不會因不同程式語言 rounding mode 被拆開。以 **i128 中間值**檢查加減與目標整數範圍，不能直接對 `i64` 做 `t + 500` 而忽略 overflow。

### 3.2 Timing／scroll：控制點原生精度

控制點不強制套用上述整數毫秒規則：

- osu TimingPoint 的 `time` 接受十進位小數；以 BMIR 的精確 `t_us / 1000` 有理數毫秒開始，最後降至 target 使用的 finite `f64`。
- Quaver `TimingPointInfo.StartTime`、`SliderVelocityInfo.StartTime` 是 C# `float`，即 `f32`；同樣先保留精確有理數，最後才捨入至 finite `f32`。HitObject 與 SongPreviewTime 仍依 3.1 輸出整數。
- OverKey compatibility 的音符依 3.1，供編輯器使用的合法 osu 小數 timing 不改寫回整數；OverKey 是否使用該控制資訊仍由其 capability 決定。

用 target 實際型別 shortest-roundtrip formatting，以 invariant culture `.` 為小數點。降至 `f32` 可能在長歌曲後段失去遠大於 1 µs 的精度，甚至讓不同控制點撞值；因此不能只檢查 BMIR 的 `i64` 時間便假定安全。

### 3.3 量化後重新驗證

正常精度損失可以存在，但 emitter 必須以 **target 實際數值型別**再次檢查：

- 同 lane 兩個 playable heads 是否變成同整數毫秒。
- Hold 是否變成 `end_ms <= start_ms`。
- Hold tail 是否壓過下一個同 lane playable head。
- timing 或 scroll 中原本唯一的時間，在 `f64`／`f32` lowering 後是否撞值或失去原有順序。
- 所有時間是否 finite，且落在 target／profile 接受的範圍。

無法保住結構時預設失敗。不能靜默把零長度 Hold 轉 Tap、留一個撞在一起的 timing point，或刪掉較晚的 note。具名 loss category 被允許時才可進行對應修正，並以 ObjectId 回報。

初版三個 playable profile 一律要求 lowering 後的 object、timing 與 scroll 時間 `>= 0`；指定 preview 時也不得小於零，未指定則由各 target 的 sentinel／預設值表示。這是保守的相容性 profile，不是宣稱各格式語法無法保存負數。日後若對特定 client 驗證負時間，應另設 opt-in profile；後端不得自行平移整張圖或裁掉負時間物件。

### 3.4 Tempo 與倍率精度

Core 的 beat length 是 Rational；target 的十進位 tempo 是 lowering 邊界：

- osu `beatLength_ms = beat_length_us / 1000`，以 finite `f64` 十進位小數輸出。
- Quaver `Bpm = 60_000_000 / beat_length_us`，SV multiplier 與 timing／scroll 時間皆以 target 實際接受的 finite `f32` 精度輸出。
- 中間計算使用 Rational；只在最後轉成 target 需要的 float。格式化使用 deterministic shortest-roundtrip representation，不使用 locale 小數逗號。
- 轉換結果必須 finite、符合該欄位正負號與上下限。禁止輸出 `NaN`、`inf`、零 beat length、負 BPM 或非正核心 SV。
- 這一步不反過來修改已量化的 object ms；否則會讓時間誤差隨變速累積。

例行精度降低不必洗版成每個音符一則 warning，但 emitter 可提供彙總的 quantization report；非例行語義改變仍是 error／explicit loss。

## 4. osu!mania lowering

### 4.1 General、Difficulty 與 Metadata

初版輸出 `osu file format v14`，至少填寫：

```ini
[General]
Mode: 3
AudioFilename: <media.audio.path 或空字串>
PreviewTime: <quantized ms；-1 表示未指定>

[Metadata]
Title / TitleUnicode / Artist / ArtistUnicode
Creator / Version / Source / Tags

[Difficulty]
CircleSize: <K>
OverallDifficulty: <OsuOptions；預設 5>
HPDrainRate: <OsuOptions；預設 5>
```

OD／HP 是 emitter options，不是 core 的判定語義。Unicode metadata 優先填入對應的 `*Unicode` 欄位；未提供時使用一般文字欄位的值。有背景資產時輸出標準 `[Events]` 背景列。資產檔名安全規則見第 7 節。

### 4.2 Lane 至 X

令 `K` 為 key count，core lane `l` 為 0-based。使用 lane 中心：

```text
x = floor((2*l + 1)*512 / (2*K))
```

中間值用 i128 計算，並驗證 `0 <= x < 512`。逆運算依照 osu 規格：

```text
l = clamp(floor(x*K/512), 0, K-1)
```

組合測試必須對每個支援的 `K,l` 驗證還原成原 lane；`x == 512` 的 clamp 是 parser 對外來資料的包容性，writer 不應靠 clamp 修掉越界 lane。

Tap 使用 `y = 192`、type bit 0；Hold 使用 type bit 7，參數第一段是量化後的 end ms。每個物件都保留自己的 head／tail 時間，chord 不需額外 type flags。

### 4.3 Timing 與 Scroll

每個 BMIR TimingPoint 產生一個 uninherited point：

```text
time_ms, beatLength_ms, meter, sampleSet=1, sampleIndex=0, volume=100, uninherited=1, effects=0
```

`scroll: null` 時不額外產生 inherited point，維持 SV 1 的 target 原生行為。

有明確 ScrollMap 時，IR 定義 `V=m/Lref`，osu 的速度則隨 `SV/Lcur` 改變，因此所需倍率是：

```text
SV(t) = m(t) * Lcur(t) / Lref
```

在下列每個時間都必須重新計算有效 SV：

1. 第一個 timing point（建立 initial multiplier）。
2. 每個後續 timing point（`Lcur` 改變）。
3. 每個 scroll point（`m` 改變）。

即使倍率只有 BPM 補償所需的改變，也不能只在 IR scroll point 輸出；否則變速後會不符合 BMIR 的 BPM-independent scroll 定義。相鄰且數學上相等的重複 inherited points 可在不跨越事件的前提下省略。

同一個原始 `at_us` 同時有 tempo 與 scroll event 時，先以 Rational 合併，使用兩者生效後的 `Lcur` 與 `m` 產生一個 inherited point。若 lowering 後兩個**原本不同**的 event times 變成相同 target 數值，預設回報 collision，不把它們偽裝成原本同刻的事件。

```text
osu inherited beatLength = -100 / SV
```

必須使用有理數計算後再轉十進位，並驗證 finite、非零與遊戲可接受範圍。同一時間若需同時輸出 uninherited 與 inherited，固定輸出順序並以 osu decoder／實機 golden test 確認套用該新 tempo 的 SV；不得靠目前 array 的偶然順序。

## 5. Quaver lowering

### 5.1 Mode、時間與物件

- `key_count` 1–10 對應 `GameMode.Keys1`…`GameMode.Keys10`；這些值不能假定等同 key count 的數字（例如 `Keys4 = 1`、`Keys7 = 2`）。
- 初版 `HasScratchKey: false`。
- `Lane = BMIR lane + 1`，並檢查轉換與 key count 範圍。
- Tap：`StartTime = at_ms`、`EndTime = 0`。
- Hold：`StartTime = start_ms`、`EndTime = end_ms > StartTime`。
- Mine：`Type = Mine`、StartTime 同 tap，EndTime 為 0；不得將 Mine 偽裝成負長度 Hold。
- `QuaVersion` 依實際使用功能設定；使用 Mine 時至少需官方規則要求的 version 1。其他 metadata 對應 `AudioFile`、`SongPreviewTime`、`BackgroundFile`、`Title`、`Artist`、`Creator`、`DifficultyName`、`Source`、`Tags`。
- 未指定音訊／背景時，對應檔名使用空字串；未指定 preview 時，`SongPreviewTime` 使用官方 property 的預設值 0。指定值則依 3.1 量化至整數毫秒。

輸出是合法 YAML，不是手排字串拼接。使用能保留字串內容且明確處理整數欄位的 Serde YAML 實作；輸出後再以獨立 parser 讀回，確認 Quaver enum、null 預設值、整數 HitObject timestamps 與浮點控制點 timestamps。

### 5.2 Timing 與 Scroll

每個 TimingPoint 產生 `StartTime / Bpm / Signature / Hidden`。本基準版的 `TimeSignature` 只有 `Triple = 3` 與 `Quadruple = 4`，故初版只接受 `meter` 3／4；其他 meter 回報 `E_TARGET_METER`，不可一律寫成 4/4。`Hidden` 固定為 false，序列化明確使用對應 enum，而非依賴缺省 0 在官方 API 讀回時被恢復成 4/4 的兼容行為。

`scroll: null` 時保留 Quaver 原生 denormalized 模式，不主動建立 ScrollMap 所代表的跨遊戲等速效果。

明確 ScrollMap 使用官方 API 的 normalized 模式：

```yaml
BPMDoesNotAffectScrollVelocity: true
InitialScrollVelocity: <initial_multiplier>
SliderVelocities:
  - StartTime: <lowered f32 milliseconds>
    Multiplier: <lowered f32 m>
```

此模式讓 BPM 不直接改變 SV，故 BMIR 的 reference 已經用於選定 `m=1` 的意義，不用再將每個 tempo point 複製成額外 SV。初版只輸出 default scroll group，不生成 `TimingGroups` 或 `ScrollSpeedFactors`。

`f32` lowering 若將多個 SV points 合併成同一數值，預設失敗；不能因 YAML 可寫就假設 Quaver 會確定地選最後一個。

## 6. OverKey lowering

OverKey 基準版本為本地 `../OverKey` commit `3b59bf2a1a6e9bb73c93573b13211e0d81a948c4`：

- `BeatmapHeader::isSupported` 僅接受 mania 4K–7K。
- `.osu` parser 將 x 轉為 0-based column，可表示 tap／hold。
- `.qua` parser 目前依 Mode 字串取 key 數，無法完整承擔本專案的 1–10 Quaver 對應與所有 YAML 語法，所以 OverKey 後端選擇 `.osu`，不直接輸出 `.qua`。
- 目前遊玩模型 `ManiaNote { column, startTime, endTime }` 沒有 Mine 或 SV 狀態。

因此 `overkey-osu-v1` 的 lowering 順序為：

1. 要求 key count 4–7，無 Mine。
2. 若 `scroll` 為明確 ScrollMap，除非其語義已證明等於 OverKey 原生行為且測試覆蓋，否則預設 `UnsupportedScroll`；允許 `DropScroll` 時才可在 warning 後輸出。
3. 以 osu emitter 產生 v14，但套用 OverKey metadata／time／control-point profile。
4. 將輸出重新餵給 OverKey 的 parser（整合測試可透過窄小的 C++ test adapter），逐物件比對 key count、lane、start、end 與主音訊路徑。

OverKey 目前主要依 note 的絕對毫秒遊玩；這不應被倒推成「所有 target 都不需要 timing」。本專案仍輸出合法 TimingPoints，讓同一份檔案可由相容工具編輯，並把 OverKey 對 scroll／控制的缺少支援明確列為 capability 限制。

## 7. 輸出封裝、安全與錯誤

- `.bmir` media path 使用已驗證的 POSIX-style 相對路徑；emitter 將 asset 目標檔名扁平化為其最後一個 segment，並在 target 文件中改用該檔名。`Emission.assets` 明確記錄 `(source AssetRef, output relative path)` copy plan，CLI 不自行猜測映射。
- 不同的音訊／背景來源若扁平化成相同檔名，回報 `E_TARGET_ASSET_COLLISION`，不得覆寫其中一個或讓兩個欄位參照到錯誤資產；同一個 AssetRef 被重複引用則共用一個 copy entry。空 audio 可輸出空 `AudioFilename`。
- `.osu` 的資產檔名若含 `"`、前導／尾隨 ASCII whitespace，初版直接拒絕；背景以官方 double-quoted event syntax 輸出。不可把未驗證的路徑直接插入 `[General]` 或 `[Events]`。
- Quaver 的資產路徑與一般文字由 YAML serializer 處理 quoting，不用手動加單引號；osu 的 line-based metadata 已受 core 的 NUL／CR／LF 限制，writer 也不得先用 trim 再改變內容。
- 單一 chart 的輸出檔由 caller 提供安全 `chart_stem`，或從 metadata 經固定規則產生。stem 不得為空、`.`、`..`，不得含 path separator、控制字元或平台保留名；既存輸出檔是否覆寫由 CLI flag 決定。
- 所有 encoder 先在記憶體產生完整 `OutputFile[]` 與 asset copy plan；有 error 時不得留下半份 `.osu` 或 `.qua`。CLI 對既存檔使用同目錄 temporary file + atomic rename，不在 library 暗中覆寫。

## 8. 能力依據與非目標

設計調查使用以下主要依據（查閱日 2026-12-19）：

- osu! `.osu` 官方 file-format wiki：`TimingPoints`、mania hold、x/lane 與各 section 語法。
  <https://osu.ppy.sh/wiki/en/Client/File_formats/osu_%28file_format%29>
- osu `37ff560c926c028de4ebc47930d70629a49f2841` 的 `ManiaRuleset`／`ManiaBeatmapConverter`：single-stage key counts、轉換與 dual 邏輯。
  <https://github.com/ppy/osu/tree/37ff560c926c028de4ebc47930d70629a49f2841/osu.Game.Rulesets.Mania>
- Quaver.API `da97eba4b4ab566a4234b6c81aa2d39613dc1d6d` 的 `GameMode`、`TimeSignature`、`ModeHelper`、`Qua`、`HitObjectInfo`、`TimingPointInfo`、`SliderVelocityInfo`：1–10、scratch flag、Mine、3／4 meter、integer hit-object time、float control time、normalized SV 與 validation。
  <https://github.com/Quaver/Quaver.API/tree/da97eba4b4ab566a4234b6c81aa2d39613dc1d6d/Quaver.API>
- 本地 OverKey `3b59bf2a1a6e9bb73c93573b13211e0d81a948c4` 的 `include/map.h`、`src/map.cpp`、`include/play.h`／`src/play.cpp`。

這些來源是 format contract，不代表三個遊戲判定、LN release grace、顯示或浮點捨入完全相同。驗收需同時有文字 golden files、target parser round-trip，以及至少一次實際遊戲載入測試；只靠「自己的 writer 能讓自己的 reader 讀回」不足以宣稱相容。
