# 发布与上架指南（plugin id `wjsxgd.embedded`）

发布者 id：`wjsxgd`（所有者 GitHub：<https://github.com/wjsxgd-wj>）  
插件 id：`wjsxgd.embedded`（发布者 `wjsxgd` 拥有 `wjsxgd.*` 前缀）  
源码仓库：<https://github.com/wjsxgd-wj/openidea-embedded>  
Release 地址：<https://github.com/wjsxgd-wj/openidea-embedded/releases>  
登记仓库：<https://github.com/l0ng-ai/openidea-plugins>

上架到默认插件市场的对象只有 **一个插件**（`wjsxgd.embedded`）。Agent 不是插件，不能单独上架，
它作为同一 GitHub Release 里的配套二进制发布，由插件引导用户下载后在权限页选定。

---

## 1. 公开仓库准备清单

- [ ] 在 GitHub 创建公开仓库（含 MIT `LICENSE`，根目录和 `plugin/` 各一份已就绪）。
- [ ] 推送源码；不要提交机器相关文件（`.cargo/`、`rust-toolchain.toml` 已在 `.gitignore`）。
- [ ] `plugin/Cargo.toml` 使用官方 SDK（`git = "https://github.com/l0ng-ai/openidea", tag = "v0.1.61"`）。
- [ ] 在 README 中写清：插件做什么、每个高风险能力为什么需要（`plugin/README.md` 与根 README 4.1 节已写）。
- [ ] 确认仓库里没有本机用户名、私有工具链目录等机器相关路径（Agent 探测代码中的常规 SEGGER/J-Link 安装路径可以保留）；`scripts/verify.ps1` 会扫描源码与脚本中的常见私有路径。
- [ ] 确认源码未混淆/未压缩，`plugin/web/` 是可读的原始 HTML/CSS/JS。

## 2. 构建与检查

安装官方 CLI（与目标 OpenIDEA release 对齐；本机已在 0.1.62–0.1.64 运行验证，组件仍按 v0.1.61 / API 1.24 构建）：

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.62 ide-host --bin openidea-plugin
openidea-plugin --version
```

Agent（仓库根目录）：

```sh
cargo test --workspace
cargo build --release -p openidea-embedded-agent
# Windows 产物：target/release/openidea-embedded-agent.exe
# Linux 产物：target/release/openidea-embedded-agent
```

Debian 13（含 WSL Debian）构建 Linux Agent 的前置与命令（已验证可编译并通过 `cargo test --workspace`）：

```sh
apt-get install -y build-essential pkg-config libudev-dev cargo rustc
# Debian 13 主仓库 rustc 1.85 不支持 let-chains，需 >=1.88；用 backports 的 rustc 1.99：
# apt-get install -y -t trixie-backports cargo rustc
CARGO_TARGET_DIR=/tmp/embedded-target-linux cargo build --release -p openidea-embedded-agent
```

（`serialport` 在 Linux 上依赖 `libudev-dev` 和 `pkg-config`。）

插件（`plugin/` 目录）：

```sh
openidea-plugin build          # cargo build --release --target wasm32-wasip2 + 复制到 dist/plugin.wasm + check
openidea-plugin check          # 单独再确认一次：清单、贡献点、组件、能力
```

`check` 会打印最终平台/API 信息、分类、命令数以及安装时用户要授予的能力。  
**`check` 必须通过且没有影响上架的警告**（分类不超过 3 个、id 合法、图标有效）。

提交插件市场前先跑一次预审查（本地可重复执行）：

```powershell
pwsh -File scripts\pre_review.ps1
# 本地尚未正式发版时可先跳过完整 verify：
pwsh -File scripts\pre_review.ps1 -SkipVerify -AllowDirty
```

预审查检查清单/贡献点/能力声明、私有路径与安全回归项、`cargo check` warning、`verify.ps1`、签名插件包与当前源码是否一致、组合安装包与 `SHA256SUMS.txt`、registry 草稿、`PUBLISHING.md` 哈希以及安装文档。未提交/未打 tag 或 `release-out` 仍是旧包时会明确失败，避免拿旧包去提交。市场提交前还必须通过通用安全检查：自动项目元数据读取（`mcu-tools.toml`、`CMakePresets.json`、`.openidea/settings.toml`、`.vscode/launch.json`、`chips/`）和 ELF/产物扫描必须 canonicalize 并做工程根目录 containment，文件与目录符号链接回归测试及 `verify.ps1`/`pre_review.ps1` 检查全部通过。

## 3. 签名与打包

只做一次（私钥不要提交到仓库、不要外传；公钥贴到登记仓库的 `publishers/wjsxgd.toml`）：

```sh
cd plugin
openidea-plugin keygen wjsxgd.key
# 终端会打印公钥（base64），记下来
```

已生成的发布者密钥（本地，已被 `.gitignore` 忽略）：

- 私钥文件：`.release-keys/wjsxgd.key`（**务必离线备份，不要提交/外传**）
- 公钥：`8ZpTbSmZ5BxR/que/aofT79jZfgOySc7UjqYWJZ5iVQ=`

> 本机开发环境没有安装 Windows 版 CLI；可用官方 Linux 版 `openidea-plugin-linux-x86_64`
> 在 WSL（Debian）里对 `/mnt/g/...` 下的仓库执行 `check` / `pack`，见下方输出示例。
> 每次重新构建 `plugin/dist/plugin.wasm` 后需重新 `pack`，包文件和 SHA-256 会变化。

每次发版：

```sh
openidea-plugin build
openidea-plugin pack . --key wjsxgd.key --publisher wjsxgd
# 产出：wjsxgd.embedded-0.2.7.oiplugin
```

产物包内应包含：`plugin.toml`、`dist/plugin.wasm`、`web/*`、`icons/*`、`README.md`、`LICENSE`、
`SIGNATURE.json`（`publisher` / `key` / `signature`）。

本次 v0.2.8（本地已构建，当前构建号 **0.2.8.016**，待发布：在 0.2.7 基础上新增 cJTAG 支持 + `mcu-tools.toml` 调试/烧录元数据 + 工作台/Output UI 改进 + Output/串口日志 Ctrl+A/Ctrl+C 复制 + 最近选择排序/串口位置恢复/共享速度说明 + Agent 失效句柄自动恢复 + 3 位构建版本段 + 自定义波特率历史 + 全部自动项目元数据读取/ELF 扫描 canonical containment；GD32VW553 cJTAG 已由用户实测通过）已用 `scripts/release.ps1` 构建并在 WSL 中通过 `check`（含打包后对 `.oiplugin` 的再次 `check`）：

- `release-out/wjsxgd.embedded-0.2.8.oiplugin`（390,385 字节，已签名 by `wjsxgd`）
- 插件包 SHA-256：`dc09132a98fabf7dcc93e99076dbf8d23be938b2b4ec5ac3a29143b845ba35a0`
- `release-out/openidea-embedded-targets-0.2.8.zip`（10,407 字节，包含 `targets/` 下 base 入门包、HC32F460/CIU32L0 及说明）
- 目标包 SHA-256：`3bcab50a04df1691e01b6f4425977b85f8ffac87f954c75056a632079ec40907`
- `release-out/openidea-embedded-templates-0.2.8.zip`（12,833 字节，包含 `templates/` 下通用 Cortex-M/RV32/RV64 模板包及说明）
- 模板包 SHA-256：`250589cfcc1f190d5779eed22c9f2a90abc5d572767aa3ae40ad94c141723f95`
- `release-out/openidea-embedded-agent-windows-x86_64.exe`（5,139,974 字节，构建号 0.2.8.016）
- Windows Agent SHA-256：`2236c2fa3cf7390fb5c635cd6fe2d3a46c51effa9d900a89978073010de78dcd`
- `release-out/openidea-embedded-agent-linux-x86_64`（3,390,064 字节，在 WSL Debian 13 构建）
- Linux Agent SHA-256：`f82c19fb8fa6ece81b5be27c61f1e68db71473025a1b65736daf3a9f40217d74`
- `release-out/openidea-embedded-bundle-0.2.8-windows-x64.zip`（2,229,155 字节，含 Agent、`.oiplugin`、`targets/`、`templates/`、`INSTALL.md`）
- Windows 组合包 SHA-256：`1ee9f56bfc3cf06d5e34240e51021af4144ffff5a39c6da3a4a85f14cfce9f80`
- `release-out/openidea-embedded-bundle-0.2.8-linux-x64.zip`（1,716,963 字节，含 Linux Agent、`.oiplugin`、`targets/`、`templates/`、`INSTALL.md`）
- Linux 组合包 SHA-256：`07c080735d5ef12129f2cbb7c686dcb919d19e78acce451dceab59e724c314de`
- `release-out/SHA256SUMS.txt`（包含上述全部资产）

`release-out/` 和 `.release-keys/` 均已 gitignore，不会进入仓库。

> 范围说明（2026-12-30）：0.2.7 在 0.2.6 基础上增加 J-Link cJTAG（Flash/Debug；probe-rs 明确拒绝 cJTAG；GD32VW553 cJTAG 已由用户实测通过）、`mcu-tools.toml` `[debug]`/`[flash]` 只读元数据自动填充（保留用户编辑并拒绝不安全 `flashFile`）、多产物时优先选择与当前 preset 匹配的 ELF，以及工作台按钮仅图标着色/Embedded 标题同排/Output 右键 Clear output/Output 日志按行着色（红 `✖`/黄 `⚠`/绿 `✔`，文件名安全匹配，DOM 纯文本增量渲染），并修复 OpenIDEA 主机关闭/回收进程句柄后插件继续复用失效 Agent 句柄导致 `Cannot write to Agent: ... no process N ...` 反复报错的问题（写失败清空会话，下一次操作自动重启 Agent），以及把 Debug Speed/Port、串口 Baud、TX gap/RX idle 数值字段改为可直接键入的文本框并施加显式整数边界（Speed 100–50000 kHz、Port 0 或 1024–65535、Baud 300–4000000 且保留 ▾ 常用波特率菜单与项目级 `serial_baud_history` 自定义历史、串口间隔 0–5000 ms）；新增 3 位构建号段（`BUILD_NUMBER`，`release.ps1` 每次构建自增，当前构建 `0.2.8.016`），Plugin 与 Agent 状态栏/Tools 显示版本并可通过 diagnostics 查看；项目重新检测时若三个目标身份字段（Target profile/J-Link device/probe-rs chip）全部为空（重装/存储重置）则自动恢复完整 `mcu-tools.toml` 元数据（含 cJTAG），仅部分为空时只补对应空字段并保留显式 SWD/速度/Flash 配置；**Apply project metadata** 按钮可强制重新应用 `mcu-tools.toml` 的 debug/flash/build 元数据，无元数据时返回明确错误并禁用按钮；Flash 前校验当前协议与 `mcu-tools.toml` 项目元数据，不一致时拒绝启动并提示；所有自动项目元数据读取（`mcu-tools.toml`、`CMakePresets.json`、`.openidea/settings.toml`、`.vscode/launch.json`、`chips/`）、项目扫描/ELF glob 与 `memory.analyze` 均对规范路径做工程根目录 containment，拒绝指向工程外的文件或目录符号链接；Flash 输出增加重复 J-Link 诊断折叠与 output flood 保护（累计抑制 200 行即终止进程树并报告）；`mcu-tools.toml` 元数据改为仅首次应用（`mcu_tools_prefilled`）避免覆盖用户显式保存的默认值配置，Flash 任务增加 120 秒默认超时并杀进程树回收，Agent 停止/版本 ping 失败时清空或标记版本缺失；Output 日志增量渲染补充 400k 上限裁剪与连字符文件名安全匹配；Output 日志与串口接收日志支持点击后 `Ctrl+A` 全选、`Ctrl+C` 复制（仅限当前日志区，拖选复制选区）；串口波特率输入框移除重复的原生 datalist，仅保留 `▾` 常用值/已保存自定义值菜单；配置项生效性复核补充：明确 Probe speed 由 Flash/Debug 共用并在 flash/debug 日志记录 protocol/speed，修复保存的串口面板位置重载后未恢复，最近选择的 Preset/Target profile 按项目记忆（`preset_history`/`target_history`，上限 16）并排在工具栏与 Config 列表最前，工具栏与 Config Preset 列表顺序一致，旧 Agent 未返回 `agentVersion` 时界面提示 `Agent — (update Agent)`。0.2.6 已通过市场 PR #1219 合入 registry（当前市场条目保留 0.2.2 与 0.2.6）；0.2.8 提交时应保留 0.2.2/0.2.6 并追加 0.2.8，不列入含符号链接安全问题的 0.2.7 构建。**Keil/IAR 导入、板卡/RTOS 示例模板库与在线模板市场、Live Watch、完整 .map/Callgraph/栈用量/单测运行器、OpenOCD/ST-Link/PyOCD、多工程 workspace、MCP、8051/MIPS 等其它架构暂不实现**，保留在 `docs/SPECIFICATION.md` 与 `docs/PRODUCTIZATION_PLAN.md` 供后续 AI/贡献者实现。

## 4. 创建 GitHub Release

在仓库 Releases 创建 tag（如 `v0.2.8`），上传同一版本的全部资产：

```
wjsxgd.embedded-0.2.8.oiplugin
openidea-embedded-targets-0.2.8.zip
openidea-embedded-templates-0.2.8.zip
openidea-embedded-agent-windows-x86_64.exe
openidea-embedded-agent-linux-x86_64
openidea-embedded-bundle-0.2.8-windows-x64.zip
openidea-embedded-bundle-0.2.8-linux-x64.zip
SHA256SUMS.txt
```

组合安装包由 `scripts/release.ps1` 自动生成，包内平铺 Agent、`.oiplugin`、`targets/`、`templates/` 和 `INSTALL.md`，
用户解压到一个目录后安装 `.oiplugin`、选定同目录 Agent 即可使用；单独资产仍保留用于增量更新。

生成校验和：

```sh
shasum -a 256 wjsxgd.embedded-0.2.8.oiplugin openidea-embedded-targets-0.2.8.zip openidea-embedded-templates-0.2.8.zip openidea-embedded-agent-windows-x86_64.exe openidea-embedded-agent-linux-x86_64 openidea-embedded-bundle-0.2.8-windows-x64.zip openidea-embedded-bundle-0.2.8-linux-x64.zip
```

注意：

- `.oiplugin` 的下载 URL 在登记文件里要写完整 release 资产地址；
- Agent 可执行文件名必须能让 IDE 以 `openidea-embedded-agent` 解析（Windows 下 `.exe` 后缀可省略）；
  若加平台后缀，用户下载后重命名或在权限页手动选择该文件即可；
- 发布前在一台干净机器上验证：安装 `.oiplugin` → 下载 Agent → 授权并选定 Agent →
  打开 Embedded → 构建/串口/调试。
- 带 `SIGNATURE.json` 的包在本地安装时，IDE 会用当前 `market-index.json` 校验发布者公钥；
  如果发布者尚未出现在市场索引中（首次上架 PR 未合并前），`从插件包文件安装…` 会拒绝该签名包。
  首次上架前可用本地/自建 index（`openidea-plugin index ... --key ...`）或临时未签名包做验证；
  registry PR 合并、官方索引更新后，用户即可直接安装 Release 里的签名包。

## 5. 向社区登记仓库提交 PR

Fork <https://github.com/l0ng-ai/openidea-plugins>，首次提交两个文件。

### `publishers/wjsxgd.toml`

```toml
name = "wjsxgd"
owners = ["wjsxgd-wj"]       # 允许修改条目的 GitHub 账号
keys = ["<keygen 打印的公钥>"]
revoked-keys = []
```

### `plugins/wjsxgd.embedded.toml`

```toml
repository = "https://github.com/wjsxgd-wj/openidea-embedded"
# 可选：在“为当前项目推荐”中出现，最多 8 项（项目相对路径/目录，不支持通配符）
suggest = ["CMakePresets.json", "mcu-tools.toml", "Kconfig", "chips"]

[[versions]]
version = "0.2.8"
package = "https://github.com/wjsxgd-wj/openidea-embedded/releases/download/v0.2.8/wjsxgd.embedded-0.2.8.oiplugin"
sha256 = "dc09132a98fabf7dcc93e99076dbf8d23be938b2b4ec5ac3a29143b845ba35a0"

[[versions]]
version = "0.2.6"
package = "https://github.com/wjsxgd-wj/openidea-embedded/releases/download/v0.2.6/wjsxgd.embedded-0.2.6.oiplugin"
sha256 = "819f42805cc1fccc4030aee6bc090e734cc5665f6ac1e8ce50d285bfde7a95ec"

[[versions]]
version = "0.2.2"
package = "https://github.com/wjsxgd-wj/openidea-embedded/releases/download/v0.2.2/wjsxgd.embedded-0.2.2.oiplugin"
sha256 = "e034c3a25cc8dd937c82908e15e3ae0ebc4e31af7f11339b3fbd74e25a802d13"
```

提交 PR 后，登记仓库 CI 会：

1. 下载 `.oiplugin` 并校验 SHA-256；
2. 用最新 OpenIDEA release 运行 `openidea-plugin check`；
3. 用 `publishers/wjsxgd.toml` 里的公钥验证 `SIGNATURE.json`；
4. 生成 `index.json` 并镜像包；OpenIDEA 的工作流会在一小时内把索引合并进 release 的
   `plugins-index.json`。

维护者会人工审核：公开源码仓库与许可证、源码与包一致、申请的能力及 README 中的理由、
是否与现有插件重复。新发布者和新插件首次审核较严格；之后版本更新只需通过检查并由维护者合并。

## 6. 发新版本

推荐用脚本完成版本同步、构建、签名打包与发布前校验：

```powershell
pwsh -File scripts/release.ps1 -Version 0.2.3
```

脚本需要：Windows PowerShell 7、可在 PATH 中调用的 Rust 工具链、WSL Debian 中已安装的 Rust（>=1.88，含 `libudev-dev`/`pkg-config`）、WSL 中可执行的 `openidea-plugin` CLI（默认 `/tmp/openidea-plugin-linux-x86_64`，可用 `-WslPluginCli` 指定；若只有官方 Linux CLI 的 `.gz`，用 `-PluginCliGz <path>` 传入由脚本解压到该路径），以及签名私钥 `.release-keys/wjsxgd.key`（或 `-KeyPath`）。

脚本执行内容：

1. 检查 git 工作区（未提交改动默认拒绝，`-AllowDirty` 可跳过），把 `Cargo.toml`、`plugin/Cargo.toml`、`plugin/plugin.toml`、`plugin/Cargo.lock` 的版本更新为 `-Version`，并替换 README/README.zh-CN/SPECIFICATION 中当前版本号引用；
2. 运行 Agent 测试并构建 Windows release Agent；运行插件测试并构建 wasm；
3. 在 WSL 构建 Linux release Agent；用 WSL 中的 `openidea-plugin` 对插件签名打包并 `check` 验证产物；
4. 生成 `openidea-embedded-targets-<version>.zip`、`openidea-embedded-templates-<version>.zip`、`SHA256SUMS.txt`，并在 `release-out/registry/plugins/wjsxgd.embedded.toml` 生成登记条目草稿；
5. 默认写入 `release-out/` 并运行 `scripts/verify.ps1`（`-SkipVerify` 跳过；`-SkipLinux` 可只做 Windows/插件部分；`-ReleaseDir <dir>` 可输出到临时目录演练，临时目录不会生成 registry 草稿或运行 verify）。

脚本完成后仍需人工确认：

1. 检查 `git diff`（尤其 README/SPECIFICATION 中自动替换的版本号与 `PUBLISHING.md` 中旧的哈希/大小说明）；
2. 把本次资产大小与 SHA-256 更新到本文件；
3. 提交改动并创建 tag：`git tag -a v<version> -m "OpenIDEA Embedded <version>"`，然后 `git push origin main refs/tags/v<version>`；
4. 创建 GitHub Release，上传新 `.oiplugin`、`openidea-embedded-targets-<version>.zip`、`openidea-embedded-templates-<version>.zip`、Windows/Linux Agent 与 `SHA256SUMS.txt`；
5. 在登记仓库 `plugins/wjsxgd.embedded.toml` 追加一个 `[[versions]]` 表（使用脚本草稿里的 `package` / `sha256`，**保留旧版本**以兼容旧 IDE）；
6. PR 通过后生效。

维护规则：新 OpenIDEA release 导致 `check` 失败时，维护者会开 issue；30 天内没有上架兼容版本会被下架。
签名密钥不变且不新增能力时，用户静默更新；新增能力需要用户重新授权。换密钥时用旧密钥执行
`openidea-plugin endorse "<新公钥>" --key wjsxgd.key --publisher wjsxgd`，把背书和两个公钥一起提交。

## 7. 备选：不等审核先分发

- 直接叫用户从 GitHub Release 下载 `.oiplugin`，在 **设置 › 插件 › 齿轮 › 从插件包文件安装…** 安装；
- 或者用 `openidea-plugin index <dir> --publisher wjsxgd --name "wjsxgd" --key wjsxgd.key`
  生成自建市场的 `index.json`，通过 IDE 的 `market_url` 指向它。

自建/本地安装不经过官方审核，但沙箱、授权和签名校验仍然生效。

## 8. CI 与依赖安全审计

`.github/workflows/ci.yml` 在 `push main` 与 PR 上运行：

- **Agent (windows-latest / ubuntu-latest)**：`cargo test --workspace --locked` + `cargo build --release --locked -p openidea-embedded-agent`；
- **Plugin (wasm32-wasip2)**：`cargo test --release --locked` + wasm 构建 + `scripts/check_workbench.py`；
- **Dependency audit (RustSec)**：用 `cargo-audit` 分别审计根 `Cargo.lock` 与 `plugin/Cargo.lock`；
- **Simulated integration stress (hardware-free)**：`scripts/stress_agent.py sim-debug`（模拟 GDB Server/GDB 的 probe-rs、probe-rs 预烧录与 J-Link 流程）与 `job-cancel`（长任务父子进程树取消），不需要真实板卡/串口。

依赖告警处理原则：优先升级到已修复版本；确实暂无法升级时，必须在 `docs/VERIFICATION.md` 记录 advisory 编号、影响范围与缓解/例外原因，不允许无记录忽略。本地安装了 `cargo-audit` 时，`scripts/verify.ps1` 会自动追加同样的审计检查。

## 外置目标包

- 目标包目录：`targets/`（仓库）；发布时打包为 `openidea-embedded-targets-<version>.zip` 上传到同一 GitHub Release，并纳入 `SHA256SUMS.txt`；每个家族一个子目录（`target.json` + 可选 probe-rs YAML），含 `base` 入门包。
- 模板包目录：`templates/`（仓库）；发布时打包为 `openidea-embedded-templates-<version>.zip` 上传到同一 GitHub Release，并纳入 `SHA256SUMS.txt`；每个模板子目录含 `template.json` + 模板文件（详见 `templates/README.md`）。
- 本地脚本 `scripts/update-local.ps1` 会把 `targets/` 同步到 Agent 可执行文件旁的 `targets/`；用户下载 zip 后也可解压到 Agent 旁，或放入 `%APPDATA%\openidea-embedded\targets`、`~/.config/openidea-embedded/targets` 或项目 `.openidea/embedded-targets`。
- 已包含示例包：`hc32f460`（9 型号，含 `jlink_defaults` 歧义默认映射）、`ciu32l0`（CIU32L051 等 18 型号）。新增家族只需增加目标包并刷新目标，无需重编译 Agent；包通过 schema 1 校验（core/Flash/RAM 必填，非法 variant 会告警并跳过）。
- 干净机器安装必须同时安装插件 `.oiplugin`、Agent 和 targets zip，并在 Config 点击 Refresh targets 确认目标包已加载。
