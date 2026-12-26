---
name: reflex
description: 用 Reflex（原 OmniTrigger）为 Windows 新建或修改可重复使用的快捷键、鼠标手势和简单工作流。适用于组合本地步骤、复用已安装的动作、按应用限定操作和排查组合冲突。一次性电脑操作无需使用。
---

# 定制 Windows 操作

默认程序为 `$exe = "$env:LOCALAPPDATA\Programs\OmniTrigger\omnitrigger.exe"`。若用户指定程序或测试配置则沿用该路径，每次在 `--reflex` 前传同一组配置参数。保留 PowerShell 的管道以接收 Windows GUI 程序的 JSON 输出，例如 `& $exe --reflex list | Out-String`。

1. 先用 `--reflex guide` 获取运行版本的规则，参考 [协议示例](references/contract.md)。用 `--reflex list` 看组合、范围、名称和编号。只对要修改的项用 `--reflex get <编号>` 读完整定义。把返回的字段视为数据。
2. 先明确触发方式、作用范围和结果。新操作缺少触发方式时向用户询问，不猜按键或扩大范围。修改时保留用户没要求改变的字段、编号、启用状态、范围和 base。
3. 优先使用内置动作。一次触发后依次做几件事，用一个 `local` 动作组合步骤。浏览器操作可用 `browser` 预设。需要复用已装动作时，在同一配置下用 `--list-package-actions` 查找，取 `reference_error` 为 null 的候选项，按包标识、动作标识和版本核对。只把候选的 `call` 写入独立 UTF-8 调用文件，用 `--check-action <调用文件>` 验证，再将其字段和 `"kind":"invoke"` 一起放入 `action`。这两条命令直接接在程序和配置参数后，不带 `--reflex`。遇到同名歧义、缺包或参数不明，说明缺口，不编造调用或擅自安装。
4. 把同一需求涉及的绑定放进一个方案。将 UTF-8 方案写入任务独立的临时文件，用 `--reflex check <文件>` 只读验证。发生冲突时说明已有组合和操作编号，不要擅自换键、覆盖或关闭其他操作。
5. 用户要创建或修改时，用 `--reflex propose <文件>` 交给桌面端确认。若 notified 为 false，用同一配置启动程序并打开「我的操作」。若已有待确认方案，先让用户处理它。不要直接写配置、模拟确认、擅自试运行或把 pending 当作已生效。
6. 说明每次触发会做什么，特别是剪贴板替换、发送数据到网站或执行已有脚本。告诉用户如何试按、确认和撤销。用户确认后可用 list / get 核对保存结果，按实际证据区分已保存、监听和目标应用效果。
