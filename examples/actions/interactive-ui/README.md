# 用 JSX 写交互窗口

示例用 `reflex/ui` 显示工具清单。勾选工具会更新已选数量，勾选“显示验证思路”可以展开说明。确认后返回工具名称，按 Esc 返回 `null`。示例不会调用清单里的工具，只有点击“查看文档”才会打开对应网页。

## 在仓库里运行

使用 Windows 版 Reflex 0.4.5 或更高版本和支持 `registerHooks` 的 Node.js，例如 Node 22.15 以上的 22.x 或 Node 24.x。在仓库根目录打开 PowerShell。首次运行先安装示例包锁定的 TypeScript。

```powershell
Push-Location examples/actions/interactive-ui
npm ci --ignore-scripts --no-audit --no-fund
Pop-Location
```

用下面的命令打开窗口。每次修改 [main.jsx](main.jsx) 后重新运行即可。请正常启动，不要隐藏窗口。

```powershell
$app = "$env:LOCALAPPDATA\Programs\OmniTrigger\omnitrigger.exe"
& $app --config examples/action-packages.json --run-action examples/actions/interactive-ui/call.json --with-ui | Out-String
```

例如只选第二项并确认，结果中的 `output` 为 `{"track":".NET / WPF","selected":["ILSpy-MCP"]}`。该动作沿用 60 秒时限。等待时也会计时。

## 改成自己的界面

修改 `tracks` 数据或 `Track` 组件。每个 `Track` 有独立的选择和展开状态。状态在本次窗口内保存，操作回调可以使用 `async`。在回调中返回 `close(value)` 可把值交回动作。支持的属性和限制见[交互窗口说明](../../../docs/ACTION_PACKAGES.md#jsx-交互窗口)。

需要复用时，把示例包复制到配置同级的 `actions` 目录下，改成唯一的包标识，同步修改调用文件里的 `package_id`，在新目录安装依赖，再到动作库重新加载。请在包目录执行 `node node_modules/typescript/lib/tsc.js -p jsconfig.json` 做类型检查。
