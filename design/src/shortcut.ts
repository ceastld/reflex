// 与桌面端 shortcut.rs 共用命名约定。显示名可直接重新解析，物理键只按 code 识别。
const names = new Map<number, string>();
const aliases = new Map<string, number>();
const codes = new Map<string, string>();

function key(vk: number, name: string, code = name, otherNames = "") {
  names.set(vk, name);
  codes.set(code, name);
  aliases.set(name.toLowerCase(), vk);
  if (otherNames) for (const alias of otherNames.split(" ")) aliases.set(alias, vk);
}

key(0xa2, "Ctrl", "ControlLeft", "control leftctrl lctrl leftcontrol lcontrol 左ctrl 左control 左控制键");
key(0xa3, "RightCtrl", "ControlRight", "rctrl rightcontrol rcontrol 右ctrl 右control 右控制键");
key(0xa0, "Shift", "ShiftLeft", "leftshift lshift 左shift 左上档键");
key(0xa1, "RightShift", "ShiftRight", "rshift 右shift 右上档键");
key(0xa4, "Alt", "AltLeft", "leftalt lalt 左alt");
key(0xa5, "RightAlt", "AltRight", "ralt 右alt");
key(0x5b, "Win", "MetaLeft", "windows leftwin lwin 左win 左windows");
key(0x5c, "RightWin", "MetaRight", "rwin 右win 右windows");

key(0x08, "Backspace", "Backspace", "back bs 退格 退格键");
key(0x09, "Tab", "Tab", "制表 制表键");
key(0x0d, "Enter", "Enter", "return 回车 回车键");
key(0x13, "Pause", "Pause", "break");
key(0x14, "CapsLock", "CapsLock", "capital 大写锁定");
key(0x1b, "Esc", "Escape", "escape 退出键");
key(0x20, "Space", "Space", "spacebar 空格 空格键");
key(0x21, "PageUp", "PageUp", "pgup 向上翻页");
key(0x22, "PageDown", "PageDown", "pgdn pgdown 向下翻页");
key(0x23, "End", "End", "行尾");
key(0x24, "Home", "Home", "行首");
key(0x25, "Left", "ArrowLeft", "arrowleft 左 左方向键 ←");
key(0x26, "Up", "ArrowUp", "arrowup 上 上方向键 ↑");
key(0x27, "Right", "ArrowRight", "arrowright 右 右方向键 →");
key(0x28, "Down", "ArrowDown", "arrowdown 下 下方向键 ↓");
key(0x2c, "PrintScreen", "PrintScreen", "prtsc prtscr 截图键");
key(0x2d, "Insert", "Insert", "ins 插入");
key(0x2e, "Delete", "Delete", "del 删除 删除键");
key(0x5d, "Apps", "ContextMenu", "menu 菜单键");

for (const letter of "ABCDEFGHIJKLMNOPQRSTUVWXYZ") key(letter.charCodeAt(0), letter, "Key" + letter);
for (let i = 0; i <= 9; i++) {
  key(0x30 + i, String(i), "Digit" + i);
  key(0x60 + i, "Numpad" + i);
}
for (let i = 1; i <= 24; i++) key(0x6f + i, "F" + i);
for (const [vk, op] of [[0x6a, "Multiply"], [0x6b, "Add"], [0x6d, "Subtract"],
  [0x6e, "Decimal"], [0x6f, "Divide"]] as const) {
  key(vk, "Numpad" + op, "Numpad" + op, op.toLowerCase());
}
key(0x90, "NumLock");
key(0x91, "ScrollLock");
key(0xad, "VolumeMute", "AudioVolumeMute", "mute 静音");
key(0xae, "VolumeDown", "AudioVolumeDown", "音量减 音量减少 减小音量");
key(0xaf, "VolumeUp", "AudioVolumeUp", "音量加 音量增加 增大音量");
key(0xba, "Semicolon", "Semicolon", ";");
key(0xbb, "Plus", "Equal", "equals =");
key(0xbc, "Comma", "Comma", ",");
key(0xbd, "Minus", "Minus", "-");
key(0xbe, "Period", "Period", "dot .");
key(0xbf, "Slash", "Slash", "/");
key(0xc0, "Backtick", "Backquote", "grave \x60");
key(0xdb, "LeftBracket", "BracketLeft", "[");
key(0xdc, "Backslash", "Backslash", "\\");
key(0xdd, "RightBracket", "BracketRight", "]");
key(0xde, "Quote", "Quote", "apostrophe '");

export function keyFromCode(code: string): string | undefined {
  return codes.get(code);
}

function parseKey(part: string): number {
  const name = part.trim().replace(/[ \t\r\n\f_]/g, "").toLowerCase();
  if (!name) throw new Error("请填写完整按键组合。加号键写作 Plus，例如 Ctrl+Plus。");
  const vk = aliases.get(name);
  if (vk !== undefined) return vk;
  const hex = /^vk(?:0x)?([0-9a-f]+)$/.exec(name);
  if (hex) return Number.parseInt(hex[1], 16);
  throw new Error("无法识别按键“" + part.trim() + "”。");
}

const families = new Map([
  [0xa0, "Shift"], [0xa1, "Shift"], [0xa2, "Ctrl"], [0xa3, "Ctrl"],
  [0xa4, "Alt"], [0xa5, "Alt"], [0x5b, "Win"], [0x5c, "Win"],
]);

// Windows 还允许以 VK_XX 读回没有常用显示名的系统键。
function terminal(vk: number) {
  return names.has(vk) || vk === 0x0c || (vk >= 0x29 && vk <= 0x2b) || vk === 0x2f ||
    vk === 0x5f || vk === 0x6c || (vk >= 0xa6 && vk <= 0xb7) || vk === 0xdf ||
    vk === 0xe2 || (vk >= 0xf6 && vk <= 0xfe);
}

export function parseShortcut(text: string): { keys: number[]; display: string } {
  if (typeof text !== "string" || !text.trim()) throw new Error("请填写按键组合，例如 Ctrl+Shift+N。");
  if (text.length > 256 || new TextEncoder().encode(text).length > 256) {
    throw new Error("快捷键不能超过 256 字节。");
  }
  const keys = text.split("+").map(parseKey);
  if (keys.length > 5) throw new Error("快捷键最多包含四个修饰键和一个普通键。");
  const held = new Set<string>();
  for (const vk of keys.slice(0, -1)) {
    const family = families.get(vk);
    if (!family) throw new Error("普通键只能放在快捷键末尾。");
    if (held.has(family)) throw new Error("不能重复使用同类修饰键，包括左右两侧。");
    held.add(family);
  }
  const last = keys[keys.length - 1];
  if (families.has(last) || (last >= 0x10 && last <= 0x12)) {
    throw new Error("快捷键末尾必须是普通键，不能仅发送修饰键。");
  }
  if (!terminal(last)) throw new Error("不支持这个虚拟键，请选择普通键。");
  const display = keys.map((vk) => names.get(vk) ?? "VK_" + vk.toString(16).toUpperCase().padStart(2, "0")).join("+");
  return { keys, display };
}
