# AI 开发工具配置管理（v0.7 设计与实施计划）

> 目标：让 DevDisk 成为跨 Apple Silicon Mac、Intel Mac 与 Windows 的 AI CLI 配置和资产管理工具。v0.7 先做“可盘点、可备份、可比较、可恢复”，不把移动硬盘变成自动执行入口。

## 1. v0.7 范围

### 纳入管理的工具
- Pi：用户配置、模型/Provider 配置结构、扩展清单、Skills 清单。
- Codex CLI：配置文件、MCP server 配置清单、Skills 清单。
- Claude Code：用户设置、MCP server 配置清单、Skills 清单。
- 通用资产：Skills（SKILL.md 及其资源目录）、MCP server 定义、工具偏好模板。

具体路径必须按操作系统和工具版本探测；未知路径只报告，不猜测、不写入。

### 本版交付能力
1. **只读盘点**：识别工具是否安装、版本（仅执行明确的版本查询）、配置文件位置、Skills/MCP 数量。
2. **敏感信息检测**：识别 API key、token、密码、私钥、带凭据 URL、环境变量值等；默认不导出敏感字段。
3. **快照备份**：将允许携带的配置写入 DevDisk 的版本化快照，记录工具、平台、格式、时间、文件清单与 SHA-256。
4. **差异比较**：比较本机与盘上快照，展示新增、删除、修改、冲突和被过滤字段。
5. **预览恢复**：逐文件展示目标路径、覆盖风险和差异；默认 dry-run。
6. **显式恢复与回滚**：用户逐次确认后恢复；恢复前自动备份本机原件，支持回滚；不删除源文件。
7. **Skills 管理**：清单、校验、导入到选定工作区；导入内容视为不可信数据，不自动执行脚本。
8. **MCP 管理**：读取与展示配置、检查重复 ID/无效字段/危险命令提示；导入后保持 disabled，必须由用户在对应 CLI 中审阅并启用。

## 2. 安全边界（必须遵守）
- 任何扫描默认只读；不启动 MCP server、不运行 Skill、不自动安装插件。
- 不把 API key、OAuth token、密码、私钥、cookie、认证头或凭据 URL 写入 Shared 或 DevMac/DevWin。
- 默认拒绝含敏感字段的整个配置文件；支持格式化解析后按字段白名单导出时，也必须保留过滤报告，不能静默丢字段。
- MCP 的 command、args、env 是潜在执行入口。快照只保存经用户确认的非敏感定义；恢复后禁用，不自动执行。
- Skills 中的 shell、Python、JavaScript 等脚本均视为不可信；只复制文件，不执行、不赋予额外权限。
- 禁止从可移动盘读取目标路径、符号链接或路径穿越；写入前校验磁盘 ID、目标根目录和快照校验和。
- 默认保留本机文件；恢复前创建本机 undo 快照。若目标文件在预览后发生变化，拒绝覆盖。
- 日志不输出 secret 原文，只输出字段名、文件名、原因和计数。

## 3. 建议的盘内目录

    DevMac/<platform>/AI/
      pi/
      codex/
      claude/
      skills/
      mcp/
      manifests/
      snapshots/<snapshot-id>/
    DevWin/windows-x64/AI/...
    Shared/AI-Exchange/

平台专属配置放在对应平台目录；Shared 仅用于人工交换经过脱敏的 Skills 和通用模板，不存放可直接启用的 MCP 凭据配置。

## 4. CLI 设计草案

命令名和参数在实现时以现有 clap 风格为准：

    devdisk-manager ai scan --json
    devdisk-manager ai snapshot <disk-root> --preview
    devdisk-manager ai snapshot <disk-root> --confirm
    devdisk-manager ai diff <disk-root> <snapshot-id>
    devdisk-manager ai restore <disk-root> <snapshot-id>
    devdisk-manager ai restore <disk-root> <snapshot-id> --confirm
    devdisk-manager ai skills list <disk-root>
    devdisk-manager ai skills verify <disk-root>
    devdisk-manager ai skills import <disk-root> <skill-id> --workspace <path> --confirm
    devdisk-manager ai mcp inspect <disk-root>

## 5. 实施拆分与验收

### v0.7.1：盘点与格式识别
- 建立 Pi、Codex、Claude Code 的平台路径探测器。
- 只读解析 JSON/JSONC/TOML/Markdown；无法识别的文件只报告，不修改。
- 版本检测与配置检测分离；扫描不执行配置中的命令。
- 测试：不存在目录、损坏配置、符号链接、超大文件、重复字段、跨平台路径。

### v0.7.2：脱敏快照与差异
- 定义带 schema_version 的快照 manifest。
- 敏感字段分类、过滤报告、哈希校验。
- 快照不可变；相同内容可去重，但不覆盖既有快照。
- 测试：secret 不落盘、manifest 篡改、快照损坏、路径穿越。

### v0.7.3：预览恢复与回滚
- 逐文件预览；默认不写入。
- 恢复前保存本机原件；使用临时文件原子替换。
- 目标文件在预览后变化时拒绝覆盖。
- 测试：回滚、并发修改、部分失败恢复、跨平台权限。

### v0.7.4：Skills 与 MCP
- Skills 只作为文件资产导入、校验和版本化。
- MCP 只做配置结构管理与风险提示；不自动启用或运行 server。
- 对未知字段采取保守策略；凭据必须由用户在本机重新配置。
- 测试：恶意路径、脚本不执行、MCP command 不触发、凭据过滤。

### 发布门槛
- Windows、macOS Intel、macOS Apple Silicon、Linux 的 CI 编译与测试通过。
- 关键安全测试覆盖所有写入路径。
- 至少完成一轮真实设备测试：拔插、磁盘 ID 变化、断电/中断、恢复与回滚。
- README 明确区分“配置管理”与“服务运行”；不宣称自动同步密钥或自动启动 MCP。

## 6. 暂不纳入 v0.7
- 自动同步 API Key、OAuth 登录态、SSH 私钥。
- 自动执行 Skill 脚本或自动启动 MCP server。
- 跨平台强行转换不兼容的 CLI 配置。
- 云端同步、账号体系和后台常驻服务。
- 自动修改用户 shell profile、系统 PATH、登录项或 IDE 全局设置。
