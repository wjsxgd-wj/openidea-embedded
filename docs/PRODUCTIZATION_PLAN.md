# OpenIDEA Embedded 产品化实施计划

状态：0.2.0 实施与验收计划（当前进度见第 9 节和 `docs/REVIEW_REMEDIATION_PLAN.md`）
估算口径：1 名熟悉 Rust / OpenIDEA 插件 API / 嵌入式调试的开发者；包含开发、单元测试、文档和本地自动验证，**不包含**等待硬件/上游、用户真板验证时间。单位：人日（person-day）。

## 1. 总览与优先级

| 阶段 | 目标 | 估算 | 产出 |
|---|---|---|---|
| P0 产品基线 | 稳定、可诊断、空白/已有工程可用、调试常用功能齐 | **14–20 人日** | 可日常使用的 0.2 版本 |
| P1 体验补齐 | 导入已有工程、设备数据/CMSIS、串口增强、更多探针、UI 本地化 | **15–23 人日** | 接近成熟嵌入式插件体验 |
| P2 差异化 | SVD/高级工具、模板库、HIL、生态 | **10–20+ 人日** | 形成特色与规模 |

不建议一开始追求 EIDE/PlatformIO 的全部广度；先完成 P0，保证“新工程能用、调试可信、故障可查”。

---

## 2. P0：产品基线（建议先做）

### WP0 工程基线与发布自动化（1–2 人日）

**做什么**
- 固化 `scripts/verify.ps1`、`scripts/stress_agent.py`，每次提交跑自动门禁；
- `docs/VERIFICATION.md` 作为回归清单（U 系列只增不删）；
- 自动更新 `release-out/SHA256SUMS.txt`、签名包脚本参数化（版本号读取 manifest）；
- 版本/权限/README 变更检查。

**验收**
- `pwsh -File scripts/verify.ps1` 全通过；
- 版本升级只需改一处，产物签名/哈希/文档一致；
- 任何修复都必须关联 `VERIFY` 清单 ID。

**依赖**：无。

---

### WP1 稳定性、诊断与进程生命周期（2–3 人日）

**做什么**
1. 工具链/探针版本检查：
   - 检测 `arm-none-eabi-gcc`、`cmake`、`ninja`、`arm-none-eabi-gdb`、`probe-rs`、`JLinkGDBServerCL` 版本；
   - 版本不满足时在 UI 给出明确提示（如 GDB 最低版本、probe-rs 版本）。
2. 诊断包导出：
   - 一键导出：最近 GDB/MI 交互、J-Link/probe-rs Server stderr、Agent stderr、配置摘要（去除敏感字段）、版本信息；
   - 插件 Config/Debug 页提供“Export diagnostics”。
3. 探针生命周期：
   - 单工程单 Agent；空闲/停止后自动退出或复用；
   - 调试停止、Server 异常退出、插件卸载、IDE 关闭时无残留 `gdb`/`JLinkGDBServer`/`probe-rs`；
   - 串口关闭不阻塞请求循环（已有基础，补压力验证）。
4. 错误指引：
   - `probe-rs` USB timeout、`Could not connect target`、端口占用、权限拒绝等给出可操作建议；
   - 诊断日志明确区分“设备没回”与“插件拉取延迟”。

**验收**
- 自动测试覆盖：版本缺失/超时、诊断包生成字段完整性、异常退出清理（进程表检查）；
- 手动：人为断开探针/USB，UI 给出明确错误和建议，无孤儿进程；
- 连续 20 次 Start/Stop、插件重载后无残留进程；
- `VERIFICATION` 中 A01–A06、U23 等项保持通过。

**依赖**：WP0。

---

### WP2 设备数据 + Agent 原生烧录 + 新工程可用（5–7 人日）

**做什么**
1. 设备目标数据：
   - Agent 提供 `device.list` / target 查询（probe-rs 内置 target、手动内存布局、可选工程 YAML）；
   - 至少列出常用 Cortex-M 目标的名称、内核、Flash/RAM；
   - Config/新工程向导用选择器替代手填复杂路径（仍保留手动覆盖）。
2. Agent 原生烧录：
   - Flash 不再依赖工程里的 `flash_jlink.py` 等脚本；
   - Agent 支持：
     - J-Link Commander（`-device`、`-if`、`-speed`、loadbin/loadfile + reset/run）；
     - probe-rs download（`--chip`、ELF/HEX/BIN、地址）；
   - 支持 `.elf/.hex/.bin`、可选地址、擦除/复位/运行选项；
   - 生成的最小工程自动配好可用的 Flash 目标。
3. 新工程生成增强：
   - 生成后自动 Configure（可配置），失败时显示 CMake 输出；
   - 根据选择的设备/内存布局生成正确链接脚本、启动文件和 Flash 命令；
   - 支持覆盖保护与权限降级（已有）。
4. 配置结构：
   - `ProjectConfig` 增加 flash 文件/地址/后端/复位运行等字段；
   - 老配置通过 serde default 迁移，不破坏已有工程。

**验收**
- `pwsh -File scripts/verify.ps1` 全通过；
- 自动：模板生成 + CMake configure/build 测试；scaffold/flash 参数单测；
- 手动（真板）：空目录→生成→Configure→Build→Flash（J-Link 和 probe-rs 至少各一次）→Debug 到 main；
- 生成的工程中不存在调试脚本；J-Link/probe-rs 烧录由 Agent 直接执行；
- 现有 SmartX/RTxx 工程仍按旧方式可用（回归 R03）。
- `VERIFICATION` 中 N01–N05、T11/T12 更新为通过。

**依赖**：WP1；硬件复测需要用户批准。

---

### WP3 调试常用功能补齐（4–6 人日）

**做什么**
1. 表达式求值/Watch：
   - Debug 页增加 Watch 输入，Agent 用 GDB/MI `-data-evaluate-expression` 查询；
   - 暂停/切换帧时刷新；错误表达式显示错误。
2. 内存查看：
   - 输入地址/长度，`-data-read-memory-bytes` 读取并按十六进制/ASCII 显示；支持常用地址快捷键。
3. 断点增强：
   - 条件断点（condition）、日志断点（commands/silent/printf）、启用/禁用；
   - 运行到光标（临时断点）；
   - 断点列表/编辑器 `● BP` 标记保持一致。
4. 反汇编最小能力：
   - 当前函数/指定地址范围反汇编（GDB `/m` 或 `-data-disassemble`），只读展示。
5. 细节修复：
   - 启动/中断查询竞争、`Selected thread is running` 回归测试；
   - host/CP1252 编码警告处理或抑制；
   - 暂停/继续/单步后的状态与实际一致。

**验收**
- 自动：MI 解析、watch/memory/disassemble 响应解析单测；中间 stop 不查询测试；
- 手动真板（J-Link/probe-rs 各一次）：
  - 暂停时 Watch 表达式求值正确；
  - 内存读取正确；
  - 条件/日志断点按条件命中，启用/禁用生效；
  - Run to Cursor 在其它函数处能停到指定行；
  - 反汇编显示当前函数指令；
- 既有 U01–U23 不回归。

**依赖**：WP0；SVD 外设视图放 P1。

---

### WP4 构建诊断与产物选择（2–3 人日）

**做什么**
1. 构建诊断：
   - 解析 GCC/CMake/Ninja 输出中的 `file:line:col: error/warning`；
   - 生成可点击项，点击后在编辑器打开对应文件/行；
   - 输出面板与 IDE Problems 的集成若 API 不足，至少提供可点击日志链接。
2. `compile_commands.json`：
   - 生成的工程或 CMake preset 默认 `CMAKE_EXPORT_COMPILE_COMMANDS=ON`；
   - 检测已有工程的 compile_commands 位置并在 UI 提示。
3. 多产物：
   - Agent `file.glob` 结果按路径列出多个 ELF/HEX/BIN；
   - Config/Debug 增加产物选择，不再默认只取第一个 ELF；
   - 构建完成后自动刷新产物列表。
4. 构建体验：
   - 可选“Debug 前自动 Build”（复用已有 build/flash 链）；
   - 构建失败/取消/超时状态清晰，取消杀进程树（已有）。

**验收**
- 自动：GCC 错误解析单测（英文/中文/Windows 路径）；多 ELF 选择单测；
- 手动：故意制造编译错误，日志可点击跳到错误行；多产物工程能选到目标 ELF；
- CMake 生成/已有工程产出 `compile_commands.json`；
- 构建取消无残留进程。

**依赖**：WP0；多产物可与 WP2 并行。

---

### P0 总验收（发布门禁）

- 自动：`verify.ps1` 全通过；新增 WP1–WP4 单测；`stress_agent.py basic` 通过；
- 硬件矩阵（用户批准后）：J-Link + probe-rs 各完成启动/断点/Watch/内存/条件断点/停止/重载；空工程生成→Burn→Debug；串口 30 分钟；
- 文档：`SPECIFICATION`、`IMPLEMENTATION_PLAN`、`VERIFICATION`、`PRODUCTIZATION_PLAN`、`STRESS` 更新；
- 签名包/哈希/README 权限说明一致；无 `ide.commands` 依赖；无硬编码项目值。

---

## 3. P1：体验补齐（P0 后，15–23 人日）

| WP | 内容 | 交付/验收 | 估算 |
|---|---|---|---|
| WP5 | 已有工程导入：CMake/Makefile/Eclipse/CubeMX Makefile 流程；提取 include/宏/源文件/链接脚本 | 导入后 Build/Flash/Debug 可用；导入日志列出识别项；失败给手工步骤 | 3–5 人日 |
| WP6 | 串口增强：部分完成——USB 端口 VID/PID/厂商/产品/序列号、发送历史、断线自动重连、RTS/DTR/流控已实现；**暂不实现** HEX 原始字节显示、搜索高亮、保存路径选择 | 已实现项见 U84/U87/U88；HEX/搜索高亮/保存路径选择保留文档，后续可由 AI/贡献者实现；原有 S01–S12 不回归 | 3–4 人日 |
| WP7 | 设备数据增强：CMSIS-Pack 可选导入（内存布局/SVD/J-Link device/组件）、SVD 外设寄存器视图 —— **暂不实现**（保留文档，后续可由 AI/贡献者实现） | 未实施 | 4–6 人日 |
| WP8 | 探针与后端扩展：探针列表/序列号选择、OpenOCD/ST-Link/DAPLink/PyOCD 或通用自定义烧录；probe-rs 多探针选择 —— **暂不实现**（保留文档，后续可由 AI/贡献者实现） | 未实施 | 4–6 人日 |
| WP9 | UI 与本地化：中英文界面、Config 高级项折叠、快捷键（Build/Debug/Continue/Halt/Main/串口）、状态条动作化、首次引导 —— **暂不实现**（保留文档，后续可由 AI/贡献者实现） | 未实施；当前核心布局/文案已收口 | 2–3 人日 |

---

## 4. P2：差异化与生态（10–20+ 人日）

| WP | 内容 | 验收 | 估算 |
|---|---|---|---|
| WP10 | 工具集：ELF/Map 内存占用视图、栈用量分析、Cppcheck/clang-tidy、单元测试运行器（按需） | 每个工具均为可关闭面板，不影响主流程 | 5–10 人日 |
| WP11 | 模板/板卡库：外部模板机制 `templates/<id>/`（含通用 Cortex-M/RV32/RV64 模板）已实现；**暂不实现**常见板卡/RTOS 示例库与在线模板市场 | 通用模板从生成到构建已自动验证；板卡库/在线模板后续可由 AI/贡献者实现 | 3–5 人日 |
| WP12 | 硬件在环：压力脚本扩展 T01–T12 自动执行/报告，CI 可选硬件 runner | 报告可复现，失败附日志/缓冲计数 | 3–5 人日 |
| WP13 | 生态：MCP/AI 工具接口、macOS/Linux Agent 完整验证、插件市场发布自动化 | 干净机器安装→授权→构建/调试/串口全流程 | 3–5 人日 |

> **P2 范围决策（2026-12-28）**：P2 中可离线落地的子集已实现（ELF 内存占用视图、Cppcheck/clang-tidy 分析命令、RISC-V 通用最小工程脚手架、串口常用命令导出/导入等计划外增强，见 U85–U89）。
> 其余 P2/P3 项——**Keil/IAR 工程导入、板卡/RTOS 示例与在线模板库、Live Watch、完整 `.map`/Callgraph/栈用量/单元测试运行器、OpenOCD/ST-Link/PyOCD、多工程 workspace、MCP/AI 工具接口、8051/STM8/MIPS 等其它架构、ARMCC/ARMClang**——**暂不实现**，保留在本文档与 `docs/SPECIFICATION.md` 中，供后续由 AI/贡献者实现；本轮不再投入开发。P1 中未完成的 WP5/WP7/WP8/WP9 同样暂不实现。（通用外部模板机制与 `targets/base` 外置化已实现，见 U91。）

---

## 5. 建议的 5 天切片（示例执行顺序）

**Sprint 1（约 5 人日）**
- WP1：版本检查 + 诊断包 + 进程清理；
- WP4：GCC 错误可点击 + compile_commands + 多产物选择；
- 更新 `verify.ps1`/`VERIFICATION`，真板回归 1 次。

**Sprint 2（约 5–6 人日）**
- WP2：Agent 原生 J-Link/probe-rs 烧录、设备数据/内存布局选择、生成工程自动 Configure 与 Flash；
- 验收：空目录→Flash→Debug。

**Sprint 3（约 5–6 人日）**
- WP3：Watch/内存/条件断点/Run to Cursor/反汇编；
- 真板 J-Link/probe-rs 各跑一遍回归清单。

之后进入 P1（导入/串口/SVD/探针/UI）。

## 6. 风险、依赖与决策点

- **OpenIDEA 原生行号断点同步**：当前插件 API 无接口；需上游开放或继续使用编辑器右键/`● BP` 方案（不排在 P0 阻塞项）。
- **J-Link 原生烧录**：J-Link Commander 脚本/退出码/速度兼容需真机验证；若探针固件版本差异大，需保留自定义 flash 命令后备。
- **probe-rs USB 超时**：可能是探针/线材/目标低功耗行为，软件只能诊断/建议降速；需硬件侧确认。
- **CMSIS-Pack**：包体积/许可/解析成本高，放 P1；P0 仅使用 probe-rs target + 手动内存布局。
- **SVD 外设视图**：依赖设备数据来源，P1 实现；不要为每个芯片硬编码。
- **硬件验收**：所有 J-Link/probe-rs/真板测试需用户批准后执行；估算不包含等待板卡/探针时间。
- **版本/权限**：每次发布 Agent 哈希变化需重新授权；新增可选项前评估是否值得增加用户操作成本。

## 7. 立即可以确认的事项

1. 是否接受 P0 的 14–20 人日范围，先不追 EIDE 全功能？
2. P0 里 WP3 是否包含反汇编？若排期紧，可把反汇编移到 P1，P0 减 1 人日。
3. 新工程默认优先支持 probe-rs 还是 J-Link 烧录？两者都做，但验收顺序可按你手头板卡决定。
4. 后续硬件验证是否按“每个 Sprint 末尾集中一次”进行，减少打断。


## 8. 已确认决策（2026-12-25）

1. 按 P0（14–20 人日）范围先做，不追 EIDE 全功能。
2. 反汇编保留在 P0（WP3）。
3. J-Link 与 probe-rs 两边都做，均纳入验收。
4. 硬件验证节奏：每个 Sprint 末尾集中一次；**凡是需要真实调用 J-Link / probe-rs / 真板 / 真串口的测试全部由用户执行，Agent 只做代码和纯软件测试，不主动调用硬件工具。**

## 9. Sprint 进度

### Sprint 1（已完成）

- WP1（基础完成）：
  - `toolchain.detect` 增加 `arm-none-eabi-gdb`、`probe-rs` 版本检测并显示；补充 JLinkGDBServer 路径检测与缺失提示；
  - 新增 Agent 诊断环形缓冲（GDB/MI、GDB Server/Agent 生命周期，900 行上限）；
  - Config → Probe/Toolchain 的 **Diagnostics** 按钮导出 Agent/GDB/MI/Server/配置/调试/串口摘要；
  - 既有进程清理/会话清理保留并由 verify 检查。
- WP4（收尾完成）：
  - GCC/Clang `file:line[:col]: error|warning|note` 解析为可点击条目（含中文/Windows 路径单测）；
  - 生成工程开启 `CMAKE_EXPORT_COMPILE_COMMANDS=ON`；已有工程通过 `project.inspect.compileCommands` 检测并在 Config 提示位置；
  - Config Preferred ELF 与 Flash artifact 选择器；`file.glob` 支持 `.elf/.hex/.bin` 扩展名过滤，构建成功后自动刷新；
  - Debug 前自动 Build 选项（默认关闭）：构建成功刷新 ELF 后启动 Debug，失败/取消不启动并提示。

### Sprint 2（WP2 已实现，自动门禁通过；真板待用户验收）

- Agent：`device.list`（当时内置常用 Cortex-M 目标 + 外置目标包 `targets/` 中 HC32F460/CIU32L0 等家族、best-effort `probe-rs chip list`、可选 chip YAML 内存/内核解析；0.2.4 U91 已把 14 项内置目标迁到 `targets/base/`，Agent 不再含内置 MCU 表）；`flash.start` 原生 J-Link Commander / probe-rs download（ELF/HEX/BIN、地址、erase/reset/run、临时脚本清理）；probe-rs 自动从外置目标包解析并传入对应 target YAML；目标包校验、J-Link 多对一 `jlink_defaults` 与跨包冲突告警见 `docs/REVIEW_REMEDIATION_PLAN.md`；
- 插件：`ProjectConfig` 增加 `flash_backend/flash_file/flash_address/flash_erase/flash_reset/flash_run`，默认 `flash_backend=command` 保证已有工程行为不变；Config 增加目标选择/刷新和 Flash 配置区；
- 新工程向导：目标选择器、自动 Configure（可关闭）、自动写入 native Flash 配置与 ELF 产物；工程内仍不生成调试脚本；
- 验证：Agent 新增 flash/device/job cleanup 单测；插件新增 native flash 参数/旧配置迁移/命令回退/配置单测；`verify.ps1` 通过。

### Sprint 3（WP3 已实现，自动门禁通过；真板待用户验收）

- Agent：`debug.watch`、`debug.read_memory`、`debug.disassemble`、`debug.run_to`、`debug.select_frame`；条件/日志/禁用断点 via `-break-insert -c/-d` + `-break-commands`；停止/切帧自动刷新 Watch；CP1252 警告过滤；
- 插件/UI：Debug 页按需展开 Watch / Memory / Disassembly；断点启用/禁用与条件/日志内联编辑；编辑器命令 `embedded.debug.run-to-cursor`；暂停守卫覆盖全部新查询/命令；断点元数据随配置迁移并同步到 `● BP` 列表；
- 验证：Agent 新增 MI 解析/breakpoint spec/日志命令/watch 限制/编码过滤单测；插件新增断点元数据/watch/通知/暂停守卫/Build-before-Debug 单测；`verify.ps1` 通过。

### P0 当前状态

- 代码与自动测试：WP0–WP4 已实现并通过 `pwsh -File scripts\verify.ps1`。
- 补充（2026-12-26）：目标数据改为**外置目标包**（`targets/<id>/target.json` + 可选 probe-rs YAML），Agent 不再打包厂商 YAML；已提供 HC32F460（9 型号）和 CIU32L0（含 CIU32L051 全 4 型号，共 18 型号）两个独立目标包，新增家族只需放入目标包目录并刷新目标；自动测试通过。
- 尚待用户执行的真实验证：新工程真板 Flash→Debug（J-Link/probe-rs 各一次，含 HC32F460KETA 新工程）、条件/日志断点与 Run to Cursor、Watch/内存/反汇编、SmartX/RTxx R03 回归、串口与长时间浸泡、干净环境安装；完成前不得宣称这些项硬件通过。

### P2/P3 当前状态（0.2.4 本地增量，仅本机验证，未提交市场）

- **WP10（部分完成）**：
  - ELF 内存占用视图：Agent `memory.analyze` 纯 Rust 解析 ELF32/64 sections + symbols（无外部 size/nm 依赖），Config → Tools 显示 Flash/RAM/text/data/bss、sections 与最大符号；
  - 静态分析：可选 `analyze_cmd`（Cppcheck/clang-tidy），Tools 一键运行，Output 可点击诊断；`toolchain.detect` 报告 cppcheck/clang-tidy 可用性；
  - 暂不实现：完整 `.map` 文件视图、Callgraph、栈用量分析、单元测试运行器、CMSIS 配置向导（保留文档，后续可由 AI/贡献者实现）。
- **WP11（部分完成，U91 外部化）**：新工程模板不再硬编码在插件 WASM：`templates/<id>/template.json` + 文件提供模板（仓库含 `generic-cortex-m`、`generic-riscv32`、`generic-riscv64`），Agent 仅 `template.list` 扫描/读取外部目录，插件 `plan_from_template` 通用渲染 `{{placeholder}}` 并校验；引导页 Template/Core 选项由模板 manifest 动态生成。**暂不实现**板卡/RTOS 示例库与在线模板市场；真机待用户验证。
- **WP12（暂不实现）**：硬件在环 T01–T12 自动报告/CI 硬件 runner 保留文档，暂不实现；硬件验收仍由用户执行，插件不主动操作硬件。
- **WP13（部分）**：本地打包/签名/校验链已具备并保持“未验证不提交市场”；**暂不实现** MCP/AI 工具接口、macOS 完整验证与市场自动发布（保留文档，后续可由 AI/贡献者实现）。
- **计划外改进（已完成）**：串口 USB VID/PID/厂商/序列号、发送框 ↑/↓ 历史、断线自动重连（5 次退避，手动断开不重试）、常用命令 JSON 导出/导入（文件选择 + Agent `file.read`，粘贴回退，去重/上限 64）、RISC-V 最小工程脚手架。
- **U91 外部化**：Agent 删除内置 14 项 MCU 兜底表，迁到普通外置包 `targets/base/target.json`；`device.list` 只扫描外部 targets 包 + `probe-rs chip list`；新建工程模板全部外置 `templates/<id>/template.json` + 文件；插件删除硬编码模板与 core 列表，仅通用渲染/校验；`update-local.ps1` 同步 `targets/` 与 `templates/`，release 增加 `openidea-embedded-templates-<version>.zip`。
- **明确暂不实现的范围**：Keil/IAR 导入、板卡/RTOS 示例库与在线模板市场、Live Watch、完整 `.map`/Callgraph/栈用量/单元测试运行器、OpenOCD/ST-Link/PyOCD、多工程 workspace、MCP、8051/STM8/MIPS 等其它架构（以及 P1 未完成的 WP5/WP7/WP8/WP9）；项均保留在 `docs/SPECIFICATION.md` 与本文档中，后续可由 AI/贡献者实现。
- 自动门禁：Agent 68 测试、插件 65 测试、无头浏览器 45 项、workbench 233 ids、`verify.ps1` 全部通过；真实串口/新工具/ELF/RISC-V 真机验收仍待用户执行。
