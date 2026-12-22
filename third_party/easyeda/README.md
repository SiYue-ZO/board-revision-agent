# EasyEDA 官方资料

本目录保存板卡改版 Agent 使用的官方资料。固定提交和文件 SHA-256 记录在 [sources.lock.json](sources.lock.json)。

| 资料 | 本地范围 | 用途 |
| --- | --- | --- |
| `easyeda-eprj3-skill` | 原版 Skill、MIT 许可证、文档、脚本和模板 | 参考已有 `.eprj3` 工程的增量操作、保留约束及复核流程。优先读 [增量编辑指南](easyeda-eprj3-skill/docs/workflow.md)。 |
| `easyeda-format-skill` | 原版 Skill、MIT 许可证、类型索引、字段说明、Schema、示例和校验脚本 | 查阅 V3 图元、单位与文档记录格式。格式通过后仍按项目要求复核工程的连通性与设计规则。[格式 Skill](easyeda-format-skill/SKILL.md) |
| `easyeda-api-skill` | 声明 MIT 的原版 `SKILL.md` | 查阅 API 用法与扩展调试架构。完整参考目录和 Node.js WebSocket 桥接步骤见固定提交的上游仓库。[本地 Skill](easyeda-api-skill/SKILL.md) · [上游 API Skill](https://github.com/easyeda/easyeda-api-skill/tree/880ed011475af10fff1a1b05c994d3d7038c1401) |
| `easyeda-client-cli` | 项目编写的本地规范摘要和官方原文的固定提交链接 | 该上游提交未找到分发许可证。项目用相邻的规范摘要作为提示词预设，以现场 CLI 帮助和 API 说明确认调用行为。[本地 CLI 规范](cli-conventions.md) · [上游 CLI 仓库](https://github.com/easyeda/easyeda-client-cli/tree/5452c638fca802ea29e27277479a56d869feb10a) |

应用按任务阶段读取本地 CLI 预设或检索相关 Skill 段落。EDA 适配器调用专业版桌面内置的 `lceda-pro`，在项目定义的脚本中校验工具参数和结果。官方仓库中的辅助脚本可供开发阶段逐个核对。更新官方资料时，同步调整来源清单的提交与哈希，复核本地预设与当前 CLI 的接口差异。
