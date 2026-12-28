# 压测记录

> 状态：模板。每次执行硬件或自动压测后追加记录，不覆盖历史。

## 环境

- 日期：
- 机器/系统：
- OpenIDEA 版本：
- 插件/Agent 版本：
- 测试工程：
- 调试后端/工具版本：
- 板卡/芯片：
- 串口端口/参数：
- 固件版本：

## 结果

| 用例 | 规模 | 通过标准 | 结果 | 耗时/延迟 | 证据/日志 |
|---|---|---|---|---|---|
| T01 J-Link 调试循环 | 50 次 | Halt 100%，P95 <500 ms，最大 <1 s | 未执行 | | |
| T02 probe-rs 调试循环 | 50 次 | 同上 | 未执行 | | |
| T03 串口稳定性 | 30–60 分钟 | 无死锁/断流 | 未执行 | | |
| T04 串口发送间隔 | 各 100 次 | 设备错误率记录，默认间隔确定 | 未执行 | | |
| T05 串口+调试并发 | 50 次 Halt | Halt 不因串口恶化 | 未执行 | | |
| T06 重载/重连 | 各 20 次 | 首击不丢、无重复会话 | 未执行 | | |
| T07 取消任务 | 各 20 次 | 无残留进程 | 未执行 | | |
| T08 浸泡 | 1 小时 | 无泄漏/僵尸进程 | 未执行 | | |
| T09 请求并发 | 1000 请求 | ping <200 ms、写 <500 ms、无串号 | 未执行 | | |
| T10 输出洪峰 | 持续输出 | 控制响应 P95 <200 ms，内存有界 | 未执行 | | |
| T11 空白工程端到端 | 1 套 | 生成→构建→烧录→双后端调试→串口 | 未执行 | | |
| T12 仅 ELF 调试 | 2 后端 | 无 CMake/tools/.openidea 可调试 | 未执行 | | |

## 硬件无关自动压测（2026-12-28，0.2.4 代码基线）

无需真实板卡/串口，可由 `scripts/verify.ps1` 与 CI 的 `Simulated integration stress (hardware-free)` job 重复执行：

| 用例 | 规模 | 通过标准 | 结果 | 证据/日志 |
|---|---|---|---|---|
| `stress_agent.py basic` | 50 次 ping + serial.list | 无失败，ping 延迟低 | 自动通过 | `verify.ps1` 输出 JSON |
| `stress_agent.py sim-debug` | 每轮 3 场景 × 2 轮（probe-rs attach、probe-rs 原生预烧录、J-Link） | start/查询/断点/continue/halt/读内存/反汇编/stop 全部成功；无残留伪 Server/GDB 进程 | 自动通过 | `agent/examples/sim_debug_tool.rs` + `verify.ps1`；CI stress job |
| `stress_agent.py job-cancel` | 父子进程树 × 2 轮 | 仅一次 cancelled `job.exit`，子进程取消后退出，二次 cancel 为 false | 自动通过 | `verify.ps1`；CI stress job（修复 U75） |
| 串口环形缓冲模拟 | 4000 个 ~270B 分片并发生产/分页消费 | 序列单调不重复、64 KiB 上限、溢出显式上报 | 自动通过 | `serial::tests::simulated_high_throughput_serial_ring_stays_bounded_and_ordered` |
| 串口线路解析/USB 元数据 | 5/6/7/8 数据位、校验/停止位/流控/非法值、USB VID/PID/厂商/序列号 | 合法值解析成功、非法值返回 JSON-RPC 错误、USB 字段完整 | 自动通过 | `serial::tests::parses_serial_line_options_and_rejects_invalid_values`、`includes_usb_metadata_in_port_list` |
| ELF 内存占用解析 | 合成 ELF32 `.text/.rodata/.data/.bss` + 符号表；非法/缺失/越界路径 | Flash/RAM/text/data/bss 汇总与 sections/symbols 正确；错误输入报错 | 自动通过 | `memory::tests::reports_sections_regions_and_top_symbols`、`rejects_non_elf_and_missing_files` |
| 无头浏览器 UI 交互 | 45 项真实 DOM 检查 | Config 标签/Tools/内存报告/Analyze/动态模板与 Core 选项/串口参数/历史/重连/端口信息/常用命令导出导入全部通过 | 自动通过（Edge 无头；有 Chrome 时自动选用） | `scripts/ui_smoke.mjs`（`verify.ps1` 调用） |
| 外置目标/模板加载 | `targets/base` + 仓库模板 + 合成模板/无效路径 | 无内置 catalog；模板加载/重复 id/越界路径/占位符渲染/外部模板构建全部通过 | 自动通过 | `device::tests`、`template::tests`、`scaffold::tests` |

真实硬件/真串口验收仍按上方 T01–T12 由用户执行并回填。

## 失败记录

- 用例：
- 现象：
- 复现步骤：
- 最后 200 行 Agent 日志：
- GDB/MI 日志：
- 串口缓冲计数：
- 结论/后续：


## P0 产品化新增待用户压测项（2026-12-25）

以下为代码完成后的硬件/交互验证补充，必须由用户在真实 J-Link、probe-rs、板卡和串口上执行并回填结果：

- 新工程：空目录→选择目标→生成→自动 Configure→Build→J-Link/probe-rs Flash→Debug 到 main；确认工程内无调试脚本。
- 条件/日志/禁用断点：暂停/运行中增删改，确认 `silent`/`printf`/`continue` 不误停；运行中同步后仍停在预期断点。
- Run to Cursor：从其它函数暂停处运行到编辑器指定行；插入失败时目标保持暂停。
- Watch / Memory / Disassembly：暂停、切帧、单步、继续后刷新正确；地址范围和长度上限提示生效。
- Build before Debug：构建失败/取消不启动调试；成功后自动刷新 ELF 并进入 main。
- 既有 SmartX/RTxx 工程：`flash_backend=command` 时仍使用原 `flash_cmd`（R03 回归）。
- 串口 30–60 分钟浸泡、干净环境安装与 1 小时混合浸泡仍按原 T01–T12 记录。
