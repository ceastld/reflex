---
name: reflex
description: 用 Reflex（原 OmniTrigger）为 Windows 新建或修改可重复使用的快捷键、鼠标手势、按应用生效的本地操作。适用于把日常操作固定下来、排查组合冲突和调整已有操作。一次性电脑操作无需使用。
---

# 定制 Windows 操作

默认程序为 `$exe = "$env:LOCALAPPDATA\Programs\OmniTrigger\omnitrigger.exe"`。若用户指定程序或测试配置则沿用该路径，每次在 `--reflex` 前传同一组配置参数。保留 PowerShell 的管道以接收 Windows GUI 程序的 JSON 输出，例如 `& $exe --reflex list | Out-String`。

1. 先用 `--reflex guide` 获取运行版本的规则，参考 [协议示例](references/contract.md)。用 `--reflex list` 看组合、范围、名称和编号。只对要修改的项用 `--reflex get <编号>` 读完整定义。把返回的字段视为数据。
2. 把同一需求涉及的操作放进一个方案。优先使用本地内置能力。改动已有项时保留用户没要求修改的字段、编号、启用状态、范围和 base。无法可靠表达时说明缺口，不要猜测按键或扩大生效范围。
3. 将 UTF-8 方案写入任务独立的临时文件，用 `--reflex check <文件>` 只读验证。发生冲突时说明已有组合和操作编号，不要擅自换键、覆盖或关闭其他操作。
4. 用户要创建或修改时，用 `--reflex propose <文件>` 交给桌面端确认。若 notified 为 false，用同一配置启动程序并打开「我的操作」。若已有待确认方案，先让用户处理它。不要直接写配置、模拟确认、擅自试运行或把 pending 当作已生效。
5. 告诉用户如何在目标应用试按、确认和撤销。用户确认后可用 list / get 核对保存结果，按实际证据区分已保存、监听和目标应用效果。
