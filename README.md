# 板卡改版 Agent

Windows 桌面 GUI 和 CLI 共用一套 Rust 工作流。GUI 提供工程与网表导入、目标固件配置、计划审阅、变更对比和验证记录。配置启用 EDA 时，使用嘉立创 EDA 专业版内置 CLI。

## Windows 本地启动

在 PowerShell 中从仓库根运行以下命令，构建并复制程序到当前用户的应用目录。

```powershell
.\scripts\install-local.ps1
& (Join-Path $env:LOCALAPPDATA 'Programs\BoardRevisionAgent\board-revision-gui.exe')
```

如果 EDA 提示无法访问 `Documents\LCEDA-Pro\logs\logs`，请从脚本输出的用户应用目录启动程序。从带有 Windows 低完整性标签的目录启动程序时，系统可能限制它写入用户文档目录。应用会在启动 EDA CLI 前检查该日志文件的访问权限，并显示对应的诊断信息。

## 操作入口

在 GUI 的「项目设置」选择任务模式，配置兼容 Chat Completions 的模型与目标环境。也可通过「加载配置」导入项目 TOML。先执行「环境检查」，再输入需求并生成计划。核对计划中的改动范围后执行，产物可在运行记录中打开。

CLI 提供 `doctor`、`inspect`、`prepare-prompt`、`plan`、`apply`、`verify` 和 `status` 命令。用 `--help` 查看参数。实板验证读取项目负责人提供的测试配置。

## 目录结构

| 路径 | 内容 |
| --- | --- |
| [src/](src/) | Rust 工作流、EDA 适配、CLI 和桌面 GUI |
| [scripts/](scripts/) | Windows 本地安装脚本 |
| [docs/](docs/) | [开发文档](docs/板卡改版Agent-开发文档.md)与[参赛立项书](docs/板卡改版Agent-参赛立项书.md) |
| [third_party/easyeda/](third_party/easyeda/) | [EasyEDA 官方 Skill、CLI 规范和来源锁](third_party/easyeda/README.md) |

构建输出写入 target/，运行记录默认写入 runs/。这两个目录及本机 board.toml 和 .env 配置已配置为 Git 忽略项。
