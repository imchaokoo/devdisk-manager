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

## 新盘第一次使用

先核对容量和外置设备型号。只有确认是空盘，或已独立备份全部数据，才可以做以下分区操作。已有分区或曾经报错的硬盘先检查现状。DevDisk Manager 不会代替系统分区或格式化。

1. Mac 上打开磁盘工具，选择“显示所有设备”，选中外置硬盘最上层。确认无误后才使用“抹掉”，方案为 GUID 分区图，名称为 DevMac，格式为普通 APFS。
2. 以 1 TB 为例，选中 DevMac 点“分区”，用加号选择“添加分区”。增加 350 GB 的 DevWin，暂时使用 ExFAT。重新选中饼图中的 DevMac，再增加 150 GB 的 Shared，选用 ExFAT。剩余约 500 GB 给 DevMac。核对三项再应用。添加 APFS 宗卷不能替代这一步。
3. 等所有操作完成，确认卷名和挂载位置。Mac 先按下文分别初始化 DevMac 与 Shared。DevWin 保持空白。Windows 11 中核对同一外置设备的卷标、容量和盘符，确认 DevWin 仍为空后，仅将这个卷格式化为 NTFS 并保留 DevWin 卷名。不要重新初始化整个磁盘，不要格式化 Windows 不认识的 Mac 分区。
4. 两台 Mac 共用 DevMac，但 SDK、Apps 和 Projects 各使用自己的架构目录。Shared 可存放数据和选定的 IDE 快照。请先在每台机器上试用小样本，验证退出和重新插入后都能打开。保留原件和独立备份。

若在“正在装载磁盘”阶段报错，等磁盘工具明确停止后点“完成”。保持连接，先在终端做只读检查。

~~~sh
diskutil list external physical
diskutil list external
~~~

菜单 14 或 `devdisk-manager volumes` 会只读检查 DevMac、DevWin 和 Shared 的卷名、挂载位置、标记和用途。重名、卷名不可见、系统不支持该格式或未分配盘符时请以系统磁盘工具为准。卷名相同不能证明在同一设备上。Windows 可能无法列出 APFS 卷。

对照外置物理盘容量、GUID 分区表、APFS 容器和两个数据分区。设备编号在重新连接后可能变化。磁盘工具中若已有目标宗卷但呈灰色，可以选中该宗卷尝试“装载”。分区数量、名称、大小或设备身份不符时先停下，不运行初始化和迁移，也不要重复抹掉或强制卸载。设备消失时先排查硬盘盒供电和线缆。

参考 [Apple 分区说明](https://support.apple.com/zh-cn/guide/disk-utility/dskutl14027/mac)、[Apple 宗卷装载说明](https://support.apple.com/zh-cn/guide/disk-utility/dskutl1027/mac) 与 [Windows 磁盘管理](https://support.microsoft.com/zh-cn/windows/experience/storage-filemanagement/disk-management-in-windows)。

## 首次接盘与拔插校验

已按计划分区的 SSD 不需要重新抹掉。在电脑内置盘运行 DevDisk Manager。菜单 10 或 `self-test` 先用临时目录演练中断续传和样例校验，会显示 `process_arch`。M 系列 Mac 的 ARM 原生进程显示 `aarch64`，Intel Mac 和 Windows x64 显示 `x86_64`。无盘自检始终标记 `physical_disk_tested: false`。

### 先预览一个卷

菜单 **15** 读取已挂载的卷，列出路径、设备、容量和文件系统。一次选择一个卷。已经初始化且目录完整时直接选中现有卷，不重新生成标记。未初始化时，确认后才会写入。新建和恢复初始化都不涉及抹盘、修改分区、移动文件或改变盘符。

| 卷名 | 运行向导的电脑 | 要求 | 完成后的目录示例 |
| --- | --- | --- | --- |
| DevMac | Mac | 外置、可写、APFS | /Volumes/DevMac/DevDisk/DevMac/mac-arm64 和 mac-x64 |
| Shared | Mac 或 Windows | 可写、ExFAT | /Volumes/Shared/DevDisk/Shared/Documents |
| DevWin | Windows | 可写、NTFS | E:\DevDisk\DevWin\windows-x64 |

Mac 只检查 /Volumes 下名称匹配的挂载点。Windows 向导只接受 D 到 Z 的 USB 或 NVMe 卷，排除系统盘、启动盘和只读设备。Windows 也可能列出内置的非系统 NVMe，务必对照磁盘管理核实磁盘编号和容量。出现重名卷、标记异常、文件系统不符或身份信息缺失时，停止并核对设备，避免凭卷名猜测物理盘。

命令行运行第一条只预览。核对 ready 列表中的目标及计划后，将第二条的 TOKEN 替换为该项返回的完整 confirmation。程序再次查询系统，卷标识、路径、文件系统或目录计划变化会使原确认码失效。确认码用于核对选择，不能证明介质可信。

~~~sh
devdisk-manager setup
devdisk-manager setup --confirm TOKEN
~~~

已手工在 DevMac 的 DevDisk 根目录创建过 Apps、SDK、Projects、Tools、AI、Config、Cache、Manifest、Logs 等空目录时可以继续。向导保留这些空目录，按架构另建正式目录。初始化在标记写入前中断时，可以补齐缺失的标准空目录。允许保留普通的 .DS_Store 文件。发现未知路径、个人文件、链接或重解析点时，先检查并独立备份原有内容。共享卷根已有的 Documents、Transfer、Packages、Backup 不会移动或自动纳管。

### 验证重插前后的同一份样例

选择一个已初始化的卷，打开菜单 **16**。确认后程序在该卷的 Manifests 目录下独占创建 `devdisk-probe-v1.bin`，同步写入并读回校验。记下盘 ID 和 SHA-256。没有样例时只读操作显示 absent。第一次读回成功显示 writtenAndVerified。

关闭使用此设备的所有应用和终端，安全弹出整个设备。等系统确认后再拔线。重插后用菜单 1 选择原卷，再选 16。换系统时优先在 Shared 上测试，盘符或挂载路径可以改变。结果为 verified 且盘 ID 和摘要与原记录一致时，说明本次读回与预期相符。只有明确确认才会移除这份样例。若提示未找到样例，先核对卷和盘 ID，避免马上写入新样例。

~~~sh
ROOT=/Volumes/Shared/DevDisk
devdisk-manager probe "$ROOT"
devdisk-manager probe "$ROOT" --write DISK_ID
~~~

换电脑后按实际路径重新指定 ROOT，先执行只读检查，再按需清理。两次的 DISK_ID 都使用首次输出中的盘 ID。

~~~sh
devdisk-manager probe "$ROOT"
devdisk-manager probe "$ROOT" --remove DISK_ID
~~~

样例路径已占用时不会覆盖。内容不符时不会清理，先保留现场排查。写入和移除都要求该卷没有其他 DevDisk 会话占用。程序无法根据一次读回判断是否真的拔插过。小样本测试无法验证整盘容量、持续写入稳定性或断电恢复能力。

## 创建和识别

菜单 2 及 `init` 可指定自定义位置。手动模式需要自行核对设备身份与文件系统，建议新盘先使用菜单 15。追加 `--preview` 可只读检查目录计划。

```sh
devdisk-manager init /Volumes/DevMac/DevDisk --role mac --preview
devdisk-manager init /Volumes/DevMac/DevDisk --role mac
devdisk-manager init /Volumes/Shared/DevDisk --role shared
devdisk-manager validate /Volumes/DevMac/DevDisk
devdisk-manager watch --once
```

Windows 通过 `devdisk-manager init E:\DevDisk --role windows` 创建自己的布局。请确认盘符。优先在卷根使用名为 DevDisk 的空目录。自动检测扫描 Mac 的 /Volumes 和 Windows 的 D 到 Z 盘符。初始化拒绝占用已有的非空普通目录。0.1 旧目录如缺少平台子目录，保留旧数据，改在新的空目录初始化，检查后再迁移。默认 `init` 的 combined 模式适用于单目录试用，`simulate` 的标记不会被自动监听当作实盘。

## SDK 版本管理

### 先找目录

菜单 12 或 `devdisk-manager scan-sdks` 不需要接盘。程序只读取已知环境变量、PATH 和常见安装目录，检查入口文件，不执行版本命令。扫描结果是候选路径，不代表可以直接迁移。未找到时可在菜单 11 手动输入已解压的工具目录。

| 工具标识 | 需要的目录或入口 | 注意事项 |
| --- | --- | --- |
| jdk 或 java | bin 下的 java 和 javac | 支持 Mac 的 .jdk 目录及 Contents/Home，避免选择 /usr/bin/java |
| maven | bin/mvn 或 bin/mvn.cmd | 可选择 Homebrew 中独立的 libexec，保留本机 .m2 设置和凭据 |
| gradle | bin/gradle 或 bin/gradle.bat | 不要选择整个 .gradle 或包含私密配置的项目目录 |
| node | bin/node 或根目录下的 node.exe | 可选择 NVM 的单个版本目录。全局包可能依赖原路径，需另行检查 |
| python | bin/python3、bin/python 或根目录下的 python.exe | 优先选择可重定位发行版，在目标平台重建虚拟环境 |
| rust | bin 下的 rustc 和 cargo | 选择 .rustup/toolchains 下的具体工具链，保留本机 .cargo |
| flutter | bin/flutter 或 bin/flutter.bat | 若自带 .git，请在目标版本目录另行准备干净的 SDK。已有 Dart 时检查其架构 |

### 导入与切换

以已初始化的 Mac 开发盘为例。先将第二行替换为扫描出的真实目录。版本号是你指定的标签，程序不执行源目录中的程序来获取它。标签从数字开始，最多 48 个字符，可使用数字、小写字母、点、加号、减号和下划线。

```sh
ROOT=/Volumes/DevMac/DevDisk
JDK=/Library/Java/JavaVirtualMachines/example-21.jdk
devdisk-manager sdk "$ROOT" import jdk 21 "$JDK"
devdisk-manager sdk "$ROOT" import jdk 21 "$JDK" --confirm
devdisk-manager sdk "$ROOT" verify jdk 21
devdisk-manager sdk "$ROOT" list
devdisk-manager sdk "$ROOT" use jdk 21
devdisk-manager sdk "$ROOT" use jdk 21 --confirm
devdisk-manager run "$ROOT" --confirm -- java -version
```

导入会预估空间、检查目录、在目标卷暂存并校验内容，保留本机原件。同名版本已存在时停止。导入和启用分开确认。Mac 保留工具包内部的相对链接，拒绝绝对链接和越界链接。Windows 不复制重解析点。程序会拦截常见密钥文件名及 .git 目录，无法识别所有凭据。导入前请检查自定义配置，停止更新和写入，确认发行版允许复制。

选中的版本记录在各平台的 `SDK/.devdisk-active.json` 中，只保存硬盘标识、平台和版本映射。实际目录是 `SDK/versions/工具标识/版本号`，挂载点或盘符变化后重新计算完整路径。v0.3 的 `SDK/jdk` 等单版本目录仍可使用。选中的版本缺失或入口不匹配时停止激活，修复该版本或取消选择后重试。切换默认版本与导入前请先退出正在运行的 DevDisk 会话。

已另行导入 JDK 17 和 Node.js 22.22.0 时，可以给单个项目临时指定版本。第二条命令只影响新开的终端，退出用 `exit`。重置只移除所选工具的默认版本，退回旧版目录或本机环境，已有文件仍保留。

```sh
devdisk-manager env "$ROOT" --sdk jdk=17 --sdk node=22.22.0
devdisk-manager run "$ROOT" --sdk jdk=17 --sdk node=22.22.0 --confirm
devdisk-manager sdk "$ROOT" reset jdk --confirm
```

Windows PowerShell 在本机目录启动，以下为已有开发盘的示例。

```powershell
.\devdisk-manager.exe scan-sdks
.\devdisk-manager.exe sdk E:\DevDisk list
.\devdisk-manager.exe env E:\DevDisk --sdk jdk=21
```

### 支持范围

- 每台机器单独准备对应平台的版本。Windows、Apple Silicon、Intel 不混用二进制程序。入口检查只验证已识别的文件头、执行权限或脚本类型，无法保证依赖库、解释器和工具内部的绝对路径兼容。首次使用前请审查文件来源并运行一个小项目。
- 也可把可信的独立发行版直接解压到对应平台的 `SDK/versions` 下，例如 `DevMac/mac-arm64/SDK/versions/flutter/3.44.7`。手动准备的版本可以选择使用，没有导入记录，不能执行 `sdk ... verify`。程序不会自动下载、注册、升级或清理 SDK。
- `verify` 比较导入时的目录与内容摘要，不能证明发行版来源。工具自行写入缓存或更新后会报告差异。导入不承诺完整保留扩展属性、ACL 和代码签名所需的所有元数据。
- 会话会保留本机 PATH 作为后备，优先加入盘上指定版本的目录。不会更改系统 PATH 或 shell 启动文件。未通过 DevDisk 打开的 IDE 需单独配置工具链。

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

## IDE 配置与插件

在两台电脑上先启动过一次相应 IDE，再完全退出。菜单 13 的选项 1 可以单独扫描。在菜单 1 选好目标盘后，回到菜单 13，选 2 备份，选 3 对比并按需恢复。选 4 回滚时无需插盘。选 5 只补装单个缺失的 VS Code 扩展。IDE 应用包、开发工具版本和用户配置分开管理。

| 对象 | 备份和恢复 | 仍需在本机处理 |
| --- | --- | --- |
| VS Code 默认用户配置 | 从 settings.json 选取字号、缩进、行号、换行、空白符、迷你地图等受支持的布尔、数字和枚举值。保留目标文件的注释、路径、其他键和已有换行 | 自定义 Profile、工作区、终端、账号、同步。快捷键使用下节独立模板 |
| IntelliJ IDEA 和 DataGrip | 选取 codestyles、colors 和 keymaps 下符合规则的单个 XML 或 ICLS 文件。只允许同类产品之间恢复 | 方案在 IDE 中手动启用。数据库连接、密码、账号、历史记录、缓存和项目配置保留在本机 |
| VS Code 扩展 | 优先读取默认扩展索引，缺失时读取各扩展的 package.json。对比缺失、版本差异和仅本机存在的项目 | 仅支持限定字符的发布者、扩展名和三段式纯数字版本。不会自动降级、升级、批量安装或删除 |
| JetBrains 插件 | 对比用户插件目录名 | 目录名不一定对应市场 ID，版本和启用状态需在 IDE 内核对。请按本机 IDE 版本安装 |

使用默认用户目录。Windows 当前检查用户主目录下的 AppData/Roaming，重定向的配置位置可能无法发现。没有找到某版本时先检查 IDE 的实际配置路径。扫描输出不会打印配置正文。请核对跳过数量。XML 筛选只覆盖常见风险，方案内容及插件名仍可能含隐私。单个文件上限 1 MiB，整份快照上限 8 MiB。

在已初始化的卷中，快照保存到 `Manifests/ide-<摘要>.json`。相同内容可复用。跨 Mac 和 Windows 时使用 Shared，两台 Mac 也可以共用 DevMac 上的快照。备份不含插件程序，不自动联网。摘要只能用于核对文件完整性，请另行确认来源和快照编号。

~~~sh
ROOT=/Volumes/Shared/DevDisk
devdisk-manager ide scan
devdisk-manager ide backup "$ROOT" vscode
devdisk-manager ide backup "$ROOT" vscode --confirm
devdisk-manager ide list "$ROOT"
~~~

将下例中的 REVISION 替换为备份返回的完整 revision。在目标电脑上先预览，确认来源及目标文件。Windows 下改用实际盘符，例如 `F:\DevDisk`。不带 `--confirm` 时不会写入或启动安装。

~~~sh
devdisk-manager ide diff "$ROOT" vscode REVISION
devdisk-manager ide apply "$ROOT" vscode REVISION settings.json
devdisk-manager ide apply "$ROOT" vscode REVISION settings.json --confirm
devdisk-manager ide rollback UNDO
devdisk-manager ide rollback UNDO --confirm
~~~

发生修改时输出 undo。将上面的 UNDO 替换为该编号。本机用户目录下的 `.devdisk-ide-undo` 保留修改前的完整文件，可能包含本机私密设置。不要把它复制进共享盘或提交到 Git。回滚时检查目标内容是否仍与恢复后的结果一致。已有新修改则停止。原本未创建的文件会在回滚时移除，保留本机撤销记录。每次只处理一个文件，避免把未选中的方案一同覆盖。

以下示例中的产品版本、相对文件名和扩展版本都要按实际清单替换。IDEA 和 DataGrip 各自备份。恢复配色或代码方案后在 IDE 中选择它。程序不保证不同版本的方案完全兼容。

~~~sh
devdisk-manager ide backup "$ROOT" IntelliJIdea2026.1 --confirm
devdisk-manager ide diff "$ROOT" IntelliJIdea2026.1 IDEA_REVISION
devdisk-manager ide apply "$ROOT" IntelliJIdea2026.1 IDEA_REVISION codestyles/Team.xml --confirm
devdisk-manager ide backup "$ROOT" DataGrip2025.3 --confirm
devdisk-manager ide install "$ROOT" VSCODE_REVISION redhat.java@1.2.3
~~~

最后一条只显示准备调用的本机启动器及扩展。明确核对发布者和版本，再追加 `--confirm` 允许本机 VS Code 联网安装。已安装的扩展不会被替换。安装可能引入依赖，配置回滚不会卸载扩展。没有找到启动器时请在本机扩展页面手动处理。

参考 [VS Code 扩展管理](https://code.visualstudio.com/docs/configure/command-line)、[IntelliJ IDEA 目录](https://www.jetbrains.com/help/idea/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html) 及 [DataGrip 目录](https://www.jetbrains.com/help/datagrip/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html)。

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

## AI 工具只读盘点

菜单 **17** 或 `devdisk-manager ai-scan` 可盘点 Pi、Codex CLI 和 Claude Code 的常见用户配置位置，以及扩展、Skills、Commands 目录。该操作不需要连接 DevDisk，也不会启动工具、读取配置正文或打印密钥。

默认输出适合人工检查；追加 `--json` 可输出结构化结果：

```sh
devdisk-manager ai-scan
devdisk-manager ai-scan --json
```

状态含义：`present` 表示路径存在，`missing` 表示未发现，`symlink_skipped` 表示为避免跟随链接而跳过，`unreadable` 表示无法检查。盘点只覆盖当前版本列出的常见路径，不代表完整发现所有自定义安装位置。此功能目前只做盘点，不备份、不恢复、不修改本机配置。


## AI 配置快照（预览优先）

`devdisk-manager ai-snapshots <DevDisk根目录>` 可列出已创建的有效快照及文件状态、大小和 SHA-256，不读取配置正文。使用 `devdisk-manager ai-diff <DevDisk根目录> <旧快照ID> <新快照ID>` 可比较两个快照的文件状态与 SHA-256，只输出新增、移除、变化和未变化，不修改本机配置。

`devdisk-manager ai-snapshot <DevDisk根目录>` 默认只预览，不写入。确认后追加 `--confirm` 创建快照；交互菜单可选择 **18 AI 配置快照** 并二次确认；选择 **19 快照列表** 查看已创建的快照。


`devdisk-manager ai-restore-preview <DevDisk根目录> <快照ID>` 会校验快照 manifest 与每个配置 payload 的 SHA-256，并将其与本机固定的已知配置目标逐项比较。输出新建、替换、不变或阻止状态；不会创建目录、备份或修改本机文件。该命令只支持当前主机平台的快照，不接受 manifest 提供的任意恢复路径。
当前仅支持 macOS Apple Silicon、macOS Intel 和 Windows x64。快照只尝试收集 Pi、Codex CLI、Claude Code 的常见用户配置文件，每个文件限制 1 MiB。发现 API key、token、密码、授权头、私钥等敏感标记时，整个文件跳过，不做部分脱敏。无法检查、超大或符号链接路径也不会复制。

快照写入当前平台目录的 `Imports/ai-snapshots`，包含文件清单、大小和 SHA-256。当前版本不备份 Skills、扩展、会话、登录态或密钥；已支持受限的单文件配置恢复，详见下一节。这不是完整迁移方案。敏感标记扫描是保守规则，不保证识别所有形式的凭据，创建前仍应检查本机配置内容。


## AI CLI 配置的单文件恢复

使用可信的开发盘快照，仅选择明确需要的一份配置。先关闭目标 AI 工具，避免并发写入，并在本机检查快照内容；快照中的命令、MCP 定义或其他运行时行为可能在下次启动该工具时生效。DevDisk 不执行这些内容。

~~~sh
devdisk-manager ai-snapshots /Volumes/DevMac/DevDisk
devdisk-manager ai-restore-preview /Volumes/DevMac/DevDisk ai-SNAPSHOT_ID
devdisk-manager ai-restore /Volumes/DevMac/DevDisk ai-SNAPSHOT_ID codex config
devdisk-manager ai-restore /Volumes/DevMac/DevDisk ai-SNAPSHOT_ID codex config --confirm
devdisk-manager ai-rollback UNDO_ID
devdisk-manager ai-rollback UNDO_ID --confirm
~~~

支持的选择为 codex/config、pi/settings、pi/mcp_config、claude_code/settings、claude_code/mcp_config。仅恢复同平台快照中已包含且摘要、大小和路径校验通过的文件。缺少本机配置父目录、目录或文件包含链接/重解析点、超过 1 MiB 或快照触发凭据标记检查时一律停止，不创建工具目录（请先在本机安装并初始化工具）。凭据标记检查不是完整的密钥检测，不要将敏感数据放到共享介质。

默认仅预览摘要及路径，不打印内容。确认后先把原件保存在本机用户目录 .devdisk-ai-undo，输出回滚编号，再以同目录暂存文件替换目标并读回校验。备份可能包含本机凭据，不应上传或同步。回滚无需外置盘，也默认只预览；如果目标已被修改则拒绝覆盖。原文件不存在时，回滚只会删除摘要仍匹配的新增文件。当前不支持自动恢复链接迁移后的 AI 配置、运行时会话、历史、Skills 或插件。


## AI 迁移链接检查

菜单 **21** 或 ai-links 可以针对明确给定的 DevDisk 绝对根目录检查已安装或已迁移的三个 AI CLI。未挂载时也可用同一路径检查本机链接，不需要先初始化或创建该目录。

~~~sh
devdisk-manager ai-links /Volumes/DevMac/DevDisk
devdisk-manager ai-links /Volumes/DevMac/DevDisk --json
~~~

Windows 示例：devdisk-manager ai-links E:\DevDisk。默认使用当前主机平台；测试或查看指定平台的预期目录可使用 --profile mac-arm64、mac-x64 或 windows-x64。

| 工具 | 本机入口 | 手工迁移的 Mac 目录 | 按平台隔离的候选目录 |
| --- | --- | --- | --- |
| Codex | ~/.codex | AI/Codex/Home | DevMac/mac-arm64/AI/Codex/Home |
| Pi | ~/.pi | AI/Pi/Home | DevMac/mac-arm64/AI/Pi/Home |
| Claude Code | ~/.claude | AI/Claude/Home | DevMac/mac-arm64/AI/Claude/Home |

表中的平台候选以 M1 Mac 为例；Intel 对应 DevMac/mac-x64，Windows 对应 DevWin/windows-x64。新候选路径仅用于检查和后续迁移规划，不会自动创建。旧版 Mac 手工迁移目录可以检查，但不会自动纳管。

| 状态 | 含义 |
| --- | --- |
| local_directory | 仍是正常本机目录 |
| link_matches_registered_root | 链接的绝对目标与预期已登记盘目录匹配 |
| link_matches_unregistered_root | 链接与旧目录匹配，但尚未验证 DevDisk 标记 |
| root_unavailable | 预期根路径不可见，可能未挂盘 |
| target_missing | 根目录可见，但目标目录链缺失 |
| target_blocked / root_blocked | 发现链接、重解析点、异常文件或不可检查目录 |
| root_identity_unverified | 目标匹配但盘标记异常或角色不符 |
| unexpected_link / relative_link | 非预期绝对目标或相对链接，需人工复核 |
| local_missing | 本机入口不存在 |

匹配使用明确的绝对路径，不解析任意链接或自动遍历其目标。会额外发现本机同级 .codex.backup-*、.pi.backup-*、.claude.backup-* 候选，最多列出每个工具前 32 项；不读取其中的内容。backupScanComplete 为 false 时结果可能不完整。Windows 的路径大小写或别名差异可能导致保守的未匹配结果。

路径匹配与盘标记均不能证明介质的物理身份、历史完整性、配置可用或实际运行成功。请核对原盘身份、保留原件并另行启动相应工具执行功能验收。本命令不申请权限，不创建、修改、修复或删除任何文件。配置恢复仍拒绝链接目录；实际恢复和离线回退分别在菜单 **22、23** 中使用。


## AI 主目录迁移与恢复

菜单 **24** 和 ai-home 仅处理单个明确选择的工具（codex、pi、claude-code）；与普通复制功能隔离。完整主目录可能包含认证凭据、会话历史、私有配置及其他敏感材料，只能使用自己信任且妥善保护的开发盘。不要将这些数据或迁移报告上传到公开仓库。工具不会设置加密或自动启动 AI CLI。

首先关闭目标工具、编辑器及其他正在使用这些目录的程序。默认只读预览，计算全部普通文件的 SHA-256 摘要，输出确认码；再次执行时必须提供预览中完整 confirmation 字符串并重新校验。不同盘 ID、路径或源数据变化会使确认码失效。磁盘标记与摘要不是物理身份或运行可用性的证明，仍须人工核对实际盘。

~~~sh
ROOT=/Volumes/DevMac/DevDisk
devdisk-manager ai-home migrate "$ROOT" codex
devdisk-manager ai-home migrate "$ROOT" codex --confirm TOKEN
devdisk-manager ai-home attach "$ROOT" codex --legacy
devdisk-manager ai-home attach "$ROOT" codex --legacy --confirm TOKEN
devdisk-manager ai-home return "$ROOT" codex
devdisk-manager ai-home return "$ROOT" codex --confirm TOKEN
~~~

- migrate：将普通本机目录复制到当前平台 AI/工具/Home，复制前检查可用容量。首次复制必须使用不存在的目标；如果目标已存在，仅在整个内容摘要完全一致时允许复用。校验完成后把本机原件改名保存在同级随机编号的 .工具.backup-devdisk-*/Home，再创建链接。
- attach：仅补建缺失的本机入口，不接受普通目录、已有链接或其他占用项。要求已登记盘上安全且非空的既有目录；--legacy 可选择旧 Mac AI/工具/Home。它不能证明现有 SSD 数据是最新或原来备份的正确副本，需人工确认。
- return：只接受指向已登记盘固定目录的现有绝对链接。复制 SSD 当前数据到本机私有暂存目录并校验，不使用旧的本机备份代替新数据。然后将旧链接保留为 .工具.return-devdisk-*/PreviousLink，再切换到新的本机目录。SSD 数据始终保留。

复制中发现嵌套链接、重解析点、特殊文件、不支持的文件名或源数据变化时停止，不会自动跳过数据。只保证普通文件内容、目录结构和校验摘要，不复制扩展属性、ACL、硬链接关系、资源叉或全部原权限。Unix 新建目录为 0700，文件为 0600（保留文件所有者执行位）；Windows 继承目录访问权限，需提前检查访问控制。Windows 建立符号链接取决于系统权限或开发者模式。操作依赖本机工具停止写入；DevDisk 锁只协调本程序，不能排除其他进程。预览和确认前均核对路径及摘要，仍不应在操作期间启动相关工具。

若中途失败，保留带 .devdisk-ai-home-pending 的未完成副本；不会覆盖或自动清理。完成复制但入口切换失败时保留原件和恢复目录的 plan.json，程序尝试在入口仍缺失时恢复旧入口。若中断导致本机入口缺失，先检查打印的恢复目录、原始数据和 SSD，不要启动 AI CLI 或删除任何目录；需要人工选择恢复原件、重新连接已验证的数据或重新迁回。尚未提供任意链接的自动覆盖；离线历史备份恢复见下节。

旧的未登记手工迁移盘仍可用 ai-links 只读检查；本节写操作要求有效 DevDisk 标记和当前平台布局，不会自动初始化已有数据的盘。


### 离线历史备份恢复

如果 SSD 未连接或迁移过程中断，本机没有可用入口，可以在菜单 24 选择查看恢复候选或离线恢复。无需连接开发盘。

~~~sh
devdisk-manager ai-home recovery-list codex
devdisk-manager ai-home recover codex .codex.backup-20261226
devdisk-manager ai-home recover codex .codex.backup-20261226 --confirm TOKEN
~~~

候选列表包含手工备份 .工具.backup-*，本程序保留的 .工具.backup-devdisk-*，以及尚未切换完成、仍含 Home 的 .工具.return-devdisk-* / .工具.recover-devdisk-*。列表只检查目录状态，不读取文件正文。恢复时输入完整的候选 name，不能指定任意路径。本程序生成的备份必须与本机记录的工具、入口和数据摘要匹配；旧手工备份没有原始摘要，只能确认本次预览和恢复的内容一致。两者均为历史副本，不保证包含后续在 SSD 上产生的数据。

只允许本机入口缺失或现有绝对链接指向预期 AI/工具/Home 结构时恢复，拒绝普通目录、文件及其他链接。确认后将选定副本完整复制到新的私有恢复目录、校验数据，再保留旧链接并切换本机入口。原备份和 SSD 均不会被删除。连接正常且需要最新数据时优先使用 ai-home return，而非历史恢复。


## Skills 版本库

菜单 **25** 或 skills 命令只管理明确选择的、带普通 SKILL.md 的一级 Skill 文件夹。当前支持已有的常见用户目录：Codex 的 ~/.codex/skills、Pi 的 ~/.pi/agent/skills、Claude Code 的 ~/.claude/skills。不会遍历项目、自定义搜索路径、插件或嵌套链接。

~~~sh
devdisk-manager skills list codex
devdisk-manager skills list codex --root /Volumes/DevMac/DevDisk
devdisk-manager skills library /Volumes/DevMac/DevDisk
devdisk-manager skills export /Volumes/DevMac/DevDisk codex my-skill
devdisk-manager skills export /Volumes/DevMac/DevDisk codex my-skill --confirm TOKEN
devdisk-manager skills install /Volumes/DevMac/DevDisk claude-code my-skill REVISION
devdisk-manager skills install /Volumes/DevMac/DevDisk claude-code my-skill REVISION --confirm TOKEN
~~~

若工具主目录位于另一个已登记的开发盘，export 和 install 可添加 --home-disk 该盘绝对路径。例如将 DevMac 上 Codex 的 Skill 导出到已登记的 Shared 卷。仅接受已知的主目录链接及安全的目录链，不允许跟随任意软链接。未登记的旧盘仍只能由 ai-links 检查。

SkillLibrary 位于所选已登记盘的根目录；每个 Skill 以安全的文件夹名及完整 SHA-256 摘要保存独立版本。版本包含 Payload 和 manifest.json；manifest 最后写入。版本列表只检查清单，不代表内容校验成功，安装前会重新校验。相同内容可复用原版本；发生内容冲突时停止，不覆盖。安装时使用工具主目录下的独立暂存目录，完成校验后才移入 skills；如果目的名称已经存在，则要求用户人工处理冲突，不会自动合并、覆盖或卸载。

仅支持 ASCII 字母、数字、连字符、下划线和点组成的安全名称，不支持 Windows 保留名称。目录内的链接、特殊文件、受保护的文件名（如 .env、.git、auth.json）会阻止导出或安装。文件名检查不是完整的敏感内容扫描，Skill 可能包含内部指令或可执行脚本；仅使用自己信任的私有盘，先审查文件并关闭工具，预览确认码随内容或目标改变而失效。程序不加载、执行或验证 Skill 在不同运行时中的实际能力；同一个 Skill 未必适合所有工具。当前版本没有自动同步调度、更新替换或卸载功能。
