# HorionRS

以 [Cinnabar](https://github.com/cinnabar-mc/cinnabar)（Rust 寫的 Minecraft 基岩版客戶端）重新實作部分 [Horion](https://github.com/CortexPE/Horion) 功能。分成兩部分：

| 部分 | 位置 | 說明 |
| --- | --- | --- |
| HorionRS mod | 本 repo | WebAssembly 個人 mod，不修改客戶端，所有能力經過 Cinnabar 的授權（grant）機制 |
| Jetpack | [jaujye/cinnabar](https://github.com/jaujye/cinnabar/tree/jetpack) 的 `jetpack` 分支 | mod API 做不到的移動功能，直接改客戶端的物理模擬 |

## Mod 模組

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

## Jetpack（客戶端 fork）

在 `jetpack` 分支的 Cinnabar 裡，遊戲中按 **F** 開關（選單、背包或聊天輸入框開著時不作用），聊天欄會顯示 `[Debug] Jetpack: on/off`。開啟時沿視線方向以每 tick 1 格（每秒 20 格）移動，看哪飛哪，地形碰撞照常生效，也不會累積摔落距離。

改動集中在三處：

- `crates/sim/src/simulator/jetpack.rs`：`MovementInput.jetpack` 有值時，取代該 tick 的移動速度。騎乘時不作用。
- `crates/gameplay/src/movement/physics.rs`：`LocalPhysicsController::set_jetpack` 保存速度，每個 tick 寫進輸入。輸入會被保留，伺服器修正位置後的重播也會帶著 Jetpack。
- `app/src/hud_tools/debug_overlay.rs`：F 鍵開關。

原版 Cinnabar 的 F 是自由視角（Freelook），這個分支把它的預設鍵移除了。需要的話到 Settings → Controls 重新指定。

伺服器若驗證移動（多數有反作弊的伺服器都會），會把你拉回原位或直接踢出。只適合自己的伺服器或沒有反作弊的環境。

## 沒有實作的 Horion 功能

- **Freecam**：mod 的相機只能在玩家附近偏移（往後 8 格，上下左右 2 格）。Cinnabar 的開發者版本有 `--freecam` 啟動參數可替代，內建的 freelook 也可以部分替代（`jetpack` 分支沒有預設鍵，要自己綁）。
- **AirJump**：mod 只能送出一般跳躍輸入，物理照原版，空中跳不起來。要做得像 Jetpack 一樣改 fork。
- **InventoryMove**：開啟介面時，mod 無法覆寫移動輸入。

Cinnabar 本身已有 Java 風格的 F3 除錯畫面，按住除錯鍵再按 `G` 是原生的區塊邊界。

## 建置

需要 Rust 1.99.0 和 `wasm32-unknown-unknown` 目標，以及一份 Cinnabar 原始碼（用它的 `mod-host` 工具打包 mod）。放在 `cinnabar` 子資料夾即可，該資料夾不會被這個 repo 追蹤：

```powershell
git clone -b jetpack https://github.com/jaujye/cinnabar.git cinnabar
.\build.ps1 -Cinnabar .\cinnabar
```

產出 `dist\horion_rs.wasm`，`grants.json` 會嵌入成 mod 的授權請求。

在 Windows 上，rustup 預設用 MSVC 工具鏈，需要 Visual Studio C++ 建置工具。沒有的話，`build.ps1` 會改用 GNU 工具鏈（需要 MinGW）：

```powershell
rustup toolchain install 1.99.0-x86_64-pc-windows-gnu --target wasm32-unknown-unknown
```

客戶端（含 Jetpack）依 Cinnabar 的方式建置：在 `cinnabar` 資料夾執行 `make play PROFILE=release`。

`Cargo.toml` 把 `mod-api` 固定在撰寫時的 Cinnabar commit。客戶端更新後若 mod 無法載入，把 `rev` 改成客戶端對應的 commit 再重建。

## 測試

- Mod：用 Cinnabar 的 mod host 離線跑 200 幀，逐一開啟每個模組，確認輸出正確、不會耗盡 fuel 或被隔離。有授權和沒有授權兩種情況都測過。
- Jetpack：在 `cinnabar` 資料夾執行 `cargo test -p sim jetpack` 與 `cargo test -p gameplay jetpack`。涵蓋移動方向、懸停不下沉、撞牆停止、覆寫飛行模式、關閉後恢復重力、伺服器修正後重播，以及速度範圍檢查。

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

Cinnabar 採用 PolyForm Noncommercial 授權，fork 與衍生作品不得商用。
