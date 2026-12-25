DevDisk Manager 0.2.0 · Rust 核心预览版

把整个目录解压到电脑本机，从本机启动。不要放在准备弹出的盘上。
Mac 双击 DevDisk.command，Windows 双击 DevDisk.cmd。
Mac 版本未经过 Apple 公证。遇到系统拦截请核对来源，或按仓库说明从源码构建。

硬盘还没到时，先用菜单 9 只读扫描，再用 8 创建模拟盘。模拟盘占用本机空间，避免复制大目录。
实盘请先备份。在已有的 APFS 或 NTFS 开发分区使用菜单 2 初始化空的 DevDisk 目录。
用菜单 1 选择开发盘，菜单 4 启动独立开发终端。输入 exit 退出。
如需监测插入，启动 Watch.command 或 Watch.cmd，保持窗口开启。只有明确输入 y 才启动开发终端。
使用菜单 6 前关闭所有分区上的项目、终端、Docker 和文件。看到系统确认前不要拔线。
不会自动格式化、删除原件、写入开机启动或迁移登录凭据。复制前需自行检查是否包含私密内容。
Git 仓库请先提交并推送，再通过菜单 5 单独克隆。工具和 SDK 需按平台准备。

使用说明和已知限制请见 https://github.com/imchaokoo/devdisk-manager
