# Reflex 方案格式

Windows 命令行使用 --reflex guide、list、get 数字编号、check 文件、propose 文件。文件可用 - 代替，从标准输入读取 UTF-8 JSON。check 不保存。propose 只写待确认草稿。不要直接覆盖配置。输入及回退记录各限 512 KiB。

新增示例

```json
{"title":"在浏览器切换标签页","changes":[
  {"message":"上一标签页","enabled":true,"held":[{"kind":"x1"}],"activation":{"kind":"wheel_up"},"process_scope":{"allow":["chrome","msedge","firefox"]},"action":{"kind":"send_shortcut","keys":[162,160,9]}},
  {"message":"下一标签页","enabled":true,"held":[{"kind":"x1"}],"activation":{"kind":"wheel_down"},"process_scope":{"allow":["chrome","msedge","firefox"]},"action":{"kind":"send_shortcut","keys":[162,9]}}
]}
```

title 是 1 至 80 个字符的单行名称，changes 为 1 至 32 个完整的版本 25 绑定。新增项省略 id。修改项用 get 返回的 binding（保留 id），并在顶层加上 get 返回的 base 字符串。混合方案只用同一版本的原文。多个绑定一起校验，无删除指令。trigger_conflict 的 conflict 为两个冲突编号，新增编号只用于标识本次候选项。通过 enabled=false 停用。编号标识当前配置中的绑定，不能跨配置复用。

- held 是先按住的按钮数组，可为空。按键为 {"kind":"key","value":20}，value 是 Windows VK 十进制数字。CapsLock=20，左 Ctrl=162，左 Shift=160，左 Alt=164，左 Win=91，A 到 Z 为 65 到 90，方向键左上右下为 37 到 40。鼠标为 {"kind":"x1"}，还可用 left、right、middle、x2。
- activation 可为 {"kind":"press","value":{"kind":"key","value":74}}、{"kind":"wheel_up"}、{"kind":"wheel_down"}、{"kind":"hold","value":{"button":{"kind":"x2"},"duration_ms":350}} 或 {"kind":"gesture","value":{"button":{"kind":"right"},"path":["left"]}}。不要单独占用左右键单击。
- 范围缺省全局。前台用 process_scope，指针窗口用 pointer_scope。顶部边缘示例 "conditions":[{"kind":"pointer_region","region":{"kind":"screen_edge","edge":"top","thickness_px":8}}]。
- action 可为 {"kind":"notification"}（显示 message）、{"kind":"show_panel"}、{"kind":"show_search"}、{"kind":"send_shortcut","keys":[162,67]}、{"kind":"adjust_system","target":"volume","delta_percent":5} 或 {"kind":"local","version":1,"steps":[{"kind":"input_text","text":"示例文字"}]}。字面美元符号写成 $$。动作包先用 --list-package-actions 发现现有能力，用 --check-action 检查调用，再使用 invoke。实际效果和依赖需要在目标电脑核对。
- 所有修改均须在桌面端确认。试按只验证触发。撤销只回退上一次确认的配置，不能撤回已产生的外部效果。
