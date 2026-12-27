# DevDisk Manager 0.6.0-preview.2 试用清单

这是命令行预览版，包含中文菜单；没有 Tauri 图形界面。主目录迁移、断盘恢复、Skills 版本库和 MCP JSON 只读盘点已接入。本清单不代表你的硬盘和应用已经通过验收。

## 下载和启动

在 feat/ai-tooling-profiles 分支对应的成功 Actions 构建中下载产物。M1 Mac 选择 devdisk-macos-universal-from-macos-26，Intel Mac 可选择 from-macos-26-intel；两个包都应包含 arm64/x86_64 通用程序。Windows 选择 devdisk-windows-x64。核对构建提交和 --version，应显示 0.6.0-preview.2。

解压到内置盘。Mac 需再解开其中 tar.gz，保留 DevDisk 整个目录，双击 DevDisk.command。Windows 双击 DevDisk.cmd。Mac 使用临时签名，未经 Apple 公证；若系统拦截，核对来源并按系统提供的方式打开，或从源码构建。不要关闭系统整体安全机制。

Mac 在解压目录可以运行：

```sh
shasum -a 256 -c SHA256.txt
./devdisk-manager --version
./devdisk-manager self-test
./devdisk-manager menu
```

## 建议按顺序试用

| 步骤 | 操作 | 预期结果 |
| --- | --- | --- |
| 1 | 菜单 10 无盘自检 | 临时样例中断、续传、校验和恢复成功 |
| 2 | 菜单 14 只读检查 | 识别当前挂载卷和已有标记 |
| 3 | 菜单 17、12 | 显示 AI 工具与 SDK 候选位置 |
| 4 | 菜单 21，输入实际已有 DevDisk 根目录 | 显示 Codex/Pi/Claude 链接状态；无标记应显示 unregistered |
| 5 | 菜单 26 | 默认用户目录 MCP JSON 检查；链接目录跳过、无配置显示 missing 都是明确状态 |
| 6 | 菜单 25，只选列表操作 | 发现支持的 Skills 目录；已迁移目录需要选择已登记的盘 |
| 7 | 有可信标记时菜单 1 选盘，再用 16 | 先预览；确认后写 1 MiB 样例，系统安全弹出并重插，再核对盘 ID 和摘要 |

你的既有手工迁移目录可能没有 DevDisk 标记。先用菜单 21 盘点；不要为了消除 unregistered 状态在已有数据上反复初始化。迁移写入只接受已登记的盘。

确认上述检查通过后，再单独选择一个小目录演练复制，记录任务编号。AI 主目录操作应先退出对应工具，并保存预览和确认码；断盘恢复使用的是明确选择的本机历史备份，可能缺少最近会话。无需为了试用重复迁移已在 SSD 上的数据。

## 已知范围

- MCP 仅检查顶层 mcpServers JSON，暂不支持 Codex TOML、嵌套项目作用域、编辑、同步或服务启动。
- Skills 安装不覆盖同名目录，不做自动升级/合并；跨运行时兼容性需要实际验证。
- 图形界面、完整配置同步、自动缓存清理仍待开发。
- CI 可验证编译与样例逻辑，无法替代你的 M1、硬盘盒、休眠唤醒及断盘行为实测。
- 程序不自动删除源数据；复制成功不会自动释放内置盘空间。

## 反馈记录

请保留版本号、构建提交、系统版本、菜单编号、预期与实际结果及错误代码。分享前检查路径或截图中的隐私；不要发送 API key、token、配置正文或会话数据。
