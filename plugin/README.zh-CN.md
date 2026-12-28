# OpenIDEA Embedded

面向 OpenIDEA 的嵌入式开发插件：CMake 构建/烧录（Cortex-M 与 RISC-V）、J-Link 与 probe-rs 调试、ANSI 串口终端、ELF 内存/静态分析工具、Cortex-M / RISC-V 新工程引导生成。

## 快速开始

1. 从 [Releases](https://github.com/wjsxgd-wj/openidea-embedded) 安装配套的 **OpenIDEA Embedded Agent**、`openidea-embedded-targets-<version>.zip` 与 `openidea-embedded-templates-<version>.zip`；将解压出的 `targets/` 与 `templates/` 放在 Agent 可执行文件旁（或 `%APPDATA%\openidea-embedded\targets` / `~/.config/openidea-embedded/targets` 及对应的 `templates` 目录）。
2. 打开工程和 **Embedded** 工具窗口（保持停靠）。
3. 按提示授权，或在工作台 **Config → Permissions** 打开权限设置。
4. 直接构建、烧录、调试和使用串口；配置按工程保存。

工程内不需要任何调试适配脚本，也不依赖原生 `.openidea/run.toml` 运行配置。

## 功能

- 主工具栏：Build、Clean、Flash、Debug，以及按调试状态显示的 Halt、Step Over/Into/Out、Reset、Stop 控件。
- 插件断点：Debug 页添加，或在编辑器右键 / `Ctrl+Alt+F8` 在光标处切换；按工程保存，行尾显示红色 `● BP`。
- 调试后端：**J-Link**（JLinkGDBServerCL）与 **probe-rs**（`probe-rs gdb`），均由 Agent 的 GDB/MI 引擎驱动，支持断点（条件/日志/禁用）、单步、调用栈/变量/寄存器、Watch、内存查看、只读反汇编、Run to Cursor、Halt 和复位回 main。
- 烧录：**J-Link Commander** 与 **probe-rs download** 由 Agent 直接执行（支持 ELF/HEX/BIN、加载地址、擦除/复位/运行）；已有工程可保留自定义 Flash 命令；probe-rs download 只有一个合并的 `--reset` 选项（Reset/Run 一起生效），J-Link 分别处理；J-Link 临时脚本自动清理。
- 工具发现：J-Link GDBServer 与 Commander 会自动从 `JLINK_GDBSERVER` / `JLINK` / `JLINK_INSTALL_PATH`、SEGGER Windows 注册表或标准安装目录，或已配置的 GDBServer 所在目录查找；`probe-rs` 使用配置路径或 `PATH`。
- 工具链检测与选择：检测 ARM（`arm-none-eabi-gcc`/`gdb`）与常见 RISC-V GCC/GDB 前缀（`riscv-none-elf`、`riscv-none-embed`、`riscv64/32-unknown-elf`、`riscv32/64-esp-elf`）在 PATH/Windows 注册表 PATH 中的全部候选，以及 CMake、Ninja、probe-rs 和 J-Link。Config 提供 Toolchain family（`auto`/`arm`/`riscv`/`custom`）与可选 GCC 程序字段（下拉选择检测候选或手填路径），并自动匹配同目录 GDB；显式自定义 GDB/GCC 路径不会被覆盖。所选 GCC 可在 Configure/Build 命令中用 `{cc}` 引用。
- 目标配置：**不含任何内置 MCU 表**；所有目标来自运行时加载的**外置目标包**（`targets/base` 入门包 + 厂商包，schema 1/2 支持多 Flash/RAM 区域）以及实时 `probe-rs chip list`。Target 字段支持选择已加载目标或手动输入目标/芯片名（含 probe-rs RISC-V 芯片名）；选择后自动填充 J-Link device、probe-rs chip 与内存布局，器件/芯片字段仍可手动修改。把带 `target.json` 和可选 probe-rs YAML 的目录放入目标包目录后点“刷新目标”即可，无需重编译。说明见仓库 `targets/README.md`。
- 串口：ANSI 颜色、时间戳、暂停/过滤/保存、快捷命令（JSON 导出/导入，去重/上限 64）、每条结束符、多行 TX、↑/↓ 发送历史、USB VID/PID/产品信息、可选意外断线自动重连；串口面板 **⚙ 参数** 可配置数据位（5–8）、校验（None/Even/Odd）、停止位（1/2）、流控（None/Software/Hardware）、DTR/RTS 以及 TX 间隔和 RX 静默等待。
- 构建/诊断：可点击的 GCC/Clang 问题、compile_commands.json 位置提示、ELF/HEX/BIN 多产物选择、可选 Debug 前自动 Build。Configure/Build/Rebuild/Clean 命令与 ELF 规则均可编辑，未检测到 CMakePresets 时也可用 `{build_dir}` / `{preset}` / `{cc}` / `{cxx}` / `{gdb}` 占位符。
- Tools（Config → Tools）：ELF 内存占用（纯 Rust 解析 sections/symbols 与 Flash/RAM 汇总，不依赖外部 `size`/`nm`）与可选 Cppcheck/clang-tidy 静态分析（`analyze_cmd`，GCC 风格诊断可点击）；工具链检测会报告 cppcheck/clang-tidy 可用性。
- 新工程：由**外部模板包**渲染（`templates/<id>/template.json` + 文件；仓库自带通用 Cortex-M、RISC-V RV32/RV64 骨架模板）。Template 与 Core 下拉选项由已加载模板 manifest 动态生成；插件只做通用 `{{placeholder}}` 替换与校验，确认后才写入工程（不覆盖已有文件，不写调试脚本；生成后自动 Configure，可关闭）。新增/修改模板后点“刷新模板”即可，无需重编译。说明见仓库 `templates/README.md`。
- 配置：自动检测预设、ELF、工具链、串口和调试提示；未检测到预设时可手填 Preset 并在命令/ELF 规则中引用；可连续输入多个手动预设名保存到工程 `saved_presets`，再通过顶部下拉、输入候选或已保存预设标签切换（`{preset}` 始终为当前选定值），所有值均可手工覆盖。

## 权限

插件申请五个 optional 能力，不申请任何网络能力：

| 能力 | 风险 | 用途 |
|---|---|---|
| `project.read` | 低 | 读取工程配置，检测预设/ELF/调试提示。 |
| `storage` | 低 | 按工程保存工作台配置。 |
| `process:openidea-embedded-agent` | **高** | 启动原生 Agent：工程检测、工具链检测、构建/烧录任务、GDB Server 和串口。替换 Agent 后需重新授权。 |
| `project.write` | 低（可选） | 仅在确认新工程引导后生成最小 Cortex-M 或 RISC-V 工程文件；不覆盖已有文件，不写调试脚本。 |
| `editor.read` | 低（可选） | 读取当前编辑器光标所在文件和行，用于“在光标处切换插件断点”和“Run to Cursor”（`Ctrl+Alt+F8` / `Ctrl+Alt+F10`）；不修改源文件。 |

Agent 未授权或缺失时，工作台会显示提示条，可打开权限设置或查看 Agent 下载说明。

## 已知限制

- 仓库目标包以 Cortex-M 起步/厂商示例为主；RISC-V 通过工具链检测/选择、手动目标/芯片输入、手填构建命令、probe-rs/J-Link 配置以及外部 RISC-V 最小工程模板（`cmake/riscv-gcc.cmake`、`_start` 启动代码、链接脚本）支持，但 RISC-V 真实构建/烧录/调试路径尚未由用户验证。
- 生成的最小工程只含通用启动/链接代码，不包含板级外设初始化。
- 串口默认 8N1、无流控；在串口面板 **⚙ 参数** 中可配置数据位（5–8）、校验（None/Even/Odd）、停止位（1/2）、流控（None/Software/Hardware）、DTR/RTS、可选断线自动重连与 TX 节流（驱动不支持 Mark/Space 校验）；发送历史仅限本次会话；常用命令导出到插件目录、从所选 JSON 文件导入（回退粘贴），按 text+ending 去重，最多 64 条；设备侧需要能跟上配置的发送节流。
- Tools：ELF 内存占用按 ELF 已分配节与最大符号统计（不是完整链接器 `.map`/Callgraph/栈分析）；静态分析只解析 GCC 风格诊断，需用户自行安装 cppcheck/clang-tidy。
- 断点按工程保存，可设置条件、字面日志消息和启用/禁用；可在 Debug 页添加，或在编辑器右键 / `Ctrl+Alt+F8`（macOS 为 `Cmd+Alt+F8`）执行 **Embedded: Toggle Plugin Breakpoint at Cursor**。插件断点在行尾显示红色 `● BP` 标记；OpenIDEA 编辑器行号栏断点属于 IDE 原生 DAP 调试器，不读取也不同步。
- Run to Cursor 从编辑器光标位置设置临时断点（`Ctrl+Alt+F10`，macOS 为 `Meta+Alt+F10`），需要调试会话处于暂停状态。
- 反汇编为只读展示；SVD/外设寄存器视图和 Live Watch 未实现。
- **暂不实现（保留仓库文档，后续可由 AI/贡献者实现）**：Keil MDK/IAR 导入、板卡/RTOS 示例模板库与在线模板市场（通用外置 `templates/` 模板机制已实现）、Live Watch、完整 `.map` 视图/Callgraph/栈用量分析/单元测试运行器/CMSIS 配置向导、OpenOCD/ST-Link/DAPLink/PyOCD 后端、多工程 workspace、MCP/AI 工具接口、8051/STM8/MIPS 等其它架构与 ARMCC/ARMClang 工具链；以及 SVD 视图、串口 HEX/搜索高亮/保存路径选择、P1 未完成的 WP5/WP7/WP8/WP9。
- 在 Windows 的 OpenIDEA 0.1.63（WebView2）中请保持 Embedded 工具窗口停靠：Float/Window 独立插件视图无法加载子资源（上游 issue #14271，已在 OpenIDEA main 由 PR #14372 修复，等待包含该修复的正式版本）。Linux/WebKitGTK 独立窗口可正常使用。
- 完整文档见仓库 [README.zh-CN.md](https://github.com/wjsxgd-wj/openidea-embedded)。
