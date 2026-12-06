# HorionRS

以 [Cinnabar](https://github.com/cinnabar-mc/cinnabar)（Rust 寫的 Minecraft 基岩版客戶端）重新實作部分 [Horion](https://github.com/CortexPE/Horion) 功能。分成兩部分：

| 部分 | 位置 | 說明 |
| --- | --- | --- |
| HorionRS mod | 本 repo | WebAssembly 個人 mod，不修改客戶端，所有能力經過 Cinnabar 的授權（grant）機制 |
| 客戶端 fork | [jaujye/cinnabar](https://github.com/jaujye/cinnabar/tree/jetpack) 的 `jetpack` 分支 | mod API 做不到的功能（Jetpack、渲染控制），直接改客戶端 |

## Mod 模組

| 模組 | 說明 | 可調參數 | 需要的授權 |
| --- | --- | --- | --- |
| 玩家透視 ESP | 玩家與生物的外框 | 玩家、生物、線寬、穿牆 | `players`、`entities`、`world_draw`、`render_through_walls` |
| 追蹤線 Tracers | 從視角下方連到目標的線 | 玩家、實體、掉落物、容器、線寬 | 同上，容器另需 `terrain` |
| 箱子透視 ChestESP | 箱子、陷阱箱、木桶、界伏盒、終界箱外框（同一色） | 範圍、線寬 | `terrain`、`world_draw` |
| 名牌強化 NameTags | 放大玩家名牌，下方顯示血量與距離 | 縮放、血量、距離 | `hud`、`players` |
| 資訊顯示 HUD | 座標、FPS、延遲、已啟用模組列表 | 各項開關 | `hud`、`player_state` |
| 區塊邊界 ChunkBorders | Java 版 F3+G 樣式的區塊邊界，左下角顯示本區塊計數 | 每格格線、高度、計數項目、計數字體大小 | `player_state`、`world_draw`，計數另需 `terrain`、`entities`、`players` |
| 全亮 FullBright | 全亮 | — | `fullbright` |
| 彩虹天空 RainbowSky | 彩虹天空（後處理） | 速度、強度 | `render`、`render_depth` |
| 渲染控制 Render | 關閉粒子、實體、方塊實體、掉落物的繪製；屏障/光源標記另外控制 | 各類別開關、屏障/光源、總是顯示屏障/光源 | 需要客戶端 fork |
| 方塊外框 Outline | 準心指到的方塊外框，可用 RGB 彩虹 | 線寬、彩虹、彩虹速度、紅綠藍、穿牆 | `terrain`、`world_draw` |
| 自動疾跑 AutoSprint | 自動疾跑 | — | `movement` |
| 自動潛行 AutoSneak | 自動潛行 | — | `movement` |
| 連跳 Bhop | 移動中落地即跳 | 保持疾跑 | `movement` |
| 噴射背包 Jetpack | 沿視線方向飛行 | 速度（每 tick 0.1–2 格） | 需要客戶端 fork |

### ClickGui

預設按 `Insert` 開關，需要 `controls` 授權。每個模組一列：左邊按鈕開關模組，中間是按鍵，右邊 `>` 進入參數頁。

- **按鍵**：點按鍵欄位後按下新的鍵即綁定；`Delete` 或 `Backspace` 清除，`Esc` 取消。綁定的鍵在遊戲中（選單關閉時）開關該模組。Jetpack 預設 `F`，其他模組預設沒有按鍵。選單鍵本身也能改，清除時會回到 `Insert`。
- **參數頁**：開關列點一下切換，滑桿列在整列上點擊或拖曳設定數值。

模組開關、按鍵與參數存在 mod 的設定檔（需要 `settings` 授權），舊版設定檔的開關會保留。
缺少授權的模組不會動作，第一個被拒絕的呼叫會以紅字顯示在 HUD 左上角。

### 區塊計數

區塊邊界開啟且「區塊計數」開啟時，左下角顯示玩家所在區塊的漏斗、活塞、黏性活塞、實體、掉落物、玩家數量，每一項可在參數頁分別開關。
方塊計數在玩家腳下 128 格內搜尋，最多取最近的 1024 個；實體只算 mod 能讀到的最近 64 個。Terrain 搜尋每幀最多 4 個，因此箱子透視的所有容器合併成一個搜尋，不再用不同顏色區分終界箱。

## 客戶端 fork

mod 透過 `events.emit` 每幀送出 cue，fork 的 `app/src/horion_bridge.rs` 讀取後套用。沒有 HorionRS mod 時不會收到 cue，客戶端行為不變。

| Cue | 內容 |
| --- | --- |
| `horionrs.jetpack` | `[開關, 速度]`，每幀送出 |
| `horionrs.render` | `[粒子, 實體, 方塊實體, 掉落物, 屏障/光源, 總是顯示屏障/光源]`，1 顯示、0 隱藏，渲染控制開啟時才送出 |

### Jetpack

開啟時沿視線方向以設定的速度移動（預設每 tick 1 格，即每秒 20 格），看哪飛哪，地形碰撞照常生效，也不會累積摔落距離。開關時聊天欄顯示 `[HorionRS] 噴射背包：開啟/關閉`。

mod 載入時由 mod 的按鍵（預設 F）控制，客戶端自己的 F 鍵會停用；沒有 mod 時，fork 仍可單獨用 **F** 以每 tick 1 格開關（選單、背包或聊天輸入框開著時不作用）。

- `crates/sim/src/simulator/jetpack.rs`：`MovementInput.jetpack` 有值時，取代該 tick 的移動速度。騎乘時不作用。
- `crates/gameplay/src/movement/physics.rs`：`LocalPhysicsController::set_jetpack` 保存速度，每個 tick 寫進輸入。輸入會被保留，伺服器修正位置後的重播也會帶著 Jetpack。
- `app/src/hud_tools/debug_overlay.rs`：沒有 mod 時的 F 鍵開關。

原版 Cinnabar 的 F 是自由視角（Freelook），這個分支把它的預設鍵移除了。需要的話到 Settings → Controls 重新指定。

### 渲染控制

`crates/client-presentation/src/render_filter.rs` 的 `RenderFilter` 決定隱藏哪些類別。每個開關只清空該幀的輸入清單，不動貼圖或模型快取，關掉後下一幀就恢復：

- 粒子：`app/src/particles/drive.rs` 在繪製清單階段全部剔除，模擬照常進行。
- 實體：`crates/client-presentation/src/actor_publication/commit.rs` 只留下自己的身體；第一人稱的手不受影響。
- 方塊實體：`app/src/block_entities/system.rs` 清空提交（箱子、告示牌、旗幟等，也包含三叉戟與終界龍死亡光束）。
- 掉落物：`crates/client-presentation/src/dropped_items.rs` 只清掉漂浮的物品實體；掉落中的方塊、TNT 與拴繩保留。
- 屏障/光源：`app/src/terrain_markers.rs` 可隱藏標記，或不論手持什麼都顯示。原版只在創造模式手持該方塊時顯示。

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
