# BMIR Rust 實作設計

狀態：v1 Rust workspace、核心 codec／passes、共用 lowering、三個 targets 與 CLI **已實作**；本文件保留為 v1.0 的架構、API 與驗收契約。

後續新增的內容以各自的文件與原始碼為準：v1.1 `features` 見 `bmir-v1.md` 第 9 節，能力宣告與 loss 分類見 `target-lowering.md` 第 2 與 7.4 節，匯入見 `crates/bmir-import`，DSL 見 `dsl.md`，外部驗證見 `compatibility-verification.md`。`bmir-overkey` 已改為 osu／Quaver encoder 加上能力宣告，不再有自己的 lowering；發布與多 target 建置已從 CLI 移到 `bmir-bundle`，由 CLI 與 `bmir-python` 共用，見 `python-api.md` 第 7 節；`OsuOptions` 的難度改為 `Option`，省略時使用譜面的值。

實作遵守 `bmir-v1.md` 與 `target-lowering.md`。下列 struct／函式片段描述 public contract 與資料形狀；實際 source 可能增加 validated newtype、helper 或診斷細節，不得以簡化片段取代完整核心語義。

## 1. Workspace 邊界

```text
Cargo.toml                         workspace + shared lints
crates/
  bmir-core/                       核心值、validate、canonical .bmir codec、passes
  bmir-target/                     Target trait、capabilities、量化輔助與 diagnostics
  bmir-osu/                        .osu 純文字 encoder；不含 OverKey 特判
  bmir-quaver/                     .qua YAML model + encoder
  bmir-overkey/                    OverKey compatibility policy + integration adapter
  bmir/                            對外 facade：re-export core 與可選 target features
  bmir-cli/                        validate / inspect / compile 指令
fixtures/
  core/                            合法、非法 .bmir corpus
  expected/                        確定版本下的 target golden files
schema/
  bmir-v1.schema.json              由穩定模型維護的交換格式輔助 schema
tests/                             workspace-level compatibility tests（需要時）
```

依賴方向：

```text
bmir-core
   ▲
bmir-target
   ▲
┌──┼───────────────┐
│  │               │
osu quaver       overkey ──（test only）──> OverKey parser adapter
└──┴───────┬───────┘
         bmir facade ──> bmir-cli
```

- `bmir-core` 不知道 osu、Quaver 或 OverKey，也不得為了欄位好寫而加入 `CircleSize`、`GameMode`。
- `bmir-target` 只放真正共享的 lowering contract；osu lane x、Quaver enum 等留在各自 crate。
- OverKey crate 可以呼叫 osu crate 的純 encoder entry point，再套用更嚴格的 compatibility checking；不得 fork 兩份 x/lane、Hold syntax 演算法。
- Library emitter 是純計算，沒有全域設定、stdio 或 filesystem side effect。CLI 負責 log、資產、staging directory、no-replace atomic publish 與 exit code。
- Core、target crate 預期可在 `no_std + alloc` 的長期方向上演進，但 v1 可以先使用 `std::io::{Read, Write}` codec，不把此當作目前驗收門檻。

可選 crate features：`serde`（核心 codec 需要時預設啟用）、`osu`、`quaver`、`overkey`、`cli`。Facade 預設 features 應保持精簡，全部 target 由 workspace／CLI 開啟。

## 2. 核心型別草案

以下是欄位形狀而非可貼上即完成的程式碼。型別不變量應由 constructor／deserializer 與 `validate` 雙重保護；public fields 允許 caller 建立暫時不合法的 chart 時，所有 emit 入口仍必須驗證。

```rust
pub struct Chart {
    pub format: FormatTag,                // 常數 bmir
    pub version: FormatVersion,           // 1.0
    pub metadata: Metadata,
    pub key_count: KeyCount,              // NonZeroU32 newtype
    pub media: Media,
    pub timing: Vec<TimingPoint>,
    pub scroll: Option<ScrollMap>,
    pub objects: Vec<ChartObject>,
    pub extensions: ExtensionMap,
}

pub struct Time(i64);                     // microseconds
pub struct Lane(u32);
pub struct KeyCount(NonZeroU32);
pub struct ObjectId(u64);

pub struct Rational {
    // private; 最終儲存為 i128，denominator > 0、gcd = 1
    // 規格公式使用 arbitrary-precision 中間值／完整 cross-cancellation
    numerator: i128,
    denominator: i128,
}

pub enum ObjectKind {
    Tap { at: Time },
    Hold { start: Time, end: Time },
    Mine { at: Time },
}

pub struct ChartObject {
    pub id: ObjectId,
    pub lane: Lane,
    pub kind: ObjectKind,
    pub extensions: ExtensionMap,
}

pub struct TimingPoint {
    pub at: Time,
    pub beat_length: PositiveRational,    // µs per quarter-note beat
    pub meter: NonZeroU16,
}

pub struct ScrollMap {
    pub reference_beat_length: PositiveRational,
    pub initial_multiplier: PositiveRational,
    pub points: Vec<ScrollPoint>,
}

pub struct ScrollPoint {
    pub at: Time,
    pub multiplier: PositiveRational,
}
```

### 型別原則

- 所有含單位的數字採 newtype，避免把 `preview_time` 當 beat 或把 Quaver 1-based lane 傳入 core 0-based lane。
- `Rational` 可用 `num-rational` 保存最終 i128 值，但規格公式的共享 helper 必須以 `num-bigint` 等 arbitrary-precision integer 中間值先精確乘除、約分，再檢查最終 i128 邊界；對外 API 需固定 canonical constructor、overflow error 與文字格式，不能把 dependency type 直接當穩定 ABI。中間乘積超出 i128 但最終 canonical Rational 合法時不得回 overflow。
- `PositiveRational` 使用 validated wrapper，不能只用文件註明大於零。
- `ObjectKind::start_time()`、`end_time()` 是共用 helper；排序、第一事件檢查、chart length 都從這裡推導。
- Core chart 不含 `f32`／`f64`，因此可實作完整 `Eq`；target options 若需要 OD，也先用明確十進位型別或經過驗證的 finite wrapper。
- `ExtensionMap` 使用 ordered map，其值是核心自有的 lossless JSON AST，**不能直接使用預設 `serde_json::Value` number representation**。如下 `JsonNumberToken` 只能由 JSON number grammar parser 建立，內部保存任意長度原始 token（含 exponent／負零），不假設能放進 `u64`／`i64`／`f64`：

```rust
pub type ExtensionMap = BTreeMap<ExtensionKey, ExtensionValue>;
pub struct JsonNumberToken(String); // private、已驗證完整 JSON number grammar

pub enum ExtensionValue {
    Null,
    Bool(bool),
    Number(JsonNumberToken),
    String(String),
    Array(Vec<ExtensionValue>),
    Object(BTreeMap<String, ExtensionValue>),
}
```

  Extension AST 只用於未知擴充，不得代替 core structs。Parser 在其 object 每一層都檢查 duplicate keys；canonical writer 原樣輸出 number token、排序 object keys、保留 array 順序與 string value。可設 nesting／輸入大小的 resource limits，但超過時回 resource error，不得以浮點近似代替。
- Primitive `Deserialize` 不僅依賴 Serde default number behavior；Time、ObjectId、Rational 各自處理 JSON string grammar 與錯誤位置。

Sequence／raw string parsing 與 semantic validation 要分開：文件未含 timing point 可以回 syntax／required-field error，而 32K chart 不得因 parser 內寫死 10 而失敗。

## 3. `.bmir` codec

```rust
pub fn read<R: Read>(reader: R) -> Result<Chart, ReadError>;
pub fn write_canonical<W: Write>(chart: &Chart, writer: W) -> Result<(), WriteError>;
pub fn write_pretty<W: Write>(chart: &Chart, writer: W) -> Result<(), WriteError>;
pub fn validate(chart: &Chart) -> ValidationReport;
pub fn validate_for_emit(chart: &Chart) -> Result<(), ValidationErrors>;
```

- 實際函式命名可在施工時微調，但「parse 不等於 validate」、「all emit paths validate」不可省略。
- Codec parser 需檢查 core 與 extension AST 每一層的 duplicate JSON keys、unknown core fields、trailing values 與整數精度；若選用 parser 無法原生做 duplicate detection，要在 deserializer 層補上，不能只在文件中宣稱。
- Canonical writer 在排序後驗證輸出；不要將使用者原本的 `Vec` 偷偷 sort，必要時使用 sorted references／clone indices。
- `schema/bmir-v1.schema.json` 用於外部前端與 CI，但 Rust `Chart::validate` 才是跨語言 schema 難以完整表達的 collision／temporal rules 的權威。
- 第一版不做 streaming object output，因為全圖 validation 本來就需要 chart-level state；之後若最佳化，必須保留同一語義及 diagnostics。

## 4. Diagnostics 與 target API

```rust
pub struct Diagnostic {
    pub severity: Severity,
    pub code: DiagnosticCode,            // 穩定、可機讀，例如 E_TARGET_KEY_COUNT
    pub source: DiagnosticSource,        // core／codec／target／pass 不可混用
    pub message: String,                 // 人讀文字，不作為程式分支依據
    pub location: Option<Location>,
    pub related: Vec<Location>,          // 依 target-lowering 7.2 LocationKey 總排序、deduplicate
}

pub enum DiagnosticSource {
    Core,
    Codec,
    Target(TargetId),
    Pass(PassId),
    Cli,
}

pub struct Location {
    pub object_id: Option<ObjectId>,
    pub lane: Option<Lane>,
    pub time: Option<Time>,
    pub json_path: Option<String>,
    pub output_path: Option<OutputPath>,
}

pub struct EmitOptions {
    pub chart_stem: Option<String>,       // None 走 target-lowering 7.1 的固定算法
    pub loss_policy: LossPolicy,
    pub target: TargetOptions,            // 必須與 Target descriptor 對應
}

pub enum TargetOptions {
    Osu(OsuOptions),
    Quaver(QuaverOptions),
    OverKey(OsuOptions),
}
pub struct OsuOptions {
    pub hp_drain_rate: DifficultyTenths,
    pub overall_difficulty: DifficultyTenths,
}
pub struct DifficultyTenths(u8);           // constructor 只接受 0..=100；default = 50
pub struct QuaverOptions;                  // v1 無額外參數

pub enum LossCategory { DropMines, DropScroll }
pub struct LossPolicy {
    pub allowed: BTreeSet<LossCategory>,  // Default = empty，即 lossless
}

pub struct OutputFile {
    pub path: OutputPath,                 // bundle root 的已驗證單一檔名
    pub bytes: Vec<u8>,                   // 完整檔案，不是 stream fragment
}
pub struct AssetBinding {
    pub source: AssetRef,                 // 相對輸入 .bmir bundle root
    pub output_path: OutputPath,          // 已由 emitter 扁平化及碰撞檢查
}

pub struct Emission {
    pub files: Vec<OutputFile>,
    pub assets: Vec<AssetBinding>,
    pub diagnostics: Vec<Diagnostic>,     // 成功時的 warnings／quantization summary
    pub report: LoweringReport,
}

pub struct LossRecord {
    pub category: LossCategory,
    pub object_ids: Vec<ObjectId>,        // DropMines：全部 ID，去重且遞增；DropScroll：空
    pub locations: Vec<Location>,         // DropScroll：reference／initial／全部 points 的來源位置
}
pub struct QuantizationReport {
    pub object_time_values_changed: u64,
    pub control_time_values_changed: u64,
    pub non_time_numeric_values_changed: u64,
}
pub struct LoweringReport {
    pub losses: Vec<LossRecord>,          // 每種實際發生的 category 至多一筆
    pub quantization: QuantizationReport,
}

pub struct EmitFailure {
    pub diagnostics: Vec<Diagnostic>,     // 至少一個 error；沒有 partial Emission
}

pub trait Target {
    fn descriptor(&self) -> &TargetDescriptor;
    fn check(&self, chart: &Chart, options: &EmitOptions)
        -> Vec<Diagnostic>;
    fn emit(&self, chart: &Chart, options: &EmitOptions)
        -> Result<Emission, EmitFailure>;
}
```

`LossRecord` 只記錄實際發生且被 opt-in 允許的損失：例如 Quaver 原生保留 Mine 時，即使 policy 含有 `DropMines` 也不能無故刪除或記錄 loss。Scroll loss locations 必須用固定 JSON paths 指向 `.scroll.reference_beat_length_us`、`.scroll.initial_multiplier` 與每個 `.scroll.points[i]`（`i` 依 lowering 時的 canonical scroll order，並同時附原始時間），不能只回一個 `bool`。Quantization counters 以實際保留下來的 target fields 計數，checked add 不可 wrap；被丟棄的內容只進 loss record，不再重複算 quantization。

`files`、`assets`、loss ObjectIds／locations 與 diagnostics 的 deterministic 排序遵守 `target-lowering.md` 7.2。AssetBinding 的 source path 由 CLI 相對輸入 `.bmir` 所在 bundle root 安全解析，library 不把它當主機絕對路徑。Options variant 與 target 不符時回 `E_TARGET_OPTIONS`，不得把 osu OD 帶進 Quaver。

`TargetDescriptor` 用於 CLI `targets --json`，至少包括 name、backend version、extension、key-count predicate、object kinds、scroll profile、0..=i32::MAX profile range，以及各欄位的時間／數值精度（object integer ms、control f32／f64 ms 不可混為一欄）。Predicate 可以是 `Range`、`ExplicitSet`、`EvenDualStages` 等 typed capability，不要把任意 key-count 資訊壓成 single `min/max`。

`Target::check` 是 dry-run；`emit` 必須執行同等或更嚴格檢查，不能相信呼叫者一定先 call `check`。任何 error path 都不回傳 partial `files`。

穩定錯誤碼的第一批命名：

- `E_BMIR_VERSION`、`E_BMIR_DUP_ID`、`E_BMIR_LANE_RANGE`、`E_BMIR_HOLD_DURATION`
- `E_BMIR_NUMERIC_RANGE`
- `E_BMIR_OBJECT_OVERLAP`、`E_BMIR_TIMING_DUPLICATE`、`E_BMIR_FIRST_TIMING`
- `E_TARGET_KEY_COUNT`、`E_TARGET_OBJECT_KIND`、`E_TARGET_EMPTY_CHART`
- `E_TARGET_TIME_RANGE`、`E_TARGET_TIME_COLLISION`、`E_TARGET_HOLD_DURATION`、`E_TARGET_METER`
- `E_TARGET_SCROLL`、`E_TARGET_NUMERIC_RANGE`、`E_TARGET_OPTIONS`
- `E_TARGET_ASSET_COLLISION`、`E_TARGET_OUTPUT_COLLISION`、`E_BMIR_TRANSFORM_EXTENSIONS`
- `W_DROP_MINES`、`W_DROP_SCROLL`、`W_QUANTIZATION_SUMMARY`
- `W_PASS_DROP_EXTENSIONS`、`W_PASS_DROP_OBJECTS`

具體代碼在實作前可整理 prefix，但使用者測試應 assert code，不應 assert 會隨措辭調整的整段中文／英文 message。每個 transform diagnostic 的 `source` 必須是 `DiagnosticSource::Pass(pass.id())`；target 欄位不再兼作 pass 名稱。

## 5. 共享 lowering utilities

`bmir-target` 提供經單元測試的純函式：

- `time_us_to_ms(Time) -> Result<i64, QuantizeError>`：只給 integer-ms playable objects／preview，使用 widened integer 實作 `floor((us+500)/1000)`，支援負值與 i64 極限。Playable profile 在套用 loss policy 後，先拒絕任何保留下來的原始 `Time < 0`（包括 `-500 µs` preview），再呼叫此函式並檢查量化結果 `0..=i32::MAX`；不能只看 lowering 後是否為非負。
- `time_us_to_exact_ms(Time) -> Rational`：控制點微秒轉精確有理數毫秒，不先取整；同樣先通過原始非負檢查，各 backend 再降至 finite `f32`／`f64`、保存 target value，並依 0..=i32::MAX profile range 重新檢查。
- `quantize_for(target, &Chart)`：先套用明確允許的 loss policy，再執行上述原始時間檢查，依 descriptor 的 field-level precision 建立不覆寫原 Chart 的 target-time view。
- `validate_playable_intervals()`：可在不同時間 domain 重用。
- `effective_scroll()`：合併 timing／scroll event，對 osu／Quaver 同樣產生 `m * Lcur / Lref` 的確定事件迭代器，不產生 target syntax，也不先把控制時間或倍率降到 float。共享 rational formula helper 使用 arbitrary-precision 中間值／完整 cross-cancellation；只有最終 canonical numerator／denominator 超出 i128 才回 numeric error，且每個 timing point（包括 meter-only）都產生事件，不做 redundant-point elimination。
- `LoweredEvent { source: SourceRef, original_time: Time, lowered_time: LoweredTime }` 分別保存 object／timing／scroll／metadata 來源與 typed lowered time（integer ms／finite f32 ms／finite f64 ms）。`SourceRef` 是 `Object(ObjectId)`、以唯一原時間定位的 `TimingPoint(Time)`／`ScrollPoint(Time)` 或帶 JSON path 的 `Metadata`，不得假裝所有 event 都有 ObjectId。

Lowering 後 view 是後端 local artifacts，**不再序列化成另一份 .bmir 當作原始值**。否則原 IR 與 target 微秒／各種毫秒精度會出現雙重真相。含 float 的 target-local type 與保證完整 `Eq` 的 core Chart 必須是不同型別。

Target 各純 encoder 分兩層：

```text
BMIR + target options
  -> LoweredTargetChart（完全的 target value validation）
  -> format model（OsuFile / QuaDocument）
  -> bytes
```

這能讓 OverKey 重用 osu 的 format model，也讓 target parser round-trip 能直接獨立測 format model，不必把 BMIR 重新反推 beat。

Quaver 在形成完整 `QuaDocument` 後還要執行 `target-lowering.md` 5.3 的 runtime guard：於 document clone 上先 Sort，再以獨立 mixed-precision helper 複刻 `GetCommonBpm()` 的 f64 subtraction／向零截斷 int duration／reverse insertion tie，接著才執行逐步 `f32` 的 `NormalizeSVs()` multiplier mirror。不可把整條管線寫成全程 f32。Guard 檢查 common BPM、initial／normalized／暫存 multiplier 都 finite 且大於零；失敗回 `E_TARGET_NUMERIC_RANGE`，成功仍序列化原 denormalized document。公開官方 adapter 只能比較 `GetCommonBpm()` 與 normalized clone 終態；若 mirror 的暫存 transitions 也要 bit oracle，另建 pinned-source instrumented trace harness。此 mirror 是 `bmir-quaver` 的 target-specific implementation，不塞進共享 `effective_scroll()` 污染 osu／OverKey。

## 6. Transform passes

```rust
pub trait ChartPass {
    fn id(&self) -> PassId;
    fn apply(&self, chart: &Chart, options: &PassOptions)
        -> Result<PassOutput, PassFailure>;
}

pub struct PassOptions {
    pub extensions: PassExtensionPolicy,
}
pub enum PassExtensionPolicy {
    RejectNonEmpty,                    // Default
    DropAll,
}

pub struct PassOutput {
    pub chart: Chart,                  // 新值；失敗時原 Chart 不變且沒有半成品
    pub diagnostics: Vec<Diagnostic>,
}
```

第一版至少實作 mirror、explicit lane remap 與 drop mines；時間平移可稍後。**內建 v1 semantic passes 共用下列 extension contract，不由各 pass 自己選擇保留／捨棄：**

1. Pass 先掃描 chart-level 與所有 object-level extensions，包括待刪除物件上的 entries。`RejectNonEmpty`（預設）遇到任一 entry 即回 `E_BMIR_TRANSFORM_EXTENSIONS`，列出 stable extension keys、所屬 ObjectIds，並在修改前失敗。這避免 mirror 後仍保留來源 lane 私有狀態。
2. `DropAll` 是 caller 明確選擇的 Chart 轉換，不是隱含 emitter loss。Pass 先記錄原始完整性接著移除 chart extensions 與所有物件 extensions，對每個被移除的 map entry 產生 `W_PASS_DROP_EXTENSIONS`，附完整 key、所屬 ObjectId 與穩定 path；新 Chart 再執行核心操作並 validate。被 drop object 同時移除的 extensions 同樣在事前 report 中出現。
3. v1 不提供 `PreserveAll`，因為核心無法知道未知 extension 對 lane／time／object mutation 的敏感性。需要保留特定 namespace 的前端必須先把其語義翻譯回核心或自行同時改寫 extension；未來 extension-aware pass 必須另有明確 namespace contract，不得覆寫這條預設規則。

Drop objects 另外以 `W_PASS_DROP_OBJECTS` 對每個刪除 ObjectId 回報；這是直接 Chart pass audit，不偽裝成 target `DropMines` lowering record。所有 pass diagnostics 的 `source` 使用該 pass 的 stable `PassId`。

Lane remap API 不允許只提供「意外漏掉的 lanes 預設丟棄」的 map。它要完整描述來源 lanes 的去向，且 fixed output key count；多對一造成的 collision 必須報出所有相關 ObjectId。

## 7. CLI 草案

```bash
bmir validate chart.bmir
bmir inspect chart.bmir --json
bmir targets --json
bmir compile chart.bmir --target osu-mania-v14 -o out/
bmir compile chart.bmir --target quaver-v1 -o out/
bmir compile chart.bmir --target overkey-osu-v1 -o out/
```

- `validate`／`inspect` 的 stdin 用 `-`；檔案輸入預設要求 `.bmir`，內容識別不可省略。`compile` 一律要求 `-o DIR`，不把 chart＋assets 混成單一 stdout stream。
- 預設任何 error 都不發布最終 DIR，warning 不影響成功。失敗 staging 的 best-effort cleanup 與 crash residue 依 `target-lowering.md` 7.3。
- `--allow-loss drop-mines`／`--allow-loss drop-scroll` 可重複指定，但只映射至 `LossPolicy` 的兩個 v1 variants；不提供 collapse-hold flag，也不應成為 library 唯一 policy 入口。
- `--json` 的 diagnostics schema 另行版本化，隨每筆 diagnostic 輸出穩定 `source`（core／codec／target id／pass id／cli）；human 顏色與文字不作 API。
- inspect 顯示 key count、物件型別數量、首末時間、timing／scroll 數量與 warning，不執行 target-specific「自動修復」。
- CLI 只遞交 `AssetBinding` 指定的 copy plan。Emitter 已共同檢查 files＋assets destination，CLI 仍需驗證 output uniqueness、實際 filesystem name semantics、source containment／checksum 及 output DIR 不存在；不在 compile 階段覆寫其中一個。
- Chart bytes 與所有 asset source 都成功寫入同一層 staging 後，才用 no-replace atomic directory rename 發布。測試必須模擬資產讀取失敗、第二個資產失敗、rename 競爭及既有 DIR，證明不是只靠單檔 atomic rename 就宣稱整包交易。

## 8. 測試策略

### 8.1 Core unit／property tests

1. `1K`、4K、5K、7K、10K、11K、`u32::MAX` 的 key-count value test；大 key count 不應導致按 K 配置記憶體的無謂爆炸。
2. Lane `K-1` 合法、`K` 錯誤；full lane map 缺少 lane 或多對一碰撞。
3. Tap／Hold／Mine、同時間不同 lane chord、hold end 等於下一 head、同時同 lane head、重疊 Hold。
4. i64 極限附近的量化、負數 half-ms table、i128 Rational 最終 overflow、約分與零／分母符號。加入 `m = 10^20`、`Lcur = Lref = 10^20` 這類「中間乘積超出 i128、約分後結果合法」案例，以及最終 canonical numerator／denominator 超界的對照組，確認結果不依賴乘除順序。
5. Canonical `.bmir` round-trip、byte-determinism、unsorted arrays、core 與 nested extension duplicate JSON keys、bad versions、unknown fields、extension preservation；extension numbers 包含 `18446744073709551617`、任意 exponent、`1e0` 與 `-0`，確認不經 `f64` 且 token round-trip。
6. First timing point、duplicate timing、scroll zero／negative、tempo shorter than 1 µs 等數值邊界；所有 metadata required／optional fields、source、unicode fields、tags 的 Unicode control injection（含 NUL／CR／LF）都須拒絕。重複 tag（包括非相鄰重複）也必須以後出現元素的 JSON path 拒絕，不得存入 `BTreeSet` 時順便靜默去重。
7. `mirror(mirror(chart)) == chart`；canonicalize idempotence；合法變換後的 chart 仍通過 validation。
8. 每個內建 semantic pass 在非空 extensions 下預設失敗且不變更原圖；`DropAll` 精確列出被移除 keys／ObjectIds，非法 remap 與 drop objects 有完整 audit diagnostics／PassId。

Property tests 優先以生成的語義合法小型圖為主；任意 bytes fuzz 則用於 JSON／target parser，確保錯誤而不是 panic。

### 8.2 Target golden tests

每個 target 至少：

- 1K／最小 key、4K、5K、7K、最大初版 key，以及超界值不是透過截斷成功。
- Tap、chord、Hold、Mine（支援者）、無音訊、Unicode／quote metadata、空譜面拒絕。
- 全部 lane 的 `x` inverse test（osu／OverKey）；Quaver `Lane = lane+1`。
- 500 µs 邊界、sub-ms Hold collision／零長度 Hold 不可 opt-in 降級、最後 tail 是 chart 最後事件。各原始時間欄位都測負值，preview 明確涵蓋 `-1`、`-500`、`-501 µs`，三者在 playable profiles 均拒絕。
- Object／preview 的 `i32::MAX`、`i32::MAX + 1` ms 邊界與對應 µs tie；控制點的小數毫秒保留、float 上限，以及長時間軸下的 f32 控制點撞值／順序錯誤檢查。
- 單一與多個 BPM、meter 改變、同時 tempo＋scroll、scroll initial、無 scroll 與明確等速 scroll。Osu 同刻 uninherited→inherited 行序與解碼後有效值各有 golden；另有 meter-only timing point 前後同為非 1 SV 的案例，證明第二個 timing point 的 inherited SV 未被省略、decoder reset 後仍維持正確速度。
- Quaver／osu 只改 `Lref` 會改變補償倍率；同比例縮放 `Lref` 與全部 `m` 保持 Q／SV；降 float 前的 exact event 符合核心公式。中間乘積超界但約分後合法的 Q／SV 必須成功。
- Quaver 先經 `Qua.Parse()`／Sort，再逐 bit 對照 `GetCommonBpm()` 與 `WithNormalizedSVs()` 的公開終態。Derived overflow／underflow、`scroll: null` 與明確 ScrollMap、initial 與中段 multiplier、common-BPM tie，以及只改最後 Hold end 改變 base BPM 的案例均須覆蓋；guard 失敗沒有 partial `.qua`，成功時仍輸出 denormalized SliderVelocities。暫存 transitions 另以 pinned-source instrumented trace harness 比較，不能要求未修改的公開 API 回傳區域變數。
- Common-BPM 必要 golden 使用 `0 ms/A`、`0.1 ms/A`、`8_388_608 ms/B`、最後物件 `16_777_215 ms`，確認 f64→int 算法讓 A／B duration 同為 `8_388_607` 並由 reverse insertion tie 選 B，且 f32-subtraction 錯誤實作會被抓到。另有 timing points 在最後物件之後的案例，確認其不貢獻 duration、卻仍參與 Normalize 及 guard。
- 需要的資產 flatten mapping、asset↔asset 與 chart↔asset 同名衝突、path traversal／symlink escape／逗號／引號拒絕、重複 AssetRef dedup。
- `chart_stem: None` 的 ASCII sanitization、空 metadata fallback、120-byte truncation、完整 Windows device names（含 `CONIN$`、`CONOUT$`、COM／LPT superscript digits），以及顯式 stem／資產 basename 驗證；OD／HP 的 0、10、超界、非 0.1 步進與固定一位小數輸出。
- 相同輸出連續 emit 兩次 byte-identical，files／assets／loss records／diagnostics 順序也一致。另將 objects／timing／scroll arrays 以不同合法排列輸入，確認 canonical bytes、loss related locations、diagnostic primary／related locations 與 collections 都依 7.2 總排序而非輸入順序；完全相同的 related entries／diagnostics 均 deduplicate。

### 8.3 獨立相容性驗證

- `.osu`：以獨立 parser 或 osu decoder 讀回，不只比對自己的 struct；建立人工審核的小型 expected files。
- `.qua`：以獨立 YAML parser 做語法測試。Quaver.API adapter 以 `Qua.Parse(output_bytes)` 取得已 Sort、已 validation 的 denormalized map（或直接模型則先明確 Sort），保存 `GetCommonBpm()` 後呼叫 `WithNormalizedSVs()`，逐 bit 比較 common BPM、最終 initial 與完整 normalized SliderVelocities。公開 API 不宣稱能觀測暫存 states；若執行暫存 trace 測試，另以同一 pinned source 加 instrumentation 的 harness 執行並比較 transition trace。兩條路徑都確認原 parsed document／輸出 bytes 仍是 `BPMDoesNotAffectScrollVelocity: false` 的 denormalized model。
- OverKey：正式實作與自動化 compatibility corpus 全部使用 Rust。以獨立 test-only decoder 重放指定 revision 的 probe／full／info parser views，驗證 4K／7K、長押、chord 與 metadata，明確拒絕目前不可遊玩的 5K／6K；不得依賴 parser 對非法資料 clamp 的行為來掩蓋 bug。另以未提交的 adapter 或人工流程對實際 C++ parser／遊戲做 smoke test，並區分兩種證據。
- Real-game smoke checklist 保存 backend version、profile 與測試結果；其結果與自動 golden tests 分開，不把人工通過混成 CI 綠燈。

### 8.4 驗收不變量

在任何支援組合上，對輸出與 IR 比對：

1. key count 與每個物件 lane 精確相等（target 1-based／x 已還原）。
2. 每個 head／tail 恰好等於規定的 `time_us_to_ms`。
3. 物件種類與數量一致，除非明確允許的 loss 有完整 ObjectId report。
4. 成功輸出沒有 target validation error；失敗沒有 partial output。
5. 明確 ScrollMap 在降 float 前的每個事件精確等於 `m * Lcur / Lref`；輸出後則依 target 規格解析控制點，osu 驗證解碼後有效 SV，Quaver 比較 mixed-precision base BPM、f32 normalize 公開終態及可用的 instrumented transition trace。不得以理想 Rational 與 runtime float 直接精確相等作為錯誤的驗收條件。
6. Rational 到 binary32／binary64 的最終轉換以獨立推導的固定 IEEE bit patterns 驗證雙重捨入反例、ties-to-even、subnormal 與 overflow；至少有一條 backend end-to-end case 同時檢查 format model 與重新解析的文字輸出。

## 9. 建議實作順序

1. **Core foundation**：newtypes、Rational、Chart、validation、extension map、單元測試。
2. **`.bmir` v1**：JSON grammar、canonical codec、schema、fixtures、property tests。
3. **Target 基礎**：diagnostics、loss policy、quantization、target trait、CLI validate／inspect。
4. **osu!mania**：完整格式 lowering 與 lane／time／tempo／scroll tests。
5. **Quaver**：YAML interop、keys 1–10、Mine、BPM-compensated denormalized SV、common-BPM f64→int mirror、逐步 f32 runtime normalization、公開終態／instrumented trace 驗證與 meter 限制。
6. **OverKey**：compatibility profile、獨立 Rust parser-view decoder，以及實際支援的 4K／7K integration tests（5K／6K 必須拒絕）。
7. **Transforms 與 compile CLI**：mirror、完整 lane remap、extension policy、explicit loss、資產 copy plan、staging directory＋no-replace atomic publish。
8. 最後才排入 `.osu`／`.qua` importer、DSL／音樂拍點 resolver 或更多 targets。Importer 的未知欄位 preservation 是另一項設計工作，不應拖慢第一條可驗證的 `DSL -> BMIR -> targets` 路徑。

每個階段應在下一階段前完成該層測試，避免同時用未驗證的 Rational、時間量化與 YAML emitter 排查跨層誤差。
