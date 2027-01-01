export type DesktopPosition = { ring: number; sector: number; sectors: number; half_step?: boolean };
export type DesktopSlot = {
  label: string;
  action: Record<string, unknown> & { kind: string };
  position?: DesktopPosition;
  scene?: string;
};
export type DesktopOverride = { process: string; slots: DesktopSlot[] };
export type DesktopWheel = {
  id: string;
  name: string;
  accent?: string;
  slots: DesktopSlot[];
  app_overrides?: DesktopOverride[];
};
export type DesktopFile = { version: number; wheels: DesktopWheel[] };

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function fields(value: unknown, where: string, allowed: string[]) {
  if (!record(value)) throw new Error(`${where}应为对象。`);
  const extra = Object.keys(value).find(key => !allowed.includes(key));
  if (extra !== undefined) throw new Error(`${where}含未知字段「${extra}」。`);
}

function label(value: string, where: string) {
  if (typeof value !== "string" || !value.trim() || [...value].length > 30 || /[\p{Cc}\p{Cs}]/u.test(value)) {
    throw new Error(`${where}需要 1–30 个字符，不能全为空白或含控制字符。`);
  }
}

// 只检查动作外壳与 wheels.rs 的版本门槛。动作的参数由桌面端解释。
function actionVersion(action: DesktopSlot["action"], where: string): number {
  if (!record(action) || typeof action.kind !== "string" || !action.kind.trim() || /[\p{Cc}\p{Cs}]/u.test(action.kind)) {
    throw new Error(`${where}缺少有效的动作类型。`);
  }
  switch (action.kind) {
    case "show_panel":
    case "show_wheel":
      throw new Error(`${where}不能打开面板或其他轮盘。`);
    case "local": return 2;
    case "invoke": return 3;
    case "browser": return 4;
    case "send_shortcut": {
      const timing = action.timing;
      if (!record(timing)) return 1;
      const overrides = timing.process_overrides;
      return (timing.key_down_delay_ms ?? 0) !== 0 || (record(overrides) && Object.keys(overrides).length > 0) ? 5 : 1;
    }
    case "selection": return action.operation === "search_prefix_or_open_file" ? 8 : 6;
    case "edit_wheel": return 7;
    default: return 1;
  }
}

function validateSlots(slots: DesktopSlot[], version: number, where: string) {
  if (!Array.isArray(slots) || !slots.length || slots.length > 192) {
    throw new Error(`${where}需要 1–192 个槽位。`);
  }
  const explicit = slots[0]?.position != null;
  if (!explicit && slots.length > 8) throw new Error(`${where}未指定方位时最多包含 8 个槽位。`);
  const rings = new Map<number, DesktopPosition>();
  const occupied = new Set<string>();
  let shared = 0;
  for (const [index, slot] of slots.entries()) {
    const place = `${where}的槽位 ${index + 1}`;
    fields(slot, place, ["label", "action", "position", "scene"]);
    label(slot.label, `${place}名称`);
    const { scene, position } = slot;
    if ((position != null) !== explicit) throw new Error(`${where}的槽位必须全部指定方位，或全部省略方位。`);
    if (scene == null) {
      shared++;
    } else {
      if (typeof scene !== "string" || !/^[a-z0-9_-]{1,32}$/.test(scene)) {
        throw new Error(`${place}的场景名无效。`);
      }
      if (position == null) throw new Error(`${place}引用场景时需要指定方位。`);
      if (version < 6) throw new Error(`${place}的场景需要版本 6 或更高。`);
    }
    if (position != null) {
      fields(position, `${place}的方位`, ["ring", "sector", "sectors", "half_step"]);
      const { ring, sector, sectors, half_step = false } = position;
      if (!Number.isInteger(ring) || ring < 0 || ring > 2 || !Number.isInteger(sectors) || sectors < 1 || sectors > 16
        || !Number.isInteger(sector) || sector < 0 || sector >= sectors || typeof half_step !== "boolean") {
        throw new Error(`${place}的方位无效。圈号应为 0–2，分区数应为 1–16，编号从 0 开始。`);
      }
      const previous = rings.get(ring);
      if (previous && (previous.sectors !== sectors || (previous.half_step ?? false) !== half_step)) {
        throw new Error(`${place}与同一圈的分区数或半分区偏移不一致。`);
      }
      rings.set(ring, position);
      // 场景可以盖过通用槽位，不同场景也可使用同一方位。
      const key = `${ring}/${sector}/${scene ?? ""}`;
      if (occupied.has(key)) throw new Error(`${place}与已有槽位方位重复。`);
      occupied.add(key);
    }
    const required = actionVersion(slot.action, place);
    if (version < required) throw new Error(`${place}的动作需要版本 ${required} 或更高。`);
  }
  if (shared < 1 || shared > 48) throw new Error(`${where}需要 1–48 个通用槽位。`);
}

function validate(file: DesktopFile) {
  fields(file, "轮盘配置", ["version", "wheels"]);
  const { wheels, version } = file;
  if (!Number.isInteger(version) || version < 1 || version > 8) throw new Error("轮盘配置仅支持版本 1–8。");
  if (!Array.isArray(wheels) || wheels.length > 16) throw new Error("轮盘列表无效，最多可配置 16 个轮盘。");
  const ids = new Set<string>();
  for (const wheel of wheels) {
    fields(wheel, "轮盘", ["id", "name", "accent", "slots", "app_overrides"]);
    label(wheel.name, "轮盘名称");
    const where = `轮盘「${wheel.name}」`;
    if (typeof wheel.id !== "string" || !/^[a-zA-Z0-9_-]{1,64}$/.test(wheel.id) || ids.has(wheel.id)) {
      throw new Error(`${where}的轮盘标识无效或重复。`);
    }
    ids.add(wheel.id);
    if (wheel.accent !== undefined && !["mint", "violet", "amber"].includes(wheel.accent)) {
      throw new Error(`${where}的配色无效。`);
    }
    validateSlots(wheel.slots, version, where);
    const { app_overrides: apps = [] } = wheel;
    if (!Array.isArray(apps) || apps.length > 32) throw new Error(`${where}的应用覆盖需要列表，最多 32 个。`);
    const processes = new Set<string>();
    for (const app of apps) {
      fields(app, `${where}的应用覆盖`, ["process", "slots"]);
      // 原生文件按原文区分 chrome、chrome.exe，也允许 @desktop。
      const name = app.process;
      if (typeof name !== "string" || !name || name.trim() !== name || name === "." || name === ".."
        || [...name].length > 260 || /[\p{Cc}\p{Cs}\/\\:<>"|?*]/u.test(name)) {
        throw new Error(`${where}的应用覆盖进程名无效。`);
      }
      const key = name.toLowerCase();
      if (processes.has(key)) throw new Error(`${where}的应用覆盖进程「${name}」重复。`);
      processes.add(key);
      validateSlots(app.slots, version, `${where}应用「${name}」`);
    }
  }
}

// 普通 JSON.parse 会将 u64 四舍五入。大整数用可跨 structuredClone 的 bigint 保存，
// 输出时还原为 JSON 数字。旧浏览器无法保证数字精度时拒绝读取。
const { rawJSON } = JSON as JSON & { rawJSON?: (text: string) => unknown };
const hasSource = JSON.parse("0", (_key, _value, context?: { source: string }) => context?.source) === "0";

function readValue(key: string, value: unknown, context?: { source?: string }): unknown {
  if (/\p{Cs}/u.test(key) || (typeof value === "string" && /\p{Cs}/u.test(value))) {
    throw new Error("轮盘配置包含无效的 Unicode 字符。");
  }
  if (typeof value !== "number") return value;
  const source = context?.source;
  if (!Number.isFinite(value)) throw new Error("轮盘配置的数值超出范围。");
  if (Number.isSafeInteger(value) && !Object.is(value, -0) && (!source || source === String(value))) return value;
  if (!Number.isInteger(value) && source === String(value)) return value;
  if (!source || !rawJSON) {
    throw new Error("当前浏览器无法无损读取轮盘中的数字，请升级浏览器。");
  }
  if (!Number.isSafeInteger(value) && /^-?\d+$/.test(source)) return BigInt(source);
  // 例如 1.0 或高精度小数，保留原文，避免改变动作参数类型或精度。
  return rawJSON(source);
}

export function parseDesktopFile(text: string): DesktopFile {
  let file: DesktopFile;
  try {
    file = JSON.parse(text.replace(/^\uFEFF/, ""), readValue);
  } catch (error) {
    if (error instanceof SyntaxError) throw new Error("轮盘配置不是有效的 JSON。");
    throw error;
  }
  // 缺少 source 时，1.00000000000000001 也可能已经被舍入为安全整数 1。
  if (!hasSource && /\d[.eE]/.test(text.replace(/"(?:[^"\\]|\\.)*"/g, ""))) {
    throw new Error("当前浏览器无法无损读取轮盘中的小数，请升级浏览器。");
  }
  validate(file);
  // Rust 的 Option 接受 null。只规范化槽位本身的可选字段，不触碰动作内部。
  for (const wheel of file.wheels) {
    for (const layout of [wheel, ...(wheel.app_overrides ?? [])]) {
      for (const slot of layout.slots) {
        if (slot.position === null) delete slot.position;
        if (slot.scene === null) delete slot.scene;
      }
    }
  }
  return file;
}

export function printDesktopFile(file: DesktopFile): string {
  validate(file);
  return JSON.stringify(file, (_, value: unknown) => {
    if (typeof value === "bigint") {
      if (!rawJSON) throw new Error("当前浏览器无法无损导出大整数。");
      return rawJSON(String(value));
    }
    if (typeof value === "number" && (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))) {
      throw new Error("轮盘配置中的数字无法安全导出。");
    }
    return value;
  }, 2);
}
