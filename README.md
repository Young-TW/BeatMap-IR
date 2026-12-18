# BeatMap IR

BeatMap IR（BMIR）是一個 target-neutral 的下落式音遊譜面中介表示。前端可以把高階語言或 DSL 編譯成 **`.bmir`**，再由後端輸出成 osu!mania、Quaver、OverKey 可讀取的格式。

```text
高階語言 / DSL / importer
          │ 音樂時間解析、物件生成
          ▼
     BMIR v1（.bmir）
          │ validate → 明確的轉換 passes
          ▼
 osu!mania / Quaver / OverKey compatibility profile
```

## 核心原則

- 譜面 lane 數使用任意非零 `u32`，核心沒有 4K／7K 限制。
- 音符使用相對音訊原點的絕對微秒時間，不讓後端再次依 BPM 移動音符。
- Tap、Hold、Mine 與全域正向 step scroll 是 v1 的核心語義。
- **IR 能表示不代表 target 能遊玩。** 後端會檢查 key 數、物件與捲動能力，預設不靜默刪音符、合併 lane 或捨棄效果。
- `.bmir` 是具格式識別、版號與明確整數／有理數編碼的 UTF-8 JSON。
- 判定窗、計分與長押寬限屬於遊戲，不編進共用 IR 語義。

## 設計文件

- [`docs/bmir-v1.md`](docs/bmir-v1.md)：核心資料模型、序列化、時間與驗證規則。
- [`docs/target-lowering.md`](docs/target-lowering.md)：osu!mania、Quaver、OverKey 的能力與 lowering 規則。
- [`docs/rust-implementation.md`](docs/rust-implementation.md)：Rust crate 邊界、公開 API 草案、測試與實作階段。

> 目前狀態：**設計階段**。此階段尚未加入 Rust 實作；實作時需以這三份文件作為可測試的規格，而非另行建立互相矛盾的資料模型。
