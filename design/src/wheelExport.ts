import { directions, findAction, validProcess, type Scene } from "./wheelModel";

// 对齐桌面端 shortcut.rs，未指定左右的修饰键使用左键。
const virtualKeys = new Map<string, number>([
  ["Ctrl", 0xa2], ["Alt", 0xa4], ["Shift", 0xa0],
  ["Left", 0x25], ["Right", 0x27], ["Tab", 0x09], ["Backspace", 0x08],
]);

function keyCode(key: string): number {
  if (/^[A-Z]$/.test(key)) return key.charCodeAt(0);
  const code = virtualKeys.get(key);
  if (code === undefined) throw new Error(`无法导出按键「${key}」。`);
  return code;
}

function checkLabel(text: string, field: string) {
  if (typeof text !== "string" || !text.trim() || [...text].length > 30 || /[\p{Cc}\p{Cs}]/u.test(text)) {
    throw new Error(`${field}需要 1 至 30 个字符，不能全为空格或含控制字符。`);
  }
}

function layout(scene: Scene) {
  if (!Array.isArray(scene.slots) || scene.slots.length !== directions.length) {
    throw new Error(`「${scene.name}」需要保留八个方向，未使用的格子可以留空。`);
  }
  const slots = [];
  for (const [sector, slot] of scene.slots.entries()) {
    if (slot?.id === "") continue;
    const field = `「${scene.name}」的${directions[sector]}方`;
    // 仅从内置目录取动作，不将导入方案里的自定义字段传给桌面端。
    const item = findAction(slot?.id);
    if (!item) throw new Error(`${field}包含未知动作，请重新选择。`);
    checkLabel(slot.label, `${field}标签`);
    const position = { ring: 0, sector, sectors: directions.length };
    if (item.group === "EaClip" && item.verb) {
      const action = { kind: "plugin", pluginId: "eaclip", actionId: item.verb, actionVersion: 1, parameters: {} };
      slots.push({ label: slot.label, action, position });
    } else if (item.keys) {
      const action = { kind: "send_shortcut", keys: item.keys.split("+").map(keyCode) };
      slots.push({ label: slot.label, action, position });
    } else {
      throw new Error(`${field}的动作暂不支持导出。`);
    }
  }
  if (!slots.length) throw new Error(`「${scene.name}」至少需要一个动作。`);
  return slots;
}

/** 只生成桌面端轮盘配置文本，不写入配置或创建呼出组合。 */
export function wheelDraft(scenes: Scene[]): string {
  if (!Array.isArray(scenes) || scenes.length > 33) throw new Error("一个轮盘最多支持 32 个应用布局。");
  const ids = new Set<string>();
  const processes = new Set<string>();
  for (const scene of scenes) {
    if (!scene || typeof scene.id !== "string" || !/^[a-z0-9_-]{1,64}$/i.test(scene.id) || ids.has(scene.id)) {
      throw new Error("轮盘标识无效或重复，请检查方案。");
    }
    ids.add(scene.id);
    checkLabel(scene.name, "轮盘名称");
    const process = scene.process;
    if (typeof process !== "string" || /[\p{Cc}\p{Cs}]/u.test(process)
      || (scene.id === "general" ? process !== "" : !validProcess(process))) {
      throw new Error(`「${scene.name}」的进程名无效。通用轮盘应留空，应用布局需填写 exe 文件名。`);
    }
    const key = process.toLowerCase();
    if (processes.has(key)) throw new Error(`应用「${process}」只能配置一个布局。`);
    processes.add(key);
  }
  const general = scenes.find(scene => scene.id === "general");
  if (!general) throw new Error("缺少通用轮盘，请检查方案。");
  const overrides = scenes.filter(scene => scene !== general)
    .map(scene => ({ process: scene.process, slots: layout(scene) }));
  const wheel = {
    id: general.id, name: general.name, accent: "mint", slots: layout(general),
    ...(overrides.length ? { app_overrides: overrides } : {}),
  };
  return JSON.stringify({ version: 6, wheels: [wheel] }, null, 2);
}
