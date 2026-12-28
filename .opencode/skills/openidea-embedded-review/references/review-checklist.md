# OpenIDEA Embedded 审查检查清单

## 通用审查顺序

1. 基线：分支、HEAD、工作区、`docs/VERIFICATION.md` 最新 U 项。
2. 纯软件静态门禁：`cargo check`（workspace + plugin），再按需 `scripts/verify.ps1`。
3. 发布闭环：源码版本、manifest、Cargo、签名包、Agent（Windows/Linux）、目标包 zip、SHA256SUMS、PUBLISHING/registry、安装说明。
4. 功能路径：启动/停止/清理、异常断开、超时、状态机、配置迁移、目标包加载、脚手架生成。
5. 回归：对照历史 U 项和 `references` 中基线发现；新增问题登记 `Uxx` 后修复。
6. 输出：P0/P1/P2 + 文件行号 + 证据 + 最小修复 + 验证方式；未执行硬件项明确列出。

## 观察点清单

### 发布与版本
- [ ] `plugin/plugin.toml`、根/Agent/插件 Cargo 版本一致。
- [ ] 签名包文件名、内容与当前源码/manifest 版本一致（不是旧候选包）。
- [ ] `release-out/SHA256SUMS.txt` 列出全部发布资产，包括目标包 zip；哈希与文件一致。
- [ ] README 安装步骤覆盖目标包获取/放置方式；干净机器只装插件 + Agent 也能用 HC32F460/CIU32L0。
- [ ] PUBLISHING、release notes、registry 的版本/URL/sha 更新。
- [ ] `verify.ps1` 不再硬编码旧版本文件名，能检查版本一致性和目标包资产。

### Agent 进程与生命周期
- [ ] `debug.start` 失败/target 缺失/GDB 启动失败时不会遗留 GDB 或 GDB Server。
- [ ] GDB stdout 关闭、Server 提前退出、Agent EOF 三个方向都清理对方。
- [ ] Stop/取消/Job cancel 在 Windows 和 Linux 都杀整棵进程树；先 TERM 后有界 KILL。
- [ ] `kill_on_drop` 不承担孙进程清理职责。
- [ ] 低优先级输出溢出显式上报；不能静默丢构建错误。
- [ ] stdin 行长度上限在读取阶段生效；畸形请求有明确协议处理。
- [ ] actor 线程/任务 panic 后结果可观察，不会让后续请求永久悬挂。

### 调试语义
- [ ] `-data-disassemble` 的 mode 与 parser/测试 fixture 一致（mode 1 扁平 vs mode 0 嵌套）。
- [ ] J-Link 用 `monitor reset` + `monitor halt`；probe-rs 不走会停 `PC=0` 的 reset-halt 序列。
- [ ] 启动、`reset()`、`to_main()`、Halt 在两种后端语义一致。
- [ ] `run_to_main=false` 或初始 attach halt 不被插件 startup-stop 标志吞掉。
- [ ] 暂停状态下 Server 崩溃仍能通过轮询/事件被 UI 感知。
- [ ] Watch/Memory/Disassembly 在 running 时拒绝；range/数量上限有效。
- [ ] 条件/日志/禁用断点在运行中增删、暂停时增删、重开后同步一致。
- [ ] 断点同步失败/超时不会留下永久 pending 或错误编号。

### 串口
- [ ] 正常 close、读错误、写错误、插件重载、Agent 退出都移除会话并停止两端线程。
- [ ] `serial.closed` 后插件不保留僵尸 `serial_session`；能够立即重连。
- [ ] `serial.open()` 卡住时有插件/Agent 超时且 `serial_connecting` 可复位。
- [ ] 环形缓冲有界、溢出显式；拉取吞吐满足目标波特率和隐藏视图场景。
- [ ] TX 队列有序、有界/可观测，间隔/静默等待不会饿死。
- [ ] UTF-8 跨 chunk、时间戳、ANSI、清屏/重绘等回归。

### 目标包与脚手架
- [ ] `target.json` schema 校验；缺字段/非法 variant 被拒绝或有告警，不出现在可选列表。
- [ ] 跨包重复 id/同名 variant 有确定规则和告警；`resolve_probe_rs_chip_yaml` 同时匹配 `probeRsChip` 与 `name`。
- [ ] 多对一 J-Link device 映射不盲选第一个；歧义时提示或要求用户选具体目标。
- [ ] 目标选择会更新所有内存字段；不会残留上一个目标的布局。
- [ ] 生成的 probe-rs flash target 传 `--chip-description-path`（外部包）；两种后端生成策略一致。
- [ ] 新工程 `.openidea/settings.toml` 让原生 CMake preset 可工作；没有生成调试脚本。
- [ ] 脚手架失败/权限拒绝/文件冲突有清晰提示；不覆盖已有文件。

### 插件/UI 状态
- [ ] 主工具栏和页内按钮状态机与 Agent 真实状态一致；运行中不会发非法 step/continue。
- [ ] 配置保存不覆盖插件管理的断点/条件/日志/watch。
- [ ] 配置加载前点击的 build/debug/serial 请求不会丢失或被后来的点击吞掉。
- [ ] 工具链检测异步化、有时间限制；不阻塞其它工作台操作。
- [ ] 长会话/多项目切换不会无限累积 Agent 进程和会话。
- [ ] 页面隐藏/最小化时宿主仍拉取必要控制/串口数据。
- [ ] 中英文文案和 README 功能描述一致。

## 2026-12-26 基线审查快照

基线：`feat/p0-productization`，HEAD `6cf43e6`。以下是当时发现、尚未修复的项（后续修复后请以 `docs/VERIFICATION.md` 和新审查为准，不要直接当现状）：

### P0 / 发布阻断
- 外置目标包未作为发布资产打包/说明；`release-out/SHA256SUMS.txt` 只有 3 项；安装 README 没让用户安装目标包；版本仍为 0.1.0，与计划 0.2 及 verify 硬编码 0.1.0 不一致。
- `agent/src/debug.rs:697` 反汇编用 `-- 0`，但 `map_disassembly`（1432-1453）只解析扁平 `asm_insns`；真实 MI 嵌套结构会导致空显示，测试 fixture 与命令模式不匹配。
- `agent/src/debug.rs:267-275` 对 probe-rs 返回 `monitor reset halt`，被 `to_main()`/`reset()` 使用，与 536-540 行注释和规格冲突。
- `plugin/src/lib.rs:1582-1611` 与 `workbench.html:2159-2175` 的 J-Link→probe-rs 映射取第一个匹配；HC32F460xE 会选到 JETA 而非 KETA；测试只覆盖单目标。
- `plugin/src/scaffold.rs:120-128` 生成的 probe-rs flash target 缺少外部 YAML `--chip-description-path`；J-Link 无对应 target。

### P1 / 稳定性
- `agent/src/serial.rs` 读/写错误后会话不从 `sessions` 移除，写线程/读线程可能残留；插件收到 `serial.closed` 不回发 close。
- GDB stdout 关闭后 server 未主动清理；调试 stop 只杀直接子进程；插件 sessions 只增不删；暂停态异常事件可能不轮询。
- `agent/src/jobs.rs:39-49` 低优先级输出 `try_send` 静默丢行，无溢出提示。
- `agent/src/jobs.rs:93-101` Linux 取消只 `kill -TERM` 直接 pid，不杀进程树、无 SIGKILL 升级。
- `plugin/src/lib.rs:1808` `debug_startup_stop` 无条件置位且 halted/stopped 不清除；`run_to_main=false` 时初始 stop 可能被吞。
- `plugin/src/lib.rs:1225` `toolchain.detect` 同步启动一次性 Agent，无超时、阻塞工作台；J-Link 版本未真正检测。
- 串口 6 秒超时仅在前端，插件 `serial_connecting` 可能卡住；再次点击被静默忽略。
- `agent/src/flash.rs:172-174` probe-rs 把 reset 和 run 合并成 `--reset`，与配置语义不一致。

### P2 / 架构、通用性、文档
- 目标包 schema 无校验；部分 variant 缺内存字段仍可选，UI 可能保留旧布局；`resolve_probe_rs_chip_yaml` 不按 `probeRsChip` 匹配；单 Flash/RAM 模型限制多区域家族。
- 后端差异集中在 `if backend ==` 分支，缺 Backend 描述层，扩展到 OpenOCD/ST-Link 成本高。
- `agent/src/ws.rs` + 插件 WS 代码/依赖是死路径；`update-local.ps1:122` 仍提示保留不存在的 events/net 权限。（已修复，见 U59）
- `agent/src/debug.rs` 曾含本机私有工具路径；`update-local.ps1:15` 曾默认本机 IDE 安装路径。（已修复，见 U59；`update-local.ps1` 改为读取 `OPENIDEA_EXE` 参数/环境变量）
- `cargo check` 警告：`device.rs:720 parse_chip_yaml` 未使用、`lib.rs:322 EmbeddedPlugin.toolchain` 未使用、根 `thiserror` 未使用。
- 根 `README.md`/`README.zh-CN.md` 严重过期：仍写 Watch/Memory 不支持、旧协议表、14/26 测试数量、旧目录结构；`VERIFICATION.md` 顶部状态表和实施状态矛盾；`SPECIFICATION.md`/`IMPLEMENTATION_PLAN.md` 仍是 0.1-draft；`PRODUCTIZATION_PLAN.md:250` 仍写内置 HC32F460 YAML。
- `verify.ps1` 文档检查只覆盖到 U42，未校验版本/包内容/目标包资产一致。
