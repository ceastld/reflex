import { execFile } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { json } from "node:stream/consumers";
import { fileURLToPath } from "node:url";

const scripts = path.dirname(fileURLToPath(import.meta.url));
const endpoint = "/__reflex/gesture";
const unavailable = "试画服务不可用，请安装 Rust 后在本机重新运行 npm run dev";
const reasons = {
  copy: "识别为复制（Ctrl+C）",
  paste: "识别为粘贴（Ctrl+V）",
  backspace: "识别为退格（Backspace）",
  short: "轨迹太短，请至少画 32 像素",
  small: "起笔范围太小，请把手势画大一些",
  choice: "同时接近多个手势，请把转折画清楚",
  miss: "未匹配，请按示例方向再画一次",
};

function run(file, args, input) {
  return new Promise((resolve, reject) => {
    const options = { windowsHide: true, timeout: input ? 3000 : 30000, maxBuffer: 65536 };
    const child = execFile(file, args, options, (error, stdout) => {
      if (error) reject(error);
      else resolve(stdout.trim());
    });
    child.stdin.on("error", reject);
    child.stdin.end(input);
  });
}

// 一个开发服务器只按需编译一次，输入点不会进入路径、命令参数或文件。
async function build(dir) {
  const core = path.resolve(scripts, "../../crates/omnitrigger-core/src/lib.rs");
  const library = path.join(dir, "libomnitrigger_core.rlib");
  const helper = path.join(dir, process.platform === "win32" ? "gesture.exe" : "gesture");
  await run("rustc", [
    "--edition=2024", "--crate-name=omnitrigger_core", "--crate-type=rlib", core, "-o", library,
  ]);
  await run("rustc", [
    "--edition=2024", path.join(scripts, "gesture-preview.rs"),
    "--extern", "omnitrigger_core=" + library, "-o", helper,
  ]);
  return helper;
}

function sameOrigin(req) {
  const { host, origin, "sec-fetch-site": site } = req.headers;
  const { encrypted, localPort, remoteAddress } = req.socket;
  if (!["127.0.0.1", "::1", "::ffff:127.0.0.1"].includes(remoteAddress)) return false;
  if (site && site !== "same-origin") return false;
  const scheme = encrypted ? "https" : "http";
  const port = localPort === (encrypted ? 443 : 80) ? "" : ":" + localPort;
  return ["localhost", "127.0.0.1", "[::1]"].some(
    (name) => host === name + port && origin === scheme + "://" + host,
  );
}

function valid(body) {
  const points = body?.points;
  return Array.isArray(points) && Object.keys(body).length === 1 &&
    points.length >= 1 && points.length <= 2048 &&
    points.every((p) => Array.isArray(p) && p.length === 2 &&
      p.every((v) => Number.isInteger(v) && Math.abs(v) <= 1048576));
}

function respond(res, status, reason, match = null, score = 0) {
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
  });
  res.end(JSON.stringify({ match, score, reason }));
}

export function gesturePreview() {
  let directory;
  let compiled;
  let active = 0;
  return {
    name: "reflex-gesture-preview",
    apply: "serve",
    configurePreviewServer(server) {
      server.middlewares.use((req, res, next) => {
        if (req.url !== endpoint) return next();
        respond(res, 503, "打包预览不提供识别，请在本机运行 npm run dev");
      });
    },
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (req.url !== endpoint) return next();
        const send = (...args) => respond(res, ...args);
        if (req.method !== "POST") return send(405, "请使用 POST 提交轨迹");
        if (!sameOrigin(req)) return send(403, "仅允许本机同源试画");
        const type = req.headers["content-type"];
        if (!/^application\/json(?:\s*;\s*charset=utf-8)?$/i.test(type) || req.headers["content-encoding"]) {
          return send(415, "请提交 JSON 格式的轨迹");
        }
        const size = Number(req.headers["content-length"]);
        if (!Number.isInteger(size) || size <= 0) return send(411, "请提供轨迹数据长度");
        if (size > 65536) return send(413, "轨迹数据过大");
        if (active >= 2) return send(429, "试画处理中，请稍后重试");
        active++;
        try {
          const timer = setTimeout(() => req.destroy(), 5000);
          const body = await json(req).catch(() => null).finally(() => clearTimeout(timer));
          if (!valid(body)) return send(400, "请提交 1 到 2048 个整数坐标点");
          directory ??= mkdtemp(path.resolve(scripts, "../node_modules/.reflex-gesture-"));
          compiled ??= directory.then(build);
          const helper = await compiled;
          const input = body.points.map(([x, y]) => x + " " + y).join("\n");
          const result = await run(helper, [], input);
          const [key, raw] = result.split(" ");
          const score = Number(raw);
          if (!Object.hasOwn(reasons, key) || !Number.isInteger(score) || score < 0 || score > 1000) {
            return send(503, unavailable);
          }
          const match = ["copy", "paste", "backspace"].includes(key) ? key : null;
          send(200, reasons[key], match, score);
        } catch {
          send(503, unavailable);
        } finally {
          active--;
        }
      });
    },
    async closeBundle() {
      if (!directory) return;
      await compiled.catch(() => {});
      await directory.then((dir) => rm(dir, { recursive: true, force: true })).catch(() => {});
    },
  };
}
