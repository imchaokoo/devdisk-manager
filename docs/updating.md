# Mac 确认更新

首次仍需手动下载安装包含 Update.command 和 update.py 的新版包。之后 DevDisk.command 启动时检查本项目最近 30 个已发布 Release（含 preview）；双击 Update.command，输入 UPDATE 后才安装。

需要 Python 3.9+、网络和可写安装目录。无 Python 时不自动安装依赖，仍可使用主程序及手动更新。当前只更新 macOS 通用二进制，不更新启动脚本，也不更改 AI 数据或磁盘布局。Windows 暂不支持此更新器。

更新器只接受本项目固定名称的 Release asset，检查 GitHub 返回的 SHA-256、大小、双架构和代码签名，执行版本检查后保留旧版并替换二进制。替换后的版本检查失败会回滚。旧版文件 previous-* 保留，可在退出程序后手动恢复。进程崩溃、断电、磁盘故障不保证自动回滚。临时签名不是 Apple 公证或开发者身份验证；系统仍可能拦截。

发布者手动运行 Publish macOS updater release，输入与 Cargo.toml 完全一致的版本号（如 0.6.0-preview.3）；工作流测试和构建后创建预发布 Release 并上传通用二进制。只有发布出的更高版本才会提示更新；Actions Artifact 不属于更新源。首次功能提交并不等于已有新 Release。

若仓库访问受限或网络不可达，检查会失败但不阻止主程序启动。当前不管理 GitHub 登录凭据。
