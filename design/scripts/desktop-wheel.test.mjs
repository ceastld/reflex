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
const { parseDesktopFile, printDesktopFile } = await server.ssrLoadModule("/src/desktopFile.ts");
const { openLayout, reopenLayout, portableSlots, slotsOf, inspectPosition, desktopRings, labelDesktop, clearDesktop,
  swapDesktop, assignDesktop, copyDesktopLayout } = await server.ssrLoadModule("/src/desktopWheel.ts");
const { findAction } = await server.ssrLoadModule("/src/wheelModel.ts");

const inner = { ring: 0, sector: 2 };
const middle = { ring: 1, sector: 15 };
const outer = { ring: 2, sector: 4 };
const empty = { ring: 1, sector: 0 };
const copy = { kind: "send_shortcut", keys: [162, 67] };
const paste = { kind: "send_shortcut", keys: [162, 86] };
const position = place => place.ring === 1
  ? { ...place, sectors: 16, half_step: true } : { ...place, sectors: 8 };
const slot = (label, action = copy) => ({ label, action });

// 刻意打乱圈序，让旧版的 chrome 和带扩展名的应用布局同时存在。
function fixture() {
  return {
    version: 8,
    wheels: [
      { id: "other", name: "另一个轮盘", accent: "violet", slots: [slot("甲"), slot("乙"), slot("丙")] },
      { id: "main", name: "主轮盘", slots: [slot("默认")], app_overrides: [
        { process: "chrome", slots: [slot("旧名称")] },
        { process: "Chrome.EXE", slots: [
          { ...slot("粘贴", paste), position: position(middle) },
          { ...slot("网页复制"), position: position(inner), scene: "web" },
          { ...slot("查找", { kind: "selection", operation: "search_prefix_or_open_file" }), position: position(outer) },
          { ...slot("复制"), position: position(inner) },
          { ...slot("编辑", { kind: "edit_wheel" }), position: position(inner), scene: "edit" },
        ] },
      ] },
    ],
  };
}

function open(layer = "") {
  return openLayout(parseDesktopFile(JSON.stringify(fixture())), undefined, undefined, layer);
}

test("v8 从多个轮盘中选中 Chrome，三圈按原分区展示，保留半格和空位", () => {
  const state = openLayout(parseDesktopFile("\uFEFF" + JSON.stringify(fixture())));
  assert.deepEqual([state.wheel, state.app, state.selected], [1, 1, middle]);
  const rings = desktopRings(state);
  assert.deepEqual(rings.map(r => [r.ring, r.sectors, r.halfStep, r.slots.length]), [
    [0, 8, false, 8], [1, 16, true, 16], [2, 8, false, 8],
  ]);
  assert.deepEqual(rings.map(r => r.slots.flatMap((s, i) => s ? [[i, s.label]] : [])),
    [[[2, "复制"]], [[15, "粘贴"]], [[4, "查找"]]]);
  assert.equal(inspectPosition(state, empty).slot, undefined);
  assert.equal(inspectPosition(openLayout(state.file, 1, -1)).slot.label, "默认");
  assert.equal(inspectPosition(openLayout(state.file, 1, 0)).slot.label, "旧名称");
  assert.equal(openLayout(state.file, 0).app, -1);
});

test("跨圈交换只换标签和动作，移入空格沿用目标圈的半格偏移", () => {
  const state = open();
  const swapped = swapDesktop(state, inner, middle);
  assert.deepEqual(swapped.selected, middle);
  assert.deepEqual(inspectPosition(swapped, inner).slot, { ...slot("粘贴", paste), position: position(inner) });
  assert.deepEqual(inspectPosition(swapped).slot, { ...slot("复制"), position: position(middle) });
  const moved = swapDesktop(swapped, outer, empty);
  assert.deepEqual(inspectPosition(moved).slot, { ...inspectPosition(state, outer).slot, position: position(empty) });
  assert.equal(inspectPosition(moved, outer).slot, undefined);
  assert.deepEqual(slotsOf(moved).filter(s => s.scene), slotsOf(state).filter(s => s.scene));
  assert.deepEqual(parseDesktopFile(printDesktopFile(moved.file)), moved.file);
  assert.deepEqual(state.file, fixture());
});

test("同方位按场景取专属动作，沿用格只能覆盖，清除覆盖后重新沿用", () => {
  const web = open("web");
  assert.equal(inspectPosition(web).slot.label, "网页复制");
  assert.equal(inspectPosition(open("edit")).slot.label, "编辑");
  assert.equal(desktopRings(web)[0].slots[2].overlay, true);
  assert.equal(desktopRings(web)[1].slots[15].inherited, true);
  const inherited = { ...web, selected: middle };
  assert.equal(inspectPosition(inherited).inherited, true);
  assert.throws(() => clearDesktop(inherited), /通用层/);
  assert.throws(() => swapDesktop(web, middle, outer), /当前层/);
  const changed = labelDesktop(inherited, "专属粘贴");
  assert.deepEqual(inspectPosition(changed).slot,
    { ...slot("专属粘贴", paste), scene: "web", position: position(middle) });
  assert.equal(inspectPosition(openLayout(changed.file), middle).slot.label, "粘贴");
  const restored = clearDesktop(changed);
  assert.deepEqual(inspectPosition(restored), inspectPosition(inherited));
  assert.deepEqual(restored.file, web.file);
  const last = clearDesktop(web);
  assert.equal(last.layer, "");
  assert.equal(inspectPosition(last, inner).slot.label, "复制");
  assert.equal(inspectPosition(openLayout(last.file, 1, 1, "edit")).slot.label, "编辑");
});

test("删除隐式三格的中间一格先固定方位，补回空位后仍是三等分", () => {
  const original = openLayout(open().file, 0);
  const place = { ring: 0, sector: 1 };
  const labeled = labelDesktop(original, "甲改名");
  assert.ok(slotsOf(labeled).every(s => !s.position));
  const cleared = clearDesktop({ ...labeled, selected: place });
  assert.deepEqual(slotsOf(cleared).map(s => s.position), [
    { ring: 0, sector: 0, sectors: 3 }, { ring: 0, sector: 2, sectors: 3 },
  ]);
  assert.deepEqual(desktopRings(cleared)[0].slots.map(s => s?.label ?? null), ["甲改名", null, "丙"]);
  const filled = assignDesktop(cleared, place, findAction("paste"));
  assert.deepEqual(inspectPosition(filled).slot, { ...slot("粘贴", paste), position: { ...place, sectors: 3 } });
  assert.deepEqual(original.file, fixture());
});

test("复制到新应用时保留全部场景，改为 EaClip 文件菜单不影响来源和旧快照", () => {
  const web = open("web");
  const copied = copyDesktopLayout(web, "  msedge ");
  assert.deepEqual([copied.wheel, copied.app, copied.layer], [1, 2, ""]);
  assert.equal(copied.file.wheels[1].app_overrides[2].process, "msedge.exe");
  assert.deepEqual(slotsOf(copied), slotsOf(web));
  const edited = assignDesktop(copied, empty, findAction("file-menu"));
  assert.deepEqual(inspectPosition(edited).slot.action,
    { kind: "plugin", pluginId: "eaclip", actionId: "file-menu", actionVersion: 1, parameters: {} });
  assert.deepEqual(inspectPosition(edited).slot.position, position(empty));
  assert.deepEqual(slotsOf(openLayout(edited.file)), slotsOf(web));
  assert.equal(inspectPosition(copied, empty).slot, undefined);
  assert.deepEqual(web.file, fixture());
  assert.throws(() => copyDesktopLayout(edited, "MSEDGE.EXE"), /已有布局/);
  assert.throws(() => copyDesktopLayout(edited, "C:\\example.exe"), /进程文件名/);
});

test("未知动作改名后原样保留参数、超大整数、其他应用和轮盘", () => {
  const data = fixture();
  const unknown = { kind: "future_action", args: { note: "18446744073709551615", items: [null, true, "数字"] } };
  data.wheels[1].app_overrides[1].slots[0].action = unknown;
  const text = JSON.stringify(data).replace('"数字"', "18446744073709551615,1.000000000000000001,-9223372036854775808");
  if (!JSON.rawJSON || !JSON.parse("0", (_key, _value, context) => context?.source)) {
    assert.throws(() => parseDesktopFile(text), /无损/);
    return;
  }
  const original = openLayout(parseDesktopFile(text));
  const edited = labelDesktop(original, "新名称");
  const saved = printDesktopFile(edited.file);
  assert.match(saved, /\[\s*null,\s*true,\s*18446744073709551615,\s*1\.000000000000000001,\s*-9223372036854775808\s*\]/);
  const reopened = openLayout(parseDesktopFile(saved));
  assert.equal(inspectPosition(reopened).slot.label, "新名称");
  assert.equal(inspectPosition(reopened).slot.action.args.note, unknown.args.note);
  assert.deepEqual(inspectPosition(reopened).slot.action.args.items[2], 18446744073709551615n);
  assert.deepEqual(printDesktopFile(labelDesktop(reopened, "粘贴").file), printDesktopFile(original.file));
});

test("拒绝混用方位、同层重叠、不一致的分区或偏移和版本不足的配置", () => {
  for (const invalidate of [
    s => { delete s[0].position; }, s => { s[0].position.ring = 3; },
    s => { s[0].position.sector = 16; }, s => { s[0].position.sectors = 17; },
    s => { s[0].position.half_step = 1; }, s => { s[1].position.half_step = true; },
    s => { s[1].position.sectors = 12; }, s => { s[1].scene = "edit"; },
    s => { s[1].scene = "Invalid"; }, s => { s.push({ ...s[0] }); },
  ]) {
    const data = fixture();
    invalidate(data.wheels[1].app_overrides[1].slots);
    assert.throws(() => parseDesktopFile(JSON.stringify(data)), Error, String(invalidate));
    assert.throws(() => printDesktopFile(data), Error, String(invalidate));
  }
  assert.throws(() => parseDesktopFile(JSON.stringify({ ...fixture(), version: 7 })), /版本 8/);
  assert.throws(() => assignDesktop(open(), { ring: 1, sector: 16 }, findAction("copy")), /位置/);
});

test("场景动作不计入通用槽位，保留最后一个通用动作", () => {
  const data = fixture();
  const layout = data.wheels[1].app_overrides[1];
  layout.slots = layout.slots.filter(s => s.scene || s.position.ring === 1);
  const state = openLayout(parseDesktopFile(JSON.stringify(data)));
  assert.throws(() => clearDesktop(state), /通用动作/);
  assert.deepEqual(state.file, data);
  layout.slots.shift();
  assert.throws(() => parseDesktopFile(JSON.stringify(data)), /通用槽位/);
});

test("同步标记按文件顺序匹配轮盘、应用与场景，不使用扇区号作为序号", () => {
  const state = open();
  const flags = [true,true,true,true,true,true,false,false,true,false];
  const scope = portableSlots(state.file, flags);
  assert.equal(scope.get(inspectPosition(state, inner).slot), true);
  assert.equal(scope.get(inspectPosition(state, outer).slot), false);
  assert.equal(scope.get(inspectPosition({...state,layer:"web"},inner).slot), false);
  assert.equal(portableSlots(state.file, undefined), undefined);
  for (const invalid of [flags.slice(1), [...flags, false], flags.map((v,i)=>i===6||v), flags.map(Number)]) {
    assert.throws(()=>portableSlots(state.file, invalid));
  }
});

test("自动重载按轮盘标识和应用选回当前位置，删除应用后回到通用布局", () => {
  const state = open("web");
  const file = fixture();
  file.wheels.reverse();
  file.wheels[0].app_overrides.reverse();
  file.wheels[0].app_overrides[0].process = "chrome.exe";
  const next = reopenLayout(state,file);
  assert.deepEqual([next.wheel,next.app,next.layer,next.selected], [0,0,"web",inner]);
  file.wheels[0].app_overrides.shift();
  const shared = reopenLayout(state,file);
  assert.deepEqual([shared.wheel,shared.app,shared.layer],[0,-1,""]);
  file.wheels.shift();
  const fallback = reopenLayout(state,file);
  assert.deepEqual([fallback.wheel,fallback.app,fallback.layer],[0,-1,""]);
});
