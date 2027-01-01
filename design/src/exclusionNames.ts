// 本机原有进程名最多 260 字节。新写入的名单还须符合账号同步的长度和后缀规则。
export function validName(name: unknown): name is string {
  return typeof name === "string" && !!name && name !== "." && name !== ".." && name === name.trim()
    && !/[\p{Cc}\p{Cs}\/\\:*?;"<>|]/u.test(name) && !/\.exe$/i.test(name)
    && new TextEncoder().encode(name).length <= 260;
}

export function addNames(names: string[], input: string) {
  const items = input.split(";").map(item => item.trim()).filter(Boolean);
  if (!items.length) throw new Error("请输入进程文件名。");
  const next = [...names];
  const known = new Set(names.map(name => name.toLowerCase().replace(/\.exe$/, "")));
  for (const item of items) {
    const name = item.toLowerCase().replace(/\.exe$/, "");
    if (!validName(name) || new TextEncoder().encode(item).length > 260) {
      throw new Error("请输入有效的进程文件名，例如 chrome.exe。");
    }
    if (new TextEncoder().encode(name).length > 256) throw new Error("可同步的进程名最多为 256 字节。");
    if (known.has(name)) throw new Error("名单已包含「" + name + "」。");
    known.add(name);
    next.push(name);
  }
  if (next.length > 64) throw new Error("名单最多可添加 64 个进程。");
  return next.sort();
}
