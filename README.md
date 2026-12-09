# HorionRS

以 [Cinnabar](https://github.com/cinnabar-mc/cinnabar)（Rust 寫的 Minecraft 基岩版客戶端）重新實作部分 [Horion](https://github.com/CortexPE/Horion) 功能。分成兩部分：

| 部分 | 位置 | 說明 |
| --- | --- | --- |
| HorionRS mod | 本 repo | WebAssembly 個人 mod，不修改客戶端，所有能力經過 Cinnabar 的授權（grant）機制 |
| 客戶端 fork | [jaujye/cinnabar](https://github.com/jaujye/cinnabar/tree/horionrs) 的 `horionrs` 分支 | mod API 做不到的功能（Jetpack、渲染控制），直接改客戶端 |

## 支援的遊戲版本

| 項目 | 版本 |
| --- | --- |
| Minecraft 基岩版 | **1.26.60**（網路協定 2225） |
| 測試用伺服器（BDS） | 1.26.60.6 |

客戶端只支援這一個版本，版本固定在 fork 的 `assets/bedrock-target.json`。伺服器版本不同（較新或較舊）時，通常會在登入時被拒絕（「客戶端/伺服器版本過舊」）。基岩版更新後，要等 Cinnabar 上游跟進新協定，再把 `horionrs` 分支合併上游、重新建置並發佈新的 Release。

## 進度

| 版本 | 日期 | 內容 |
| --- | --- | --- |
| v0.1.0 | 2026-12-06 | 第一版：ESP、Tracers、ChestESP、NameTags、HUD、ChunkBorders、FullBright、RainbowSky、AutoSprint、AutoSneak、Bhop、ClickGui 按鍵與參數頁、繁體中文介面；fork 加入 Jetpack 與渲染控制；投影模組初版（`.mcstructure`） |
| v0.1.1 | 2026-12-07 | 修正參數頁的開關與滑桿無法保存新值 |
| v0.2.0 | 2026-12-09 | 投影大幅擴充：`.litematic`、M 鍵檔案管理器、藍色全息層、Easy Place、Printer、存成 `.mcstructure`、Ctrl+滾輪移動、Ctrl+R 旋轉、Ctrl+G 鏡像、Ctrl+M 材料清單（物品圖示、遊戲語言名稱、背包數量）；修正 Release zip 缺少首次設定所需的 prep kit，舊版 zip 無法啟動 |

目前所有規劃的 Horion 功能中，Freecam、AirJump、InventoryMove 尚未實作（見[沒有實作的 Horion 功能](#沒有實作的-horion-功能)）。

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
| 投影 Schematic | Litematica 風格建築投影，支援 `.mcstructure`、`.litematic`（見下方） | 比對世界、錯誤標示、單層顯示、材料清單 | `world_draw`、`render_material`、`terrain`、`hud` |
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

## 投影 (Schematic)

讀取 mod 旁邊 `schematics` 資料夾裡的基岩版 `.mcstructure`（結構方塊或 `/structure save` 匯出的檔案），以及 Java 版 Litematica 的 `.litematic`（多區域會合併）。資料夾在第一次載入 mod 時自動建立。

- 遊戲中按 **M** 打開投影檔案管理器（和 Litematica 一樣），也可以從設定頁的 `開啟投影檔案 (M)` 進入。可以進出子資料夾，點檔名就載入，投影會放在你腳下（結構的最小角落）。管理器上方會顯示讀取進度或錯誤。
- `X± Y± Z±` 移動一格，`放在腳下` 重新定位，`旋轉`、`鏡像 X` 改變方向。位置與檔案存在設定檔裡。
- 缺少的方塊以真實貼圖顯示，外面再罩一層藍色半透明全息層（和 Litematica 一樣），一眼就能分辨還沒蓋的地方；設定頁的 `藍色全息層` 可以關閉，`全息層不透明度` 調整深淺；放對的方塊會自動從投影消失，放錯的方塊是紅框，方塊對但方向或狀態不同是橘框。
- `只顯示單層` 搭配 `顯示層` 一次只顯示一層。HUD 顯示缺少、錯誤數量與材料清單。
- 比對一次讀取 16×16×16 格，只比對你 128 格內的區域，大型投影要走近才會更新。

**滾輪移動**：按住左 Ctrl 轉滾輪，投影沿著你面對最接近的軸（東西、上下、南北）移動，每格一個方塊；往上滾遠離你，往下滾拉近。按住 Ctrl 時滾輪不會切換快捷欄。

**材料清單**：按 `Ctrl+M`（或設定頁的 `材料清單`）打開，列出每種物品（附物品圖示，名稱跟隨遊戲語言顯示）整個投影需要多少、還缺多少、背包（含快捷欄與副手）有多少。缺少的排前面；綠色表示已完成或背包夠用，紅色表示不夠，底部顯示背包總共還差幾個。可以隱藏已完成的項目，開著時每秒更新。HUD 的材料清單也會顯示背包數量。

**旋轉快捷鍵**：按住左 Ctrl 按 `R` 以投影中心為軸轉 90°，按 `G` 沿 X 軸鏡像（不用 T，T 會開聊天欄），和設定頁的按鈕一樣（會記住）。

**Easy Place**：準心對準投影裡缺少的方塊時，自動切換到快捷欄裡對應的方塊，按右鍵就放進投影的位置（點擊旁邊的實體方塊）。快捷欄沒有該方塊時照常放置，HUD 會提示。

**Printer**：按住右鍵時，自動放置 4.5 格內缺少、快捷欄有、旁邊有方塊可點的投影方塊，由下往上、由近到遠。放置走客戶端原本的流程，射程、遊戲模式與伺服器驗證都照常。需要 `item_use` 授權。目前不會轉動視角，樓梯、原木等有方向的方塊會依你面對的方向放置，放錯會顯示橘框。

**存成藍圖**：設定頁的 `角落 1`、`角落 2` 用腳下位置標出範圍（黃框），按 `儲存選取範圍`，客戶端會把已載入的方塊存成 `schematics/horionrs-<時間>.mcstructure`，聊天欄顯示結果，檔案清單隨後自動更新。只存第一層方塊（不含含水層、箱子內容物等方塊實體資料），未載入的區塊存成結構空位。

**限制**：體積上限 524,288 格、每邊 384 格；旋轉時只轉換常見的方向狀態（`facing_direction`、`weirdo_direction`、`direction`、`minecraft:cardinal_direction`、`pillar_axis`），其他方塊保持原方向。

`.litematic` 的 Java 方塊會轉成基岩版：常見的改名（例如 `cobweb` → `web`）、點亮狀態、半磚、樓梯、原木軸向、門、活板門、按鈕、鐵軌、紅石元件的方向與狀態都有對應。沒對應到的屬性用該方塊的預設狀態。客戶端只比對方塊實際有的狀態，所以轉換後多出的鍵不影響顯示。

讀取資料夾需要 [jaujye/cinnabar](https://github.com/jaujye/cinnabar/tree/horionrs) 的 `horionrs` 分支：它讓 `assets` 介面讀取 `schematics/` 底下的檔案（唯讀、不能跳出資料夾）。原版客戶端會在 HUD 顯示「讀不到 schematics 資料夾」。

## 沒有實作的 Horion 功能

- **Freecam**：mod 的相機只能在玩家附近偏移（往後 8 格，上下左右 2 格）。Cinnabar 的開發者版本有 `--freecam` 啟動參數可替代，內建的 freelook 也可以部分替代（`horionrs` 分支沒有預設鍵，要自己綁）。
- **AirJump**：mod 只能送出一般跳躍輸入，物理照原版，空中跳不起來。要做得像 Jetpack 一樣改 fork。
- **InventoryMove**：開啟介面時，mod 無法覆寫移動輸入。

Cinnabar 本身已有 Java 風格的 F3 除錯畫面，按住除錯鍵再按 `G` 是原生的區塊邊界。

## 建置

需要 Rust 1.99.0 和 `wasm32-unknown-unknown` 目標，以及一份 Cinnabar 原始碼（用它的 `mod-host` 工具打包 mod）。放在 `cinnabar` 子資料夾即可，該資料夾不會被這個 repo 追蹤：

```powershell
git clone -b horionrs https://github.com/jaujye/cinnabar.git cinnabar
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

### 從 Release 下載

Release 的 `HorionRS-client.zip` 是完整、可直接執行的客戶端，不需要 Cinnabar 原始碼，也不要覆蓋到原始碼資料夾或原版 Cinnabar 的安裝目錄。zip 內容：

- `cinnabar.exe`：已建置好的 `horionrs` 分支客戶端（含 Jetpack、渲染控制、`schematics/` 讀取）
- `bedrock-core.exe`、`shaderpack-worker.exe`、`cinnabar-updater.exe`、`cinnabar-cxb.exe`、`dxcompiler.dll`、`resources/`：執行時需要的檔案
- `horion_rs.wasm`：HorionRS mod
- `schematics/`：放投影檔的資料夾

使用方法：

1. 解壓到一個新的空資料夾，保持裡面的檔案結構。
2. 執行 `cinnabar.exe`。
3. 在 Settings → Mods 匯入同資料夾的 `horion_rs.wasm`，檢視並開啟要給的授權，然後啟用。
4. 投影檔放進 `schematics/`。

請用 zip 裡的 `cinnabar.exe`：把 mod 匯入原版 Cinnabar 的話，Jetpack 不能用，HUD 也會顯示讀不到 schematics 資料夾。

### 自行建置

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
