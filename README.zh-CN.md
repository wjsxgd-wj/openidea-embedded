# OpenIDEA Embedded

[English](README.md) | **简体中文**

面向 Cortex-M / RISC-V 嵌入式开发的 OpenIDEA 插件与本地原生辅助进程（Agent）：
把 **工程配置、CMake 构建、烧录、插件内 GDB/MI 调试、ELF 内存/静态分析工具、彩色串口终端** 收进一个 `Embedded` 工具窗口，
自带工程自动探测，不依赖某个具体工程。

- 目标基线：OpenIDEA **v0.1.61 / 插件 API 1.24**（已在 OpenIDEA 0.1.62、0.1.63 与 0.1.64 上运行验证）
- 当前版本：**0.2.8**（cJTAG 支持 + `mcu-tools.toml` 调试/烧录元数据 + 工作台/Output UI 改进 + 规范项目路径 containment；最新公开 GitHub Release：`v0.2.8`；市场上架版本：`v0.2.6`，登记 PR #1219 已合并，0.2.8 登记 PR #1285 待审核）
- 构建版本号：四段式 `0.2.8.001`（第 4 段为 3 位构建号，`scripts/release.ps1` 每次构建根据仓库根目录 `BUILD_NUMBER` 自增）；状态栏与 Config → Tools 同时显示 Plugin 与 Agent 版本
- 语言：Rust（Agent + WASM 插件）/ 原生 JavaScript、HTML、CSS（工作台页面，无前端构建步骤）
- 源码与发布：<https://github.com/wjsxgd-wj/openidea-embedded>

---

## 1. 功能总览

### 1.1 一个 `Embedded` 工作台（单页 webview）

```
┌ 顶部工具栏 ────────────────────────────────────────────────────────────────────────┐
│ ⚙ 预设▾ | Configure menuconfig Build Rebuild Clean Cancel | Flash Build+Flash        │
│        | Debug Continue Halt Step Over Step Into Step Out Reset Main Stop | 任务状态     │
├ 状态条 ───────────────────────────────────────────────────────────────────────────┤
│ ELF 路径·大小·时间 | Probe 摘要 检测探针 | debug 状态 | Agent 状态                     │
├ 标签页：Output | Debug | Config |（Serial，仅串口贴在标签页时）──────────────────────────┤
│  · Output ：构建 / 烧录日志，错误红色✖/警告黄色⚠/成功绿色✔，自动跟随滚动             │
│  · Debug  ：Watch / Memory / Disassembly / Breakpoints / Stack / Variables / Registers│
│  · Config ：多列平衡布局的全部工程配置                                               │
│  · Serial ：串口终端（可停靠右侧 / 下方 / 标签页，默认右侧占 50% 宽）                   │
└───────────────────────────────────────────────────────────────────────────────────┘
```

- 顶部工具栏图标为内联 SVG；Build/Flash/Debug 操作仅以图标颜色区分（按钮边框/背景/文字保持中性，不使用外框分组；`Cancel` 独立放在 Flash/`Build+Flash` 之后）；`⚙` 直接切到 Config 标签页。
- 以下按钮固定可用：`Flash`、`Build+Flash`（构建成功才烧录）、`menuconfig`（配置里有模板时才显示）；`Cancel` 在 build/flash 任务运行时可点击。
- 调试按钮随状态启用/禁用：`Debug`（开始会话）→ `Continue`（停止后继续）→ `Halt`（运行中暂停）→
  `Step Over / Step Into / Step Out`（暂停时单步）→ `Reset`（复位并暂停）→ `Stop`（结束调试会话）。
- IDE **主工具栏**也注册了命令按钮（带彩色包内 SVG 图标）：
  `Build`、`Clean`、`Flash`、`Debug`、`Halt`、`Step Over`、`Step Into`、`Step Out`、`Reset`、`Stop`（执行控制按钮仅在
  对应当前调试状态下显示）；命令面板里可搜索 `Embedded: …`。
  主工具栏菜单 API 不支持插入独立分隔符控件，因此用图标颜色区分功能组（构建/单步=蓝、清理=灰、
  烧录=橙、调试=绿、暂停=黄、复位=紫、停止=红）。

### 1.2 工程配置（Config 标签页）

所有配置按工程根目录保存在插件私有存储（`embedded.config:<root>`），不修改已有工程里的文件。
新工程生成器会额外写 `.openidea/settings.toml`，让生成的 `Debug` CMake preset 在 OpenIDEA 原生构建面板中启用。

| 分组 | 字段 | 说明 |
|---|---|---|
| Preset | 预设下拉、`☆ 设为默认` | 预设来自 `CMakePresets.json`；默认取 `.openidea/settings.toml` 的 `activeProfile` 或第一个预设；工具栏下拉切换后立即生效 |
| Build | `build_dir`、`elf_pattern` | 默认 `build`、`{build_dir}/*.elf`（有预设时 `{build_dir}/{preset}/*.elf`）；`*`/`?` 通配 |
| Build | `configure_cmd` `menuconfig_cmd` `analyze_cmd` `build_cmd` `rebuild_cmd` `clean_cmd` `flash_cmd` | 命令模板，占位符 `{preset}` `{build_dir}` `{elf}` `{cc}` `{cxx}` `{gdb}`；按空格/引号拆分，不经过 shell；`menuconfig_cmd` / `analyze_cmd` 留空隐藏对应按钮 |
| Tools | `analyze_cmd` + 当前 ELF | 可选 Cppcheck/clang-tidy 命令（Config → Tools “运行分析”，诊断进入 Output 可点击）与直接解析当前 ELF 的内存占用视图 |
| Debug | `debug_backend` | `jlink`（J-Link GDBServer）或 `probe-rs`（`probe-rs gdb`） |
| Debug | `jlink_device`、`jlink_gdbserver` | J-Link 器件名（如 `HC32F460xE`）与 `JLinkGDBServerCL` 路径（留空自动查找） |
| Debug | `probe_rs_chip`、`probe_rs_chip_yaml`、`probe_rs_program` | probe-rs 目标芯片、可选自定义芯片描述 YAML、probe-rs 程序路径 |
| Debug | `debug_protocol`、`debug_speed`、`debug_port`、`gdb_path` | SWD/JTAG/cJTAG（cJTAG 仅 J-Link 支持；probe-rs 仅 SWD/JTAG）、调试接口速度 kHz（Flash 与 Debug 共用：J-Link `-Speed` / probe-rs `--speed`）、端口（0=自动选择可用回环端口，优先 2331/1337）、GDB 程序（默认 `arm-none-eabi-gdb`） |
| Debug | `debug_load`、`debug_reset_halt`、`debug_run_to_main`、`debug_build_before_start` | 连接后是否 `load` 下载 ELF、是否复位并暂停、是否在 `main` 停住（类似 IDE 原生调试）、Debug 前是否自动 Build（默认关） |
| Flash | `flash_backend`、`flash_file`、`flash_address`、`flash_erase`、`flash_reset`、`flash_run` | `command`（旧工程命令回退）、`auto`、`jlink` 或 `probe-rs`；首选产物与 .bin 加载地址。新工程默认走 Agent 原生烧录；probe-rs 只有一个合并的 `--reset` 选项 |
| Target | 目标配置选择器 / **刷新目标** | 所有目标均来自外置目标包（`targets/<id>/target.json` + 可选 probe-rs YAML；schema 1/2，schema 2 支持多 Flash/RAM 区域）；Agent 不含任何内置 MCU 表，`targets/base` 只是普通外置入门包；选择后填充内核、器件/芯片与主内存布局，仍可手动修改；最近选择的 profile/芯片（`target_history`）与 Preset（`preset_history`）按项目记住（最多 16 项，最新在前），排在工具栏与 Config 建议列表最前 |
| 新建工程 | 外置模板包 / **刷新模板** | 文件与 Core 选项来自 `templates/<id>/template.json` + 文件（见 [`templates/README.md`](templates/README.md)）；仓库自带通用 Cortex-M、RISC-V RV32/RV64 模板；插件/Agent 不硬编码模板内容或 Core 列表，插件只做 `{{placeholder}}` 渲染、校验并在确认后写入 |
| Serial | `serial_position`、`serial_port`、`serial_baud`、`serial_baud_history`、`serial_data_bits`、`serial_parity`、`serial_stop_bits`、`serial_flow_control`、`serial_dtr`、`serial_rts`、`serial_auto_reconnect`、`serial_line_ending`、`serial_command_gap_ms`、`serial_idle_ms` | 串口面板位置 `right` / `bottom` / `tab`；默认端口/波特率/线路格式（数据位 5–8、校验 None/Even/Odd、停止位 1/2、流控 None/Software/Hardware、DTR/RTS）、意外断线自动重连、行尾、发送间隔与 RX 静默等待——均在串口面板 **⚙ 参数** 中设置 |
| Serial | `serial_quick_visible`、`serial_quick_commands` | 常用命令栏显隐与命令列表，每条含 `name` / `text` / `ending`（`CRLF` / `LF` / `NONE`）；栏头提供 JSON 导出/导入 |

**自动探测（只读）**：首次打开工程时 Agent 的 `project.inspect` 读取 `CMakePresets.json`、
`.openidea/settings.toml`、`mcu-tools.toml`、`.vscode/launch.json`、`chips/*/chip.cmake`、
`chips/*/probe-rs/*.yaml`，插件还检查根目录是否有 `Kconfig`（有则生成 `menuconfig` 模板）。
填充规则只填空的/默认值字段，用户改过的值不会被后续探测覆盖；旧版本保存的配置会自动补齐新增字段。
`检测工具链` 按钮调用 `toolchain.detect`（ARM 与常见 RISC-V GCC/GDB，枚举 PATH/Windows 注册表 PATH 中全部候选，以及 CMake、Ninja、probe-rs、J-Link）。Config 新增 **Toolchain** 分组：Toolchain family（`auto/arm/riscv/custom`）与可选 GCC 程序（可下拉选择检测候选或手填路径）；会自动匹配对应 GCC/GDB，但仅更新空值、ARM 默认值或此前自动填入的检测路径，保留显式自定义路径。自动检测只探测可信 PATH / Windows 注册表安装；`CMakePresets.json` 声明的工程内 `TOOLCHAIN*` 目录仅作为提示展示，不会自动执行，点击提示按钮才显式写入解析后的 GCC/GDB 路径。构建命令可用 `{cc}` 引用所选 GCC。
`重新检测工程` 重新读取工程文件。

`mcu-tools.toml` 可选工程元数据可为插件提供通用调试/烧录默认值（不在插件内硬编码芯片）：
`[debug]` 支持 `backend`（`jlink`/`probe-rs`）、`device`（J-Link 器件名）、`protocol`
（`swd`/`jtag`/`cjtag`）、`speed`（kHz）、`probe_rs_chip`；`[flash]` 支持 `backend`
（`jlink`/`probe-rs`/`auto`/`command`）、`file`、`address` 以及 `erase`/`reset`/`run` 布尔值。
探测只填充默认/空字段，拒绝不安全的工程产物路径并保留用户已修改的值。

### 1.3 构建 / 烧录任务

- 每个任务在 Agent 中作为子进程运行，**流式**转发 stdout/stderr 到 Output 标签页，可 `Cancel`。
- `Build+Flash` 先跑构建，成功后才自动串接 Flash；失败/取消不会继续。
- 状态条实时刷新 ELF 路径、大小、修改时间。
- 命令模板默认：有 `CMakePresets.json` 预设时用 `cmake --preset {preset}` 系列；
  没有预设时退化为 `cmake -S . -B {build_dir}` / `cmake --build {build_dir}` 系列。
  已有工程默认保留自身的 `… --target flash` 自定义命令；新工程向导配置的是 Agent 原生 J-Link Commander /
  `probe-rs download` 烧录（自动解析外置目标包 YAML），不向工程写入 CMake flash target 或调试脚本。
- 构建输出中的 GCC/Clang `file:line[:col]: error|warning|note` 会解析为可点击 Problems；
  Config 会提示检测到的 `compile_commands.json` 位置。
- J-Link 工具自动发现：`JLinkGDBServerCL` 与 J-Link Commander（`JLink.exe` / `JLinkExe`）会自动从
  `JLINK_GDBSERVER` / `JLINK` / `JLINK_INSTALL_PATH`、SEGGER Windows 注册表
  `SOFTWARE\SEGGER\J-Link\InstallPath`（`HKLM`/`HKCU`，含 `WOW6432Node`）、标准
  `Program Files/SEGGER/JLink*` 目录，或已配置 `JLinkGDBServerCL` 所在目录查找；无需把 SEGGER 加入 `PATH`。
  `probe-rs` 使用配置路径或 `PATH`。

### 1.4 插件内调试（GDB/MI）

走统一方案：**GDB Server（二选一）+ `arm-none-eabi-gdb -i=mi <elf>`**，Agent 解析 MI 记录并回传。

- **J-Link 后端**：`JLinkGDBServerCL -select USB -device <device> -if SWD|JTAG|cJTAG -speed <kHz> -port <port> -LocalhostOnly 1 -nogui`（JTAG/cJTAG 追加 `-JTAGConf -1,-1`）；
  复位/暂停用分开的 `monitor reset` + `monitor halt`（J-Link 不接受 `monitor reset halt`）。J-Link 烧录与 EIDE 流程一致：`-ExitOnError 1 -AutoConnect 1 -Device <device> -If SWD|JTAG|cJTAG -Speed <kHz> -CommandFile <script>`（JTAG/cJTAG 追加 `-JTAGConf -1,-1`）；脚本只执行 `r`、`halt`、可选 `erase`、`loadfile`（BIN 为 `loadfile "file",0x<address>`）、可选 `r`、可选 `go`、`exit`，不再在脚本里重复选择接口或执行第二次 `connect`。
- **probe-rs 后端**：`probe-rs gdb --chip <chip> [--chip-description-path <yaml>] --protocol swd|jtag --speed <kHz> --gdb-connection-string 127.0.0.1:<port> [--reset-halt]`；probe-rs 不支持 cJTAG，选择 cJTAG 时会明确报错而不是退回 SWD；芯片不在 probe-rs 内置表时自动从外置目标包解析 YAML。
- Agent 等服务器就绪（最长 20 秒；提前退出会附带 Server 日志尾部）后启动 GDB，
  `-target-select extended-remote`，可选 `load` 下载 ELF，可选暂停/继续，随后自动查询栈/变量/寄存器/断点。GDB 或 Server 崩溃时会清理另一进程并释放会话。
- 支持操作：开始/继续/暂停/单步(over/into/out)/复位并暂停/**复位到 main（Main）**/结束、刷新、断点（`file:line` 或函数名，支持条件/日志/禁用）、**Run to Cursor**（临时断点，编辑器右键 / `Ctrl+Alt+F10`）、Watch、Memory、只读反汇编、栈帧切换、**Build before Debug**（可选）；运行态守卫阻止过期按钮点击发送非法 GDB 命令。
- Debug 标签页：**Watch**、**Memory**、**Disassembly**、**Breakpoints**（启用/禁用、内联编辑条件/日志）、**Call Stack**、**Variables**、**Registers**、**Debug Console**。
- 设置 `debug_load=true` 时先 `load` 再调试；`debug_reset_halt=false` 时只挂接不复位；`run_to_main=false` 时挂接/复位后的初始暂停作为真实 stop 处理。
- 状态条显示 `debug: stopped at main.c:42 (func)` 之类的状态；暂停时自动切到 Debug 标签页；停止事件带有源码位置时会在 IDE 编辑器中打开对应文件并定位到该行。
- 端口 `0`（auto）会先试后端默认端口，不可用时自动选第一个可绑定的回环端口，避免 Windows/Hyper-V/WSL 保留端口段（例如 1337 被占用导致 `os error 10013`）。
- 开启 `load` 时，J-Link 下载完成后会再次执行 reset/halt，确保运行到 `main` 前 SP/PC/VTOR 来自新固件；probe-rs 在 `load=true` 且 `reset_halt=true` 时由 Agent 先执行原生 `probe-rs download`，随后启动带 `--reset-halt` 的新 GDB server，避免 GDB `load` 后旧 SP/PC/VTOR 导致运行到 `Default_Handler`（其 `to_main`/`reset` 使用受支持的 `monitor reset halt`）。外置目标包需要安装到 Agent 可发现的位置；若先在插件外烧录，可关闭 **加载 ELF 后调试（load）**，对齐 OpenIDEA 原生 `debug: fastest (no flash)` 流程。
- **后端抽象**：Agent 原生烧录与 J-Link/probe-rs 调试差异集中在 `FlashBackend` / `DebugBackend` trait 实现（启动参数、就绪检测、reset/halt 序列、预烧录与 GDB `load` 策略），新增后端只需增加实现与工厂分支，不再在运行流程里堆叠 `if backend ==` 判断。
- 条件/日志/禁用断点、Watch、Memory 与反汇编按工程持久化；Debug 列表与编辑器行尾 `● BP` 标记共用同一断点列表。

### 1.5 串口终端

- 串口面板位置三选一：**右侧**（默认，占工作区 50% 宽，可拖分隔条）、**下方**、**主区域标签页**。
- 连接：端口下拉 + `⟳` 刷新（USB 端口在 **⚙ 参数** 中显示 VID:PID/厂商/产品/序列号）、波特率可输入框 + `▾` 常用值菜单（9600…2000000，支持 300…4000000 自定义值）、连接/断开、显示实际格式（如 `8N1`）的状态提示。串口面板的 **⚙ 参数** 折叠区可配置数据位（5–8）、校验（None/Even/Odd）、停止位（1/2）、流控（None / Software XON-XOFF / Hardware RTS-CTS）、DTR/RTS 开关（适配自动复位/下载电路；硬件流控时 RTS 由驱动接管）、**断线重连**（意外断线最多重试 5 次、1–5 s 退避；手动断开不重连）以及 TX 间隔 / RX 空闲等待；修改连接参数后重新连接生效。6 秒连接超时会同时复位页面与插件状态；异常断开时 Agent 会回收会话/线程并可立即或自动重连。空闲后的单条命令立即发送；连续排队命令才使用 TX 间隔 / RX 静默节流。
- 终端：**ANSI 颜色**（SGR 重置/粗体/暗淡/斜体/下划线/反显、30–37/90–97 前景、40–47/100–107 背景、
  `38;5;n` 256 色、`38;2;r;g;b` 真彩色，按 IDE 明/暗主题自动选色板）、时间戳开关、自动跟随、
  暂停渲染（后台继续缓冲）、关键字过滤、清空、保存日志（写入插件目录并在编辑器打开）、
  同步镜像到 IDE 原生 Output 面板 `embedded-serial` 频道（纯文本，剥离 ANSI 颜色码，跨块半个转义序列也正确处理）。
  点击串口接收日志后支持 **Ctrl+A** 全选日志文本、**Ctrl+C** 复制（拖选部分文本时仅复制选区，无选区时复制整区；不会混入 Output 日志）。
- 发送框：多行文本框，默认约 4 行，`⤢` 一键展开/收起，右下角可手动拖高；`Enter` 发送、`Shift+Enter` 换行；
  行尾选择 CRLF / LF / 无行尾；`↑`/`↓` 调出本次会话最近 50 条发送内容（保留当前草稿）。
- **常用命令栏**（串口右侧，可关闭）：`＋` 新增（名称可选、命令内容、独立结束符 CRLF/LF/无）、`✎` 编辑、`✕` 删除；
  **导出/导入**：导出为 `{format:"openidea-embedded-quick-commands",version:1,commands:[...]}` JSON（写入插件目录并在编辑器打开），
  导入通过文件选择器选取 JSON 由 Agent 读取（合并、按 text+ending 去重、最多 64 条；宿主选择器不可用时回退到粘贴 JSON）；
  点击命令即发送 `内容 + 结束符`；显隐状态与列表保存在工程配置里。
- UTF-8 在 Agent 侧做跨读块解码，不会把多字节字符截断。

### 1.6 其它

- `Embedded: Ping Agent` 命令：一次性调用 Agent 的 `system.ping` 并返回协议版本。
- 自动探测探针：状态条 `检测探针` 执行 `<probe 程序> list` 并显示摘要（悬浮看完整输出）。
- 多个打开的工程窗口互不干扰：插件按工程根目录维护独立会话、Agent 子进程和轮询定时器。

---

## 2. 目录结构

```
.
├─ Cargo.toml                  # 根 workspace（crates/embedded-protocol + agent；exclude plugin）
├─ crates/embedded-protocol/   # JSON-RPC 请求/响应类型（protocolVersion "1.0"，1 MiB 行上限）
├─ agent/                      # 原生 Agent：openidea-embedded-agent
│  └─ src/
│     ├─ main.rs               # NDJSON 服务循环 + 方法分发 + 异步 toolchain.detect
│     ├─ jobs.rs               # 长任务管理、有界输出队列与进程树清理
│     ├─ inspect.rs            # project.inspect / file.stat / file.glob / file.read / debugHints / compile_commands
│     ├─ device.rs             # 外置目标包加载、device.list、probe-rs YAML 解析（无内置 MCU 数据）
│     ├─ template.rs           # 外置工程模板包扫描/读取（template.list）
│     ├─ memory.rs             # 纯 Rust ELF32/64 内存占用解析
│     ├─ flash.rs              # Agent 原生 J-Link Commander / probe-rs download 参数构造
│     ├─ probe.rs              # probe.list
│     ├─ serial.rs             # 串口拉取环形缓冲、有序 TX、UTF-8 流式解码
│     ├─ diag.rs / toolpath.rs # 诊断环 / 合并工具 PATH
│     └─ debug.rs              # GDB Server + GDB/MI 驱动入口；模块位于 debug/{mi,backend,breakpoints,session}.rs
├─ targets/                    # 外置 MCU 目标包（base 入门包 + 厂商包）
├─ templates/                  # 外置工程模板包（通用 Cortex-M / RISC-V）
├─ plugin/                     # OpenIDEA WASM 插件（独立 crate，不在根 workspace）
│  ├─ plugin.toml              # manifest：视图/命令/主工具栏菜单/能力声明
│  ├─ icons/*.svg              # 插件与主工具栏图标（彩色）
│  ├─ src/config.rs            # ProjectConfig、默认值、探测填充、模板展开、命令拆分
│  ├─ src/scaffold.rs          # 通用外置模板渲染与校验（不含内置模板内容）
│  ├─ src/lib.rs               # 插件入口/状态结构体、Plugin/Views 实现与测试
│  ├─ src/agent.rs             # 持久 Agent 桥、轮询与通知处理
│  ├─ src/serial.rs            # 串口格式辅助与 SessionState 串口操作
│  ├─ src/debug_ops.rs         # 调试启动/命令、断点与 Watch 操作
│  ├─ src/job_ops.rs           # 构建/烧录任务、目标解析与工具链操作
│  ├─ src/workbench_ops.rs     # 工作台消息/配置/脚手架/工具操作
│  └─ web/                     # workbench.html + js/{core,config,output,debug,serial,status,messages,wiring}.js / shared.js / shared.css（单页 UI）
├─ plugin/dist/plugin.wasm     # 构建产物（已 gitignore，需本地生成）
├─ docs/                       # 规格、验证记录（U01–U122）与计划
├─ scripts/                    # verify.ps1/.bat、release.ps1、update-local.ps1、stress_agent.py、check_workbench.py、check_static.py
├─ .github/workflows/ci.yml    # CI：Agent 测试/构建、插件 wasm、UI smoke 与静态检查、RustSec 依赖审计、模拟压测
└─ README.md / README.zh-CN.md
```

---

## 3. 构建

### 3.1 环境要求

- Rust stable（edition 2024，建议 ≥ 1.85；本机验证 1.101.0）与 Cargo。
- `wasm32-wasip2` target（`rustup target add wasm32-wasip2`）。
- 原生工具（按需）：`arm-none-eabi-gcc` 或 RISC-V GCC（`riscv-none-elf-gcc`、`riscv-none-embed-gcc`、
  `riscv64/32-unknown-elf-gcc`、`riscv32/64-esp-elf-gcc`）、`cmake`、`ninja`（构建用）；对应的
  `arm-none-eabi-gdb` 或 RISC-V GDB、`JLinkGDBServerCL.exe` 或 `probe-rs`（调试用）；串口驱动（串口用）。
  无 CMakePresets 或 RISC-V 工程可在 Config 手工配置 Configure/Build/Rebuild/Clean 命令与 ELF 规则。
- Debian/Linux 上 Agent 还需要 `build-essential pkg-config libudev-dev`（`serialport` 依赖）和 Rust ≥ 1.88
  （代码使用 let-chains；Debian 13 的 `trixie-backports` rustc 1.99 可用）。

### 3.2 SDK 依赖与本地构建环境

- `plugin/Cargo.toml` 依赖官方 v0.1.61 SDK：
  `openidea-plugin = { git = "https://github.com/l0ng-ai/openidea", tag = "v0.1.61" }`。
  首次构建需要能访问 GitHub（Cargo 会把 git 依赖缓存到 `~/.cargo/git`）。
- 装有 MSVC Build Tools 的 Windows 机器或 macOS/Linux 机器直接用默认工具链即可。
- 这台开发机没有 MSVC 链接器，使用 TDM-GCC（`stable-x86_64-pc-windows-gnu`）并通过本地
  `.cargo/config.toml` 设置 `LIBRARY_PATH` 指向 `libgcc_eh.a` 的副本。这些机器相关文件**不提交**
  （见 `.gitignore`）；换机器时不需要它们，如有需要可按同样方式在本地创建。

### 3.3 构建 Agent

在仓库根目录：

```powershell
cargo test --workspace
cargo build --release -p openidea-embedded-agent
# 产物：target\release\openidea-embedded-agent.exe
```

在 Debian/Linux 上（已在 WSL Debian 13 + rustc 1.99.1 验证）：

```sh
apt-get install -y build-essential pkg-config libudev-dev cargo rustc
CARGO_TARGET_DIR=/tmp/embedded-target-linux cargo build --release -p openidea-embedded-agent
# 产物：/tmp/embedded-target-linux/release/openidea-embedded-agent
```

### 3.4 构建插件

```powershell
cd plugin
cargo test --release
cargo build --release --target wasm32-wasip2
Copy-Item target\wasm32-wasip2\release\openidea_embedded_plugin.wasm dist\plugin.wasm -Force
```

如果安装了官方 CLI（`cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.61 ide-host --bin openidea-plugin`），
等价于 `openidea-plugin build`，另外还有 `openidea-plugin check` / `openidea-plugin link` / `openidea-plugin pack`。

发布/打包/上架的完整步骤和登记文件模板见 [`PUBLISHING.md`](PUBLISHING.md)。

---

## 4. 安装与加载

插件 id 为 `wjsxgd.embedded`（发布者 `wjsxgd`）。插件包（`.oiplugin`）里只有 WASM 插件和页面，
**不含 Agent**；Agent 作为同仓库 GitHub Release 的配套二进制单独下载。

1. **获取 Agent 可执行文件、目标包与模板包**：从当前版本的 GitHub Release（<https://github.com/wjsxgd-wj/openidea-embedded/releases>）下载：
   - **推荐的一次性安装包**：`openidea-embedded-bundle-<version>-windows-x64.zip` 或
     `openidea-embedded-bundle-<version>-linux-x64.zip`。直接解压到一个固定目录（例如 `C:\Tools\openidea-embedded\`），
     包内已包含 Agent 可执行文件、`wjsxgd.embedded-<version>.oiplugin`、`targets/`、`templates/` 与 `INSTALL.md`；
     在权限页选定该 Agent 后，目标包与模板包会自动加载；
   - 单独资产（只更新某一组件或自定义目录时）：`openidea-embedded-agent-windows-x86_64.exe`（Windows x86-64）或
     `openidea-embedded-agent-linux-x86_64`（Linux x86-64）、`openidea-embedded-targets-<version>.zip`（例如
     `openidea-embedded-targets-0.2.6.zip`）、`openidea-embedded-templates-<version>.zip`（例如
     `openidea-embedded-templates-0.2.6.zip`）；
   - `SHA256SUMS.txt`，用于校验下载文件（`Get-FileHash -Algorithm SHA256` / `sha256sum`）。

   使用单独资产时，将 Agent 解压到固定目录（Windows 可改名为 `openidea-embedded-agent.exe` 以便通过 `PATH` 解析），并把 `targets/` 与 `templates/` 解压到其旁，
   或把包目录复制到 `%APPDATA%\openidea-embedded\targets` / `~/.config/openidea-embedded/targets` 及
   `%APPDATA%\openidea-embedded\templates` / `~/.config/openidea-embedded/templates` / 工程
   `.openidea/embedded-targets` / `.openidea/embedded-templates`（完整查找顺序与环境变量见
   [`targets/README.md`](targets/README.md) 与 [`templates/README.md`](templates/README.md)）。Agent 不含内置 MCU target 表或工程模板；
   也可自行从源码编译 Agent（见 3.3）并复制仓库 `targets/`、`templates/` 到其旁。
2. **安装/加载插件**：
   - 市场或插件包：设置 → 插件 → 市场安装，或齿轮菜单 → **从插件包文件安装…** 选择 `.oiplugin`。插件和发布者公钥已登记在官方市场索引中，默认市场下两种方式都可用（若配置了自定义市场地址，该索引也需包含 `wjsxgd` 发布者公钥）；
   - 开发模式：在 `%APPDATA%\ai.l0ng.openidea\plugins\links.json` 的 `paths` 中加入本仓库 `plugin` 目录的绝对路径
     （CLI 的 `openidea-plugin link` 做的就是这件事）；然后 设置 → 插件 → 重新加载。
3. **授权**（设置 → 插件 → OpenIDEA Embedded → 权限）：
   - `project.read`（低）：读取工程根目录与配置文件、Kconfig 检测
   - `storage`（低）：按工程保存工作台配置
   - `process:openidea-embedded-agent`（高）：启动 Agent。授权时让 IDE 在 PATH 中找到
     `openidea-embedded-agent.exe`，或在权限页手动选择第 1 步下载的可执行文件；IDE 会固定其绝对路径和文件哈希。
     **每次重新编译/替换 Agent 后哈希变化，需要取消授权再重新选择一次**（IDE 会拒绝旧哈希的可执行文件）。
4. 在需要使用的工程窗口打开工具窗口 **Embedded**（默认在底部；也可直接点 IDE 主工具栏上的插件图标，会自动唤出并执行）。

### 4.1 权限说明（为什么需要这些能力）

插件申请五个 **optional** 能力（`project.write` 仅用于可选的新工程脚手架生成；`editor.read` 仅用于光标断点命令），不申请任何 `network:` 能力：

| 能力 | 风险 | 用途 |
|---|---|---|
| `project.read` | 低 | 读取当前工程根目录与 `CMakePresets.json`、`.openidea/settings.toml`、`mcu-tools.toml`、`Kconfig` 等，用于自动填充配置；不写工程文件 |
| `storage` | 低 | 按工程保存工作台配置（预设、命令模板、调试后端、串口、常用命令等），重载/重启后保留 |
| `process:openidea-embedded-agent` | **高** | 启动同仓库开源的本地 Agent 进程：工程探测、工具链检测、执行用户配置的构建/烧录命令、启动 GDB Server 与 GDB、读写串口。OpenIDEA 的 WASM 沙箱没有串口、原始 TCP 和长期进程树接口，且同步调用模型不适合长期会话，因此这些操作放在原生 Agent 中 |
| `project.write` | 低（可选） | 仅在用户确认新工程引导后，在无构建的目录生成最小 Cortex-M 工程骨架；不覆盖已有文件，不写入调试适配器或原生运行配置 |
| `editor.read` | 低（可选） | 为“在光标处切换插件断点”和“Run to Cursor”命令读取当前编辑器光标文件/行；不修改源码 |

拒绝 `process:openidea-embedded-agent` 时界面仍能打开和编辑配置，但工程探测、构建、烧录、调试和串口不可用。
外部工具（`cmake`、`arm-none-eabi-gcc`、`arm-none-eabi-gdb`、`JLinkGDBServerCL` 或 `probe-rs`）由用户自行安装，
由 Agent 作为子进程调用，插件本身不直接声明它们的 `process:` 能力。缺少 Agent 或权限时，工作台会显示提示条并
提供“打开权限设置”和“下载 Agent”按钮。

> 提示：在 Windows 上，OpenIDEA 0.1.63（WebView2）在把插件 web 视图移到 Float/Window 后不会加载其子资源，
> 页面脚本因此无法初始化（上游 issue [#14271](https://github.com/l0ng-ai/openidea/issues/14271)，修复
> [PR #14372](https://github.com/l0ng-ai/openidea/pull/14372) 已合入 main，等待 OpenIDEA 新版本发布）。在包含该修复的
> OpenIDEA 发布前，Windows 上请保持 Embedded 窗口停靠；Linux（WebKitGTK）悬浮/独立窗口可正常使用。串口已经内置在
> 工作台页面里，不需要独立窗口。

---

## 5. 使用说明

### 5.1 配置

打开 `Embedded` → `Config` 标签页（或点 ⚙）。首次打开工程时各项已自动填好：
- 选好当前预设，需要的话点 `☆ 设为默认`（之后打开都用它，工具栏下拉也能快速切换）；
- 核对 Build 命令模板与 ELF 模式；状态条应显示找到的 ELF 路径和大小；
- Debug 分组的后端、器件、GDB Server 路径等可直接改；修改即自动保存。

### 5.2 构建与烧录

- `Configure` 生成构建目录 →（可选）`menuconfig` → `Build` / `Rebuild` / `Clean`，日志在 `Output` 标签页滚动；
- `Flash` 直接烧录，`Build + Flash` 构建通过后自动烧录；`Cancel` 终止正在运行的任务。

### 5.3 调试

1. 先确保 ELF 存在（Build 一次，状态条出现 ELF）。
2. 接好调试探针；若板子有软电源开关，先按住。
3. 点 `Debug`（连接后暂停，`debug_load` 勾选时会先下载 ELF），自动切到 `Debug` 标签页；可在 Debug · target 开 **Build before Debug** 先构建并刷新 ELF。
4. 在 Breakpoints 输入 `main.c:42` 或函数名添加断点，也可用编辑器右键 / `Ctrl+Alt+F8` 在光标处切换插件断点；支持启用/禁用、条件/日志编辑，暂停时可用 `Main`（复位到 main）、`Run to Cursor`、Watch、Memory、Disassembly。`Continue` 运行；`Step Over/Into/Out`、`Halt`、`Reset` 控制执行；错误在 Debug Console 与 toast 显示；`Stop` 结束会话并清理 GDB/GDB Server（无残留进程）。

### 5.4 串口

1. 串口区（默认在右侧，宽 50%）选择端口与波特率，点 `连接`。
2. 彩色日志实时滚动；可按需打开时间戳/跟随/暂停/过滤，`清空`、`保存日志`（导出纯文本并在编辑器打开）、
   `输出窗口`（在 IDE 原生 Output 面板的 `Embedded Serial` 频道查看，悬浮 IDE 原生窗口也没问题）。
3. 底部 TX 框输入内容，`Enter` 发送、`Shift+Enter` 换行；`⤢` 展开/收起，或拖右下角改高度。
4. 右侧"常用命令"栏点 `＋` 添加常用指令并单独指定结束符（CRLF / LF / 无）；点命令即可发送；
   不需要时点面板 `✕` 或串口工具条上的 `常用命令` 按钮收起。

---

## 6. Agent JSON-RPC 协议

传输：stdin/stdout 上的 UTF-8 NDJSON，每行一个 JSON-RPC 2.0 对象，最大输入行 1 MiB；
响应/通知共用同一个写出队列，**任务响应保证先于该任务的任何通知**。Agent 常驻直到 stdin 关闭
（EOF 时结束所有子任务/串口/调试进程）。调试日志只写 stderr。

### 6.1 请求

| 方法 | 参数 | 返回 / 说明 |
|---|---|---|
| `system.ping` | `{}` | `{ok, protocolVersion:"1.0", agent}` |
| `system.info` | `{}` | `{name, version, protocolVersion, platform, architecture}` |
| `toolchain.detect` | `{}` | 异步检测（每个工具 5 秒超时）：`{armGcc, riscvGcc, cmake, ninja, gdb, riscvGdb, toolchains[], probeRs, jlinkGdbserver, cppcheck, clangTidy, armReady, riscvReady, ready}`；工具项 `{available, program, version?/error?, candidates?}`，`toolchains[]` 项 `{family, prefix, gcc, gccVersion, gdb, gdbVersion}` |
| `device.list` | `{probe_rs?, include_probe_rs_chips?, chip?, chip_yaml?, pack_dirs?}` | `{targets[], probeRsChips[], packs[], jlinkDefaults{}, warnings[]}`；只加载外置目标包（无内置 MCU 表）+ 在 `include_probe_rs_chips` 不为 false 时运行 `probe-rs chip list` |
| `template.list` | `{template_dirs?}` | `{templates[{id,name,description,core_family,cores,default_core,variables,files[{path,text}],dir}], warnings[]}`；只扫描外置 `templates/<id>/template.json` 模板包 |
| `diagnostics.snapshot` | `{}` | `{agentVersion, protocolVersion, lines[]}`（有界诊断环） |
| `flash.start` | `{tool:"jlink"\|"probe-rs", file, device?/chip?, jlink_gdbserver?/jlink_commander?/probe_rs?, chip_yaml?, protocol?, speed?, address?, erase?, reset?, run?}` | 启动 Agent 原生烧录任务 `{jobId}`；J-Link 临时脚本自动清理；省略路径时自动发现 J-Link 工具 |
| `project.inspect` | `{}` | `{root, cmakePresetsFile, presets[], activeProfile, enabledPresets, mcuTools, debugHints}`，只读当前工作目录 |
| `file.stat` | `{path}` | `{exists, path, size?, modifiedMs?}` |
| `file.glob` | `{pattern}` | `{pattern, matches:[{path,size,modifiedMs}]}`（按修改时间倒序，最多 50；支持每段 `*`/`?`，拒绝 `..`/绝对路径） |
| `file.read` | `{path}` | `{path, size, text}`（UTF-8 文本文件，最大 1 MiB；允许宿主文件选择器选中的绝对路径） |
| `memory.analyze` | `{elf}` | `{path, class, endian, entry, sections[], symbols[], summary{flash,ram,text,data,bss,sectionCount,symbolCount}}`；纯 Rust ELF32/64 解析，无外部工具，上限 64 MiB |
| `probe.list` | `{backend?, program?, jlink_gdbserver?, jlink_commander?}` | J-Link 后端报告本机 J-Link 工具路径；probe-rs 后端运行 `<program> list`（10 秒超时）→ `{available, backend?, program, exitCode?, raw, error}` |
| `job.start` | `{kind, label?, program, args[]}` | `{jobId}`；子进程流式输出，见通知 |
| `job.cancel` | `{jobId}` | `{cancelled: bool}`（终止任务进程树） |
| `serial.list` | `{}` | `{ports:[{port, kind, vid?, pid?, serialNumber?, manufacturer?, product?}]}`（USB 端口附带元数据） |
| `serial.open` | `{port, baud, dataBits?, parity?, stopBits?, flowControl?, dtr?, rts?}` | `{sessionId, port, baud, dataBits, parity, stopBits, flowControl, dtr, rts, warnings[]}`（默认 115200 8N1、无流控、DTR/RTS 开启） |
| `serial.write` | `{sessionId, text, gapMs?, idleMs?}` | `{written, queued:true}`（有序 TX 队列与节流） |
| `serial.read` | `{sessionId, afterSeq?, maxChunks?, maxBytes?}` | `{chunks[{seq,ts,text}], nextSeq, lastSeq, oldestSeq, droppedBytes, overflow, closed, closedReason?}` |
| `serial.close` | `{sessionId}` | `{closed, sessionId}` |
| `debug.start` | `{backend, elf, device?, chip?, chip_yaml?, probe_rs?, jlink_gdbserver?, gdb_path?, protocol?, speed?, port?, load?, reset_halt?, run_to_main?, continue?, breakpoints?, watch?}` | `{sessionId, backend, port, elf}` |
| `debug.stop` | `{}` | `{stopped:true}`；清理 GDB/GDB Server |
| `debug.continue` / `debug.halt` / `debug.step_over` / `debug.step_into` / `debug.step_out` | `{}` | `{sent:true}`（运行态会拒绝非法命令） |
| `debug.reset` | `{}` | `{reset:true}`：按后端执行 reset+halt，并刷新栈/变量/寄存器/断点 |
| `debug.to_main` | `{}` | `{requested:true}`：复位并暂停 → `main` 临时断点 → 继续（J-Link 分开 `monitor reset`+`monitor halt`；probe-rs 用 `monitor reset halt`） |
| `debug.refresh` / `debug.break_list` | `{}` | `{requested:true}`：重新查询栈/变量/寄存器/断点 |
| `debug.break_insert` | `{location, condition?, log_message?, enabled?}` | `{requested:true}`（如 `main.c:42` 或 `main`） |
| `debug.break_delete` | `{number}` | `{requested:true}` |
| `debug.break_sync` | `{breakpoints:[...]}` | `{requested:true}`：用保存列表重建 GDB 断点（运行中自动中断/同步/恢复） |
| `debug.watch` / `debug.read_memory` / `debug.disassemble` / `debug.select_frame` / `debug.run_to` | 见 Config/Debug UI | `{requested:true}` / `{queued:true}`（仅暂停可用；内存 ≤1KB、反汇编 ≤0x400 字节） |

### 6.2 通知（无 id）

| 方法 | 参数 |
|---|---|
| `job.output` | `{jobId, stream:"stdout"\|"stderr", text}` |
| `job.exit` | `{jobId, code, success, cancelled, error?}` |
| `output.overflow` | `{lane:"low", dropped}`：有界低优先级输出队列丢行时的显式溢出提示 |
| `serial.data` | `{sessionId, text}`（旧版推送形状；当前 RX 走 `serial.read`） |
| `serial.closed` | `{sessionId, reason}` |
| `debug.state` | `{state:"starting"\|"running"\|"halted"\|"stopped"\|"exited", …}` |
| `debug.stopped` | `{reason, func, file, fullname, line, addr, threadId}` |
| `debug.stack` | `{frames:[{level, func, file, fullname, line, addr}]}` |
| `debug.variables` | `{variables:[{name, value, type?}]}` |
| `debug.registers` | `{registers:[{number, value}]}` |
| `debug.breakpoints` | `{breakpoints:[{number, type, enabled, func, file, fullname, line, addr, condition, location}]}` |
| `debug.watch` | `{expression, value?/error?}` |
| `debug.memory` | `{begin, contents, length}` |
| `debug.disassembly` | `{instructions:[{address, func, offset, instruction, source}]}` |
| `debug.console` | `{text}`（GDB 控制台/日志流） |
| `debug.error` | `{msg}` |

示例：

```powershell
'{"jsonrpc":"2.0","id":1,"method":"system.ping","params":{}}' | .\target\release\openidea-embedded-agent.exe
'{"jsonrpc":"2.0","id":2,"method":"toolchain.detect","params":{}}' | .\target\release\openidea-embedded-agent.exe
```

---

## 7. 测试

- Agent（`cargo test --workspace`，85 个）：工具链/未知方法、RISC-V GCC/GDB 候选检测列表（含 Nuclei 前缀）、工程工具链提示仅解析路径不执行 + mock 运行器回归测试（工程内 `TOOLCHAIN_DIR` 二进制不会被自动探测）、多安装工具链 PATH 扫描与同目录
  GDB 识别、inspect/glob/stat/read 与 `buildPresets`/`mcu-tools.toml` 调试烧录元数据探测、cJTAG J-Link Flash/Debug 参数与 probe-rs 拒绝、ELF32 内存占用解析、job 运行/取消/顺序与溢出通知、模拟高吞吐串口环形缓冲/UTF-8/溢出、串口线路参数解析/USB 元数据、寄存器名称映射、外置目标包扫描/校验
  （base/厂商包、schema 1/2、多 Flash/RAM 区域、J-Link 默认映射、RISC-V probe-rs YAML core/区域；无内置 target 目录）、
  外置工程模板包扫描/校验/读取、原生烧录命令构造/清理（保留 J-Link 标准烧录前 Compare，Flash 内容一致时不重复烧录）、J-Link
  字段校验、工程根目录产物 containment（`..`/绝对路径/符号链接逃逸在 Debug/Flash 前拒绝）、GDB/MI 解析（stopped/stack/variables/registers/breakpoints/watch/memory/disassembly/console/error/转义）、
  `FlashBackend`/`DebugBackend` 策略与运行态守卫。
- 插件（`cd plugin; cargo test --release`，84 个）：响应解析、配置默认值/探测填充/sanitize/模板展开与参数安全拆分/替换
  （含 `{cc}`/`{cxx}`/`{gdb}`/`{configure_preset}`）、configure preset 与 CMake build presets 分离（`buildPresets` profile）、可编辑 Preset/target_profile/toolchain 字段持久化、工具链 family/GCC/GDB 选择（多 ARM 候选与显式路径保留）、
  串口线路参数持久化/连接覆盖/Agent `serial.open` 参数、常用命令导出/导入合并去重上限、ANSI 剥离与跨块、烧录参数/旧命令回退、目标映射歧义、
  通用外置模板渲染/校验（Cortex-M/RISC-V 仓库模板、工具链可用时执行 CMake configure+build）、串口清理/超时、调试通知/守卫、断点/watch 持久化、页面消息、
  Output 日志区点击后支持 **Ctrl+A** 全选日志文本、**Ctrl+C** 复制（仅复制 Output 日志内容）；串口接收日志同样支持点击后 Ctrl+A 全选 / Ctrl+C 复制；不安全检测/配置 ELF/Flash 路径在请求 Agent 前拒绝；`toolchain.detect` 不转发工程工具链提示；`mcu-tools.toml` 调试/烧录默认值填充与仅首次应用标记；Flash 前协议不一致拒绝启动；重装后全部目标身份字段为空时自动恢复 cJTAG 等完整元数据，部分为空时只补该空字段且保留显式 SWD/速度/Flash 配置；无 `mcu-tools.toml` 时 Apply project metadata 返回明确错误且按钮禁用；cJTAG 协议支持与 probe-rs cJTAG 拒绝；多个匹配产物时优先选择与当前 preset 匹配的产物。
- 页面：`web/workbench.html` 的脚本通过 `node --check`，引用的元素 id 均存在；`scripts/ui_smoke.mjs` 在无头 Edge/Chrome 中执行 78 项真实 DOM 交互检查（Config 标签含 Tools、Preset、configure preset/buildPresets profile、Target、最近选择的目标/Preset 排在前面、工具栏与 Config Preset 列表一致、已保存串口面板位置恢复、旧 Agent 未报告版本提示、项目协议与 `mcu-tools.toml` 不一致提示、Apply project metadata 操作及无元数据时禁用、工程工具链提示仅显式点击应用、cJTAG 协议选项、可直接输入且带边界的数值字段（调试速度 100–50000 kHz、GDB 端口 0 或 1024–65535、串口波特率 300–4000000、常用值菜单及已保存自定义值历史、串口 TX/RX 间隔 0–5000 ms）、Plugin/Agent 版本显示、操作按钮可见边框/背景高亮、Build/Flash/Debug 仅图标按功能着色（按钮边框/背景/文字保持中性，无外框分组，Cancel 独立）、Embedded 标题与工具栏同排、Output 日志错误/警告/成功行着色与 `✖`/`⚠`/`✔` 前缀、文件名安全匹配（含连字符文件名）、DOM 纯文本转义及增量追加/跨块重分类与 400k 上限裁剪、Output 右键 Clear output、Output 与串口接收日志点击后 Ctrl+A 全选/Ctrl+C 复制（仅限当前日志区）、可折叠说明行、Toolchain、寄存器/SP、内存报告、Analyze 命令、动态模板/Core 选项、串口参数/历史/自动重连/端口信息/自定义波特率历史、常用命令导出/导入、全英文 UI 与串口栏位置选择器）。
- 硬件无关模拟压测（`scripts/stress_agent.py`）：
  `sim-debug --helper target/debug/examples/sim_debug_tool[.exe]` 用模拟 probe-rs（attach + 原生预烧录）、模拟 J-Link GDB
  Server 与模拟 GDB/MI 走完 start/查询/断点/continue/halt/读内存/反汇编/stop；`job-cancel` 启动父子进程树并验证取消会杀掉
  子进程且只发送一次 cancelled 退出通知。
- Config 布局：顶部标签顺序为 **Config / Debug / Output**（Config 为默认页）；界面统一为英文；Config 内部使用左侧竖排标签栏（**Preset / Build / Flash / Debug / Tools**）：重新检测工程与检出根目录/预设信息放在 Preset 页，Build 命令与 Toolchain 检测放在 Build 页，目标/探针刷新与调试后端/目标放在 Debug 页，ELF 内存占用、静态分析与 Maintenance & diagnostics 放在 Tools 页；串口面板位置选择器位于串口栏；字段标签居左、输入/选择控件居右并左对齐，窄窗口自动堆叠，记住上次 Config 子标签。调试寄存器显示 GDB 名称（如 `sp`），SP 快捷按钮不再假设 ARM `r13`；Target 摘要显示多区域数量与全部目标包警告。
- 纯软件门禁：`pwsh -File scripts/verify.ps1`（单测、wasm 构建、清单/包文件、目标包资产、页面检查、Agent JSON-RPC smoke、
  并发压力、模拟调试/任务取消压测、发布资产 SHA 校验、签名包 `openidea-plugin check`、发版脚本语法与 CI 门禁检查；
  本地装有 `cargo audit` 时追加依赖审计）。
- 提交市场前预审查：`pwsh -File scripts/pre_review.ps1` 额外检查清单/贡献点/能力声明、无 `net:`/`ide.commands`、私有路径与安全回归项、
  `cargo check` 零 warning、签名包与当前源码一致、组合包/`SHA256SUMS.txt`、registry 草稿、`PUBLISHING.md` 哈希与安装文档。
- CI（`.github/workflows/ci.yml`）：Windows/Linux Agent 测试与 release 构建、插件测试与 wasm 构建、workbench 页面检查，
  根/插件 lockfile 的 RustSec `cargo audit`，以及硬件无关模拟压测 job。发版版本同步/构建/签名打包由 `scripts/release.ps1` 完成（用法见 `PUBLISHING.md`）。
  真实 J-Link/probe-rs/板卡/串口验收由用户执行并记录在 `docs/VERIFICATION.md`。

---

## 8. 已知限制

- **Windows 悬浮工具窗口**：OpenIDEA 0.1.63（WebView2）中，插件 web 视图移到 Float/Window 后 `shared.js` / `shared.css`
  子资源加载失败，页面脚本不会初始化（上游 issue [#14271](https://github.com/l0ng-ai/openidea/issues/14271)，修复
  [PR #14372](https://github.com/l0ng-ai/openidea/pull/14372) 已合入 main，等待 OpenIDEA 新版本发布）。在此之前 Windows 上请
  保持 Embedded 窗口停靠；停靠模式和 Linux/WebKitGTK 悬浮/独立窗口正常。
- **主工具栏无分隔符 API**：`mainToolbar` 只支持命令 + 图标，组间用颜色区分，没有独立分隔符控件。
- **调试真机依赖外部工具**：需要 `arm-none-eabi-gdb` 与 `JLinkGDBServerCL.exe`（或 `probe-rs`）；
  probe-rs 0.32 官方芯片表未包含 HC32F460/CIU32L051，使用外置目标包（`targets/<id>/target.json` + 可选 probe-rs YAML）自动提供 `--chip-description-path`；新增家族只需把目标包目录放入目标包目录并刷新目标（见 `targets/README.md`）；
  板子有软电源开关时需先按住再点 Debug。自动化测试覆盖 MI 解析、进程编排与错误处理；Windows 上真机 J-Link/probe-rs
  烧录/调试与串口延迟已由用户验证（见 [`docs/VERIFICATION.md`](docs/VERIFICATION.md) U61–U66），干净机器安装、SmartX/RTxx 回归、
  Linux 真机与浸泡/T01–T12 验收仍记录在该文档中。具体行为仍取决于实际板卡、探针与固件。
- **调试范围**：已支持运行控制、断点（条件/日志/禁用）、调用栈、局部变量、原始寄存器、GDB 控制台、Watch、
  Memory、只读反汇编、Run to Cursor 与复位到 main；暂不支持 SVD 外设寄存器视图、Live Watch，以及编辑器行号栏断点红点
  （插件在行尾显示 `● BP`；OpenIDEA 原生 DAP 断点与插件断点相互独立）。
- **目标包**：Agent 不含内置 MCU 表；每个包是外置 `targets/` 下含 `target.json` + 可选 probe-rs YAML 的目录（仓库自带 `targets/base`
  入门包及 HC32F460/CIU32L0 包）；可用 `jlink_defaults` 为多对一 J-Link 器件名指定首选 variant。
  支持 schema 1/2：schema 2 增加校验过的 `flashRegions`/`ramRegions` 区域数组，probe-rs YAML 的多区域内存映射也会自动展开
  （例如 HC32F460 的 IROM1/IROM2 + IRAM1/IRAM2）。旧标量字段镜像 region 0，既有目标包保持兼容；新工程模板仍使用主
  Flash/RAM 对（见 `targets/README.md`）。
- **工程模板**：Agent 不保存模板内容；`template.list` 只扫描/读取外部 `templates/<id>/template.json` 模板包（仓库自带通用
  Cortex-M、RISC-V RV32/RV64 骨架）。插件用单次 `{{placeholder}}` 替换渲染、校验输出路径/内存，确认后才写入工程；新增或修改模板后点“刷新模板”即可，
  无需重编译插件/Agent（见 `templates/README.md`）。
- **RISC-V**：工具链检测覆盖常见 RISC-V GCC/GDB 前缀（枚举全部 PATH 候选）；Config 提供显式 `toolchain_family`/`toolchain_gcc`
  选择以区分 ARM/RISC-V 及多套工具链安装，自动匹配检测到的 GDB（不覆盖显式自定义路径）；支持 probe-rs YAML/target pack 中
  `type: riscv` / `rv32` / `rv64`。新工程模板全部来自外置 `templates/<id>/template.json` 包，仓库自带 `generic-cortex-m`、
  `generic-riscv32`（RV32IMAC/ilp32，`cmake/riscv-gcc.cmake`、`_start` 启动代码、链接脚本）与 `generic-riscv64`
  （RV64IMAC/lp64）；引导页 Template/Core 选项由模板 manifest 动态生成。Config 的 Preset 与 Target 均为可编辑输入 +
  候选列表：未检测到 CMakePresets 时可手填 Preset 并用 `{preset}` 引用；连续输入的手动预设名会累积保存到工程 `saved_presets`
  （最多 32 个），可在顶部下拉、输入候选或已保存预设标签间切换，`{preset}` 始终引用当前选定值；Target 可选择目标配置，也可手动输入
  目标/芯片名（如 probe-rs RISC-V 芯片名）。Configure/Build 命令仍可在 Config 手工配置（可用
  `{build_dir}`/`{preset}`/`{cc}`/`{cxx}`/`{gdb}`）；寄存器使用 GDB 名称、SP 快捷按钮为架构中立；仓库目标包以 Cortex-M 起步/厂商示例为主，
  RISC-V 真实构建/烧录/调试路径尚未由用户验收。
- **probe-rs 烧录**：`probe-rs download` 只有一个合并的 `--reset` 选项，因此 probe-rs 后端的 Reset/Run 会一起生效，J-Link 则分别处理；
  外置芯片描述会自动从已安装目标包解析。
- **`menuconfig` 非交互**：工作台的命令任务 stdin 为空，`menuconfig` 这类交互式 TUI 需要终端输入；
  工作台按钮适合非交互 target，交互菜单请用工程自身的运行配置或终端。
- **串口**：默认 8N1、无流控、DTR/RTS 开启；在串口面板 **⚙ 参数** 中可配置数据位 5–8、校验 None/Even/Odd、停止位 1/2、流控 None/Software/Hardware、DTR/RTS 与可选断线自动重连（serialport 驱动不支持 Mark/Space 校验）；发送历史为本次会话（50 条）；自动重连在意外断开后最多重试 5 次，手动断开不重试；USB 端口 VID/PID/产品信息来自 serialport 驱动（可得时）；常用命令导出到插件目录并在编辑器打开，导入通过宿主文件选择器 + Agent `file.read`（回退粘贴），按 text+ending 去重，最多 64 条；聚焦单端口（一个会话一个端口）；`保存日志` 为纯文本（剥离 ANSI）；2 MiB 接收环形缓冲，溢出会显式提示。
- **Tools（ELF 内存/静态分析）**：`memory.analyze` 直接从 ELF 头/节头/符号表统计已分配 sections 与最大符号（不依赖外部 `size`/`nm`）；Flash/RAM 汇总按已分配非 NOBITS/可写节计算，不替代链接器 `.map` 做详细区域/栈分析。Analyze 命令只解析 GCC 风格 `file:line:col: error|warning|note` 诊断；Cppcheck/clang-tidy 需用户自行安装并配置。
- **暂不实现（保留文档，后续可由 AI/贡献者实现）**：Keil MDK/IAR 工程导入、板卡/RTOS 示例模板库与在线模板市场（通用外置 `templates/` 模板机制已实现）、Live Watch、完整 `.map` 视图/Callgraph/栈用量分析/单元测试运行器/CMSIS 配置向导、OpenOCD/ST-Link/DAPLink/PyOCD 后端、多工程 workspace、MCP/AI 工具接口、8051/STM8/MIPS 等其它架构与 ARMCC/ARMClang 工具链；以及 SVD 外设寄存器视图、串口 HEX/搜索高亮/保存路径选择、P1 未完成的 WP5/WP7/WP8/WP9。上述范围仍完整列在 `docs/SPECIFICATION.md` 与 `docs/PRODUCTIZATION_PLAN.md`，0.2.8 不实现。
- **配置大小限制**：常用命令最多 64 条（名称 ≤64、内容 ≤500 字符）；最多 64 个断点、32 个 Watch 表达式；串口终端显示最多 4000 行。
- **平台**：插件 UI 是跨平台的；0.2.8 提供 Windows x86-64 与 Linux x86-64 的 Agent 构建（Linux 在 WSL Debian 编译通过，
  真机调试和串口尚未在 Linux 上验证）；macOS 需要另行构建 Agent。
- **外部调试器工具**：`probe-rs` / `arm-none-eabi-gdb` / `JLinkGDBServerCL` / J-Link Commander 由用户自行安装，插件不自动下载。
  J-Link 工具会自动从环境变量、SEGGER 注册表/标准安装目录或已配置的 GDB Server 路径查找（见 1.3 节）；`probe-rs` 可在
  Config → `probe-rs program` 填绝对路径，默认走 PATH 中的 `probe-rs`。

---

## 9. 历史文档

- `PHASE2_README.md`、`plugin/PLUGIN_ADAPTER_NOTES.md`、`plugin/SDK_API_NOTES.md` 为早期 bootstrap 阶段记录，部分描述已过时，以本 README 为准。
