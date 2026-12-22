---
id: jlc-eda-cli
version: 1
applies_to:
  - eda
  - combined
---

# 嘉立创 EDA CLI 规范预设

这份项目预设依据官方 CLI 仓库和实践教程整理。启用的条目按任务实际使用的工具与阶段选择，记录本预设版本及文件哈希。

1. **探测环境。** 使用嘉立创 EDA 专业版桌面客户端。官方 CLI 入门版本为 4.1.70，本项目记录每次运行的客户端版本。用 `--help` 检查命令，用 `doc api` 查询对应版本的 API 签名。调用 `doctor` 后读取连接和版本状态，必要时打开本任务的无界面会话再探测。
2. **绑定到选定工程。** 单独记录工程副本路径、工程与板 ID、工作会话 ID。保存和导出到本次运行允许的目录，路径也需满足编辑器 API 的项目目录约束。
3. **校验每次工具调用。** 检查进程退出码、JSON 外层 `ok`、方法业务返回和实际产物。通过编辑器内置扩展执行已实现的 JavaScript 操作，结构化参数通过 CLI 传递。对于 `File` 或 `Blob` 输出，使用受支持的文件保存接口，或在脚本中编码后保存。
4. **保存并复读。** 等待原理图的一致性任务完成，再导出网表或运行依赖画布状态的检查。PCB 导入原理图变更后，比较目标与受保护对象、网络和几何，复查 DRC 和实际连通性。使用当前客户端能提供的字段或产物作为对比依据。
5. **输出与收尾。** 报告工程目录、导出产物和检查结果。关闭本次运行创建的会话，记录其关闭结果和尚待验证的阶段。

[官方 CLI 总览](https://github.com/easyeda/easyeda-client-cli/blob/5452c638fca802ea29e27277479a56d869feb10a/easyeda-cli.md) · [面向 Agent 的 CLI 指南](https://github.com/easyeda/easyeda-client-cli/blob/5452c638fca802ea29e27277479a56d869feb10a/cli-for-ai.md) · [V3 格式说明](https://github.com/easyeda/easyeda-client-cli/blob/5452c638fca802ea29e27277479a56d869feb10a/easyeda-format.md) · [官方教程](https://oshwhub.com/article/article_lbarnkya)
