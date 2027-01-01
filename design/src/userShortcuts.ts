import { parseShortcut } from "./shortcut";
import type { Action, Studio } from "./wheelModel";

export type UserShortcut = { id: string; name: string; keys: string };
export type ShortcutEdit = { index: number; existing?: UserShortcut };

export function readShortcuts(data: unknown = []): UserShortcut[] {
  if (!Array.isArray(data) || data.length > 256) throw new Error("一个方案最多支持 256 个自定义快捷键。");
  const ids = new Set<string>();
  return data.map(item => {
    if (typeof item?.id !== "string" || !/^user-[a-z0-9-]{1,64}$/.test(item.id) || ids.has(item.id)) {
      throw new Error("自定义动作编号无效或重复。");
    }
    if (typeof item.name !== "string" || !item.name.trim() || item.name.length > 12 || /[\p{Cc}\p{Cs}]/u.test(item.name)) {
      throw new Error("快捷键名称需要 1 到 12 个字符。");
    }
    if (typeof item.keys !== "string") throw new Error("请填写快捷键。");
    ids.add(item.id);
    return { id: item.id, name: item.name.trim(), keys: parseShortcut(item.keys).display };
  });
}

export function asAction({id, name, keys}: UserShortcut): Action {
  return { id, name, keys, icon: "keyboard", group: "自定义" };
}

export function references(studio: Studio, id: string) {
  return studio.scenes.flatMap(scene => scene.slots.flatMap((position, index) =>
    position.id === id ? [{ scene: scene.name, index }] : []));
}

// 新建与放入当前位置是一次编辑。改名只更新仍在使用原名称的扇区。
export function saveShortcut(studio: Studio, draft: UserShortcut, index?: number): Studio {
  const [item] = readShortcuts([draft]);
  const previous = studio.shortcuts.find(s => s.id === item.id);
  if (index !== undefined && (!Number.isInteger(index) || index < 0 || index >= 8 || previous)) {
    throw new Error("请选择新快捷键的放置位置。");
  }
  if (!previous && studio.shortcuts.length >= 256) throw new Error("自定义快捷键已达 256 个。");
  const shortcuts = previous
    ? studio.shortcuts.map(s => s.id === item.id ? item : s)
    : [item, ...studio.shortcuts];
  const scenes = studio.scenes.map(scene => {
    const slots = scene.slots.map((s, i) => {
      if (index === i && scene.id === studio.current) return { id: item.id, label: item.name };
      if (previous && s.id === item.id && (!s.label.trim() || s.label === previous.name)) {
        return { ...s, label: item.name };
      }
      return s;
    });
    return { ...scene, slots };
  });
  return { ...studio, shortcuts, scenes };
}

export function removeShortcut(studio: Studio, id: string): Studio {
  if (!studio.shortcuts.some(item => item.id === id)) throw new Error("未找到自定义动作。");
  const shortcuts = studio.shortcuts.filter(item => item.id !== id);
  const scenes = studio.scenes.map(scene => ({
    ...scene, slots: scene.slots.map(s => s.id === id ? { id: "", label: "" } : s),
  }));
  return { ...studio, scenes, shortcuts };
}
