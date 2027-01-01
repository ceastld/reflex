import type { DesktopFile, DesktopPosition, DesktopSlot } from "./desktopFile";
import type { DialRing, Place } from "./DesktopDial";
import type { GlyphName } from "./Glyph";
import { parseShortcut } from "./shortcut";
import { desktopAction } from "./wheelExport";
import { library, type Action } from "./wheelModel";

export type WheelEdit = {
  file: DesktopFile;
  wheel: number;
  app: number; // -1 为通用布局
  layer: string; // 空字符串为通用层
  selected: Place;
};

export function openLayout(file: DesktopFile, wheel?: number, app?: number, layer = ""): WheelEdit {
  if (!file.wheels.length) throw new Error("这个文件没有可编辑的轮盘。");
  const chrome = (index: number) => file.wheels[index].app_overrides?.findIndex(a => a.process.toLowerCase() === "chrome.exe") ?? -1;
  const w = wheel ?? Math.max(0, file.wheels.findIndex((_, i) => chrome(i) >= 0));
  const index = app ?? chrome(w);
  const initial = { file, wheel: w, app: index, layer, selected: {ring:0, sector:0} };
  const slots = slotsOf(initial);
  const first = slots.find(s => (s.scene ?? "") === layer);
  if (!first) throw new Error("找不到该场景的槽位。");
  if (first.position) initial.selected = {ring:first.position.ring, sector:first.position.sector};
  return initial;
}

// 仅使用桌面端返回的同步范围。按文件原始顺序关联，显示顺序和圈号不能充当索引。
export function portableSlots(file: DesktopFile, flags: unknown): Map<DesktopSlot, boolean> | undefined {
  if (flags === undefined) return;
  const slots = file.wheels.flatMap(w => [w, ...(w.app_overrides ?? [])].flatMap(layout => layout.slots));
  if (!Array.isArray(flags) || flags.length !== slots.length
    || flags.some((value, i) => typeof value !== "boolean" || (value && slots[i].scene))) {
    throw new Error("无法核对轮盘同步范围，请重新载入。");
  }
  return new Map(slots.map((slot, i) => [slot, flags[i]]));
}

export function reopenLayout(current: WheelEdit, file: DesktopFile): WheelEdit {
  const id = current.file.wheels[current.wheel].id;
  const index = file.wheels.findIndex(w => w.id === id);
  if (index < 0) return openLayout(file);
  const process = current.file.wheels[current.wheel].app_overrides?.[current.app]?.process;
  const app = process
    ? file.wheels[index].app_overrides?.findIndex(a => a.process.toLowerCase() === process.toLowerCase()) ?? -1 : -1;
  const next = openLayout(file, index, app);
  if (process && app < 0) return next;
  if (current.layer && slotsOf(next).some(slot => slot.scene === current.layer)) next.layer = current.layer;
  const ring = desktopRings(next)[current.selected.ring];
  if (ring && current.selected.sector < ring.sectors) next.selected = current.selected;
  return next;
}

export function slotsOf(state: WheelEdit) {
  const wheel = state.file.wheels[state.wheel];
  return state.app === -1 ? wheel.slots : wheel.app_overrides![state.app].slots;
}

// 桌面隐式布局按原数组长度均分。增删时才转为显式位置，避免其他格子旋转。
function placed(slots: DesktopSlot[]) {
  return slots.map((slot,i) => ({ ...slot, position: slot.position ?? {ring:0,sector:i,sectors:slots.length} }));
}
function at(position: Place, place: Place) {
  return position.ring === place.ring && position.sector === place.sector;
}
function geometry(slots: DesktopSlot[], p: Place): DesktopPosition {
  const pos = placed(slots).find(s => s.position.ring === p.ring)?.position;
  const sectors = pos?.sectors ?? 8;
  if (!Number.isInteger(p.ring) || p.ring < 0 || p.ring > 2 ||
      !Number.isInteger(p.sector) || p.sector < 0 || p.sector >= sectors) throw new Error("轮盘位置无效。");
  return { ring:p.ring, sector:p.sector, sectors, ...(pos?.half_step ? {half_step:true} : {}) };
}

function locate(slots: DesktopSlot[], layer: string, place: Place) {
  return placed(slots).findIndex(s => at(s.position, place) && (s.scene ?? "") === layer);
}

export function inspectPosition(state: WheelEdit, place = state.selected) {
  const slots = slotsOf(state);
  const own = locate(slots, state.layer, place);
  const visible = own < 0 && state.layer ? locate(slots, "", place) : own;
  return { slot: slots[visible] as DesktopSlot | undefined, inherited: own < 0 && visible >= 0 };
}

export function describeAction(action: DesktopSlot["action"]): {icon: GlyphName; title: string} {
  if (action.kind === "desktop_reference") {
    if (typeof action.category === "string" && action.category !== "desktop_reference") {
      const summary = describeAction({kind:action.category});
      return {...summary, title: summary.title + " · 本机引用"};
    }
    return {icon:"grid",title:"本机引用"};
  }
  if (action.kind === "send_shortcut" && Array.isArray(action.keys) && action.keys.every(Number.isInteger)) {
    const chord = action.keys.map(v => "VK_" + v.toString(16)).join("+");
    try { return {icon:"keyboard", title: parseShortcut(chord).display}; }
    catch { return {icon:"keyboard",title:"桌面快捷键"}; }
  }
  if (action.kind === "plugin" && action.pluginId === "eaclip") {
    const item = library.find(a => a.verb && a.verb === action.actionId);
    return {icon:item?.icon ?? "layers",title:item ? "EaClip · " + item.name : "EaClip"};
  }
  switch (action.kind) {
    case "browser": return {icon:"tab",title:"浏览器动作"};
    case "window": return {icon:"window",title:"窗口操作"};
    case "selection": return {icon:"cursor",title:"选区操作"};
    case "edit_wheel": return {icon:"pencil",title:"编辑当前轮盘"};
    case "plugin": return {icon:"layers",title:"插件"};
    case "command": return {icon:"play",title:"程序命令"};
    case "local": return {icon:"files",title:"本地步骤"};
    case "invoke": return {icon:"layers",title:"动作包"};
    default: return {icon:"grid",title:"桌面动作"};
  }
}

export function desktopRings(state: WheelEdit): DialRing[] {
  const layout = placed(slotsOf(state));
  const count = 1 + Math.max(...layout.map(s => s.position.ring));
  return Array.from({length:count}, (_, ring) => {
    const spec = layout.find(s => s.position.ring === ring)?.position;
    const sectors = spec?.sectors ?? 8;
    const slots = Array.from({length:sectors}, (_, sector) => {
      const candidates = layout.filter(s => s.position.ring === ring && s.position.sector === sector);
      const item = candidates.find(s => (s.scene ?? "") === state.layer) ?? candidates.find(s => !s.scene);
      if (!item) return null;
      return {label:item.label, icon:describeAction(item.action).icon, overlay:!!item.scene, inherited:!!state.layer && !item.scene};
    });
    return {ring, sectors, halfStep:!!spec?.half_step, slots};
  });
}

function replaceSlots(state: WheelEdit, slots: DesktopSlot[], target: Place): WheelEdit {
  const shared = slots.filter(s => !s.scene).length;
  if (!shared || shared > 48 || slots.length > 192) throw new Error("每个布局需保留 1 到 48 个通用动作，总数最多 192 个。");
  const wheels = state.file.wheels.map((wheel, i) => {
    if (i !== state.wheel) return wheel;
    if (state.app === -1) return { ...wheel, slots };
    return { ...wheel, app_overrides: wheel.app_overrides!.map((a,j) =>
      j === state.app ? {...a, slots} : a) };
  });
  const file = {...state.file, wheels};
  const layer = slots.some(s => s.scene === state.layer) ? state.layer : "";
  if (!placed(slots).some(s => s.position.ring === target.ring)) return openLayout(file, state.wheel, state.app, layer);
  return { ...state, file, layer, selected: target };
}

function put(state: WheelEdit, place: Place, label: string, action: DesktopSlot["action"]) {
  const slots = slotsOf(state);
  const i = locate(slots, state.layer, place);
  const next: DesktopSlot[] = i < 0 && !slots[0].position ? placed(slots) : slots.slice();
  if (i >= 0) next[i] = {...slots[i], label, action};
  else next.push({ label, action, position:geometry(slots, place), ...(state.layer ? {scene:state.layer} : {}) });
  return replaceSlots(state, next, place);
}

export function assignDesktop(state: WheelEdit, place: Place, item: Action) {
  return put(state, place, item.name, desktopAction(item));
}

export function labelDesktop(state: WheelEdit, label: string) {
  const {slot} = inspectPosition(state);
  if (!slot) throw new Error("请先选择动作。");
  if (!label.trim() || [...label].length > 30 || /[\p{Cc}\p{Cs}]/u.test(label)) throw new Error("名称需为 1 到 30 个字符。");
  if (slot.label === label) return state;
  return put(state, state.selected, label, slot.action);
}

export function clearDesktop(state: WheelEdit) {
  const slots = slotsOf(state);
  const i = locate(slots, state.layer, state.selected);
  if (i < 0) throw new Error("请切换到通用层后再清空该位置。");
  return replaceSlots(state, placed(slots).filter((_, j) => i !== j), state.selected);
}

export function swapDesktop(state: WheelEdit, a: Place, b: Place) {
  if (at(a,b)) return {...state, selected:b};
  const slots = slotsOf(state);
  const from = locate(slots, state.layer, a), to = locate(slots, state.layer, b);
  if (from < 0) throw new Error("只能拖动当前层的动作。");
  if (to < 0) {
    const next = placed(slots);
    next[from] = {...next[from], position:geometry(slots, b)};
    return replaceSlots(state, next, b);
  }
  const next = slots.slice();
  next[from] = {...slots[from], action:slots[to].action, label:slots[to].label};
  next[to] = {...slots[to], action:slots[from].action, label:slots[from].label};
  return replaceSlots(state, next, b);
}

export function copyDesktopLayout(state: WheelEdit, process: string) {
  const raw = process.trim();
  const stem = raw.replace(/\.exe$/i, "");
  const target = /^@desktop$/i.test(raw) ? "@desktop" : /\.exe$/i.test(raw) ? raw : raw + ".exe";
  if (target !== "@desktop" && (!stem || stem.trim() !== stem || stem.startsWith("@") || stem.endsWith(".") ||
      /[\\/:;*?"<>|\p{Cc}\p{Cs}]/u.test(target) || [...target].length > 260)) {
    throw new Error("请输入应用的进程文件名。");
  }
  const wheels = state.file.wheels.slice(), wheel = wheels[state.wheel];
  const apps = wheel.app_overrides ?? [];
  if (apps.length >= 32) throw new Error("最多支持 32 个应用布局。");
  if (apps.some(a => a.process.toLowerCase() === target.toLowerCase())) throw new Error("这个应用已有布局。");
  wheels[state.wheel] = {...wheel, app_overrides:[...apps, {process:target, slots:slotsOf(state)}]};
  return openLayout({...state.file, wheels}, state.wheel, apps.length);
}
