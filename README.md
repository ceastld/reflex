<p align="center">
  <img src="crates/omnitrigger-app/assets/omnitrigger.svg" width="72" height="72" alt="Reflex">
</p>

<h1 align="center">Reflex</h1>

<p align="center">
  把每天重复的 Windows 操作，变成一个顺手的按键或手势。<br>
  <a href="https://github.com/ceastld/reflex/releases">下载 Windows x64 预览版</a> ·
  <a href="https://ceastld.github.io/reflex/">在线体验</a> ·
  <a href="docs/REFLEX.md">定制操作</a> ·
  <a href="docs/README.md">文档</a>
</p>

> 在浏览器里按住侧键，滚动切换标签页。其他窗口照常滚动。

打开 **我的操作**，点「切换标签页」即可预览这个方案。也可以写下自己的需求，让本机 Codex CLI 起草，或点「复制给 AI」交给能操作本机的外部助手。确认后，常用键鼠操作由 Reflex 在本机执行，关闭助手后仍然可用。

## 安装后先试一次

1. 下载以 `-setup.exe` 结尾的安装包，从开始菜单打开 **Reflex**。从 OmniTrigger 升级可直接覆盖，安装目录、配置和 `omnitrigger.exe` 名称不变。
2. 在首页点「移动光标」。开启监听后点击「试按 15 秒」，按住 `CapsLock` 再按 `J`。试按只显示将执行的动作。
3. 点「确认保存」，在记事本中按同一组合将光标左移。需要时可以在首页点「用 AI 改」或「撤销上次更改」。

三个内置示例不需要账号。使用 Codex 生成需要另行安装和登录 CLI，可能产生用量。预览版尚未签名。运行库、便携版和摘要核对见[安装说明](docs/INSTALLATION.md)。

## 把交互插件装到桌面

在 [Alinko 插件工坊](https://alinko.cc/reflex?mode=plugin) 用对话制作插件，预览后点「保存到云端」。在 Reflex 侧栏打开 **云端插件库 → 连接 Alinko**，核对连接码并在浏览器允许连接。点「安装」即可添加到动作库，然后可以运行或设置触发。点「继续编辑」能回到原对话，新版保存后在桌面点「更新」。

桌面插件通过 Node.js 运行，能访问本机文件、网络和进程，请只安装可信代码。环境要求、版本更新和撤销授权见[云端插件库](docs/ACTION_PACKAGES.md#云端插件库)。

| [长按右键打开面板](docs/TRIGGER_PANEL.md) | [快拖右键选择轮盘动作](docs/RADIAL_WHEELS.md) |
| :---: | :---: |
| <img src="site/public/screenshots/panel.webp" width="470" alt="触发面板中的动作卡片"> | <img src="site/public/screenshots/wheel.webp" width="210" alt="四个方向的轮盘动作"> |

## 配成自己顺手的操作

在「触发器」里点**录制组合**，按下组合再全部松开，选择动作并保存。遇到冲突时，OmniTrigger 会指出已有绑定，方便你重新选择。

| 想做的事 | 怎么设置 |
| --- | --- |
| 打字时手不离开字母区 | 按住 `CapsLock`，用 `I`、`J`、`K`、`L` 分别控制上、左、下、右。[键盘导航示例](examples/capslock-navigation.json) |
| 滚动调音量，平时照常翻页 | 给滚轮加上[屏幕顶部边缘](docs/POINTER_REGIONS.md)条件，上滚和下滚分别绑定音量增减。 |
| 在不同应用里看到不同动作 | 在目标窗口呼出面板，点「新建场景」，再把触发器分配给[这个场景](docs/TRIGGER_PANEL.md#按应用显示动作)。 |
| 找到并运行不常用的动作 | 在主窗口按 `Ctrl+K` 打开[快速搜索](docs/quick-search/README.md)，输入动作名，选中带播放图标的结果按回车。 |

还可以[组合多个步骤](docs/LOCAL_ACTIONS.md)、[运行程序或脚本](docs/COMMAND_ACTIONS.md)，或从[文档目录](docs/README.md)查找更多用法。

## 监听与隐私

点击生成会将需求和待修改的单条操作定义交给 Codex CLI，可能联网。外部助手可以通过[命令行](docs/COMMAND_LINE.md#提交定制方案)提交待确认的方案。仓库提供 [Codex 技能](skills/reflex/SKILL.md)。

输入在本机匹配，触发记录和输入诊断只保留在内存中。配置默认保存在本机，开启[账号同步](docs/ACCOUNT_WORKSPACE.md)后可同步支持的设置和基础触发器。服务支持时，还可分别开启全局手势和轮盘布局同步。应用会联网检查更新。[配置与隐私](docs/CONFIGURATION.md#隐私)

部分组合会暂存第一个按键，未命中时再补发，输入时序可能改变。向更高权限的窗口补发可能失败。[输入限制](docs/INPUT_SEMANTICS.md) · [排查漏触发](docs/TROUBLESHOOTING.md)

## 参与开发

Reflex 使用 Rust 和 GPUI。录制、冲突检查和运行时匹配共用 `TriggerSpec`。纯 Rust 核心根据输入事件、时间和上下文作出决策，动作在 Windows Hook 之外执行。

在 Windows 上按[构建指南](docs/BUILDING.md)准备工具链，在仓库根目录运行 `.\start.ps1` 打开测试配置。核心可在其他平台单独验证，运行 `cargo test -p omnitrigger-core --locked` 即可。

[工程架构](docs/ARCHITECTURE.md) · [贡献指南](CONTRIBUTING.md) · [反馈问题](https://github.com/ceastld/reflex/issues) · [安全报告](SECURITY.md) · [MIT 许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md)
