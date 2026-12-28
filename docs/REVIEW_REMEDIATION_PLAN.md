# OpenIDEA Embedded 全局审查修复计划

状态：Phase 1–2、Phase 3（U57/U59）与发布收口（U60）已完成并通过 `scripts/verify.ps1`；额外修复 U61（Agent 端 J-Link 别名解析）与 U62（probe-rs load 启动前原生烧录后 reset-halt）；U58（后端抽象）明确后移为 0.2 后技术债；硬件/真串口/干净机器验收待用户执行。  
基线：分支 `feat/p0-productization`，HEAD `6cf43e6`（2026-12-26 全局审查）；修复交付版本 `0.2.0`（随后按上架审查继续发布 `0.2.1`、`0.2.2`，追加 U67–U70；PR #1123 已合并进入官方插件市场）  
约束：只做代码与纯软件测试；J-Link/probe-rs、真实板卡、真实串口、烧录/调试和干净机器最终验收由用户执行；不修改已有 SmartX/RTxx 测试工程。  
权威问题清单：`docs/VERIFICATION.md` 的 `U46–U60`。每项完成后更新状态、回归验证和必要文档，再运行 `pwsh -File scripts/verify.ps1`。

## 1. 修复项总表

| ID | 优先级 | 问题摘要 | 修复方向 | 验收 / 自动测试 | 阶段 |
|---|---|---|---|---|---|
| U46 | P0 | 外置目标包未进入发布安装闭环；版本仍为 0.1.0，`verify.ps1` 硬编码旧包名 | 生成 `openidea-embedded-targets-<version>.zip`；安装 README 写明目标包放置位置；版本号尽量单一来源；`verify.ps1` 检查版本/包内容/目标包资产/SHA | 目标包 zip 存在且在 `SHA256SUMS.txt`；README 安装步骤完整；版本检查与 package/registry/PUBLISHING 一致；`verify.ps1` 通过 | 1 |
| U47 | P0 | 反汇编使用 `-data-disassemble -- 0`，但解析器只认扁平 `asm_insns`，真实 MI 输出可能为空 | 改用 mode 1（assembly only），或同时支持 mode 0 的 `src_and_asm_line/line_asm_insn` 嵌套结构 | 添加真实 MI fixture 测试（mode 0/1），命令构造与解析一致；纯软件验证 | 1 |
| U48 | P0 | probe-rs 的 `to_main()`/`reset()` 仍发送 `monitor reset halt`，与启动路径注释/规格冲突 | 按后端封装 reset/halt 序列；probe-rs 使用不会停在 `PC=0/__Vectors` 的受支持方式 | 命令构造单测覆盖 J-Link/probe-rs 的 start/reset/to_main；用户真板复测 | 1 |
| U49 | P0 | J-Link device → probe-rs chip 映射多对一，`find`/`find_map` 盲选第一个；`HC32F460xE` 会选 JETA 而非 KETA | 仅在唯一候选时自动映射；多候选时给出明确提示并保留用户输入，或按精确 variant 规则处理；UI 与插件共用规则 | 多 variant 歧义单测（HC32F460xC/xE）；UI 与后台选择结果一致；旧配置不被静默改成错误 variant | 1 |
| U50 | P0 | 脚手架 probe-rs flash target 缺少外部目标 `--chip-description-path`；J-Link 无对应 target，后端不对称 | 生成 flash target 时按实际配置写入芯片描述路径/协议/速率，或统一由 Agent 原生 flash 执行并明确文档 | 生成文件单测断言外部目标 YAML 参数；probe-rs/J-Link 两种脚手架行为测试 | 1 |
| U51 | P1 | 串口读/写异常退出后 Agent 会话/线程未回收；插件收到 `serial.closed` 不关闭；前端 6 秒超时后插件 `serial_connecting` 仍可能卡住 | Agent 自动清理断开会话并停止另一端线程；插件发送关闭兜底；实现真实连接超时与状态复位 | 模拟读写失败/断开/重连单元测试；连接状态超时测试；无残留会话/线程；用户真串口复测 | 2 |
| U52 | P1 | 调试生命周期清理不完整：GDB 退出后 Server 可能残留；Stop 只杀直接进程；插件 sessions 只增不删；暂停态 Server 崩溃可能不触发轮询 | GDB 退出时结束同会话 Server；统一进程树清理；增加项目关闭/空闲回收；暂停态保持必要轮询兜底 | 异常退出清理单测/进程检查；会话生命周期测试；暂停态错误事件可见；用户真板复测 | 2 |
| U53 | P1 | `job.output`/`debug.console` 低优先级队列静默丢行无溢出提示；Linux 取消只 TERM 直接 pid，不杀进程树 | 溢出计数并发送显式通知；Linux 使用进程组并 TERM→超时 KILL；Windows 保留任务树清理 | 队列溢出通知测试；Linux/Windows 取消进程树测试；`verify.ps1` 压测通过 | 2 |
| U54 | P1 | `debug_startup_stop` 无条件置位，`run_to_main=false`/初始 attach stop 可能被永久吞掉 | 仅在实际排队 continue/run-to-main 时设置；在 halted/stopped 状态正确清除/判定 | 新增 `run_to_main=false` 启动与后续 stop 状态单测 | 2 |
| U55 | P1 | `toolchain.detect` 同步启动一次性 Agent、无超时并阻塞插件线程；J-Link 版本未真正检测 | 复用持久 Agent 异步检测并增加超时；J-Link 版本查询纳入统一 tool 探测 | 插件异步 pending/超时测试；检测结果字段测试；不阻塞 ping/串口请求 | 2 |
| U56 | P1 | probe-rs flash 把 `reset` 和 `run` 合并为 `--reset`，与配置语义不一致 | 按 probe-rs 实际能力映射；不支持独立组合时在 UI/文档明确说明并校验 | flash 参数单测覆盖 reset/run 四种组合 | 2 |
| U57 | P2 | 目标包 schema 未校验、缺字段 variant 仍可选、跨包同名冲突、`probeRsChip` 覆写后 YAML 解析不匹配、单 Flash/RAM 模型限制 | 增加 schema/必填校验、跨包冲突告警、按 `probeRsChip` 解析；为多内存区域扩展 schema 留接口 | 非法包/缺字段/重复变体/覆写 chip 测试；目标选择不会保留旧内存布局 | 3 |
| U58 | P2 | 后端差异分散在 `if backend ==`，扩展到 OpenOCD/ST-Link 成本高 | 抽出 `DebugBackend`/`FlashBackend` 能力描述或命令构造层；先覆盖现有两个后端 | 现有后端命令构造/行为测试保持通过；调试逻辑不依赖具体分支扩散 | 3（可后移） |
| U59 | P2 | 含本机私有工具路径；WS relay 死代码/依赖与过期权限提示；未使用字段/函数/依赖 warning | 移除 Agent/插件本机私有路径；删除确认不用的 WS 路径和依赖；清理 warning 和 `update-local.ps1` 权限文案 | `rg` 无私有开发路径；`cargo check` 0 warning；`cargo check` 不含死代码依赖 | 2–3 |
| U60 | P2/发布收口 | 根 README/VERIFICATION/SPEC/PRODUCTIZATION/IMPLEMENTATION_PLAN 过期或状态矛盾；发布版本、哈希、registry、PUBLISHING 未收口 | 同步文档状态和协议/测试/功能说明；统一版本为 0.2.0（或明确决定继续 0.1.0）；重建 Agent/插件/签名包/目标包并更新资产 | 文档交叉检查；版本字段一致；签名 `check` 通过；哈希/资产清单一致；用户干净机器验收 | 4 |

## 2. 分阶段执行顺序

### Phase 0：登记与基线（已完成本次计划）
- 已在 `docs/VERIFICATION.md` 登记 U46–U60，状态 `待修/待实施`。
- 任何代码修改前先按对应 U 项检查是否会重复历史问题。

### Phase 1：P0 发布/功能阻断（U46–U50）
目标：先修会在发布或核心调试/烧录中直接失败的问题。
1. U47 反汇编 MI 模式与解析器对齐，补真实输出 fixture。
2. U48 probe-rs reset/halt 路径统一。
3. U49 J-Link→probe-rs 映射歧义处理，补多 variant 测试。
4. U50 脚手架 flash target 按后端补齐芯片描述参数/统一策略。
5. U46 目标包发布 zip、安装说明、版本单点化与 `verify.ps1` 版本/资产检查。

出口：新增测试全部通过；`pwsh -File scripts/verify.ps1` 通过；目标包 zip 与安装文档齐全；未执行硬件项不标为通过。

### Phase 2：P1 稳定性与生命周期（U51–U56、U59）
目标：清理真实使用中的卡死、泄漏、静默丢日志和状态不一致。
1. U51 串口异常断开回收、插件关闭兜底、连接超时状态复位。
2. U52 调试异常退出/Stop/会话回收/暂停态轮询。
3. U53 输出溢出显式提示与 Linux 进程树取消。
4. U54 启动 stop 抑制标志修正。
5. U55 异步工具链检测与版本信息补全。
6. U56 probe-rs flash reset/run 语义明确。
7. U59 私有路径、死代码/死依赖、warning 清理。

出口：生命周期/并发/溢出测试通过；无遗留进程/线程测试；`verify.ps1` 通过；`cargo check` 0 warning。

### Phase 3：P2 扩展性与清理（U57–U58）
目标：降低后续增加 MCU 家族/调试后端的成本。
- U57 目标包校验与 schema 扩展；至少完成 schema/必填/冲突/`probeRsChip` 修正。
- U58 后端能力抽象；可作为 0.2 之后技术债，但需在计划中保留。

### Phase 4：版本与发布收口（U60）
1. 统一版本（建议 0.2.0）：`plugin/plugin.toml`、根/插件 Cargo、`verify.ps1`、PUBLISHING、registry、文档。
2. 重建 Windows/Linux Agent、插件 wasm、签名 `.oiplugin`、`openidea-embedded-targets-<version>.zip`。
3. 更新 `SHA256SUMS.txt`、PUBLISHING、registry、README 安装与限制说明、所有 VERIFICATION 状态。
4. 运行最终 `cargo check`、`verify.ps1`、必要 stress；确认无私有路径/无泄漏/无静默丢日志。
5. 交给用户执行：干净机器安装、目标包选择、J-Link/probe-rs Flash+Debug、旧工程回归、串口重连/浸泡、既有 SmartX/RTxx R03。

## 3. 完成定义（Definition of Done）

每个 Uxx 完成必须同时满足：
- 代码修复且新增/更新自动测试能复现原问题并验证修复；
- 不违反通用性、硬件边界、单 docked WebView、无 `ide.commands`/无原生运行配置依赖等约束；
- 对应 `docs/VERIFICATION.md` 状态、实现说明和验证方式更新；
- `pwsh -File scripts/verify.ps1` 通过（或在无法运行时明确说明并给出替代验证）；
- 涉及硬件的项只标“自动通过，待用户真板/真串口验收”，不得提前宣称硬件通过。

## 4. 建议节奏

- Phase 1（P0）：建议优先 1 个开发批次完成，约 2–3 人日。
- Phase 2（P1）：约 3–5 人日，可与 Phase 1 末尾并行审查。
- Phase 3（P2）：约 2–4 人日；U58 可按需要后移。
- Phase 4（发布收口）：约 1–2 人日；不含用户硬件/干净机器验收等待时间。

总估算约 8–14 人日（纯软件开发与自动验证），硬件最终验收由用户执行。

## 5. 0.2.2 之后（2026-12-28 更新）

| 项 | 内容 | 状态 |
|---|---|---|
| U67–U69 | 上架安全修复（preset 参数注入、J-Link 字段校验、J-Link GDB Server 仅监听回环） | 已随 0.2.1/0.2.2 发布并合并 registry PR #1123 |
| U70 | Windows Float/Window 工具窗口 WebView2 上游修复 | 上游 issue #14271 已修复、PR #14372 已合入 OpenIDEA main；待包含修复的 OpenIDEA release 在 Windows 复测 |
| U71 | 发版自动化 `scripts/release.ps1` | 已新增，临时目录全流程与版本号更新验证通过 |
| U72 | 依赖安全审计 CI（`cargo audit` 根/插件 lockfile） | 已新增 CI `audit` job 与 `verify.ps1` 门禁检查；首轮 CI 全绿（run 52239881020） |
| U58 | `DebugBackend`/`FlashBackend` 抽象 | 已完成：J-Link/probe-rs 策略集中在 trait 实现与工厂，无运行期 `if backend ==` 分支 |
| U73 | 目标包 schema 2 多 Flash/多 RAM 区域模型 | 已完成：校验/兼容/重叠与冲突检测，YAML 多区域自动展开 |
| U74 | 无硬件模拟调试/长任务取消/串口环形缓冲压测 | 已完成：`sim_debug_tool` + `stress_agent.py` 新 modes + CI stress job + 串口压测单测 |
| U75 | `job.cancel` 重复/乱序 `job.exit` 与进程树清理顺序 | 已修复：原子 `exit_claimed` + 先杀进程树再 abort，`job-cancel` 压测通过 |
| U76 | RISC-V 工具链检测与调试辅助（GCC/GDB 探测、无 ARM GDB 时自动选 RISC-V GDB、probe-rs YAML core 映射） | 已完成：工具链检测/工作台显示/配置回退/core 映射与测试；构建命令仍需手工配置，真机待用户验收 |
| U77 | Preset 手填与引用、Target profile 可选/可手输、目标选择写回修复 | 已完成：可编辑 Preset/Target 输入 + datalist、`target_profile` 持久化、目标选择保存修复；UI 交互待用户确认 |
| U78 | 发版脚本未同步根 `Cargo.lock` workspace 包版本 | 已修复：`release.ps1` 同步根 lockfile 并重跑 0.2.3 发版全流程通过；`verify.ps1` 增加 lockfile 版本检查 |
| U79 | Toolchain family/GCC 选择、多 ARM/RISC-V 候选检测与 `{cc}` 占位符 | 本机实现并自动验证通过；尚未提交市场，待本机 UI/用户验证后再发布 |
| U80 | 多个手动 Preset 名称的保存、选择与 `{preset}` 当前值引用 | 本机实现并自动验证通过（`saved_presets` + 保存预设 + 下拉/标签选择）；尚未提交市场 |
| U81 | Config 左侧标签栏（Preset/Build/Flash/Debug）与顶部 Config/Debug/Output 顺序 | 本机实现并自动验证通过；尚未提交市场 |
| U82 | Config 字段标签居左、控件居右并左对齐 | 本机实现并自动验证通过；尚未提交市场 |
| U83 | P0/P1 体验收口（文案/响应式/多预设边界/工具链提示/无头 UI 测试/寄存器名与 SP/Target 多区域与警告/清除与摘要） | 本机实现并自动验证通过（无头浏览器 45 项含 U84/U85–U89 + Agent 68/插件 65 测试）；尚未提交市场 |
| U84 | 串口 TX 间隔/RX 空闲移入串口面板；补齐数据位/校验/停止位/流控/DTR/RTS 配置 | 本机实现并自动验证通过（Agent 68/插件 65 测试 + 无头浏览器 45 项）；真串口特殊参数待用户验证；尚未提交市场 |
| U85 | P2：ELF 内存占用视图（纯 Rust ELF32/64 解析 + Config Tools 页） | 本机实现并自动验证通过（Agent/插件单测 + 无头 UI）；真实工程 ELF/大 ELF 待用户抽检；尚未提交市场 |
| U86 | P2：Cppcheck/clang-tidy 静态分析命令、可点击诊断、工具链探测 | 本机实现并自动验证通过；真实 analyzer 输出待用户验证；尚未提交市场 |
| U87 | 计划外：串口 USB VID/PID/厂商/序列号、发送历史、断线自动重连 | 本机实现并自动验证通过；真实 USB 串口拔插/复位重连待用户验证；尚未提交市场 |
| U88 | 计划外：常用命令 JSON 导出/导入（文件导入 + 回退粘贴，去重/上限） | 本机实现并自动验证通过；真实文件选择器/编辑器打开待用户验证；尚未提交市场 |
| U89 | P2：RISC-V 最小工程脚手架（RV32/RV64 通用启动/链接/CMake toolchain + 引导页选项） | 本机实现并自动验证通过；真实 RISC-V GCC 构建与板卡路径待用户验证；尚未提交市场 |
| U90 | 文档范围收口：P2/P3 剩余项（Keil/IAR、模板/板卡库、Live Watch、完整 .map/Callgraph/栈用量/单测运行器、OpenOCD/ST-Link/PyOCD、多工程 workspace、MCP、8051/MIPS 等）暂不实现但保留文档并标注；修正过期文档描述 | 文档更新完成，`verify.ps1` 新增 Deferred scope documented 检查通过；不涉及代码改动 |
| U91 | 去除芯片/模板硬编码：Agent 内置 14 项目标表迁移外部 `targets/base`，新工程模板与 Core 选项从外置 `templates/` 加载，插件只做通用占位符渲染 | 本机实现并自动验证通过（Agent 68/插件 65 测试 + 无头浏览器 45 项 + verify 全通过）；外部模板/目标重新加载与真实构建待用户验证；尚未提交市场 |
