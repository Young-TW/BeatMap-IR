# 外部相容性驗證紀錄

## 2026-12-31：可重複執行的 interop

`interop/run.sh` 編譯各遊戲自己的程式碼，印出它從 BMIR 輸出讀到的內容，再和 `interop/expected` 比對。案例包含 `python/examples/demo.py` 的輸出，其音符時間與 lane 另以獨立計算核對過。CI 也會執行。

| 遊戲 | 使用的程式碼 | 檢查內容 |
| --- | --- | --- |
| OverKey `5a1ada6` | `map`、`scroll`、`hitsounds`、`play` | 音符、到判定線的距離、實際播放的音效檔、支援的鍵數、完美自動遊玩 |
| Quaver.API `da97eba` | `Qua.Parse`、`WithNormalizedSVs` | 全部欄位，含取樣、圖層、書籤、scroll group |
| osu!(lazer) `2026.1204.0` | NuGet `ppy.osu.Game.Rulesets.Mania` | 舞台、音符、控制點、kiai、音效、設定 |

### 真實譜面

以本機的 918 個檔案測試，其中 204 張不是 mania。其餘 714 張（712 張 `.osu`、2 張 `.qua`）全部匯入與輸出成功，沒有任何 loss，再次匯入後的內容也相同。遊戲讀到的內容在經過 BMIR 前後的比較結果：

- osu!(lazer)：712 張全部相同。
- Quaver.API：2 張全部相同。樣本很少，且都沒有使用 SV，所以 Quaver 的 SV 只由 fixtures 涵蓋。
- OverKey：694 張相同，18 張不同，原因見下。

比較時忽略下列不影響遊玩的差異：第一個 timing point 整小節前移、空的 Unicode 標題、檔名大小寫與音訊副檔名、0.02 以內的顯示捨入。

### 已知差異

- **OverKey 在第一個 timing point 之前忽略同一時刻的 SV**，osu!(lazer) 則會套用。BMIR 採用 lazer 的行為，所以那 18 張譜面開頭幾個音符在 OverKey 中的速度會不同。
- **長押的取樣音量**：osu!(lazer) 取長押結束時的設定，OverKey 取開始時的設定。BMIR 保存開始時的設定。
- 低於 1% 的取樣音量存成 1%；遊戲實際播放時都會提高到 5%。

以下是較早的一次性紀錄。

## 2026-12-19

本節記錄 **2026-12-19** 在開發環境執行的外部 smoke verification。這些檢查與 `cargo test --workspace --all-features` 分開；不是 CI 的必要服務，也不能取代 target parser／runtime 的後續版本驗證。

正式 library、CLI 與自動化 compatibility decoder 全部是 Rust。本頁使用的 C++／C# adapters 只存在於臨時 `/tmp/opencode` 目錄，不是專案依賴，也沒有加入 FFI。

### OverKey：實際 C++ parser

### 版本與範圍

- Source：`../OverKey`
- Commit：`fb73e7e8690d4943489be9c8c468c13a0c17e730`
- Profile：`overkey-osu-v1`，只接受 `{4, 7}`。
- 以獨立臨時 C++ adapter 編譯原始 `src/map.cpp`，直接呼叫 `probeBeatmap()`、`loadBeatmapInfo()` 與 `loadBeatmap()`。
- 原有 `tests/test_core.cpp` 也在此前執行通過：**98 checks，0 failures**。

### 結果

人工 golden `4k_roundtrip.osu`、`7k_roundtrip.osu`、`metadata_audio.osu` 均由實際 C++ parser 成功讀取：

- 4K／7K key count、每個 lane、chord 與所有 head times 正確。
- Tap 的 `ManiaNote.endTime` 均為 `-1`；Hold tails 分別為 2000、1800、1500 ms。
- `metadata_audio` 的 preview 為 4250 ms，audio 為 `song.ogg`，background 為 `cover.jpg`。
- 普通 `Title`／`Artist` 與 Unicode 欄位依現行 parser 預期分流；info view 使用普通欄位。
- `loadBeatmapInfo().lengthMs` 分別為 1000、1000、500 ms，只計算最後 note head，沒有被誤寫成 Hold tail。
- `overkey-reference/7k_taps_and_hold.osu` 還原為兩個 Tap 加一個 Hold：`(0,1000,-1)`、`(6,1200,-1)`、`(3,1400,1800)`，head-only info length 為 1400 ms。

這證明指定 revision 的**實際 parser** 接受輸出且還原預期語義。它不是宣稱已在 OverKey 圖形遊戲中實際遊玩；GUI／gameplay load 仍是獨立人工驗收項目。

### Quaver：官方 Quaver.API public adapter

### 版本與範圍

- Source commit：`da97eba4b4ab566a4234b6c81aa2d39613dc1d6d`。
- 官方 `Quaver.API.csproj` target 為 `netstandard2.1`。
- 臨時 adapter 在 Linux／NixOS 以 .NET SDK `8.0.428`、runtime `8.0.34` 執行。
- 使用未修改的公開 `Qua.Parse(byte[])`、`GetCommonBpm()`、`Sort()` 與 `WithNormalizedSVs()`；沒有讀取私有 local variables。

### 實際 BMIR 輸出

對 Rust CLI 實際發布的 `complete.qua`：

| Public state | Bit pattern / value |
| --- | --- |
| `GetCommonBpm()` | `0x42F00000` = 120 |
| `WithNormalizedSVs().InitialScrollVelocity` | `0x3F800000` = 1 |
| 唯一 normalized SV | `StartTime = 60000` (`0x476A6000`), `Multiplier = 1.5` (`0x3FC00000`) |
| 原始 parsed model | 仍是 denormalized，保留兩個 Q points |

`WithNormalizedSVs()` 沒有修改原 parsed model。成功 guard 後正式輸出仍是 denormalized YAML，而非 normalized clone。

### Mixed-precision 必要 golden

直接建立指定 case（`0 ms/A`、`0.1 ms/A`、`8388608 ms/B`、最後物件 `16777215 ms`），明確 `Sort()` 後：

| Public state | Bit pattern / value |
| --- | --- |
| `GetCommonBpm()` | `0x43160000` = B / 150，而非錯誤 f32-subtraction 實作會選的 A |
| null-scroll normalized initial | `0x3F4CCCCD` = 0.8 |
| 唯一 normalized SV | `StartTime = 8388608` (`0x4B000000`), `Multiplier = 1` (`0x3F800000`) |

這同時驗證 f64 subtraction／int truncation 與 reverse-insertion tie 的公開可觀測結果。這次實際 runtime 是 .NET 8；文件不將特定 CLR 的 Dictionary enumeration 行為宣稱為所有 CLR 可移植保證。Rust 實作使用明確 insertion-order algorithm。

Pinned upstream restore 顯示其舊第三方套件的安全性／相容性 warnings；這些套件只存在於臨時官方 adapter，**沒有進入 BMIR Rust dependency graph**。

### Rust CLI 與人工 goldens

實際 `bmir` binary 也完成了以下流程：

- `validate`、`inspect --json`、`targets --json` 成功。
- `complete-no-mine.osu` 以及三份 OverKey 輸出與人工審核 goldens **byte-for-byte 相同**。
- `complete.qua` 成功發布，Serde YAML 的合法縮排／float scalar style 與人工檔不同；重新解析後的完整 semantic state 與 normalized replay 相符，並由上述官方 API adapter 驗證。
- 未指定 `DropMines` 的 osu compile 回 exit 1，沒有建立 destination。
- 所需 asset copy plans 均有實際檔案發布；CLI smoke 使用的媒體只是格式無關的測試 bytes，不代表已在遊戲解碼播放。

### JSON Schema corpus

以獨立 Draft 2020-12 validator 重跑 `schema/bmir-v1.schema.json`：8 個 core-valid 與 9 個 semantic-only fixtures 全數通過 schema，21 個 schema-invalid fixtures 全數被拒絕。Semantic-only 文件之後仍必須由 Rust core validation 拒絕，不能把通過 JSON Schema 當成合法譜面。

## 保留的人工驗收界線

以上都是執行遊戲的 parser 與遊玩邏輯，沒有啟動圖形客戶端。osu!、Quaver 或 OverKey 的實際遊玩仍需人工驗收，並應記錄遊戲版本、target、輸入 SHA-256 與結果。
