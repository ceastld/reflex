import { asAction, readShortcuts, type UserShortcut } from "./userShortcuts";
import type { GlyphName } from "./Glyph";

export type Action = {
  id: string;
  name: string;
  icon: GlyphName;
  group: "浏览器" | "编辑" | "EaClip" | "自定义";
  keys?: string;
  verb?: string;
};
function shortcut(id: string, name: string, icon: GlyphName, keys: string, group: Action["group"] = "浏览器"): Action {
  return { id, name, icon, keys, group };
}
function plugin(verb: string, name: string, icon: GlyphName): Action {
  return { id: verb, verb, name, icon, group: "EaClip" };
}

export const library = [
  shortcut("new", "新建标签页", "tab", "Ctrl+T"),
  shortcut("close", "关闭标签页", "closeTab", "Ctrl+W"),
  shortcut("restore", "恢复标签页", "reopen", "Ctrl+Shift+T"),
  shortcut("back", "后退", "back", "Alt+Left"),
  shortcut("next", "前进", "forward", "Alt+Right"),
  shortcut("refresh", "刷新", "refresh", "Ctrl+R"),
  shortcut("bookmark", "添加书签", "star", "Ctrl+D"),
  shortcut("location", "地址栏", "link", "Ctrl+L"),
  shortcut("find", "页内查找", "search", "Ctrl+F"),
  shortcut("tabs", "下一标签页", "next", "Ctrl+Tab"),
  shortcut("window", "新建窗口", "window", "Ctrl+N"),
  shortcut("copy", "复制", "copy", "Ctrl+C", "编辑"),
  shortcut("paste", "粘贴", "paste", "Ctrl+V", "编辑"),
  shortcut("cut", "剪切", "scissors", "Ctrl+X", "编辑"),
  shortcut("undo", "撤销", "undo", "Ctrl+Z", "编辑"),
  shortcut("all", "全选", "fit", "Ctrl+A", "编辑"),
  shortcut("save", "保存", "save", "Ctrl+S", "编辑"),
  shortcut("delete", "退格", "back", "Backspace", "编辑"),
  plugin("clip-toggle", "剪贴板", "paste"),
  plugin("file-menu", "文件菜单", "folder"),
  plugin("search-toggle", "聚合搜索", "search"),
  plugin("clipboard-menu", "剪贴板菜单", "layers"),
  plugin("window-menu", "窗口菜单", "window"),
  plugin("text-menu", "文本菜单", "files"),
  plugin("search-clipboard", "搜索剪贴板", "search"),
  plugin("clip-show", "打开剪贴板", "paste"),
];
export function findAction(id: string, shortcuts: UserShortcut[] = []): Action | undefined {
  const custom = shortcuts.find(item => item.id === id);
  return custom ? asAction(custom) : library.find(item => item.id === id);
}
export const directions = ["上", "右上", "右", "右下", "下", "左下", "左", "左上"];
export type Slot = { id: string; label: string };
export type Scene = { id: string; name: string; process: string; slots: Slot[] };
export const slot = (id: string): Slot => ({ id, label: findAction(id)?.name ?? "" });
export const initialScenes: Scene[] = [
  { id: "general", name: "通用轮盘", process: "",
    slots: ["copy", "cut", "paste", "undo", "clip-toggle", "file-menu", "all", "search-toggle"].map(slot) },
  { id: "chrome", name: "Chrome", process: "chrome.exe",
    slots: ["new", "restore", "next", "refresh", "close", "clip-toggle", "back", "bookmark"].map(slot) },
  { id: "explorer", name: "文件资源管理器", process: "explorer.exe",
    slots: ["file-menu", "copy", "next", "paste", "clip-toggle", "cut", "back", "undo"].map(slot) },
];

export const accents = [
  ["蓝色", "#315fe9", "#88aaff"], ["紫色", "#7456dc", "#b09aff"],
  ["青色", "#087f83", "#5cd5c7"], ["绿色", "#158256", "#69dba3"],
  ["橙色", "#c45b1a", "#ffa364"], ["玫红", "#c94374", "#ff87ad"],
] as const;
export const defaults = {
  railWidth: 0, panelWidth: 0,
  dark: false, accent: 0, size: 100, gap: 5, hub: 37, label: 14, icon: 26, density: 100, labels: true,
};
export type Look = typeof defaults;
// 0 表示跟随窗口。缩小窗口只限制当前显示宽度，不改写保存的偏好。
export const columns = [
  ["railWidth", "导航栏", 180, 300],
  ["panelWidth", "动作栏", 270, 450],
] as const;
export type ColumnKey = typeof columns[number][0];
export type Column = { key: ColumnKey; label: string; min: number; max: number; width: number };

export function columnLayout(viewport: number, look: Look) {
  function fit([key, label, min, limit]: typeof columns[number], auto: number, available: number): Column {
    const max = Math.max(min, Math.min(limit, available));
    return { key, label, min, max, width: Math.min(max, Math.max(min, look[key] || auto)) };
  }
  const canvas = 400;
  const rail = viewport <= 976 ? null : fit(columns[0], viewport <= 1170 ? 182 : 214,
    viewport - canvas - columns[1][2]);
  const auto = viewport <= 976 ? 278 : viewport <= 1170 ? 288 : Math.max(294, Math.min(364, Math.round(viewport * .24)));
  const panel = viewport <= 700 ? null : fit(columns[1], auto, viewport - (rail?.width ?? 0) - canvas);
  return { rail, panel };
}

export const sliders = [
  ["size", "轮盘大小", 65, 120, "%"],
  ["hub", "中心半径", 28, 54, "%"],
  ["gap", "扇区间距", 2, 14, "px"],
  ["icon", "图标大小", 18, 34, "px"],
  ["label", "标签字号", 11, 17, "px"],
  ["density", "行间距", 80, 120, "%"],
] as const;

export type SavedLook = { name: string; look: Look };
export const maxLooks = 16;
export function lookNameError(name: string, saved: SavedLook[]): string {
  if (!name.trim() || name.trim().length > 24 || /[\p{Cc}\p{Cs}]/u.test(name)) {
    return "名称需为 1 到 24 个字符，不能含控制字符。";
  }
  if (saved.some(item => item.name.toLowerCase() === name.trim().toLowerCase())) return "已有同名外观，请换个名称。";
  return "";
}

function readLook(source: Partial<Look> = {}): Look {
  const look = { ...defaults };
  for (const [key, , min, max] of [...sliders, ...columns]) {
    const v = source[key];
    if (typeof v === "number" && Number.isInteger(v) && v >= min && v <= max) look[key] = v;
  }
  const accent = source.accent;
  if (typeof accent === "number" && Number.isInteger(accent) && accents[accent]) look.accent = accent;
  look.dark = source.dark === true;
  look.labels = source.labels !== false;
  return look;
}

export type Studio = { scenes: Scene[]; shortcuts: UserShortcut[]; look: Look; looks: SavedLook[]; current: string };
export const starting: Studio = { scenes: initialScenes, shortcuts: [], look: defaults, looks: [], current: "chrome" };
// 外观操作共用同一个不可变场景数组。切换应用后撤销或重做外观，仍停在当前应用。
// 在其他页打开调节面板时，避免继续撤销看不见的轮盘编辑。
export function restoreStep(current: Studio, entry: Studio, editingWheel: boolean): Studio | null {
  if (entry.scenes === current.scenes && entry.shortcuts === current.shortcuts) return { ...entry, current: current.current };
  return editingWheel ? entry : null;
}

export const storageKey = "reflex.workbench.v1";
export const encode = (studio: Studio) => JSON.stringify({ format: "reflex.design/1", ...studio }, null, 2);
export function decode(text: string): Studio {
  const raw = JSON.parse(text);
  if (raw?.format !== "reflex.design/1" || !Array.isArray(raw.scenes) || !raw.scenes.length || raw.scenes.length > 33) {
    throw new Error("请选择从本页导出的界面方案。");
  }
  const shortcuts = readShortcuts(raw.shortcuts);
  const ids = new Set<string>();
  const processes = new Set<string>();
  const scenes = raw.scenes.map((item: Scene) => {
    if (!item || typeof item.id !== "string" || !/^[a-z0-9_-]{1,64}$/i.test(item.id) || ids.has(item.id)
      || typeof item.name !== "string" || !item.name.trim() || item.name.length > 30 || /[\p{Cc}\p{Cs}]/u.test(item.name)
      || typeof item.process !== "string" || (item.id === "general" ? item.process !== "" : !validProcess(item.process))
      || processes.has(item.process.toLowerCase()) || !Array.isArray(item.slots) || item.slots.length !== 8) {
      throw new Error("轮盘名称、进程或位置无效。");
    }
    ids.add(item.id);
    processes.add(item.process.toLowerCase());
    const slots = item.slots.map((s: Slot) => {
      const action = findAction(s?.id, shortcuts);
      if (!s || (s.id !== "" && !action) || typeof s.label !== "string" || s.label.length > 12 || /[\p{Cc}\p{Cs}]/u.test(s.label)) {
        throw new Error("轮盘中包含未知动作或标签过长。");
      }
      return action ? { id: action.id, label: s.label.trim() ? s.label : action.name } : slot("");
    });
    return { id: item.id, name: item.name.trim(), process: item.process, slots };
  });
  if (!ids.has("general") || !ids.has(raw.current)) throw new Error("找不到通用轮盘或当前轮盘。");
  const looks: SavedLook[] = [];
  // 旧版方案没有预设。单项损坏不应导致浏览器丢弃整个轮盘。
  if (Array.isArray(raw.looks)) {
    for (const entry of raw.looks) {
      if (typeof entry?.name !== "string" || lookNameError(entry.name, looks)
        || !entry.look || typeof entry.look !== "object" || Array.isArray(entry.look)) continue;
      looks.push({ name: entry.name.trim(), look: readLook(entry.look) });
      if (looks.length === maxLooks) break;
    }
  }
  return { scenes, shortcuts, current: raw.current, look: readLook(raw.look ?? {}), looks };
}

export const validProcess = (name: string) => name === name.trim() && name.length <= 126
  && !/[\\/:*?"<>|\p{Cc}\p{Cs}]/u.test(name) && /^.+\.exe$/i.test(name);

export function readStudio(): Studio {
  try {
    const stored = localStorage.getItem(storageKey);
    if (stored) return decode(stored);
  } catch { /* 浏览器可能禁用本地保存。 */ }
  return starting;
}

export function directionAt(x: number, y: number, radius: number): number {
  if (Math.hypot(x, y) < radius) return -1;
  return (Math.round(Math.atan2(x, -y) / (Math.PI / 4)) + 8) % 8;
}
