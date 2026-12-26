# DevDisk Manager

一块 SSD 在 Apple Silicon Mac、Intel Mac 和 Windows 11 x64 之间切换开发。0.6.0-preview.2 是 Rust 命令行预览版，带中文交互菜单。默认保留原件，首次使用可以先跑模拟盘。

[Windows 和 Linux 检查](https://github.com/imchaokoo/devdisk-manager/actions/workflows/rust-ci.yml) · [Mac 原生检查和通用包](https://github.com/imchaokoo/devdisk-manager/actions/workflows/macos-native.yml) · [迁移与恢复指南](docs/usage.md)

[明日试用清单](docs/trial-preview-2.md) · [MCP 盘点范围](docs/mcp-inventory.md)

## 快速试用

从 GitHub Actions 的一次成功构建下载对应的 Artifact，解压到电脑内置盘。Windows 选择 `devdisk-windows-x64`。Mac 的通用包内有一层 `.tar.gz`，解压后保留整个 DevDisk 目录。Mac 二进制使用本地临时签名，未经 Apple 公证。系统拦截时请核实来源或从源码构建。

| 操作 | Mac | Windows |
| --- | --- | --- |
| 打开中文菜单 | 双击 DevDisk.command | 双击 DevDisk.cmd |
| 持续检测插入 | 双击 Watch.command | 双击 Watch.cmd |
| 停止检测 | 在监听窗口按 Ctrl+C | 在监听窗口按 Ctrl+C |

首次试用建议选 **10 无盘自检**，或运行 `devdisk-manager self-test`。程序只用临时样例，模拟第一份文件完成后中断，再续传、校验和恢复。最后用 1 MiB 样例演练路径变化和重新识别，成功后清理样例。输出中的 `process_arch` 显示当前程序实际运行的架构。这一步不需要连接 SSD。

要查看本机占用可选 **9**。想试用独立终端时，先选 **8** 建立模拟盘，再选 **4** 打开终端，输入 `exit` 返回，最后选 **6** 检查占用。模拟盘使用本机磁盘空间，剩余空间紧张时跳过实际复制。

启动监听后，程序每 3 秒检查一次。识别到匹配的开发盘时显示路径、平台和盘 ID。输入 `y` 才打开独立开发终端。退出后不会修改原终端的 PATH 或系统启动设置。监听只在窗口开启期间运行，程序不会把自己加入登录项。

## 新盘与 IDE 迁移

刚接上硬盘时，先选 **14 新盘只读检查**。它按卷名列出挂载位置和 DevDisk 标记。若系统分区失败或设备消失，先看[首次分区与挂载检查](docs/usage.md#新盘第一次使用)。不要重复抹盘。

1. 已分好区的硬盘直接选 **15 首次接盘向导**。在 Mac 上分别选择 DevMac 和 Shared，在 Windows 上选已准备好的 NTFS 卷 DevWin。每次只处理选中的卷，确认前显示要保留和新建的目录。
2. 选 **16 拔插校验**。确认写入 1 MiB 样例，记下盘 ID 和摘要。关闭三个分区上正在使用的应用和文件，使用菜单 6 或系统安全弹出，确认整个设备已移除后再拔线。
3. 重插或换电脑后，菜单 1 选同一个卷，再选 16。程序只读检查现有样例。核对盘 ID 和摘要后，可以确认移除样例。详见[首次接盘与拔插校验](docs/usage.md#首次接盘与拔插校验)。

菜单 **13 IDE 配置和插件** 可在无盘时扫描 VS Code、IntelliJ IDEA 和 DataGrip。用菜单 1 选择已初始化的 Shared 后，在 13 里备份偏好与插件清单。换电脑后先对比，再逐文件恢复。恢复前关闭目标 IDE，保留输出中的 `undo` 编号，拔盘后也可回滚。Mac 应用本体仍用菜单 3 单独复制。

VS Code 仅合并受支持的编辑器偏好。可明确授权本机 VS Code 联网补装缺失的单个扩展。JetBrains 仅处理用户代码风格、配色、快捷键方案和插件目录清单。详见 [IDE 配置与插件](docs/usage.md#ide-配置与插件)。

## AI 开发工具迁移检查

菜单 **21** 或下面的命令可只读检查 Codex、Pi 和 Claude Code 的主目录是否仍在本机、是否指向预期开发盘以及本机原件备份是否存在。支持已经手工迁移到 DevDisk/AI 的 Mac 目录，以及按平台隔离的 DevDisk 目录。不要求已连接盘才能判定预期链接位置。

~~~sh
devdisk-manager ai-links /Volumes/DevMac/DevDisk
~~~

只检查路径和链接状态，不读取配置正文、不启动工具、不修复或删除任何数据。路径匹配不能代替实盘身份及运行验收。配置快照单文件恢复和离线回滚可通过菜单 **22、23** 操作；链接路径仍不允许写入。详见 [AI 迁移链接检查](docs/usage.md#ai-迁移链接检查)。

菜单 **24** 支持单个 AI 工具的完整主目录迁移、连接已有数据和迁回本机。默认预览并生成绑定源数据摘要的确认码，写入前必须退出工具。仅支持已登记、可信的开发盘。完整主目录可能包含密钥和会话，务必使用仅本人可访问的盘；原始数据始终保留。菜单 24 也支持在 SSD 缺失时预览并恢复明确选择的本机历史备份。详见 [AI 主目录迁移](docs/usage.md#ai-主目录迁移与恢复)。

菜单 **25** 支持三种 AI 工具常见用户 Skills 目录的盘点、单独导出到盘上版本库及指定版本安装。按内容摘要保存新版本，不覆盖已有本机 Skill，也不运行脚本。详见 [Skills 版本库](docs/usage.md#skills-版本库)。

菜单 **26 MCP 配置检查** 可检查默认用户目录或指定配置根目录，只输出结构问题和传输方式，不输出配置值。目前仅支持顶层 `mcpServers` JSON；不包含 Codex TOML 或 MCP 服务运行测试。

## SDK 多版本

没有外接盘时，菜单 **12 查找本机 SDK** 可只读查找 JDK、Maven、Gradle、Node.js、Python、Rust 和 Flutter 的常见目录。选好模拟盘或开发盘后，进入 **11 管理 SDK 版本**，可以导入、校验、选择版本或取消选择。切换只影响随后启动的 DevDisk 会话。

已导入两个 JDK 时，以下命令会为开发终端选择 JDK 21，并单次用 JDK 17 运行 Java。把 `./simulator` 换成你的盘目录即可用于实盘。

```sh
devdisk-manager sdk ./simulator list
devdisk-manager sdk ./simulator use jdk 21 --confirm
devdisk-manager env ./simulator --sdk jdk=17
devdisk-manager run ./simulator --sdk jdk=17 --confirm -- java -version
```

导入只接受可信的独立工具目录。包含 Git 元数据、已知凭据文件或外部链接时会中止。可在盘上按对应平台单独准备工具，详见[SDK 使用说明](docs/usage.md#sdk-版本管理)。

## 迁移前预览

`scan-apps` 单独按大小列出应用。`plan [盘根目录] [--json]` 估算本机各类目录占用，未接盘也可运行。`plan 来源 目标` 检查单个目录的实际复制条件。两种计划都不写文件。详见[迁移与恢复指南](docs/usage.md)。

## 实盘方案

先完成独立备份。对 1 TB 盘，一个可调整的起点是 500 GB APFS 的 DevMac、350 GB NTFS 的 DevWin 和 150 GB exFAT 的 Shared。按工具和模型大小调整。程序只在用户选定的现有卷下创建目录，不改分区表，不格式化，不设置加密。

| 卷 | 初始化方式 | 主要目录 |
| --- | --- | --- |
| DevMac | Mac 上菜单 15 选 DevMac | `DevMac/mac-arm64` 和 `DevMac/mac-x64` |
| DevWin | Windows 上菜单 15 选 NTFS 的 DevWin | `DevWin/windows-x64` |
| Shared | 任一系统菜单 15 选 Shared | `Shared/Documents`、`Models`、`Transfers` |

不同卷独立标识。共享卷仅作数据交换，不会自动启用开发工具。每个平台拥有独立的 Projects、SDK、Apps、Cache、Imports 和 Templates。GitHub 或 GitLab 保存已推送的项目变更，每个平台使用单独克隆。不会自动推送、合并或转移未提交文件。

## 能力和限制

- 应用与工具扫描、存储分类、导入 Mac 的 du 报告和本地 JSON 导出。扫描报告可能包含本机路径，请勿提交到公开仓库。
- 菜单 3 可多选普通目录。批量任务支持容量预检、文件进度和文件级续传。可校验备份并恢复到新目录。复制不会释放内置盘空间。没有自动删除源数据的命令。
- 支持选定 Mac IDE 的应用包复制及签名验证。Windows 安装型软件、系统级工具、驱动、Docker 虚拟机和数据库保持本机。SDK、便携程序和服务需要按平台准备。
- 支持三类单文件配置的备份、应用和离线回滚。只把确认不含隐私的模板放上盘。程序不自动安装或运行 MCP 服务及 Skills。
- 弹出前检查本程序会话，显式确认后请求系统弹出。第三方程序占用和多分区实际移除以系统提示为准，程序不会强制卸载。
- 模拟测试和构建通过不代表实盘完成验收。仍需验证特定硬盘盒的热插拔、长时间读写、休眠唤醒和目标系统兼容性。

## 从源码构建

使用 Rust 1.86 或更高版本，无需安装 Node 或桌面前端。第一次构建需要下载 Cargo 锁定的依赖。

```sh
cargo build --release --locked
cargo run --locked -- menu
cargo run --locked -- simulate --root ./simulator
cargo run --locked -- validate ./simulator
cargo run --locked -- env ./simulator --profile mac-arm64
cargo run --locked -- watch --root ./simulator --once
```

本地开发检查使用稳定版 Rust。

```sh
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

Windows 和 Ubuntu 的常规 CI 与 Mac 原生检查独立运行。Mac 工作流支持手动触发。每个可用的 Mac 构建机都会编译两种架构并打成通用包，测试则在该机器的原生架构上执行。
