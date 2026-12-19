# BeatMap IR

BeatMap IR（BMIR）是一個 target-neutral 的下落式音遊譜面中介表示。前端可以把高階語言或 DSL 編譯成 **`.bmir`**，再由 Rust 後端輸出 osu!mania、Quaver 或 OverKey 可讀取的格式。

```text
高階語言 / DSL / importer
          │ 音樂時間解析、物件生成
          ▼
     BMIR v1（.bmir）
          │ validate → 明確的轉換 passes → target lowering
          ▼
 osu!mania / Quaver / OverKey compatibility profile
```

## 核心原則

- 譜面 lane 數使用任意非零 `u32`，核心沒有 4K／7K 限制。
- 音符使用相對音訊原點的絕對微秒時間，不讓後端再次依 BPM 移動音符。
- Tap、Hold、Mine 與全域正向 step scroll 是 v1 的核心語義。
- 所有核心時間與有理數都是精確整數運算，不經浮點近似；extension JSON number token 也原樣保留。
- **IR 能表示不代表 target 能遊玩。** 後端會檢查 key 數、物件與捲動能力，預設不靜默刪音符、合併 lane、縮短 Hold 或捨棄 scroll。
- `.bmir` 是具格式識別、版號與明確整數／有理數編碼的 UTF-8 JSON；parser 會拒絕重複欄位與未知核心欄位。
- 判定窗、計分與長押寬限屬於遊戲，不編進共用 IR 語義。

## 目前實作

此 repository 已包含完整 Rust workspace、library、CLI、JSON Schema 與測試 fixtures。第一版是 **BMIR → target** 工具；尚未提供 `.osu`／`.qua` importer 或音樂拍點 DSL resolver。

| Target ID | 輸出 | Key counts | 物件／scroll | 重要限制 |
| --- | --- | --- | --- | --- |
| `osu-mania-v14` | `.osu` v14 | 1–10 | Tap／Hold；原生 scroll | Mine 必須明確允許 `drop-mines`。 |
| `quaver-v1` | `.qua` | 1–10 | Tap／Hold／Mine；原生 scroll | 只接受 3／4 meter；輸出 denormalized SV，並先在 clone 上執行 common-BPM／normalization runtime guard。 |
| `overkey-osu-v1` | OverKey 相容 `.osu` v14 | **只有 4、7** | Tap／Hold；不保留 scroll | 對應 OverKey `fb73e7e` 的實際可遊玩 profile；5K／6K 不因低階 parser 能映射就視為支援。 |

所有 emitter 都會再次執行核心與 target validation；失敗不會產生 partial emission。量化、量化後碰撞、非有限數值與資產檔名衝突都是錯誤，不能靠刪資料換取成功輸出。

## CLI

需要 Rust 1.85 或更新版本。建置與查看指令：

```bash
cargo build --release
./target/release/bmir --help
./target/release/bmir targets --json
```

驗證與檢視支援檔案或 stdin（`-`）：

```bash
./target/release/bmir validate chart.bmir
./target/release/bmir validate - --json < chart.bmir
./target/release/bmir inspect chart.bmir --json
```

編譯時必須指定 target 與一個**尚不存在**的輸出目錄：

```bash
./target/release/bmir compile chart.bmir --target quaver-v1 -o out/quaver
./target/release/bmir compile chart.bmir --target osu-mania-v14 -o out/osu
./target/release/bmir compile chart.bmir --target overkey-osu-v1 -o out/overkey
```

若 target 不支援某種核心內容，loss permission 必須由呼叫者逐項明確指定，可重複使用：

```bash
./target/release/bmir compile chart.bmir \
  --target osu-mania-v14 \
  --allow-loss drop-mines \
  -o out/osu-no-mines

./target/release/bmir compile chart.bmir \
  --target overkey-osu-v1 \
  --allow-loss drop-mines \
  --allow-loss drop-scroll \
  -o out/overkey-reduced
```

這些選項不是自動修復：成功報告會列出實際損失與被刪除的 ObjectId／scroll 來源位置。Quaver 原生保留 Mine，因此即使帶入 `drop-mines` permission，也不會藉此刪除 Mine。

其他編譯選項：

- `--chart-stem STEM`：明確指定輸出譜面 basename。
- `--od DECIMAL`、`--hp DECIMAL`：osu／OverKey 難度，接受 `0.0..=10.0` 的 0.1 步進十進位值。
- `--json`：輸出版本化、可機讀的 diagnostics／compile report；成功與錯誤文件分流到 stdout／stderr。

### 資產與發布安全

音訊與背景路徑相對於輸入 `.bmir` 所在 bundle root。CLI 會：

1. 檢查 source containment、檔案類型與選用的 SHA-256。
2. 在寫入前檢查輸出及資產名稱衝突，包括大小寫／Unicode normalization 衝突。
3. 將譜面與所有資產先寫入 staging，重讀驗證 bytes。
4. 在 Linux 以 `renameat2(RENAME_NOREPLACE)` 原子發布整個新目錄；既存 destination 不會被覆蓋，失敗時不留下半份正式輸出。

`compile` 不接受 stdin，因為資產解析需要輸入檔案的 bundle root。程式庫 emitter 本身則是純計算，只回傳檔案 bytes 與 asset copy plan，不直接存取主機檔案系統。

## Rust workspace

- `crates/bmir-core`：核心型別、精確 Rational、validation、strict JSON codec、canonical writer、diagnostics 與可審計 transforms。
- `crates/bmir-target`：Target API、能力描述、共用量化、effective scroll、loss report、資產／輸出規劃。
- `crates/bmir-osu`：osu!mania v14 lowering 與純 `.osu` encoder。
- `crates/bmir-quaver`：Quaver YAML model、lowering、denormalized SV 與 runtime normalization guard。
- `crates/bmir-overkey`：4K／7K compatibility policy 與獨立 Rust parser-view decoder tests。
- `crates/bmir`：對外 facade；以 `osu`、`quaver`、`overkey` 或 `all-targets` features 選用後端。
- `crates/bmir-cli`：`bmir` 執行檔與原子 bundle publish。

## 測試與驗證

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
```

`fixtures/` 包含合法／非法核心 corpus、人工審核的 `.osu`／`.qua` goldens 與 OverKey reference parser case。`schema/bmir-v1.schema.json` 供外部前端及 CI 使用；Rust semantic validation 仍是 overlap、collision 與 temporal rules 的權威。

osu!mania 與 Quaver 測試使用獨立格式 parser replay，Quaver 另逐狀態驗證 mixed-precision common BPM 與逐步 `f32` normalization。OverKey 自動化測試完全是 Rust，不連結 C++／FFI；人工 golden 另以指定 revision 的原始 C++ parser 做外部 smoke validation，兩種證據不混為一般 Cargo test。

## 規格文件

- [`docs/bmir-v1.md`](docs/bmir-v1.md)：核心資料模型、序列化、時間與驗證規則。
- [`docs/target-lowering.md`](docs/target-lowering.md)：三個 target 的能力、精確 lowering、diagnostics 與輸出安全規格。
- [`docs/rust-implementation.md`](docs/rust-implementation.md)：crate 邊界、API、CLI 與測試契約。
- [`fixtures/README.md`](fixtures/README.md)：測試資料內容、預期結果與人工 golden 的推導。
- [`docs/compatibility-verification.md`](docs/compatibility-verification.md)：實際 OverKey C++ parser／官方 Quaver.API 外部驗證紀錄，以及尚未執行的圖形客戶端驗收界線。
