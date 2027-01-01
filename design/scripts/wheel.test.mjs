import assert from "node:assert/strict";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const server = await createServer({
  root: fileURLToPath(new URL("..", import.meta.url)),
  configFile: false,
  envFile: false,
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true, include: [] },
  appType: "custom",
});
after(() => server.close());
const { starting, defaults, encode, decode, readStudio, restoreStep, columnLayout, directions, directionAt, slot } =
  await server.ssrLoadModule("/src/wheelModel.ts");
const { references, saveShortcut, removeShortcut } = await server.ssrLoadModule("/src/userShortcuts.ts");
const { wheelDraft } = await server.ssrLoadModule("/src/wheelExport.ts");
const { parseShortcut, keyFromCode } = await server.ssrLoadModule("/src/shortcut.ts");

test("解析快捷键保留修饰键的顺序和左右侧，标准名称可原样读回", () => {
  for (const [text, display, keys] of [
    [" Ctrl + Shift + c ", "Ctrl+Shift+C", [0xa2, 0xa0, 0x43]],
    ["右 Alt + 右控制键 + Left_Shift + RightWin + f24", "RightAlt+RightCtrl+Shift+RightWin+F24",
      [0xa5, 0xa3, 0xa0, 0x5c, 0x87]],
    ["LWin + RShift + ←", "Win+RightShift+Left", [0x5b, 0xa1, 0x25]],
    ["退格键", "Backspace", [0x08]], ["pgdn", "PageDown", [0x22]],
    ["Ctrl+Plus", "Ctrl+Plus", [0xa2, 0xbb]], ["Ctrl+NumpadAdd", "Ctrl+NumpadAdd", [0xa2, 0x6b]],
    ["VK_A3+VK_0x43", "RightCtrl+C", [0xa3, 0x43]], ["VK_E2", "VK_E2", [0xe2]],
  ]) {
    assert.deepEqual(parseShortcut(text), { keys, display }, text);
    assert.deepEqual(parseShortcut(display), { keys, display }, display);
  }
});

test("按物理键录入时区分左右修饰键、主键盘数字、小键盘数字、字母 F 和功能键", () => {
  for (const [code, vk] of Object.entries({
    ControlLeft: 0xa2, ControlRight: 0xa3, AltLeft: 0xa4, AltRight: 0xa5,
    ShiftLeft: 0xa0, ShiftRight: 0xa1, MetaLeft: 0x5b, MetaRight: 0x5c,
  })) {
    assert.deepEqual(parseShortcut(keyFromCode(code) + "+A").keys, [vk, 0x41], code);
  }
  for (const [code, vk] of Object.entries({
    KeyA: 0x41, KeyF: 0x46, KeyZ: 0x5a, Digit0: 0x30, Digit9: 0x39, Numpad0: 0x60, Numpad9: 0x69,
    Backspace: 0x08, Tab: 0x09, Enter: 0x0d, Escape: 0x1b, Space: 0x20, Delete: 0x2e,
    ArrowLeft: 0x25, ArrowUp: 0x26, ArrowRight: 0x27, ArrowDown: 0x28,
  })) {
    assert.deepEqual(parseShortcut(keyFromCode(code)).keys, [vk], code);
  }
  for (let n = 1; n <= 24; n++) {
    const display = "F" + n;
    assert.deepEqual(parseShortcut(keyFromCode(display)), { keys: [0x6f + n], display });
  }
  for (const code of ["", "Unidentified", "KeyAA", "Digit10", "Numpad10", "F0", "F25", "toString"]) {
    assert.equal(keyFromCode(code), undefined, code);
  }
});

test("标准标点的输入符号与物理键都映射到桌面端同一个虚拟键", () => {
  for (const [code, symbol, name, vk] of [
    ["Semicolon", ";", "Semicolon", 0xba], ["Equal", "=", "Plus", 0xbb],
    ["Comma", ",", "Comma", 0xbc], ["Minus", "-", "Minus", 0xbd],
    ["Period", ".", "Period", 0xbe], ["Slash", "/", "Slash", 0xbf],
    ["Backquote", "\x60", "Backtick", 0xc0], ["BracketLeft", "[", "LeftBracket", 0xdb],
    ["Backslash", "\\", "Backslash", 0xdc], ["BracketRight", "]", "RightBracket", 0xdd],
    ["Quote", "'", "Quote", 0xde],
  ]) {
    for (const token of [symbol, name, keyFromCode(code)]) {
      assert.deepEqual(parseShortcut("Ctrl+" + token), { keys: [0xa2, vk], display: "Ctrl+" + name }, code);
    }
  }
});

test("拒绝歧义按键、重复同类修饰键、不支持的虚拟键和超过 256 字节的输入", () => {
  const limit = "\u3000".repeat(85) + "V";
  assert.deepEqual(parseShortcut(limit).keys, [0x56]);
  for (const text of [
    "", " ", "Ctrl++", "Ctrl++C", "+C", "Ctrl+", "Ctrl", "Ctrl+Shift", "C+Ctrl", "C+D",
    "Ctrl+LeftCtrl+C", "Ctrl+RightCtrl+C", "Shift+RShift+C", "Alt+RightAlt+V", "Win+RightWin+X",
    "Alt+Win+Shift+Ctrl+RightCtrl+X", "F0", "F25", "F1x", "Numpad10", "10", "unknown",
    "VK_00", "VK_01", "Ctrl+VK_06", "VK_11+C", "VK_A2", "VK_88", "VK_E7", "VK_FFFF", limit + " ",
  ]) {
    assert.throws(() => parseShortcut(text), Error, JSON.stringify(text));
  }
});

test("初始选中 Chrome，通用、浏览器和资源管理器各自有八个动作", () => {
  assert.equal(starting.current, "chrome");
  assert.deepEqual(starting.scenes.map(s => [s.id, s.process, s.slots.map(x => x.id)]), [
    ["general", "", ["copy", "cut", "paste", "undo", "clip-toggle", "file-menu", "all", "search-toggle"]],
    ["chrome", "chrome.exe", ["new", "restore", "next", "refresh", "close", "clip-toggle", "back", "bookmark"]],
    ["explorer", "explorer.exe", ["file-menu", "copy", "next", "paste", "clip-toggle", "cut", "back", "undo"]],
  ]);
});

test("保存后重载保留当前场景、空位、标签与外观，存储损坏或禁用时回到默认方案", t => {
  const original = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  let stored = null;
  const storage = { getItem(key) { return key === "reflex.workbench.v1" ? stored : null; } };
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: storage });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "localStorage", original);
    else delete globalThis.localStorage;
  });
  assert.deepEqual(readStudio(), starting);
  const edited = structuredClone(starting);
  edited.current = "explorer";
  edited.scenes[2].slots[0] = slot("");
  edited.scenes[2].slots[5] = { id: "delete", label: "退一格" };
  Object.assign(edited.look, { dark: true, accent: 2, size: 120, labels: false, railWidth: 235, panelWidth: 376 });
  edited.looks = [
    { name: "紧凑", look: { ...defaults, size: 80, density: 85 } },
    { name: "夜间", look: { ...defaults, dark: true, accent: 3, railWidth: 250, panelWidth: 340 } },
  ];
  stored = encode(edited);
  assert.equal(JSON.parse(stored).format, "reflex.design/1");
  assert.deepEqual(JSON.parse(stored).looks, edited.looks);
  const loaded = readStudio();
  assert.deepEqual(loaded, edited);
  assert.equal(wheelDraft(loaded.scenes), wheelDraft(edited.scenes));
  stored = "{";
  assert.deepEqual(readStudio(), starting);
  storage.getItem = () => { throw new Error("浏览器禁用本地保存"); };
  assert.deepEqual(readStudio(), starting);
});

test("切换应用后撤销与重做外观保留当前应用，其他页面不能回退轮盘编辑", () => {
  const dark = { ...starting, look: { ...defaults, dark: true } };
  const explorer = { ...dark, current: "explorer" };
  for (const editingWheel of [true, false]) {
    const previous = restoreStep(explorer, starting, editingWheel);
    assert.deepEqual(previous, { ...starting, current: "explorer" });
    assert.deepEqual(restoreStep(previous, dark, editingWheel), explorer);
  }
  const changed = structuredClone(explorer);
  changed.scenes[2].slots[0] = slot("delete");
  assert.equal(restoreStep(changed, explorer, false), null);
  assert.equal(restoreStep(changed, explorer, true), explorer);
});

test("旧版方案未包含外观预设时保留当前场景与自定义外观", () => {
  assert.deepEqual(starting.looks, []);
  const expected = { ...starting, current: "explorer", look: { ...defaults, icon: 31 } };
  const legacy = JSON.parse(encode(expected));
  delete legacy.looks;
  assert.deepEqual(decode(JSON.stringify(legacy)), expected);
});

test("逐项跳过无效预设，名称去除首尾空格并忽略大小写去重，外观仅保留合法字段", () => {
  const studio = structuredClone(starting);
  studio.current = "general";
  studio.scenes[0].slots[3] = slot("save");
  studio.look.size = 112;
  const maxName = "🌙".repeat(12);
  const looks = [
    null, { look: {} }, { name: 123, look: {} }, { name: "  ", look: {} },
    { name: maxName + "夜", look: {} }, { name: "夜\n间", look: {} },
    { name: "Day" }, { name: "空值", look: null }, { name: "文本", look: "dark" },
    { name: "  Day  ", look: { accent: 2, hub: 31, size: 121, dark: "true", unknown: true }, extra: 1 },
    { name: "day", look: { dark: true } },
    { name: maxName, look: { dark: true, railWidth: 181, panelWidth: 451, labels: false } },
  ];
  const loaded = decode(JSON.stringify({ format: "reflex.design/1", ...studio, looks }));
  assert.deepEqual(loaded, { ...studio, looks: [
    { name: "Day", look: { ...defaults, accent: 2, hub: 31 } },
    { name: maxName, look: { ...defaults, dark: true, railWidth: 181, labels: false } },
  ] });
  assert.equal(wheelDraft(loaded.scenes), wheelDraft(studio.scenes));
});

test("只计入有效且名称唯一的外观预设，按导入顺序保留前 16 套", () => {
  const valid = Array.from({ length: 18 }, (_, i) => ({
    name: "预设" + (i + 1), look: { ...defaults, size: 80 + i },
  }));
  const looks = [null, valid[0], { ...valid[0], look: {} }, ...valid.slice(1)];
  const loaded = decode(JSON.stringify({ format: "reflex.design/1", ...starting, looks }));
  assert.deepEqual(loaded.looks, valid.slice(0, 16));
});

test("界面方案保留左右栏自适应和自定义宽度，桌面轮盘草案不含栏宽", () => {
  assert.equal(defaults.railWidth, 0);
  assert.equal(defaults.panelWidth, 0);
  for (const [railWidth, panelWidth] of [[0, 0], [180, 450], [300, 270], [231, 361]]) {
    const look = { ...defaults, railWidth, panelWidth };
    const text = encode({ ...starting, look });
    const saved = JSON.parse(text);
    assert.equal(saved.format, "reflex.design/1");
    assert.deepEqual(saved.look, look);
    const imported = decode(text);
    assert.deepEqual(imported.look, look);
    const draft = wheelDraft(imported.scenes);
    assert.doesNotMatch(draft, /"(railWidth|panelWidth)"\s*:/);
    assert.equal(draft, wheelDraft(starting.scenes));
  }
});

test("旧版方案缺少栏宽时自动适应，单侧栏宽无效时只回退该侧", () => {
  const legacy = JSON.parse(encode(starting));
  delete legacy.look.railWidth;
  delete legacy.look.panelWidth;
  legacy.look.size = 110;
  legacy.current = "explorer";
  assert.deepEqual(decode(JSON.stringify(legacy)), {
    ...starting, current: "explorer", look: { ...defaults, size: 110, railWidth: 0, panelWidth: 0 },
  });

  const valid = { ...defaults, size: 110, railWidth: 240, panelWidth: 360 };
  for (const [key, min, max] of [["railWidth", 180, 300], ["panelWidth", 270, 450]]) {
    for (const value of [undefined, null, -1, min - 1, max + 1, min + 0.5, String(min)]) {
      const text = encode({ ...starting, look: { ...valid, [key]: value } });
      assert.deepEqual(decode(text).look, { ...valid, [key]: 0 }, key + " = " + value);
    }
  }
});

test("自动栏宽随窗口变化，窄屏隐藏分隔条并保留原先的偏好", () => {
  function widths(viewport, look = defaults) {
    const { rail, panel } = columnLayout(viewport, look);
    return [rail?.width ?? 0, panel?.width ?? 0];
  }
  assert.deepEqual(widths(1280), [214, 307]);
  assert.deepEqual(widths(1170), [182, 288]);
  assert.deepEqual(widths(976), [0, 278]);
  assert.deepEqual(widths(700), [0, 0]);
  const look = Object.freeze({ ...defaults, railWidth: 300, panelWidth: 450 });
  assert.deepEqual(widths(977, look), [300, 277]);
  assert.deepEqual(widths(701, look), [0, 301]);
  assert.deepEqual(widths(390, look), [0, 0]);
  assert.deepEqual(widths(1440, look), [300, 450]);
  for (let viewport = 701; viewport <= 1920; viewport++) {
    const { rail, panel } = columnLayout(viewport, look);
    assert.ok(panel.width >= panel.min && panel.width <= panel.max);
    if (rail) assert.ok(rail.width >= rail.min && rail.width <= rail.max);
    assert.ok(viewport - (rail?.width ?? 0) - panel.width >= 400);
  }
});

test("非法场景和未知动作拒绝导入，越界的外观设置逐项回退", () => {
  assert.throws(() => decode("{"), SyntaxError);
  assert.throws(() => decode(wheelDraft(starting.scenes)), /界面方案/);
  for (const invalidate of [
    s => { s.format = "reflex.design/2"; },
    s => { s.current = "missing"; },
    s => s.scenes.shift(),
    s => { s.scenes[2].id = "chrome"; },
    s => { s.scenes[2].process = "CHROME.EXE"; },
    s => { s.scenes[1].process = "C:\\chrome.exe"; },
    s => { s.scenes[0].process = "app.exe"; },
    s => { s.scenes[1].name = " "; },
    s => { s.scenes[1].name = "长".repeat(31); },
    s => { s.scenes[0].slots[2].label = "a\nb"; },
    s => s.scenes[0].slots.pop(),
    s => { s.scenes[1].slots[0].id = "unknown"; },
    s => { s.scenes[1].slots[0].label = "长".repeat(13); },
  ]) {
    const data = JSON.parse(encode(starting));
    invalidate(data);
    assert.throws(() => decode(JSON.stringify(data)), Error, String(invalidate));
  }
  const blank = structuredClone(starting);
  blank.scenes[1].slots[0].label = " ";
  assert.deepEqual(decode(encode(blank)).scenes[1].slots[0], slot("new"));
  const look = { size: 121, gap: 3.5, accent: -1, dark: "true", hub: 28 };
  assert.deepEqual(decode(encode({ ...starting, look })).look, { ...defaults, hub: 28 });
});

test("中心区不触发，边缘起从正上方顺时针匹配八个方向", () => {
  assert.equal(directionAt(0, 0, 10), -1);
  assert.equal(directionAt(6, 7, 10), -1);
  const points = [[0, -10], [8, -8], [10, 0], [8, 8], [0, 10], [-8, 8], [-10, 0], [-8, -8]];
  assert.deepEqual(directions, ["上", "右上", "右", "右下", "下", "左下", "左", "左上"]);
  points.forEach(([x, y], index) => assert.equal(directionAt(x, y, 10), index));
  assert.equal(directionAt(-4, -10, 10), 0);
  assert.equal(directionAt(-5, -10, 10), 7);
});

test("通用轮盘始终作为根，应用布局按进程导出，留空的方向不挤占后续位置", () => {
  const [general, chrome, explorer] = structuredClone(starting.scenes);
  general.slots = Array.from({ length: 8 }, () => slot(""));
  general.slots[6] = { id: "copy", label: "复制选择", keys: "Ctrl+X" };
  const wheel = {
    id: "general", name: "通用轮盘", accent: "mint",
    slots: [{ label: "复制选择", action: { kind: "send_shortcut", keys: [162, 67] },
      position: { ring: 0, sector: 6, sectors: 8 } }],
  };
  assert.deepEqual(JSON.parse(wheelDraft([general])), { version: 6, wheels: [wheel] });
  chrome.process = "Chrome.EXE";
  const [result] = JSON.parse(wheelDraft([chrome, general, explorer])).wheels;
  const { app_overrides: apps, ...base } = result;
  assert.deepEqual(base, wheel);
  assert.deepEqual(apps.map(app => app.process), ["Chrome.EXE", "explorer.exe"]);
  assert.deepEqual(apps[0].slots[1].action, { kind: "send_shortcut", keys: [162, 160, 84] });
  assert.equal(apps[1].slots[0].action.actionId, "file-menu");
  for (const app of apps) {
    assert.deepEqual(app.slots.map(s => s.position),
      Array.from({ length: 8 }, (_, sector) => ({ ring: 0, sector, sectors: 8 })));
  }
});

function exportAction(id) {
  const slots = Array.from({ length: 8 }, () => slot(""));
  slots[0] = { ...slot(id), verb: "unknown", parameters: { unexpected: true } };
  return JSON.parse(wheelDraft([{ ...starting.scenes[0], slots }])).wheels[0].slots[0].action;
}

test("EaClip 的剪贴板、文件菜单等仅使用内置插件动作和空参数", () => {
  for (const actionId of ["clip-toggle", "file-menu", "search-toggle", "clipboard-menu",
    "window-menu", "text-menu", "search-clipboard", "clip-show"]) {
    assert.deepEqual(exportAction(actionId),
      { kind: "plugin", pluginId: "eaclip", actionId, actionVersion: 1, parameters: {} });
  }
});

test("快捷键按桌面端虚拟键码和修饰键顺序导出", () => {
  const shortcuts = {
    new: [162, 84], close: [162, 87], restore: [162, 160, 84], back: [164, 37], next: [164, 39],
    refresh: [162, 82], bookmark: [162, 68], location: [162, 76], find: [162, 70], tabs: [162, 9],
    window: [162, 78], copy: [162, 67], paste: [162, 86], cut: [162, 88], undo: [162, 90],
    all: [162, 65], save: [162, 83], delete: [8],
  };
  for (const [id, keys] of Object.entries(shortcuts)) {
    assert.deepEqual(exportAction(id), { kind: "send_shortcut", keys }, id);
  }
});

test("导出拒绝缺少通用轮盘、重复进程、空布局及无效名称或动作", () => {
  const [general, chrome, explorer] = structuredClone(starting.scenes);
  assert.throws(() => wheelDraft([chrome]), /缺少通用/);
  assert.throws(() => wheelDraft([general, chrome, { ...explorer, process: "CHROME.EXE" }]), /只能配置一个/);
  assert.throws(() => wheelDraft([{ ...general, name: "长".repeat(31) }]), /轮盘名称/);
  const slots = Array.from({ length: 8 }, () => slot(""));
  assert.throws(() => wheelDraft([general, { ...chrome, slots }]), /至少需要一个动作/);
  slots[0] = { id: "unknown", label: "未知" };
  assert.throws(() => wheelDraft([{ ...general, slots }]), /未知动作/);
  slots[0] = { id: "copy", label: "\n" };
  assert.throws(() => wheelDraft([{ ...general, slots }]), /标签/);
});

test("预览文件使用仓库图标，拒绝缺字段或引用无效的触发器", async () => {
  const { readPreview } = await server.ssrLoadModule("/src/readPreview.ts");
  const { default: fixture } = await server.ssrLoadModule("/data/ui-browse.json");
  const modified = structuredClone(fixture);
  modified.icons["icons/logo.svg"] = "<svg>外部内容</svg>";
  const loaded = readPreview("\uFEFF" + JSON.stringify(modified));
  assert.deepEqual(loaded.rows, fixture.rows);
  assert.deepEqual(loaded.icons, fixture.icons);
  assert.throws(() => readPreview("{}"), /版本/);
  for (const change of [
    row => { row.caps = null; },
    row => { row.key_slots = [99999]; },
    row => { row.facets = {}; },
    row => { row.mouse_terminal = ["invalid"]; },
    row => { row.id = fixture.rows[1].id; },
  ]) {
    const data = structuredClone(fixture);
    change(data.rows[0]);
    assert.throws(() => readPreview(JSON.stringify(data)), /触发器/);
  }
});

test("新建动作可以只保存进库，也能一次保存到当前场景并保留原快照", () => {
  const item = { id: "user-test-1", name: "新窗口", keys: "Ctrl + Shift + n" };
  const libraryOnly = saveShortcut(starting, item);
  assert.deepEqual(libraryOnly.scenes, starting.scenes);
  assert.equal(libraryOnly.shortcuts[0].keys, "Ctrl+Shift+N");
  assert.deepEqual(references(libraryOnly, item.id), []);
  const assigned = saveShortcut(starting, item, 0);
  assert.equal(assigned.scenes[1].slots[0].id, item.id);
  assert.equal(starting.scenes[1].slots[0].id, "new");
  assert.deepEqual(references(assigned, item.id), [{scene:"Chrome",index:0}]);
  assert.deepEqual(decode(encode(assigned)), assigned);
  assert.throws(() => saveShortcut(starting, item, 8));
  assert.throws(() => removeShortcut(assigned, "new"));
  const old = JSON.parse(encode(starting));
  delete old.shortcuts;
  assert.deepEqual(decode(JSON.stringify(old)), starting);
});

test("多个场景引用同一快捷键，改名保留单独标签，导出为真实键码，移除不留悬空引用", () => {
  const a = { id: "user-shared", name: "原名", keys: "Ctrl+1" };
  const saved = structuredClone(saveShortcut(starting, a, 2));
  saved.scenes[0].slots[5] = {id:a.id, label:"独立标签"};
  saved.scenes[2].slots[7] = {id:a.id, label:a.name};
  const updated = saveShortcut(saved, {...a, name:"跳转", keys:"RightCtrl+Shift+9"});
  assert.equal(updated.shortcuts.length, 1);
  assert.equal(references(updated, a.id).length, 3);
  assert.equal(saved.scenes[1].slots[2].label, "原名");
  const wheel = JSON.parse(wheelDraft(updated.scenes, updated.shortcuts)).wheels[0];
  const entries = [wheel.slots[5], wheel.app_overrides[0].slots[2], wheel.app_overrides[1].slots[7]];
  assert.deepEqual(entries.map(s => s.label), ["独立标签", "跳转", "跳转"]);
  for (const s of entries) assert.deepEqual(s.action, {kind:"send_shortcut", keys:[0xa3,0xa0,0x39]});
  const removed = removeShortcut(updated, a.id);
  assert.deepEqual(removed.shortcuts, []);
  assert.equal(references(removed, a.id).length, 0);
  assert.deepEqual(removed.scenes[1].slots[2], slot(""));
  assert.deepEqual(decode(encode(removed)), removed);
  assert.equal(restoreStep(removed, updated, true), updated);
});

test("拒绝非法动作和悬空编号，不能借导入文件覆盖内置动作或指定插件", () => {
  const item = { id:"user-shortcut", name:"原名", keys:"Ctrl+Tab" };
  const data = saveShortcut(starting, item, 6);
  for (const shortcuts of [
    [], null, [null], [item, item], [{...item, id:"copy"}], [{...item, name:""}],
    [{...item, name:"长".repeat(13)}], [{...item, keys:"Ctrl+Ctrl+Tab"}],
    [{...item, keys:[0xa2,0x09]}], [{...item, keys:"Unknown"}],
  ]) {
    assert.throws(() => decode(encode({...data, shortcuts})));
    assert.throws(() => wheelDraft(data.scenes, shortcuts));
  }
  const extra = [{...item, verb:"file-menu", group:"EaClip", action:{kind:"plugin"}}];
  assert.deepEqual(decode(encode({...data, shortcuts:extra})), data);
  const exported = JSON.parse(wheelDraft(data.scenes, extra)).wheels[0];
  assert.deepEqual(exported.app_overrides[0].slots[6].action, {kind:"send_shortcut", keys:[0xa2,0x09]});
});

test("本机触发器使用原始字符串编号，校验手势与开关权限，并共用预览的筛选逻辑", async () => {
  const { desktopRows, readPreview } = await server.ssrLoadModule("/src/readPreview.ts");
  const { visible } = await server.ssrLoadModule("/src/data.ts");
  const { default: fixture } = await server.ssrLoadModule("/data/ui-browse.json");
  const preview = readPreview(JSON.stringify(fixture));
  const row = { ...preview.rows[0], id: "18446744073709551615", editable: true,
    gesture: Array(32).fill([0, -1000]), text: "chrome 按键 ctrl+c" };
  const rows = desktopRows([row, { ...row, id: "18446744073709551614", editable: false, gesture: null }]);
  assert.deepEqual(visible(rows, "chrome ctrl+c", {}).map(r => r.id), [row.id, "18446744073709551614"]);
  assert.throws(() => desktopRows([row, row]));
  for (const change of [
    { id: 9 }, { id: "09" }, { id: "18446744073709551616" }, { editable: "yes" },
    { gesture: [[1, 0]] }, { gesture: Array(32).fill([0, -1001]) }, { facets: {} },
  ]) assert.throws(() => desktopRows([{ ...row, ...change }]));
});
