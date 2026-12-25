# 迁移与恢复指南

下文用 `devdisk-manager` 表示本机的程序文件。Mac 在解压目录中使用 `./devdisk-manager`，Windows PowerShell 使用 `.\devdisk-manager.exe`。除非明确注明，示例使用 Mac 路径。

## 第一次扫描

```sh
devdisk-manager doctor
devdisk-manager scan --json > inventory-tools.json
devdisk-manager scan-storage --json > inventory-storage.json
devdisk-manager scan-storage --audit ./mac_storage_audit.txt
```

默认扫描 PATH 中的文件和常见安装目录，读取应用版本元数据。加 `scan --versions` 会实际运行本机搜索路径中的版本命令，可能触发软件初始化，仅在信任 PATH 时使用。报告导入只解析已知格式的容量记录，不访问其中的目录。du 输出经过舍入，部分目录存在权限限制和链接，估算值与实际所需容量可能不同。

| 分类 | 使用建议 |
| --- | --- |
| CopyCandidate | 人工检查内容后再复制。含 Git 仓库的目录优先单独克隆 |
| ReviewRequired | 逐项检查软件、配置、开发工具、归档和可能包含本地专用产物的缓存 |
| KeepLocal | 聊天记录、凭据、AI 会话、Docker 数据及本机配置保留在电脑 |
| CacheRebuildable | 可由工具再生成，默认不迁移、不清理 |

`partial_entries` 和 `skipped` 表示无法完整统计的条目。只统计选中的路径，不能据此推算整盘已占用或能立即释放的空间。

## 迁移容量预览

```sh
devdisk-manager scan-apps
devdisk-manager plan
devdisk-manager plan /Volumes/DevMac/DevDisk --json
devdisk-manager plan ./simulator --home ./demo-home --profile windows-x64 --json
```

`plan` 接受零个或一个位置参数时，按本机目录估算容量。默认目标为当前目录下的 DevDisk，允许目标尚不存在。预览中的 `--profile` 可选 mac-arm64、mac-x64、windows-x64。目标平台默认跟随本机，在 Linux 模拟时默认 mac-arm64。已有标记的卷必须支持所选平台。指定 `--home` 时使用已有的演练目录，跳过系统应用目录。

JSON 的 `summary` 包含候选、待复核、可重建、留在本机的字节数和被拦截的项数。扫描不完整、用户目录外的应用及目标嵌套在源下的项列入 `blockedReasons`。候选值仅用于估算，遇到 Git 仓库、密钥文件、空间不足等情况仍会在逐目录检查时阻止复制。预估路径仅供参考。第二个位置参数出现时，命令按下文单目录模式检查来源和目标。

## 创建和识别

```sh
devdisk-manager init /Volumes/DevMac/DevDisk --role mac
devdisk-manager init /Volumes/Shared/DevDisk --role shared
devdisk-manager validate /Volumes/DevMac/DevDisk
devdisk-manager watch --once
```

Windows 通过 `devdisk-manager init E:\DevDisk --role windows` 创建自己的布局。请确认盘符。优先在卷根使用名为 DevDisk 的空目录。自动检测扫描 Mac 的 /Volumes 和 Windows 的 D 到 Z 盘符。初始化拒绝占用已有的非空普通目录。0.1 旧目录如缺少平台子目录，保留旧数据，改在新的空目录初始化，检查后再迁移。默认 `init` 的 combined 模式适用于单目录试用，`simulate` 的标记不会被自动监听当作实盘。

## 工具与项目

```sh
ROOT=/Volumes/DevMac/DevDisk
devdisk-manager env "$ROOT"
devdisk-manager run "$ROOT" --confirm
```

确认这是自己的盘后再激活。盘 ID 用于识别换盘，不具备防伪功能。盘中的可执行文件和配置需要自行核对来源。打开的独立终端已进入当前平台的 Projects 目录。输入 `exit` 返回。也可在本机终端用 `devdisk-manager run "$ROOT" --confirm -- java -version` 单次运行指定程序。

| 开发工具 | 位置与处理 |
| --- | --- |
| Java、Maven、Gradle | 将各平台已解压版本的主目录分别放到 SDK/jdk、SDK/maven、SDK/gradle，直接包含 bin。macOS JDK 取 Contents/Home 层。存在时设置 JAVA_HOME、MAVEN_HOME、GRADLE_HOME |
| Flutter、Node.js、Python、Rust | SDK/flutter、SDK/node、SDK/python、SDK/rust 的 bin。Windows Node 和 Python 使用 SDK 下对应根目录，Python 可有 Scripts。虚拟环境和架构相关依赖在各平台重建 |
| Pi、Codex、Claude Code | 已验证的便携 CLI 可放 SDK/cli/bin。认证、令牌、会话和全局配置留本机，不改变 HOME |
| MCP、Skills | Templates 存放自行审查的无密钥示例，按本机配置导入，不自动注册或执行 |
| IDE、数据库客户端 | 支持部分 Mac 应用整包复制。Windows 使用厂商提供的便携版放在 Apps，安装版保留本机。授权、连接密码和系统插件分别配置 |
| Docker、数据库、Xcode | 引擎、虚拟机、活动数据卷和 Xcode 保留本机。Compose 文件、项目源码用 Git 管理，备份用数据库原生导出 |
| 缓存 | 当前终端会将 Gradle 用户目录、Rust 构建目标、npm、pip 和 Pub 缓存指向各平台 Cache。不要将令牌写入盘上配置。若依赖本机 gradle.properties，请先检查兼容性 |

切换电脑前检查 `git status`，提交并推送需要同步的内容。新电脑上克隆，已有仓库按自己的分支策略拉取。每台设备沿用自己的 Git 认证。

```sh
devdisk-manager clone "$ROOT" https://github.com/imchaokoo/devdisk-manager.git devdisk-manager
devdisk-manager clone "$ROOT" https://github.com/imchaokoo/devdisk-manager.git devdisk-manager --confirm
```

也支持 `git@host:group/project.git`。不在 URL 中填写令牌。单独保存未跟踪文件、本地配置和尚未推送的分支。

## 批量选择与文件级续传

菜单 3 支持逗号分隔的序号（例如 `1,3`）。应用需单独选择。新任务回车生成编号，记录编号和所选名称。需要续传时在同一台电脑选择相同的目录并填回原编号。先停止源目录写入并备份重要文件。

命令行从本机用户目录选择现有的 `Books`（books）、`Knowledge`（知识库）、`Workspace`（workspace）、`Source`（source/repos）。下面以已初始化的模拟盘为例，确认前请按实际大小检查本机可用空间。

```sh
devdisk-manager batch ./simulator demo-1 Books Knowledge
devdisk-manager batch ./simulator demo-1 Books Knowledge --confirm
devdisk-manager batch ./simulator demo-1 Books Knowledge --resume
devdisk-manager batch ./simulator demo-1 Books Knowledge --resume --confirm
```

- 默认只预览。任一项命中保护规则或总空间不足时，整批拒绝开始。任务 ID 限 1 至 48 位英文字母、数字及短横线。备份在当前平台的 `Imports/batch-任务编号/目录名` 下，各项独立使用 `verify` 和 `restore`。
- 确认后先计算每个来源的内容摘要，再写入批次清单。进度写到标准错误，标准输出为 JSON。仅在全部项目校验完成后才会返回 `verified: true`。原件始终保留。
- 续传会重新读取并核对源文件、硬盘 ID、平台、批次和已有副本。已完成文件复用，正在写入的文件从头重传。校验失败时保留原状，查清原因后另建任务。正常的校验耗时随数据量增加。
- 中断可能在批次目录中留下临时文件。程序不会自动清理或覆盖它们。若任务清单或进度标识尚未写完或损坏，请保留现场并换新编号。不同批次不能共用目录。单目录 `copy` 仍采用新目录重试方式。

## 普通文件复制与恢复

先关闭写入源目录的程序，确保另有可用备份。以下使用已存在的开发盘 Imports 作为父目录。Intel Mac 将 mac-arm64 改为 mac-x64。

```sh
DEST="$ROOT/DevMac/mac-arm64/Imports/books-v1"
devdisk-manager plan "$HOME/books" "$DEST"
devdisk-manager copy "$HOME/books" "$DEST" --confirm
devdisk-manager verify "$DEST"
devdisk-manager restore "$DEST" "$HOME/books-restored"
devdisk-manager restore "$DEST" "$HOME/books-restored" --confirm
```

- `copy` 或 `restore` 不带 `--confirm` 时仅预览。目标父目录必须存在，目标本身不可存在。程序拒绝目录嵌套、链接、重解析点、特殊文件、Git 元数据及部分已知密钥文件名。不提供完整的敏感内容识别。
- 计划给出逻辑字节、文件数、可用空间和预留估算。写入期间需保证没有其他程序修改源、目标或替换目录。普通复制保留文件内容和目录结构，以及 Unix 文件权限位，不能替代系统备份。不会完整保留扩展属性、ACL、硬链接或资源分叉。
- 复制成功会写入 `.devdisk-receipt.json`，存储按路径排序的目录结构和内容摘要。不要编辑备份目录。新增、缺失或修改文件均可能导致校验失败，包括应用写入的辅助文件。摘要仅用于发现意外变化，不能验证介质可信度。
- 发生中断时保留 `.devdisk-partial` 和原件。重新连接并核对盘 ID 后，选择另一个新目录重试。单目录操作不自动续传或清理残留。恢复使用新的目录，验证通过后再决定如何使用原件。

## Mac 应用

```sh
devdisk-manager import-app "$ROOT" "$HOME/Applications/IntelliJ IDEA.app"
devdisk-manager import-app "$ROOT" "$HOME/Applications/IntelliJ IDEA.app" --confirm
```

只接受 /Applications 或用户 Applications 下的指定 IDE 和客户端。先退出应用与更新器。程序校验代码签名，拒绝外部链接，使用系统 ditto 在目标卷暂存，校验签名和大小后发布到 Apps。多个版本、未签名插件、外部链接、厂商许可或自更新限制都可能导致失败。签名通过不能保证兼容性。启动验证之前保留本机安装。

## 配置模板与离线回滚

支持 `editorconfig`、`gitignore` 和 `vscode-keys`，分别映射到用户主目录下的 .editorconfig、.gitignore_global 和当前系统 VS Code User 目录下的 keybindings.json。目标父目录必须已经存在。不转移整套账号配置。先逐行审查明文模板，特别是快捷键触发的命令。

```sh
devdisk-manager config backup "$ROOT" editorconfig --confirm
devdisk-manager config apply "$ROOT" editorconfig REVISION
devdisk-manager config apply "$ROOT" editorconfig REVISION --confirm
devdisk-manager config rollback editorconfig ROLLBACK_REVISION --confirm
```

用备份输出中的 revision 代替 REVISION，用应用输出中的 rollback_revision 代替 ROLLBACK_REVISION。应用前保留本机同目录下的隐藏备份。拔盘后仍可回退。若配置后来被改过，回退会中止，避免丢失新修改。若原来没有该文件，回滚会先留下可恢复版本，再恢复该路径原本不存在的状态。

## 安全弹出与实盘验收

```sh
devdisk-manager eject "$ROOT"
devdisk-manager eject "$ROOT" --confirm DISK_ID
```

第一条只检查当前布局是否有管理器会话占用，并给出 disk_id。第二条需要填入实际 ID。已启动的 GUI、终端子进程及其他分区可能仍在使用硬盘，需手动退出并停止写入。Mac 仅对匹配的外接卷使用 diskutil eject。Windows 仅尝试非系统 USB 磁盘的系统弹出动作。雷电直连 NVMe 或系统拒绝时请使用系统的安全移除功能。没有系统确认时不要拔线。

建议在无重要数据的盘上完成以下检查。

1. 插盘识别、拒绝激活、再次插入、切换电脑和盘符变化。
2. 运行小项目，确认架构、SDK 路径和缓存位置。退出后检查原终端未变。
3. 用副本测试校验失败、离线回滚、空间不足和占用时拒绝弹出。
4. 检查各分区均已退出，分别验证 Mac 与 Windows 的系统弹出结果。
5. 进行 24 小时真实开发负载及休眠唤醒测试，观察断连、温度和文件校验情况。
