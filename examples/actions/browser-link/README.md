# 复制当前网页链接

在 Chrome 的普通窗口中触发，将当前网页的信息复制到系统剪贴板。可为三种格式分别设置组合或轮盘槽位。

Reflex 0.4.11 起可以直接使用[内置网页复制动作](../../../docs/BROWSER_EXTENSION.md)。下列示例适用于需要自行修改格式的场合。

| 动作 | 复制结果 | 示例调用 |
| --- | --- | --- |
| 复制当前网页网址 | 完整网址，含查询参数和页内锚点 | [call.json](call.json) |
| 复制当前网页的 Markdown 链接 | `[网页标题](https://example.test/)`，自动转义特殊字符 | [copy-markdown-call.json](copy-markdown-call.json) |
| 复制当前网页标题和网址（两行） | 第一行标题，第二行网址 | [copy-title-url-call.json](copy-title-url-call.json) |

## 设置

1. 使用 [Node.js 动作宿主](../../../docs/ACTION_PACKAGES.md#node-动作包)，推荐 Node.js 22。在启动 Reflex 前，确认 `node` 已在 `PATH` 中，或让 `OMNITRIGGER_NODE` 指向 `node.exe` 的完整路径。无需安装 npm 依赖。在 Reflex 的「扩展」安装[浏览器连接器](../../../docs/BROWSER_EXTENSION.md)，在 Chrome 连接 OmniTrigger Browser 0.1.5 或更新版，并允许读取标签页信息。
2. 将整个 `browser-link` 文件夹复制到当前配置文件同级的 `actions` 目录，进入「动作库」重新加载。
3. 选择所需动作，设置触发方式，建议限定前台应用为 `chrome.exe`。参数可保留 `{}`。若只允许某个已连接的浏览器配置，可以填写 `{"profile":"浏览器配置 ID"}`，值取自该连接的 `browser_instance_id`。
4. 切回 Chrome，等待网页加载完成后触发。在文本编辑器中粘贴检查结果。写入会替换剪贴板中的原有格式，网址中的查询参数也可能包含私人信息。

## 识别范围

动作要求原目标 Chrome 窗口仍在前台，且在所选连接中能确定唯一有焦点的普通窗口。仅查询该窗口的活动标签，再按原会话、标签 ID 和窗口 ID 复核。切换窗口或标签、网页仍在导航、发现标题或网址变化时停止。仅接受不带登录凭据的 HTTP 和 HTTPS 网页。无痕窗口、弹窗、浏览器内部页和本地文件不参与复制。没有标题时仍可单独复制网址。

浏览器窗口 ID 和 Windows 句柄之间没有直接映射。首次查询前发生的切换、最后复查与写入之间的切换可能无法检测。连接器或宿主无法绑定扩展会话时会停止。动作不会模拟复制按键或读取旧剪贴板。写入失败时结果可能未知，请先核对剪贴板。动作不会自动重试，也不会在回执或错误消息中输出标题和网址。

## 离线测试

在仓库根目录执行 `node --test examples/actions/browser-link/page.test.mjs`。测试使用模拟窗口、标签和剪贴板，无需连接真实浏览器。
