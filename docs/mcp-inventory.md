# MCP 配置只读盘点

运行 `devdisk-manager mcp-scan` 检查用户主目录，或运行 `devdisk-manager mcp-scan --directory /absolute/config-root` 检查指定目录。

固定检查 `.mcp.json`、`.claude.json`、`.pi/agent/mcp.json`，只解析顶层 `mcpServers` JSON 对象。目录名称是候选位置，不代表当前运行时一定使用这些文件。Codex config.toml、嵌套 project 作用域和扩展配置暂不支持。

输出文件相对路径、状态、服务序号、推断的传输方式及结构问题代码。不会输出服务名称、命令、参数、环境变量、请求头或 URL，也不执行配置中的程序或访问远程服务。序号仅用于当前报告定位，不是持久标识。

检查 command/url 二选一、非空命令、HTTP URL 的基础格式、字符串参数数组、字符串值 env/headers 对象、disabled 布尔类型及 type 与传输方式一致性。这里只做基础结构检查，不能证明 URL 可访问、认证有效、字段完整或工具运行兼容。

每个配置文件最多读取 1 MiB，每份配置最多检查 1024 个服务。候选路径中的符号链接和 Windows reparse point 会跳过，包括已迁移到 SSD 的 AI 主目录。可用 --directory 选择实际配置根目录；这不会自动追踪迁移链接。

JSON 解析错误不回显原文。当前不支持编辑、导入、同步或 MCP 服务启动。
