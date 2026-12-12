# 把 DCC Buddy 接入现有工具

Windows 新配置的主助手默认显示半身像。启动前用 `DCC_BUDDY_PROFILE=classic|fold|chick` 选择小L、小X或小C。普通工具执行时显示执行态立绘。只有执行器已确认正在运行的 MCP 或 CUA 调用，才为 `busy` 或 `search` 携带 `--tool-kind mcp` 或 `--tool-kind cua`。七个专员使用[各自的 R2 造型](../PERSONAL-ASSISTANTS.md#r2-specialists)。

已选皮肤与光标样式优先。设置 `DCC_BUDDY_PORTRAIT=0` 恢复桌宠，取消该变量或改为 `auto` 恢复默认。设置 `DCC_BUDDY_REDUCED_MOTION=1` 保留静态姿态，使用 `--headless` 关闭叠层。运行 `agent-buddy skin show active --json` 查看下次启动的选择和原因。参见[接入契约](../PERSONAL-ASSISTANTS.md)和[离线动效示例](../../examples/personal-assistant/README.md)。

DCC Buddy 是本机执行器的可选状态通道，不是自动化工具本身。命令行脚本、编辑器插件、MCP 工具或普通后台任务都可以上报；不需要安装 DCC、桌面应用、网关或模型服务。在无图形界面环境也能核对状态；只用角色素材时甚至不需要运行 daemon。

## 第一次验证：不接触桌面

安装 [CLI 与 daemon](../../README.md)，运行 `agent-buddy daemon --headless --stdio`。在它的标准输入逐行粘贴下面的 JSON：

```jsonl
{"cmd":"emit","protocol_version":2,"event":{"type":"session_start","session":"audit","role":"code","label":"库存核对"}}
{"cmd":"emit","protocol_version":2,"event":{"type":"status","session":"audit","status":"busy","detail":"已核对 2 / 5 条","progress":0.4}}
{"cmd":"query","protocol_version":2,"session":"audit","token":42}
```

前两条不回包；最后一条应返回 `token: 42` 及 `snapshot.sessions` 中的 `audit`。这证明 daemon 收到了消息，不证明任何库存任务已经成功。关闭标准输入即可结束；此模式不会启动 HTTP 或监听供其他进程使用的 IPC。

## 在自己的项目里接入

1. **确定边界。** 在真正执行工作、知道已完成数量的回调处上报。不要让模型为每一帧另调一次工具。需要交给模型的仅是[简短策略](agent-context.md)，它不会自动安装 SDK 或提供屏幕操作权限。
2. **选择通道。** 多个进程一起使用时，由操作者启动 `agent-buddy daemon --headless`（需要原生显示时去掉 `--headless`）。使用 `agent-buddy emit`、Python 的 `agent_buddy.BuddyClient`、Node 的 `BuddyClient` 或 Rust/C++ 客户端写入本机管道/Unix socket。完整 Python 例子和各语言入口见[接入手册](skill-and-transports.md)。不想引入语言 SDK，可使用[脚本范例](../../examples/no-sdk/README.md)。
3. **关联一次工作。** 每个独立任务使用一个 `session`；普通后台程序可选 `code` 角色，不填 `dcc_type` 或 `target`。用 `session_start`、`status` 和 `session_end` 表达生命周期，需要时补充 `orav` 阶段。`status.progress` 是 0–1 的实际进度，不是百分数或字节数：2/5 写 `0.4`；总量未知时省略，而不是猜测。校验业务结果后才报 `done`。不要发送密钥、文件内容、私有推理或未经脱敏的用户路径。
4. **独立读取。** `agent-buddy status --json` 可检查状态；默认 HTTP 为 `127.0.0.1:9770`，只读 `/health`、`/v1/snapshot`、`/v1/events`（SSE）和 `/v1/ws`。不支持 HTTP 写入或 `tcp://` 事件发布。浏览器端可以显示进度，不会因此获得执行或控制权。
5. **验证降级。** 从头对比有 daemon、无 daemon 和 `AGENT_BUDDY_DISABLE=1` 三种模式，业务返回应相同。附带[库存核对](../../examples/context-agent-smoke/README.md)、[普通文件与 MCP 复制](../../examples/portable-progress/README.md)及[第二种 Agent 框架](../../examples/second-host/README.md)的示例。具体先决条件与验证边界以各示例为准。

正在更新本地程序？[daemon 指南](../USING-DAEMON.md)列出保留的 IPC 名称与环境变量。Voxy 的[离线素材包](../PORTABILITY.md)和[交互式设定图](../agent-buddy-spec.html)是视觉参考，不是某台机器上已经完成操作的证据。

## 是否增加模型 token？

由执行器本地发送的状态不会自动进入模型上下文；100 次进度更新不必变成 100 次模型回合。指令、工具 schema、由模型生成的代码、返回给模型的文字或截图以及重发的历史则需要计量。MCP 的 progress token 与 daemon 的关联 token 均非计费单位。参见 [A/B 计量方法](token-accounting.md)。
