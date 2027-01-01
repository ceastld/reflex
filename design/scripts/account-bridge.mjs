import { execFile, spawn } from "node:child_process";
import { win32 } from "node:path";

const endpoint = "/__reflex/account";
const limit = 4 * 1024 * 1024;
const unavailable = "请在 Windows 本机安装或更新 Reflex，再重新连接账号。";
const busy = "正在处理账号请求，请稍后再试。";
const hex = /^[a-f0-9]{64}$/;
const uuid = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/;
const loopback = new Set(["127.0.0.1", "::1", "::ffff:127.0.0.1"]);
const syncStates = new Set(["synced", "upload", "download", "merge", "conflict", "pending", "review", "unsupported", "error", "off"]);

function sameOrigin(req) {
  const { host, origin, "sec-fetch-site": site, "sec-fetch-dest": dest } = req.headers;
  const { encrypted, localPort, localAddress, remoteAddress } = req.socket;
  if (!loopback.has(remoteAddress) || !loopback.has(localAddress)) return false;
  if ((site && site !== "same-origin") || (dest && dest !== "empty")) return false;
  if (req.headersDistinct.host?.length !== 1 || req.headersDistinct.origin?.length !== 1) return false;
  const port = localPort === (encrypted ? 443 : 80) ? "" : ":" + localPort;
  return ["127.0.0.1", "[::1]", "localhost"].some(name =>
    host === name + port && origin === (encrypted ? "https://" : "http://") + host);
}

function record(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function only(body, keys) {
  return Object.keys(body).every(key => keys.includes(key));
}

// 本机轮盘接口只接受公开投影。外部动作仅有分类和索引，程序路径与命令正文不能穿过桥。
function projectedFile(file) {
  const slots = items => Array.isArray(items) && items.length <= 192 && items.every(slot => {
    if (!record(slot) || !only(slot, ["label", "scene", "position", "action"]) || !record(slot.action)) return false;
    const a = slot.action;
    if (a.kind === "desktop_reference") return only(a, ["kind", "category", "index"])
      && Number.isInteger(a.index) && a.index >= 0 && typeof a.category === "string";
    if (a.kind === "send_shortcut") return only(a, ["kind", "keys"])
      && Array.isArray(a.keys) && a.keys.length <= 5 && a.keys.every(Number.isInteger);
    return a.kind === "plugin" && a.pluginId === "eaclip" && only(a, ["kind", "pluginId", "actionId", "actionVersion", "parameters"])
      && (a.parameters === undefined || (record(a.parameters) && !Object.keys(a.parameters).length));
  });
  return record(file) && only(file, ["version", "wheels"]) && file.version === 8
    && Array.isArray(file.wheels) && file.wheels.length <= 16 && file.wheels.every(wheel => record(wheel)
      && only(wheel, ["id", "name", "accent", "slots", "app_overrides"]) && slots(wheel.slots)
      && (wheel.app_overrides === undefined || (Array.isArray(wheel.app_overrides) && wheel.app_overrides.length <= 32
        && wheel.app_overrides.every(app => record(app) && only(app, ["process", "slots"]) && slots(app.slots)))));
}

function bindingId(id) {
  return typeof id === "string" && /^(0|[1-9][0-9]{0,19})$/.test(id) && BigInt(id) <= 0xffffffffffffffffn;
}

// 按 ExcludedApplications 校验进程名和重复项，保留原文交桌面端规范化。
// 本机允许 260 个 UTF-8 字节，基础云端协议最多 256 个字节。
function validExclusions(names, maxBytes) {
  if (!Array.isArray(names) || names.length > 64) return false;
  const seen = new Set();
  return names.every(name => {
    if (typeof name !== "string" || Buffer.byteLength(name) > maxBytes
      || /^\p{White_Space}|\p{White_Space}$|[\p{Cc}\p{Cs}\/\\:*?;"<>|]/u.test(name)) return false;
    const key = name.toLowerCase().replace(/\.exe$/, "");
    if (!key || key === "." || key === ".." || key.endsWith(".exe") || key.trim() !== key || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

function exclusionOp(op) {
  return op === "exclusions" || op === "saveExclusions";
}

function projectedRow(row) {
  const strings = v => Array.isArray(v) && v.every(s => typeof s === "string");
  return record(row) && only(row, ["id", "name", "enabled", "editable", "gesture", "portableGesture", "icon", "tint",
    "caps", "detail", "detail_color", "text", "chord", "prefix", "facets", "key_terminal", "key_slots",
    "held_slots", "mouse_terminal", "mouse_prefix"])
    && bindingId(row.id) && typeof row.enabled === "boolean" && typeof row.editable === "boolean"
    && (row.portableGesture === undefined || typeof row.portableGesture === "boolean")
    && (!row.portableGesture || (row.editable && row.gesture !== null))
    && typeof row.key_terminal === "boolean"
    && strings([row.name, row.icon, row.tint, row.detail, row.detail_color, row.text, row.prefix])
    && strings(row.chord) && strings(row.mouse_terminal) && strings(row.mouse_prefix)
    && [row.key_slots, row.held_slots].every(slots => Array.isArray(slots) && slots.every(Number.isInteger))
    && record(row.facets) && only(row.facets, ["input", "action", "scope", "status"])
    && strings(Object.values(row.facets))
    && Array.isArray(row.caps) && row.caps.every(cap => record(cap)
      && only(cap, ["label", "mouse", "prefix", "arrow", "title"])
      && typeof cap.label === "string" && typeof cap.mouse === "boolean" && typeof cap.prefix === "boolean"
      && [cap.arrow, cap.title].every(v => v === null || typeof v === "string"))
    && (row.gesture === null || (Array.isArray(row.gesture) && row.gesture.length === 32
      && row.gesture.every(p => Array.isArray(p) && p.length === 2
        && p.every(v => Number.isInteger(v) && Math.abs(v) <= 1000))));
}

function valid(body) {
  if (!record(body)) return false;
  if (body.op === "settings" || body.op === "status") return only(body, ["op"]);
  if (typeof body.accountKey !== "string" || !hex.test(body.accountKey)) return false;
  const common = ["op", "accountKey"];
  if (["read", "wheels", "bindings", "progress", "exclusions"].includes(body.op)) return only(body, common);
  const { revision, file, theme, excluded, enabled } = body;
  if (typeof revision !== "string") return false;
  if (body.op === "saveExclusions") {
    return only(body, [...common, "revision", "excluded"]) && hex.test(revision) && validExclusions(excluded, 260);
  }
  if (body.op === "saveBindings") {
    return only(body, [...common, "revision", "enabled"]) && hex.test(revision) && record(enabled)
      && Object.keys(enabled).length > 0 && Object.keys(enabled).length <= 512
      && Object.entries(enabled).every(([id, value]) => bindingId(id) && typeof value === "boolean");
  }
  if (body.op === "saveWheels") {
    return only(body, [...common, "revision", "file"]) && hex.test(revision) && projectedFile(file);
  }
  if (body.op !== "save" || !/^(0|[1-9][0-9]{0,19})$/.test(revision) || BigInt(revision) > 0xffffffffffffffffn
    || !only(body, [...common, "revision", "theme", "excluded", "enabled"])) return false;
  if (![null, "system", "light", "dark"].includes(theme)) return false;
  if (!validExclusions(excluded, 256)) return false;
  return record(enabled) && Object.keys(enabled).length <= 512
    && Object.entries(enabled).every(([id, value]) => uuid.test(id) && typeof value === "boolean");
}

function publicResult(body, result) {
  if (body.op === "settings") return result.ok === true && only(result, ["ok"]);
  const status = ["state", "accountKey", "name", "service", "gestureSync", "wheelSync"];
  if ([result.gestureSync, result.wheelSync].some(flag => flag !== undefined && typeof flag !== "boolean")) return false;
  if (body.op === "status") {
    if (result.state === "signed_out") return only(result, ["state"]);
    return only(result, status) && ["paused", "enabled"].includes(result.state) && hex.test(result.accountKey);
  }
  if (body.accountKey !== result.accountKey) return false;
  if (exclusionOp(body.op)) {
    return only(result, ["accountKey", "revision", "excluded"]) && typeof result.revision === "string"
      && hex.test(result.revision) && validExclusions(result.excluded, 260);
  }
  if (body.op === "progress") {
    return only(result, ["accountKey", "basic", "gestures", "wheels"])
      && [result.basic, result.gestures, result.wheels].every(state => syncStates.has(state));
  }
  if (body.op === "bindings" || body.op === "saveBindings") {
    return only(result, ["accountKey", "revision", "rows"]) && typeof result.revision === "string"
      && hex.test(result.revision) && Array.isArray(result.rows) && result.rows.length <= 512
      && result.rows.every(projectedRow);
  }
  if (body.op === "wheels" || body.op === "saveWheels") {
    if (!only(result, ["accountKey", "revision", "file", "portable"]) || !hex.test(result.revision)
      || !projectedFile(result.file)) return false;
    if (result.portable === undefined) return true;
    const slots = result.file.wheels.flatMap(w => [w, ...(w.app_overrides ?? [])].flatMap(layout => layout.slots));
    return Array.isArray(result.portable) && result.portable.length === slots.length
      && result.portable.every((value, i) => typeof value === "boolean" && (!value || !slots[i].scene));
  }
  return result.state === "enabled" && only(result, [...status, "revision", "theme", "excluded", "triggers"])
    && Array.isArray(result.triggers) && result.triggers.every(item =>
      record(item) && only(item, ["id", "title", "message", "action", "enabled"]) && typeof item.action === "string");
}

// 参数只由下方的固定分支选择。账号键、修订和轮盘原文一律走 stdin。
function installed(flag, input, signal) {
  const base = process.env.LOCALAPPDATA;
  if (process.platform !== "win32" || !base || !/^[a-z]:[\\/]/i.test(base)) throw new Error(unavailable);
  const exe = win32.join(base, "Programs", "OmniTrigger", "omnitrigger.exe");
  const options = { windowsHide: true, shell: false, signal };
  return new Promise((resolve, reject) => {
    if (flag === "--account-settings") {
      const child = spawn(exe, [flag], { ...options, stdio: "ignore", detached: true });
      child.once("error", reject);
      child.once("spawn", () => {
        child.unref();
        resolve('{"ok":true}');
      });
      return;
    }
    const child = execFile(exe, [flag], { ...options, maxBuffer: limit, encoding: "buffer" }, (error, stdout) => {
      if (error && (flag === "--help" || typeof error.code !== "number")) return reject(error);
      const text = new TextDecoder("utf-8", { fatal: true });
      try {
        const output = text.decode(stdout);
        if (error && !Object.hasOwn(JSON.parse(output), "error")) return reject(error);
        resolve(output);
      } catch {
        reject(new Error(unavailable));
      }
    });
    child.stdin.on("error", reject);
    child.stdin.end(input);
  });
}

async function run(invoke, flag, input, timeout) {
  const controller = new AbortController();
  let timer;
  const deadline = new Promise((_, reject) => {
    timer = setTimeout(() => {
      reject(new Error("timeout"));
      controller.abort();
    }, timeout);
  });
  try {
    return await Promise.race([invoke(flag, input, controller.signal), deadline]);
  } finally {
    clearTimeout(timer);
  }
}

function safeError(message) {
  if (typeof message === "string" && message.length <= 200 && /\p{Script=Han}/u.test(message)
    && /^[\p{Script=Han}0-9 ，。？！、《》「」：“”【】（）…–]+$/u.test(
      message.replace(/Reflex|Alinko|Windows|EaClip|JSON|MiB/g, ""))) {
    return message;
  }
  return "账号操作未完成，请到 Reflex 的账号设置中检查同步状态。";
}

async function readInput(req, size) {
  const timer = setTimeout(() => req.destroy(), 5000);
  try {
    const bytes = Buffer.alloc(size);
    let used = 0;
    for await (const chunk of req) {
      bytes.set(chunk, used);
      used += chunk.length;
    }
    if (used !== size) return null;
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    const body = JSON.parse(text);
    return valid(body) ? { text, body } : null;
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

export function accountBridge({ invoke = installed, timeout = 30000 } = {}) {
  let active = 0;
  let nextSettings = 0;
  function attach(server) {
    server.middlewares.use(async (req, res, next) => {
      if (req.url !== endpoint) return next();
      function send(status, output) {
        res.writeHead(status, {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
          "Content-Security-Policy": "default-src 'none'; frame-ancestors 'none'",
          "X-Content-Type-Options": "nosniff",
          "Cross-Origin-Resource-Policy": "same-origin",
        });
        res.end(status === 200 ? output : JSON.stringify({ error: output }));
      }
      if (req.method !== "POST") return send(405, "请使用 POST 提交账号请求。");
      if (!sameOrigin(req)) return send(403, "账号操作仅允许本机同源请求。");
      if (!/^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(req.headers["content-type"])
        || req.headers["content-encoding"] || req.headers["transfer-encoding"]) {
        return send(415, "请使用 UTF-8 JSON 提交账号请求。");
      }
      const size = Number(req.headers["content-length"]);
      if (!Number.isInteger(size) || size <= 0) return send(411, "账号请求缺少内容长度。");
      if (size > limit) return send(413, "账号请求不能超过 4 MiB。");
      if (active >= 2) return send(429, busy);
      active++;
      try {
        const request = await readInput(req, size);
        if (!request) return send(400, "账号请求格式或参数无效。");
        const settings = request.body.op === "settings";
        if (settings) {
          if (Date.now() < nextSettings) return send(429, "已请求打开账号设置，请稍后再试。");
          nextSettings = Date.now() + 5000;
        }
        const help = await run(invoke, "--help", undefined, Math.min(timeout, 5000));
        if (!/(?:^|\s)--web-account(?:\s|$)/.test(help)) return send(503, unavailable);
        if (res.destroyed) return;
        const output = settings
          ? await run(invoke, "--account-settings", undefined, Math.min(timeout, 5000))
          : await run(invoke, "--web-account", request.text, timeout);
        if (typeof output !== "string" || Buffer.byteLength(output) > limit) return send(502, unavailable);
        const result = JSON.parse(output);
        if (!record(result)) return send(502, unavailable);
        if (Object.hasOwn(result, "error")) {
          if (result.error === "账号请求格式无效，请刷新后重试。") {
            if (request.body.op === "progress") return send(503, "请更新本机 Reflex 后再查看同步进度。");
            if (exclusionOp(request.body.op)) return send(503, "请更新本机 Reflex 后再编辑本机黑名单。");
          }
          return send(400, safeError(result.error));
        }
        if (!publicResult(request.body, result)) return send(502, unavailable);
        if (request.body.op === "progress" || exclusionOp(request.body.op)) return send(200, JSON.stringify(result));
        // 不经过 JSON.stringify，防止把轮盘参数中的大整数舍入。
        send(200, output);
      } catch (error) {
        if (error?.message === "timeout") return send(504, "账号请求超时，请重新读取当前配置。");
        send(503, unavailable);
      } finally {
        active--;
      }
    });
  }
  return { name: "reflex-account-bridge", apply: "serve", configureServer: attach, configurePreviewServer: attach };
}
