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
const { wheelDraft } = await server.ssrLoadModule("/src/wheelExport.ts");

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
