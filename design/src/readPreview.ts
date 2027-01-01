import fixture from "../data/ui-browse.json";
import type { Cap, Preview, Row } from "./data";

const record = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const string = (v: unknown): v is string => typeof v === "string";
const strings = (v: unknown): v is string[] => Array.isArray(v) && v.every(string);
const positive = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v > 0;
const icon = (v: unknown) => string(v) && /^icons\/[\w-]+\.svg$/.test(v);
const font = (v: unknown): v is string => string(v) && /^[\p{L}\p{N} ._-]+$/u.test(v);
const palette = (v: unknown): v is Record<string, string> => record(v) && Object.hasOwn(v, "BACKGROUND") &&
  Object.entries(v).every(([key, color]) => /^[A-Z][A-Z0-9_]*$/.test(key) &&
    string(color) && /^#[0-9a-f]{6}$/i.test(color));

function cap(v: unknown): v is Cap {
  return record(v) && string(v.label) && typeof v.mouse === "boolean" && typeof v.prefix === "boolean" &&
    (v.arrow === null || icon(v.arrow)) && (v.title === null || string(v.title));
}

function check(valid: unknown, field: string): asserts valid {
  if (!valid) throw new Error(field + "格式有误，请重新导出触发器预览。");
}

export function readPreview(text: string): Preview {
  let value: unknown;
  try {
    value = JSON.parse(text.replace(/^\uFEFF/, ""));
  } catch {
    throw new Error("无法读取 JSON，请选择应用导出的触发器预览文件。");
  }
  check(record(value) && value.format === 1, "触发器预览版本");
  const { tokens, icons, keyboard, facets, group_by, mouse_parts, rows } = value;
  check(record(tokens) && font(tokens.ui_font) && font(tokens.mono_font) &&
    palette(tokens.dark) && palette(tokens.light), "主题");
  check(record(icons) && Object.values(icons).every(string), "图标");
  check(Array.isArray(facets) && facets.length === fixture.facets.length &&
    fixture.facets.every(({ key }) => facets.some((f) => record(f) && f.key === key &&
      string(f.label) && strings(f.options) && f.options.length > 0)), "筛选条件");
  check(Array.isArray(group_by) && group_by.length === fixture.group_by.length &&
    fixture.group_by.every(({ key }) => group_by.some((g) => record(g) && g.key === key && string(g.label))), "分组");
  check(record(keyboard) && positive(keyboard.width) && positive(keyboard.height) &&
    Array.isArray(keyboard.slots) && keyboard.slots.length > 0, "键盘布局");
  const keys = new Set<number>();
  const { width, height } = keyboard;
  for (const slot of keyboard.slots) {
    check(record(slot) && string(slot.label) && typeof slot.vk === "number" &&
      Number.isInteger(slot.vk) && slot.vk >= 0 && slot.vk <= 65535 && !keys.has(slot.vk) &&
      typeof slot.x === "number" && slot.x >= 0 && positive(slot.w) && slot.x + slot.w <= width &&
      typeof slot.y === "number" && slot.y >= 0 && slot.y < height, "键位");
    keys.add(slot.vk);
  }
  check(strings(mouse_parts), "鼠标部位");
  // 只按图标名使用随页面发布的资源。文件内的 SVG 从不参与解析或渲染。
  const { dark, light, ui_font, mono_font } = tokens;
  return {
    format: 1, tokens: { dark, light, ui_font, mono_font }, icons: fixture.icons,
    facets, group_by, keyboard: { width, height, slots: keyboard.slots }, mouse_parts,
    rows: checkedRows(rows, { dark, light, keys, mouse_parts, facets }, false),
  };
}

export function desktopRows(rows: unknown): Row[] {
  const keys = new Set(fixture.keyboard.slots.map(slot => slot.vk));
  return checkedRows(rows, {
    ...fixture.tokens, keys, mouse_parts: fixture.mouse_parts, facets: fixture.facets,
  }, true);
}

function checkedRows(rows: unknown, meta: {
  dark: Record<string, string>; light: Record<string, string>; keys: Set<number>;
  mouse_parts: string[]; facets: { key: string; options: string[] }[];
}, desktop: boolean): Row[] {
  const { dark, light, keys, mouse_parts, facets } = meta;
  const slots = (v: unknown) => Array.isArray(v) && v.every((key) => keys.has(key));
  const parts = (v: unknown) => strings(v) && v.every((part) => mouse_parts.includes(part));
  const color = (v: unknown) => string(v) && Object.hasOwn(dark, v) && Object.hasOwn(light, v);
  check(Array.isArray(rows), "触发器列表");
  const ids = new Set<string | number>();
  for (const [i, row] of rows.entries()) {
    const field = "第 " + (i + 1) + " 条触发器";
    check(record(row), field);
    if (desktop) {
      check(string(row.id) && /^(0|[1-9][0-9]{0,19})$/.test(row.id)
        && BigInt(row.id) <= 0xffffffffffffffffn && typeof row.editable === "boolean", "本机触发器编号或权限");
      check(row.portableGesture === undefined || row.portableGesture === false ||
        (row.portableGesture === true && row.editable && row.gesture !== null), "手势同步范围");
      check(row.gesture === null || (Array.isArray(row.gesture) && row.gesture.length === 32
        && row.gesture.every(p => Array.isArray(p) && p.length === 2
          && p.every(v => Number.isInteger(v) && Math.abs(v) <= 1000))), "本机手势");
    } else {
      check(typeof row.id === "number" && Number.isSafeInteger(row.id) && row.id >= 0, field + "编号");
    }
    check(!ids.has(row.id), field + "编号");
    ids.add(row.id);
    check(string(row.name) && typeof row.enabled === "boolean" && icon(row.icon) && color(row.tint) &&
      Array.isArray(row.caps) && row.caps.every(cap) && string(row.detail) && color(row.detail_color) &&
      string(row.text) && (row.chord === undefined || strings(row.chord)) && string(row.prefix) &&
      typeof row.key_terminal === "boolean" && slots(row.key_slots) && slots(row.held_slots) &&
      parts(row.mouse_terminal) && parts(row.mouse_prefix), field);
    const labels = row.facets;
    check(record(labels) && facets.every(({ key, options }) => string(labels[key]) && options.includes(labels[key])), field + "筛选值");
  }
  return rows;
}
