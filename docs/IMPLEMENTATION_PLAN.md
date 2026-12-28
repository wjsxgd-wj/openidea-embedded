# OpenIDEA Embedded 方案实施计划

状态：历史实施计划（0.2.0 已落库；当前状态以 `docs/VERIFICATION.md` 与 `docs/REVIEW_REMEDIATION_PLAN.md` 为准；0.2.4 本地增量见 `docs/PRODUCTIZATION_PLAN.md` 的 P2/P3 当前状态，未实现项已在 `docs/SPECIFICATION.md` 3.2/3.3 标注“暂不实现”）
配套规格：`docs/SPECIFICATION.md`
正式落盘位置：`docs/IMPLEMENTATION_PLAN.md`

## 1. 实施原则

1. 先稳定性、隔离性与可观测性，再补便利功能和工具广度。
2. 所有改动围绕“新工程零调试配置 + J-Link/probe-rs 双调试 + 串口/调试/构建互不干扰”。
3. 每个阶段必须有自动化验证或明确的硬件验证记录；未通过不得进入“已完成”。
4. 不引入 `ide.commands`，不把原生运行配置作为依赖；不是 V2 范围的功能不顺手扩堆。
5. 兼容现有测试工程（SmartX、RTxx）和已有用户配置；移除的是对工程调试文件的依赖，不是已有能力。

## 2. 阶段总览

| 阶段 | 目标 | 主要交付 | 出口门禁 |
|---|---|---|---|
| M0 | 建立基线与门禁 | 清单落库、日志/指标、压测脚本骨架 | 现有 verify.ps1 通过；基线日志可采集 |
| M1 | Agent 并发与传输隔离 | 非阻塞 dispatcher、Serial/Debug/Job actor、串口环形缓冲拉取、输出优先级 | A01–A03/A05/T09–T10 自动通过；手动并发正常 |
| M2 | 双调试后端稳定化 | 公共 GDB/MI 异步状态机、J-Link/probe-rs 后端修复、无工程调试文件依赖 | D01–D08/R04/R09；T01/T02 各 50 次通过 |
| M3 | 串口稳定与体验 | 拉取缓冲接入 UI、TX 发送队列/间隔、时间戳、渲染隔离 | S01–S12；T03–T05 通过 |
| M4 | 新工程引导与生成 | 引导页、已有 ELF、最小 Cortex-M 工程、target 数据、`project.write` | N01–N05；T11/T12 通过 |
| M5 | 回归与整体压测 | 全清单回归、T06–T08、T11/T12、文档/权限/签名/哈希 | T01–T12、B01–B03、C01–C03 通过 |
| M6 | P1 体验增强（可选，单独提审） | SVD 外设寄存器、反汇编/内存、条件断点、Eclipse/CMSIS-Pack、自定义烧录 | 对应新增验收项通过 |

顺序说明：M1 先于 M2/M3，因为串口 stdout 背压和 Agent 串行 await 会同时污染调试与串口的结果；
否则无法判断 Halt 失败是 GDB 问题还是 Agent 被阻塞。

---

## 3. M0 基线、清单与观测能力

### 任务

1. 把 `VERIFICATION.md` 清单复制进仓库 `docs/VERIFICATION.md`，并创建 `docs/STRESS.md` 模板
   （记录环境、版本、板卡、后端、COM、通过/失败、日志路径）。
2. 增加结构化日志与计数（写 stderr/Agent 日志文件均可，禁止污染 stdout JSON-RPC 协议）：
   - 请求 id/方法/耗时/排队耗时；
   - 串口 RX 字节数、缓冲水位、溢出次数、TX 请求耗时；
   - 调试后端、会话 id、状态转换、中断尝试次数、从 Halt 请求到 `*stopped` 的耗时、
     GDB/MI 最近 N 行环形记录；
   - 进程清理结果（PIDs、退出码）。
3. 建立压测脚本骨架：
   - `scripts/stress_agent.py`（或 Rust 工具）：通过 stdin/stdout JSON-RPC 直接驱动 Agent；
   - 读取测试工程路径/后端/芯片/COM 参数（CLI 或本地未提交配置），不写死项目值；
   - 支持模式：`debug-cycle`、`serial-flood`、`serial-tx-gap`、`concurrency`、`soak`；
   - 输出 JSON/文本报告，失败时保存最后 200 行 Agent 日志与 GDB/MI 日志。
4. 为现有 verify.ps1 增加新测试的占位/分组，确保默认快速门禁不依赖硬件。

### 改动文件（预估）

- `docs/VERIFICATION.md`、`docs/STRESS.md`（从 Plan 草稿复制）
- `agent/src/main.rs` 及新日志模块
- `scripts/stress_agent.py`、`scripts/verify.ps1`、`scripts/verify.bat`

### 出口

- 自动测试（该阶段基线为 52 个 Agent 测试、55 个插件测试；0.2.4 当前为 65 个 Agent 测试、68 个插件测试，见 README 第 7 节）、wasm build、`openidea-plugin check` 等全通过。
- 可以在真板/真串口上运行一次基线脚本并产出报告（即使失败，也要有可读的失败证据）。

---

## 4. M1 Agent 并发与传输隔离

### 4.1 请求调度重构

现状：`agent/src/main.rs` 主循环逐个 `await dispatch(...)`；`debug.start/stop`、`probe.list`、
`toolchain.detect` 会阻塞后续串口/Halt/心跳请求。

目标：

- stdin reader 只负责解析与路由；请求按子系统分发到独立 actor/task，响应经统一输出队列带请求 id 返回。
- 同子系统顺序执行，跨子系统并行；长耗时操作（进程启动、网络/端口等待、探针枚举）不得阻塞 reader。
- 每个请求有超时与取消语义；Agent 退出时有序停止 actor 并清理。

子系统划分：

- **Serial actor**：每会话独立读写状态；open/close/write/read/overflow。
- **Debug actor**：独占 DebugManager；start/stop/continue/halt/step/break/query 按会话顺序执行。
- **Job actor/tasks**：任务启动/取消/输出；已有 jobs.rs 的进程树清理保留并接入隔离。
- **Detect tasks**：toolchain/probe/file inspect 放 spawn_blocking/异步任务。
- 输出 writer：响应优先级高于批量事件；事件有界队列 + 溢出标记，不能无界增长。

### 4.2 串口拉取协议与缓冲

- Agent 串口 reader 线程只写每会话环形缓冲（建议容量 1–2 MiB，可配置）：
  每个块 `{seq, rxTimestampMs, text}`；UTF-8 跨包解码逻辑保留。
- stdout 不再推送 `serial.data`；新增 `serial.read`：
  `{ sessionId, afterSeq?, maxChunks?, maxBytes? } -> { chunks, nextSeq, overflow, closed, closedReason? }`。
- 插件按序号拉取并确认消费；重载/重连后能从当前缓冲继续。
- 缓冲溢出保留最新数据并置 `overflow=true` + 丢字节数；UI 明确显示提示，不静默。
- 写串口使用每会话 TX 队列，按请求顺序写；连续快捷命令支持队列内间隔。

### 4.3 插件宿主 drain

- 增加/保留不依赖页面 rAF 的宿主侧 Agent stdout drain（host timer/事件兜底）；
  页面可见时仍可用高频 tick 获取低延迟。
- 页面隐藏/最小化时宿主继续读取控制输出到插件内存；页面恢复即时刷新。
- 避免之前 WebSocket relay 导致事件停发的问题：不重新启用 WS relay；以 stdout 控制通道为准。

### 4.4 锁与清理隔离

- 串口每会话锁，不在持锁期间做 UI/输出等无关操作；close 异步完成，不 join 阻塞请求循环。
- 调试会话 generation/id 校验；旧会话事件丢弃；stop 只清理自己的 GDB + GDB Server 进程树。
- 任务取消只清理任务进程树；不与串口/调试共享进程表。
- 保留 Windows 注册表 PATH 合并逻辑。

### 4.5 自动化测试

- 新增 Agent 集成测试：直接启动 Agent 子进程，通过 JSON-RPC 并发发送：
  - 一个慢请求（如模拟 `debug.start` 等待 2 s）期间发 `system.ping`、`serial.write`，断言响应时序；
  - 大量 `serial.read` 拉取而页面不拉取/停止拉取，断言内存不无界增长、控制请求正常；
  - 1000 个交错请求的 id 对应正确、无串号；
  - 取消/停止/EOF 清理进程树；
  - 串口环形缓冲 seq/溢出/UTF-8 分片单测。
- 更新 `scripts/verify.ps1` 纳入自动部分。

### 出口门禁

- A01–A03、A05 自动测试与 T09/T10 自动部分通过（先不要求所有硬件场景）。
- 手动验证：debug 启动中同时发送串口数据不卡串口；串口刷屏不延迟 Halt。
- 现有功能无回归。

---

## 5. M2 双调试后端稳定化

### 5.1 公共 GDB/MI 引擎

- 后端抽象：`DebugBackend`（启动 server、参数、reset/halt/load 命令、清理、日志前缀）；
  `JLinkBackend` 与 `ProbeRsBackend` 仅实现差异部分。
- GDB 启动后、运行前设置 `-gdb-set mi-async on`（旧版回退 `-gdb-set target-async on`）；
  可加 `-list-target-features` 日志确认 async。
- Halt 流程：
  1. 记录当前会话与状态；若未 running，直接返回当前状态/忽略。
  2. 发送 `-exec-interrupt`（必要时带 `--all`），开始计时并等待 `*stopped`。
  3. 若短超时未停，向 GDB stdin 发送 Ctrl-C（0x03），继续等待 `*stopped`。
  4. 超时后记录 GDB/MI 交互尾部与耗时，报明确错误；不得伪报 halted。
  5. 重试有上限；后端差异（如 J-Link monitor 命令）在 Backend 中声明。
- 所有命令/事件带会话 id/token；解析器忽略通知但不丢异步记录；日志环形缓冲。
- Continue/Step/Reset 在非正确状态下拒绝并返回清晰错误；Stop 幂等。
- 修正 `reset()` 等乐观 `debug.state halted`：以真实事件为准。

### 5.2 J-Link 后端

- 保留 `monitor reset` + `monitor halt` 分开发送；禁止 `monitor reset halt`。
- `-nogui`、端口 0 自动分配；GDB Server 就绪等待/失败日志保留并改结构化。
- `load`/reset/run-to-main 路径保留；验证启动两次稳定停在 main。
- 启动新会话前停止旧会话，避免端口/探针占用。

### 5.3 probe-rs 后端

- Agent 直接使用 `probe-rs gdb`（`--non-interactive`、`--reset-halt` 等），不调用工程脚本。
- 不发送 J-Link 的 monitor 命令；芯片 target 来自配置/probe-rs 内置 target/可选 target YAML。
- 验证中断路径：先直接用 Agent/GDB MI 验证 probe-rs gdb stub 是否响应 `-exec-interrupt`/Ctrl-C；
  记录 probe-rs 版本。
- 若验证发现 probe-rs GDB stub 本身不能可靠中断：作为决策门，评估改用 probe-rs DAP 传输或
  其它通用适配方案；不得以无限重试掩盖，也不得宣称已修复。

### 5.4 去除工程调试文件依赖

- 检测逻辑中 `mcu-tools.toml`、`.openidea/run.toml`、`.vscode/launch.json`、`chips/*/probe-rs/*.yaml`
  仅保留为可选提示；缺失时流程必须仍完整可用。
- 文档与测试中明确：不调用 `tools/openidea/probe_rs_dap.py`、`not_a_host_program.py`、`mcu_tools`。
- 测试工程微验证：临时复制/删除调试文件或使用仅含构建文件的最小工程跑两个后端。

### 5.5 测试

- 自动：GDB/MI 解析/状态机单测；用假的 GDB/MI server 脚本模拟：
  async continue、`-exec-interrupt`、Ctrl-C 回退、`*stopped` 乱序/丢失、超时、GDB 退出；
  后台停止/会话竞争、token 丢弃。
- 自动：后端命令构造单测（J-Link 与 probe-rs 参数、reset 命令、端口选择）。
- 硬件压测：T01/T02 各 50 次循环；记录 Halt 延迟、失败日志；T06 会话切换/重载。

### 出口门禁

- D01–D08、R04、R09 通过。
- J-Link 与 probe-rs 各 50 次循环无失败；无残留 `gdb`/`JLinkGDBServer`/`probe-rs` 进程与端口。
- probe-rs “停不下来”有明确结论与证据；若受上游限制，记录并可切换到已定备选方案。

---

## 6. M3 串口稳定与体验

### 6.1 插件/页面接入拉取协议

- 用 `serial.read` 替换大块 `serial.data` 推送；保留消息 upsert/时间戳显示。
- 页面 rAF 仅负责合帧渲染和调用拉取；页面不可见/隐藏由宿主兜底，恢复立即刷新。
- 页面内存/日志行有上限；渲染批处理（例如每帧/每 50 ms 合并），只渲染当前可见面板。
- 页面切换到 Debug/Output 时串口接收不丢；切回时从缓冲补齐。
- 串口时间戳使用 Agent 接收时间，而非 UI 拉取时间。

### 6.2 发送队列与设备节流

- 快捷命令/多行 TX 进入 TX 队列；多条命令按配置的“命令间发送间隔”依次发送。
- 默认间隔先以 30–50 ms 作为候选，必须经真板 T04 实测后确定；提供 0/10/20/50/100 ms 等可配置。
- 多行 TX 按行/整段语义处理，结束符 CRLF/LF/NONE 与界面一致。
- 重复点击不并发写串口；失败/断开时队列清空并提示。
- 记录原始 TX/RX 诊断选项（可开关）以定位设备侧损坏。

### 6.3 物理影响与重连

- 调试 Halt/Reset 不关闭/重开串口；文档写明 Halt 停止固件输出属正常。
- Probe/调试 Reset 不应主动断开用户串口；对 MCU USB-CDC 造成的端口消失，V1 至少识别并明确提示，
  V1.1 提供可选自动重连。
- 端口热插拔/刷新列表；断开重连 20 次稳定。

### 6.4 测试

- 自动：环形缓冲吞吐/溢出/seq/时间戳单测；TX 队列顺序/间隔/结束符单测；
  模拟串口或伪终端（平台允许时）做无硬件压力测试。
- 硬件：T03 30–60 分钟高吞吐+视图隐藏恢复；T04 各间隔 100 次，记录设备错误率；
  T05 串口+调试并发；T06 重载/重连；UI 检查 ANSI/多行/暂停/过滤/保存。
- 文档：`docs/STRESS.md` 记录测试矩阵与结果。

### 出口门禁

- S01–S12 通过；串口日志与设备回显无损坏（在选定默认间隔下）；无 Agent stdout 背压/无界内存。
- 调试 Halt 与串口刷屏并发时控制延迟满足 NFR 目标。

---

## 7. M4 新工程引导与最小工程生成

### 7.1 引导状态机

- 检测输入：是否有 CMake/预设/ELF/源码/构建产物。
- 状态：
  - 有可检测工程 → 正常主界面；
  - 无构建/无 ELF → 引导页（已有 ELF / 生成最小工程 / 导入已有工程）；
  - 检测到部分信息 → 展示缺失项与手工入口。
- 引导页不显示不可用的运行状态；所有按钮可返回/取消。

### 7.2 已有 ELF 模式

- 选择/拖入 ELF，自动推断 Cortex-M 核心（如可读 ELF attributes）与可选 target；
- 设备/chip/后端由用户确认，保存于插件配置；
- 直接走 Agent 调试后端；不要求 CMake/tools/.openidea；
- Flash 可选：若用户只调试不烧录，允许仅调试。

### 7.3 最小 Cortex-M 工程生成

- 插件新增可选能力 `project.write` 及原因说明；生成前在 UI 预览文件树与内容概要。
- 生成器输出（标准构建文件，无调试脚本）：
  - `CMakeLists.txt`：C11、启动文件、链接脚本、生成 `.elf/.bin/.hex`（objcopy 可选）。
  - `CMakePresets.json`：默认 Debug preset，输出到 `build/<preset>`；可选 Release。
  - 工具链文件：使用检测到的 arm-none-eabi-gcc 前缀/路径（可由 cache 变量覆盖）。
  - `cmake/startup.c`（或 `.s`）：最小的 Cortex-M 向量表/Reset_Handler/默认中断弱符号。
  - `linker.ld`：根据用户/target 提供的 Flash/RAM 起止地址生成，含 `.isr_vector/.text/.data/.bss`。
  - `src/main.c`：最小入口与空循环（可加心跳变量便于调试观察，不依赖具体外设）。
  - `README.md`/`.gitignore`（可选）。
- 目标数据源优先级：
  1. probe-rs 内置 target 名称与内存布局（由 Agent 暴露查询命令或读取其已知数据）；
  2. 用户手填 Flash/RAM（start/size）与核心类型（Cortex-M0/M3/M4/M7 等）；
  3. J-Link device 名称仅作 J-Link 烧录/调试使用，不假设内存布局。
- 生成策略：只写空目录或确认不存在目标文件；不覆盖已有非空文件；失败时清理已写文件或给出清单。
- 权限被拒时展示“手工创建文件”步骤和模板片段，不阻塞已有工程功能。

### 7.4 导入已有工程（V1 范围）

- V1 至少识别 CMakePresets/CMakeLists 工程并复用其构建；不强行生成新文件。
- P1 再做 CMake/Makefile/Eclipse 导入；V2 Keil/IAR。
- 不把厂商 SDK 源码复制进模板；通过 include/source 路径接入。

### 7.5 测试

- 自动：空目录/仅源码/已有 CMake 的状态机；模板生成快照；覆盖保护；sanitize；
  Agent 检测 target 内存布局查询；`verify.ps1` 可执行生成模板的编译冒烟（若构建机有 ARM GCC，
  可选/条件执行；否则至少生成文件与 CMake configure 语法检查）。
- 手动+硬件：T11 空目录全流程（生成→构建→Flash→J-Link Debug→probe-rs Debug→串口）；
  T12 仅 ELF 调试；N01–N05。
- 验证生成工程中不存在任何调试脚本/适配器文件。

### 出口门禁

- N01–N05、T11/T12 通过；最小工程在两个后端均可停 main/断点/Continue/Halt/Stop。
- 拒绝 `project.write` 时有可用手工路径；无硬编码厂商值。

---

## 8. M5 回归、整体压测与发布

### 任务

1. 执行全部自动门禁：`pwsh -File scripts/verify.ps1`（Agent/插件单测、wasm、manifest/包文件、
   workbench JS 语法/ID、JSON-RPC smoke、SHA256SUMS、`openidea-plugin check`）。
2. 运行硬件压测矩阵 T01–T12；记录到 `docs/STRESS.md`（日期、机器、系统、工具版本、
   后端、板卡、COM、通过/失败、失败日志路径）。
3. 完整回归清单 D/S/R/C/A/N/B 各项；对“已改待复验”项逐条勾掉或记为未通过。
4. 文档：更新 README/权限说明（新增 `project.write` 仅生成时请求）、`docs/SPECIFICATION.md`、
   `docs/IMPLEMENTATION_PLAN.md`、`docs/VERIFICATION.md`、`docs/STRESS.md`。
5. 发布：版本号、签名、`release-out/` 产物与 SHA256，本地 `scripts/update-local.ps1` 更新验证；
   干净环境测试。

### 出口门禁

- T01–T12 全通过；任何未通过项在发布说明中显式列出“未完成/已知限制”，不得隐藏。
- 包签名、哈希、权限完整；用户可按文档重新授权。
- 干净环境从安装到调试/串口全流程可复现。

---

## 9. M6（P1，单独排期）

按 V1 使用反馈排优先级，建议顺序：

1. SVD 外设寄存器视图（依赖 target/SVD 数据源）。
2. 反汇编/内存视图、条件断点/日志断点。
3. 可选 CMSIS-Pack 导入（设备布局/SVD/J-Link device/组件）。
4. 导入现有 CMake/Makefile/Eclipse；通用自定义烧录命令。
5. USB-CDC 自动重连。

---

## 10. 文件级改动预估

| 文件/目录 | 改动 |
|---|---|
| `agent/src/main.rs` | 非阻塞 dispatcher、actor/task 路由、输出优先级、日志指标 |
| `agent/src/serial.rs` | 环形缓冲/seq/时间戳/溢出、TX 队列与间隔、异步关闭 |
| `agent/src/debug.rs` | 拆公共 GDB/MI 与 JLink/ProbeRs 后端；mi-async、异步 Halt、状态机、日志 |
| `agent/src/jobs.rs` | 接入隔离；输出/进程树清理保持并测试 |
| `agent/src/inspect.rs` / 新检测模块 | 通用检测、目标内存布局查询、可选提示降级 |
| `agent/src/ws.rs` | 保持禁用/可移除，避免回归到不可靠 relay |
| `plugin/src/lib.rs` | 串口 pull/read、宿主 drain、引导/生成命令、加载队列、映射清理 |
| `plugin/src/config.rs` | 新配置项（发送间隔、调试目标等）、sanitize/检测测试 |
| `plugin/src/scaffold.rs`（新） | 最小工程模板生成、覆盖保护、`project.write` 调用 |
| `plugin/templates/`（新） | CMake/启动/链接/main 模板 |
| `plugin/plugin.toml` | 可选 `project.write`、原因；不增加 `ide.commands` |
| `plugin/web/workbench.html` | 引导页、串口拉取/合帧渲染、Debug UI 稳定、加载首击 |
| `scripts/stress_agent.py`（新） | JSON-RPC 压测驱动与报告 |
| `scripts/verify.ps1` / `verify.bat` | 纳入新测试与检查 |
| `docs/SPECIFICATION.md` 等 | 正式文档 |

具体文件名以实施时仓库结构为准，但职责边界不变。

---

## 11. 风险、回滚与决策门

| 风险 | 应对 | 决策门 |
|---|---|---|
| probe-rs GDB stub Halt 不可靠 | 先独立验证；必要时评估 DAP 传输方案；不以重试伪装 | M2 硬件 50 次循环 |
| J-Link 全速中断仍失败 | 对比直接 GDB 命令、mi-async、Ctrl-C、JLink 版本；保留 MI 日志 | M2 D01 |
| 串口设备侧仍损坏 | 压测确定发送间隔；记录设备侧错误率；区分插件与固件/USB 问题 | M3 T04 |
| 最小工程目标数据不足 | probe-rs target/手填内存布局；未覆盖芯片给手工引导；P1 接 CMSIS-Pack | M4 N03 |
| 生成工程覆盖用户文件 | 预览 + 仅空目录/不覆盖 + 失败清理 | M4 N04 |
| 新增权限引起安装/授权问题 | 仅生成时请求 `project.write`；拒绝可降级；不新增 `ide.commands` | M4 N05 |
| Agent 重构回归 | 每阶段先自动测后硬件；保留回滚提交点；版本门禁 | 各阶段出口 |

---

## 12. 完成定义（Definition of Done）

- 规格、实施计划、验证清单、压测报告均在 `docs/` 且内容与实现一致。
- `scripts/verify.ps1` 全部通过；新增自动化测试覆盖并发隔离、串口缓冲、GDB/MI 状态机、生成器。
- 硬件 T01–T12 全通过并有可重复记录；失败项已修复或有明确未完成声明。
- 空白工程端到端：生成/已有 ELF 两种路径均无需工程调试文件，两后端可用。
- 串口与调试并发流畅，无阻塞/无界内存/僵尸进程。
- 发布产物签名、哈希、README 权限说明、干净环境验证完成。
- 没有 `ide.commands` 依赖，没有硬编码项目名/芯片名。


## 13. P0 产品化收尾记录（2026-12-25）

- 在 `feat/p0-productization` 分支完成 WP2/WP3/WP4 剩余代码：Agent 原生 J-Link/probe-rs 烧录、设备/目标 YAML 数据、Watch/内存/反汇编、条件/日志/禁用断点、Run to Cursor、Build before Debug、compile_commands 检测、多产物列表。
- 所有自动测试与 `scripts/verify.ps1` 已通过；真实探针/板卡/串口验收项保留在 `docs/VERIFICATION.md`，由用户执行。
- 详细迭代项见 `docs/PRODUCTIZATION_PLAN.md` 与 `docs/VERIFICATION.md` 的 U32–U41。
