# OpenIDEA Embedded 问题与回归验证清单

> 状态说明：`待修` / `待复验` / `待硬件确认` / `已退役` / `待实施` / `已修复（自动通过，待用户验收）`
> 每次修改后逐项更新；`自动` = `scripts/verify.ps1` 或单元测试可覆盖，`手动` = IDE 操作，`硬件` = 需要真实板卡/串口/调试器。
> **历史基线（已冻结）**：下方 D/S/R/A/N/B/T 表是 2026-12 的原始验收标准与历史快照，其中“待修（P0）/待实施”等状态**不代表当前状态**，部分已被后续 U 系列修复覆盖；当前状态以 U 系列（U01–最新）与实施状态表为准；各 U 项内的“Agent 85 测试/插件 82 测试”等数量是当时的记录，当前实际数量以 README 测试章节和本地实测为准。本文件已正式落库并随提交维护。

## Debug

| ID | 问题 / 要求 | 验收标准 | 验证方式 | 状态 |
|---|---|---|---|---|
| D01 | J-Link 全速 Continue 后点 Halt 无法暂停 | Continue 全速运行后 1 秒内 Halt 成功，收到 `*stopped`，UI 显示 halted，调用栈/寄存器刷新；连续 Halt 3 次稳定 | 自动：MI 异步模式/中断序列单测；硬件：J-Link 会话 Continue→Halt×3 | 待修（P0） |
| D02 | probe-rs 能进入但停不下来（插件 GDB 后端保留） | 启动/停在 main 或断点后，Continue 可再次被 Halt、断点、Step 暂停；周界内不丢 `*stopped`；与 J-Link 同样通过中断/状态机压测 | 自动：GDB/MI 异步中断状态机单测；手动+硬件：Continue→Halt×50、Step/断点循环 | 待修（保留功能，P0） |
| D03 | J-Link 首次/再次启动复位并停到 main | 新会话 reset+halt 后停在 `main`；重复启动不出现停不住或 PC 错乱 | 硬件：启动两次，检查 `debug.start ok`→`debug.state running`→`debug.stopped reason=breakpoint-hit func=main` | 待复验 |
| D04 | J-Link `monitor reset halt` 语法被拒 | 日志无 `Expected an decimal digit`；使用分开发送的 `monitor reset` + `monitor halt` | 自动：命令构造单测；硬件：启动日志 | 已改，待复验 |
| D05 | probe-rs GDB 启动参数与端口问题 | 不再发 `monitor reset halt`；`--non-interactive` 正常；端口 0 避开 Windows 保留端口 | 自动：参数/端口单测；手动：启动日志 | 已改；若退役则转为历史项 |
| D06 | Debug 每次启动新会话；启动瞬态 stop 不误报；stop 打开源文件 | 点 Debug 总是新会话；首帧 `reason=stopped` 不弹错误；停止事件打开对应源码行 | 自动：事件过滤单测；手动：连续两次 Debug | 已改，待复验 |
| D07 | Halt 重试与状态反馈可靠 | 不再只乐观显示 halted；以真实 `*stopped` 为准；超时给出可诊断错误 | 自动：状态机单测；硬件：全速 Halt | 待修（随 D01） |
| D08 | 调试 UI 控件完整 | Start/Continue/Halt/Step Over/Into/Out/Reset/Stop、断点、调用栈、变量、寄存器、控制台均可用 | 手动：J-Link 会话逐项点击；硬件 | 待复验 |

## 串口

| ID | 问题 / 要求 | 验收标准 | 验证方式 | 状态 |
|---|---|---|---|---|
| S01 | 串口偶发卡住、延迟十几秒后一次性刷出 | 视图可见/隐藏、IDE 最小化、持续高吞吐时均不阻塞；不会因 Agent stdout 管道背压死锁；缓冲有界并提示溢出 | 自动：环形缓冲/无背压单测；硬件：高吞吐日志 30 分钟 + 隐藏/恢复视图 | 待修（P0，根因优先查背压与 rAF 轮询） |
| S02 | 连续快速发快捷命令时命令损坏（如 `nosYon`）或堆积 | 快捷命令与多行 TX 串行排队，按可配置发送间隔发出；不丢、不乱序、不并发写 | 自动：发送队列单测；硬件：10 ms 间隔连点 20 次，检查回显/执行 | 待修（P0；含设备侧 UART 溢出风险） |
| S03 | 日志时间戳是刷出时间而非实际接收时间 | Agent 侧记录接收时间，缓冲后显示仍为真实到达时间 | 自动：时间戳透传单测；手动：隐藏视图 10 秒后恢复对比时间 | 待修 |
| S04 | 串口响应接近外部工具 | 回显往返延迟通常 <150 ms；发送/接收活跃时 25–100 ms 轮询 | 手动：秒表/脚本回显测量；硬件 | 待复验（以 S01 修复为前提） |
| S05 | 连接/断开/重连/端口枚举/超时 | 首次连接 6 秒超时提示；断开后可重连；刷新端口不残留旧句柄 | 手动：真串口连接、拔插、断开重连；硬件 | 待复验 |
| S06 | ANSI 颜色、UTF-8 分片、CRLF 处理 | 转义色正常显示；中文跨包不乱码；不出现多余空行 | 自动：UTF-8 流解码单测；手动：带 ANSI 日志 | 待复验 |
| S07 | 快捷命令支持每条结束符 CRLF/LF/NONE 并持久化 | 重启 IDE/重载插件后命令和结束符保持 | 自动：配置往返单测；手动：重载后检查 | 待复验 |
| S08 | 多行 TX 可展开编辑 | 多行输入可扩展，发送换行与结束符符合设置 | 手动：发送 3 行文本检查设备回显 | 待复验 |
| S09 | 时间戳/暂停/过滤/保存/镜像到 Output | 暂停不影响后台接收；恢复后补显示；过滤不丢数据；保存内容完整 | 手动：暂停 5 秒再恢复；保存对比 | 待复验 |
| S10 | 串口面板布局符合约定 | 默认右侧约 50%，支持底部/页签；快捷命令列可折叠；无内部滚动条打架；Config 多列 | 手动：多窗口宽度、切换位置 | 待复验 |
| S11 | 插件重载/启动后首次点击串口正常 | 首次 Connect/发送不被加载态吞掉或超时；状态条正确 | 手动：重载插件后立即连接并发送；自动：队列回放单测 | 待复验 |
| S12 | 串口与调试/构建并行时互不阻塞 | 串口高吞吐接收期间，Continue→Halt、断点、构建输出仍及时响应；无 Agent stdout 阻塞；恢复视图后无积压死锁 | 自动：并发队列/背压单测；硬件：串口日志持续输出时执行调试 Halt/继续 50 次 | 待修/压测（P0） |

## 运行配置、按钮与 UI

| ID | 问题 / 要求 | 验收标准 | 验证方式 | 状态 |
|---|---|---|---|---|
| R01 | 4 个常用操作是主工具栏的直接按钮 | Build/Clean/Flash/Debug 四按钮一键触发插件自己的构建/调试功能；在此之前不需要先选配置；不依赖 `.openidea/run.toml` 的配置映射 | 手动：RTxx 与 SmartX 逐个点击；自动：命令/handler/manifest 校验 | 已有按钮，待按新范围复验 |
| R02 | 项目/工具链/ELF/调试后端自动检测，无需手工配原生配置 | 打开工程自动识别预设、ELF、J-Link/probe-rs 芯片/工具路径、串口默认值；可在 Config 覆盖；检测失败明确提示；不写死项目名 | 自动：检测/sanitize 单测；手动：RTxx/SmartX 切换、改名/缺工具 | 待复验（这是新的主路径） |
| R03 | 插件 Build/Clean/Flash 输出、停止、重跑正常 | 点击按钮由 Agent 执行正确任务并流式输出；Stop 终止整棵进程树；重跑正常；失败有明确错误 | 手动：RTxx/SmartX；自动：任务/进程树单测；硬件：Flash | 待复验 |
| R04 | J-Link 与 probe-rs 两个 Debug 按钮/后端都可用 | 两个后端均能启动、停在 main/断点、Continue、Halt、Step Over/Into/Out、Reset、Stop；切换后端不串会话；各自 50 次循环压测通过 | 自动：GDB/MI 驱动/状态机单测；手动+硬件：双后端循环压测 | 待修/压测（P0） |
| R05 | menuconfig / 外部控制台 Cancel 不残留子进程 | 取消后 CMake/ninja/python 子进程全部退出 | 手动：启动后 Cancel，任务管理器检查；硬件/本地 | 待复验（若改由原生接管则验证原生） |
| R06 | 插件重载后首次点击 4 个按钮 | 点击不丢、不重复；配置加载期间的点击排队后回放 | 手动：重载后立即点 4 个按钮；自动：队列单测 | 待复验 |
| R07 | 单 WebView、不漂浮、无重复视图 | 仅一个 `embedded.workbench` 视图；不弹浮动工具窗；构建开始时按约定切到输出 | 手动：打开/切换标签/构建；自动：manifest | 待复验 |
| R08 | 不依赖原生运行配置 | 不新增 `ide.commands`；不读取/改写 `.openidea/run.toml` 作为运行入口；检测读取仅限只读 | 自动：权限/manifest 检查；评审 | 待实施 |
| R09 | 新工程不需要调试脚本/适配器文件 | 插件调用 Agent 内置的 J-Link / probe-rs 调试后端，不依赖工程内 `tools/openidea/probe_rs_dap.py`、`baremetal.toml`、`not_a_host_program.py`、`mcu_tools`；仅需工具链与可选的芯片/设备名（probe-rs 内置 target 或用户提供的 target YAML） | 自动：空项目/新建最小工程调试启动；手动：删除上述工程文件后重试两个后端 | 已实现（自动单测通过；真板待用户验收） |

## 配置、权限与泛用性

| ID | 问题 / 要求 | 验收标准 | 验证方式 | 状态 |
|---|---|---|---|---|
| C01 | 每工程配置持久化 | 串口默认值、映射、调试后端等按工程保存；重启后恢复；默认值可清理 | 自动：配置 sanitize/往返单测；手动：RTxx/SmartX 切换 | 待复验 |
| C02 | 不引入原生配置依赖/高权限 | 保持现有权限集合，不新增 `ide.commands`；Agent 进程权限与说明一致；拒绝权限时明确提示 | 自动：manifest/权限单测；手动：拒绝授权后按钮行为 | 待复验 |
| C03 | 插件/Agent 不含项目硬编码 | 不写死 SmartX/RTxx 的工程路径/专用配置；Agent 不内置任何 MCU target 表（目标数据全部在 `targets/<id>/`，含 `base` 入门包）；新工程模板全部在 `templates/<id>/`，插件只做通用渲染；项目差异仍来自配置/探测 | 自动：目标包/模板加载解析单测 + `verify.ps1` 外部化 wiring 检查 | 已调整（自动单测通过，U91） |

## Agent 并发与隔离

| ID | 问题 / 要求 | 验收标准 | 验证方式 | 状态 |
|---|---|---|---|---|
| A01 | 长耗时请求不阻塞其它子系统 | `debug.start/stop`、`probe.list`、`toolchain.detect`、`serial.open/close` 运行期间，`serial.send`/`debug.halt`/`ping` 仍能在约定延迟内得到响应 | 自动：并发 JSON-RPC 集成测试；手动：调试启动中同时发串口 | 待实施（当前 stdin 主循环串行 await，存在阻塞） |
| A02 | Agent 输出不会因页面不读而阻塞或无限增长 | 串口数据走拉取环形缓冲；控制响应优先于批量事件；页面停止读取 10 秒后 Agent 内存有界、恢复后控制请求正常；缓冲溢出显式标记 | 自动：阻塞读取/背压测试、内存上限断言；硬件：串口刷屏时 Halt | 待实施（当前事件通道无界、stdout 会积压） |
| A03 | 资源锁不跨子系统长时间持有 | 串口每会话独立锁、写队列顺序执行；串口关闭不阻塞请求循环；调试会话由独立 actor 管理；不共享 GDB/串口状态 | 自动：并发 open/write/close 与 debug 命令压力测试 | 待实施 |
| A04 | 调试复位/暂停与串口的物理影响可解释 | 调试 Halt 时固件停止输出属正常；Continue 后恢复；外部 USB-UART 不被关闭/重开；若为 MCU USB-CDC，复位断连可被识别并提示/自动重连 | 硬件：串口持续输出时 Halt/Continue/Reset；检查 COM 句柄 | 待验证 |
| A05 | 调试/构建/串口进程清理互不干扰 | 停止调试只清理 GDB + GDB Server，不影响串口；停止构建任务只杀掉任务进程树；不误杀其它会话 | 自动：清理单元测试/进程树检查；手动：三者并行后逐一停止 | 待复验 |
| A06 | 页面渲染/解析不阻塞调试交互 | 高速串口/构建输出刷屏时，Debug 标签按钮、断点、Halt 仍可操作；串口渲染合帧且只渲染可见区域；隐藏面板不渲染；页面不因日志暴涨白屏/卡死 | 手动：刷屏时切 Debug 并操作；自动：JS 批处理/上限单测 | 待实施 |

## 新工程引导与最小工程生成

| ID | 问题 / 要求 | 验收标准 | 验证方式 | 状态 |
|---|---|---|---|---|
| N01 | 空白文件夹打开后给出清晰引导 | 未检测到 CMake/ELF 时显示引导：使用已有 ELF、导入已有工程、生成最小固件工程；不直接展示不可用的 Build/Debug 状态 | 手动：空目录/只有源码目录分别打开；自动：空工程 inspect 单测 | 已实现（自动通过；真板/手动待用户验收） |
| N02 | 使用已有 ELF 无需工程调试文件 | 选择 ELF + 设备/芯片即可调试；不要求 CMake、Python 脚本或工程内调试配置 | 手动：临时目录只放 ELF 启动 J-Link/probe-rs；硬件 | 已实现（自动通过；真板/手动待用户验收） |
| N03 | 一键生成最小可构建/可调试工程 | 空目录生成标准 CMake + Arm GCC 工具链 + 最小 Cortex-M 启动/链接脚本 + main；自动检测预设/ELF/调试目标；首建、Flash、J-Link/probe-rs Debug 可用；不生成工程内调试脚本 | 自动：模板生成/构建测试；手动+硬件：空目录全流程；至少一个 Cortex-M 目标 | 已实现（自动通过；真板/手动待用户验收） |
| N04 | 生成前确认、可覆盖、无项目硬编码 | 明确列出将创建的文件；不覆盖已有文件；目标内存布局来自外置目标包、probe-rs target 数据或用户输入的 Flash/RAM；不内置 SmartX/RTxx 工程专用值；不提供板级外设初始化时不冒充完整 BSP | 自动：覆盖保护/模板测试；评审 | 已实现（自动通过；真板/手动待用户验收） |
| N05 | 生成/导入过程与权限降级 | `project.write` 未授权或用户拒绝时给出可手工照做的步骤；不阻塞已有工程检测/调试；写文件失败有明确原因 | 自动：权限分支单测；手动：拒绝权限后走引导 | 已实现（自动通过；真板/手动待用户验收） |

## 简化与发布

| ID | 问题 / 要求 | 验收标准 | 验证方式 | 状态 |
|---|---|---|---|---|
| B01 | Agent/插件按保留双调试的范围整理 | Agent 保留构建/任务 + 项目/工具链检测 + 串口 + J-Link GDB/MI + probe-rs GDB/MI；移除 WS relay 等无用路径；插件保留 4 按钮、串口、双调试 UI、Config | 自动：依赖/代码扫描、二进制大小记录；评审 | 待实施 |
| B04 | 压力测试门禁 | 自动化：Agent 单元/集成测试 + 模拟串口/模拟 GDB 压测 + `scripts/verify.ps1`；硬件：双调试各 50 次循环、串口 30–60 分钟、串口+调试并行；报告可重复、带时间与失败日志 | 自动：压测脚本；手动+硬件：`docs/STRESS.md` 记录 | 待实施 |
| B02 | 自动化验证门禁通过 | Agent 单测、插件单测、wasm 构建、manifest/包文件、workbench JS 语法/ID、JSON-RPC smoke、哈希一致、`openidea-plugin check` 全过 | 自动：`pwsh -File scripts/verify.ps1` | 待复验 |
| B03 | 文档、签名、哈希、干净机器测试 | README/权限说明/哈希更新；签名包 check 通过；新环境安装可运行 | 自动：pack/check/SHA256SUMS；手动：干净环境 | 待复验 |

## 压测矩阵（保留双调试、无原生配置依赖）

| ID | 场景 | 规模 / 通过标准 | 自动/硬件 |
|---|---|---|---|
| T01 | J-Link：启动→停 main→Continue→Halt→Step→断点→Stop | 连续 50 次；Halt 成功率 100%，P95 <500 ms、最大 <1 s；无遗留进程/端口占用 | 硬件 + Agent 日志 |
| T02 | probe-rs：同上 | 连续 50 次；Halt/断点/Step 全部生效；无卡住/退出；与 J-Link 同标准 | 硬件 + Agent 日志 |
| T03 | 串口稳定性 | 高吞吐（真实日志）30–60 分钟，视图可见/隐藏/最小化切换；零死锁、零无提示断流；缓冲溢出必须显式提示 | 硬件 + 模拟串口 |
| T04 | 串口快速命令 | 单命令 10/20/50/100 ms 间隔各 100 次，含多行 TX；记录设备端错误率，确定默认发送间隔；插件侧不丢不乱序 | 硬件（设备侧）+ Agent 队列单测 |
| T05 | 串口 + 调试并发 | 持续串口输出/快捷命令时执行 Continue→Halt×50；Halt 延迟不因串口流量恶化 | 硬件 + 压测脚本 |
| T06 | 插件重载/重连 | 重载插件后立即点 4 按钮 ×20；断开/重连串口 ×20；不得丢首个点击或建立重复会话 | 手动 + 自动队列测试 |
| T07 | 构建/转换取消 | 构建、menuconfig 取消 ×20；无 CMake/ninja/python/GDB server 残留 | 手动 + 进程检查 |
| T08 | 长时间浸泡 | 1 小时混合操作；Agent 内存/句柄无持续增长；无僵尸 gdb/JLinkGDBServer/probe-rs | 硬件/本机监控 |
| T09 | 请求并发性 | 在 `debug.start`/`debug.stop`/`probe.list` 执行期间并发发 `serial.write`、`system.ping`、`debug.halt`；子请求响应不被长任务压住（目标：ping <200 ms，串口写入 <500 ms，不含设备执行时间）；1000 请求无乱序响应串号 | 自动：Agent JSON-RPC 并发压测 |
| T10 | 输出洪峰隔离 | 串口持续推流 + 构建/调试控制台大量输出时执行 Halt/断点；控制响应延迟 P95 <200 ms；停止读取 stdout 10 秒后进程内存有界、无崩溃，恢复后完整拿到控制响应 | 自动：本地假数据洪峰 + 卡读测试；硬件：真实串口日志 + Halt |
| T11 | 空白工程端到端 | 新建空目录→引导→生成最小工程→构建→Flash→J-Link 调试→probe-rs 调试→串口；工程内不含任何调试脚本/适配器文件；两个后端均通过 Halt/断点/单步/停止 | 手动+硬件：新目录全流程，分别在空机器/不同路径测试 |
| T12 | 已有 ELF 最小调试 | 临时目录仅放一个 ELF（无 CMake、无 tools、无 .openidea），分别用 J-Link/probe-rs 进入调试并 Halt/断点/恢复 | 手动+硬件 |

> 压测失败必须保留：时间、后端、最后 200 行 Agent 日志、GDB/MI 交互日志、串口缓冲计数、目标状态。"好用"以 T01–T08 全通过为准，而不是只看一次演示。

## 对标 VS Code EIDE（CL.eide）的差距

| 能力 | EIDE | 当前/计划方案 | 决策 |
|---|---|---|---|
| 新建工程 | 空项目、内置模板、本地/远程 `.ept` 模板 | 引导：已有 ELF / 最小 Cortex-M 或 RISC-V 生成 / 导入 SDK（N01–N05）；模板与 Core 选项来自外部 `templates/<id>/template.json`（U91） | 通用外置模板机制已实现；板卡/RTOS 示例库与在线模板市场**暂不实现**（保留文档，后续可由 AI/贡献者实现） |
| 芯片信息 | 安装 CMSIS-Pack，自动取 CPU、RAM/ROM、SVD、J-Link 器件/算法、外设源码组件 | probe-rs 内置 target + 可选工程 YAML + 用户填 Flash/RAM + 外置目标包 `targets/` | P0：目标数据已外置为 `targets/<id>/` 目标包；CMSIS-Pack 导入**暂不实现** |
| 导入工程 | Keil5、IAR、Eclipse、CubeMX 流程 | 当前主要 CMake 预设检测 | CMake/Makefile/Eclipse 导入与 Keil/IAR 导入**暂不实现**（保留文档，后续可由 AI/贡献者实现） |
| 构建/工具链 | 多架构多编译器（ARMCC/AC5/AC6/GCC/RISC-V/8051）、自定义构建器、前后置任务 | CMake + ARM GCC / RISC-V GCC + Ninja；Agent 执行构建任务；工具链 family/GCC 可选 | ARM/RISC-V GCC 已有；8051/MIPS 等其它架构与 ARMCC/ARMClang**暂不实现** |
| 烧录 | J-Link、ST-Link、OpenOCD、PyOCD、自定义命令、多文件/擦除 | J-Link、probe-rs（含项目/Agent flash 任务）+ 自定义 flash 命令 | J-Link/probe-rs/自定义命令已具备；ST-Link/OpenOCD/PyOCD**暂不实现** |
| 调试 | 自动生成 Cortex-Debug/probe-rs-debugger 配置（依赖 VS Code 扩展）；Live Watch、SVD 外设寄存器 | 插件内置 J-Link + probe-rs GDB/MI；断点/栈/变量/寄存器/控制台/Watch/Memory/反汇编 | 双后端已具备；SVD 外设寄存器视图、Live Watch **暂不实现**（保留文档，后续可由 AI/贡献者实现） |
| 串口 | 已标为废弃，推荐装 Serial Monitor | 内置串口面板、ANSI、快捷命令（JSON 导出/导入）、USB 端口信息、发送历史、自动重连、按工程配置 | 我方保留并作为优势；HEX 显示、搜索高亮、保存路径选择**暂不实现** |
| 工具 | 反汇编、ELF 查看器、Map 视图、Callgraph、CMSIS 配置向导、Cppcheck、IntelliSense 提供器、MSYS、MCP | ELF 内存占用视图、Cppcheck/clang-tidy 分析命令、只读反汇编 | ELF 内存占用与静态分析已实现（U85/U86）；完整 `.map` 视图、Callgraph、栈用量分析、单元测试运行器、CMSIS 配置向导、MCP**暂不实现** |
| 多工程/工作区 | 多工程 workspace、导出项目 | 当前按工程根目录会话 | 多工程 workspace **暂不实现** |
| 架构范围 | 8051/STM8/Cortex-M/MIPS/RISC-V | Cortex-M 与 RISC-V 工具链检测/选择、双架构脚手架 | 8051/STM8/MIPS 等其它架构**暂不实现** |

结论：核心“构建 + J-Link/probe-rs 调试 + 串口 + 空工程引导”已对标 EIDE 主干；设备数据通过外置目标包解决，RISC-V 工具链与通用脚手架已补齐。**Keil/IAR 导入、模板/板卡库、Live Watch、完整 Map/Callgraph/栈用量/单元测试运行器、OpenOCD/ST-Link/PyOCD、多工程 workspace、MCP、8051/MIPS 等其它架构**按 2026-12-28 决策**暂不实现**，保留在 `docs/SPECIFICATION.md` 与 `docs/PRODUCTIZATION_PLAN.md` 中，后续可由 AI/贡献者实现。

### 暂不实现范围（2026-12-28 决策，保留文档）

以下功能当前版本明确**暂不实现**，不删除文档中的设计/待办记录；后续可由 AI 或贡献者按 `docs/SPECIFICATION.md` 3.2/3.3 与 `docs/PRODUCTIZATION_PLAN.md` 的 WP 条目继续实现（通用外部模板机制 `templates/` 与 `targets/base` 已由 U91 实现；下述“板卡/RTOS 示例与在线模板库”指更完整的示例库/市场）：

- Keil MDK / IAR 工程导入（以及 P1 的 CMake/Makefile/Eclipse 导入、CMSIS-Pack 导入、SVD 外设视图）。
- 板卡/RTOS 示例模板库与在线模板市场（通用外部模板包机制已实现）。
- Live Watch（非暂停刷新变量）。
- 完整 `.map` 视图、Callgraph、栈用量分析、单元测试运行器、CMSIS 配置向导。
- OpenOCD / ST-Link / DAPLink / PyOCD 后端及多探针选择。
- 多工程 workspace / 导出项目。
- MCP / AI 工具接口、macOS Agent 完整验证、插件市场发布自动化（市场发布仍需用户验证后手动执行）。
- 8051 / STM8 / MIPS 等其它架构与 ARMCC/ARMClang 工具链。
- 串口 HEX 原始字节显示、搜索高亮、保存路径选择（当前已实现文本日志、ANSI、USB 端口信息、发送历史、自动重连、常用命令导出/导入）。
- P1 未完成的 WP5/WP7/WP8/WP9（导入/设备 SVD/探针扩展/本地化）。


## 实施状态（feat/embedded-stability-plan）

> 本轮仅做代码与纯软件自动验证；未调用 J-Link/probe-rs、未连接真实板卡/串口、未修改 SmartX/RTxx 测试工程。硬件项需按用户确认后再执行。

| 项 | 状态 | 说明 |
|---|---|---|
| M0 文档/清单 | 已完成 | SPECIFICATION / IMPLEMENTATION_PLAN / VERIFICATION / STRESS 已进入 `docs/` |
| A01 请求并发 | 已实现，自动 smoke 通过 | Agent 主循环不再 await debug/serial；Serial/Debug/Detect 分流；`scripts/stress_agent.py basic` 100 请求 ping P95 0.8ms |
| A02 输出隔离 | 已实现，待压测 | 串口 RX 改拉取环形缓冲；控制/批量输出分高/低优先级；低优先级队列有界 |
| A03/A05 清理隔离 | 已实现，待压力复验 | Serial actor 线程、Debug actor、Job 清理分属独立上下文 |
| A06 UI 渲染简化 | 已实现 | 未调试时只显示 Debug 按钮；后端字段按选择显示；新工程引导按需展开 |
| D01/D02/D07 调试 Halt | 已实现，待硬件压测 | GDB 启用 `mi-async`；Halt 等待真实 `*stopped`，Ctrl-C 回退，J-Link 最后 `monitor halt`；不再乐观显示状态 |
| S01/S02/S03 串口 | 已实现，待硬件压测 | 环形缓冲/seq/溢出提示/接收时间戳；TX 队列与 `serial_command_gap_ms`（默认 60ms，可在串口面板 ⚙ 参数 调整）；页面合帧接收时间戳 |
| N01–N05 新工程 | 自动通过，真板待用户验收 | 空白目录引导；模板由外部 `templates/` 包提供（Template/Core 动态选项，U91），目标由外部 `targets/` 包 + probe-rs chip list + 可选 YAML 提供；最小 Cortex-M/RISC-V 工程由外部模板渲染（模板单测含 CMake configure/build 通过）；生成后自动 Configure 可关闭；使用已有 ELF；`project.write` 可选权限；J-Link/probe-rs 烧录由 Agent 原生执行。真实板卡 Flash/Debug 步骤仍需用户执行 |
| B01 精简 | 部分实现 | Agent 已做 actor/通道精简；插件 jobs/debug 完整保留，未删除功能；probe-rs 后端保留 |
| B02 自动门禁 | 通过 | `pwsh -File scripts/verify.ps1` 全过（含 Agent/插件单测、wasm、manifest、page、JSON-RPC smoke、并发 stress、SHA、openidea-plugin check） |
| 硬件 T01–T12 | 未执行 | 按用户要求，调用 J-Link/探针前必须另行通知并获批准；测试工程保持未修改 |


## 追加修复（真实测试反馈，未调用硬件）

| 项 | 状态 | 说明 |
|---|---|---|
| S02 发送节流增强 | 已实现，待用户复测 | 发送前等待 RX 静默（`serial_idle_ms`，默认 50ms）+ 最小 TX 间隔（`serial_command_gap_ms`，默认 60ms，均可在串口面板 **⚙ 参数** 调整；U84 已从 Config 移入）；有界等待避免持续日志时饿死 |
| S03 延迟诊断 | 已实现 | 插件记录 Agent RX 时间戳与当前时间差，>300ms 记录 `serial RX drain lag`；不再把“命令损坏无回复后的下一条数据”误判为真实响应延迟 |
| D09 调试进程清理 | 已实现，待验证 | 监听 GDB Server 提前退出，发送 `-gdb-exit` 并上报 exited，避免遗留 `arm-none-eabi-gdb`；Stop 等待 GDB/Server 退出 |
| R03 Flash 排障提示 | 已实现 | 检测到 `Could not connect to the target device` / `Failed to attach to CPU` 时提示检查软电源/VTref/SWD/复位/降速；Flash 命令仍来自工程配置，不修改测试工程 |


## probe-rs 就绪探测修复（真实反馈）

- 现象：probe-rs `debug.start ok` 后约 0.25s，Server 输出 `Firing up GDB stub ... failed to fill whole buffer` 且 exit code 0。
- 根因：Agent 用 TCP connect-and-drop 探测端口，probe-rs gdb 把首个连接当作真实 GDB 客户端，立即 EOF 后退出。
- 修复：probe-rs 后端只根据 Server 日志（`GDB stub` / `Firing up` / 地址）判断就绪，不主动连接监听端口；J-Link 保持原 TCP 探测。
- 自动：新增 `probe_rs_readiness_uses_server_log_without_tcp_probe` 测试。
- 硬件：待用户更新 Agent 后复测 probe-rs 启动/Halt/断点。


## Main 重新定位（调试便利性）

- 新增调试动作 `debug.to_main` 与工具栏 `Main` 按钮（仅调试暂停时可点）。
- 语义：复位并暂停目标 → 临时断点 `main` → 继续，停在 main 入口；不采用直接 `jump main`，避免保留当前栈/RTOS 状态导致异常。
- J-Link 使用 `monitor reset` + `monitor halt`；probe-rs 使用现有 reset-halt 路径。
- 自动：Agent/插件单元测试与 verify 通过；硬件：待用户更新后验证两个后端的 Main 按钮。


## 真实测试反馈问题清单（U 系列，固定回归）

> 规则：每次改动前先按本表检查是否会重复已修问题；改动后运行 `pwsh -File scripts/verify.ps1` 并更新本表状态。硬件项需用户批准后执行。

| ID | 用户反馈 / 问题 | 修复 / 状态 | 回归验证 |
|---|---|---|---|
| U01 | 主工具栏在调试开始后不显示 Continue/Halt/Step/Reset/Stop | 已修 `51b2511`：提高 `body.debug-open ...:not(#btn-debug)` 选择器优先级 | `check_workbench.py`；手动启动调试确认按钮出现 |
| U02 | 串口仍慢、偶发卡住；连续快捷命令回显损坏（`nosleepн`） | 已修 `70adfc7`：TX 前等待 RX 静默 + 最小间隔（默认 50/60ms，可调）；日志区分 drain lag 与设备无回复；本次继续强化为等待静默再发 | 单元测试；用户真串口复测（旧配置 gap 仍为 30，需要手调到 60–100） |
| U03 | probe-rs 调试报 `GDB server exited ... failed to fill whole buffer` | 根因：Agent TCP 探测连接被 probe-rs 当作真实 GDB 客户端消费；已修 `109ae14`：probe-rs 只读启动日志判就绪 | 单元测试 `probe_rs_readiness_uses_server_log_without_tcp_probe`；用户复测 probe-rs |
| U04 | probe-rs 弹出 `GDB server exited` 但无 Server stderr，无法判断原因 | 已修 `e823160`：错误中附带 exit status + Server stderr 尾部 | 日志检查；错误信息可见 |
| U05 | 调试结束再重启出现 `Selected thread is running.` | 根因：启动/reset/run-to-main 的中间 stop 触发了 stack/vars/registers 查询，同时队列中的 continue 已恢复线程；本次修复：启动/`to_main` 设 `skip_queries`，忽略中间 stop 通知和查询，只处理 breakpoint-hit/exit；不再对 exited 查询 | 新增单测 `intermediate_startup_stops_are_not_queried`；硬件：Stop→Debug 重启、`Main` 按钮复测 |
| U06 | 调试后可跳回 main（尤其跳转到其它代码后） | 已加 `dbe347a`：`debug.to_main` + 工具栏 `Main`（仅暂停可用）。语义为复位暂停→`tbreak main`→continue，不直接 `jump main` | 硬件：J-Link/probe-rs 暂停在其它函数时点 Main，应停在 `main.c` 入口 |
| U07 | Flash 失败 `Could not connect to the target device` | 非插件命令问题：J-Link Commander 已连到探针，`VTref=2.967V`，目标 attach 失败；工程提示软电源开关；插件新增 `Could not connect...` 排障提示 | 需先保持板子供电（VTref≈3.3V）、检查 SWD/复位、可降至 1000–4000 kHz 后复测；插件不修改测试工程 |
| U08 | 旧调试会话遗留 `arm-none-eabi-gdb.exe` | 已修 `70adfc7`：监听 GDB Server 提前退出，发送 `-gdb-exit` 并上报 exited；Stop 等待 GDB/Server 退出 | 单元测试/进程检查；Stop、Server 异常退出后无残留 |
| U09 | “重新检测工程”点击后无反应/像不可用 | 本次修复：`project.redetect` 记录 `redetect_pending`，inspect 完成后弹出检测结果（预设/源文件/CMakeLists），UI 按钮防重复并恢复；同步重新读取 ELF | 手动点击 Config → 重新检测工程；检查 notice 日志 `project re-detected` |
| U10 | 插件页说明太长 | 本次精简 `plugin/README.md` 与 `plugin/README.zh-CN.md` | `verify.ps1` capability 关键字检查；人工查看插件页 |
| U11 | 增加“打开全部权限”和“重新加载”按钮 | 本次新增 Config 中 `Permissions`（打开插件权限页，由用户授权所有 optional 能力）和 `Reload`（重新加载 Embedded 页面）；插件 API 不能代替用户自动授权 | `check_workbench.py`；手动点击按钮 |
| U12 | 每次必须记录并先验证已提问题，避免重复 | 本次在 `verify.ps1` 增加文档/清单存在性检查；后续每次改动先对照本文件，再跑 verify | `pwsh -File scripts/verify.ps1` |
| U13 | `update-local.ps1 -Build` 后 verify 报 Agent 哈希不一致 | 本次修复 update-local：重建并复制 Agent 时同步更新 `release-out/SHA256SUMS.txt` 的 Windows Agent 行 | `pwsh -File scripts/update-local.ps1 -Build` 后 `verify.ps1` 通过 |


## 断点反馈（真实测试）

| ID | 问题 | 修复 / 状态 | 验证 |
|---|---|---|---|
| U14 | 调试前/停止后添加的断点不可见且不起作用 | 本次修复：`debug_breakpoints` 按工程保存；`debug.start` 在首次 continue 前把断点下发给 GDB；UI 在启动期间显示 pending；删除同步保存 | 配置单测 `debug_breakpoints_are_trimmed_deduplicated_and_bounded`；手动：添加→停止→重启调试仍存在并命中 |
| U15 | 调试运行中添加断点 GDB 拒绝（Cannot execute while target is running） | 本次修复：Agent 队列化 break-insert/delete，先 `-exec-interrupt`，stop 后先落盘断点再查询；目标停在断点/中断处 | Agent 代码检查 + 用户复测两后端 |
| U16 | 编辑器行号点击的原生断点不生效/不可见 | 属 OpenIDEA 原生 DAP 断点存储，当前插件 API 无法读取；插件断点只能在 Debug 页添加/管理。已写入插件说明与限制 | 需用户确认采用插件 Debug 页断点方式；若要同步需 IDE 原生 API 支持 |


## 编辑器光标断点命令与指示（U17–U18）

| ID | 需求 | 实现 | 验证 |
|---|---|---|---|
| U17 | 编辑器右键/快捷键在光标处添加插件断点 | 新增命令 `embedded.debug.toggle-breakpoint`（编辑器右键菜单 + `Ctrl+Alt+F8` / macOS `Cmd+Alt+F8`）；新增 optional `editor.read` 权限读取光标行；使用项目相对路径 `file:line` 保存并切换 | `check_workbench.py` / manifest 校验；手动：编辑器右键或快捷键，Debug 列表出现该断点 |
| U18 | 添加后有指示（红点或其它） | OpenIDEA 装饰 API 不能画行号栏 gutter 红点；使用 `set_styled_decorations` 在对应行行尾显示红色 `● BP`（hover 提示 Embedded breakpoint），文件关闭/断点删除时清除；原生行号红点仍属原生 DAP，不混用 | 手动：添加后查看行尾标记；删除断点后标记消失；再次打开文件仍显示 |


## 断点增删同步（U19）

- 单一数据源：`ProjectConfig.debug_breakpoints` 保存工程断点列表；编辑器右键/快捷键、Debug 页输入框、删除按钮全部读写同一列表。
- 增/删后：插件立即刷新 Debug 页 pending 列表和行尾 `● BP` 标记，并在调试会话存在时发送 `debug.break_sync` 完整列表。
- Agent：目标运行时先中断；停稳后 `delete breakpoints` 清空 GDB 断点并按列表重新 `break-insert`，再刷新 break-list；目标已停时立即重建。
- 这样不再依赖“GDB 编号匹配”删除旧断点，增删后编辑器标记、Debug 列表、GDB 实际断点保持一致。
- 仍需硬件复测：运行中增/删、暂停时增/删、停止后重开调试、Main 复位后命中。


## 命令 ID 清单校验（U20）

- 现象：`contributes.commands[5]: invalid command id "embedded.debug.toggleBreakpoint"`，清单含大写 `B`，插件无法加载。
- 修复：命令 id 改为 `embedded.debug.toggle-breakpoint`，菜单/快捷键/代码/文档同步更新。
- 门禁：`scripts/verify.ps1` 的 Manifest 检查新增命令 id 正则校验（`^[a-z0-9][a-z0-9._-]{0,63}$`）以及菜单/快捷键引用必须指向已声明命令，避免再次出现同类问题。


## 断点列表/行尾标记与 probe-rs USB 超时（U21–U23）

| ID | 问题 | 处理 | 验证 |
|---|---|---|---|
| U21 | 断点列表未显示文件名+行号 | 列表渲染优先用 `fullname:line`；pending 项显示 `#? location (pending)`；GDB 返回后显示 `#编号 func fullname:line` | 手动：输入 `emb_wait` 后 Debug 列表显示解析出的文件行号 |
| U22 | 函数名输入的断点在对应代码行没有 `● BP` 标记 | GDB 断点列表通知到达时刷新 decorations；解析出的函数断点按 `fullname/line` 在行尾加红色 `● BP`，与 file:line 项去重；Agent break-list 输出补充 `fullname` | 手动：输入 `emb_wait` 启动调试后 system_sm.c 对应行应出现 `● BP` |
| U23 | probe-rs 暂停在 `_pm_change_sleep_mode` 后报 `bulk write timed out` / USB transport / 清理硬件断点失败 | 属 probe-rs↔探针 USB 通信超时，不是断点逻辑；插件在 debug.error 中识别该错误并提示：检查 USB 线/端口（避开 hub）、降低 SWD 速度（1000–4000 kHz）、保持目标供电、避免在深度睡眠/低功耗切换时暂停。Agent 已记录 Server stderr 并结束会话 | 硬件复测：降速/换端口/避开睡眠切换点后长会话稳定；CPU `emb_wait` 转换警告是 GDB CP1252 字体编码提示，不影响断点 |


## 产品化 Sprint 1（U24–U26）

| ID | 需求 | 实现 | 验证 |
|---|---|---|---|
| U24 | 版本检查与一键诊断包 | `toolchain.detect` 增加 GDB/probe-rs 版本；Agent `diagnostics.snapshot` 环形日志（900 行）；Config → Diagnostics 导出文件并在编辑器打开 | 自动：Agent diag 环形缓冲单测、verify smoke；手动：点击 Diagnostics 生成文件并包含 gdb/mi/server/config 摘要 |
| U25 | 构建错误可点击 + compile_commands + 多产物 | 解析 GCC/Clang 错误到 Output 顶部 Problems 条并点击打开 `file:line:col`；生成工程开启 `CMAKE_EXPORT_COMPILE_COMMANDS=ON`；Config 增加 Preferred ELF artifact 下拉，`debug_elf` 使用所选产物 | 自动：诊断解析 Windows/相对路径单测；生成工程 configure/build 单测；手动：制造编译错误点击跳转、切换多 ELF |
| U26 | 每次需验证的问题记录 | `verify.ps1` 文档检查纳入 `PRODUCTIZATION_PLAN.md` 与新 U 项；所有后续修复先对照 `VERIFICATION.md` | `pwsh -File scripts/verify.ps1` |


## 运行中添加断点误停在 PM/idle（U27）

- 现象：在 `main.c:89` 下断点，暂停位置却显示 `pm.c:276 _pm_device_check_idle`；仅在 probe-rs 使用中观察到，**J-Link 经用户确认行为正确，作为已知正常基线，不修改 J-Link 后端逻辑**。
- 诊断包证据：`main.c:89` 断点位置正确；运行中 `debug.break_sync` 触发 `MI> -exec-interrupt` → `*stopped SIGINT _pm_device_check_idle` → `delete breakpoints` → `-break-insert applications/system/main.c:89` → 查询，但之后**没有 `-exec-continue`**，目标停在内部中断处。
- 根因：运行中添加断点需要先中断 GDB 才能执行 break-insert，原逻辑插入后忘记恢复运行；恰好中断时 CPU 在 idle 的 PM 函数里。
- 修复：待处理断点操作带 `resume_after`；内部中断停稳后应用同步、发 `-break-list`、自动 `-exec-continue`，不向 UI 上报中间 stop；真正命中 main.c:89 断点才停下。改动只在公共断点同步路径，不涉及 J-Link 后端的启动/复位/Halt/Main/Server 参数。
- 验证：用户更新 Agent 后分别复测 probe-rs（修复目标）与 J-Link（回归基线）：运行中加/删 main.c:89 断点，UI 保持 running，随后停在 main.c:89；暂停状态下加/删断点仍保持暂停；J-Link 原有正确行为不得回归。


## 删除断点后切换后端又出现（U28）

- 现象：J-Link 下添加断点后删除，切到 probe-rs 后已删除断点仍存在。
- 根因：断点增删更新了插件侧 `config.debug_breakpoints`，但没有把最新 config 推回页面；页面 `cfg` 仍保存旧断点列表。切换后端触发 `config.save` 时，旧列表覆盖回插件配置，probe-rs 启动时又按旧列表下发了断点。
- 修复：`op_config_save` 把 `debug_breakpoints` 视为插件管理字段，保存 Config 时始终保留插件当前列表，忽略页面传来的旧字段；切换后端只更新其它配置，不再复活已删除断点。
- 自动：新增 `config_save_never_overwrites_plugin_managed_breakpoints` 单测（preset/backend 更新生效、breakpoints 保持当前值）。
- 手动复测：J-Link 加断点 → 删除 → Config 切换 probe-rs → Debug；probe-rs 不应再出现已删除断点；再切回 J-Link 同样一致。需要更新插件与 Agent 后验证。


## 主工具栏调试按钮状态机与 Step 按钮（U29）

- 需求：进入调试后主按钮复用为 Continue（全速），运行中复用为 Pause/Halt；进入调试后显示 Step Over/Into/Out，而不是同时摆三个固定按钮。
- 实现：
  - 插件上下文键 `debug_running` / `debug_stopped` / `debug_active` 随 debug.state/debug.stopped/exited/failure 更新，并在 wb_init 初始化；
  - 主工具栏 `embedded.debug` 在非运行时显示（未调试=Debug，暂停=Continue），`embedded.debug.halt` 仅在运行时显示（Pause），Step Over/Into/Out 仅在暂停时显示，Reset/Stop 仅在调试激活时显示；
  - 页内工具条 `Debug` 按钮同步复用：idle→Debug、stopped→Continue、running→Pause，原 Continue/Halt 按钮隐藏，Step 按钮保留；
  - `embedded.debug` 命令逻辑自适应：stopped/halted→debug.continue，running→debug.halt，其余→start_debug。
- 验收：更新插件后手动检查主工具栏与页内按钮：未调试只有 Debug；开始调试后出现 Pause/Step/Reset/Stop；停下后 Debug 变 Continue 并显示 Step；点击 Continue 后回到 Pause；Step 仅在暂停可用；Stop 后恢复只有 Debug。
- 自动：`check_workbench.py`、manifest 命令/图标检查、插件单测。


## 主工具栏 Step Over 导致退出调试（U30）

- 现象：页内 Step Over 正常；IDE 主工具栏上的 Step Over 可能让调试退出。
- 原因：主工具栏按钮显隐依赖插件上下文；如果上下文更新/主工具栏刷新有延迟，运行中仍可能点到 Step，向 GDB 发送 `-exec-next`（运行中非法），叠加 probe-rs 会话错误后表现为退出；页内按钮运行中为 disabled，不会发出命令。
- 修复（两层守卫）：
  - 插件 `debug_command`：`debug.step_over/into/out` 仅在 `halted/stopped` 时发送，否则忽略并提示 “Target is running. Pause first...”；
  - `debug.continue` 在已 `running` 时忽略；
  - Agent `simple()`：目标已 running 时拒绝任何 `-exec-continue/-exec-next/-exec-step/-exec-finish`，返回明确错误，不写 GDB MI。
- 自动：新增 `debug_step_is_ignored_while_target_runs` 单测；Agent 单测/verify 全过。
- 手动：主工具栏运行中点 Step Over 应只弹提示、不退出调试；暂停后 Step Over/Into/Out 正常；J-Link 原正确行为回归。


## 其余调试按钮状态守卫（U31）

- 排查结果：除 Step 外，Reset、Main、Refresh/Break List 等也依赖目标暂停；运行中通过主工具栏/页内按钮误触可能发出非法 GDB 命令。Pause 在暂停状态误点同样无意义。
- 插件守卫（`debug_command`）：
  - Step Over/Into/Out、Reset、Main、Refresh、Break List 仅在 `halted/stopped` 发送，否则提示并忽略；
  - Continue 仅在 `halted/stopped` 发送；running/starting 忽略；无暂停会话时提示先 Debug；
  - Halt 仅在 running 发送；starting 提示会话仍在启动；其它状态忽略；
  - Stop 运行或暂停均可，保持原样。
- Agent 第二层守卫：`halt()` 对已暂停目标返回 already_stopped；`reset()` / `to_main()` / `queries()` 在 running 时拒绝；`simple()` 已拦截运行中 exec 命令。
- UI 层：页内 Reset 与 Call Stack Refresh 仅在暂停时启用；主工具栏 Reset 仅在 `debug_stopped` 显示；Stop 仍在 debug_active 显示。
- 自动：新增 `paused_only_debug_commands_are_guarded_while_running` 单测；J-Link 原正确路径未改，作为回归基线。


## 发布候选确认（2026-12-25）

- 用户确认：**J-Link 与 probe-rs 两条调试链路均正常**（主流程、断点、主工具栏状态按钮与守卫、断点同步等）。
- 已据此生成 0.1.0 发布候选：
  - 插件包：`wjsxgd.embedded-0.1.0.oiplugin`（312,391 字节，SHA-256 `ce6a38fc2e296c6edeb3582cde255893da945bbf2d9c6d28dfd167e21440e5f9`）
  - Windows Agent：4,839,295 字节，SHA-256 `0f2e9cb72408642543fc964ed15b4617503f6e509bf4f8dc6d478db98c84605e`
  - Linux Agent：3,050,432 字节，SHA-256 `d8f64acb4349e0bdad3f0e26497ddb95ff179f9d30b47632b6e02d0e28b652e2`
  - `release-out/SHA256SUMS.txt` 已更新；插件包通过 `openidea-plugin check`。
- 尚未由用户逐项确认的硬件项：串口发送间隔压测、新工程生成后的真实 Flash/Debug 全流程、Flash J-Link 目标连接（此前 VTref/目标 attach 失败）、长时间浸泡；发布说明中不得宣称这些项已验证。


## P0 产品化 Sprint 2/3（U32–U41）

> 状态：以下功能均已实现并通过自动单测/门禁；涉及 J-Link、probe-rs、真实板卡和真实串口的最终验收必须由用户执行，未执行前不得视为硬件通过。

| ID | 需求 / 问题 | 实现 | 验证 / 状态 |
|---|---|---|---|
| U32 | Flash 不再依赖工程里的 `flash_jlink.py` 等脚本，同时不破坏已有工程 | 新增 Agent `flash.start`：J-Link Commander 生成临时脚本（`loadfile`/`loadbin` + erase/reset/run），probe-rs 使用 `download`（ELF/HEX/BIN、`--base-address`、verify/chip-erase/reset）；临时脚本在任务完成/取消/启动失败后清理；新增 `ProjectConfig.flash_backend` 默认 `command` 保留旧工程 `flash_cmd`，可选 `auto`/`jlink`/`probe-rs` | 自动：Agent flash 参数/脚本/临时文件清理单测、插件 native flash 参数/旧配置迁移/旧命令回退单测；手动真板：J-Link/probe-rs 各烧录一次（待用户） |
| U33 | 设备目标与内存布局选择 | Agent `device.list` 返回常用 Cortex-M 目标（内核/Flash/RAM）、best-effort 合并 `probe-rs chip list` 的名称、解析可选 probe-rs chip YAML（内存映射/内核）；Config 增加 Target profile 选择器/刷新目标，新工程向导可选择目标自动填充内核、设备/芯片、Flash/RAM（仍可手动覆盖） | 自动：设备目录/chip list/YAML 解析单测；手动：Config/向导选择目标填充字段（待用户） |
| U34 | 新工程生成后自动 Configure 与原生 Flash 配置 | 生成向导增加“Configure after creation”（默认勾选）；`op_scaffold` 写入配置并自动启动 Configure，CMake 输出仍在 Output 可见；根据所选设备/内存布局生成链接脚本/启动文件；自动设置 `debug_backend`、`flash_backend`、`flash_file`、`flash_address`，J-Link/probe-rs 均由 Agent 原生烧录；工程内不写调试脚本 | 自动：scaffold 模板/配置/CMake configure+build 单测；手动真板：空目录→生成→Configure/Build→Flash→Debug（待用户） |
| U35 | Watch 表达式求值 | Debug 页按需展开 Watch 区；表达式持久化于 `ProjectConfig.debug_watch`；Agent 使用 `-data-evaluate-expression`，暂停/每次 stop/切换栈帧自动刷新，错误表达式显示错误而不弹全局错误 | 自动：watch MI 解析/清理/通知单测；手动真板：暂停/切帧后表达式值正确（待用户） |
| U36 | 内存查看 | Debug 页按需展开 Memory 区，支持地址/长度与 PC/SP/0x08000000/0x20000000 快捷按钮；Agent 使用 `-data-read-memory-bytes`，限制最大 1 KB；UI 显示地址+十六进制+ASCII | 自动：memory MI 解析单测；手动真板：读取结果与预期一致（待用户） |
| U37 | 条件/日志/禁用断点 | `ProjectConfig.debug_breakpoint_meta` 按位置保存 `condition`/`log_message`/`enabled`（serde default 兼容旧配置）；Agent 使用 `-break-insert -c/-d` 并收集返回编号后用 `-break-commands N "silent" "printf ..." "continue"` 安装日志命令；Debug 列表支持勾选启用/禁用、内联编辑条件/日志；`● BP` 标记与列表共用同一保存列表 | 自动：breakpoint spec/日志命令/元数据清理/页面同步单测；手动真板：条件命中、日志输出、禁用生效（待用户） |
| U38 | Run to Cursor（临时断点） | 新增命令 `embedded.debug.run-to-cursor`（编辑器右键、`Ctrl+Alt+F10`/macOS `Meta+Alt+F10`，仅暂停时可用）；插件读取编辑器光标位置，Agent 先 `-break-insert -t`，成功返回后才 `-exec-continue`，插入失败不启动继续 | 自动：manifest/命令与暂停守卫单测；手动真板：在其它函数目标行命中并停住（待用户） |
| U39 | 反汇编 + 控制台噪声修复 | Debug 页按需展开 Disassembly（地址范围只读展示，范围上限 0x400）；Agent 使用 `-data-disassemble ... -- 0` 解析指令；默认使用当前 stop PC 作为起点；过滤 Windows 上无意义的 host CP1252 转换警告；启动/中间 stop 查询竞争保持既有修复 | 自动：disassembly MI 解析/编码警告过滤单测；手动真板：显示当前函数指令（待用户） |
| U40 | 构建体验与多产物 | Debug · target 增加“Build before Debug”（默认关）：构建成功→刷新 ELF 列表→再启动 Debug，失败/取消不启动并提示；Agent `project.inspect` 搜索 `compile_commands.json` 并在 Config 显示位置；`file.glob` 支持扩展名过滤；Config Flash 区增加 ELF/HEX/BIN 检测产物下拉与输入补全，构建完成后自动刷新 | 自动：配置/工作流/诊断解析（含中文路径）/编译数据库检测/扩展名过滤单测；手动：制造编译错误点击跳转、多产物选择、Build before Debug（待用户） |
| U41 | 工具链/探针提示补全 | `toolchain.detect` 增加 JLinkGDBServer 路径检测并在 Config 显示/提示缺失；保留 gdb/probe-rs 版本显示；native flash 选择 J-Link/probe-rs 时校验 device/chip 与 .bin 地址 | 自动：verify smoke/单测；手动：缺工具提示（待用户） |

| U42 | HC32F460 全系列目标包（外置） | 外置目标包 `targets/hc32f460/`：`target.json` + `HC32F460-Series.yaml`（probe-rs master，9 个型号、256K/512K Flash 算法）；Config/新工程向导选择目标后自动填 J-Link device `HC32F460xC`/`HC32F460xE`、probe-rs chip、内核与 Flash/RAM；Agent 按 chip 从外置包解析 `--chip-description-path`，显式 YAML 仍优先 | 自动：目标包加载/9 型号内存/J-Link 映射/YAML 解析/flash 参数单测；手动真板：新工程选 HC32F460KETA 后 J-Link/probe-rs Flash+Debug（待用户） |
| U43 | 外置目标包机制 + CIU32L0 系列（CIU32L051） | Agent 移除内置厂商 YAML，改为运行时扫描目标包目录（请求 `pack_dirs`、`OPENIDEA_EMBEDDED_TARGET_DIRS`、项目 `.openidea/embedded-targets`、用户 `%APPDATA%/openidea-embedded/targets` 或 `~/.config/openidea-embedded/targets`、Agent 可执行文件旁 `targets/`）；新增 `targets/ciu32l0/`（HED.CIU32L0xx_DFP 1.2.6，CIU32L051R8Tx/C8Tx/K8Ux/E8Mx + L040/L041/L061/L071，共 18 型号）；Config 显示已加载目标包，刷新目标即可新增家族，无需重编译；`update-local.ps1` 同步 `targets/` 到 Agent 旁 | 自动：外置包扫描/合并/覆盖/非法包告警/CIU32L051 内存与 Flash 参数单测；`verify.ps1` 通过；手动真板：新工程选 CIU32L051 后 J-Link/probe-rs Flash+Debug（待用户）；注：公开 HED 选型表未找到 CIU32L031（相近为 CIU32L030/CIU32F031） |

| U44 | 新建工程后 OpenIDEA 原生 Build 面板报 CMake Configure 错误 | 现象：插件 Output 里 Configure/Build/Flash/Debug 正常，但原生构建面板执行 `cmake -S . -B build`（默认 NMake，无 nmake/工具链）并显示 `Configuring incomplete`。根因：OpenIDEA 原生 CMake 集成默认不启用 `CMakePresets.json`，落回普通目录/默认生成器。修复：脚手架生成项目级 `.openidea/settings.toml`（`profiles=[]`, `enabledPresets=["Debug"]`, `activeProfile="Debug"`），让原生构建也执行 `cmake --preset Debug`；不生成 run.toml/调试脚本。 | 自动：scaffold 文件/配置单测 + preset configure/build 单测；手动：更新插件后新建工程，原生 Build 面板不再报错（待用户确认）；已有旧测试工程删除旧 `build/` 并补 `.openidea/settings.toml` 后重开 |

| U45 | probe-rs 调试报 `The chip 'HC32F460xE' was not found in the database` | 现象：配置 `debug_backend=probe-rs` 但 `probe_rs_chip` 保存成了 J-Link 器件名 `HC32F460xE`，probe-rs 需要 `HC32F460KETA`。修复：新工程同时保存 J-Link device 与 probe-rs chip（切换后端不丢）；插件启动 probe-rs 调试/烧录前通过已加载目标包把 J-Link 名/空 chip 映射为 probe-rs chip 并回写配置；Config 切换后端时也自动补全/纠正对应字段。 | 自动：scaffold 双字段保留单测、插件 probe-rs chip 映射/空值回退/配置回写单测；手动：旧配置 `HC32F460xE` 更新插件后点 probe-rs Debug 自动纠正为 `HC32F460KETA`，或 Config 重新选目标（待用户确认） |

### P0 收尾待用户验收清单

1. `pwsh -File scripts\update-local.ps1 -Build` 更新本机 Agent/插件并重启、重新授权。
2. 空目录：Generate minimal project → 选择目标 → Configure/Build 自动出现；分别用 J-Link/probe-rs Flash → Debug 到 main；确认工程目录无调试脚本。
3. 现有 SmartX/RTxx 工程：Flash 仍走原 `flash_cmd`（`flash_backend=command`），R03 不回归。
4. 暂停状态：Watch 表达式求值、内存读取、条件/日志/禁用断点、Run to Cursor、反汇编（J-Link 与 probe-rs 各一遍）。
5. 上一轮发布候选确认的串口压测/长时间浸泡/干净环境安装仍待用户执行。

- **P0 产品化增量（同版本 0.1.0 重新打包）**：已包含 WP2 设备目标 + Agent 原生 J-Link/probe-rs 烧录、WP3 Watch/内存/反汇编/条件/日志/禁用断点/Run to Cursor、WP4 Build-before-Debug/compile_commands/多产物；自动门禁全部通过。上述新增硬件/交互项尚未由用户验收，需完成本节下方 P0 收尾清单后再对外宣称硬件通过。

## 全局审查问题与修复计划（2026-12-26，U46–U60）

> 来源：对 `feat/p0-productization`（HEAD `6cf43e6`）的全局审查；执行顺序和验收见 `docs/REVIEW_REMEDIATION_PLAN.md`。除 U58（明确后移的后端抽象技术债）外，代码/文档/发布项已在 0.2.0 候选完成并通过纯软件门禁；涉及硬件/真串口/干净机器的最终回归仍需用户执行，未执行前不得标为硬件通过。

| ID | 问题 / 要求 | 修复方向 / 状态 | 验证方式 |
|---|---|---|---|
| U46 | 外置目标包未进入发布安装闭环；版本仍为 0.1.0，`verify.ps1` 硬编码旧包名，干净机器只装插件+Agent 时无 HC32F460/CIU32L0 目标包 | 已修复：版本统一 0.2.0；生成 `openidea-embedded-targets-0.2.0.zip`；README 安装步骤说明目标包路径；`verify.ps1` 动态读取版本并校验目标包/四类发布资产/SHA/私有路径 | 自动：`verify.ps1` 通过（含 zip/哈希/版本/签名包 check）；手动：干净机器安装 + 刷新目标（待用户） |
| U47 | 反汇编发送 `-data-disassemble -- 0`，但 `map_disassembly` 只解析扁平 `asm_insns`，真实 MI 嵌套输出可能为空 | 已修复：改用 mode 1（assembly-only 扁平列表），抽出 `disassemble_command` 并加命令/解析单测 | 自动：Agent 单测通过；手动：J-Link/probe-rs 暂停显示当前指令（待用户） |
| U48 | probe-rs 的 `to_main()`/`reset()` 仍发送已知会停在 `PC=0/__Vectors` 的 `monitor reset halt`，与启动路径/规格不一致 | 已修复：抽出 `reset_halt_commands(backend)`；J-Link 分开 reset+halt，probe-rs 用其支持的 `monitor reset halt`；启动 load 后仍保持 probe-rs attach-time reset-halt 路径；规格/README 同步 | 自动：`reset_halt_commands_are_backend_specific` 单测；手动：probe-rs Reset/Main 真板复测（待用户） |
| U49 | J-Link device → probe-rs chip 映射多对一，`find`/`find_map` 盲选第一个（`HC32F460xE` 会选 JETA 而非 KETA） | 已修复：目标包支持 `jlink_defaults`（HC32F460xE→KETA、xC→KCTA）；无默认时仅在唯一候选时自动映射，歧义保留原值；UI 与插件共用映射规则 | 自动：多 variant/默认/歧义单测通过；手动：旧配置映射验证（待用户） |
| U50 | 脚手架 probe-rs flash target 未传外部目标 `--chip-description-path`；J-Link 无对应 target，后端不对称 | 已修复：脚手架不再生成不完整/不可移植的 CMake flash target；新模式统一由 Agent 原生 flash 执行（带目标包 YAML 解析），并写清文档；配置 `flash_cmd` 留空 | 自动：scaffold 单测断言无 `probe-rs download`/flash target；手动：外部目标工程 Flash（待用户） |
| U51 | 串口读/写异常退出后 Agent 会话/线程未回收；插件收到 `serial.closed` 未关闭会话；前端 6 秒超时后插件 `serial_connecting` 可能卡住 | 已修复：Agent reader/writer 出错时置 stop 让对端线程退出，open 写线程失败回收读线程；插件收到 `serial.closed` 自动发 `serial.close` 清理；插件侧 6 秒超时复位并关闭迟到连接 | 自动：serial cleanup/timeout 插件单测、Agent 编译/单测通过；手动：真串口拔插/超时/重连（待用户） |
| U52 | 调试生命周期清理不完整：GDB 退出后 Server 可能残留；Stop 只杀直接进程；插件 sessions 只增不删；暂停态 Server 崩溃可能不触发轮询 | 已修复：GDB stdout 关闭时清理同会话 Server；Stop/GDB/Server 使用统一进程树清理（Windows taskkill /T，Unix 进程组）；AgentSession Drop 负责插件卸载清理；暂停态保持轮询，异常 exited 自动向 Agent 发 stop 释放会话（项目关闭回收仍依赖宿主卸载） | 自动：Agent/插件单测与 verify 通过；手动：Stop/异常退出无残留进程（待用户） |
| U53 | `job.output`/`debug.console` 低优先级队列静默丢行；Linux 取消仅 `kill -TERM` 直接 pid，不杀进程树 | 已修复：低优先级溢出通过 high lane 发送 `output.overflow` 并在 Output/日志提示；Unix 子进程独立进程组，取消/清理对进程组 TERM+KILL；Windows 保留 taskkill /T /F | 自动：`low_lane_overflow_is_reported_on_the_high_lane`、Windows cancel 测试、Linux cargo check；手动：Linux/WSL 取消构建（待用户） |
| U54 | `debug_startup_stop` 无条件置位且 halted/stopped 不清除，`run_to_main=false` 时初始 stop 可能被吞 | 已修复：仅 `debug_run_to_main` 时置位；halted/running/exited/idle 清除；失败复位；新增 `run_to_main=false` 测试 | 自动：`disabling_run_to_main_does_not_suppress_the_initial_stop` 通过；硬件回归待用户 |
| U55 | `toolchain.detect` 同步启动一次性 Agent、无超时并阻塞插件线程；J-Link 版本未真正检测 | 已修复：工具链检测复用持久 Agent 的异步 pending 通道；Agent 每个 tool 探测 5 秒超时；J-Link 检测仅报告路径（不再虚假宣称已查询版本，版本查询仍留启动时） | 自动：持久 Agent pending 单测、verify；手动：检测期间 UI 不阻塞（待用户） |
| U56 | probe-rs flash 将 `reset`/`run` 合并成 `--reset`，与配置语义不一致 | 已修复：明确 probe-rs 仅有一个合并 `--reset` 能力，Agent 映射 + 四组合参数单测；插件启动时提示、Config 文案说明；J-Link 保持独立 reset/run | 自动：flash reset/run 组合单测通过；手动：真板验证（待用户） |
| U57 | 目标包 schema 未校验、缺字段 variant 仍可选、跨包同名冲突、`probeRsChip` 覆写后 YAML 解析不匹配、单 Flash/RAM 模型限制 | 已修复（校验部分）：schema=1/2 校验、core/Flash/RAM 必填与范围溢出校验、pack 内重复 variant 拒绝、跨包同名忽略并告警、`jlink_defaults` variant 校验、`resolve_probe_rs_chip_yaml` 同时匹配 `name`/`probeRsChip`；单 Flash/RAM 模型限制已由 U73 schema 2 区域模型解决 | 自动：非法包/缺字段/重复/覆写 chip/默认映射/多区域单测通过 |
| U58 | 后端差异集中在 `if backend ==` 分支，扩展到 OpenOCD/ST-Link 成本高 | 已修复：新增 `FlashBackend`/`DebugBackend` trait 与 J-Link/probe-rs 实现及工厂；调试启动参数、默认端口、就绪检测（TCP 探测 vs probe-rs 日志）、reset/halt 命令、预烧录、GDB load 与 `halt` 回退命令均由后端实现提供；调试循环中的 `if backend ==` 分支已移除，新增后端只需增加实现与工厂映射 | 自动：Agent 57 测试（含后端策略矩阵、工厂拒绝未知后端、服务端参数回环/芯片解析）、`verify.ps1` 通过；真机行为回归待用户 |
| U59 | 含本机私有工具路径；WS relay 死代码/依赖和过期权限提示；未使用字段/函数/依赖 warning | 已修复：移除本机私有工具路径与脚本私有默认路径；删除 Agent `ws.rs`、插件 WS 死路径及 `futures-util`/`tokio-tungstenite` 依赖；清理未使用字段/函数/`thiserror`；`update-local.ps1` 删除过期 events/net 提示 | 自动：`verify.ps1` 私有路径扫描、`cargo check` 0 源码 warning；无 WS 依赖 |
| U60 | 根 README/VERIFICATION/SPEC/PRODUCTIZATION/IMPLEMENTATION_PLAN 过期或状态矛盾；版本/哈希/registry/PUBLISHING/发布资产未收口 | 已修复：README 中英文同步功能/安装/协议/测试/限制；VERIFICATION 标记历史表说明并更新 U 项；SPEC/PLAN/PUBLISHING/registry 更新；统一版本 0.2.0；重建 Windows/Linux Agent、插件 wasm、签名包、目标包 zip 与 SHA256SUMS；签名包 check 通过 | 自动：`verify.ps1` 全部通过（含签名 check/资产哈希/文档检查）；手动：干净机器验收（待用户） |
| U61 | probe-rs 调试仍报 `The chip 'HC32F460xE' was not found in the database`：U45 映射只在插件已加载 device.list 时生效，旧配置/目标列表未返回时仍把 J-Link 别名传给 probe-rs | 已修复：Agent 在 `debug.start`/`flash.start` 前通过外置目标包统一解析 chip（支持 variant 名、`probeRsChip`、`jlink_defaults`、唯一 `jlinkDevice` 匹配，歧义报错）；插件额外传 `device` 兜底并在 device.list 返回后自动纠正 `probe_rs_chip`；补 Agent 别名解析与 flash 别名单测 | 自动：51 Agent 测试/55 插件测试、verify 通过；用户已确认 probe-rs/J-Link 均可进入调试（2026-12-26） |
| U62 | probe-rs 可以进入调试但加载后未停在 `main`，而是运行到 `Default_Handler`（`debug_load=true` 且 GDB `load` 后未重新建立 reset-halt 状态，SP/PC/VTOR 仍为旧固件状态导致 HardFault；旧实现跳过 probe-rs 的 `monitor reset halt`，因为会停在 `PC=0`） | 已修复：probe-rs 在 `load=true && reset_halt=true` 时，Agent 启动 GDB 前先执行 Agent 原生 `probe-rs download`（复用目标包 YAML 解析与校验，180s 超时），随后新起 GDB server 仍使用 `--reset-halt` 确保从新固件复位状态运行；`tbreak main` + continue 复用该干净状态。J-Link 继续走 GDB `load` + 重新 reset/halt | 自动：`probe_rs_preflashes_instead_of_using_gdb_load_with_reset_halt` 与 51 Agent 测试/verify 通过；用户已确认 probe-rs/J-Link 均可调试且停在 main（2026-12-26） |
| U63 | J-Link 原生烧录报 `failed to start JLink.exe: program not found`（新工程/配置未显式填写 jlink_gdbserver 时，Agent 只回退 PATH 上的 JLink.exe；SEGGER 安装目录不在 PATH） | 已修复：`find_jlink_install_dir` 通过环境变量、SEGGER Windows 注册表 `SOFTWARE\SEGGER\J-Link\InstallPath`（HKLM/HKCU 及 WOW6432Node）与标准安装目录通用探测；`find_jlink_gdbserver` 与 `flash::jlink_commander` 优先使用显式路径/同目录 JLink.exe，其次自动探测目录，找不到带路径的 exe 时给出可操作错误 | 自动：52 Agent 测试/verify 通过；用户已确认 J-Link Flash/调试可用（2026-12-26） |
| U64 | 串口响应慢、发送后有时 1–3 秒才显示回传（日志 `serial first reply 850/1501/1299/2945 ms`，且无 `serial RX drain lag`，说明延迟在发送节流/轮询链路） | 已修复：Agent 发送线程仅对连续排队命令做 gap/idle 节流，空闲后单条命令立即写入（超 100ms 记录队列延迟）；页面串口轮询从 `requestAnimationFrame` 改为稳定 `setTimeout`（20ms 快轮询/60ms 空闲），避开窗口遮挡/不重绘时 rAF 暂停；`serial.tick` 不再反复重新调度宿主 250ms 定时器，减少调度抖动；补 `only_back_to_back_writes_are_paced` 单测 | 自动：52 Agent 测试/55 插件测试、`verify.ps1` 通过；用户已确认串口不再慢（2026-12-26） |
| U65 | 去掉节流后日志仍显示 `serial write delayed 4788 ms (queue/pace 0 ms, bytes 12)`：耗时发生在 `SerialPort::flush()`（Windows 映射为 `FlushFileBuffers`），部分 USB-serial 驱动会阻塞数秒；其它串口工具只 WriteFile 所以不慢 | 已修复：移除 `port.flush()`，只调用 `write_all` 将字节交给驱动；延迟日志拆分 `queue/pace` 与 `write` 耗时便于继续诊断；保持连续排队命令节流与页面轮询优化 | 自动：52 Agent 测试/55 插件测试、verify 通过；用户已确认串口不再慢（2026-12-26） |
| U66 | 去掉 flush 后 `write_all` 仍偶发阻塞 214–3718 ms（`queue/pace 0 ms, write 214..3718 ms`）：`try_clone()` 后 COM 句柄未可靠继承 `COMMTIMEOUTS`，读线程同步 `ReadFile` 持有串口文件对象，写线程 `WriteFile` 被阻塞到下一次 RX 到达；其它串口工具使用合理超时/异步 I/O 所以不慢 | 已修复：创建读/写 clone 后分别显式 `set_timeout(50ms)`（打开前也设置）；读线程改为先 `bytes_to_read()` 判断，无数据时 1ms 退避、不发起挂起的同步 `ReadFile`，有数据才读，彻底避免阻塞写线程；`Ok(0)` 同样退避；继续保留 write 耗时日志便于复核 | 自动：52 Agent 测试/55 插件测试、verify 通过；用户已确认串口不慢（2026-12-26） |

| U67 | 上架审查：`build_command` 先替换 `{preset}` 再拆分命令参数，工程 `CMakePresets.json` 中带空格/引号的 preset 名可改变实际 CMake 参数（命令注入） | 已修复：`build_command` 先按模板拆分 argv 再逐参数替换；`substitute` 改为单次扫描，替换值不会被再次展开；默认 preset/build/rebuild/clean/flash 命令与含空格/引号 preset 名单测 | 自动：插件 57 测试（含 `preset_names_with_spaces_and_quotes_stay_one_argument`/`substituted_values_are_not_expanded_again`）、verify 通过；维护者复审通过（PR #1123 已合并，2026-12-26） |
| U68 | 上架审查：J-Link 原生烧录脚本把 ELF/BIN 路径和 device 直接写入逐行 Commander 命令文件，换行/引号可注入额外 J-Link 命令 | 已修复：`validate_jlink_token` 拒绝路径和 device 中的换行、控制字符及 `"` 分隔符，生成临时脚本前校验；`jlink_script` 返回校验错误；补安全字段与 device 注入单测 | 自动：Agent 53 测试（含 `jlink_rejects_unsafe_artifact_path_and_device_fields`）、verify 通过；维护者复审通过（PR #1123 已合并，2026-12-26） |
| U69 | 上架复审：J-Link 调试启动 `JLinkGDBServerCL` 未显式限制监听地址，SEGGER 在 Linux/macOS 默认监听所有网卡；同网段其他机器可连接 GDB 端口控制目标板 | 已修复：抽出 `jlink_gdbserver_args` 并在 J-Link 参数中显式加入 `-LocalhostOnly 1`（与 Agent 自身连接 `127.0.0.1` 对齐）；补 `jlink_gdbserver_binds_to_loopback_only` 回归测试 | 自动：Agent 54 测试、verify 通过；维护者复审通过（PR #1123 已合并，2026-12-26） |
| U70 | Windows OpenIDEA 0.1.63（WebView2）中把 Embedded 工具窗口切到 Float/Window 后页面无法获取串口/配置等内容；Linux（WebKitGTK）正常 | 根因：WebView2 对 `window.open()` popup 中跨域 iframe 子资源不触发 `WebResourceRequested`，`shared.js`/`shared.css` 走真实网络 404，页面脚本不初始化；已提交上游 issue #14271，修复 PR #14372 已合入 OpenIDEA main（Windows + detached 时改用 127.0.0.1 token 本地服务），等待 OpenIDEA 新版本发布后复测 | 自动：上游 7 后端/28 前端测试与 Windows 实机截图；本插件待包含 PR #14372 的 OpenIDEA 版本在 Windows 复测 Float/Window 并更新文档 |
| U71 | 发版流程依赖手工同步版本号、构建、WSL 签名打包、目标包 zip、SHA256SUMS 与 registry 草稿，步骤多且容易遗漏 | 已修复：新增 `scripts/release.ps1`，自动校验工作区并更新 `Cargo.toml`/`plugin/Cargo.toml`/`plugin/plugin.toml`/`plugin/Cargo.lock`/README/SPECIFICATION 当前版本引用；运行 Agent/插件测试并构建 Windows Agent、插件 wasm、WSL Linux Agent；通过 WSL `openidea-plugin` 签名打包并 `check`；生成 targets zip、`SHA256SUMS.txt`、registry 草稿并可调用 `verify.ps1`；支持 `-ReleaseDir` 演练、`-SkipLinux`、`-SkipVerify`、`-PluginCliGz`、`-AllowDirty` | 自动：`verify.ps1` 语法解析与关键步骤/CI 门禁检查；手动：临时目录端到端演练（0.2.2 的 Windows/Linux Agent、签名包 `check` 通过、zip 条目与 SHA256SUMS 一致）；临时仓库版本号 0.2.2→9.9.9 更新验证通过 |
| U72 | CI 缺少依赖安全审计，`Cargo.lock` 中的已知漏洞不会自动发现 | 已修复：`.github/workflows/ci.yml` 新增 `Dependency audit (RustSec)` job，使用 `taiki-e/install-action` 安装 `cargo-audit`，分别审计根 `Cargo.lock` 与 `plugin/Cargo.lock`；本地安装 `cargo-audit` 时 `verify.ps1` 追加同样检查；同时在 CI 中固定 `--locked` 构建并验证插件 lockfile 的官方 SDK git 来源（U67–U69 后首轮 CI 发现并修复了 lockfile 与 Linux 单测的移植性问题） | 自动：CI `Dependency audit (RustSec)` job 首轮通过（run 52239881020，4 个 job 全绿）；`verify.ps1` 门禁检查通过 |
| U73 | 目标包 schema 1 只支持单 Flash + 单 RAM，多 bank / 非连续 RAM 家族无法表达；probe-rs YAML 的多区域内存被丢弃 | 已修复：新增 schema 2 的 `flashRegions`/`ramRegions` 模型（`start`/`size`/可选 `name`），schema 1 保持兼容；目标输出始终带规范区域数组且标量字段镜像 region 0；校验非空、地址溢出、同类型区域重叠、标量/region 0 冲突、schema 1 禁用区域数组；YAML 多区域（`IROM1`/`IROM2`、`IRAM1`/`IRAM2` 等）自动展开（HC32F460 实测 2 Flash + 2 RAM） | 自动：Agent `schema2_pack_supports_multi_region_flash_and_ram`、`parses_generated_yaml_variant_memory_and_core`、非法区域/重叠/冲突校验测试通过；`verify.ps1` 通过 |
| U74 | 缺少无硬件的调试/串口/长任务端到端自动化压测，关键交互只在真机路径覆盖 | 已修复：新增 `agent/examples/sim_debug_tool.rs` 与 `scripts/stress_agent.py` 的 `sim-debug`（伪 probe-rs attach/预烧录、伪 J-Link GDB Server、伪 GDB/MI，覆盖启动/查询/断点/继续/halt/读内存/反汇编/停止与辅助进程清理）和 `job-cancel`（父子进程树取消、仅一次 cancelled 退出）；新增串口环形缓冲高吞吐模拟单测；`verify.ps1` 与 CI 新增 hardware-free stress job | 自动：`verify.ps1` 全通过（sim-debug 每轮 3 场景 + job-cancel 2 轮 + 57 Agent 测试）；CI 全绿（run 52243011688，5 个 job 含 `Simulated integration stress` Linux 实跑） |
| U75 | `job.cancel` 与进程自然退出存在竞态：`run_job` 可在取消前发送 `job.exit cancelled:false`，导致同一任务出现重复/先后矛盾的 `job.exit`；且取消流程必须先杀进程树再 abort 任务，否则 Windows 下 `taskkill /T` 会找不到已脱离的父进程而遗留子进程 | 已修复：`JobEntry` 共享 `exit_claimed: AtomicBool`，取消先原子 claim 再杀进程树/abort，`run_job` 仅在 claim 成功时发送正常退出；`cancel` 返回实际是否 claim 成功；`cancel_all` 同样先 kill 进程树再 abort | 自动：`stress_agent.py job-cancel` 2 轮通过（子进程已退出、仅一次 cancelled job.exit）；`verify.ps1` 全通过 |
| U76 | 工具链检测只覆盖 ARM（`arm-none-eabi-gcc`/`gdb`）；RISC-V 工具链需要手工填写且检测结果不显示，RISC-V probe-rs YAML 的 core 类型（`type: riscv`）未映射；无 CMakePresets/RISC-V 工程使用门槛高 | 已修复（RISC-V 工具链检测/调试辅助）：`toolchain.detect` 新增 `riscvGcc`/`riscvGdb`（依次探测 `riscv-none-elf`、`riscv-none-embed`、`riscv64/32-unknown-elf`、`riscv32/64-esp-elf`，GDB 优先匹配已发现 GCC 前缀），返回 `armReady`/`riscvReady`/`ready`；工作台显示 ARM/RISC-V GCC/GDB 结果；ARM GDB 缺失且当前 GDB 仍为空/默认 `arm-none-eabi-gdb` 时自动采用检测到的 RISC-V GDB（显式路径/ARM GDB 存在时不覆盖）；`parse_chip_yaml_for` 将 `riscv`/`rv32*`/`rv64*` 映射为 `core=riscv`；更新 GDB placeholder 与文档。构建命令仍由用户在 Config 手工配置（支持 `{build_dir}`/`{preset}`）；无 RISC-V 脚手架/内置目标包/寄存器名称，真机未验收 | 自动：Agent 59 测试（RISC-V 候选列表、YAML core/区域解析）、插件 59 测试（GDB 自动回退与保留显式/ARM 路径）、`verify.ps1` 通过；真机烧录/调试验收待用户 |
| U77 | 未检测到 Preset 时 Preset 只能下拉不能手填；Config 的 Target profile 只能从列表点选，RISC-V 目标/芯片只能另找字段手填；且选择目标后 `saveConfig()` 从 DOM 重新收集会覆盖刚设置的设备/芯片字段，导致目标选择不生效 | 已修复：Preset 改为可编辑输入框 + datalist（检测到的预设可选，手填值可保存并被 `{preset}` 在命令/ELF 规则中引用；顶部快捷 Preset 下拉同步当前值）；Target profile 改为可编辑输入框 + datalist（内置/外置目标别名及 probe-rs chip 列表；匹配已知目标时填充 J-Link device/probe-rs chip/YAML，未知字符串作为手动目标/芯片名同时写入 device/chip；新增 `target_profile` 配置持久化与 sanitize）；目标选择直接提交修改后的 config 并刷新 UI，避免 DOM 旧值覆盖 | 自动：插件 65 测试（含 `target_profile` sanitize 与工具链提示）、workbench 233 ids + `node --check`、`verify.ps1` 门禁；UI 交互（选择/手填目标、手填 preset 引用）待用户实机确认 |
| U78 | 0.2.3 版本升级时 `release.ps1` 未同步根 `Cargo.lock` 中 workspace 包（`openidea-embedded-agent` / `embedded-protocol`）版本，导致后续 `--locked` 构建失败 | 已修复：`release.ps1` 升级版本时同时更新根 `Cargo.lock` 两个 workspace 包版本；`verify.ps1` 增加根/插件 lockfile 版本与 `plugin.toml` 一致性检查 | 自动：重跑 `release.ps1 -Version 0.2.3` 完成 Windows/Linux Agent、wasm、签名包、targets zip、SHA256SUMS、registry 草稿与 `verify.ps1` 全部通过 |
| U79 | 缺少显式工具链选择：ARM/RISC-V 共存或多套 ARM 工具链安装时无法表达工程使用哪套；GDB 自动选择只在 ARM GDB 缺失时触发，且检测只返回 PATH 上第一个 ARM GCC | 已实现（仅本机验证，未发布市场）：`toolchain.detect` 扫描有效 PATH（含 Windows 注册表 PATH）枚举所有 ARM/RISC-V GCC 及同目录 GDB/版本到 `toolchains[]`；Config 新增 `toolchain_family`（`auto/arm/riscv/custom`）与 `toolchain_gcc`（可下拉选检测候选或手填路径）；插件按 family/GCC 匹配检测候选并自动填入 GCC/GDB（仅更新空值/ARM 默认值/此前自动填入的检测路径，保留显式自定义路径，Custom family 不改动）；`config.save` 使用最近一次检测结果重新应用选择；构建命令新增 `{cc}` 占位符；多 ARM 场景通过选择/手填 GCC 候选匹配同目录 GDB；不新增全局架构/CPU 下拉（CPU 由 CMake 与目标配置负责） | 自动：Agent 68 测试（工具链多候选扫描与去重）、插件 65 测试（family 切换、多 ARM 候选、显式路径保留、sibling GDB、`{cc}` 替换）、workbench 233 ids + `node --check`、无头浏览器 45 项、`verify.ps1` 全部通过；本机 OpenIDEA UI 交互待验证（未提交市场） |
| U80 | 0.2.3 的 Preset 只能保留一个字符串：输入新预设名会覆盖旧值，无法累积多个手动预设名后再选择 | 已实现（仅本机验证，未发布市场）：`ProjectConfig` 新增 `saved_presets`（trim/去重/最多 32 个，每项 ≤128 字符）；Config Preset 支持输入后按 Enter 或点“＋ 保存预设”累积手动预设（与检测预设同名时不重复保存），顶部 Preset 下拉、输入 datalist 与“已保存预设”可点击标签均可选择当前预设（标签支持 × 移除）；始终只保留一个当前 `preset`，`{preset}` 引用当前选定值；切换当前预设仍触发 ELF/产物重新匹配 | 自动：插件 65 测试（含 `saved_presets` sanitize 去重）、workbench 233 ids + `node --check`、`verify.ps1` 全部通过；本机 UI 多预设输入/切换待用户验证（未提交市场） |
| U81 | Config 页四个分组纵向铺开、与顶部 Config/Debug/Output 标签风格不一致，宽屏/窄屏都难快速定位；顶部标签顺序为 Output/Debug/Config，Config 不在最前 | 已实现（仅本机验证，未发布市场）：Config 内部改为左侧竖排标签栏（Preset / Build / Flash / Debug）+ 右侧内容区，Toolchain 与 Probe/Toolchain 归入 Build 页，Debug backend/target 与 Advanced 归入 Debug 页；顶部标签顺序改为 Config / Debug / Output（Config 第一并作为默认页），保留原有全部字段 id/自动化行为 | 自动：workbench 233 ids 平衡校验 + `node --check`、`verify.ps1` 全部通过；本机 UI 布局与交互待用户验证（未提交市场） |
| U83 | 0.2.4 体验收口（P0/P1）：标签化后的文案/视觉细节、Preset 多值边界、Toolchain 提示、前端交互自动化验证；以及 RISC-V 寄存器/SP 适配、Target 多区域与警告展示、构建/烧录便利项、Config 记忆/清除 | 已实现（仅本机验证，未发布市场）：Flash 文案改指 Debug tab、重复标题调整、窄屏响应式、长提示折叠；Preset 保存去重/上限 32 提示/移除当前提示/清空；Toolchain 多家族提示/恢复自动工具链/生效摘要/GCC-GDB-G++ 占位符；Target 多区域摘要/完整 warnings/清除；GDB 恢复默认；Flash 探针检测按钮；记住上次 Config 子标签；新增无头浏览器 UI 冒烟测试（真实 DOM 交互，U84/U85–U89 扩充至 45 项）；Debug 查询 GDB 寄存器名称并在寄存器面板显示、SP 按钮按名称 `sp` 而非 ARM r13 | 自动：Agent 68 测试、插件 65 测试、`scripts/ui_smoke.mjs` 45 项（Edge/Chrome 无头）通过、workbench 233 ids、`verify.ps1` 全部通过；本机 OpenIDEA 实机 UI 与 RISC-V 真机仍待用户验证（未提交市场） |
| U82 | Config 页每个字段的标签都在输入/选择框上方，纵向占用大；输入/选择控件需要统一左对齐 | 已实现（仅本机验证，未发布市场）：Config 字段改为两列网格（标签在左，输入/选择控件在右且占满剩余宽度），输入/下拉文字统一左对齐；Protocol/Speed/Port 与 Advanced 行内字段改为横向标签+控件；保持原有字段 id 与逻辑不变 | 自动：workbench 233 ids + `node --check`、`verify.ps1` 全部通过；本机 UI 视觉/交互待用户验证（未提交市场） |
| U84 | 串口发送间隔（Serial TX gap）与 RX 静默等待（Wait for RX idle）放在 Config → Debug → Advanced，与串口面板分离；串口配置不完整，特殊设备无法设置数据位/校验/停止位/流控/DTR/RTS | 已实现（仅本机验证，未发布市场）：把 TX 间隔/RX 空闲移入串口面板“⚙ 参数”折叠区并从 Config 移除；串口面板新增数据位（5/6/7/8）、校验（None/Even/Odd，serialport 驱动不支持 Mark/Space）、停止位（1/2）、流控（None/Software XON-XOFF/Hardware RTS-CTS）、DTR/RTS 开关（硬件流控时 RTS 由驱动接管并禁用开关）、当前格式与适用场景提示（默认 8N1，7E1/7O1、DTR/RTS 自动复位/下载电路）；线路参数持久化到 `ProjectConfig` 并 sanitize/旧配置默认 8N1；`serial.connect` 把全部参数传给插件，`serial.open` 传给 Agent；Agent 应用数据位/校验/停止位/流控/`dtr_on_open` 并尽力设置 DTR/RTS（驱动不支持时返回 warnings 而非打开失败），插件/页面状态显示 `8N1` 等格式并提示 warnings；无头 UI 测试覆盖串口面板位置/保存/流控禁用 RTS/连接载荷/状态格式 | 自动：Agent 68 测试、插件 65 测试、`scripts/ui_smoke.mjs` 45 项、workbench 233 ids、`verify.ps1` 全部通过；真实串口 5/6/7/8 数据位、校验、停止位、硬件/软件流控、DTR/RTS 与特殊板卡待用户实机验证（未提交市场） |
| U85 | P2：缺少 ELF 内存占用视图，只能依赖外部 size/nm 工具查看 Flash/RAM 与符号占用 | 已实现（仅本机验证，未发布市场）：Agent 新增纯 Rust `memory.analyze`（解析 ELF32/ELF64、大小端、节头/section flags/符号表，返回 Flash/RAM/text/data/bss 汇总、按地址排序的已分配 sections、最大 40 个符号；无外部工具依赖，64 MiB 上限，拒绝 `..` 路径）；插件新增 `memory.analyze` 请求（使用当前 ELF/首选产物）、状态缓存与 `memoryReport` 消息；Config 新增左侧 **Tools** 标签页，显示汇总卡片、sections 表（含占比条）与最大符号表，并支持重新分析/错误提示 | 自动：Agent 68 测试（合成 ELF32 `.text/.rodata/.data/.bss` + 符号/汇总/非法文件 + `file.read`）；插件 65 测试；`scripts/ui_smoke.mjs` 45 项（Tools 标签、分析按钮、memoryReport 渲染）；`verify.ps1` 全部通过；真实工程 ELF（ARM/RISC-V/大 ELF）与 `size` 对照待用户抽检（未提交市场） |
| U86 | P2：未集成 Cppcheck/clang-tidy 静态分析；Build/Output 只有编译诊断 | 已实现（仅本机验证，未发布市场）：`ProjectConfig` 新增可选 `analyze_cmd`（默认空）；Config → Tools 提供 Analyze 命令输入与“运行分析”按钮（空命令隐藏按钮），`analyze.run` 复用 Agent job/取消/诊断解析链路，GCC 风格诊断进入 Output 可点击；`toolchain.detect` 增加 `cppcheck` / `clang-tidy` 探测并在检测结果中显示 | 自动：Agent 68 测试、插件 65 测试、`scripts/ui_smoke.mjs` 45 项（保存 analyze_cmd、按钮显示、发送 analyze.run）；`verify.ps1` 全部通过；真实 Cppcheck/clang-tidy 输出与 Windows 路径待用户验证（未提交市场） |
| U87 | P1/计划外：串口端口列表只有端口名/kind，缺少 USB VID/PID/厂商/序列号；发送框无历史；USB-CDC 意外断线后需手动重连 | 已实现（仅本机验证，未发布市场）：Agent `serial.list` 对 USB 端口返回 `vid/pid/serialNumber/manufacturer/product`；串口面板显示所选端口详情与 option title；发送框支持 ↑/↓ 历史（会话内最多 50 条，保留草稿，Enter/Shift+Enter 行为不变）；Config 新增 `serial_auto_reconnect`（默认关），串口“⚙ 参数”新增“断线重连”，意外断线最多自动重试 5 次（1–5 s 退避），手动断开不重连；自动重连状态在状态栏显示 | 自动：Agent 68 测试（USB 元数据）、插件 65 测试、`scripts/ui_smoke.mjs` 45 项（端口信息、发送历史、自动重连配置与触发提示）；`verify.ps1` 全部通过；真实 USB 串口 VID/PID 与拔插/USB-CDC 复位重连待用户实机验证（未提交市场） |
| U88 | 计划外：常用命令只保存在单工程配置中，无法导出/导入到其他工程或备份 | 已实现（仅本机验证，未发布市场）：格式 `{format:"openidea-embedded-quick-commands",version:1,commands:[{name,text,ending}]}`；第 1 轮“导出”把 sanitize 后的 JSON 写入插件目录 `embedded-serial-quick-commands.json` 并在编辑器打开；第 2 轮“导入”通过宿主文件选择器选取 JSON，由 Agent `file.read`（1 MiB 上限）读取解析，文件选择器不可用时回退到粘贴 JSON 输入框；导入按 text+ending 去重合并、幂等、总数上限 64，结果提示 added/skipped/total；非法 JSON/格式/版本给出错误 | 自动：插件 65 测试（导出/合并/去重/上限/非法输入与裸数组兼容）、Agent 68 测试（`file.read` 文本与限制）、`scripts/ui_smoke.mjs` 45 项（添加常用命令、导出 payload、导入请求）；`verify.ps1` 全部通过；真实文件选择器对话框与编辑器打开待用户实机验证（未提交市场） |
| U89 | P2：新工程脚手架仅支持 Cortex-M；`onb-core` 无 RISC-V 选项 | 已实现（仅本机验证，未发布市场）：`scaffold::plan` 识别 `riscv`/`rv32*`/`rv64*` 核心，生成通用 RISC-V CMake 工程（RV32IMAC/ilp32，rv64 用 rv64imac/lp64）：`cmake/riscv-gcc.cmake` 自动在常见 RISC-V GCC 前缀中 `find_program` 并派生 g++/ar/objcopy/size，RISC-V `_start` 启动代码（gp/sp、.data 拷贝、.bss 清零、call main）、`ENTRY(_start)` 链接脚本、CMakePresets/README；引导页 Core 增加 RISC-V (RV32IMAC)，op_scaffold 写入 `toolchain_family=riscv` 并应用已有工具链检测结果 | 自动：插件 65 测试（`generates_riscv_minimal_project`：生成文件/架构 flags/链接脚本/启动代码/无 ARM 工具链文件）；`scripts/ui_smoke.mjs` 45 项（RISC-V 选项）；`verify.ps1` 全部通过；本机真实 RISC-V GCC 构建/烧录/调试与具体板卡内存布局待用户验证（未提交市场） |
| U90 | 文档范围收口：P2/P3 剩余项（Keil/IAR 导入、模板/板卡库、Live Watch、完整 Map/Callgraph/栈用量/单元测试运行器、OpenOCD/ST-Link/PyOCD、多工程 workspace、MCP、8051/MIPS 等）暂不实现，但须保留在文档中并明确标注 | 已更新（文档决策，无代码改动）：`docs/SPECIFICATION.md` 3.2/3.3、`docs/PRODUCTIZATION_PLAN.md` P1/P2 与“P2/P3 当前状态”、`docs/VERIFICATION.md` EIDE 对照与本节、`README.md`/`README.zh-CN.md`、`plugin/README*.md` 均明确列出“暂不实现（保留文档，后续可由 AI/贡献者实现）”；同时修正过期描述（S02 节流设置位置、默认 60ms、RISC-V 脚手架/寄存器名、本机 0.2.4 与已发布 0.2.3 的版本说明） | 自动：`scripts/verify.ps1` 新增“Deferred scope documented”检查（核对 U90 与中英文“暂不实现/Intentionally deferred”标记）并全部通过 |
| U91 | 仍存在硬编码：Agent `device.rs` 内置 14 个 MCU 兜底表；插件 WASM `scaffold.rs` 硬编码 Cortex-M/RISC-V 工程模板、Core 下拉选项写死，新增芯片/模板需改代码重编译 | 已实现（仅本机验证，未发布市场）：Agent 删除 `catalog()` 及内置 target 函数，14 项迁到普通外部包 `targets/base/target.json`（schema 2 variants[]），`device.list` 只扫描外部 `targets/<id>/` 包 + 运行时 `probe-rs chip list`；新增 Agent `template.rs` / `template.list` 通用扫描并读取外部 `templates/<id>/template.json` + 文件（支持 `template_dirs`/`OPENIDEA_EMBEDDED_TEMPLATE_DIRS`/项目 `.openidea/embedded-templates`/用户目录/Agent 旁 `templates/`，拒绝 `..`/绝对路径，单文件 2 MiB、整包 8 MiB 上限）；插件删除硬编码工程模板与 Core 列表，新增 `scaffold::plan_from_template` 通用单次 `{{placeholder}}` 渲染、路径/内存/模板校验，并由插件统一补写 `.openidea/settings.toml`（模板包不再包含该文件）；新增 `templates/README.md` 及 `generic-cortex-m`、`generic-riscv32`、`generic-riscv64` 外部模板包；引导页新增动态 Template/Core 选择与“刷新”，创建时发送 `templateId`；`update-local.ps1` 同步 templates，release 增加 `openidea-embedded-templates-<version>.zip`；文档记录“通用外置模板已实现，板卡/RTOS 示例库与在线模板市场仍暂不实现” | 自动：Agent 68 测试（模板扫描/非法路径/重复 id/仓库模板加载、外置 base 包、无内置 catalog）、插件 65 测试（外部 Cortex-M/RISC-V 模板渲染、未知占位符/路径/内存校验、外部模板 CMake configure+build 测试）、`scripts/ui_smoke.mjs` 45 项（动态模板/Core 选项与 `project.scaffold.templateId`）、`verify.ps1` 新增外部化 wiring 检查；真实板卡/模板自定义仍需用户验证（未提交市场） |
| U92 | UI 信息架构与语言混杂：Build 页混合 Toolchain、Probe、重新检测、目标刷新与插件维护按钮；界面中英文混杂；“串口：右侧”位置选择器放在主标签栏而非串口栏 | 已实现（仅本机验证，未发布市场）：按用途拆分配置入口——Preset 页放“重新检测工程”与检测信息（含检出根目录），Build 页仅保留 Build commands 与 Toolchain（family/GCC、检测工具链、恢复自动、toolchain-out 日志），Debug 页放目标/设备刷新（Refresh targets），Tools 页新增 Maintenance & diagnostics（Permissions / Reload / Diagnostics）；串口位置选择器移入串口栏 `#serial-bar`，选项改为 `Right / Bottom / Tab`；整个工作台页面及插件加载提示统一为英文（`plugin/web/workbench.html`、`plugin/src/lib.rs` 用户可见消息、`plugin/README.md` 同步 `⚙ Settings`），README.zh-CN 保持中文文档 | 自动：`scripts/ui_smoke.mjs` 50 项（新增 Preset/Build/Debug/Tools 入口归属与串口栏位置选择器断言，Edge 无头通过）、workbench 233 ids + `node --check`、插件 65 测试、`verify.ps1` 新增英文/布局门禁；本机 OpenIDEA 实机 UI 待用户验证（未提交市场） |
| U93 | 安装时需要分别下载 Agent、targets zip、templates zip、`.oiplugin`，缺少一次下载解压到一个目录即可使用的组合安装包 | 已实现（仅本机验证，未发布市场）：`scripts/release.ps1` 新增组合包 `openidea-embedded-bundle-<version>-windows-x64.zip` 与 `-linux-x64.zip`，包内平铺 Agent 可执行文件、`wjsxgd.embedded-<version>.oiplugin`、`targets/`、`templates/` 与 `INSTALL.md`（由 `docs/BUNDLE_INSTALL.md` 提供安装/权限/刷新步骤）；组合包纳入 `SHA256SUMS.txt`；README / README.zh-CN / PUBLISHING 说明组合包优先与单独资产保留；`verify.ps1` 增加 `docs/BUNDLE_INSTALL.md`/README 引导与 release-out 组合包条目完整性检查 | 自动：`scripts/release.ps1` 临时目录重建生成 Windows/Linux 组合包并通过 `verify.ps1`（含组合包条目/说明检查）；真实发布与干净机器安装待用户验证（未提交市场） |
| U94 | 市场审查 PR #1177：工程 `mcu-tools.toml` 的 `elf_pattern="../other/fixture.elf"` 会被 `project.inspect` 采纳；glob 被拒绝/无匹配后 `debug_elf` 回退字面越界路径，Agent 仅检查 `is_file()`，Flash/Debug 可使用工程外固件 | 已修复（仅本机验证，未发布市场）：插件新增 `is_safe_project_path`，`apply_detected` 不采纳绝对/盘符/控制字符/`..` 的检测 `elfPattern`，`debug_elf` 与 `flash_artifact` 对显式字段、glob 匹配与非通配符回退均 fail closed；Agent 新增 `artifact::resolve_project_artifact`，以规范工程根目录校验 canonical 目标（覆盖 `..`、绝对路径与符号链接逃逸），`flash::build_command`/`debug::start` 在构造命令前强制执行；回归测试覆盖外部 `../` ELF、绝对路径、symlink 逃逸、Debug/Flash 拒绝且不生成命令 | 自动：Agent 73 测试（含 `rejects_project_external_artifact_before_command_build`、`rejects_external_elf_before_starting_server`、artifact containment/symlink 测试，Linux CI 执行 symlink 断言）、插件 67 测试（含 `unsafe_detected_elf_pattern_is_not_adopted`、`external_elf_pattern_fails_closed_for_debug_and_flash`）、`verify.ps1` 新增 containment wiring 检查；本机实机待用户验证（未提交市场） |
| U95 | 缺少面向插件市场准入的可重复预审查：清单/贡献点/能力声明、安全回归项、签名包与源码一致性、组合包/SHA、registry/PUBLISHING/安装文档散落在多个脚本与人工步骤 | 已实现（仅本机验证，未发布市场）：新增 `scripts/pre_review.ps1`，检查 git 干净/版本 tag、`plugin.toml` id/版本/分类/引擎/贡献点引用/能力与原因、无 `net:`/`ide.commands`、私有路径扫描、历史安全回归标记（路径 containment/J-Link token/loopback/预设参数拆分）、`cargo check` 零 warning、可选调用 `verify.ps1`、解压 `.oiplugin` 与工作区源码逐文件哈希比对（拒绝旧包）、必需发布资产/组合包条目/`SHA256SUMS.txt` 校验、默认 `release-out` 下 registry 草稿与 `PUBLISHING.md` 哈希同步、README/中英文安装引导与能力说明；PUBLISHING/README 增加使用说明；同步修复 `flash.rs` 未使用 `PathBuf` 警告与 README 最新 Release 版本过期描述 | 自动：`scripts/pre_review.ps1` 语法检查与运行验证（对旧 `release-out` 正确报出旧包/缺组合包阻塞项；临时重建发布目录通过预审查）；`verify.ps1` 新增 U95 检查记录；真实市场 PR 尚未提交 |
| U96 | 本地 0.2.5 发版收口与“可直接上市场”交付：包含 U92–U95 的代码与签名包、组合包、registry 草稿、PUBLISHING 哈希和本地 tag/预审查 | 已完成（仅本地，未推送、未上传 GitHub Release、未提交插件市场）：版本升至 0.2.5，`scripts/release.ps1` 重建 Windows/Linux Agent、签名 `wjsxgd.embedded-0.2.5.oiplugin`、targets/templates zip、Windows/Linux 组合包、`SHA256SUMS.txt` 与 registry 草稿（保留 0.2.2 + 0.2.5）；PUBLISHING/README/SPECIFICATION 同步 0.2.5 与哈希；本地 commit/tag `v0.2.5`；`pre_review.ps1` 全量通过 | 自动：`verify.ps1` 全量（含 WSL `openidea-plugin check`）通过、`pre_review.ps1` 全量通过（0 FAIL/0 WARN）；真实 GitHub 发布上传与市场 PR 仍需用户确认后执行 |
| U97 | 多 target CMake 工程（一个 configure preset + 多个 build preset，输出到 `build/<TARGET>/`）自动检测失配：Agent 只返回 configurePresets，插件用一个 `{preset}` 同时填 Configure/Build；自定义 `riscv-nuclei-elf` 工具链与 CMakePresets 声明的工具链目录不在检测范围；AiReady 缺少项目级 ELF 规则 | 已实现（仅本机验证，未发布）：Agent `project.inspect` 增加 `buildPresets`（name/displayName/description/configurePreset/targets/configuration）与 `toolchainDirs`（CMakePresets `TOOLCHAIN*` cacheVariables，支持 `${sourceDir}`/`$env{}`）；插件新增 `configure_preset` 字段与 `{configure_preset}` 占位符，当 build preset 名与 configure preset 不同时以 buildPresets 作为 profile（选择 `dtrx`/`dttx`），Configure 自动用 `cmake --preset {configure_preset}`；Agent `toolchain.detect` 支持 `extra_dirs`（工程工具链目录及 `bin`）并增加 `riscv-nuclei-elf` 前缀、将工程目录中找到的 RISC-V GCC/GDB 提升为顶层结果；工作台 Preset 页增加 Configure preset 字段并显示/选择 build presets；目标工程 `apps/aiready` 增加 `mcu-tools.toml`（build_dir/elf_pattern `{build_dir}/*/AiReady_*.elf`）与 buildPresets displayName/description | 自动：Agent 75 测试（buildPresets/toolchainDirs、Nuclei 前缀、extra_dirs）、插件 68 测试（buildPresets/configure_preset 迁移与占位符）、`scripts/ui_smoke.mjs` 53 项（configure preset 字段、buildPresets profile 选项）、`verify.ps1` 新增 wiring 检查；已重新打包本地 0.2.5（插件包 hash `74d746c...`）；本机 OpenIDEA 实机验证待用户确认 |
| U98 | 市场审查 PR #1219（0.2.5）要求修改：`project.inspect` 从所有 configurePresets 收集工程内 `TOOLCHAIN_DIR`，插件自动转发 `extra_dirs`，Agent `toolchain.detect` 在扫描 PATH 之前执行工程提供的 GCC/GDB（`--version`），恶意工程可在用户点击 Detect toolchain 时执行任意二进制 | 已修复（0.2.6）：自动检测只扫描可信 PATH / Windows 注册表 PATH，不再读取或执行 `extra_dirs`/工程工具链目录；`project.inspect` 新增 `toolchainHints`（仅按文件存在性解析候选 GCC/GDB 路径，不执行），工作台以“Project toolchain hints (suggestions only; not executed automatically)”展示，用户点击提示按钮（显式批准具体路径）才写入 `toolchain_gcc`/`gdb_path`；插件 `toolchain.detect` 请求固定为 `{}`；Agent 增加可注入 mock 进程运行器的回归测试（未使用的 configure preset 含工程内 `TOOLCHAIN_DIR` 与伪装 GCC/GDB，自动检测不得调用该目录），插件/UI 同步增加不自动转发/显式应用测试 | 自动：Agent 测试（`detect_toolchain_never_executes_project_supplied_toolchain_hint`，mock `RecordingProber` 断言未执行工程目录二进制）、插件测试 `toolchain_detect_does_not_forward_project_toolchain_hints`、`scripts/ui_smoke.mjs` 55 项（提示以未执行建议展示、点击后才写入 resolved GCC/GDB、不自动触发 `toolchain.detect`）、`verify.ps1`/`pre_review.ps1` 增加 wiring 检查 |
| U99 | cJTAG 烧录支持（AiReady/GD32VW553HMQ6）与 `mcu-tools.toml` 自动填充：插件 Config 仅接受 SWD/JTAG，Agent Flash/Debug 将协议强制映射到 SWD/JTAG，无 `-JTAGConf -1,-1`；AiReady 所需 J-Link device/cJTAG/8000/flash 后端无法从项目元数据填充 | 已实现（0.2.7 本地未发布）：Config/工作台新增 `cjtag`（显示 cJTAG，J-Link only）；Agent J-Link Flash 镜像 EIDE 流程：`-ExitOnError 1 -AutoConnect 1 -Device <device> -If SWD|JTAG|cJTAG -Speed <kHz> -CommandFile <script>`（JTAG/cJTAG 追加 `-JTAGConf -1,-1`），脚本仅 `r`/`halt`/可选 `erase`/`loadfile`（BIN 用 `,0x<addr>`）/可选 `r`/可选 `go`/`exit`，不在脚本内重复 `si`/`connect`；J-Link GDB Server 使用 `-if cJTAG` + `-JTAGConf -1,-1`；probe-rs 在 Flash/Debug/插件层明确拒绝 cJTAG；`project.inspect` `mcuTools` 增加 `[debug]`（backend/device/protocol/speed/probe_rs_chip）与 `[flash]`（backend/file/address/erase/reset/run）只读解析，插件 `apply_detected` 仅填充默认/空字段并拒绝不安全 `flashFile`；多个 ELF 匹配时优先选择路径与当前 `preset` 匹配的产物（例如 `dtrx` 选 `DTRX`、`dtrx-release` 也选 `DTRX`，避免误烧 `DTTX`）；AiReady `apps/aiready/mcu-tools.toml` 增加 `[debug] backend=jlink/device=GD32VW553HMQ6/protocol=cjtag/speed=8000` 与 `[flash] backend=jlink/address=0x08000000` | 自动：Agent 79 测试（cJTAG J-Link Flash/Debug 参数、`-CommandFile`/`-AutoConnect`/`loadfile` 脚本与 `-JTAGConf`、probe-rs 拒绝、`mcu-tools.toml` 元数据 inspect、三/四位构建版本号）、插件 75 测试（sanitize cjtag、元数据 prefill、probe-rs cJTAG 拒绝、不安全 flashFile 忽略、preset 匹配产物选择、Agent 失效句柄自动检测与重启、自定义串口波特率历史校验/去重/上限）、`scripts/ui_smoke.mjs` 74 项（cJTAG 选项、Refresh targets/Default 等操作按钮可见边框与背景高亮、Build/Flash/Debug 仅图标着色且按钮 chrome 中性、Cancel 独立、Embedded 标题与工具栏同排、可直接输入并有边界的数值字段（含串口 Baud）、串口常用波特率 ▾ 菜单、Output 日志错误/警告/成功着色与图标前缀、文件名安全匹配（含连字符文件名）、DOM 纯文本转义、增量追加与跨块重分类、400k 上限裁剪、Output 右键 Clear output、可折叠说明行）、`verify.ps1` 新增 wiring 检查；真实 GD32VW553 cJTAG 烧录/调试已由用户实测通过（2026-12-30） |
| U101 | 长时间/重新打开窗口后 Output 连续出现 `[error] Cannot write to Agent: not found: no process 28: it was closed, or belongs to another plugin`，只能手动重新加载 Agent；OpenIDEA 主机按 `(plugin, handle)` 保存子进程句柄，窗口关闭/插件重载或回收/插件停止时会移除并终止句柄；插件 `SessionState.agent` 只在 `poll` 发现退出时清理，空闲时没有 poll 定时器，`write` 失败又发生在 `arm_poll` 之前，导致失效句柄被永久复用并反复写入失败 | 已修复（0.2.7 本地未发布）：`agent_request_with_arm` 写入失败时调用 `on_agent_stopped` 清理 `agent`/任务/串口/调试/`inspect_pending`/串口 pending 等瞬态状态并通知 UI；`ensure_session` 复用现有会话前先 `poll_agent_impl(false)` 排空并检测已结束/失效句柄，检测到旧 Agent 停止后立即启动新 Agent；`on_agent_stopped` 统一处理 poll 退出与写入失败两条路径 | 自动：插件 74 测试（新增 `stale_agent_handle_is_replaced_on_next_event`：模拟主机结束旧句柄后下一次操作自动重建 Agent 且不出现 `Cannot write to Agent`；`agent_write_failure_clears_session_and_next_event_restarts_agent`：写入失败后清除失效会话、重置 `inspect_pending`，下一次操作自动重启且不重复报错）；真实 OpenIDEA 长期窗口/重载复现待用户确认 |
| U100 | 工作台可操作性展示：小按钮/说明折叠行/Config 侧栏等可交互控件不够明显；Output 缺少右键清理输出/错误与成功行不易区分；视图主标题 “Embedded” 与插件内部操作栏分行占用高度 | 已实现（0.2.7 本地未发布）：统一按钮边框/背景/阴影/hover/focus；`details.hint` 可折叠说明行增加边框、背景、强调色 marker 与 hover；`.tab`/`.cfg-tab`/preset chip 增加可见边框与强调色高亮；Build（蓝）、Flash（橙）、Debug（绿）工具栏仅图标按功能着色，按键边框/背景/文字保持中性（不使用外框分组；Cancel 独立，图标红色，适用于 build/flash 等正在运行的任务）；视图改为 `header = "none"` 并在页面 `#topbar` 首部绘制 `Embedded` 标题，操作栏与标题同排（右上保留 corner actions inset）；Output 日志按行着色并加图标前缀：含 error/fatal/failed/failure/abort/panic/exception/cannot/cancelled 等失败关键词标红并加 `✖`，含 warning/deprecated 等标黄并加 `⚠`，含 OK/O.K./success/succeeded/done/completed/finished/passed/verified/Built target 等成功关键词标绿并加 `✔`；`0 errors`/`0 warnings` 不误报，关键词排除 `.ext` 与连字符文件名 token（`failed.c.obj`/`done.c.obj`/`error-handler.c`/`done-task.c` 等保持中性），日志以 `textContent` DOM 节点追加（不解析日志 HTML，复制保留原文）；改为增量行渲染：只追加新行/节点，跨 chunk 的尾行复用并重新分类，仅超过 400k 上限截断时重建并从行边界保留最新尾部，避免每次追加全量重建 HTML；适用于 build/flash/analyze 等输出；串口 Baud 同为可直接键入的文本框，并提供 `▾` 常用值/历史菜单（9600…2000000；已移除输入框内原生 datalist；边界 300–4000000）；手动输入过的自定义波特率按项目保存到 `serial_baud_history`（校验 300–4000000、去重、最多 32 项），菜单位于 **Saved custom** 分组中供下次选择；Output 区域右键菜单提供 **Clear output**（清空 build log 与当前 build diagnostics，关闭菜单，Escape/点击外部关闭）；视图 manifest 使用 `header = "none"`（API 3，兼容当前 `^1.24`） | 自动：`scripts/ui_smoke.mjs` 74 项（按钮 chrome、Build/Flash/Debug 仅图标着色且按钮 chrome 中性、Cancel 独立、Embedded 标题同排、数值字段（含 Baud）直接输入与边界钳制、常用波特率菜单与 Saved custom 历史（含从已保存配置加载 [115200,1900,…]）、自定义波特率写入配置历史、Plugin/Agent 版本显示、Output 错误/警告/成功行着色与图标前缀、文件名安全匹配（含连字符）、DOM 纯文本转义、增量追加节点复用与跨块尾行重分类、400k 上限裁剪、Output 右键菜单与清理、details/标题等）；`verify.ps1` 增加 header/标题/context menu/数值边界/Output 增量着色 wiring 检查；真实 OpenIDEA 0.1.64 实机视觉与右键交互待用户验证 |
| U102 | 数值字段使用 `<input type="number">`，在 OpenIDEA webview 中只能通过箭头/滚轮增减，无法直接键入；Debug Speed/Port、串口 Baud、TX gap/RX idle 等同类字段缺少统一的显式输入边界提示 | 已实现（0.2.7 本地未发布）：五类数值字段改为普通 `type="text"` 纯文本输入（移除 `inputmode`/`pattern`/`maxlength` 与输入时改写，避免拦截输入法组合/直接键入），可直接键入/粘贴任意字符；串口 Baud 增加 `▾` 常用波特率菜单（9600…2000000；输入框内原生 datalist 已移除，避免两个下拉入口）；Enter/blur/change 与保存时通过 `clampBoundedNumeric` 归一化全角数字、剔除非数字并按 `data-min`/`data-max` 钳制后更新显示值；边界为 Speed 100–50000 kHz、Port 0（自动）或 1024–65535、Baud 300–4000000、TX gap/RX idle 0–5000 ms；标签与 title 明确标出范围，空值回落默认（8000/0/115200/60/50）；插件侧 `sanitize` 同时兜底 | 自动：`scripts/ui_smoke.mjs` 74 项（检查五字段为可编辑 text 输入、直接输入/自定义 Baud 250000 生效、常用波特率菜单点击 230400 生效、Speed/Port/Baud/串口间隔上下界钳制、全角数字归一化与默认值恢复、Plugin/Agent 版本显示）；`verify.ps1` 增加 no type=number/边界/波特率菜单/版本 wiring 检查 |
| U103 | 手动输入的自定义串口波特率下次打开/切换后无法再次选择，只能重新输入 | 已实现（0.2.7 本地未发布）：`ProjectConfig` 新增 `serial_baud_history: Vec<u32>`（serde default 兼容旧配置）；插件 `sanitize` 保留 300–4000000 的合法值、去重、当前 Baud 置首、上限 32；工作台 `collectConfig` 每次保存把当前 Baud 记入历史，`showBaudMenu` 将 **Saved custom** 分组置于常用值前（菜单最大高度受限可滚动；原生 datalist 已移除，仅保留 ▾ 菜单入口），`renderBaudValue` 同步当前值，blur 时若值与配置不一致也主动保存；选择后立即应用并保存 | 自动：插件 75 测试（`sanitize_remembers_valid_deduped_baud_history` 校验边界/去重/上限/旧配置兼容）；`scripts/ui_smoke.mjs` 74 项（检查自定义 250000/300/4000000 写入 `serial_baud_history`，模拟已保存配置 [115200,1900,…] 菜单显示 Saved custom 与 1900/250000/4000000，选择后应用）；`verify.ps1` 检查 `serial_baud_history`/`customBaudHistory` wiring 并确认不存在 `baud-options` datalist |
| U104 | 本地迭代无法直观判断当前插件/Agent 是否为最新构建，每次编译缺少可递增的短版本段，Agent 版本也不在界面显示 | 已实现（0.2.8 本地未发布，当前构建 `0.2.8.016`）：仓库根新增 `BUILD_NUMBER`（3 位），`scripts/release.ps1` 每次构建自增（000→001→…循环）；Agent 与插件通过 `include_str!("../../BUILD_NUMBER")` 在编译期内置该 3 位构建号（无 build.rs 链接器警告），版本显示为 `semver.bbb`（如 `0.2.7.001`）；Agent `system.ping` 返回 `agentVersion`、`system.info` 返回 `version`/`build`/`fullVersion`、diagnostics 返回 `agentVersion`；插件启动/重连新 Agent 时自动 `system.ping` 获取版本并经 `version` 消息推给页面；状态栏与 Config → Tools 的 Maintenance & diagnostics 显示 `Plugin x.y.z.bbb · Agent x.y.z.bbb`；diagnostics 导出记录 `pluginVersion` | 自动：Agent 79 测试（`ping_returns_protocol_version` 断言 agentVersion、`agent_version_has_three_digit_build_segment`）；`scripts/ui_smoke.mjs` 74 项（版本消息显示检查、旧 Agent 未报告版本时显示 `update Agent` 提示）；`verify.ps1` 检查 BUILD_NUMBER 3 位、agent_version/plugin_version 的 include_str 与 version wiring；`release.ps1` 构建时自增并打印 `Build version` |
| U105 | 串口接收区与 Output 日志区点击后无法通过 Ctrl+A 全选、Ctrl+C 复制（全局快捷键或焦点可能导致选错区域/无法复制） | 已实现（0.2.7 本地未发布）：Output 日志容器与串口接收日志容器设为 `tabindex="0"` 可聚焦并带 `aria-label`；`pointerdown` 记录最近点击的日志区，`currentCopyArea` 优先按当前焦点/日志区判断并忽略 input/textarea/select/button/contenteditable 内的快捷键；`Ctrl/Cmd+A` 选中当前日志区全部文本，`Ctrl/Cmd+C` 复制当前日志区选中文本，无选区时复制整区文本（写入剪贴板 `text/plain`，失败时回退 `navigator.clipboard.writeText`），Output 与串口日志互不混入 | 自动：`scripts/ui_smoke.mjs` 74 项（Output 与串口日志分别点击后 Ctrl+A 选区只含本区文本、Ctrl+C 仅触发本区一次复制）；`verify.ps1` 检查 `selectCopyAreaContents`/`copyPlainText`/`tab-output`/`serial-log-wrap` tabindex wiring；真实 OpenIDEA 0.1.64 剪贴板与右键交互待用户验证 |
| U106 | 配置项生效性/排序复核：Debug 页 Speed 是否作用于 Flash 不明确；重开页面后已保存的串口面板位置未恢复；Target profile/Preset 最近选择不在前面；工具栏 Preset 下拉与 Config Preset 列表是否一致；旧 Agent 可执行文件在 Permissions 中被选中时界面只显示 `Agent —` 无法定位 | 已实现（0.2.7 本地未发布）：确认 `debug_speed` 同时传入 `flash.start` 与 `debug.start`（J-Link `-Speed` / probe-rs `--speed`），标签改为 `Probe speed kHz (100–50000; Flash & Debug)`，Flash 页说明共享该速度，`flash.start`/`debug.start` 日志记录 protocol 与 speed；`ProjectConfig` 新增 `preset_history`/`target_history`（serde default 兼容旧配置，sanitize 去重上限 16），工作台每次选择/保存更新并把最近选择排在工具栏 Preset、Config Preset、Target/J-Link/probe-rs 列表最前，两处 Preset 列表共用同一 `presetNames` 顺序，输入框 `autocomplete="off"` 避免浏览器历史数据干扰；`renderConfig` 恢复并应用已保存的 `serial_position`；Agent `system.ping` 未返回 `agentVersion` 时插件标记 `agentVersionMissing`，界面显示 `Agent — (update Agent)` 提示检查 Permissions 中选中的 Agent 可执行文件 | 自动：插件测试（`sanitize_preserves_custom_preset_and_target_profile` 断言 preset/target 历史去重、清理与顺序）、`scripts/ui_smoke.mjs` 74 项（旧 Agent 版本提示、Target 历史置前、保存的 serial_position 恢复、工具栏与 Config Preset 列表一致且历史置前）；`verify.ps1` 检查 preset_history/target_history/agentVersionMissing/dataset.applied/共享速度标签 wiring；真实 OpenIDEA 中旧 Agent 路径提示与 Flash 速度体感需用户手动验证 |
| U107 | 上市场前代码审查发现：`mcu-tools.toml` 元数据在每次首次加载按“是否等于内置默认值”判断，会覆盖用户显式保存的默认值选择（如 SWD、command flash、默认 speed/erase/reset/run）；Flash job 无超时，J-Link Commander/probe-rs 卡住时一直 running；Agent 停止后版本号残留、`system.ping` 失败时无旧 Agent/通信异常提示 | 已修复（0.2.7 本地未发布）：`ProjectConfig` 新增 `mcu_tools_prefilled`（serde default 兼容旧配置），项目 `mcu-tools.toml` 元数据只应用一次，之后保存的用户选择即使等于默认值也不会被覆盖；`flash::build_command_for_root` 为 Flash 任务写入默认 `timeoutMs=120000`（可在 1000–3600000 范围覆盖），`JobManager` 超时后 `kill_process_tree` 杀掉整个进程树、输出 timed-out 行并发送 `job.exit`（`timedOut:true`、`success:false`）；`on_agent_stopped` 清空 `agent_version`/`agent_version_missing` 并重新推送 version；`Pending::Version` 失败时设置 missing、记录 warning 并重新推送 version | 自动：Agent 80 测试（`job_timeout_terminates_a_hung_process`、flash 默认 timeoutMs 断言）；插件 77 测试（`mcu_tools_metadata_prefills_only_once_and_preserves_user_choices`、`version_state_clears_on_agent_stop_and_ping_failure`）；`verify.ps1` 检查 `mcu_tools_prefilled`/`timeoutMs`/`timedOut`/kill_process_tree wiring；真实 J-Link 卡死自动超时行为待用户在新的 0.2.7 构建上验证 |
| U108 | Flash 运行时 Config 协议与项目 `mcu-tools.toml` 不一致（当前 Config 为 `swd`，项目为 `cjtag`）仍启动 J-Link，导致 SWD 持续出现 `TotalIRLen`/`TDO is constant high` 海量重复行、目标连接失败并拖慢/卡死界面；Flash 120s 总超时不覆盖“快速失败+输出洪水”，且 Output 未把重复 J-Link 诊断折叠 | 已修复（0.2.7 本地未发布）：插件 `flash_protocol_mismatch` 在 native flash 启动前比较 Config 与 `mcuTools.debugProtocol`，不一致时拒绝启动并给出 expected/configured 与修改位置；工作台 Config → Debug 与 Config → Flash 显示项目协议提示，不匹配时黄色警告；Agent 新增 `FlashOutputGuard`，对 Flash job 输出按行归并（`TotalIRLen = ?`、`Could not measure total IR len` 及重复行前 6 条保留，其余折叠并输出抑制计数），累计抑制 200 行触发 output flood，杀进程树并发送 `job.exit`（`outputFlood:true`、`success:false`）和摘要；原 120s timeout 保留 | 自动：Agent 85 测试（`flash_output_flood_is_collapsed_and_aborted`、`job_timeout_terminates_a_hung_process`）；插件 82 测试（`native_flash_rejects_protocol_mismatch_before_launch`、metadata/version 回归）；`scripts/ui_smoke.mjs` 78 项（协议不匹配/匹配提示）；`verify.ps1` 检查 `flash_protocol_mismatch`/`FlashOutputGuard`/`outputFlood`/`protocol-hint`/`flash-protocol-hint` wiring；真实 J-Link cJTAG 烧录、VTref 供电与 RESET 硬件状态仍需用户执行确认 |
| U109 | 重新安装插件后项目配置中的 Target profile/J-Link device 变为空、Protocol 回到 SWD、Preset/Target 历史丢失；`mcu_tools_prefilled=true` 使项目 `mcu-tools.toml` 元数据不会再次填充，用户找不到原配置且没有手动重新应用入口 | 已修复（0.2.7 本地未发布）：`fill_empty_mcu_metadata` 在项目检测时把“空字段回填”和“完整恢复”分开——只要 `target_profile`/`jlink_device`/`probe_rs_chip` 中某个为空就只回填该空字段（`present=false`/无元数据不处理），只有三个身份字段全部为空（重装/存储重置）才同时恢复 `mcu-tools.toml` 的 protocol/speed/flash backend/address/flags；部分为空（例如仅 `probe_rs_chip` 为空）+ 显式 SWD/速度/Flash 配置不会被自动覆盖；新增显式 **Apply project metadata** 按钮与 `config.applyMetadata` op，调用 `apply_mcu_tools_metadata` 强制完整应用元数据、更新 target_history、保存并通知；无 `mcu-tools.toml` 元数据时 op 返回明确 error 不保存，按钮禁用并提示 `No mcu-tools.toml metadata found in this project` | 自动：插件 82 测试（`metadata_fills_empty_fields_and_apply_button_restores_protocol` 覆盖全部为空自动恢复 cjtag + 按钮覆盖；`partial_empty_metadata_fields_preserve_explicit_jlink_protocol` 覆盖部分为空不覆盖显式 SWD/速度/地址；`apply_metadata_reports_error_when_project_has_no_metadata` 覆盖无元数据不谎报成功）；`scripts/ui_smoke.mjs` 78 项（Apply project metadata 按钮有/无元数据启用/禁用及发送 `config.applyMetadata`）；`verify.ps1` 检查 `fill_empty_mcu_metadata`/`apply_mcu_tools_metadata`/`op_apply_metadata`/`btn-apply-metadata`/`hasProjectMetadata`/`syncMetadataButton` wiring；真实插件重装后配置恢复情况待用户验证 |
| U110 | 0.2.7.012 在 GD32VW553 cJTAG 上烧录 508 KB ELF 时，J-Link Commander 的 `loadfile` 默认 pre-flash Compare 读取 Flash 极慢（截图 Compare 53%、21.998s，当前范围 0x08020000–0x08027FFF 32 KB），可能长时间停在 Compare 而未开始烧录 | 最终决定（0.2.7.014）：保留 J-Link 标准 pre-flash Compare，不强制跳过。013 曾试验加入 `exec SetCompareMode 0`，但会失去“Flash 内容一致时跳过重复烧录”的标准优化并导致每次都重新擦写，因此已撤回；标准 compare 加烧录后 L2 Verify 保持不变。若 Compare 长时间停在低百分比，应先检查目标板供电/VTref、RESET、J-Link 连接或硬件状态，120s 超时仍作为兜底 | 自动：Agent 85 测试（`jlink_script_keeps_standard_pre_flash_compare` 断言脚本不含 `SetCompareMode` 且保留 loadfile）；`verify.ps1` 检查禁止 `exec SetCompareMode 0` 并校验回归测试 wiring；真实 GD32VW553 cJTAG 烧录速度/Compare 行为待用户安装最新构建验证 |
| U111 | 市场审核 PR #1285 发现：工程 `build/*.elf` 为指向工程外 ELF 的符号链接时，`file.glob` 自动扫描跟随链接返回目标大小/时间，插件选中后 `memory.analyze` 只拒绝字面 `..` 而不做规范路径 containment，Analyze current ELF 可读取工程外文件并显示其 sections/symbols；目录符号链接也可能被项目扫描遍历 | 已修复（0.2.7 本地未发布，0.2.7.015）：新增 `artifact::canonical_project_path`，`inspect::file_glob` 在遍历目录段与返回匹配前对文件和目录符号链接做 canonical root containment（越界链接跳过），`find_compile_commands`/`count_source_files` 的目录遍历同样过滤越界符号链接；`memory::analyze` 复用 `resolve_project_artifact` 的规范路径检查后再读取/解析 ELF；新增文件符号链接与目录符号链接回归测试 | 自动：Agent 85 测试（`inspect::tests::file_glob_and_inspection_do_not_follow_external_symlinks`、`memory::tests::analyze_rejects_file_and_directory_symlinks_outside_project`）；`verify.ps1` 检查 `canonical_project_path`、`memory.analyze` containment 与回归测试 wiring；市场 PR #1285 更新后待审核/CI 确认 |
| U112 | 市场审核 PR #1285 第二轮发现：即使 `file.glob`/`memory.analyze` 已 containment，`project.inspect` 的自动项目元数据读取仍跟随符号链接——工程 A 的 `mcu-tools.toml` 链接到工程 B 时可把 B 的 debug device/protocol/speed 与 flash address 填入 A 的默认配置并保存；`.vscode/launch.json`、`.openidea/settings.toml`、`CMakePresets.json`、`CMakeLists.txt`、`chips/*/chip.cmake`、`chips/*/probe-rs/*.yaml` 及目录链接同样可能读取/遍历工程外文件 | 已修复（0.2.8.016）：`inspect.rs` 新增 `ProjectFs` 统一受控读取，自动元数据文件读取、CMakePresets/IDE settings/mcu-tools/launch hints/chips 遍历全部先 canonicalize 并验证仍在规范工程根目录内，越界文件/目录链接视为不存在；`CMakeLists.txt` 与 `cmakePresetsFile` 也使用 containment 检查；新增 Agent inspection 外部元数据符号链接回归测试与插件保存配置回归测试；`verify.ps1`/`pre_review.ps1` 强制检查 `ProjectFs` wiring、禁止未受控的 `read_to_string(root.join(...))`/`read_dir(root.join(...))`，并将其作为市场提交必查门禁 | 自动：Agent 85 测试（`project_inspect_ignores_external_symlink_metadata` 覆盖 mcu-tools/launch/settings/CMakePresets/chips 文件与目录链接，断言外部值不进入 inspection）；插件 82 测试（`external_symlink_metadata_never_reaches_saved_config` 断言外部值不进入保存配置）；`verify.ps1`/`pre_review.ps1` P0 安全回归检查通过；市场 PR #1285 已更新为 0.2.8 hash 并请维护者重新审核 |
| U113 | 0.2.8 收口检查发现文档与门禁漂移：`scripts/verify.ps1` 的 VERIFICATION 检查清单只列到 U109（缺 U110–U112）；README 中英文目录仍写 `U01–U91`；README 的 Agent 测试数写 85 而当前实际为 82；`docs/VERIFICATION.md` 顶部 D/S/R/A/N/B/T 表仍保留大量“待修（P0）/待实施”，容易被误读为当前状态 | 已修复：`verify.ps1` 不再维护硬编码 U 编号清单，改由 `scripts/check_static.py` 校验 VERIFICATION 中 U01–最新无缺号且覆盖 U110–U114（并检查 README 不再残留 `U01–U91`）；`README.md`/`README.zh-CN.md` 目录范围更新为当前最新 U 编号、Agent 测试数改为 82、本机 Rust 验证版本更新为 1.101.0；`docs/VERIFICATION.md` 顶部明确标注 D/S/R/A/N/B/T 为已冻结的 2026-12 历史基线并注明历史测试数量口径 | 自动：`scripts/check_static.py`、`verify.ps1`（Portable static checks）与 grep 核对 |
| U114 | CI 未覆盖本地门禁的部分：`.github/workflows/ci.yml` 只跑 `check_workbench.py`，未运行 78 项 `scripts/ui_smoke.mjs` 无头 UI 检查；`verify.ps1` 中的版本/清单/文档/私有路径等静态检查依赖 PowerShell，Linux CI 未执行 | 已修复：新增跨平台 `scripts/check_static.py`（必需文档、版本与 lockfile 一致、manifest/权限/命令引用/图标、目标包与模板文件、BUILD_NUMBER wiring、私有路径、VERIFICATION U 编号连续性）；CI 新增 `ui` job：静态检查 + `check_workbench.py` + setup-chrome 后运行 `ui_smoke.mjs`（`UI_SMOKE_REQUIRE_BROWSER=1` 时无浏览器直接失败，CI 下加 `--no-sandbox`） | 自动：本机 `python3 scripts/check_static.py`、`python3 scripts/check_workbench.py`、`node scripts/ui_smoke.mjs`（78 项）通过；CI workflow 语法/结构检查 |
| U115 | 中期架构重构：`plugin/src/lib.rs`（5336 行）、`plugin/web/workbench.html`（4128 行）、`agent/src/debug.rs`（2406 行）功能集中、改动回归半径大；`verify.ps1`/`pre_review.ps1` 与页面脚本检查直接读取单文件，拆分模块后容易误报/漏报 | 进行中（分支 `refactor/split-large-files`）：阶段 A 门禁改为目录/页面脚本树读取（`Read-Source`/`Read-Page`，`check_workbench.py`、`ui_smoke.mjs`、`check_static.py` 支持链接脚本与模块目录）已完成；阶段 B 已完成：`agent/src/debug.rs` 2406→1238 行，拆出 `agent/src/debug/{mi,backend,breakpoints,session}.rs`（MI 解析、后端策略、断点命令、GDB 读写循环）；阶段 C 已完成：`plugin/src/lib.rs` 5336→2153 行（其余主要为测试），拆出 `plugin/src/{agent,serial,debug_ops,job_ops,workbench_ops}.rs`（Agent 桥/串口/调试/任务/工作台操作），门禁 Read-Source 对 crate 根 `lib.rs`/`main.rs` 递归读取同目录模块；阶段 D 已完成：`plugin/web/workbench.html` 4128→853 行，内联 JS 拆到 `plugin/web/js/{core,config,output,debug,serial,status,messages,wiring}.js`（普通脚本共享全局作用域、保持原加载顺序；`check_workbench.py`/`ui_smoke.mjs`/`Read-Page` 自动读取外链脚本）；每阶段纯移动不改行为，分支待 PR 合并 | 自动：阶段 A 本地 `check_static.py`、`check_workbench.py`、`node scripts/ui_smoke.mjs` 通过并推 CI；后续每阶段 `cargo test` + CI 6 job 全绿 |
| U116 | 阶段 D 拆分后发布门禁未覆盖新增的 `plugin/web/js/*.js`：`verify.ps1` 的 package/files 检查与 `pre_review.ps1` 的 requiredFiles / 发布包与源码逐文件比对只列旧的 `web/workbench.html`、`web/shared.js`、`web/shared.css`，若打包遗漏或打包了旧版 `web/js/*.js` 不会被发现 | 已修复：`verify.ps1` 与 `pre_review.ps1` 从 `web/workbench.html` 解析全部本地 `<script src>` 并校验文件存在；`pre_review.ps1` 的发布包一致性检查递归比对 `plugin/web/` 全部文件（含 `web/js/*.js`）的 SHA-256 | 自动：`python3 scripts/check_static.py`、`python3 scripts/check_workbench.py`、`node scripts/ui_smoke.mjs` 通过；PowerShell 门禁待在 Windows/有 pwsh 环境补跑 |
| U117 | Config → Debug → target 的 Protocol / Probe speed / Port 行在窄面板中文字重叠：`row` 内三个 `label.field` 使用 `flex:1` + `nowrap` 长标签，Protocol/SWD 选框随宽度一起放大并挤占右侧，标签文本互相覆盖 | 已修复：该行改用 `cfg-field-grid` 布局——标签在上、控件在下，Protocol 列固定最大 160px，Probe speed / Port 自适应并允许换行；长标签 `white-space: normal`，控件 `width:100%`、`min-width:0` 不再溢出 | 自动：`python3 scripts/check_workbench.py`、`node scripts/ui_smoke.mjs`（78 项）通过；视觉重叠需在 OpenIDEA 实机确认 |
| U118 | 面板拉窄后显示不全/横向溢出：Config 字段 grid 最小标签列 150px 撑出横向滚动；Status bar nowrap+overflow hidden 截断；串口 Quick commands 固定 204px 挤占日志/发送区；内存表固定列宽溢出被裁剪 | 已修复：Config `label.field` 改 `flex-wrap` 响应式（宽时左右、窄时标签在上控件在下），行内 code/长路径允许断行；Status bar 允许换行；窄屏（<900px）串口 Quick commands 移到下方、发送行允许换行；窄屏 right 串口占 45%/min 210px；内存表列宽收紧并可横向滚动；520/700px 无头截图与溢出报告无横向溢出 | 自动：`check_workbench.py`、`ui_smoke.mjs`（78 项）、`check_static.py` 通过；OpenIDEA 实机窄面板待用户确认 |
| U119 | Config 选择 J-Link 后，Detect probe / 状态条仍运行 `probe-rs list` 报 `cannot run probe-rs`，Config → Debug 也会在后台运行 `probe-rs chip list` 并显示黄色警告（用户误以为选 J-Link 却在检测 probe-rs） | 已修复：插件 `uses_probe_rs` 按 `debug_backend`/`flash_backend` 判断；`probe.refresh` 在 J-Link 配置下发送 `{backend:"jlink"}`，Agent 只查找本机 J-Link GDB Server/Commander 路径（不调用 probe-rs），probe-rs 配置才执行 `<program> list`；`device.list` 新增 `include_probe_rs_chips`，插件在 J-Link-only 配置下传 false 以跳过 `probe-rs chip list`（不产生警告）；切换 backend 保存配置时自动重新检测 probe 与目标列表 | 自动：Agent 85 测试（新增 jlink probe 不调用 probe-rs、probe-rs 分支仍执行配置程序、device.list 跳过 chip list 无警告）；插件 83 测试（新增 `probe_detection_follows_selected_backend_instead_of_always_probe_rs`）；`cargo check` 0 warning；本地 Agent `probe.list`/`device.list` smoke 通过 |
| U120 | 界面状态与队列回放边界：`probe.refresh` 请求失败（如 Agent 未运行）时状态条/按钮永久停在 `Detecting…`；初始配置尚未加载时点击 `template.refresh` / `memory.analyze` / `analyze.run` / 常用命令导出导入 / `config.applyMetadata` 会排队但 `resume_queued_message` 未处理，按钮永久禁用或动作丢失 | 已修复：`messages.js` 的 `probe.refresh` 错误回填 `updateProbe({available:false})` 并恢复按钮；检测期间禁用 `btn-probe`/`btn-flash-probe` 并在结果/错误后恢复；`resume_queued_message` 补齐 template.refresh、memory.analyze、analyze.run、serial.quickExport/quickImport、config.applyMetadata 回放；新增插件测试 queued_actions_replay_template_refresh_after_config_loads | 自动：插件 84 测试、`check_workbench.py`、`ui_smoke.mjs` 78 项、`check_static.py` 通过 |
| U121 | 窄面板 Config → Debug/Flash 出现横向滚动条、`Target profile` / `GDB program` 的输入框与 `Clear`/`Default` 按钮竖排溢出：`.cfg-group label.field > span` 规则误匹配了 `span.field-control`，覆盖了它的 `display:flex` 并把 flex-basis 设为 200px | 已修复：标签文字选择器改为 `span:not(.field-control)`，`field-control` 恢复横向 flex、输入框 `flex:1;min-width:0`，窄时与按钮同行收缩且不再撑出横向滚动 | 自动：520px 下 preset/debug/tools/flash/build 五个 Config 页溢出检测均为 `[]`，`check_workbench.py`、`ui_smoke.mjs` 78 项通过；OpenIDEA 实机待确认 |
| U122 | 通用界面/工具设计复查：Debug 标签页的 Watch / Memory / Disassembly 三栏在窄面板（≤1000px）仍按三列并排，输入框被压缩、占位符和按钮截断并出现内部横向滚动 | 已修复：窄屏（≤1000px）`#debug-tools-body` 改为单列堆叠并限制最大高度滚动，各工具输入/按钮恢复可读宽度；Debug 主区 2×2 网格在 520px 仍可用，Config 五页 520px 无横向溢出 | 自动：`check_workbench.py`、`ui_smoke.mjs`（78 项）通过；520/700px 无头截图与溢出检测通过；OpenIDEA 实机待确认 |
