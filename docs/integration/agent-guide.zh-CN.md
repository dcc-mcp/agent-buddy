# 把 Agent 的执行过程显示出来

[English README](../../README.md) · [可注入的短指令](agent-context.md) · [token 计量](token-accounting.md)

**Agent Buddy 是执行器旁边的一条可选上报通道，不是 hook。** 它不拦截鼠标、键盘、系统调用或 MCP，不监视第三方进程，也不会通过注入代码去接管软件。Agent 在有权限的工具里做事；知道操作事实的那段代码把少量事件发给 Buddy。一个只会对话、不能调用工具或触达执行器的 Agent，不能仅靠提示词获得这个能力。

## 直接加进已有 Skill：两条路径

- **有 SDK：** 在已有 Skill 的“执行步骤”后加上[可复制的上报约定](../../examples/skills/report-agent-work/SKILL.md)，在底层工具函数复用一个 Buddy 客户端。C++17 可用单头文件 / CMake；Node.js、Python、Rust 有各自的客户端；Web 或 Electron 渲染进程用 `agent-buddy/web` 的 `fetch` / SSE。不要为了上报把 C++ 或 Node 工具改写成 Python。
- **不用 SDK：** 仍加同一个 Skill 约定，直接用 HTTP。操作者预先指定本机桥接地址；工具开始时带超时请求 `GET /v1/health`，确认 `ok`、`service == "agent-buddy"`、`protocol_version == 1` 和所需的 `event_types`。每次需要上报时向 `POST /v1/emit` 发**事件对象本身**；不依赖 Python，也不需导入任何 Buddy 包。也可给自己启动、持有的 `--stdio` 子进程写 JSONL 信封。`AGENT_BUDDY_ENDPOINT` 是 IPC 地址，而 `AGENT_BUDDY_HTTP_URL` 是免 SDK 示例约定的 HTTP 地址，两者不要混用。
- **daemon 不在：** 关闭标志优先；未配置、超时、服务不匹配、无法连接都跳过上报。不要扫描端口、自动安装服务，也不要因为上报失败而重试原操作。有 daemon 也不代表已开启显示器；2xx 代表收到事件，不证明屏幕已经绘制。

[完整调用对照和请求体](skill-and-transports.md) · [可执行的 PowerShell / sh + curl 示例](../../examples/no-sdk/README.md)。普通 Agent skill、DCC 工具包和 MCP server 安装目录不是同一概念；复制到你的宿主支持的 skill 路径或合入现有 Skill 即可，不必注册系统 hook。

**从零试一次（以 PowerShell 为例）：** 在终端 A 启动下面第 1 步的 daemon。在终端 B 运行以下命令。第一次会查询能力并用 HTTP 发送进度，第二次只跑业务，两次都应输出 `checked=4 valid=3 invalid=1`。

```powershell
$env:AGENT_BUDDY_HTTP_URL = 'http://127.0.0.1:9877'
pwsh -NoProfile -File examples/no-sdk/checksums.ps1
$env:AGENT_BUDDY_DISABLE = '1'
pwsh -NoProfile -File examples/no-sdk/checksums.ps1
Remove-Item Env:AGENT_BUDDY_DISABLE, Env:AGENT_BUDDY_HTTP_URL
```

在 POSIX shell 下，运行 `AGENT_BUDDY_HTTP_URL=http://127.0.0.1:9877 sh examples/no-sdk/checksums.sh` 即可；即使没有 curl，校验任务仍会完成。想旁观进度，在执行前另开终端订阅 `GET /v1/events`。此例只发送两条快照：已校验 2 条（总量未知），以及最终 4/4；不会把条码内容发送给模型或展示器。

## 如何接入自己的 Agent

1. 给执行器配置本地 reporter。在仓库根目录运行 `cargo run -p agent-buddy-daemon -- --endpoint tcp://127.0.0.1:9876 --http 127.0.0.1:9877`，然后按 [快速开始](../../README.md#quick-start-from-a-checkout) 接入。也可让执行器拥有一个 `--stdio` 子进程；无需 DCC、GUI 或模型 API 密钥。
2. 将[这段策略](agent-context.md)加到 Agent 的初始任务上下文：沿用原有授权路径，标明真实来源，仅报告已经观察到的目标与已完成的工作量，向模型返回业务结果而非遥测流水。**指令只提供约定，不注入应用，不授予权限。** 若已有固定工具，优先在工具实现或调用方写一次上报逻辑，而不是让模型反复调用“更新进度”工具。
3. 让执行器在命令启动、界面操作、工具响应、分块确认以及业务校验之后上报。生产端合并高频更新，例如每 250 ms 至多一次，并在结束时尽力发出终态。即使遥测缺席、丢帧或断连，保留原工具的成功、失败和取消语义。
4. 另一个本地进程订阅事件并画出伴侣。[原生参考展示器](../../examples/native-overlay/)使用独立的小窗口和明确提供的显示区域，不依赖 WebView。若只做离线验证，可用 SSE 订阅器而完全不创建窗口。

### 三种执行方式，不画成同一种动作

| 真实来源 | 上报和呈现什么 | 不做什么 |
|---|---|---|
| CLI 或普通执行器 | `cli/command`：命令简称、业务阶段、实际结果；可显示终端徽标 | 不把参数、完整命令行、环境变量或日志原文送上屏；不伪造鼠标 |
| CUA | `cua/click`、`scroll`、`tab_switch`：在已绑定表面的归一化目标旁画小箭头，前后目标间平滑移动；换 Tab 时重新确认目标 | 没有坐标就不猜；不移动真实鼠标，不复制页面内容；相同坐标不等于相同窗口 |
| MCP | `mcp/tool_call` 或 `verify`：工具名、结果、能定位时的对象标记。没有空间目标的文件工具只显示徽标 | 发起调用不等于成功；不要把不可见的文件读写伪装成屏幕点击 |

MCP 可以由命令行客户端发起；这并不会把它变成 `cli`。反过来，脚本在 Blender 内写 K 帧并不意味着调用过 MCP。每个阶段以实际执行路径为准。

### 以“上传进度”为例

下面是**工具内部回调**的写法（`on_ack` 由自己的上传器在收到应答时调用，而不是由 LLM 计时推算）：

```python
from time import monotonic
from agent_buddy import BuddyClient

buddy = BuddyClient.try_connect("tcp://127.0.0.1:9876")

def reporter(task_id, total=None):
    last_emit = float("-inf")

    def on_ack(acknowledged_bytes, status="running"):
        nonlocal last_emit
        now = monotonic()
        if status == "running" and now - last_emit < 0.25:
            return
        last_emit = now
        buddy.emit_progress("transfer-worker", task_id, acknowledged_bytes,
                            status, total=total, unit="bytes")
    return on_ack
```

已确认 524288 / 1048576 字节才是 50%；从本地文件**读了**多少字节并不表示服务器已**收了**多少。`completed/total` 是绝对计数；总量未知省略 `total`，显示已完成数量或活动状态。`total=0` 表示已知的空任务，不做除法。最后一块被确认也不等于校验成功：可先上报 `running` 到满值，待远端确认或校验后再发 `succeeded`。失败和取消则保留最后的真实计数。MCP 未提供内部分块进度时，只报告真实可见的单位，如“3 次调用已完成”，绝不估算其字节百分比。

### 哪些规则由协议强制，哪些需要执行器保证？

- `action` 显式携带 `agent_id / source / kind`，`source` 和 `kind` 为枚举，`target` 可省略；提供时 `x/y` 必须是 [0,1] 内有限数，以绑定表面左上角为原点。坐标不是窗口句柄，也不是可执行指令。
- `progress` 以 `(agent_id, task_id)` 分组，`completed` 与可选的 `total` 为非负整数。若总量已知，不接受超出总量或未到总量的 `succeeded`。支持 `running / succeeded / failed / cancelled`；不把“发起请求”或“收到事件”当作完成。
- 新动作和进度事件的必需 ID 不能为空白、最多 128 UTF-8 字节；动作标签最多 256 字节，计量单位最多 64 字节。按字节而非字符数限制，且不替代脱敏。
- 每条消息可独立验证；同一任务的单调性、重试分配新 ID、终态去重、采样、脱敏和成功判据由执行器/展示器负责。SSE 是尽力投递而非持久队列。不要把协议 ACK 当作应用成功或隐私证明。`agent_id` 也不是身份认证。

### Overlay 会不会挡住原窗口？

交互与视觉是两件事。参考展示器请求透明、点击穿透和不抢焦点，只在目标旁短暂绘制；它没有把业务窗口嵌入 WebView，不改变布局，输入仍应由原应用处理。**看得见的像素仍可能遮住文字，也可能进入截图。** 真正需要干净图像时，应排除该图层，或先关闭/隐藏展示器并验证画面再截图。目前核心 daemon 的 `yield_overlay` 应答只代表协议状态，不保证外部展示器已隐藏或合成器已刷新。平台行为及 Wayland 限制见[原生展示器说明](../../examples/native-overlay/README.md)。仅在受信任的本机环境中使用；禁止携带密钥、用户文件内容、私有推理或未脱敏路径。

## 有哪些实际验证？

| 场景 | 观察到的结果 |
|---|---|
| [一次真正的 Agent 接受上下文指令](../../examples/context-agent-smoke/README.md) | 执行器校验 8 行 CSV、3 个 SKU、合计 31 件；daemon 收到 1 个动作和 3 个进度事件（3、6、最终 8/8）。开启、禁用、找不到 daemon 时，任务输出相同。复跑的是确定性执行器，不是再次调用模型。 |
| [另一个 Agent 框架：Pydantic AI](../../examples/second-host/README.md) | 真实框架加载同一份策略，用离线 TestModel 固定选择工具；开启和关闭时都是 2 次本地模型请求、1 次工具调用，业务返回完全一致。4 个 Buddy 事件不进入对话。本项不是商业模型遵循度或账单测试。 |
| [普通程序与未改动的文件系统 MCP](../../examples/portable-progress/README.md) | 对同一份 200000 字节的合成文件，普通分块复制显示真实字节进度；原版 MCP 服务器经 stdio 完成 `read_text_file`、`write_file`、`get_file_info`，显示 0→3 次调用。两份输出经独立 SHA-256 校验一致；14 个事件通过真实 SSE 被观察到。 |
| [复杂任务与 Blender 动画](../showcase/complex-task/blender/README.md) | 浏览器搜索、切换 Tab 和核对文档给出操作依据；建模方案是演示作者设计。实际 CLI 创建可编辑场景，重新打开确认第 1 / 25 / 49 / 73 / 97 帧分别为 0° / 90° / 180° / 270° / 360°，固定相机。 |

上述结果验证的是**不同执行环境可以主动上报同一种协议**，不是宣称已经测过所有商业 Agent、操作系统或原生合成器。

## token 会不会随进度条刷新而增长？

**不会仅仅因为多画了几帧就增加模型 token。** 若上报在执行器里通过 IPC 完成，并不把这些消息塞回模型上下文，上传过程中 100 次进度回调也无需 100 个模型回合。初始指令、工具 schema、模型自己生成的报告调用及参数、回给模型的消息/截图，以及后续请求中重复携带的历史，则要按供应商规则计量。同样的一段上下文若随十次请求发送，不能假定只算一次。缓存可能改变单价，不等于免费。

作为可复算的例子，[英文策略文本](agent-context.md)（含末尾换行）在 `o200k_base` 下为 **86 tokens**，这只是文本单位，不是任一供应商的账单。还要计入消息封装、缓存和输出等；MCP 的 progress token 或 overlay 的关联 token 是标识符，不是计费 token。详见 [A/B 计量方法](token-accounting.md)。
