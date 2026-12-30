# BMIR v1 核心規格

狀態：v1.0 與 v1.1。第 1–8 節是 v1.0，仍完整有效；第 9 節是 v1.1 新增的可選內容。

本文件中的 **MUST / SHOULD / MAY** 分別表示必要、建議與可選規則。

## 1. 目的與邊界

BMIR 是已降低（lowered）的譜面 IR，不是高階作曲語言的 AST。它保留跨下落式遊戲可共同描述的遊玩物件、音樂時間資訊與可選捲動語義，並移除前端生成語法。

主要目標：

1. 以單一模型表示任意非零 `u32` key 數與 0-based lane。
2. 讓不同語言的前端都能產生同一種 `.bmir`，不同後端共享驗證與轉換 passes。
3. 音符時間在進入 IR 前已解析，避免每個後端各自實作 tempo solver。
4. 以明確、可重現的量化與診斷規則處理 target 精度及能力限制。
5. 在不引入浮點不確定性的情況下，提供可比較相等性、排序與 round-trip 的核心值。

v1 不包含：

- 高階 DSL 的語法、巨集、pattern generator 或隨機數生成器。
- 判定窗、HP、combo、pp、準確率等任一遊戲的計分算法。
- 皮膚、播放器設置、key binding、難度計算。
- 自動把不支援的 key 數改成可遊玩 key 數的「智慧」映射。
- 對 `.osu`／`.qua` 未知欄位的無條件保證無損往返。
- 跨 lane 物件、flick／roll 等三個 target 都沒有的機制。
- 多條 scroll track、SSF 插值、停止／反向捲動不屬於 v1.0，由 v1.1 的 `features.scroll` 提供（見第 9 節）。

上述項目可以之後由新的 core version 或有命名空間的 extension 加入，不能先以 `f64`、任意 JSON 或 target 私有欄位偷渡成不穩定的核心語義。

## 2. 編譯管線與時間職責

```text
Musical frontend（beat / measure / tempo segment）
  └─ lower：以有理數解析成 audio timeline，最後量化到 1 µs
       └─ BMIR：絕對時間物件 + timing annotations + optional scroll
            ├─ validate：核心不變量
            ├─ transform：mirror / explicit lane map / ...，再 validate
            └─ target backend：量化至 target 精度，檢查 lowering 後不變量
```

`t = 0` 是音訊 timeline 的原點。時間可為負值，但 target 可以拒絕負時間。前端不得以每張譜面不同的「第一個音符為零」規則輸出，否則音訊與 preview 無法對齊。

**後端 MUST NOT 再依 BPM 重新計算物件時間。** `timing` 是提供給 target 編輯器、小節線與原生捲動的資訊；物件的 `start_us`／`end_us` 才是判定時間。這也讓直接由毫秒制格式建立的 IR 不必猜測原始 beat 位置。

前端從音樂位置 lowering 時，應在整段計算中保留有理數，只在每個輸出時間點量化一次。變速段積分不得反覆先轉成整數毫秒。

## 3. `.bmir` 容器格式

### 3.1 基本規則

- 副檔名：`.bmir`。
- 內容：單一 UTF-8 JSON object；canonical writer 不輸出 BOM，以 LF 結尾。
- 必含的格式識別：`"format": "bmir"`。
- 必含版號：`"version": "1.0"` 或 `"1.1"`，為 `major.minor`，不是 crate 版本。
- 讀取器 MUST 同時檢查內容識別與版號，不得只信任副檔名。
- major 不同，或 minor 高於讀取器支援版本時 MUST 回報 `UnsupportedVersion`。
- 同一 minor 內只能新增不破壞舊語義的可選 extension。改變時間、排序、物件語義或必要欄位 MUST 提升 major。
- 未知 core 欄位、未知 `kind.type`、重複 JSON object key、重複 metadata tag、非法 UTF-8 與尾隨的第二個 JSON 值皆為錯誤；不可猜測或使用最後一個值蓋掉先前者，也不可將重複 tag 靜默去重後接受。
- extension 放在 `extensions` map，key 採 `<namespace>:<name>`，例如 `quaver:editor-layer`。未知 extension 可在 BMIR 讀寫 round-trip 中保留完整 JSON value，但其語義不屬於 core。Extension 內的 JSON number 以通過 JSON grammar 驗證的原始 token 保存，支援任意精度與指數，不得先丟進 `f64`；extension object 同樣禁止 duplicate keys。Canonical writer 可重排 object keys 與統一 string escaping，但 MUST 保留 number token、array 順序與所有 value。

這裡選 JSON 而非 RON／YAML，是為了讓非 Rust 前端能有成熟 parser，並避免 YAML 的隱含型別。`.bmir` 不是把 `.qua` 換副檔名；其 JSON schema、單位與版本規則獨立定義。

### 3.2 數值表示

- `Time`：JSON string，內容為 signed base-10 `i64`，單位固定為 **微秒（µs）**。
- `ObjectId`：JSON string，內容為 unsigned base-10 `u64`。
- `Rational`：JSON string，格式為 `<signed-i128>/<positive-i128>`，例如 `"120/1"`、`"400000/3"`。
- `KeyCount`、`Lane`、`meter` 使用 JSON integer，分別限制在 `1..=u32::MAX`、`0..=u32::MAX`、`1..=u16::MAX`。
- 不接受指數、小數、NaN、Infinity 或 JSON number 形式的 64／128 位元值，避免其他語言先經 IEEE-754 造成精度損失。
- Rational 必須約分，分母必須為正，零 MUST 表示成 `0/1`。需要正值或還需排除零的欄位使用 `PositiveRational`／`NonNegativeRational`。
- 算術溢位 MUST 回錯，不得 saturate、wrap 或自動轉成浮點。**是否溢位依最終 canonical Rational 判定，而不是依乘除順序中的暫時乘積判定。** 規格中的有理數公式以 arbitrary-precision integer 中間值（或等價的完整 cross-cancellation）數學上精確地計算與約分；最後約分的 numerator／denominator 可表示於 i128 時 MUST 成功，即使中間乘積超過 i128。最終結果超出 i128 才回 overflow、E_BMIR_NUMERIC_RANGE 或對應 target numeric error。不得讓 `a*b/c` 與 `a*(b/c)` 因 machine integer 中間差異而一成一敗。

時間在 JSON 中使用字串，是跨 JavaScript 等語言時的精度要求，不是可在欄位中自由附單位的語法；`"1ms"` 不合法。

### 3.3 Canonical 輸出

Canonical writer MUST：

1. 將 objects 依 `(start_us, lane, id)` 遞增排序。
2. 將 timing points 依 `at_us`、scroll points 依 `at_us` 排序。
3. 對 map／set 使用確定的 key 順序，對 tags 排序；複製輸入 array 排序，不改變呼叫者的 chart。
4. 使用約分 Rational、固定十進位整數與一致的 string escaping。
5. 不輸出可推導且可能過期的 note count、chart length、common BPM 或 hash。

`parse(write_canonical(chart))` 必須保有核心值相等；對同一 chart 再寫一次必須 byte-identical。Pretty output 可有不同空白，但語義必須相同。

## 4. 核心資料模型

### 4.1 基本型別

| 型別 | 語義 |
|---|---|
| `Time(i64)` | 相對音訊原點的微秒；負值可表示 lead-in 前事件 |
| `KeyCount(NonZeroU32)` | lane 總數 `K`；core 不另設 4、7、10 的上限 |
| `Lane(u32)` | `0 <= lane < K`；由左至右，無 special lane 隱藏偏移 |
| `ObjectId(u64)` | chart 內唯一且穩定的診斷／pass 對應 ID，不代表時間順序 |
| `Rational` | 基於 `i128` 的精確有理數，不用在核心保存 `f32`／`f64` |

`u32` 的上限是序列化與跨平台 ABI 邊界，不是鼓勵配置如此多實體按鍵。程式可依可用記憶體拒絕無法處理的輸入，但不得因此宣稱較小的 key 數是 IR 規格上限。

### 4.2 Chart

```text
Chart
├─ format / version
├─ metadata: Metadata
├─ key_count: KeyCount
├─ media: Media
├─ timing: [TimingPoint]          # 至少一個
├─ scroll: Optional<ScrollMap>    # 全域、正向 step scroll
├─ objects: [ChartObject]         # 可為空；target 可再拒絕空譜面
└─ extensions: ExtensionMap
```

`Metadata`：

| 欄位 | 型別 | 備註 |
|---|---|---|
| `title`, `artist`, `creator`, `difficulty` | UTF-8 string | 必要欄位，可為空字串 |
| `title_unicode`, `artist_unicode` | optional string | osu 原生／羅馬字欄位的無損來源 |
| `source` | string | 預設空字串 |
| `tags` | string set | 每個 tag 非空且不含空白；由後端以空格連接 |

**所有 metadata 文字欄位（含 optional value 與每個 tag）均不得含 Unicode control character**，包括 NUL、CR、LF；tag 另受上述非空與無 Unicode whitespace 限制。這是跨 line-based target 的共同核心限制，不是只保護 `title` 等四個欄位。文字不會由 core 自動 Unicode normalize，因為那會改變使用者 metadata。比較與 canonical map 排序使用原始 UTF-8 bytes。

`Media`：

| 欄位 | 型別 | 語義 |
|---|---|---|
| `audio` | optional `AssetRef` | 主音訊；沒有音訊的測試譜面可為 null |
| `background` | optional `AssetRef` | 主背景，不表示 storyboard |
| `preview_time_us` | optional `Time` | 試聽起點，預設未指定；不會自動取第一音符 |

`AssetRef` 包含相對 `path` 與可選 lowercase hex SHA-256 `sha256`。路徑使用 UTF-8 與 `/`，必須非空，不得是絕對路徑，不得含控制字元、反斜線、空 segment、`.`、`..` 或 Windows drive／UNC prefix。BMIR v1 只引用鄰近檔案，不內嵌二進位資產；複製封裝時 MUST 防止 path traversal。

### 4.3 TimingPoint

```text
TimingPoint {
    at_us: Time,
    beat_length_us: PositiveRational,
    meter: u16 > 0,
}
```

- `beat_length_us` 是一個 timing beat（以四分音符為基準）的微秒長度。
- `BPM = 60_000_000 / beat_length_us`。
- `meter` 是每小節的 timing beat 數；v1 不另行解釋分母，因為首批 target 的 meter 都是整數欄位。
- 每個 point 從 `at_us`（含）生效，到下一 point（不含）為止；最後一個持續有效。
- 第一個 timing point 必須不晚於所有 object head、hold end 與明確 scroll point，確保 target 不需要替第一個 point 之前猜測 tempo。
- 同一 `at_us` 不得有多個 timing point，即使內容相同亦然；先由前端合併成單一完整狀態。
- point 可以在沒有 BPM 改變時只改 meter；不得因 beat length 相同就順便刪除。

例如 `"beat_length_us": "500000/1"` 為 120 BPM；`"400000/3"` 是精確的 450 BPM，而不是先寫成近似小數。

### 4.4 ChartObject

```text
ChartObject {
    id: ObjectId,
    lane: Lane,
    kind: Tap { at_us: Time }
        | Hold { start_us: Time, end_us: Time }
        | Mine { at_us: Time },
    extensions: ExtensionMap,
}
```

- **Tap**：一次按下；`start_time = at_us`。
- **Hold**：從 head press 到 tail release；`start_time = start_us`，且 `end_us > start_us`。body／tail 的判定寬限由 target 決定，BMIR 不宣稱不同遊戲的 scoring 相同。
- **Mine**：時間點上應避開的物件；不產生 press interval。Quaver 可原生輸出，其他 target 必須拒絕或依明確允許的 loss policy 丟棄。
- **Chord** 不是另一種 struct：同 `start_us`、不同 lane 的 Tap／Hold 自然構成 chord，不額外保存可能不同步的 chord ID。
- v1 沒有同 lane 同時 playable object、hold 內又一個 note、或負長度 Hold。

`ObjectId` 只用於錯誤定位、穩定排序與 passes 的來源對應。target emitter 不得把它當作 `Combo`、editor layer 或其他遊戲欄位。

### 4.5 ScrollMap

Timing 與 scroll 必須分離：BPM 改變不等於 IR 的捲動倍率改變，scroll 也不改變判定時間。

```text
ScrollMap {
    reference_beat_length_us: PositiveRational,
    initial_multiplier: PositiveRational,
    points: [ScrollPoint],
}
ScrollPoint {
    at_us: Time,
    multiplier: PositiveRational,
}
```

v1 scroll 是單一全域 track、分段常數、嚴格正倍率，且不受當下 BPM 改變。令：

- `Lref = reference_beat_length_us`
- `Lcur(t) = at_us 時生效的 beat_length_us`
- `m(t) = initial_multiplier`，直到第一個 point；之後採最後一個 `at_us <= t` 的 point

則 IR 的相對捲動速度定義為：

```text
V(t) = m(t) / Lref
```

這裡 `V` 的單位只是在不同 target 間一致的相對「beat-length／µs」；玩家 scroll-speed 設定與畫面像素縮放可各自再乘上去，不儲存於 chart。`m = 1` 表示速度等同於 reference tempo 下的基準速度。

若 `scroll` 為 null，表示 **沿用 target 原生預設捲動行為**，而不是跨 target 保證同一速度。需要明確 BMIR 捲動語義時 MUST 提供 ScrollMap；後端不得把 null 偷偷解讀成某張圖的常數 1。

v1 驗證限制：

- Scroll points 的 `at_us` 唯一；第一個 timing point 仍須涵蓋其時間。
- 所有 multiplier 與 reference 必須 finite、精確且大於零。
- v1 不接受零速、負速、插值曲線或 per-note timing group；遇到來源格式的這些機制，不可近似後仍宣稱無損。

未來若加入 stop／reverse／SSF／多 track，應改以「位置積分曲線」或明確新版曲線語義設計，不可把負值硬塞進 v1、讓各後端自行解讀。

## 5. Well-formedness 與驗證

`Chart::validate` 至少檢查下列規則，並一次收集可獨立定位的錯誤：

1. 格式版本、數值範圍與 Rational canonical form 正確。
2. `key_count > 0`，每個 `lane < key_count`，每個 ObjectId 唯一。
3. Hold `end > start`；Mine／Tap 沒有不屬於自己的 end 欄位。
4. 同 lane 的 playable（Tap／Hold）依 start 排序後：
   - 兩個 head 不可同時間。
   - 前一個 Hold 的 `end` 不可大於下一個 playable 的 `start`；`end == next.start` 合法，但 target 可對過小 release gap 提出錯誤或警告。
5. Mine 不佔用 press interval；但同 lane 同時間的 Mine 與 playable object 至少回報核心警告，讓 target 再決定是否接受。
6. timing 至少一個、時間唯一、beat length 為正、第一點涵蓋所有相關事件。
7. scroll 時間唯一，引用及倍率合法。
8. 所有 metadata 文字欄位均無 Unicode control character，asset path 合法；每個 tag 非空且不含 Unicode whitespace（osu／Quaver 都以空白分隔 tags）；SHA-256 若存在必須剛好 64 個 lowercase hex 字元。
9. extension key 必須含非空、唯一的 namespace 與 name，使用 `[A-Za-z0-9._-]+:[A-Za-z0-9._-]+`。

Array 在記憶體中的順序不構成語義，validator 不需因「尚未 canonical sort」拒絕讀入；但重複時間／ID 不是排序問題，不可自動 deduplicate。

核心 validation 與 target validation 必須分開。例如 32K、空 objects、含 Mine 都可以是合法 BMIR，但不一定是合法 Quaver。任何 transform 或 deserialization 之後都應再次 validate。

## 6. 明確的語義轉換

後端不做隱藏式 playability transform。以下操作是獨立、回傳新 Chart 與 diagnostics 的 pass：

- `mirror`：僅變更 `lane' = K - 1 - lane`，保持 key count 與時間。
- `remap_lanes`：呼叫者提供完整 lane map，並明確改變 `key_count`。多對一映射若造成同 lane collision 時 MUST 失敗，不得自動保留最後一個音符。
- `drop_objects(predicate)`：呼叫者明確選取，例如刪除全部 Mine；回報刪除的 ObjectId。
- `shift_time(delta)`：明確平移整個 audio timeline，不能假裝已修改音訊本身；音訊剪輯不在 core v1。

quantize、刪減 key 數、降低 LN 為 Tap、去除 SV 等不是「格式化細節」，每次發生都必須是可稽核的決定。

## 7. Diagnostics 與 loss policy

Diagnostic 至少包含 `severity`、穩定的機讀 `code`、`message`、區分 core／codec／target／pass／CLI 的 `source`，以及可選 primary location 與 related locations。Location 可含 `object_id`、`lane`、`time_us`、JSON path 或 output path；collection 與 related locations 的 deterministic 總排序、deduplication 依 `target-lowering.md` 7.2。

預設為 **lossless lowering policy**：只要輸出必須丟棄核心物件或改變核心語義，整個 emit 就失敗且不產生部分檔案。需要呼叫者許可的 loss category 只有 `DropMines`、`DropScroll` 與 `ClampScroll`，且只在該 target 原本不支援對應核心語義時生效；允許後仍須產生 warning，並在 lowering report 列出完整 ObjectId 或 scroll locations。

**v1 沒有 `CollapseShortHold` 或其他 Hold→Tap emitter loss。** 量化後 `end_ms == start_ms` 一律是 target error，不存在可把此錯誤覆寫成降級的 policy。前端若確實要改變 Hold 種類，必須在未來另設有獨立語義規格的 Chart 轉換，而非假借格式化完成。

下列情況即使 opt-in 也不能隱藏：

- 不合法輸入、overflow、不能表示的路徑或 target syntax injection。
- 不完整 lane map、未處理的 core version。
- 造成越界、負長度或矛盾 target 檔案的轉換。

時間到毫秒的正常四捨五入與 tempo 到 target float 的必要精度降低可以被報告為量化資訊；若它進一步造成 collision、零長度 Hold 等語義改變，則適用上述錯誤／loss policy。

## 8. 完整 `.bmir` 範例

此例是 4K、120 BPM，60 秒時改為 150 BPM；scroll reference 為 120 BPM，並在同時提高為 1.5 倍。包含 tap、hold 與 mine。

```json
{
  "format": "bmir",
  "version": "1.0",
  "metadata": {
    "title": "Example",
    "title_unicode": null,
    "artist": "Composer",
    "artist_unicode": null,
    "creator": "Mapper",
    "difficulty": "4K Hard",
    "source": "",
    "tags": ["bmir", "example"]
  },
  "key_count": 4,
  "media": {
    "audio": {
      "path": "audio.ogg",
      "sha256": null
    },
    "background": null,
    "preview_time_us": "30000000"
  },
  "timing": [
    {
      "at_us": "0",
      "beat_length_us": "500000/1",
      "meter": 4
    },
    {
      "at_us": "60000000",
      "beat_length_us": "400000/1",
      "meter": 4
    }
  ],
  "scroll": {
    "reference_beat_length_us": "500000/1",
    "initial_multiplier": "1/1",
    "points": [
      {
        "at_us": "60000000",
        "multiplier": "3/2"
      }
    ]
  },
  "objects": [
    {
      "id": "1",
      "lane": 0,
      "kind": { "type": "tap", "at_us": "0" },
      "extensions": {}
    },
    {
      "id": "2",
      "lane": 1,
      "kind": {
        "type": "hold",
        "start_us": "0",
        "end_us": "1000000"
      },
      "extensions": {}
    },
    {
      "id": "3",
      "lane": 3,
      "kind": { "type": "mine", "at_us": "500000" },
      "extensions": {}
    }
  ],
  "extensions": {}
}
```

若輸出至不支援 Mine 的 osu!mania 或 OverKey，預設必須失敗，而不是直接省略第三個物件。若移除第三個物件，則前述核心規則允許同時輸出至三個首批 target；其毫秒與 lane lowering 見 `target-lowering.md`。


## 9. v1.1：可選的 `features`

v1.1 只新增一個可選的頂層物件 `features` 與一種物件 `mine_hold`。沒有用到這些內容的譜面維持 `"version": "1.0"`，bytes 與語義都不變；`"1.0"` 文件若含這些內容則是錯誤。

逐物件的資料一律放在以 ObjectId 為 key 的表中，所以物件本身的形狀不變。所有成員都可省略，省略等於預設值；未知成員仍是錯誤。引用不存在的物件、取樣、圖層或群組時回報 `E_BMIR_FEATURE`。

### 9.1 `mine_hold`

```json
{ "type": "mine_hold", "start_us": "2500000", "end_us": "3500000" }
```

在 `start_us` 到 `end_us` 之間持續有效的 Mine，`end_us > start_us`。和 Mine 一樣不佔用 press interval。

### 9.2 成員

| 成員 | 內容 |
|---|---|
| `metadata` | `genre`、`description`（唯一允許 LF 的文字）、`map_id`、`map_set_id`、`tag_text` |
| `difficulty` | `overall_tenths`、`hp_tenths`，0–100，代表 0.0–10.0 |
| `layout` | `stages`：由左至右各舞台的鍵數，總和必須等於 `key_count`；`scratch_lane` |
| `presentation` | `banner`、`video`、`breaks`、`kiai`、`barlines`、`lead_in_us`、`countdown`、`epilepsy_warning` |
| `sounds` | `samples`、`bank_files`、`objects`、`events` |
| `scroll` | 有號、分組或漸變的捲動 |
| `editor` | `bookmarks`、`layers`、`object_layers` |

- `tag_text` 是作者原本寫的標籤文字，用來保留順序與片語；它的單字集合必須等於 `metadata.tags`。
- 時間區間都是 `[start_us, end_us)`，同類區間不可重疊。
- `barlines` 的每一項必須對應一個既有的 timing point：`omit_first` 只省略該段第一條小節線，`hide_all` 隱藏整段。
- `sounds.samples` 是取樣清單，其他地方以 0-based 索引引用。`bank_files` 是依固定檔名尋找的音效庫檔案（例如 `soft-hitclap2.wav`），輸出時不能改名。
- `sounds.objects` 的 `bank` 必須是已解析的結果，不得假設後端會再套用 timing point 的預設值。

### 9.3 `features.scroll`

和頂層 `scroll` 互斥。每條 track 含 `initial_multiplier`、`points`（分段常數，可為 0 或負值）與 `speed_factors`。相對速度仍是 `V(t) = m(t) / Lref`，同樣不受 BPM 影響。

- 物件到判定線的距離是「物件位置減目前位置」再乘上目前的 speed factor。Speed factor 在相鄰兩點之間線性內插，最後一點之後維持不變。
- `default` 套用到沒有列在 `object_groups` 的物件；`groups` 是具名群組，名稱不可以 `$` 開頭。
- `global` 的點會**併入**每一條 track 的時間軸，不是相乘。它的 `initial_multiplier` 沒有作用，必須是 1。

內容其實能用 v1.0 `ScrollMap` 表示時（沒有群組、沒有 speed factor、倍率全為正），後端必須和 `ScrollMap` 同樣處理。

### 9.4 轉換 passes

Mirror 同時翻轉 `stages` 與 `scratch_lane`；lane remap 改變鍵數時清除 `stages`；刪除物件時移除它在各表中的資料；時間平移套用到所有時間欄位。
