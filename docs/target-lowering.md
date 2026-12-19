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
| 初版 key count | 1–10 single-stage | 1–10，不啟用 scratch | 4、7（現行實際可遊玩集合） |
| 超過範圍的 IR | 預設錯誤；日後新增 dual profile | 預設錯誤；不自動加／拆 scratch | 預設錯誤 |
| Tap / Hold | 原生 | 原生 | 原生，透過 `.osu` |
| Mine | 無共通語義，預設錯誤 | `Type: Mine` | 預設錯誤 |
| 判定時間 | 整數 ms | 整數 ms | 整數 ms |
| BPM／meter | Uninherited TimingPoint | TimingPoint | 寫入 `.osu`，但依 OverKey profile 驗證支援程度 |
| 明確全域正向 step ScrollMap | BPM-compensated inherited points | BPM-compensated denormalized SV | 目前核心沒有 SV，任何明確 ScrollMap 均拒絕 |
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

除法以數學 floor 定義，不是 Rust 對負數向零截斷。此規則是「四捨五入到最近毫秒，剛好 0.5 ms 時向 timeline 正方向（ties toward positive infinity）」：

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

降至 binary32／binary64 時，必須從完整的精確分子／分母直接做一次 IEEE-754 round-to-nearest（ties-to-even），涵蓋 normal／subnormal、signed zero 與 overflow 邊界。不可先分別將分子或分母轉成浮點，也不可經由 `f64` 再轉 `f32`，否則雙重捨入可能選到相鄰的錯誤浮點值。

用 target 實際型別 shortest-roundtrip formatting，以 invariant culture `.` 為小數點。降至 `f32` 可能在長歌曲後段失去遠大於 1 µs 的精度，甚至讓不同控制點撞值；因此不能只檢查 BMIR 的 `i64` 時間便假定安全。

### 3.3 量化後重新驗證

正常精度損失可以存在，但 emitter 必須以 **target 實際數值型別**再次檢查：

- 同 lane 兩個 playable heads 是否變成同整數毫秒。
- Hold 是否變成 `end_ms <= start_ms`。
- Hold tail 是否壓過下一個同 lane playable head。
- timing 或 scroll 中原本唯一的時間，在 `f64`／`f32` lowering 後是否撞值或失去原有順序。
- 所有時間是否 finite，且落在 target／profile 接受的範圍。

無法保住結構時回報 target error。不能把零長度 Hold 轉 Tap、留一個撞在一起的 timing point，或刪掉較晚的 note；v1 沒有可 opt-in 的 Hold reduction。`DropMines`／`DropScroll` 只移除 caller 明確允許的核心內容，不能用來掩蓋其他結構錯誤。Emitter 先建立套用了 loss policy 的 lowering view，再量化其餘物件與控制點，因此遭捨棄的 scroll point 不會留下幽靈 collision，保留下來的錯誤仍完整回報。

### 3.4 初版時間範圍

三個 playable profile 共用以下保守範圍；這是 profile restriction，不是主張各格式絕對無法保存其他數值：

| 欄位 | Lowering 後的接受範圍 |
|---|---|
| Object head／tail | 整數毫秒 `0..=2_147_483_647`（signed 32-bit） |
| 指定的 preview | 整數毫秒 `0..=2_147_483_647` |
| Timing／scroll control time | 浮點毫秒數值必須 finite，且 `0 <= t <= 2_147_483_647` |

- Quaver 的 HitObject／preview 與 OverKey parser 均實際使用 signed 32-bit integer；osu profile 採相同上限，避免同一 IR 在共用管線出現不一致的隱含截斷。
- 在套用 loss policy 後，**凡保留下來的原始 `Time < 0`，包括 preview，都先回 `E_TARGET_TIME_RANGE`，不進入 playable profile emit。** 因此 `preview_time_us=-1`、`-500`、`-501` 都拒絕，即使 `-500` 若單獨套公式會得到 0；3.1 的負值表格只用於共用量化函式的單元測試與未來 profile，不是讓首批 emitter 接受負 preview 的漏洞。
- 原始時間通過非負檢查後，再依欄位種類完成 3.1 或 3.2 lowering 並檢查表中上限；例如 `2_147_483_647_500 µs` 的 object 會量化成 `2_147_483_648 ms`，必須拒絕，不得 clamp。
- `f32` 不能精確表示 2,147,483,647；control time 降到 `f32` 後必須再次檢查上限，不可只檢查原始有理數。太長歌曲或 float overflow 同樣拒絕。
- 未指定 preview 不是數值 `-1` 的 IR 時間：osu／OverKey 輸出 sentinel `PreviewTime: -1`，Quaver 使用預設 `SongPreviewTime: 0`，不受非負規則額外豁免其他欄位。

日後若對特定 client 驗證負時間或更長時間軸，應另設 opt-in profile；後端不得自行平移整張圖、截斷至 32-bit 或裁掉範圍外物件。

### 3.5 Tempo 與倍率精度

Core 的 beat length 是 Rational；target 的十進位 tempo 是 lowering 邊界：

- osu `beatLength_ms = beat_length_us / 1000`，以 finite `f64` 十進位小數輸出。
- Quaver `Bpm = 60_000_000 / beat_length_us`，SV multiplier 與 timing／scroll 時間皆以 target 實際接受的 finite `f32` 精度輸出。
- Target 公式依 core 3.2 以 arbitrary-precision integer 中間值計算精確有理結果、約分並確認最終值可表示成核心 Rational，最後才轉成 target 需要的 float。格式化使用 deterministic shortest-roundtrip representation，不使用 locale 小數逗號。
- 轉換結果必須 finite、符合該欄位正負號與上下限。禁止輸出 `NaN`、`inf`、零 beat length、負 BPM 或非正核心 SV。
- 這一步不反過來修改已量化的 object ms；否則會讓時間誤差隨變速累積。

例如 `m = 10^20`、`Lcur = Lref = 10^20 µs` 時，共享 Q 必須得到 `10^20`。若先形成 `m * Lcur = 10^40` 就因 i128 overflow 失敗是不合規的；實作必須 cross-cancel 或用 arbitrary-precision 中間值先得到最終約分。反過來，若最終 canonical numerator／denominator 任一超出 i128，則回 `E_TARGET_NUMERIC_RANGE`，即使某個 target float 似乎能近似也不能偷跑。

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
OverallDifficulty: <OsuOptions；預設 5.0>
HPDrainRate: <OsuOptions；預設 5.0>
```

OD／HP 是 emitter options，不是 core 的判定語義。初版 `OsuOptions` 對兩者使用獨立 `DifficultyTenths(u8)`，接受 `0..=100`，代表 0.0–10.0、步進 0.1；預設皆為 50，序列化固定成一位小數（例如 `5.0`、`8.5`）。其他值或別種 option variant 回報 `E_TARGET_OPTIONS`，不取最近值、不 clamp，也不以 binary float 作設定直到最後才猜格式。Unicode metadata 優先填入對應的 `*Unicode` 欄位；未提供時使用一般文字欄位的值。有背景資產時輸出標準 `[Events]` 背景列。資產檔名安全規則見第 7 節。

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
2. 每個後續 timing point（即使 BPM 不變、只改 meter 亦然）。
3. 每個 scroll point（`m` 改變）。

即使倍率只有 BPM 補償所需的改變，也不能只在 IR scroll point 輸出；否則變速後會不符合 BMIR 的 BPM-independent scroll 定義。**初版不做 redundant-point elimination：上述聯集的每個不同原始時間都保留一個 inherited point。** 每個 uninherited point 都會建立 SV 1 的 target state，所以 timing point 上永遠需要同刻 inherited point 來覆寫；即使其 SV 數學上等於前一段，也不能省略。Scroll-only 重複倍率在初版同樣直接保留，避免任何「可否視為冗餘」歧義。

同一個原始 `at_us` 同時有 tempo 與 scroll event 時，先以 Rational 合併，使用兩者生效後的 `Lcur` 與 `m` 產生一個 inherited point。若 lowering 後兩個**原本不同**的 event times 變成相同 target 數值，預設回報 collision，不把它們偽裝成原本同刻的事件。

```text
osu inherited beatLength = -100 / SV
```

必須使用有理數計算後再轉十進位，並驗證 finite、非零與遊戲可接受範圍。

同一時間若需同時輸出兩種 point，**writer 固定先輸出 uninherited，再輸出 inherited**，且 inherited value 已依該同刻新生的 `Lcur` 計算。全局 `[TimingPoints]` 依 lowered time 遞增；同刻只有上述一組固定次序，不做不穩定排序。基準 osu decoder 會把 uninherited 建立的各類 control point 放到 pending list 前方，再讓後續 inherited 的非 timing state 覆寫同類狀態；官方 `overlapping-control-points.osu` regression fixture 也把這兩種文字順序視為等價。Golden test 必須明確解析同刻最終生效的 timing 與 SV，不能只比對行數。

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

明確 ScrollMap 使用官方 API 的 **denormalized** 模式。Normalized 模式的 multiplier 沒有可直接保存 `Lref` 的欄位，不能只把 `m` 填入就宣稱保留 BMIR 速度。Quaver 官方 `DenormalizeSVs()` 也以 `normalized / (currentBpm / baseBpm)` 補償 BPM，證明 denormalized multiplier 與當下 BPM 相乘。對 BMIR 每個有效事件計算：

```text
Q(t) = m(t) * Lcur(t) / Lref
Q(t) / Lcur(t) = m(t) / Lref = V(t)
```

輸出形狀為：

```yaml
BPMDoesNotAffectScrollVelocity: false
# InitialScrollVelocity 省略／0；此欄位只對 normalized 模式生效。
SliderVelocities:
  - StartTime: <lowered f32 milliseconds>
    Multiplier: <lowered f32 Q>
```

產生 Q 的 event times 是 timing points 與 scroll points 的聯集，規則與 osu 4.3 相同：

1. 第一個 timing point 必須有一個 Q，建立 denormalized 模式所需的 initial multiplier。
2. 每個後續 timing point 都重新輸出 Q，因為 `Lcur` 改變且 Quaver timing point 會重置先前 SV 狀態。
3. 每個 scroll point 重新輸出 Q，因為 `m` 改變。
4. 同一原始 `at_us` 的兩類事件先以 Rational 合併成單一 Q，使用同刻生效後的 `Lcur` 與 `m`；原本不同的時間若在 f32 lowering 後撞值則報錯。

例如同一 timing 下，`m=1`、`Lcur=500000 µs` 時：`Lref=500000` 輸出 `Q=1`，而 `Lref=250000` 輸出 `Q=2`，兩者 core 速度分別為 `1/500000` 與 `1/250000`，不再產生相同 `.qua`。反向把 `Lref` 與所有 `m` 同乘一正數時，Q 不變，符合 core 等價性。

所有 Q 先依 core 3.2 的精確有理數規則計算，再各自降至 finite `f32 > 0`；不得從已量化的 note ms 反推。與 osu 一樣，初版不做 redundant-point elimination：聯集的每個不同原始時間都保留一個 Q，尤其 timing point 上為維持 reset 後語義所需的 Q 不可省略，scroll-only 重複倍率也直接保留。初版只輸出 default scroll group，不生成 `TimingGroups` 或 `ScrollSpeedFactors`。

### 5.3 Runtime normalization guard

直接欄位是 finite `f32` 仍不足夠：Quaver 會依 **common BPM** 將 denormalized map normalize，乘上 `currentBpm / baseBpm` 時，派生值仍可能 overflow 成 infinity 或 underflow 成零。因此 Quaver emitter 在完成整份 target model 後，必須再執行下列 guard：

1. 使用最終輸出的 integer HitObjects、float TimingPoints 與 denormalized SliderVelocities，依基準 Quaver.API 的 `Sort()`／`GetCommonBpm()`／`NormalizeSVs()` 順序，在 **clone** 上重放轉換。`scroll: null` 也要重放，因為空 SV list 仍會依各 timing point 與 common BPM 產生 normalized state。`WithNormalizedSVs()` 本身不會 Sort，因此 Rust mirror 及官方測試 adapter 都不能省略前置排序／Parse 程序。
2. Common BPM 不是 emitter 自選 `Lref`，也不能改成容錯的平均 BPM；它與 Normalize multiplier 的 f32 運算是兩個不同精度 domain。Rust mirror 必須逐句複刻固定版的下列混合精度算法，其中 `Bpm` 與 `StartTime` 已是最終輸出的 `f32`，但 `lastTime` 是 **f64**、duration 是 C# **int**：

   ```text
   lastTime: f64 = max(HitObject.EndTime if Hold else HitObject.StartTime)
   durations = empty ordered duration table   // key = exact f32 Bpm value
   insertionIndex = 0

   for i from TimingPoints.len - 1 down to 0:  // points 已 Sort
       pointTime: f64 = f64(TimingPoints[i].StartTime)  // f32 -> f64 才相減
       if pointTime > lastTime:
           continue                                    // 不貢獻 duration，也不更新 lastTime

       subtractFrom: f64 = if i == 0 { 0.0 } else { pointTime }
       duration: i32 = truncate_toward_zero(lastTime - subtractFrom)
       lastTime = pointTime

       if Bpm is not already a durations key:
           record its current insertionIndex and increment insertionIndex
       durations[Bpm].total_i32 += duration              // 同 BPM 累加、保留首次 insertion

   if durations is empty:
       baseBpm = TimingPoints[0].Bpm
   else:
       baseBpm = entry with greatest total_i32;
                 ties choose lowest insertionIndex       // reverse traversal 中最早遇到的 BPM
   ```

   HitObject 最大時間包含 Hold end。官方 `(int)(lastTime - point.StartTime)` 是 f64 相減後向零截斷，**不是 f32 相減或四捨五入**。被最後物件排除於 duration 的後段 timing points，仍完整參與後續 `NormalizeSVs()`，不得從 target model 刪除。
3. 只有 `NormalizeSVs()` 的 multiplier 計算採逐步 `f32`：例如 `currentBpm / baseBpm` 先做一次 f32 division，再與 multiplier 做一次 f32 multiplication，不能在 f64 算完整式後只降一次。重放結果的 `InitialScrollVelocity`、所有 normalized SliderVelocity multipliers 與暫存的有效 multiplier 必須 finite 且 `> 0`。Infinity、NaN、正／負零或負值均回 `E_TARGET_NUMERIC_RANGE`，不得發出部分 `.qua`。
4. Guard 只用來驗證 target runtime 可表示性；**輸出仍是 5.2 的 denormalized model，不得把 clone 的 normalized list 寫回檔案**。
5. 官方 interop adapter 先用 `Qua.Parse(output_bytes)` 讀入（其 `AfterLoad()` 會 Sort），或對等價模型明確呼叫 `Sort()`，再保存 `parsed.GetCommonBpm()`，最後把 `WithNormalizedSVs()` 的回傳 clone 與 Rust mirror 逐 bit 比較。未 instrument 的公開 API 只能作為 common BPM、最終 `InitialScrollVelocity` 與最終 normalized SliderVelocities 的 oracle；原 parsed denormalized document 與輸出 bytes 仍不能被改寫。
6. 區域變數 `currentSvMultiplier`、`currentAdjustedSvMultiplier`、`currentSvStartTime`、各次 `multiplier`／`multiplierToo` 不可由公開回傳值觀測。若要比較這些暫存 transition 的 bits，必須另建使用同一 pinned source 的 **instrumented NormalizeSVs trace harness**，逐步輸出 trace 後比較；不得宣稱單靠 `WithNormalizedSVs()` 就可以驗證暫存 states。
7. 驗收分成兩層：降 float 前的 exact Rational event MUST 等於 `m * Lcur / Lref`；降 float 後則以上述公開終態 oracle 及可選 instrumented trace 比較。不得直接要求理想核心 `V(t)` 與 float runtime state 精確相等，也不另用不明確 tolerance 取代這套 replay。

### 5.4 失敗案例與測試

- Derived overflow：普通 finite `Q` 在極端 common-BPM 比例下可形成過大的 normalized multiplier，即使原始 Q 本身合法也必須拒絕。
- Derived underflow：同理，極小比例可把 positive Q 變成 zero，不能讓核心正速在 runtime 變停頓。
- 兩者都要覆蓋 `InitialScrollVelocity` 與中段 SV、有明確 ScrollMap 和 `scroll: null`、common-BPM tie，以及只改最後 Hold end 因而改變 base BPM 的案例。
- 必要 mixed-precision golden：TimingPoints 依序為 `0 ms / BPM=A`、`0.1 ms / BPM=A`、`8_388_608 ms / BPM=B`，最後 HitObject 在 `16_777_215 ms`。官方 f64 計算得到 A／B duration 均為 `8_388_607`，依 reverse insertion tie 選 **B**；誤用 f32 相減會把 A 算成 `8_388_608`。除了比較選出的 base，還需以極端 finite A／B 接上 Normalize，證明錯誤 base 不會誤放行或誤拒。
- 必要 control-flow golden：部分 timing points 位於最後 HitObject 之後時，`GetCommonBpm()` 跳過其 duration，`NormalizeSVs()` 卻仍處理這些點及相關 SV；測試同時比較 base 與完整終態，不可從輸出刪點。

## 6. OverKey lowering

OverKey 基準版本為本地 `../OverKey` commit `fb73e7e8690d4943489be9c8c468c13a0c17e730`：

- `BeatmapHeader::isSupported` 僅接受 mania **4K 與 7K**。雖然低階 `.osu` parser 能映射 5K／6K 欄位，選歌流程會排除它們，GUI／TUI 與按鍵設定也只有 4K／7K profile；因此本專案不把 parser 的寬容行為誤認為可遊玩支援。
- `.osu` parser 將 x 轉為 0-based column，可表示 tap／hold；Tap 在 `ManiaNote.endTime` 使用 `-1` sentinel，Hold 保存正整數 tail。
- `.qua` parser 目前依 Mode 字串取 key 數，無法完整承擔本專案的 1–10 Quaver 對應與所有 YAML 語法，所以 OverKey 後端選擇 `.osu`，不直接輸出 `.qua`。
- 目前遊玩模型 `ManiaNote { column, startTime, endTime }` 沒有 Mine 或 SV 狀態。

因此 `overkey-osu-v1` 的 lowering 順序為：

1. 要求 key count 屬於明確集合 `{4, 7}`，無 Mine。
2. v1 只對 `scroll: null` 提供 lossless emit。**任何 `Some(ScrollMap)`，包括空 points、常數 1 或 reference 恰等於第一個 tempo，都回報 `E_TARGET_SCROLL`**；不由各實作猜測是否等價。Caller 明確允許 `DropScroll` 時才改按 `scroll: null` 輸出，產生 `W_DROP_SCROLL` 與完整 loss record。
3. 以 osu emitter 產生 v14，但套用 OverKey metadata／time／control-point profile。
4. 以測試專用、獨立的 Rust compatibility decoder 重放目前 `probeBeatmap`／`loadBeatmap`／`loadBeatmapInfo`.views，逐物件比對 key count、lane、start、end（Tap 的 `-1` sentinel）與主音訊路徑。正式 emitter 不依賴 C++、FFI 或 host filesystem；另行保存對指定 OverKey revision 執行實際 parser／遊戲的 smoke 結果，不把 Rust 模擬測試宣稱成已執行 C++。

OverKey 目前主要依 note 的絕對毫秒遊玩；這不應被倒推成「所有 target 都不需要 timing」。本專案仍輸出合法 TimingPoints，讓同一份檔案可由相容工具編輯，並把 OverKey 對 scroll／控制的缺少支援明確列為 capability 限制。

## 7. 輸出封裝、安全與錯誤

### 7.1 OutputPath、chart stem 與資產映射

- 初版 `OutputPath` 是 bundle root 下的**單一檔名**，不是任意相對路徑。必須是 1–240 UTF-8 bytes，不得為 `.`／`..`，不得含 control character、path separator、`,` 或 Windows reserved characters `< > : " / \ | ? *`；不得有前導／尾隨 ASCII dot／space，case-insensitive 的主要檔名（第一個 dot 前）也不得為 `CON`、`PRN`、`AUX`、`NUL`、`CONIN$`、`CONOUT$`，或 `COM`／`LPT` 後接一個 ASCII digit `1`–`9` 或 superscript digit `¹`／`²`／`³`（U+00B9／U+00B2／U+00B3）。這份 denylist 涵蓋 Microsoft naming guide 的裝置名，並額外明確納入主控台 `CONIN$`／`CONOUT$`；超出 target 能力的來源名稱直接報錯，不自動改名。
- Chart 輸出為 `<chart_stem>.osu` 或 `<chart_stem>.qua`，stem 另外限制最多 120 UTF-8 bytes。Caller 顯式提供的 stem 必須符合上述單一檔名規則（只是尚未加 target 副檔名），且不得讓加長後的 OutputPath 無效。
- `chart_stem: None` 的固定算法依序取一般 `artist`、`title`、`difficulty`（不使用 `*_unicode`）：每個 Unicode scalar 中僅 ASCII alphanumeric、`-`、`_` 原樣保留，其他全部換成 `_`；各欄位把連續 `_` collapse 為一個並 trim 頭尾 `_`。丟棄空欄位，以單一 `-` 連接其餘欄位，再對整體做一次連續 `_` collapse、trim 頭尾 `_`、取前 120 個 ASCII bytes 並 trim 尾端 `-_`。若結果為空，使用 `chart`；若結果是上述 Windows device name，前面加 `_`。此算法不需要 Unicode normalization，輸出必為安全 ASCII，且同一份 metadata 永遠得到相同結果。
- `.bmir` media path 使用已驗證的 POSIX-style 相對路徑。Emitter 將 asset 目標檔名扁平化為最後一個 segment，要求該 segment 成為合法 OutputPath，並在 target 文件中改用這個扁平檔名。`Emission.assets` 記錄 `(source AssetRef, OutputPath)` copy plan，CLI 不自行猜測映射。空 audio／background 沒有 copy entry，target 檔名欄位使用其各自的空／預設表示。

### 7.2 文字、碰撞與 deterministic plan

- Quaver 的資產路徑與一般文字由 YAML serializer 處理 quoting，不用手動加單引號。Osu 的**所有** line-based metadata 欄位（包括 `TitleUnicode`、`ArtistUnicode`、`Source`、tags）已由 core 全面排除 Unicode control characters，包含 NUL／CR／LF；writer 逐欄再驗證且不 trim／跳脫成另一個值。背景使用官方 double-quoted event syntax，資產檔名的逗號與引號限制也由 7.1 統一處理。
- 同一個 AssetRef 被音訊與背景重複引用時共用一個 copy entry。除此之外，所有 `Emission.files` 與 `Emission.assets` 的 OutputPath **放在同一個唯一性 namespace** 檢查：不同資產同名回報 `E_TARGET_ASSET_COLLISION`；chart file 對 asset、或任何其他跨類別碰撞回報 `E_TARGET_OUTPUT_COLLISION`，diagnostics 必須指出雙方來源。即使輸出是 `chart.osu`、音訊來源是 `samples/chart.osu`，也必須失敗，不能讓複製音訊覆寫成品。
- Files 依 OutputPath 原始 UTF-8 bytes 遞增；assets 依 `(OutputPath bytes, source.path UTF-8 bytes, sha256 presence, sha256 bytes)` 遞增（presence 為 `None < Some`）。每個 LossRecord 的 ObjectIds 依數值遞增，locations 依下述 `LocationKey` 遞增；`LoweringReport.losses` 依 category declaration order（v1：`DropMines < DropScroll`）排列，每類至多一筆。
- `LocationKey` 的總排序 tuple 為 `(object_id, time_us, lane, json_path, output_path)`；各欄位先比 `None < Some`，其中有值時分別依 u64 數值、i64 數值、u32 數值、UTF-8 bytes、OutputPath UTF-8 bytes 比較。`Diagnostic.related` 依 LocationKey 遞增，完全相同的 related entries MUST deduplicate。
- 每個 diagnostics collection 使用 `DiagnosticKey = (severity rank, source, code, primary LocationKey, related LocationKey vector, message UTF-8 bytes)` 遞增。Severity 為 `Error < Warning < Info`；source 為 `Core < Codec < Target < Pass < Cli`，有 TargetId／PassId 時再比其 UTF-8 bytes；code 比其穩定 serialized code 的 ASCII bytes，primary location 以 `None` 為最小，related vector 做 lexicographic comparison。Message 是最後 tie-breaker，仍不參與語義分支。完全相同的 diagnostics（含 message 與整個 related vector）MUST deduplicate；implementations 不得以原始 array traversal order 當排序依據。
- CLI 在實際檔案系統另做 case-insensitive／Unicode／existing-path 衝突 preflight，library 的 byte-level 規則不用來假裝不同作業系統完全同義。

### 7.3 Library 與 CLI 的輸出保證

- 所有 encoder 先在記憶體產生完整 `OutputFile[]`、asset copy plan 與 report；任何 error 都不回傳 partial `Emission`，library 不讀寫來源資產或輸出目錄。
- CLI 的 `-o DIR` 初版是**建立一個全新 bundle directory**，不是散寫進既存資料夾。若 DIR 已存在即失敗，不提供隱含 `--force`。
- CLI 先完成 source 安全檢查與所有 destination preflight，在 DIR 的同層建立唯一 staging directory（保證同一 filesystem），於其中關閉並驗證全部 chart bytes 與資產副本。Source resolution 不得因 symlink 離開 bundle root，source checksum 存在時必須驗證。
- 全部成功後才以 platform 的 **atomic, no-replace directory publish** 將 staging 一次 rename 成 DIR；若平台沒有可用的 no-replace directory primitive，CLI 必須拒絕承諾這個模式而非先建立 partial DIR。Rename 失敗或競爭者先建立 DIR 時，不得修改既有內容。
- Publish 前失敗可 best-effort 刪除 staging，但不能產生任何最終 DIR；process crash 最多留下隱藏 staging，不會留下半份最終 bundle。此契約是整包 atomic visibility，不是宣稱多個獨立 rename 可以 rollback，也不額外保證未 fsync 情況下的斷電持久性。

## 8. 能力依據與非目標

設計調查使用以下主要依據（查閱日 2026-12-19）：

- osu! `.osu` 官方 file-format wiki：`TimingPoints`、mania hold、x/lane 與各 section 語法。
  <https://osu.ppy.sh/wiki/en/Client/File_formats/osu_%28file_format%29>
- osu `37ff560c926c028de4ebc47930d70629a49f2841` 的 `ManiaRuleset`／`ManiaBeatmapConverter`：single-stage key counts、轉換與 dual 邏輯。
  <https://github.com/ppy/osu/tree/37ff560c926c028de4ebc47930d70629a49f2841/osu.Game.Rulesets.Mania>
- Quaver.API `da97eba4b4ab566a4234b6c81aa2d39613dc1d6d` 的 `GameMode`、`TimeSignature`、`ModeHelper`、`Qua`、`HitObjectInfo`、`TimingPointInfo`、`SliderVelocityInfo`：1–10、scratch flag、Mine、3／4 meter、integer hit-object time、float control time、normalized／denormalized SV 轉換與 validation。
  <https://github.com/Quaver/Quaver.API/tree/da97eba4b4ab566a4234b6c81aa2d39613dc1d6d/Quaver.API>
- 本地 OverKey `fb73e7e8690d4943489be9c8c468c13a0c17e730` 的 `include/map.h`、`src/map.cpp`、`include/play.h`／`src/play.cpp`，以及 GUI／TUI 的 key-count profile 與選歌過濾。

這些來源是 format contract，不代表三個遊戲判定、LN release grace、顯示或浮點捨入完全相同。驗收需同時有文字 golden files、target parser round-trip，以及至少一次實際遊戲載入測試；只靠「自己的 writer 能讓自己的 reader 讀回」不足以宣稱相容。
