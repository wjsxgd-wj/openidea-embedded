# OpenIDEA Embedded 插件与 Agent 规格说明书

状态：0.2.3 实现基线（自动门禁通过；硬件/真串口验收由用户执行）
版本：0.2.3
目标仓库：`openidea-embedded`（<https://github.com/wjsxgd-wj/openidea-embedded>）
正式落盘位置：`docs/SPECIFICATION.md`

## 1. 背景与目标

`wjsxgd.embedded` 是面向 OpenIDEA 的通用嵌入式开发插件，配套原生 Agent
`openidea-embedded-agent`。插件提供嵌入式项目检测、构建/烧录、J-Link 与 probe-rs
调试、ANSI 串口终端和按工程配置；Agent 承担沙箱插件无法直接完成的进程、串口和设备访问。

核心目标：

1. **新工程零调试配置**：工程只需具备正常构建文件和可调试 ELF；调试适配器、GDB/MI 驱动、
   J-Link/probe-rs 启动逻辑全部内置在 Agent，不要求工程内存在调试脚本或原生运行配置。
2. **两个调试后端都可用**：J-Link（JLinkGDBServerCL）和 probe-rs（`probe-rs gdb`）
   共用一套 GDB/MI 引擎，差异只在后端启动器及少量 reset/halt/load 命令。
3. **调试、串口、构建互不干扰**：Agent 内子系统隔离，UI 渲染与数据接收解耦；高吞吐串口、
   构建输出或调试控制台不能阻塞 Halt、断点、串口收发或其它子系统。
4. **空白工程可起步**：插件能引导用户使用已有 ELF 或生成最小可构建/可调试的 Cortex-M
   工程，并复用当前工程与全新工程相同的自动检测与调试链路。
5. **可验证的可靠性**：以自动化测试和硬件压测矩阵作为交付门禁，不以单次演示作为通过标准。

## 2. 术语

- **插件**：OpenIDEA WASM 插件 `wjsxgd.embedded`，包含单页 WebView `embedded.workbench` 与命令。
- **Agent**：伴随进程 `openidea-embedded-agent`，JSON-RPC over stdio。
- **后端**：调试后端，`jlink` 或 `probe-rs`。
- **原生运行配置**：OpenIDEA `.openidea/run.toml` 中的 run configuration。
- **工程内调试文件**：如 `tools/openidea/probe_rs_dap.py`、`tools/openidea/languages/baremetal.toml`、
  `not_a_host_program.py`、`mcu_tools` 等仅为调试而存在的工程内容。
- **靶标数据**：芯片/设备的核心类型、Flash/RAM 布局、SVD、J-Link 器件名、probe-rs target 名等。

## 3. 范围与优先级

### 3.1 V1（必须完成 / P0）

- Agent 通信与并发隔离重构；串口拉取式有界缓冲；控制响应优先。
- J-Link 与 probe-rs 双 GDB/MI 调试后端稳定化（含全速 Continue 后 Halt）。
- 串口收发、ANSI、时间戳、快捷命令、发送节流、按工程配置。
- 4 个主工具栏按钮（Build / Clean / Flash / Debug）继续由插件提供，不依赖原生运行配置。
- 项目/预设/ELF/工具/调试目标自动检测；工程内调试文件全部可选。
- 新工程引导：已有 ELF、最小 Cortex-M CMake 工程生成、SDK/已有工程导入入口。
- 可选 `project.write` 权限，仅用于用户确认后的脚手架生成。
- 自动化验证门禁 `scripts/verify.ps1` 与 Agent 压测脚本。
- J-Link / probe-rs 硬件循环压测、串口压测、并发压测、空白工程端到端验证。
- 外置目标包（`targets/<id>/target.json` + 可选 probe-rs YAML，schema 1/2；schema 2 支持多 Flash/RAM 区域）与 Agent 原生 J-Link/probe-rs 烧录；新增 MCU 家族无需重编译。
- Watch、内存查看、只读反汇编、条件/日志/禁用断点、Run to Cursor、复位到 main、Build-before-Debug、clickable GCC/Clang 诊断与多产物选择。

### 3.2 V1.1（随后 / P1）

- SVD 外设寄存器视图。
- 导入已有 CMake/Makefile/Eclipse 工程。
- 可选 CMSIS-Pack 导入（用于 SVD、内存布局、J-Link device、组件）。
- 通用自定义 shell 烧录命令。
- USB-CDC 复位断连识别与可选自动重连。

### 3.3 V2（按需 / P2）

- Keil MDK / IAR 工程导入。
- 在线/本地工程模板库。
- Live Watch（非暂停刷新变量）。
- ELF 查看器、Map 视图、Callgraph、Cppcheck、CMSIS 配置向导。
- OpenOCD / ST-Link / PyOCD 等烧录/调试后端。
- 多工程 workspace、MCP 工具。
- 其它架构（8051/STM8/RISC-V/MIPS）与其它工具链（ARMCC/ARMClang 等）。

EIDE 功能对照详见 `docs/VERIFICATION.md` 的“对标 VS Code EIDE”章节。

### 3.4 明确不做

- 不把 4 个按钮映射到原生运行配置，不新增 `ide.commands`，不以 `.openidea/run.toml` 作为运行入口。
- 不要求或生成工程内调试脚本/适配器。
- 不生成完整板级 BSP（时钟、引脚、UART、看门狗等厂商外设初始化）；最小工程只保证可构建、
  可烧录、可调试的最小 Cortex-M 启动与主循环。
- 不把 EIDE 的全部工具一次性堆叠进来。

## 4. 用户工作流

### 4.1 已有工程（当前测试工程）

打开工程 → 插件自动检测预设、ELF、工具链、设备/芯片 → Config 可覆盖 → 点击 Build / Clean /
Flash / Debug → 调试选择 J-Link 或 probe-rs → 串口面板连接并按工程保存配置。

### 4.2 空白工程

打开空白文件夹 → 引导页：

1. **已有 ELF**：选择 ELF、设备/芯片、调试后端，直接调试。
2. **生成最小工程**：选择目标设备、Flash/RAM（自动或手填）、调试后端、工具链 → 预览文件 →
   确认生成 → 自动检测 → Build / Debug 可用。
3. **导入已有 SDK/工程**：指向现有 CMake 工程或 SDK 目录，复用现有构建。

### 4.3 新工程调试

工程中不出现任何调试适配脚本；Agent 内置 J-Link 与 probe-rs 后端。删除工程内所有
`tools/openidea` 调试文件、`.openidea`、`mcu-tools.toml`、`baremetal.toml` 后仍可调试。

## 5. 功能规格

### 5.1 检测与配置

- 自动检测：CMake 预设/活动预设、构建目录与 ELF、ARM 与 RISC-V GCC/GDB（常见 `riscv-none-elf`、`riscv-none-embed`、`riscv64/32-unknown-elf`、`riscv32/64-esp-elf` 前缀）、CMake/Ninja、JLinkGDBServer、
  probe-rs、CMake 目标、调试芯片/设备、串口默认值。ARM GDB 缺失且当前 GDB 仍为空/默认值时自动采用检测到的 RISC-V GDB；显式路径不被覆盖。
- 检测结果只读；工程提示文件可作 fallback，但不得成为运行必需依赖。
- 所有尺寸/路径/设备名通过每工程配置保存（sanitize 后），支持“恢复默认/清除”。
- 不内置 SmartX/RTxx 的工程路径和专用配置；通用公开 MCU 目标数据外置为可单独加入的目标包（如 HC32F460、CIU32L0），Agent 不打包厂商 YAML，用户仍可覆盖全部字段。
- 冲突或缺失时在 UI 明确提示并允许手工覆盖。
- RISC-V 边界：无 CMakePresets/RISC-V 工程在 Config 手工配置 Configure/Build/Rebuild/Clean（可引用 `{build_dir}`/`{preset}`）和 ELF 规则；Preset 在未检测到时仍可手填并被 `{preset}` 引用；Target profile 支持选择检测到的目标或手动输入目标/芯片名（含 probe-rs 芯片名），持久化 `target_profile`；probe-rs YAML/外置目标包的 `riscv`/`rv32*`/`rv64*` core 类型映射为 `riscv`；脚手架、内置目标包、寄存器命名与 SP 快捷按钮仍以 Cortex-M 为主，RISC-V 硬件验收由用户执行。

### 5.2 主工具栏、构建、烧录

- 插件声明并默认放入主工具栏的命令：Build、Clean、Flash、Debug（图标 SVG）。
- Build/Clean/Flash 通过 Agent 任务执行，输出流式进入插件 Output，停止时杀整棵进程树。
- Flash 支持 J-Link/probe-rs 及工程自定义 flash 命令（按工程配置）；可由项目脚本或 Agent 执行。
- 4 个按钮不依赖原生运行配置，不需要 `ide.commands`。
- Halt/Reset/Stop 等调试命令在工作台内提供，可按需加入主工具栏。

### 5.3 调试后端（J-Link 与 probe-rs）

> 后端差异（GDB Server 启动参数、就绪检测、reset/halt 序列、预烧录、GDB `load` 策略、halt 回退命令）由 `DebugBackend` trait 的 J-Link/probe-rs 实现与工厂集中提供；原生烧录对应 `FlashBackend` trait。新增后端只增加实现与工厂分支。

#### 5.3.1 公共 GDB/MI 引擎

- 启动 `arm-none-eabi-gdb -i=mi -q <elf>`，在运行目标前启用异步模式
  （`-gdb-set mi-async on`；旧版回退 `target-async on`）。
- 统一状态机：`idle/starting/halted/running/stepping/stopping/exited/failed`；
  只有收到真实 `*stopped` 才进入 halted；事件必须带会话 id，过期事件丢弃。
- Continue：异步 `-exec-continue`。
- Halt：发送中断后等待 `*stopped`；短超时后回退向 GDB stdin 发送 Ctrl-C（0x03）；
  有上限重试与总超时；失败时输出最后 GDB/MI 交互日志，不得乐观更新 UI。
- 支持断点增删/列表、Step Over/Into/Out、Reset、Stop、调用栈、变量、寄存器、表达式/控制台。
- Debug 命令始终启动新会话；旧会话先停止；启动瞬态 `reason=stopped` 不误报错误；
  stop 事件打开对应源码位置。
- Stop 清理 GDB 与 GDB Server 的整个进程树，不触碰串口与构建任务。

#### 5.3.2 J-Link 后端

- 启动 `JLinkGDBServerCL(-select USB -device <device> -if <swd|jtag> -speed <kHz> -port <port> -nogui)`。
- 复位/暂停：`monitor reset` + `monitor halt`（分开执行；禁止 `monitor reset halt`）。
- 可选 `load` 后再 reset+halt；支持 run-to-main（临时断点 `main`）。
- 端口 0 自动选择可绑定的 loopback 端口，避免 Windows 保留端口冲突。

#### 5.3.3 probe-rs 后端

- Agent 直接启动 `probe-rs gdb`（`--chip`、协议/速率、`--reset-halt`、`--non-interactive` 等）。
- 不调用工程内 `probe_rs_dap.py`/`mcu_tools`；不发送 J-Link 的 `monitor reset halt`（J-Link 用分开的 `monitor reset` + `monitor halt`；probe-rs GDB stub 支持 `monitor reset halt`，用于会话中的 Reset/Main）。
- target 名来自 probe-rs 内置 target、外置目标包提供的 YAML 或用户提供的自定义 YAML；未知芯片需用户提供描述。
- 与 J-Link 共用公共 GDB/MI 引擎与全部状态机测试；后端中断能力单独验证。

#### 5.3.4 压测要求

- 每个后端各完成 50 次连续循环：启动→停 main/断点→Continue→Halt→Step→Stop。
- Halt 成功率 100%；控制目标 P95 <500 ms、最大 <1 s；无残留进程/端口。
- 支持 J-Link 与 probe-rs 后端切换不串会话。

### 5.4 串口

- 连接/断开、端口枚举、波特率/数据位/停止位/校验/流控（默认 115200 8N1）。
- 接收：Agent 每会话有界环形缓冲，数据块带序号和 Agent 侧接收时间；
  插件按序号拉取（`serial.read`），不再把大批数据推入 stdout。
- 缓冲容量有界（建议 1–2 MiB 可配置）；溢出显式记录并提示，不能静默丢弃。
- 插件宿主后台持续 drain 控制输出；页面 rAF 只负责可见渲染，不承担 Agent 通信正确性。
- 发送：快捷命令与多行 TX 进入有序队列，逐条按配置间隔发送；支持每条结束符 CRLF/LF/NONE；
  间隔默认值由真板压测确定，提供设置项。
- 显示：ANSI 颜色、UTF-8 跨包、CRLF 处理；时间戳/暂停/过滤/保存/镜像 Output；
  合帧渲染（只渲染可见面板），日志行数上限/虚拟化，刷屏不能阻塞调试按钮。
- 调试物理影响：Halt 时固件停止输出属正常；Continue 恢复；调试操作不得关闭/重开外部串口；
  MCU USB-CDC 复位断连需识别并提示/可选自动重连。
- 面板默认右侧约 50%，支持底部/页签；快捷命令列可折叠；无内部滚动条打架；Config 多列。

### 5.5 新工程引导与最小工程生成

- 空工程/无 ELF 时显示引导页，不展示不可用的构建/调试状态。
- 已有 ELF：可只选择 ELF + 设备/芯片 + 后端进入调试，无需 CMake/tools/.openidea。
- 最小工程生成（V1）：
  - 目标：标准 Cortex-M，CMake + Ninja + arm-none-eabi-gcc。
  - 输入：目录/名称、目标设备/芯片、Flash/RAM 布局（优先从 probe-rs 内置 target 获取，
    缺失则用户填写）、调试后端、工具链路径（自动检测）。
  - 输出：`CMakeLists.txt`、`CMakePresets.json`、工具链文件、最小启动代码、链接脚本、
    `src/main.c`（最小入口/循环），可包含 `.gitignore`。
  - 不生成任何工程内调试脚本；调试目标/后端保存在插件配置。
  - 生成前展示文件清单并确认；不覆盖已有文件；拒绝 `project.write` 时给出手工步骤。
  - 不声称生成板级外设初始化；真实板卡外设/SDK 通过导入已有工程完成。
- 目标数据来源：probe-rs 内置 target、外置目标包（`targets/<id>/target.json` + 可选 probe-rs YAML，含 core/Flash/RAM 区域/J-Link device/多对一 `jlink_defaults`；schema 1/2，schema 2 可声明多 Flash/RAM 区域）、手填 Flash/RAM；CMSIS-Pack 导入为 P1。
- 新工程默认由 Agent 原生执行 J-Link/probe-rs 烧录，不在工程内生成调试脚本或不完整的 CMake flash target；`.openidea/settings.toml` 仅用于启用生成的 Debug CMake preset。

### 5.6 UI、配置与权限

- 单 WebView `embedded.workbench`，不使用浮动工具窗口。
- 页面：Output、Debug、Config 及串口面板；串口默认右侧/底部/页签可选。
- 调试 UI：Start/Continue/Halt/Step Over/Into/Out/Reset/Stop、断点、调用栈、变量、寄存器、控制台。
- 权限集合：`project.read`、`storage`、`process:openidea-embedded-agent`；生成工程时可选
  `project.write`。不新增 `ide.commands`。
- 未授权/拒绝时明确提示与降级路径。
- 插件重载后首次点击：加载期间操作排队并在配置就绪后回放，不丢首击、不重复执行。

## 6. 非功能规格

### 6.1 隔离性

- Agent 读取 stdin 的主循环不得 `await` 长耗时操作；请求路由到 Serial/Debug/Job/Detect 独立
  actor/task，请求 id 保证响应匹配；同子系统有序，跨子系统并行。
- 串口数据不通过 stdout 推送；控制响应优先于批量事件；事件队列有界，满时显式溢出标记。
- 串口每会话独立锁；关闭不阻塞请求循环；调试会话独立 actor；不共享 GDB/串口状态。
- 进程清理仅针对自身进程树：停止调试只清 GDB/GDB Server；停止任务只清任务进程树。
- UI 侧串口/输出/调试数据解析与 DOM 渲染解耦；隐藏面板不渲染；刷屏不阻塞交互。

### 6.2 性能目标（基准测试环境）

- 串口回显往返典型 <150 ms。
- 调试 Halt：P95 <500 ms，最大 <1 s（真实板卡/常规 SWD 速率）。
- 长任务（debug.start/stop、probe.list）执行期间：`system.ping` <200 ms；
  `serial.write` 请求响应 <500 ms（不含设备执行时间）。
- 输出洪峰下控制响应 P95 <200 ms。
- 页面停止读取 Agent 输出 10 秒：Agent 内存有界、不崩溃；恢复后控制响应正常。

### 6.3 稳定性

- 1 小时混合操作浸泡：无内存/句柄持续增长、无僵尸进程、无端口占用泄漏。
- 串口高吞吐 30–60 分钟 + 视图隐藏/恢复：零死锁、零无提示断流。
- 插件重载/串口重连/取消任务/调试启动失败均有明确错误与清理。

### 6.4 安全与兼容

- 生成工程仅在用户确认后写文件；不覆盖已有文件；路径限制在项目根。
- 调试/串口子进程使用合并后的 Windows 注册表 PATH，跨平台清理使用进程树。
- 兼容当前 OpenIDEA（开发基线与发布版本）与插件 API `^1.24`。

## 7. Agent 架构

```
stdin reader (non-blocking dispatcher)
  ├─ Serial actor: per-session reader thread → bounded ring buffer (seq, ts)
  │                 TX queue → ordered writes (gap setting)
  ├─ Debug actor: DebugManager → GDB/MI engine → JLinkBackend / ProbeRsBackend
  ├─ Job actor/tasks: build/flash/clean/menuconfig etc. → process tree
  └─ Detect tasks: toolchain/probe list/file inspect → blocking pool
Output writer:
  - responses (priority)
  - control/state events (bounded)
  - serial data: pull only, not pushed
```

插件侧：

- host 持续读取 Agent 控制输出（timer/轮询兜底），与页面可见性无关；
- 串口页面 rAF 负责拉取序号数据与合帧渲染；
- Debug 事件与串口渲染队列分离，Debug 交互优先。

协议扩展（相对现状）：

- `serial.read { sessionId, afterSeq?, maxBytes? }` → `{ chunks, nextSeq, overflow, closed }`；
  数据块含接收时间；插件确认消费后推进序号。
- Agent 启动/错误/状态通知与请求响应分优先级，响应不排在大批量事件之后。
- 保留 `serial.tick` 兼容或移除（由实现阶段决定），但页面不再承担唯一 drain 责任。

## 8. 验收与压测矩阵

完整清单以 `docs/VERIFICATION.md` 为准（当前清单暂存于 Plan 目录）。门禁概览：

| 类别 | ID | 通过标准 |
|---|---|---|
| 调试 J-Link | D01/D03/D04/T01 | 50 次循环通过；Halt 100%/P95<500ms；无残留进程 |
| 调试 probe-rs | D02/T02 | 同上；不依赖工程调试脚本 |
| 串口 | S01–S12/T03–T05 | 30–60 分钟高吞吐无死锁；溢出显式；发送间隔稳定 |
| 并发隔离 | A01–A06/T09–T10 | 长任务不阻塞 ping/串口/Halt；内存有界 |
| 新工程 | N01–N05/T11–T12 | 空白目录端到端；仅 ELF 调试；生成不覆盖/无硬编码 |
| 回归 | R01–R09/C01–C03 | 4 按钮、自动检测、重载首击、无 `ide.commands` |
| 发布 | B01–B04 | verify.ps1、签名包、哈希、文档、干净环境 |
| 浸泡 | T08 | 1 小时无泄漏/僵尸进程 |

“好用”定义为上述门禁全通过；任何未通过项必须明确列为未完成，不得以演示替代。

## 9. 风险与待决策

1. **probe-rs GDB stub 运行中中断**：先以真实 GDB/MI 与真实硬件验证；若 stub 不支持可靠中断，
   需要评估切换到 probe-rs DAP 传输或其它通用方案，不能仅靠重试掩盖。
2. **J-Link 全速中断**：启用 `mi-async` 后以 Ctrl-C/`-exec-interrupt` 验证；保留后端特定的可靠路径。
3. **设备靶标数据**：probe-rs 内置 target 是否覆盖目标芯片；不覆盖时需要用户提供 target YAML 或
   P1 导入 CMSIS-Pack。J-Link device 名与内存布局可能需用户输入。
4. **USB-CDC 复位断连**：属硬件行为，需 UI 识别/重连；外置 USB-UART 不应受影响。
5. **最小工程范围**：仅通用 Cortex-M 最小启动；不承诺厂商外设初始化，避免“生成的工程不能用”。
6. **`project.write` 权限**：为可选权限，拒绝时需无权限引导路径。

## 10. 交付物

- `agent/`：重构后的 Agent（串口缓冲/后端抽象/并发隔离）。
- `plugin/`：插件 wasm、单 WebView、配置/引导/最小工程模板。
- `docs/SPECIFICATION.md`、`docs/IMPLEMENTATION_PLAN.md`、`docs/VERIFICATION.md`、
  `docs/STRESS.md`（压测方法与结果记录模板）。
- `scripts/verify.ps1`、压力测试脚本（Agent JSON-RPC 驱动）。
- 更新后的 README/权限说明、签名 `.oiplugin`、Windows/Linux Agent、`SHA256SUMS.txt`。


## 11. P0 产品化补充（2026-12-25）

- **Agent 原生烧录**：新增 `flash.start`，J-Link Commander 使用临时脚本（`loadfile`/`loadbin` + erase/reset/run），probe-rs 使用 `download`（ELF/HEX/BIN、地址、verify/chip-erase/reset）；任务完成/取消/启动失败自动清理临时文件。`ProjectConfig.flash_backend` 默认 `command`，旧工程保留 `flash_cmd`，新工程默认使用 Agent 原生后端。
- **目标数据**：Agent 只保留通用 fallback 目录与**外置目标包（Target Pack）加载器**；每个芯片家族是一个独立目录（`target.json` + 可选 probe-rs YAML），运行时从 `targets/`、用户目标包目录或项目 `.openidea/embedded-targets` 扫描，无需重编译 Agent。仓库 `targets/` 提供 `hc32f460`（9 型号）与 `ciu32l0`（CIU32L051 等 18 型号）示例包；插件 Config/新工程向导使用目标选择器填充设备/芯片和 Flash/RAM，仍保留手动覆盖。
- **调试工具**：Debug 页按需展开 Watch（`debug.watch`）、Memory（`debug.read_memory`）与只读 Disassembly（`debug.disassemble`）；支持栈帧切换、条件/日志/禁用断点（`debug.break_update`）以及 Run to Cursor（`embedded.debug.run-to-cursor` / `debug.run_to`）。
- **构建体验**：Debug 前自动 Build（默认关）、`project.inspect.compileCommands` 检测、`file.glob` 的 `.elf/.hex/.bin` 扩展名过滤与产物选择。
- **安全边界**：探针/板卡/真实串口验证仍由用户执行；未验证的硬件项在 `docs/VERIFICATION.md` 中明确标注。
