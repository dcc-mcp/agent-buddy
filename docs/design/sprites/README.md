# Voxy 素材台 · 给人翻，也给 Agent 读

打开 [HTML 素材台](index.html) 选一个角色或效果；自动化直接读 [index.v1.json](index.v1.json)。不需要截图、OCR、浏览器爬取、联网或 npm install。`spider` 若指读取页面的爬虫，HTML 在执行 JS **之前**就提供索引和静态条目；若指 `sprite`，同一条目给出透明矢量帧、横向帧带及 PNG 皮肤导出。

## 素材边界

| 提供的素材 | 数量 | 如何复用 |
| --- | --- | --- |
| 角色动作集 | 2 种外观 × 8 个工种 × 5 个状态 = **80 组** | `classic` 经典方糖与 `fold` 折角团；每组 4 个不同姿势，共 320 幅角色帧 |
| 独立 FX | **8 种 × 3 帧 = 24 幅** | 月牙拖影、键帽冲击、选择角标、变换残像、关节旋弧、节点吸合、已核实勾、回读不符；可按工种色重新绘制 |
| 就绪示例 | [折角建模师五态](examples/fold-model/cua-skin.json) · [透明图集](examples/fold-model/atlas.png) · [图集描述](examples/fold-model/atlas.skin.json) | 五态图为 128² PNG；图集为 4 列 × 5 行，即 512 × 640。PNG 与两个 JSON 请保留在同一目录 |

**计数方式：**索引有 104 条（80 个角色动作集 + 24 个单帧 FX），共有 344 幅不同曝光帧。默认 128² 矢量图的首帧也出现在帧带里，不能重复算作新动作。`idle/look/work/happy/warn` 是可复用的身体姿势，`happy` 本身不是成功回执。照明、网格底纹、锚线和选中描边都只是素材台的校样背景，不烘焙进素材。

## Agent：从索引拿到图，而不是从页面截图

在仓库根目录运行（仅需 Node；导出 PNG 整包另需 ImageMagick 7）：

```sh
node docs/design/sprites/build-catalog.cjs list --profile fold --role model --state work
node docs/design/sprites/build-catalog.cjs emit sprite.fold.model.work --frame 2 --out my-model-contact.svg
node docs/design/sprites/build-catalog.cjs emit fx.selection-corners.1 --role rig --size 256 --out my-rig-selection.svg
node docs/design/sprites/export-skin.cjs --profile fold --role model --out my-new-fold-model
```

`emit` 若不传 `--out`，完整 SVG 写入 stdout；传 `--out` 不覆盖已有文件。皮肤的输出目录也须是尚不存在的新目录，父目录已存在。示例图集从上到下为 `idle / review / work / happy / warn` 五行：`review` 行使用素材 `look` 的观察姿势，不冒充 16 向 `look_a/look_b` 图集。批量工作用 JSON 而非解析终端文本。例如以下代码从仓库根目录调用，逐工种产生一份静态身体 SVG 字符串；写哪些文件由调用者决定：

```js
const index = require('./docs/design/sprites/index.v1.json');
const {renderSprite} = require('./docs/design/sprites/draw-sprite.cjs');
const models = index.entries.filter(e => e.kind === 'sprite' && e.profile === 'fold' && e.state === 'work');
const frames = models.map(e => ({id:e.id, svg:renderSprite({profile:e.profile, role:e.role, state:e.state, frame:2, size:128})}));
```

**索引约定 `voxy.asset-index.v1`：**

- ID 格式稳定：`sprite.<profile>.<role>.<state>` 或 `fx.<effect>.<frame>`。一套动作不靠文件名顺序排序。`kind` 决定哪些字段有意义：FX 的 `profile/role/state` 为 `null`（设计上可复用；松散预览默认取 `lead` 色），角色的 `effect/frame` 为 `null`。
- `svg` 是可直接使用的透明首帧/FX 单帧。`strip` 是角色横带；四格从左到右 `0…3`，`cellSize=128`。角色第 `i` 格源矩形为 `[i*128, 0, 128, 128]`。`frames=1` 的 FX 不要再裁格，其 `frame` 是在效果族中的曝光序号。所有路径相对于磁盘上的**索引目录**，不是当前终端或发布预览服务的根。
- `anchor=[u,v]`，原点在图像左上，向右、向下为正。设实际绘制尺寸为 `W × H`、目标点为 `(tx,ty)`，图像左上角应放在 `(tx−uW, ty−vH)`。角色共享中心注册点；FX 各自声明锚点。工种躯体放角色位置，选框放目标，变换残像放动作前的原位，勾放标记区，**不要全部画在鼠标尖上**。
- HTML 的 `script#voxy-asset-index[type="application/json"]` 和 JSON 文件语义相同；每个条目有 `[data-asset-id]`。可用 HTML 解析器直接取 JSON；不要执行页面脚本来发现 ID。网页是单文件浏览版，仓库同时提供真实可寻址的 SVG 路径。

## 接上动作与反馈

```js
const {selectAssets} = require('./docs/design/sprites/select-assets.cjs');
const snap = {profile:'fold',role:'model',route:'viewport',tool:{kind:'select',id:'panel-a/pick-1',ageMs:26,target:{x:312,y:180}}};
const pending = selectAssets(snap, 1); // 角色帧 + 选角，不画勾
const done = selectAssets({...snap,readback:{id:'panel-a/pick-1',status:'ok'}}, 1); // 才允许 verified-check
const capture = selectAssets({...snap,capture:true}, 1); // body:null, effects:[]
```

[素材选择器](select-assets.cjs) 消费[同一个行为函数](../resolve-voxy.cjs)。`exposure` 是调用者提供的**美术帧序号**，不是回读时钟。`work` 的四格对应蓄力、伸手、接触、回弹，使用行为函数的 `phase` 选格。P0 清空前帧；P1 平面素材无法单独收回烘焙的手，保守地不画身体或 FX，不偷偷复用上帧。若 `fallback` 为 `pocket_artisan_to_seed`，说明五态素材未覆盖展开小匠：可取奶白原团或接实时骨骼。绒偶是实体材质方向，不是第六个 PNG 状态。

像素皮肤**不能**随意改变眼球朝向、独立移动一只爪或重建宿主几何。精确指向任意顶点、眼神看准任意键帽等任务应读行为函数的 `gaze.target` / `pawTarget`，用[设计令牌](../voxy-family.v1.json)渲染参数化角色；单张 PNG 只做姿态提示。若本次输入无效，清场而不是保留上一帧。减少动态时停止循环和瞬态拖影、冲击、旋弧，保留静态选择与确实完成的回读标记。

## 加一个效果而不改 HTML

从 [双线键跳示例](examples/double-tap.fx.json) 开始。这是**附加配方**，不在八个默认效果计数内。下面的调用不动仓库即可试画；要正式加入目录，将其 `effects[0]` 加到 [effects.v1.json](effects.v1.json) 的 `effects` 数组，重新构建即可得到新的三条索引与素材。不要复制粘贴脚本或 SVG 字符串到配方。

```js
const {validateEffects,renderEffect} = require('./docs/design/sprites/draw-effect.cjs');
const base = require('./docs/design/sprites/effects.v1.json');
const extra = require('./docs/design/sprites/examples/double-tap.fx.json');
const library = {version:1,effects:[...base.effects,...extra.effects]};
validateEffects(library);
const svg = renderEffect({effect:'double-tap',role:'anim',frame:1,size:128}, library);
```

每项给 `id/label/description/gate/anchor/frames`。三帧每帧是由后至前的图元数组；`line`、`circle` 或带 `commands` 的 `path`（绝对 `M/L/Q/C/Z`），坐标在 128 单位画布内。`$primary` 和 `$bevel` 从工种取值，`$success/$warning` 只用于对应语义。`gate` 取既有触发条件：`reach/contact/selection/unverified-transform/rotate/graph/verified/mismatch`。同一 gate 可有多个图层；若新图只是旧图的**替代**，应移除或停用旧条目，不要叠两套重复标记。新 gate 必须另写触发逻辑与冲突测试。此配方是素材台格式，不是可以直接填入宿主皮肤的 `fx_layers`；宿主皮肤的 `effects.fx_layers` 使用另一套声明式图元（`ring`/`star`/`orbiter`/`spark_burst`/`halo`/`scanline`/`badge_dot`/`diamond`），见[扩展指南](../../EXTENSIBILITY.md)。

## 生成、验证、分发

```sh
node docs/design/sprites/build-catalog.cjs
node docs/design/sprites/build-catalog.cjs --check
node --test docs/tests/*.test.cjs
```

不要手改 `assets/`、`index.v1.json` 和 `index.html`：它们由同一套源数据生成。外观轮廓和眼位改[家族令牌](../voxy-family.v1.json)，身体表演改[逐帧绘制器](draw-sprite.cjs)，FX 改声明式配方。网页下载单张 SVG/PNG、横带 PNG 或所选工种的五态内嵌 PNG JSON。CLI 输出相对文件版五态包和二维图集。`flip_with_gaze:false` 保住额角与经典倒角的方向；不含截图守卫、宿主场景或实际鼠标输入能力。交付前应在目标宿主验证 DPI、透明边缘和遮挡；提供示例不等于已经安装或发布一款皮肤。
