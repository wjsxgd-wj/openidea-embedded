---
name: OpenIDEA Embedded Review
description: 审查 OpenIDEA Embedded 插件与 Agent（wjsxgd.embedded / openidea-embedded-agent）的可用性、U 系列回归、架构与可扩展性、文档及发布一致性；用于全局评审、找缺陷、改前核对和发布收口。Covers global review, regression checklist, release readiness, pure-software verification, and hardware-boundary rules.
---

# OpenIDEA Embedded 审查

## 目的

对本仓库（OpenIDEA Embedded 插件 + 原生 Agent）做可执行的全局审查，优先发现：
- 会在真实使用或发布中失败的缺陷；
- 与 `docs/VERIFICATION.md` 历史 U 项冲突/回归的问题；
- 可用性、生命周期、进程/资源清理、状态一致性问题；
- 架构和扩展性风险；
- 文档、版本、哈希、目标包和安装步骤不一致。

本 skill 既是审查流程，也是改代码前的回归约束。

## 不可违反的约束

1. **保持通用**：不得引入 SmartX/RTxx 的项目专用路径、设备名、配置或本机私有路径（例如 `D:/armtools`、`D:\openidea`）；MCU 数据放外置 `targets/<id>/` 目标包，Agent 不内置厂商 YAML。
2. **硬件边界**：J-Link、probe-rs、真实板卡、真实串口、真实烧录/调试只能由用户执行确认。审查/开发阶段只做代码和纯软件测试；不得主动启动硬件调试/烧录/串口连接，不得修改已有测试工程。
3. **产品边界**：保持单 docked WebView `embedded.workbench`、J-Link/probe-rs 由插件/Agent 内置驱动；不新增 `ide.commands`，不依赖原生 `.openidea/run.toml` 运行配置，不生成工程内调试脚本。
4. **可追溯**：每个用户报告或审查确认的问题都登记为 `docs/VERIFICATION.md` 的 `Uxx`（只增不删）；改动后跑 `scripts/verify.ps1`，并更新相关文档。硬件项必须明确标为待硬件/待用户确认，不能宣称硬件通过。
5. **只读先于修改**：先记录基线、证据和预期验证，再改代码；不要为了“看起来完成”而删除功能或跳过失败项。

## 工作流程

### 1. 建立审查基线
- `git status --short`、`git log --oneline -15`，记录分支、HEAD、工作区是否干净。
- 阅读：
  - `docs/VERIFICATION.md`（权威 U 项与状态）
  - `docs/SPECIFICATION.md`
  - `docs/PRODUCTIZATION_PLAN.md`
  - `docs/IMPLEMENTATION_PLAN.md`
  - `README.md`、`README.zh-CN.md`、`plugin/README.md`、`PUBLISHING.md`、`targets/README.md`
- 检查 `plugin/plugin.toml`、各 `Cargo.toml`、`release-out/`、`release-out/SHA256SUMS.txt`、registry 文件中的版本/权限/资产。

### 2. 先跑纯软件静态检查
```powershell
cargo check --workspace --all-targets
Push-Location plugin; cargo check --release --all-targets; Pop-Location
```
关注：编译警告、`#[allow(dead_code)]`、未使用依赖/字段、被永久关闭但残留的传输代码（如 `WS_RELAY_ENABLED = false` + `agent/src/ws.rs`）。

需要完整自动门禁时运行（遵循项目约定，不涉及真实硬件会话）：
```powershell
pwsh -File scripts/verify.ps1
```
注意：`verify.ps1` 的通过只证明纯软件门禁；不要把单元测试通过当作硬件/真串口通过。

### 3. 按矩阵审查
逐项阅读下方“审查重点”。对每个疑点给出：`严重度 / 文件:行 / 证据 / 影响 / 最小修复 / 验证方式`。不要只报告“看起来有风险”，要尽量用代码路径、协议语义、生成物内容或不一致文档给出证据。

### 4. 核对历史 U 项和发布闭环
- 检查 U01–当前最大 Uxx 的修复是否仍在代码中，是否被后续重构破坏。
- 检查文档中旧状态表是否仍写“待修/待实施”而正文已写“已实现”；发现状态漂移要列为审查发现。
- 检查 `release-out/` 是否真正包含当前源码产物，而不是只内部哈希一致：版本号、签名包、Agent、Linux/Windows 产物、目标包 zip、`SHA256SUMS.txt`、PUBLISHING/registry 必须一致。
- 新问题先登记 `Uxx`（例如 `U46` 起），再修。修完更新状态、回归验证和必要的 README/规格/计划。

### 5. 输出格式
按严重度输出：
1. **P0 / 发布或功能阻断**：不修会导致发布不可用、核心功能错误或数据/资源严重问题。
2. **P1 / 可用性与稳定性**：真实使用会卡住、泄漏、静默丢日志、状态不一致、不可诊断。
3. **P2 / 架构、扩展性、文档与清理项**。
4. **已核对/未见回归**：明确列出已确认仍存在的修复，未验证的硬件项，以及本次执行过的命令和结果。

最后给出建议修复顺序与需要用户执行的硬件验收清单。只读审查结束时明确说明“未修改源码”。

## 审查重点（项目特有陷阱）

### Agent / 并发 / 生命周期
- `agent/src/main.rs`：stdin 调度是否正确分流 debug/serial/异步任务；`read_until` 是否先无界读再检查 `MAX_LINE_BYTES`；非法 JSON 是否静默丢弃；shutdown 是否在超时内清理所有 actor/子进程。
- `agent/src/jobs.rs`：输出低优先级队列的 `try_send` 是否静默丢弃且无溢出提示；Linux 取消是否真的杀整棵进程树（不能只 `kill -TERM <pid>`）；取消与子进程刚启动的竞态；临时清理文件在所有失败路径是否清理。
- `agent/src/debug.rs`：
  - GDB MI 响应结构与解析器是否匹配（尤其 `-data-disassemble -- 0` 返回嵌套 `src_and_asm_line/line_asm_insn`，而扁平 parser 只认顶层 `asm_insns`）。
  - J-Link/probe-rs 的 reset/halt/Main/Reset 命令是否按后端正确分支；不能对 probe-rs 发送已知会停在 `PC=0/__Vectors` 的 `monitor reset halt`。
  - `reset_halt_command()` 与启动/`to_main()`/`reset()` 是否一致。
  - GDB stdout 关闭/Server 提前退出是否清理另一方进程；`stop_internal()` 是否只杀直接子进程；GDB 异常退出后 Server 是否残留。
  - 启动 stop 抑制标志（`debug_startup_stop`）在 `run_to_main=false`/`halted` 时是否可能永久吞掉真实 stop。
  - probe-rs 就绪日志判断是否可能误判；启动 20s 超时路径清理。
  - 条件/日志/禁用断点 token 映射、断点同步清空重插是否留下旧 token。
- 进程清理：Windows 与 Linux 都要检查；`kill_on_drop` 只保证直接子进程，不保证孙进程。
- 插件会话：`plugin/src/lib.rs` 的 `sessions` 是否只增不删、无 Drop/项目关闭回收、异常退出后状态/定时器是否卡住；暂停态（`stopped/halted`）是否需要轮询异步 Agent 事件。

### 串口
- `agent/src/serial.rs`：读/写线程异常退出后是否从 `sessions` 移除并停止另一端线程；`serial.closed` 后插件是否回发关闭；重复重连是否泄漏会话/线程/缓冲；`open()` 是否可能卡住且无插件侧超时复位。
- `RingBuffer` 溢出必须显式上报；TX 队列是否无界；关闭是否在有界时间内 join；UTF-8 跨 chunk、时间戳和序列号测试是否覆盖。
- `plugin/web/workbench.html` 的 6 秒连接计时器只是 UI 状态，检查插件 `serial_connecting` 是否也会复位。
- 高吞吐下宿主轮询频率/每次拉取上限是否会造成实际吞吐不足（尤其隐藏视图/高波特率）。

### 目标包与设备数据
- `agent/src/device.rs`：扫描顺序、pack id 冲突、跨包同名 variant、`schema` 未校验、`variants[]` 缺字段仍可选、`resolve_probe_rs_chip_yaml` 只按 `name` 匹配而忽略 `probeRsChip` 覆写。
- J-Link device → probe-rs chip 映射必须考虑多对一歧义：不能 `find_map/find` 取第一个；典型如 `HC32F460xE` 同时对应 JETA/JEUA/KETA/KEUA/PEHB/PETB。
- 外置目标包必须可发布：`targets/` 需要 zip/发布资产/安装说明，干净机器只装 Agent + 插件时也能获得目标配置。
- 内存模型目前是单 Flash + 单 RAM；检查 pack parser 对多 bank/多 RAM/非连续区域的启发式是否会产生错误布局。
- 脚手架（`plugin/src/scaffold.rs`）生成的 probe-rs flash target 必须携带外部目标 `--chip-description-path`；J-Link/probe-rs 生成行为要对称或有明确说明。

### 插件 / 配置 / UI
- `plugin/src/config.rs`：serde default 迁移、sanitize 边界、`apply_detected` 不覆盖用户编辑、`flash_backend`/`native_flash_tool` 回退逻辑。
- `plugin/src/lib.rs`：`config.save` 是否保留插件管理的断点/元数据/watch；`debug` 状态守卫是否覆盖所有命令；`toolchain.detect` 是否仍用同步一次性 Agent 调用阻塞插件线程（应异步复用持久 Agent 并设超时）；`needs_poll` 是否覆盖暂停态；`op_scaffold` 文件冲突检查与部分写失败处理；路径越界检查是否真实规范化（`..`）。
- `plugin/web/workbench.html`：配置控件回读/旧状态覆盖、目标选择、probe/device 刷新按钮禁用恢复、Watch/Memory/Disassembly/断点编辑/栈帧选择的暂停守卫、混合中英文文案、隐藏视图/高速串口的渲染上限与节流。
- 后端切换映射与插件自动映射使用同一逻辑，避免 UI 和后台选到不同 variant。

### 架构与扩展性
- 评估是否值得抽出 `DebugBackend` / `FlashBackend` 能力描述，避免 J-Link/probe-rs 分支散落在 debug、flash、config、UI 多处。
- 目标包 schema 应版本化、校验必填字段，并为多内存区域留扩展；新家族应只需放包和刷新目标。
- 清理死代码/死依赖（WS relay、未使用字段/函数、未使用 workspace 依赖），保持 warning 为 0。

### 文档与发布
- 根 `README.md`/`README.zh-CN.md` 与 `plugin/README.md` 是否一致，是否仍写“Watch/Memory not supported”、旧协议表、旧测试数量、旧目录结构。
- `docs/VERIFICATION.md` 顶部状态与后文实施状态是否矛盾；`SPECIFICATION`/`PRODUCTIZATION_PLAN` 是否仍称草案/内置 YAML/旧 P1 范围。
- 版本是否单一来源：`plugin.toml`、Cargo、`verify.ps1` 硬编码包名、PUBLISHING、registry、`release-out/`、发布资产列表。
- `verify.ps1` 应检查版本/包内容/目标包资产，不只是 `release-out` 内部哈希自洽。

## 参考

详细检查清单与 2026-12-26 基线审查快照见 `references/review-checklist.md`。该快照只用于对照和回归，不要当成当前 HEAD 的结论；每次审查都要重新核对。
