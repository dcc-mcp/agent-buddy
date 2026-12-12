# RFC-0003: Virtual Stage Animations、多屏异形舞台与异步外接表演层架构

- **Status**: Draft (Design Proposal — aligned with Studio `0.2.0-rc.1` candidate artwork spec)
- **Date**: 2026-12-12
- **Depends on**: [RFC-0001](RFC-0001-agent-buddy-architecture.md) · [RFC-0002](RFC-0002-product-distribution-and-cli.md) · [Voxy Family Handbook](design/README.md) · [Classic Anatomy](DESIGN-SPEC-voxy-family.md)
- **Pinned Artwork Baseline**:
  - `dcc-mcp/artwork` @ `8551e50`（`task/studio-dec12`，PR `dcc-mcp/artwork#1`，`studio/system.json` v`0.2.0-rc.1` 候选版）
  - `dcc-mcp/agent-buddy` @ `2fda66a` + `agent-buddy#26`（`task/studio-dec12`，十套内置 Studio 皮肤与角色动作预设）
  - > **范围与诚实声明**：`Studio 0.2.0-rc.1` 当前为**候选设计规范**，构建与分发期禁止抓取浮动分支。本文档定义目标系统架构、渲染契约与声明式剧本结构，**不构成已上线运行时承诺**；伴侣动画永远是外接表现层，不得替代宿主回读或任务结果。

---

## §1 动机与现有代码库性能/架构审计

`agent-buddy` 已经完成了跨平台 JSONL IPC 协议、28 种语义 `BuddyGesture`、`YieldOverlay` 15 ms 隐身协议、Win32 物理拆窗呈现以及 Studio 十皮肤底座。但在向**多屏异形桌面 + 强表现力虚拟角色 + 零侵入外接表演层**演进时，对 `2fda66a` 代码库的审计暴露出 5 个核心瓶颈：

| 序号 | 代码位置与现状 | 性能 / 架构瓶颈 | 本 RFC 优化方案 |
|---|---|---|---|
| **1** | [windows_overlay.rs](../crates/agent-buddy-daemon/src/renderer/swarm_cursors/windows_overlay.rs)<br>[footprint.rs](../crates/agent-buddy-daemon/src/renderer/swarm_cursors/footprint.rs) | ① `MAX_SURFACE_DIM = 4096` 硬上限与单 `cur_dpi` 假设，三屏异形拼接会退回单屏且跨 DPI 跳变；<br>② 每窗独立线程 + 无条件 16 ms `WM_TIMER` 60 Hz 轮询 `DwmGetWindowAttribute` / `GetMonitorInfoW` / `GetCursorPos`；<br>③ `painted_patches()` 每帧线性扫描整张全窗 DIB 像素（2K 屏约 880 MB/s/窗）。 | ① 拆分为 `MonitorTopology` + Per-Monitor 轻量子画布，彻底取消 4096 上限；<br>② 在 `Canvas` 绘制原语中直接收集 **Paint Dirty Rects** 喂给 `Panes`，消除全画布像素扫描；<br>③ **自适应帧率**（活跃 60 fps / 待机呼吸 15–20 fps / 无角色或最小化时停用 Timer 切 `WM_SWARM_WAKE` 事件唤醒）；<br>④ 使用 `SetWinEventHook` 替代 60 Hz 窗口位置轮询。 |
| **2** | [ipc.rs](../crates/agent-buddy-daemon/src/ipc.rs)<br>[renderer/mod.rs](../crates/agent-buddy-daemon/src/renderer/mod.rs) | `DaemonCore::handle_command` 在 Tokio worker 内持 `std::sync::Mutex` 后同步调用 `on_owned_snapshot()`，首次遇到新 HWND 可能同步起线程阻塞最高 5 s，且每次 `Emit` 克隆全量 `DaemonSnapshot`（含 128 条 `recent_events`）。 | ① 引入 **帧级合并邮箱（Coalescing Dirty Mailbox）**：高频 `Emit` 仅更新 Reducer 并置脏位，由独立 Planner 协程按 `≤ 16 ms` 节拍合并推送；<br>② `StreamMessage` 拆为增量 `Delta` + 按需 `Snapshot`；<br>③ 窗口 `pid→hwnd` 与 `hwnd→rect` 下沉到独立 OS Observer 缓存，不阻塞 IPC。 |
| **3** | [agent-buddy-client/src/lib.rs](../crates/agent-buddy-client/src/lib.rs)<br>[python/agent_buddy/client.py](../python/agent_buddy/client.py)<br>[choreo.py](../python/agent_buddy/choreo.py) | ① 每个客户端开 2 条独立连接（emit + sync）+ 1 条线程；<br>② Python SDK 缺乏原生 `asyncio` 客户端、装饰器与工具中间件；<br>③ `choreo.py` 通过客户端 `time.sleep()` 驱动剧本，阻塞调用方且无法响应真实脚本的动态耗时。 | ① **单连接多路复用** + **`EmitBatch`** + 同 key 高频事件覆盖合并；<br>② 将实时表演调度（`Director`）下沉到 Daemon 内核执行（`choreo.py` 保留用于确定性离线录制）；<br>③ 提供 `AsyncBuddyClient`、`@buddy.stage_act`、`async with buddy.perform(...)` 与 `BuddyToolMiddleware`。 |
| **4** | [renderer/mod.rs](../crates/agent-buddy-daemon/src/renderer/mod.rs)<br>[state.rs](../crates/agent-buddy-daemon/src/renderer/swarm_cursors/state.rs) | 使用 `x = f64::NAN, y = -role_slot` 作为隐式哨兵，渲染侧靠 `infer_header_dock_slot` 凭 `y <= 0.125 && x >= 0.60` 反推是否停靠标题栏；跨窗飞行依赖 `dispatch-travel-*` 临时假体硬切替换真身。 | 用显式的 `StageRef` / `SurfaceAttachment` / `Transit` 状态迁移取代 `NaN` 哨兵与坐标反推，保持跨舞台唯一实体连续性。 |
| **5** | [goop.rs](../crates/agent-buddy-daemon/src/renderer/swarm_cursors/goop.rs)（8,036 行）<br>[renderer/mod.rs](../crates/agent-buddy-daemon/src/renderer/mod.rs)（5,152 行） | 几何绘制、物理、手势、道具、灵动岛、规划器全耦合在两个超大文件中，难以安全扩展新表演与多屏合成。 | 按职责拆分为：`stage/`（拓扑与舞台树）、`director/`（弹性剧本导演）、`rig/`（程序化运动学与表情）、`props/`（可拆卸挂点道具与粒子）、`compositor/`（Per-Monitor 脏矩形合成）。 |

---

## §2 最新 Artwork 规范对齐（`dcc-mcp/artwork` Studio `0.2.0-rc.1`）

所有虚拟舞台动画、道具、漫画气泡与状态表现必须严格遵守 `dcc-mcp/artwork`（`studio/system.json` v`0.2.0-rc.1`、`studio/pets/README.md`、`studio/ui/README.md`、`studio/font/README.md`）确立的视觉与行为红线。

### 2.1 十角色阵容（SKU 01–10）与八协议角色契约

协议层的 `BuddyRole` 保持稳定（`lead | model | rig | skin | anim | param | lookdev | code`），**严禁把故事人物名或外观选择键塞入协议角色枚举**（`chick` 仅作外观 Profile，不可作为 wire `role` 发送）。

| Profile / 键 | Studio ID | SKU | 人物 / 桌宠名 | 锚点（`anchor`） | 专属挂点道具（`props`） | 壳色（`shell`）/ 主色 | 表演气质与动作特征 |
|---|---|---|---|---|---|---|---|
| `classic`（默认） | `voxy.l` | `01` | 小L · **方糖** | `crown` | `keyboard`, `debug-link` | `#16B9E6` / `#0E84EE` | 蓝方体、方眼窝、三尖金冠、珊瑚红底边；敲代码前停一拍 |
| `fold` | `voxy.x` | `02` | 小X · **折角团（团团）** | `tab.L` | `pencil`, `sketchbook` | `#FFF6E5` / `#62C6D2` 折签 | 奶白原团、左侧青折签＋方琥珀扣；速写配色为本行，PM 为剧场客串 |
| `chick`（外观） | `voxy.c` | `03` | **小C**（审片/子任务搭档） | `headset.R` | `headset`, `keycap` | `#FFD258` / `#F5853E` | 圆肚黄鸭、橙嘴、短翅、卷羽、右耳青色 C 形耳机；**先听再答** |
| `model` | `voxy.team.model` | `04` | 拓扑方糖（`model`） | `tab.L` | `wireframe_cube` | `#ABCFF7` / `#3B82F6` | 折面与线框笼；对准顶点，手停选框外 |
| `rig` | `voxy.team.rig` | `05` | 关节豆（`rig`） | `tab.L` | `joint_diamond` | `#CAB7F1` / `#8B5CF6` | 两节豆形＋三点骨链；上节转动、下节稍后跟随 |
| `skin` | `voxy.team.skin` | `06` | 笔尖团（`skin`） | `tab.L` | `weight_brush` | `#AFDFBF` / `#10B981` | 尖顶笔尖团；刷毛沿权重笔迹弯曲回弹 |
| `anim` | `voxy.team.anim` | `07` | 帧章（`anim`） | `tab.L` | `keyframe_halo` | `#F3B0BC` / `#F43F5E` | 菱形帧章；先追播放头，再向目标帧盖章 |
| `param` | `voxy.team.param` | `08` | 刻度团（`param`） | `tab.L` | `param_dial` | `#F4CD86` / `#F59E0B` | 齿口圆壳与旋钮；眯一只眼停在刻度上 |
| `lookdev` | `voxy.team.lookdev` | `09` | 灯滴（`lookdev`） | `tab.L` | `rim_light_orb` | `#F6BA91` / `#F97316` | 偏心火苗与光球；看样球明暗交界 |
| `code` | `voxy.team.code` | `10` | 折页团（`code`） | `tab.L` | `code_brackets` | `#EFA8C9` / `#EC4899` | 风琴折页＋括号；展开一节纸带露出括号 |

### 2.2 八条不可违背的 Artwork 视觉与行为红线

1. **严格禁止水平镜像（No Horizontal Flip）**：
   - `fold` 与 7 名专员的青色折签（`tab.L`）**永远在角色左侧（观者右方）**；`chick` 小C 的青色 C 形耳机（`headset.R`）**永远在角色右侧（观者左方）**。
   - 跨屏冲刺、贴墙观望、闪现落地朝向改变时，**仅允许移动瞳孔视线、调整身体倾角（Tilt）、面积守恒挤压拉伸（`0.94..1.06`）与道具位置**，严禁水平镜像角色整身或互换徽记侧别。
2. **精准色板与明暗主题 Token**：
   - 角色画稿严格引用 `studio/system.json` 色板：`ink #102544`、`signal #16B9E6`、`cobalt #215AC4`、`paper #FFFAF0`、`milk #FFF6E5`、`ivory #FFFEF8`、`plum #392735`、`tab #62C6D2`、`tabBack #465785`、`amber #E9AD55`、`gold #FFCB46`、`blush #F19D90`、`coral #E56550`、`violet #8B5CF6`、`butter #FFD258`、`bill #F5853E`。
   - 周边气泡、进度牌、UI 提示条随宿主窗口自适应明暗主题：
     - **Light**：`canvas #F1F5F9` / `panel #FFFFFF` / `inset #E6EEF6` / `text #102544` / `secondary #49607A` / `line #D5DFEA` / `action #1559BC` / `success #04725B` / `warning #914700` / `danger #B12640`（**浅底小字禁用亮青色 `#16B9E6`**）。
     - **Dark**：`canvas #0D1728` / `panel #142338` / `inset #20344D` / `text #F1F7FC` / `secondary #B2C4D9` / `line #314962` / `action #57D4F3` / `success #59DDB1` / `warning #FFC373` / `danger #FF94A0`。
   - 配色比例遵循 `UI 80 / 15 / 5`、故事演出 `60 / 30 / 10`；正文对比度 `≥ 4.5:1`，焦点与控件 `≥ 3:1`；`success`/`warning`/`error` 必须配合对勾、感叹号或姿态差异，禁止仅靠红绿区分。
3. **尺度层级、同台上限与五态映射**：
   - 主控默认 `48 pt`（`r = 24 pt`），专员 `34–36 pt`（`r = 17–18 pt`），停靠缩微阈值为 `r < 14 pt`（micro 模式省略领饰/绗缝/粒子，仅保留主轮廓、眼对与青折带/耳机侧别）。
   - 单舞台建议**最多并排 3 只**，超出自动折叠为计数徽章与列表。
   - 五态映射严格对齐 `studio/system.json` `statusArt`：`idle → idle`、`capture/search/connecting → look`、`busy → work`、`done → happy`、`failed → warn`。
4. **4 px 网格、Buddy Ink 字库与文案边界**：
   - 气泡/卡片严格对齐 4 px 网格（间距 `4/8/12/16/24/32/48`，圆角 `4/8/12/16`，字号/行高 `12/16`、`14/20`、`16/24`、`20/28`、`28/36`、`36/44`）。
   - `Buddy Ink`（400）与 `Buddy Ink Display`（650，`≥ 28 px` 启用）为 `0.100` 候选展示字库，仅覆盖 195 字标语子集，**只用于漫画拟声贴纸与极短标题**并必须配置系统字体回退；正文、状态说明、代码/路径使用系统字体与等宽字体。
   - **警示、失败原因与审批确认必须简短具体、禁止卖萌开玩笑**；角色台词仅限建议、空状态与趣味小剧场。
5. **Studio 动效曲线与减动（Reduced Motion）契约**：
   - UI/面板基准：`pressMs = 100`，`enterMs = 180`，`panelMs = 240`，统一缓动 `cubic-bezier(.23, 1, .32, 1)`，`reducedMs = 0`。
   - 操作手势基准四拍：`acquire 92 ms → reach 60 ms → contact 92 ms → release 156 ms`（400 ms 节拍），视口最小避让净距 `standoffR = 1.4`（经典 `paws` 保持分离白球手，任何时刻最多两只，残影不是第三只手）。
   - `prefers-reduced-motion` 开启时：关闭弹跳、涂抹、冲刺残影、粒子与呼吸循环，切为静态关键姿 + 清晰文字标签，**但绝不跳过或延迟 P0 截图门控、P1 真人让位与回读核验**。
6. **可拆卸挂点道具与宿主 Motif（严禁印第三方徽标）**：
   - 所有道具局部原点对齐握点（`Socket_LeftPaw`、`Socket_RightPaw`、`Socket_Keyboard`、`Socket_Pencil`、`Socket_Head`、`Socket_Ground`），空手即拆、**绝不烘焙进角色皮肤**。
   - 跨软件区分禁止将第三方软件 Logo 印在角色身上，改用 `studio/system.json` `hosts` 指定的 8 类抽象 Motif（Maya 连杆、Blender 折面、Houdini 星尘、Nuke 叠片、Unreal 场记、3ds Max 叠层、Cinema 4D 阵列、ZBrush 刻痕）。
7. **5 级抢占优先级与诚实回读门控（P0–P4）**：
   - `P0 截图采集（≤ 16 ms 清空，0 叠层像素，收到同 token YieldOverlay ACK 后才允许采样）` > `P1 真人接管（120 ms 内退让，松手收视线，普通让位 0.52 / 角落停靠 0.18 透明度，点击穿透）` > `P2 有目标操作（先看目标再伸手，仅当同操作 ID 的宿主回读 ok 时才显示成功对勾；相机旋转永远标为只读）` > `P3 任务与剧场节拍` > `P4 环境心情`。

---

## §3 多屏 / 异形屏 / 多 DPI 拓扑与渲染合成（`MonitorTopology`）

真实用户桌面常存在**三屏异形拼接**（例如：左侧竖屏 + 中央横向主屏 + 右下角 10 英寸高 DPI 便携副屏）。`MonitorTopology` 通过以下机制彻底解决 4096 像素上限、异形黑洞（Dead Void）与多 DPI 跳变：

1. **实时显示器拓扑图（`MonitorTopology`）**：
   - 通过 `EnumDisplayMonitors` + `GetDpiForMonitor(MDT_EFFECTIVE_DPI)` + 物理/逻辑尺寸枚举每个显示节点：
     `MonitorNode { id, hmonitor, physical_rect, work_rect, dpi, scale_factor, orientation: Landscape | Portrait, size_class: Large | Standard | Compact10In }`。
   - 监听 `WM_DISPLAYCHANGE` 与 `WM_DPICHANGED` 自动热重建邻接图，计算任意两块相邻显示器之间的真实**公共接缝线段（`BridgeSegment`）**与彼此间的非显示死区（Dead Void）。
2. **统一世界坐标 + Per-Monitor 轻量子画布池**：
   - 废除覆盖整张虚拟桌面的单一 4096×4096 DIB；`Actor` 仅维护一份**全局虚拟桌面物理坐标**。
   - 渲染器仅在**当前存在活跃角色或跨屏飞行体**的显示器上按需维护轻量覆盖画布，并结合 `Canvas` 绘制期收集的 Paint Dirty Rects 提交给 `Panes`，彻底消除全图像素扫描。
   - 当角色走过两块不同 DPI 显示器的公共接缝时，左右两块显示器画布**各自按本屏 DPI 与视口裁剪同时绘制左半身与右半身**，实现无缝跨屏穿行。
3. **Per-Actor 阻尼弹簧跨 DPI 缩放与 `10 寸小屏` 自动降档**：
   - 角色视觉半径不再取窗口级静态值，而是按角色中心所在的 `MonitorNode` 实时计算目标半径（主控 `24 pt * monitor_scale`，专员 `17–18 pt * monitor_scale`，对应标准 `48 pt` / `34–36 pt` 直径），跨屏时走 ~180 ms 阻尼弹簧过渡，消除瞬间跳变。
   - 当角色进入 `Compact10In`（如逻辑高 `< 560 DIP` 或逻辑宽 `< 900 DIP`）小屏时，自动切换紧凑档：视觉体态缩放至 `0.68×`（不跌破 micro 识别底线）、气泡字数收紧、优先停靠外沿，避免遮挡小屏工作区。

---

## §4 多级虚拟舞台树（`StageGraph`）、表面吸附与智能移动路由

### 4.1 舞台层级模型

```mermaid
flowchart TB
  WS["WorldStage (统一物理坐标系 · MonitorTopology)"]
  DS["DesktopStage (壁纸与真实桌面图标舞台)"]
  LM["Desktop Landmarks: RecycleBin / Taskbar / SystemTray / DesktopIcon"]
  WIN["WindowStage (hwnd, pid, app_id, theme: light|dark, z_order)"]
  RIM["ExteriorRimStage (窗沿 / 标题栏外缓冲带)"]
  SUB["SubStage[] (大软件内部小舞台)"]
  S1["CanvasViewportStage (3D视口/画布)"]
  S2["TrackTimelineStage (狭长时间轴)"]
  S3["NodeGraphStage (节点连线区)"]
  S4["InspectorTreeStage (窄大纲/属性栏)"]
  S5["ConsoleStoreStage (终端/商店/下载栏)"]
  S6["DialogModalStage (模态弹窗/确认框)"]

  WS --> DS --> LM
  WS --> WIN
  WIN --> RIM
  WIN --> SUB
  SUB --> S1 & S2 & S3 & S4 & S5 & S6
```

### 4.2 大软件内部小舞台特化规则（`StageRuleset`）

| 小舞台类型 | 空间几何特征 | 尺度与站位规则 | 专属微演出（Micro-Act） |
|---|---|---|---|
| **`DesktopStage`** | 多屏/异形全桌面 | `1.0×`（10 寸屏 `0.68×`） | 与真实桌面图标（回收站、文件夹、任务栏）物理互动；被遮挡时召唤迷你传送门 |
| **`CanvasViewportStage`** | 大面积主操作区 | `0.85×–1.0×`，严格遵守 `standoffR ≥ 1.4` 停在靶框外缘 | 外四角取景框（`selection-corners`）、虚线前态 Gizmo 拉扯（`axis-ghost`）、只读相机环（绝不画写入勾） |
| **`TrackTimelineStage`** | 极扁长条（高 40–120 px） | `0.55×` 轨道迷你形态，踩在时间轴上沿（**允许上半身破框溢出**） | 沿播放头滑步追帧，核实写入帧后才拍下 `anim` 菱形帧章 |
| **`NodeGraphStage`** | 网格连线画布 | `0.75×`，避让节点标题文字 | 电工模式：双爪扯出带重力下垂的弹性发光贝塞尔线，靠近插口留透空等宿主回读 |
| **`InspectorTreeStage`** | 窄竖向侧边栏 | `0.60×` 贴边探头姿态，挂于面板外侧边沿 | 侧身攀爬、放大镜逐行扫读、`param` 刻度团眯眼微调参数旋钮 |
| **`ConsoleStoreStage`** | 底部终端/应用商店 | `0.70×`，停靠输入框或进度条旁 | 面向角色的 CNC 悬浮键盘敲击（键帽标朝读者）、吊钩搬运安装包、阶梯等待 |
| **`ExteriorRimStage`** | 窗口顶/侧外缓冲带 | `0.80×`（max 3 只并排），绝不挡 `— □ ×` 与菜单 | 趴框探头、晃脚待命、多工种错峰 `220 ms` 列队 |

### 4.3 三级舞台地标解析器（`LandmarkResolver`）

1. **L1 宿主精确上报**：DCC 插件 / IDE 扩展通过 `StageRegister` 主动上报面板逻辑/物理矩形与明暗主题。
2. **L2 OS 原生结构感知（只读，不注入宿主）**：
   - **桌面图标定位**：通过 Windows `Program Manager → SHELLDLL_DefView → SysListView32` / `IFolderView` 查询回收站（Recycle Bin）或目标桌面文件的真实屏幕像素矩形；
   - **控件定位**：结合 UI Automation 识别商店安装按钮、下载进度条、终端区域边界。
3. **L3 语义 Profile + 魔法传送门兜底**：若桌面图标被全屏窗口遮挡或用户隐藏桌面图标，Director 自动切换为**卡通传送门模式**——角色在当前舞台边缘敲开一个局部迷你传送门/迷你回收站道具，完整演出动作后收起，**绝不空气挥手**。

### 4.4 表面吸附生态（`SurfaceAttachment`）

将屏幕四边、窗口边框与全屏软件侧边栏边界抽象为带法向量的 `SurfaceEdge`：
- **`Ledge`（趴窗沿）**：停在窗口顶框或弹窗上沿时，前臂/下巴搭在边框上俯瞰工作区，悬空脚轻轻晃动。
- **`LeftWall` / `RightWall`（全屏侧边栏贴墙）**：当软件处于全屏或贴边分屏状态、角色移动到软件侧边栏或屏幕物理边缘时，将边线视作一堵真墙——身体贴壁侧倾 `±18°–75°`（**严格不翻转左右耳标/折签**）、单只白球爪扶墙探头；离开时做 **Wall-Kick（蹬墙弹射）**，墙面留下一道压缩气波。
- **`Floor`（底边立足）**：踩在任务栏上沿或时间轴顶边行走、蹲坐或使用小道具。
- **`Corner`（角落停靠）**：停靠窗口/屏幕角落，触发 P1 让位时透明度降至 `0.18`，点击穿透。

### 4.5 智能移动路由（`LocomotionRouter`）

根据起点/终点间的拓扑连通性、距离（DIP）与任务语义自动选择移动方式（减动模式统一降为原地静态切位）：

| 移动模式 | 触发条件 | 动画与 Studio 规范表达 |
|---|---|---|
| **`Walk` / `Hop`** | 同屏或同一子舞台短距移动（`< 450 DIP`） | 轻快抛物线小跳，落点后瞳孔先锁目标、白爪随后就位 |
| **`SuperDash`（夸张冲刺）** | 同屏中长距或穿过直连 `BridgeSegment` 的相邻屏（`450–1400 DIP`）且路径无 Dead Void | 蓄力压扁（Anticipation）→ 沿切线 `1.48×` 拉伸 + 4 帧半透明残影与 3 条风速线（对齐 `voxy-family.v1.json` `motionBlur`）→ 急刹前倾扬尘 + `1.18×0.85` 落地回弹 |
| **`QuantumBlink`（时空闪现）** | ① 跨非相邻屏（如屏 3 → 屏 1）；<br>② 直线穿过异形屏 Dead Void；<br>③ 距离 `> 1400 DIP`；<br>④ 突发上下文切换 / `transit: "blink"` | 原地高速捏缩成高光星芒点「*BLIP!*」留下一圈 120 ms 消散残影 → 目标点闪出微裂隙并同步切换至目标屏 DPI → 「*PON!*」弹性弹出（超远跨屏附带轻微晃头小星星） |

---

## §5 漫画化角色周边表达（Comic-First 取代默认居中灵动岛）

默认停用屏幕顶部居中的灵动岛（降级为可选开关 `hud_mode = "island"`），消除视口注意力割裂。**所有想法、拟声词与进度直接以漫画语言生长在角色周围**，自动匹配宿主 `light`/`dark` 主题色板并避让屏幕边界与当前操作选框：

1. **对白气泡（Speech Bubble）**：4 px 网格圆角框 + 指向角色的尖尾，承载 ≤ 18 字第一人称语义短句（如 `去翻下回收站…`、`正在安装 Blender`）。
2. **思考云朵（Thought Cloud）**：由小到大圆点链 + 蓬松云朵，内部渲染极简图标（旋转齿轮、放大镜、灯泡）与短状态，专门表达 **LLM 思考（`Orav::Reflect`）、观察（`Observe`）与长待机等待**，让用户一眼感知「它在动脑」而非程序卡死。
3. **漫画拟声贴纸（Manga SFX）**：采用 `Buddy Ink Display` 风格的倾斜无框字效（`CLICK!`、`SNAP!`、`WHOOSH!`、`DUMP!`、`BLIP!`、`DONE!`），`enterMs 180 ms` 弹入、0.6 s 干脆消散。
4. **贴身微型进度牌（Attached Mini-Gauge）**：紧贴角色脚下或身侧的微型胶囊进度条，支持角色与其互动（例如等待时跳上进度条轻踩弹跳）。

---

## §6 外接层异步协议与多语言 SDK 设计

Agent Buddy 是外接在 Agent 执行链路旁边的**零阻塞视觉外设**。真实脚本与工具调用绝不等待动画播完；LLM 也无需消耗 token 指挥逐帧坐标。

### 6.1 协议扩展（100% 向下兼容 v2）

在保留 `BuddyEvent`（`session_start | session_end | status | interaction | orav | focus | spotlight | express`）与 `YieldOverlay / Query / Ping` 的基础上，通过协商能力新增：

- **弹性剧本原语**：
  - `PerformStart { session, act_id, skit, stage_hint?, landmark_hint?, transit?, policy?, params? }`
  - `PerformUpdate { session, act_id, progress?, phase_label?, milestone? }`
  - `PerformEnd { session, act_id, ok, summary?, readback_verified }`
  - Daemon 内 `Director` 将其编排为 **Intro（有界入场，含 `min_intro_ms` 防一闪而过）→ Sustain/WaitEscalation（随真实耗时持续演化）→ Outro（收到 `PerformEnd` 后在最近节拍无缝收尾）**，同时处理 `interruptible` 与 `coalesce_key` 并发打断。
- **舞台注册原语**：
  - `StageRegister { hwnd, stages: [SubStageDef] }` / `StageUnregister { hwnd, stage_ids }`，供 Blender/Maya/VS Code 插件上报精确子面板区域与明暗主题。
- **批量原子帧**：
  - `EmitBatch { events: Vec<BuddyEvent> }`，单次写入完成舞台注册 + 启动剧本 + 初始状态，消除中间帧闪烁。

### 6.2 客户端优化与异步外接中间件

1. **单连接多路复用**：Rust `agent-buddy-client` 与 Python/Node SDK 合并 emit/sync 双连接为单条持久化帧连接（靠 `token`/`pong` 关联同步应答），客户端侧对同 `session + act_id` 的高频 `PerformUpdate` 做有界队列覆写合并。
2. **Python `AsyncBuddyClient` 与零侵入装饰器**：
   ```python
   # 上下文管理器：业务逻辑与 Daemon 演出完全异步并行
   async with buddy.perform("system.install_app", label="Installing Blender",
                            landmark="winget") as act:
       async for pct in run_winget_install("BlenderFoundation.Blender"):
           act.progress(pct)  # < 5µs 非阻塞覆盖写

   # 装饰器：外挂到 Agent Tool，零侵入业务函数
   @buddy.stage_act(skit="desktop.empty_trash", landmark="desktop:recycle_bin")
   async def empty_recycle_bin():
       ...
   ```
3. **`BuddyToolMiddleware`**：面向 MCP / CLI / CUA 运行时，自动根据 `tool_name` 与参数摘要映射 `skit`、`landmark_hint` 与 `BuddyRole`（如文件清理→`desktop.empty_trash`，包管理安装→`system.install_app`，CUA 截图/键鼠→对应 CUA 演出）。

---

## §7 高表现力演出库（CUA 全链路 + 创意桌面小剧场）与 `agent-buddy.skit.v1`

### 7.1 Computer Use（CUA）全链路演出规范

| Agent 行为 | 触发信号 | 角色 + 漫画 + 道具演出（严格遵循 Artwork 规范） |
|---|---|---|
| **长待机 / 深度思考** | `Orav::Reflect` 或 `Status::Busy` 静默 `> 1.5 s` | 弹出**思考云朵**（齿轮转动）→ 托腮歪头 → `> 5 s` 云朵闪小灯泡/小X掏铅笔写速写本 → `> 12 s` 盘腿微浮或端迷你茶杯轻吹热气（传达「仍在思考/等待外部响应」） |
| **观察 / 网页浏览** | `Orav::Observe` / `Status::Search` / `scroll` | 掏出放大镜（`look` 姿态）沿目标窗扫视，瞳孔随读入行方向左右移动；页面滚动时贴在滚动条旁像搓碟一样拨动 |
| **拍立得截图（严守 P0）** | `YieldOverlay` + `Status::Capture` | ① 截前举起复古小相机摆拍；② `YieldOverlay` 在 **15 ms 预算内彻底隐藏全部叠层（0 像素污染）**并回执 ACK；③ `RestoreOverlay` 后闪一瞬快门框 + `SNAP!`，角色手里吐出一张迷你拍立得缩略卡后收起 |
| **鼠标点击 / 长按** | `Interaction::Click` / `LongPress` | 角色停在目标控件 `≥ 1.4r` 外缘（不挡按钮文字），四拍伸出分离白球爪轻敲（Reach 月牙拖影 `paw-smear` → Contact 压扁 `key-impact` + `CLICK!`） |
| **拖拽 / 框选** | `Interaction::Drag` / `MarqueeSelect` | 双爪拉住弹性发光拉绳「拔河拖拽」目标并保留虚线前态残影（`axis-ghost`）；框选时绕选区边角放置四角套准框（`selection-corners`） |
| **键盘输入 / 快捷键** | `Interaction::Type` | 遵循 `desk` 工位方向：展开面向角色、键帽弹字面向读者的悬浮迷你机械键盘，双爪高速敲击（小L 敲代码前停一拍），绝不渲染密码明文 |

### 7.2 创意桌面小剧场示例

#### 剧场 A：桌面清理回收站（`desktop.empty_trash`）
1. **Intro（0–0.45 s）**：`LandmarkResolver` 定位真实桌面回收站图标（若被遮挡则开传送门），角色头顶弹 `!`，采用 `Dash` 或 `QuantumBlink` 抵达回收站旁急刹扬尘。
2. **Sustain（脚本执行期）**：挂点双爪（`Socket_LeftPaw` / `Socket_RightPaw`）抱住卡通回收站桶身，憋红蓄力举过头顶后倒扣猛抖 3 下，大量皱纸团与灰尘粒子落下并化作彩色星芒消散。
3. **Outro（收到 `PerformEnd`）**：仅当 `readback_verified == true` 时，`Socket_RightPaw` 挂载迷你扫帚横扫两下 + `DUMP!` / `✨清空 N 项` 对白与 `verified-check`；若失败则严肃切换 `warn` 姿态保留原因与重试提示。

#### 剧场 B：软件安装与阶梯等待（`system.install_app`）
1. **Intro**：`Blink` 或 `Dash` 抵达商店/终端窗口并贴附窗沿/侧边栏，戴上工牌并挂出贴身微型进度牌。
2. **Sustain（`wait_escalation` 随时间自动演进）**：
   - `0–3 s`：将空中掉落的像素包裹箱搬入进度条；
   - `3–8 s`：掏出咖啡杯吹热气、另一只手打节拍等待；
   - `8–18 s`：跳上贴身进度条轻踩弹跳或拿小扳手敲箱检查；
   - `卡顿检测`（进度 `> 5 s` 未变化）：思考云朵浮现 `?`，歪头拍拍卡住的包裹箱。
3. **Outro**：回读安装成功后箱子「砰！」弹出新软件徽章并欢呼（`happy`）；若安装失败，严禁玩笑化，箱子冒黑烟弹出警示路签（`attention`）并保留简洁错误摘要。

### 7.3 声明式剧本包规范（`agent-buddy.skit.v1`）

参考 `assets/skins/*.skin.json` 与 `assets/design/effects.v1.json`，本 RFC 配套定义 [`agent-buddy-skit-v1.schema.json`](schemas/agent-buddy-skit-v1.schema.json)，将所有小剧场的舞台作用域、地标降级策略、禁止水平镜像约束（`allow_horizontal_flip: false`）、错误严肃约束（`serious_on_error: true`）、挂点道具、等待升级阶梯与减动降级姿态声明化，支持像皮肤一样热加载，无需重编 Daemon。

---

## §8 分阶段实施路线与验收门禁

1. **Phase 1 — 性能底座 + `MonitorTopology` 多屏合成 + 模块拆分**
   - 实现 `Canvas` 脏矩形收集、`SetWinEventHook`、自适应帧率、IPC 帧合并邮箱、以及 `MonitorTopology` Per-Monitor 轻量合成池；拆解 `goop.rs` 与 `renderer/mod.rs`。
   - **门禁**：三屏（含竖屏 + 横屏 + 10 寸高 DPI 屏）模拟坐标映射与无缝跨接缝单测全过；空窗稳态 CPU 占用显著下降；`vx just test` 全绿。
2. **Phase 2 — `StageGraph` + `LandmarkResolver` + `SurfaceAttachment` + `LocomotionRouter`**
   - 落地多级舞台树、6 类子舞台 `StageRuleset`、Windows 桌面图标地标解析与传送门降级、趴边/贴墙/蹬墙跳、以及 Walk / SuperDash / QuantumBlink 路由。
   - **门禁**：所有形态通过 **No-Mirror 侧别不变量测试**（`fold` 折签左、`chick` 耳机右在贴墙与跨屏后均不反转）。
3. **Phase 3 — Comic-First 漫画表达 + Daemon `Director` + 挂点道具 + 首批 Skits**
   - 默认以角色周边 4 类漫画气泡取代居中灵动岛；上线 `Director` 弹性三段式调度、挂点道具系统与 CUA 全家桶 + `desktop.empty_trash` + `system.install_app` 剧本。
   - **门禁**：**P0 像素差分测试**（`YieldOverlay` 后 0 叠层像素）、P1 让位渗透测试、`prefers-reduced-motion` 静态姿态测试、以及 `node --test docs/tests/*.test.cjs` 全绿。
4. **Phase 4 — 单连接多路复用 + 异步外接 SDK + `BuddyToolMiddleware`**
   - 升级 Rust / Python / Node SDK 单连接复用、`EmitBatch`、`AsyncBuddyClient`、`@buddy.stage_act` 与 `BuddyToolMiddleware`。
   - **门禁**：端到端无阻塞基准测试（断连 `< 2 ns`、入队 `< 5 µs`）与跨语言 CI 全平台通过。
