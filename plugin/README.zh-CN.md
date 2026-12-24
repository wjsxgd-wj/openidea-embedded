# OpenIDEA Embedded (`wjsxgd.embedded`)

[English](README.md) | **简体中文**

在 OpenIDEA 里完成 Cortex-M 嵌入式开发：工程自动探测、CMake 构建/烧录、插件内 GDB/MI 调试、ANSI 彩色串口终端和按工程保存的配置，全部收在一个 **Embedded** 工具窗口中。

源码、Release 和配套 Agent 可执行文件：<https://github.com/wjsxgd-wj/openidea-embedded>

## 功能

- **Embedded 工作台**（单页 web 视图）：工具栏、状态条、`Output` / `Debug` / `Config` 标签页，以及可停靠在右侧/下方/标签页的串口面板。
- **构建 / 烧录**：Configure、menuconfig、Build、Rebuild、Clean、Flash、Build + Flash、Cancel；命令模板支持 `{preset}`、`{build_dir}`、`{elf}` 占位符，日志流式输出到 Output。
- **工程配置**：读取 `CMakePresets.json` 预设，ELF 匹配模式，构建/烧录命令模板，调试后端（SEGGER J-Link GDBServer 或 `probe-rs gdb`），GDB 路径，串口端口/波特率，常用命令；按工程保存在插件私有存储中，只读工程文件、不修改工程文件。
- **插件内调试**（GDB/MI）：开始/继续/暂停、单步（over/into/out）、复位、停止；断点（`file:line` 或函数名）、调用栈、变量、寄存器、GDB 控制台。
- **串口终端**：ANSI 彩色渲染、时间戳、暂停/过滤/保存日志、同步到 IDE 原生 Output 频道、多行 TX 框、带独立行尾的常用命令栏。
- **IDE 主工具栏命令**：Build、Clean、Flash、Debug、Halt、Reset、Stop。

## 环境要求

- OpenIDEA **0.1.61 或更新版本**（插件 API `^1.24`）。
- 配套的 **OpenIDEA Embedded Agent**（`openidea-embedded-agent.exe` 或 Linux 可执行文件），与插件一起发布在同仓库 GitHub Release 的独立资产中。Agent 是原生辅助进程，缺少它插件无法工作。
- 构建/烧录用：`cmake`、`ninja`、ARM GCC 工具链（`arm-none-eabi-gcc`），以及工程烧录命令用到的工具。
- 调试用（可选）：`arm-none-eabi-gdb`，以及 SEGGER J-Link（`JLinkGDBServerCL`）或 `probe-rs`（芯片不在 probe-rs 内置表中时需要芯片描述 YAML）。
- 平台状态：插件 UI 跨平台；0.1.0 提供 Windows x86-64 和 Linux x86-64 的 Agent 构建（Linux 在 WSL Debian 13 编译并通过冒烟测试）；Linux 真机调试和串口尚未实测，macOS 需要另行构建 Agent。

## 安装

1. 从 OpenIDEA 插件市场安装插件，或通过 **设置 › 插件 › 齿轮菜单 › 从插件包文件安装…** 选择 `.oiplugin`。
2. 从 <https://github.com/wjsxgd-wj/openidea-embedded/releases> 的 **Releases** 页面下载对应平台的 `openidea-embedded-agent`，解压到固定目录。
3. 打开 **设置 › 插件 › OpenIDEA Embedded › 权限**，授予：
   - `project.read`
   - `storage`
   - `process:openidea-embedded-agent` —— 按提示选择第 2 步下载的 Agent 可执行文件（IDE 会固定路径和文件哈希；替换可执行文件后需要重新授权）；
   - `project.write`（可选）—— 仅在你确认新工程引导后生成最小 Cortex-M CMake 工程时使用；不覆盖已有文件，不向工程写入调试配置。
4. 在工程窗口中打开 **Embedded** 工具窗口。请保持停靠；OpenIDEA 0.1.62 中悬浮工具窗口的插件 web 视图会丢失消息。

如果 Agent 缺失或权限被拒，工作台会显示提示条，并提供“打开权限设置”和“下载 Agent”按钮。

## 为什么需要这些能力

插件申请四个 optional 能力，其中 `project.write` 仅用于可选的新工程脚手架生成；**不申请任何网络能力**：

| 能力 | 风险 | 用途 |
|---|---|---|
| `project.read` | 低 | 读取当前工程根目录和 `CMakePresets.json`、`.openidea/settings.toml`、`mcu-tools.toml`、`Kconfig` 等配置文件，用于自动填充配置；不写工程文件 |
| `storage` | 低 | 按工程在插件私有存储中保存工作台配置（预设、命令模板、调试后端、串口、常用命令），重载/重启后保留 |
| `process:openidea-embedded-agent` | **高** | 启动同仓库开源的配套 Agent 进程：工程探测、工具链检测、执行用户配置的构建/烧录命令、启动 GDB Server 和 GDB、读写串口。OpenIDEA 的 WASM 沙箱没有串口、原始 TCP 和长期进程树接口，同步调用模型也不适合长期会话，因此这些操作放在原生 Agent 中 |
| `project.write` | 低（可选） | 仅在你确认引导后，于空目录/无构建目录生成最小 Cortex-M 工程文件（`CMakeLists.txt`、`CMakePresets.json`、工具链文件、启动文件、链接脚本、`main.c`、README、`.gitignore`）。不覆盖已有文件，不生成调试适配脚本或原生运行配置。 |

拒绝 `process:openidea-embedded-agent` 时仍可打开界面和编辑配置，但工程探测、构建、烧录、调试和串口不可用。
Agent 只以 `openidea-embedded-agent` 名称调用；`cmake`、`arm-none-eabi-gdb`、`JLinkGDBServerCL`、`probe-rs` 等外部工具由 Agent 作为子进程启动，插件不直接调用，需用户自行安装。

## 已知限制

- 真机单步/变量尚未在 CI 中验证硬件实机；调试器目前验证了 MI 解析、进程编排和错误回传。
- `menuconfig` 为非交互调用（任务没有 TTY）；交互菜单请使用工程自己的运行配置或终端。
- 串口为 8N1、无流控，每个会话一个端口；保存的日志为剥离 ANSI 的纯文本。
- OpenIDEA 0.1.62 中悬浮工具窗口不能可靠收发插件 web 视图消息，请保持 Embedded 窗口停靠。
- 完整中文文档见仓库根目录 `README.zh-CN.md`。

## 许可证

MIT，见 `LICENSE`。
