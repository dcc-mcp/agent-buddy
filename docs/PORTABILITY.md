# Voxy 跨平台与独立使用指南 (Standalone & Portability Guide)

不安装 Maya / Blender / Houdini、不编译 Rust、不运行 `agent-buddy-daemon`，也可以在任意 Web 应用、桌面挂件、游戏引擎或 AI Agent 平台中直接复用 Voxy 的视觉令牌、透明素材与行为契约。

无论是 **Git 仓库检出**，还是由 `node scripts/pack-voxy-kit.cjs --out voxy-kit.zip` 打出的**独立离线压缩包**，内部目录结构完全一致。

---

## 1 · 按平台选择入口 (Prerequisites Matrix)

| 使用场景 | 需要什么环境 | 入口文件 / 命令 | 能得到什么 |
| :--- | :--- | :--- | :--- |
| **纯浏览器 / 设计师** | 仅浏览器（零安装） | [`docs/design/sprites/index.html`](design/sprites/index.html) · [`examples/portable/atlas-viewer.html`](../examples/portable/atlas-viewer.html) | 离线筛选、逐帧校样，导出透明 SVG / PNG / 横带 / 五态皮肤 JSON |
| **Node.js / Web / Electron** | Node.js 22+（零 npm 依赖） | [`docs/design/resolve-voxy.cjs`](design/resolve-voxy.cjs) · [`docs/design/sprites/build-catalog.cjs`](design/sprites/build-catalog.cjs) | 行为状态机、按 ID 输出任意帧 SVG、校验 40 条黄金用例 |
| **Python 工具链 / 脚本** | Python 3.9+（仅标准库） | [`examples/portable/voxy_assets.py`](../examples/portable/voxy_assets.py) | 按稳定 ID 查询、核验路径、安全复制透明 SVG（无需 Node） |
| **批量导出 PNG / 图集皮肤** | Node.js 22+ & ImageMagick 7 | [`docs/design/sprites/export-skin.cjs`](design/sprites/export-skin.cjs) | 5 张 `128×128` 透明 PNG + `512×640` 4×5 透明图集 + 皮肤清单 |
| **Unity / Godot / Rust / C++ / Swift** | 任意支持 JSON + PNG/SVG 的引擎 | [`docs/design/voxy-family.v1.json`](design/voxy-family.v1.json) + [`docs/design/voxy-cases.v1.json`](design/voxy-cases.v1.json) + [`atlas.png`](design/sprites/examples/fold-model/atlas.png) | 读取统一色板/坐标，按 40 条黄金用例验收自研状态机 |
| **跨平台 AI Agent** | 支持 Markdown Skill 的任意宿主 | [`skills/README.md`](../skills/README.md) | 零配置加载 `voxy-asset-kit` 与 `voxy-behavior-port` 技能 |

---

## 2 · 零依赖浏览器与前端集成 (Browser / WebView)

- **离线素材台**：直接双击 [`docs/design/sprites/index.html`](design/sprites/index.html)。无需启动本地 HTTP 服务器，所有 104 个条目与 344 帧源矢量均已内嵌；可直接下载当前帧透明 PNG、四帧横带或内嵌 PNG 的五态 `dcc-cua.skin.v1` JSON。
- **4×5 透明图集播放示例**：打开 [`examples/portable/atlas-viewer.html`](../examples/portable/atlas-viewer.html)，演示如何用纯 CSS `background-position` 裁切 `512×640` 透明图集（零 `fetch()`，避免 `file://` 跨域报错），并自动响应 `prefers-reduced-motion: reduce`。

---

## 3 · Python 3 零依赖读取 (No Node Required)

在仓库或解压包根目录运行（也可通过 `--root <dir>` 指定任意位置）：

```bash
python examples/portable/voxy_assets.py --help
python examples/portable/voxy_assets.py list --profile fold --role model --state work
python examples/portable/voxy_assets.py info sprite.fold.model.work
python examples/portable/voxy_assets.py copy sprite.fold.model.work --strip --out ./model-work-strip.svg
```

- `copy` 拒绝覆盖已有文件，并严格校对路径不越出 `docs/design/sprites/`。
- `sprite.*` 条目包含单帧首图 (`svg`) 与四帧横带 (`strip`)；`fx.*` 条目只有单帧 (`strip: null`)。

---

## 4 · 移植到其他语言与游戏/桌面引擎 (Non-JS Porting)

1. **读取令牌与图集约定**：
   - 角色色、轮廓与时序以 [`docs/design/voxy-family.v1.json`](design/voxy-family.v1.json) 为准。
   - 4×5 透明图集行序（从 0 开始）：`0 = idle`、`1 = review`（对应素材 `look` 观察姿，非 16 向 `look_a/b`）、`2 = work`（蓄力/伸手/接触/回弹）、`3 = happy`、`4 = warn`。
   - **禁止整图水平镜像**：保持 `flip_with_gaze: false`，避免把折角团额角青折带和经典方糖暗面翻反。
   - **锚点公式**：索引中的 `anchor = [u, v]` 以图像左上角为原点；在目标点 `(tx, ty)` 绘制宽 `W`、高 `H` 时，左上角放 `(tx - u*W, ty - v*H)`。
2. **接入 `P0 → P4` 行为状态机**：
   - 对照 [`docs/design/resolve-voxy.cjs`](design/resolve-voxy.cjs) 与 [`docs/design/README.md`](design/README.md) 实现纯函数状态投影，并跑通 [`docs/design/voxy-cases.v1.json`](design/voxy-cases.v1.json) 的全部 40 条黄金用例。
   - **关键不变量**：`P0` 截图必须清空前帧全部叠层；`P1` 真人接管立即松手并穿透点击；`P2` 只有匹配同一操作 ID 的回读成功才允许显示 `verified-check`；只读 `camera` 永不显示写入完成勾。

---

## 5 · 打包分发离线 Kit (Reproducible Offline Bundle)

```bash
node scripts/pack-voxy-kit.cjs --out ./voxy-portable-kit.zip
```

打出的 `.zip` 仅依赖 Node.js 内置模块（无外部 zip 工具），包含完整文档、令牌、40 条黄金用例、104 条精灵/FX 资产与离线工作台、可运行示例、两个跨平台 Agent Skills 以及独立测试。解压后可直接运行：

```bash
node docs/design/sprites/build-catalog.cjs --check
node --test docs/tests/voxy-sprite-library.test.cjs docs/tests/voxy-portable-use.test.cjs
```

---

## 6 · 安全与边界说明 (Non-Goals)

- 本便携包与示例**不包含**原生操作系统透明置顶窗、DCC 宿主插件或全局皮肤自动安装脚本。
- 需要实时状态时，另行运行完整项目中的 `agent-buddy-daemon`（仓库指南：`docs/USING-DAEMON.md`）。静态素材包不提供 IPC、窗口权限或对宿主操作结果的验证。
- 详细 Agent 技能安装方法见 [`skills/README.md`](../skills/README.md)。
