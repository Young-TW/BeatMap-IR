# BeatMap IR

BeatMap IR（BMIR）是一個 target-neutral 的下落式音遊譜面中介表示。它可以匯入 `.osu` 與 `.qua`，也可以用 Python 或內建的拍點語言寫譜，再輸出成 osu!mania、Quaver 或 OverKey 可讀取的格式。

```text
.osu / .qua / .osz / .qp        .bmdsl / Python
           │ import               │ 拍點解析
           └──────────┬───────────┘
                      ▼
               BMIR v1（.bmir）
                      │ validate → 明確的轉換 passes → target lowering
                      ▼
          osu!mania / Quaver / OverKey
```

## 核心原則

- 譜面 lane 數使用任意非零 `u32`，核心沒有 4K／7K 限制。
- 音符使用相對音訊原點的絕對微秒時間，不讓後端再次依 BPM 移動音符。
- Tap、Hold、Mine 與全域正向 step scroll 是 v1.0 的核心語義；音效、停止／反向捲動、捲動群組、kiai、書籤等由 v1.1 的可選 `features` 提供。
- 所有核心時間與有理數都是精確整數運算，不經浮點近似；extension JSON number token 也原樣保留。
- **IR 能表示不代表 target 能遊玩。** 後端會檢查 key 數、物件與捲動能力，預設不靜默刪音符、合併 lane、縮短 Hold 或捨棄 scroll。其他存不下的資料會逐項列在 loss report。
- `.bmir` 是具格式識別、版號與明確整數／有理數編碼的 UTF-8 JSON；parser 會拒絕重複欄位與未知核心欄位。
- 判定窗、計分與長押寬限屬於遊戲，不編進共用 IR 語義。

## 支援的 target

| Target ID | 輸出 | Key counts | Mine | Scroll | 需要許可才能輸出的情況 |
| --- | --- | --- | --- | --- | --- |
| `osu-mania-v14` | `.osu` v14 | 1–10 | 無 | 正向，0.01–10 倍 | Mine；停止、反向、群組、漸變捲動；超出範圍的倍率 |
| `osu-mania-dual-v14` | `.osu` v14，兩個相同大小的舞台 | 12–20 的偶數 | 無 | 同上 | 同上 |
| `quaver-v1` | `.qua` | 1–10，可再加 scratch | 有 | 全部 | 無；但 meter 只接受 3／4 |
| `overkey-osu-v1` | OverKey 讀取的 `.osu` | 1–10 | 無 | 正向，0.01–10 倍 | 同 osu |
| `overkey-qua-v1` | OverKey 讀取的 `.qua` | 1–10，含 scratch | 無 | 全部 | Mine |

每個 target 保留哪些可選特性，可用 `bmir targets --json` 查看。

所有 emitter 都會再次執行核心與 target validation；失敗不會產生 partial emission。量化、量化後碰撞、非有限數值與資產檔名衝突都是錯誤，不能靠刪資料換取成功輸出。

## Python

`bmir` 套件用一支 Python 程式產生整首歌的所有難度，並一次輸出給多款遊戲：

```python
from bmir import Osu, Quaver, Song, rows

song = Song(title="Example", artist="Composer", creator="Mapper", audio="audio.ogg", bpm=180)
chart = song.chart("4K Hard", keys=4, od=8)
chart.place(0, rows("x... .x.. ..x. ...x", step="1/4") * 16)
song.build("dist", [Osu(), Quaver()])
```

以 `pip install ./python` 安裝（需要 Python 3.11 與 Rust）。說明見 [`docs/python-api.md`](docs/python-api.md)，完整範例見 [`python/examples/demo.py`](python/examples/demo.py)。

## CLI

需要 Rust 1.85 或更新版本。發布輸出支援 Linux 與 macOS；Windows 沒有可用的原子「不覆蓋」目錄更名，因此 `compile` 與匯入壓縮檔會直接回報不支援。建置與查看指令：

```bash
cargo build --release
./target/release/bmir --help
./target/release/bmir targets --json
```

`validate`、`inspect`、`compile` 與 `transform` 都直接接受 `.bmir`、`.bmdsl`、`.osu` 與 `.qua`。驗證與檢視另外支援從 stdin 讀取 `.bmir`（`-`）：

```bash
./target/release/bmir validate chart.bmir
./target/release/bmir validate - --json < chart.bmir
./target/release/bmir inspect chart.bmir --json
```

### 匯入

```bash
./target/release/bmir import song.osu          # 在旁邊產生 song.bmir
./target/release/bmir import mapset.osz        # 解壓到 mapset/，並轉換每張譜面
```

匯入的是遊戲實際套用的內容：超出遊戲上下限的數值會先套用限制，無法表示的設定會列為警告。疊在一起或互相重疊的音符預設是錯誤，加上 `--repair` 才會移除或縮短。只支援 osu!mania 原生譜面，不轉換其他模式。

### 編譯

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

`clamp-scroll` 則把超出範圍的倍率改成遊戲的上下限，保留其餘捲動。

多個輸入會成為同一個譜面集，共用音訊與圖片。`--archive` 直接產生遊戲可匯入的壓縮檔：

```bash
./target/release/bmir compile easy.osu hard.osu --target quaver-v1 --archive -o song.qp
./target/release/bmir compile a.bmir b.bmir --target osu-mania-v14 --archive -o song.osz
```

這些選項不是自動修復：成功報告會列出實際損失與被刪除的 ObjectId／scroll 來源位置。Quaver 原生保留 Mine，因此即使帶入 `drop-mines` permission，也不會藉此刪除 Mine。

其他編譯選項：

- `--chart-stem STEM`：明確指定輸出譜面 basename。
- `--od DECIMAL`、`--hp DECIMAL`：輸出 `.osu` 時的難度，接受 `0.0..=10.0` 的 0.1 步進十進位值。省略時使用譜面內的值，再其次是 5.0。
- `--json`：輸出版本化、可機讀的 diagnostics／compile report；成功與錯誤文件分流到 stdout／stderr。

### 轉換

```bash
./target/release/bmir transform in.bmir -o out.bmir --mirror
./target/release/bmir transform in.bmir -o out.bmir --remap 0,1,2,4 --keys 5 --shift-us -500
```

可用的轉換依固定順序執行：`--drop-mines`、`--mirror`、`--remap`、`--shift-us`。輸出不會覆蓋既有檔案；譜面有引用檔案時，輸出必須和輸入在同一個目錄。

### 資產與發布安全

音訊與背景路徑相對於輸入 `.bmir` 所在 bundle root。CLI 會：

1. 檢查 source containment、檔案類型與選用的 SHA-256。
2. 在寫入前檢查輸出及資產名稱衝突，包括大小寫／Unicode normalization 衝突。
3. 將譜面與所有資產先寫入 staging，重讀驗證 bytes。
4. 以 `renameat2(RENAME_NOREPLACE)`（Linux）或 `renameatx_np(RENAME_EXCL)`（macOS）原子發布整個新目錄或壓縮檔；既存 destination 不會被覆蓋，失敗時不留下半份正式輸出。

`compile` 不接受 stdin，因為資產解析需要輸入檔案的 bundle root。程式庫 emitter 本身則是純計算，只回傳檔案 bytes 與 asset copy plan，不直接存取主機檔案系統。

## Rust workspace

- `crates/bmir-core`：核心型別、精確 Rational、validation、strict JSON codec、canonical writer、diagnostics 與可審計 transforms。
- `crates/bmir-target`：Target API、能力描述、共用量化、effective scroll、loss report、資產／輸出規劃。
- `crates/bmir-osu`：osu!mania v14 lowering 與純 `.osu` encoder。
- `crates/bmir-quaver`：Quaver YAML model、lowering、denormalized SV 與 runtime normalization guard。
- `crates/bmir-overkey`：OverKey 的能力宣告；直接使用 osu 與 Quaver 的 encoder。
- `crates/bmir-import`：`.osu` 與 `.qua` 匯入，不存取檔案系統。
- `crates/bmir-dsl`：`.bmdsl` 拍點語言。
- `crates/bmir`：對外 facade；以 `osu`、`quaver`、`overkey` 或 `all-targets` features 選用後端。
- `crates/bmir-bundle`：一次編譯多張譜面與多款遊戲、壓縮檔輸出與原子發布；CLI 與 Python 共用。
- `crates/bmir-cli`：`bmir` 執行檔與壓縮檔匯入。
- `crates/bmir-python`：Python 套件的原生模組；套件本身在 `python/`。

## 測試與驗證

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
```

Python 套件的檢查在 `python/` 下執行，需要 [uv](https://docs.astral.sh/uv/)：

```bash
uv sync
uv run ruff format --check . && uv run ruff check . && uv run mypy
uv run pytest
```

`fixtures/` 包含合法／非法核心 corpus、人工審核的 `.osu`／`.qua` goldens 與 OverKey reference parser case。`schema/bmir-v1.schema.json` 供外部前端及 CI 使用；Rust semantic validation 仍是 overlap、collision 與 temporal rules 的權威。

以下檢查使用遊戲自己的程式碼，需要 C++ 編譯器、.NET 10 SDK 與 uv：

```bash
interop/run.sh                       # 比對 fixtures；也可指定 overkey、quaver 或 osu
CORPUS=DIR interop/run.sh osu        # 比對真實譜面經過 BMIR 前後，遊戲讀到的內容
BMIR_CORPUS=DIR cargo test --release -p bmir-import --test corpus
```

CI 每週執行一次 interop，遊戲改版造成的差異會直接顯示為失敗。

## 規格文件

- [`docs/bmir-v1.md`](docs/bmir-v1.md)：核心資料模型、序列化、時間與驗證規則。
- [`docs/dsl.md`](docs/dsl.md)：`.bmdsl` 拍點語言。
- [`docs/python-api.md`](docs/python-api.md)：Python 前端的使用說明與實作。
- [`docs/target-lowering.md`](docs/target-lowering.md)：各 target 的能力、精確 lowering、diagnostics 與輸出安全規格。
- [`docs/rust-implementation.md`](docs/rust-implementation.md)：crate 邊界、API、CLI 與測試契約。
- [`fixtures/README.md`](fixtures/README.md)：測試資料內容、預期結果與人工 golden 的推導。
- [`docs/compatibility-verification.md`](docs/compatibility-verification.md)：以遊戲程式碼驗證的方法、結果與已知差異，以及尚未執行的圖形客戶端驗收界線。

## 授權

[GNU Affero General Public License v3.0](LICENSE)（`AGPL-3.0-only`）
