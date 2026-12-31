# OpenIDEA Embedded 插件与 Agent 规格说明书

状态：0.2.8 实现基线（本地未发布；自动门禁通过；硬件/真串口验收由用户执行）
版本：0.2.8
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
4. **空白工程可起步**：插件能引导用户使用已有 ELF，或从外部模板包生成最小可构建/可调试的
   Cortex-M / RISC-V 工程，并复用当前工程与全新工程相同的自动检测与调试链路。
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

> 状态说明（0.2.8 本地基线）：P0 代码功能及下列 P1/P2 子集已实现并通过自动门禁；真实 J-Link/probe-rs/板卡/串口与 RISC-V 真机验收由用户执行；3.2/3.3 中明确标注“暂不实现”的项目保留为后续 AI/贡献者扩展范围，当前版本不投入开发。0.2.8 为本地未发布版本（cJTAG 支持与 `mcu-tools.toml` 调试/烧录元数据，GD32VW553 cJTAG 已由用户实测通过）；0.2.6 已通过 PR #1219 合入市场 registry。

### 3.1 V1（必须完成 / P0）

- Agent 通信与并发隔离重构；串口拉取式有界缓冲；控制响应优先。
- J-Link 与 probe-rs 双 GDB/MI 调试后端稳定化（含全速 Continue 后 Halt）。
- 串口收发、ANSI、时间戳、快捷命令、发送节流、按工程配置。
- 4 个主工具栏按钮（Build / Clean / Flash / Debug）继续由插件提供，不依赖原生运行配置。
- 项目/预设/ELF/工具/调试目标自动检测；工程内调试文件全部可选。
- 新工程引导：已有 ELF、外部模板驱动的最小 Cortex-M / RISC-V CMake 工程生成（SDK/已有工程导入入口暂不实现，见 3.2/3.3）。
- 可选 `project.write` 权限，仅用于用户确认后的脚手架生成。
- 自动化验证门禁 `scripts/verify.ps1` 与 Agent 压测脚本。
- J-Link / probe-rs 硬件循环压测、串口压测、并发压测、空白工程端到端验证。
- 外置目标包（`targets/<id>/target.json` + 可选 probe-rs YAML，schema 1/2；schema 2 支持多 Flash/RAM 区域）与 Agent 原生 J-Link/probe-rs 烧录；新增 MCU 家族无需重编译。
- Watch、内存查看、只读反汇编、条件/日志/禁用断点、Run to Cursor、复位到 main、Build-before-Debug、clickable GCC/Clang 诊断与多产物选择。

### 3.2 V1.1（随后 / P1）

已实现（0.2.8 本地增量）：
- 通用自定义 shell 烧录命令（`flash_cmd` 自定义命令回退）。
- 串口意外断连识别与可选自动重连（计划外提前完成；USB-CDC 复位断连依赖驱动上报断开事件，不保证区分复位原因）。

暂不实现（保留在文档中，后续可由 AI/贡献者实现）：
- SVD 外设寄存器视图。
- 导入已有 SDK / CMake / Makefile / Eclipse 工程入口。
- 可选 CMSIS-Pack 导入（用于 SVD、内存布局、J-Link device、组件）。

### 3.3 V2（按需 / P2）

已实现（0.2.8 本地增量，自动门禁通过；真实工具/板卡待用户验证）：
- **ELF 内存占用视图**：Config → Tools 直接解析当前 ELF（ELF32/64、大小端、section flags/符号表），显示 Flash/RAM/text/data/bss 汇总、sections 与最大符号；不依赖外部 `size`/`nm`，不要求工程调试脚本。
- **静态分析**：可选 `analyze_cmd`（Cppcheck/clang-tidy 等），Config → Tools 一键运行，GCC 风格诊断进入 Output 并可点击跳转；`toolchain.detect` 报告 cppcheck / clang-tidy 可用性。
- **RISC-V 最小工程脚手架（外部模板）**：模板与所有新工程文件内容都来自外部 `templates/<id>/template.json` 包，不再硬编码在插件或 Agent 中；内置仓库模板 `generic-cortex-m` / `generic-riscv32` / `generic-riscv64` 仅提供通用启动/链接骨架，引导页的 Template/Core 选项由模板 manifest 动态生成；`cmake/riscv-gcc.cmake` 多前缀探测，RISC-V RV32IMAC/ilp32 与 RV64IMAC/lp64 通过模板变量 `{{arch}}`/`{{abi}}` 渲染。真实 RISC-V 编译/烧录/调试由用户验证。
- **平台数据全外部化**：Agent 不再内置 MCU target 表（原 14 项兜底迁至 `targets/base/target.json`），`device.list` 只扫描外部 `targets/<id>/target.json`（可覆盖/新增/删除）并调用 `probe-rs chip list`；`template.list` 只扫描外部 `templates/<id>/template.json` 并原样读取文件；插件负责通用模板占位符渲染与写入校验。芯片/模板数据更新无需重编译 Agent/插件。
- **串口增强（计划外/提前项）**：USB 端口 VID/PID/序列号/厂商/产品、发送历史（↑/↓，会话 50 条）、可选断线自动重连（最多 5 次退避，手动断开不重连）、常用命令 JSON 导出/导入（去重、上限 64）。

暂不实现（2026-12-28 范围决策：保留在文档中，当前版本不投入开发；后续可由 AI/贡献者按以下范围实现）：
- Keil MDK / IAR 工程导入。
- 板卡/RTOS 示例模板库与在线模板市场（通用外部模板机制 `templates/<id>/` 与 Cortex-M/RISC-V 通用模板已实现，可直接放本地模板包）。
- Live Watch（非暂停刷新变量）。
- 完整 `.map` 视图、Callgraph、栈用量分析、单元测试运行器、CMSIS 配置向导（当前仅提供 ELF 内存占用视图、只读反汇编与 `analyze_cmd` 静态分析）。
- OpenOCD / ST-Link / DAPLink / PyOCD 等烧录/调试后端及多探针选择。
- 多工程 workspace / 导出项目。
- MCP / AI 工具接口。
- macOS Agent 完整验证与插件市场发布自动化（市场提交仍须用户验证后执行）。
- 其它架构（8051/STM8/MIPS 等）与其它工具链（ARMCC/ARMClang 等）。
- 串口进阶项：HEX 原始字节显示、搜索高亮、保存路径选择（当前已支持文本日志、USB 端口信息、发送历史、自动重连、常用命令导出/导入）。

EIDE 功能对照详见 `docs/VERIFICATION.md` 的“对标 VS Code EIDE”章节。

### 3.4 明确不做

- 不把 4 个按钮映射到原生运行配置，不新增 `ide.commands`，不以 `.openidea/run.toml` 作为运行入口。
- 不要求或生成工程内调试脚本/适配器。
- 不生成完整板级 BSP（时钟、引脚、UART、看门狗等厂商外设初始化）；最小工程只保证可构建、
  可烧录、可调试的最小 Cortex-M / RISC-V 启动与主循环。
- 不把 EIDE 的全部工具一次性堆叠进来。

## 4. 用户工作流

### 4.1 已有工程（当前测试工程）

打开工程 → 插件自动检测预设、ELF、工具链、设备/芯片 → Config 可覆盖 → 点击 Build / Clean /
Flash / Debug → 调试选择 J-Link 或 probe-rs → 串口面板连接并按工程保存配置。

### 4.2 空白工程

打开空白文件夹 → 引导页：

1. **已有 ELF**：选择 ELF、设备/芯片、调试后端，直接调试。
2. **生成最小工程**：从外部 `templates/` 模板包选择 Template（Core 选项随模板 manifest 动态变化，如 Cortex-M 系列或 RISC-V RV32/RV64）、选择外部 `targets/` 目标设备或手填 Flash/RAM/调试后端 → 插件按 `{{placeholder}}` 渲染模板文件 → 确认生成 → 写入工程 → 自动检测 → Build / Debug 可用。板级外设/具体内存布局由用户调整；新增/修改模板无需重编译插件或 Agent。
3. **导入已有 SDK/工程**（暂不实现）：指向现有 CMake 工程或 SDK 目录复用构建；当前可打开已有工程自动检测，或使用上方已有 ELF / 模板生成入口。

### 4.3 新工程调试

工程中不出现任何调试适配脚本；Agent 内置 J-Link 与 probe-rs 后端。删除工程内所有
`tools/openidea` 调试文件、`.openidea`、`mcu-tools.toml`、`baremetal.toml` 后仍可调试。

## 5. 功能规格

### 5.1 检测与配置

- 自动检测：CMake 预设/活动预设、构建目录与 ELF、ARM 与 RISC-V GCC/GDB（常见 `riscv-none-elf`、`riscv-none-embed`、`riscv64/32-unknown-elf`、`riscv32/64-esp-elf` 前缀；扫描 PATH/Windows 注册表 PATH 的全部候选及同目录 GDB）、CMake/Ninja、JLinkGDBServer、probe-rs、CMake 目标、调试芯片/设备、串口默认值。
- 工具链选择：每工程保存 `toolchain_family`（`auto`/`arm`/`riscv`/`custom`）与可选 `toolchain_gcc`（可下拉选择检测候选或手填路径）；按 family/GCC 匹配对应 GCC/GDB，仅更新空/默认/此前自动填入的检测路径，保留显式自定义路径，`custom` 不自动改动；构建命令提供 `{cc}` 占位符。多个 ARM 工具链通过选择 GCC 候选区分；不增加全局 CPU/架构下拉（CPU 由 CMake 工程与目标配置决定）。`toolchain.detect` 同时报告 `cppcheck` / `clang-tidy` 可用性供 Tools → Static analysis 参考。
- 检测结果只读；工程提示文件可作 fallback，但不得成为运行必需依赖。
- 所有尺寸/路径/设备名通过每工程配置保存（sanitize 后），支持“恢复默认/清除”。
- 不内置 SmartX/RTxx 的工程路径和专用配置；Agent 不内置任何 MCU target 目录/表，全部目标数据外置为 `targets/<id>/target.json` + 可选 probe-rs YAML（仓库自带 `targets/base` 入门包及 HC32F460/CIU32L0 包），用户可新增/覆盖/删除并刷新目标，无需重编译 Agent/插件。
- 不内置工程模板内容；新工程模板外置为 `templates/<id>/template.json` + 文件（仓库自带 `generic-cortex-m`、`generic-riscv32`、`generic-riscv64` 通用包），模板声明 `core_family`/`cores`/`variables`/`files`，插件只负责占位符渲染、路径/内存校验并写入工程。
- 冲突或缺失时在 UI 明确提示并允许手工覆盖。
- RISC-V 边界：新工程脚手架支持通用 RISC-V（RV32IMAC/ilp32；`rv64*` 为 RV64IMAC/lp64），生成 `cmake/riscv-gcc.cmake` 自动探测常见 `riscv-*-gcc` 前缀、`_start` 启动代码、链接脚本与 CMakePresets，引导页可选择 RISC-V；无 CMakePresets/RISC-V 已有工程在 Config 手工配置 Configure/Build/Rebuild/Clean（可引用 `{build_dir}`/`{preset}`/`{cc}`/`{cxx}`/`{gdb}`）和 ELF 规则；Preset 在未检测到时仍可手填并可累积保存多个到 `saved_presets`（每工程最多 32 个），通过顶部下拉/datalist/已保存标签切换当前预设，`{preset}` 始终为当前选定值；Target profile 支持选择检测到的目标或手动输入目标/芯片名（含 probe-rs 芯片名），持久化 `target_profile`；probe-rs YAML/外置目标包的 `riscv`/`rv32*`/`rv64*` core 类型映射为 `riscv`；寄存器名称/SP 按钮为架构中立；具体 RISC-V 板卡内存布局、烧录与调试验收由用户执行。

### 5.2 主工具栏、构建、烧录

- 插件声明并默认放入主工具栏的命令：Build、Clean、Flash、Debug（图标 SVG）。
- Build/Clean/Flash 通过 Agent 任务执行，输出流式进入插件 Output，停止时杀整棵进程树。
- Flash 支持 J-Link/probe-rs 及工程自定义 flash 命令（按工程配置）；可由项目脚本或 Agent 执行。
- 可选 **Analyze** 命令（`analyze_cmd`，如 Cppcheck/clang-tidy）：在 Config → Tools 配置并运行，复用任务/取消/诊断解析，输出 `file:line:col: error|warning|note` 可点击跳转。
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

- 启动 `JLinkGDBServerCL(-select USB -device <device> -if <swd|jtag|cjtag> -speed <kHz> -port <port> -nogui)`；JTAG/cJTAG 追加 `-JTAGConf -1,-1`；probe-rs 仅支持 SWD/JTAG，选择 cJTAG 时明确报错。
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

- 连接/断开、端口枚举（USB 端口附带 VID/PID/序列号/厂商/产品）、波特率/数据位（5–8）/校验（None/Even/Odd）/停止位（1/2）/流控（None/Software XON-XOFF/Hardware RTS-CTS）/DTR/RTS 开关（默认 115200 8N1、无流控、DTR/RTS 开启）；线路参数与 TX 间隔/RX 空闲均在串口面板“参数”中配置并按工程保存。
- 发送框支持会话内 ↑/↓ 历史（最多 50 条，保留草稿）；可选断线自动重连（`serial_auto_reconnect`，默认关，意外断线最多重试 5 次并退避；手动断开不重连）。
- 常用命令支持 JSON 导出/导入：导出写入插件目录并在编辑器打开；导入通过宿主文件选择器 + Agent `file.read`（失败回退粘贴），按 text+ending 去重合并，总数上限 64。
- 接收：Agent 每会话有界环形缓冲，数据块带序号和 Agent 侧接收时间；
  插件按序号拉取（`serial.read`），不再把大批数据推入 stdout。
- 缓冲容量固定上限 2 MiB（有界环形缓冲）；溢出显式记录并提示，不能静默丢弃。
- 插件宿主后台持续 drain 控制输出；页面负责定时 tick 拉取与合帧渲染，不承担 Agent 通信正确性。
- 发送：快捷命令与多行 TX 进入有序队列，逐条按配置间隔发送；支持每条结束符 CRLF/LF/NONE；
  TX 间隔与 RX 空闲等待在串口面板“参数”中设置（默认 60 ms / 50 ms）。
- 显示：ANSI 颜色、UTF-8 跨包、CRLF 处理；时间戳/暂停/过滤/保存/镜像 Output；
  合帧渲染（只渲染可见面板），日志行数上限/虚拟化，刷屏不能阻塞调试按钮。
- 调试物理影响：Halt 时固件停止输出属正常；Continue 恢复；调试操作不得关闭/重开外部串口；
  MCU USB-CDC 复位断连需识别并提示/可选自动重连。
- 面板默认右侧约 50%，支持底部/页签；快捷命令列可折叠；无内部滚动条打架；Config 多列。

### 5.5 新工程引导与最小工程生成

- 空白工程/未检测到 CMake 构建时显示引导页，不展示不可用的构建/调试状态。
- 已有 ELF：可只选择 ELF + 设备/芯片 + 后端进入调试，无需 CMake/tools/.openidea。
- 最小工程生成（外部模板驱动）：
  - 目标：仓库自带通用 Cortex-M / RISC-V (RV32/RV64) 模板；也可通过外部 `templates/<id>/template.json` 提供 CMake + Ninja + 自定义工具链/板卡骨架。
  - 输入：名称、外部模板 Template、模板声明的 Core、外部 `targets/` 目标设备或手填 Flash/RAM、调试后端；Agent 仅通过 `template.list` 提供外部模板清单与文件文本，插件负责 `{{placeholder}}` 渲染、路径/内存校验与写入。
  - 输出由模板 `files` 决定；仓库模板输出 `CMakeLists.txt`、`CMakePresets.json`、工具链文件、启动代码、链接脚本、`src/main.c`、README、`.gitignore` 等；插件统一补写 `.openidea/settings.toml`（启用生成的 Debug preset），模板包无需包含该文件。
  - 不生成任何工程内调试脚本；调试目标/后端保存在插件配置。
  - 生成前展示文件清单并确认；不覆盖已有文件；拒绝 `project.write` 时给出手工步骤。
  - 不声称生成板级外设初始化；真实板卡外设/SDK 通过导入已有工程完成。
- 目标数据来源：Agent 不内置 MCU 表；全部来自外置目标包 `targets/<id>/target.json` + 可选 probe-rs YAML（含 core/Flash/RAM 区域/J-Link device/多对一 `jlink_defaults`；schema 1/2，schema 2 可声明多 Flash/RAM 区域；仓库 `targets/base` 仅是一个普通外置入门包）、`probe-rs chip list` 动态结果或手填 Flash/RAM；CMSIS-Pack 导入暂不实现（见 3.2）。
- 模板数据来源：`templates/<id>/template.json`（`core_family`、`cores`、`default_core`、`variables`、`files`）+ 相对路径文件；更新模板或新增 Core/板卡模板只需改外部文件夹并刷新，不需要改 Agent/插件源码。
- 新工程默认由 Agent 原生执行 J-Link/probe-rs 烧录，不在工程内生成调试脚本或不完整的 CMake flash target；`.openidea/settings.toml` 由插件统一补写，仅用于启用生成的 Debug CMake preset。

### 5.6 UI、配置与权限

- 单 WebView `embedded.workbench`，不使用浮动工具窗口。
- 页面：Output、Debug、Config 及串口面板；Config 左侧标签为 Preset / Build / Flash / Debug / Tools（Tools 含 ELF 内存占用视图与静态分析）；串口默认右侧/底部/页签可选，面板内“⚙ 参数”配置线路参数/TX-RX 节流/断线重连。
- 调试 UI：Start/Continue/Halt/Step Over/Into/Out/Reset/Stop、断点、调用栈、变量、寄存器、控制台。
- 权限集合：`project.read`、`storage`、`process:openidea-embedded-agent`；生成工程时可选
  `project.write`，光标断点/Run to Cursor 命令可选 `editor.read`。不新增 `ide.commands`。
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
- 串口页面用 20/60 ms 定时 tick 拉取序号数据与合帧渲染；
- Debug 事件与串口渲染队列分离，Debug 交互优先。

协议与通道要点（已实现）：

- `serial.read { sessionId, afterSeq?, maxChunks?, maxBytes? }` → `{ chunks, nextSeq, lastSeq, overflow, closed }`；
  数据块含接收时间；插件确认消费后推进序号。
- 控制响应/状态事件走高优先级无界通道，构建/调试输出走有界低优先级通道，溢出显式通知；
  `serial.read` 数据不经过 stdout 推送通道。
- `serial.tick` 保留：页面高频 tick 触发控制输出轮询与串口读取，250 ms 宿主 timer 作为隐藏/后台兜底。
- 外部数据/工具接口：`device.list` 只加载外部 `targets/` 包与 `probe-rs chip list`；`template.list` 只读取外部 `templates/` 包；
  `memory.analyze` 解析 ELF 内存占用；`file.read` 读取用户选定文本文件（上限 1 MiB）。

## 8. 验收与压测矩阵

完整清单以 `docs/VERIFICATION.md` 为准。门禁概览：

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
3. **设备靶标数据**：probe-rs 内置 target 是否覆盖目标芯片；不覆盖时需要用户提供外部 target pack/YAML 或手填 Flash/RAM（CMSIS-Pack 导入暂不实现）。Agent 不含内置 MCU 表，外部 `targets/` 包数据质量由用户/包维护者负责。
4. **USB-CDC 复位断连**：属硬件行为，已实现可选自动重连；不同 USB-CDC 驱动是否上报断开事件以及 30 分钟串口稳定性仍需真机验证。
5. **最小工程范围**：外部模板仅提供通用 Cortex-M/RISC-V 启动与链接骨架；不承诺厂商外设初始化，真实板卡/寄存器/烧录路径需用户验证。
6. **`project.write` / `editor.read` 权限**：均为可选权限，拒绝时需无权限引导/降级路径。
7. **RISC-V 真机与外部工具数据**：RISC-V 工具链/模板已支持，但具体板卡内存布局、J-Link/probe-rs 烧录调试以及 Qwen 等外部工具链前缀差异仍需用户实测。

## 10. 交付物

- `agent/`：Agent（串口缓冲/后端抽象/并发隔离、外部 target/template 加载、ELF 内存解析、原生烧录/调试）。
- `plugin/`：插件 wasm、单 WebView、配置/引导/通用外部模板渲染器（不含硬编码工程模板）。
- `targets/`：外置目标包目录（`base` 入门包 + 厂商包；构建后打包为 `openidea-embedded-targets-<version>.zip`）。
- `templates/`：外置工程模板包目录（通用 Cortex-M / RISC-V 模板；构建后打包为 `openidea-embedded-templates-<version>.zip`）。
- `docs/SPECIFICATION.md`、`docs/IMPLEMENTATION_PLAN.md`、`docs/VERIFICATION.md`、
  `docs/STRESS.md`（压测方法与结果记录模板）、`docs/PRODUCTIZATION_PLAN.md`、`docs/REVIEW_REMEDIATION_PLAN.md`。
- `scripts/verify.ps1`、压力测试脚本（Agent JSON-RPC 驱动）、`scripts/ui_smoke.mjs`（无头浏览器 UI 冒烟）。
- 更新后的 README/权限说明、签名 `.oiplugin`、Windows/Linux Agent、targets/templates zip、`SHA256SUMS.txt`。

> 历史补充说明（0.2.0 产品化增量如 Agent 原生 J-Link/probe-rs 烧录、Watch/Memory/Disassembly、Run to Cursor、Build-before-Debug 与 clickable diagnostics）已并入 5.2/5.3/5.5 与 `docs/VERIFICATION.md` 的 U 系列记录；原 0.2.0 附录已删除，避免与当前外部化架构（Agent 无内置 MCU/模板数据）产生过期描述。
