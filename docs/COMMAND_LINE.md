# 命令行参数

在 `omnitrigger.exe` 所在目录打开 PowerShell。使用安装器的用户可以先进入默认安装目录。

```powershell
Set-Location "$env:LOCALAPPDATA\Programs\OmniTrigger"
.\omnitrigger.exe --help
.\omnitrigger.exe --build-version
```

单独运行 `--version` 查看版本号，`--build-version` 还会显示构建时记录的提交。这些查询输出结果后退出，不会退出已启动的日常实例。窗口启动参数拼写有误时，程序向标准错误输出原因并以非零状态退出。

## 打开窗口

| 参数 | 作用 |
| --- | --- |
| `--tray` | 在托盘启动日常监听。 |
| `--settings` | 打开设置。 |
| `--test-workspace` | 打开独立的[测试配置档](PROFILES.md#测试配置档)，默认关闭全局监听。 |
| `--panel` | 启动后直接显示浮动触发面板。 |
| `--wheel-editor` | 打开轮盘管理页。 |
| `--wheel <轮盘标识>` | 显示指定轮盘并等待选择，例如 `--wheel orbit-edit`。 |

## 检查和试用独立配置

发布包不含示例。将[键盘导航示例](../examples/capslock-navigation.json)下载到一个空目录，保留文件名。下面假设保存在 `D:\OmniTrigger-demo`，使用时换成实际路径。

```powershell
.\omnitrigger.exe --config D:\OmniTrigger-demo\capslock-navigation.json --check-config
```

检查通过后，如果要实际监听并试用该配置，可运行下面的命令。编辑会保存到指定文件，请保留需要的原始副本。

```powershell
.\omnitrigger.exe --config D:\OmniTrigger-demo\capslock-navigation.json
```

| 参数 | 作用 |
| --- | --- |
| `--config <文件路径>` | 使用独立配置文件，后续编辑保存到该文件。插件启停设置随配置隔离，已安装的截图和剪贴板查看器程序可由多个配置复用。 |
| `--check-config` | 检查所选配置的格式、动作参数、组合冲突、同目录轮盘配置及轮盘引用，不安装 Hook，也不执行动作。 |
| `--check-eaclip` | 只读核验已运行的 EaClip，并报告文件菜单、剪贴板历史和聚合搜索的直连配置。支持前置 `--config <文件路径>`。不启动宿主，不发送动作，测试档不可用。 |

更多配置见 [examples](../examples/)。常用目录、备份和隐私说明见[配置文件与隐私](CONFIGURATION.md)。

## 提交定制方案

外部助手可在工作目录外使用临时文件，把多条修改组成一个方案。输出为 JSON，拒绝时退出码为 1。两条规则冲突时，`code` 为 `trigger_conflict`，`conflict` 给出发生冲突的两个编号。新增项的编号在确认前是候选值。通过 PowerShell 管道读取 GUI 程序的输出。切换配置时，把 `--config <文件路径>` 放在 `--reflex` 前，每一步都使用同一配置。

| 命令 | 用途 |
| --- | --- |
| `--reflex guide` | 取得当前版本的方案格式和示例。 |
| `--reflex list` | 查看已有操作、编号、组合、作用范围、待确认方案标题和配置版本 base。 |
| `--reflex get 6` | 取得一个操作的完整 binding 和 base。可能含程序参数或私人文本。 |
| `--reflex check plan.json` | 检查配置格式、组合冲突、记录大小以及启用项引用的动作包和运行环境，不执行动作或创建方案。 |
| `--reflex propose plan.json` | 保存一份待确认方案，尝试唤回正在运行的主窗口。返回 pending 时仍需用户确认。 |

```powershell
$guide = .\omnitrigger.exe --reflex guide | ConvertFrom-Json
$guide.guide
.\omnitrigger.exe --reflex list | ConvertFrom-Json
```

方案使用 UTF-8，也可用 `-` 从标准输入读取。顶层字段为 title 和 changes。新增绑定省略 id，替换则保留完整绑定和原编号，在顶层带上原来的 base。程序拒绝过期的修改。每批 1 至 32 项。没有直接生效或删除命令。检查通过仍需确认本机依赖和实际行为。见[桌面确认与撤销](REFLEX.md)。

复用动作库时，用同一配置运行 `--list-package-actions` 取得调用清单，选取 `reference_error` 为 `null` 的调用，将 `call` 单独写入文件并用 `--check-action <文件>` 核对。给该对象增加 `"kind":"invoke"` 即可作为绑定的 `action`。本次方案新增或修改的启用项引用了不可用的动作包时，`check` 和 `propose` 会返回 `action_unavailable`，不会写入待确认方案。检查不加载脚本正文，无法代替浏览器连接或目标应用测试。

输入方案、补全配置版本后的待确认方案和用于撤销的原操作记录分别不得超过 512 KiB。`check` 和 `propose` 都会预先核对。即使新内容很短，替换多条包含长文本的操作也可能使撤销记录超限。可以减少单批修改的条数，逐批检查并确认。

## 动作与诊断

| 参数 | 作用 |
| --- | --- |
| `--check-action <调用文件>` | 只读检查动作包调用结构、包身份和契约版本，不执行 JS 或安装 Hook。 |
| `--run-action <调用文件>` | 真实执行动作包调用并返回结构化结果，不安装 Hook。调用文件形态见[动作包说明](ACTION_PACKAGES.md)。 |
| `--run-action <调用文件> --with-ui` | 运行动作时提供独立的交互窗口，等待脚本返回后退出。适合调试 [JSX 界面](ACTION_PACKAGES.md#jsx-交互窗口)。不启动工作区或安装 Hook。 |
| `--preview-system-hud brightness\|volume` | 预览本软件自有浮层外观约 30 秒，可带 `--percent 0–100`、`--point x,y`；`volume` 也仅为外观预览，不安装 Hook 或读取、写入硬件数值。 |
| `--smoke-test` | 安装并卸载真实 Hook 后退出，需要交互式 Windows 桌面。 |

需要开发脚本时可继续阅读[动作包调用](ACTION_PACKAGES.md#设置触发与命令行调用)。监听偶发失效时，先看[输入诊断](TROUBLESHOOTING.md#查看输入诊断)。
