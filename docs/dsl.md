# `.bmdsl` 譜面語言

用拍點寫譜的純文字格式。所有拍點先以有理數精確換算，最後才捨入到 1 µs，所以長譜面不會累積誤差。

```text
title "Example"
artist "Composer"
creator "Mapper"
difficulty "4K Hard"
tags demo short

keys 4
audio "audio.ogg"
offset 120ms        # 第 0 拍在音訊中的時間
bpm 0 180
bpm 32 200          # 從第 32 拍開始
meter 0 4
scroll 16 3/2       # 第 16 拍起，捲動為 1.5 倍
od 8

pattern stairs {
  step 1/4
  x...
  .x..
  ..x.
  ...x
}

at 0 {
  repeat 4 {
    play stairs
  }
  rest 1
  [..x              # 第 1 軌開始長押
  |.x.
  ]..m              # 長押結束，第 4 軌是地雷
}
```

直接編譯，或先轉成 `.bmir`：

```bash
bmir compile chart.bmdsl --target quaver-v1 -o out
bmir import chart.bmdsl
```

## 規則

- 每行一個指令，`#` 之後是註解，雙引號內的 `#` 除外。
- 數字可寫成整數、小數或分數（`3`、`1.25`、`3/4`）。拍點可以是負數。

| 指令 | 說明 |
|---|---|
| `title`、`artist`、`creator`、`difficulty`、`source`、`genre`、`description` | 雙引號文字 |
| `title_unicode`、`artist_unicode` | 原文標題與作者 |
| `tags` | 以空白分隔 |
| `keys N` | 鍵數，預設 4 |
| `audio`、`background` | 相對於 `.bmdsl` 的檔案路徑 |
| `offset MS` | 第 0 拍的時間，可加 `ms` |
| `preview BEAT` | 試聽起點 |
| `od`、`hp` | 0–10，步進 0.1 |
| `bpm BEAT VALUE` | 至少一個；同一拍只能有一個 |
| `meter BEAT N` | 每小節拍數，預設 4 |
| `scroll BEAT VALUE` | 捲動倍率，不受 BPM 影響；1 是第一個 BPM 的速度 |
| `pattern NAME { … }` | 定義樂句 |
| `at BEAT { … }` | 從指定拍點開始放置音符 |

區塊內可用：

| 項目 | 說明 |
|---|---|
| `step BEATS` | 每一列佔幾拍，預設 1；`play` 結束後恢復原值 |
| 一列符號 | 長度等於鍵數；放完後前進一個 step |
| `rest BEATS` | 前進但不放音符 |
| `play NAME` | 插入樂句；可以巢狀，但不能包含自己 |
| `repeat N { … }` | 重複 |

符號：`.` 空、`x` 單點、`m` 地雷、`[` 長押開始、`]` 長押結束、`|` 長押中（可省略，用 `.` 也可以）。長押可以跨過 `play` 與 `repeat`，但必須在同一個 `at` 區塊內結束。
