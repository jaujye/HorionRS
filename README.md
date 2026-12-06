# HorionRS

以 [Cinnabar](https://github.com/cinnabar-mc/cinnabar)（Rust 寫的 Minecraft 基岩版客戶端）的個人 mod API
重新實作部分 [Horion](https://github.com/CortexPE/Horion) 功能。整個專案是一個 WebAssembly mod，
不修改 Cinnabar 本體，所有能力都經過 Cinnabar 的授權（grant）機制。

## 模組

| 模組 | 說明 | 需要的授權 |
| --- | --- | --- |
| ESP | 玩家與生物的外框，可穿牆 | `players`、`entities`、`world_draw`、`render_through_walls` |
| Tracers | 從視角下方連到每個實體的線 | 同上 |
| ChestESP | 64 格內的箱子、木桶、界伏盒、終界箱外框 | `terrain`、`world_draw` |
| NameTags | 放大玩家名牌，下方顯示血量與距離 | `hud`、`players` |
| HUD | 座標、FPS、Ping、已啟用模組列表 | `hud`、`player_state` |
| ChunkBorders | Java 版 F3+G 樣式的區塊邊界 | `player_state`、`world_draw` |
| FullBright | 全亮 | `fullbright` |
| RainbowSky | 彩虹天空（後處理） | `render`、`render_depth` |
| AutoSprint | 自動疾跑 | `movement` |
| AutoSneak | 自動潛行 | `movement` |
| Bhop | 移動中落地即跳，並保持疾跑 | `movement` |

ClickGui 用 `Insert` 或右 `Shift` 開關，需要 `controls` 授權。開關狀態存在 mod 的設定檔，需要 `settings` 授權。
缺少授權的模組不會動作，第一個被拒絕的呼叫會以紅字顯示在 HUD 左上角。

### 沒有實作的 Horion 功能

Cinnabar 的 mod API 沒有對應能力，要做只能 fork 客戶端本體：

- **Freecam**：相機只能在玩家周圍有限範圍內偏移（後 8 格、左右上下 2 格），無法脫離玩家自由移動。Cinnabar 內建 freelook 可作部分替代。
- **AirJump**：mod 只能送出「一般的跳躍輸入」，物理仍是原版，空中跳不起來。
- **InventoryMove**：移動輸入只在遊戲畫面擁有輸入焦點時有效，開啟介面時無法覆寫。

另外，Cinnabar 本身已有 Java 風格的 F3 除錯畫面，按住除錯鍵再按 `G` 就能切換原生的區塊邊界。

## 建置

需要 Rust 1.99.0、`wasm32-unknown-unknown` 目標，以及一份 Cinnabar 原始碼（用它的 `mod-host` 工具打包）。

```powershell
.\build.ps1 -Cinnabar C:\path\to\cinnabar
```

產出 `dist\horion_rs.wasm`，`grants.json` 會嵌入成 mod 的授權請求。

`Cargo.toml` 把 `mod-api` 釘在撰寫時的 Cinnabar commit。客戶端更新後若 mod 無法載入，請把 `rev` 改成客戶端對應的 commit 再重建。

## 安裝

在 Cinnabar 的 Settings → Mods 匯入 `dist\horion_rs.wasm`，檢視並開啟要給的授權，然後啟用。

開發時可以跳過匯入，用環境變數指定（授權寫在同一個 JSON 裡）：

```powershell
'{"version":1,"mods":[{"component":"C:/path/to/HorionRS/dist/horion_rs.wasm","grants":' +
    (Get-Content grants.json -Raw) + '}]}' | Set-Content mods.json -Encoding utf8
$env:CINNABAR_MOD_SET = (Resolve-Path mods.json)
```

## 注意

非原版客戶端加上輔助功能，在公開伺服器上可能被反作弊偵測並封鎖，也違反多數伺服器規則。請在自己的伺服器或明確允許的環境使用。
