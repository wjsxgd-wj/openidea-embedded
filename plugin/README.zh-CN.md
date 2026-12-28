# OpenIDEA Embedded

面向 OpenIDEA 的嵌入式开发插件：CMake 构建/烧录（Cortex-M，及手动配置的 RISC-V）、J-Link 与 probe-rs 调试、ANSI 串口终端、Cortex-M 新工程引导生成。

## 快速开始

1. 从 [Releases](https://github.com/wjsxgd-wj/openidea-embedded) 安装配套的 **OpenIDEA Embedded Agent** 及 `openidea-embedded-targets-<version>.zip` 目标包；将解压出的 `targets/` 放在 Agent 可执行文件旁（或 `%APPDATA%\openidea-embedded\targets` / `~/.config/openidea-embedded/targets`）。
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
- 工具链检测：检测 ARM（`arm-none-eabi-gcc`/`gdb`）与常见 RISC-V GCC/GDB 前缀（`riscv-none-elf`、`riscv-none-embed`、`riscv64/32-unknown-elf`、`riscv32/64-esp-elf`）、CMake、Ninja、probe-rs 和 J-Link。ARM GDB 缺失且当前 GDB 路径仍为默认值时，会自动选择检测到的 RISC-V GDB；显式填写的 GDB 路径不会被覆盖。
- 目标配置：常用 Cortex-M 目标 + 运行时加载的**外置目标包**（含 HC32F460 9 型号、CIU32L0 系列含 CIU32L051 等 18 型号；schema 1/2 支持多 Flash/RAM 区域）。Target 字段支持选择已检测目标或手动输入目标/芯片名（含 probe-rs RISC-V 芯片名）；选择后自动填充 J-Link device、probe-rs chip 与内存布局，器件/芯片字段仍可手动修改。把带 `target.json` 和可选 probe-rs YAML 的目录放入目标包目录后点“刷新目标”即可，无需重编译。说明见仓库 `targets/README.md`。
- 串口：ANSI 颜色、时间戳、暂停/过滤/保存、快捷命令、每条结束符、多行 TX、可配置 TX 间隔和 RX 静默等待。
- 构建/诊断：可点击的 GCC/Clang 问题、compile_commands.json 位置提示、ELF/HEX/BIN 多产物选择、可选 Debug 前自动 Build。Configure/Build/Rebuild/Clean 命令与 ELF 规则均可编辑，未检测到 CMakePresets 时也可用 `{build_dir}` / `{preset}` 占位符。
- 新工程：选择目标配置后可生成最小 Cortex-M CMake 工程（通用启动/链接脚本，不写调试脚本）；不覆盖已有文件；生成后自动 Configure（可关闭）。
- 配置：自动检测预设、ELF、工具链、串口和调试提示；未检测到预设时可手填 Preset 并在命令/ELF 规则中引用，所有值均可手工覆盖。

## 权限

插件申请五个 optional 能力，不申请任何网络能力：

| 能力 | 风险 | 用途 |
|---|---|---|
| `project.read` | 低 | 读取工程配置，检测预设/ELF/调试提示。 |
| `storage` | 低 | 按工程保存工作台配置。 |
| `process:openidea-embedded-agent` | **高** | 启动原生 Agent：工程检测、工具链检测、构建/烧录任务、GDB Server 和串口。替换 Agent 后需重新授权。 |
| `project.write` | 低（可选） | 仅在确认新工程引导后生成最小 Cortex-M 工程文件；不覆盖已有文件，不写调试脚本。 |
| `editor.read` | 低（可选） | 读取当前编辑器光标所在文件和行，用于“在光标处切换插件断点”和“Run to Cursor”（`Ctrl+Alt+F8` / `Ctrl+Alt+F10`）；不修改源文件。 |

Agent 未授权或缺失时，工作台会显示提示条，可打开权限设置或查看 Agent 下载说明。

## 已知限制

- 脚手架与内置目标包以 Cortex-M（CMake + arm-none-eabi-gcc）为主；RISC-V 通过工具链检测、手动目标/芯片输入、手填构建命令与 probe-rs/J-Link 配置支持，但 RISC-V 工程生成、寄存器命名及真机路径尚未验证。
- 生成的最小工程只含通用启动/链接代码，不包含板级外设初始化。
- 串口为 8N1、无流控；设备侧需要能跟上配置的发送节流。
- 断点按工程保存，可设置条件、字面日志消息和启用/禁用；可在 Debug 页添加，或在编辑器右键 / `Ctrl+Alt+F8`（macOS 为 `Cmd+Alt+F8`）执行 **Embedded: Toggle Plugin Breakpoint at Cursor**。插件断点在行尾显示红色 `● BP` 标记；OpenIDEA 编辑器行号栏断点属于 IDE 原生 DAP 调试器，不读取也不同步。
- Run to Cursor 从编辑器光标位置设置临时断点（`Ctrl+Alt+F10`，macOS 为 `Meta+Alt+F10`），需要调试会话处于暂停状态。
- 反汇编为只读展示；SVD/外设寄存器视图和 Live Watch 不在 P0 范围。
- 在 Windows 的 OpenIDEA 0.1.63（WebView2）中请保持 Embedded 工具窗口停靠：Float/Window 独立插件视图无法加载子资源（上游 issue #14271，已在 OpenIDEA main 由 PR #14372 修复，等待包含该修复的正式版本）。Linux/WebKitGTK 独立窗口可正常使用。
- 完整文档见仓库 [README.zh-CN.md](https://github.com/wjsxgd-wj/openidea-embedded)。
