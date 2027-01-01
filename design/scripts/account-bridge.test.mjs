import assert from "node:assert/strict";
import { createServer, request } from "node:http";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { createServer as createViteServer } from "vite";
import { accountBridge } from "./account-bridge.mjs";

const accountKey = "a".repeat(64);
const id = "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb";
const profile = { state: "enabled", accountKey, name: "测试账号", service: "Alinko" };
const snapshot = { ...profile, revision: "12", theme: null, excluded: [], triggers: [] };
const save = { op: "save", accountKey, revision: "11", theme: "system", enabled: { [id]: false }, excluded: ["editor"] };
const wheel = { accountKey, revision: "b".repeat(64), file: { version: 8, wheels: [] } };

// 插件始终使用替身，连能力检查和打开设置都不会启动进程。
async function setup(t, { hook = "configureServer", reply, help = "用法\n --web-account 账号\n", timeout } = {}) {
  const calls = [];
  const invoke = async (flag, input, signal) => {
    calls.push([flag, input]);
    if (flag === "--help") return help;
    if (flag === "--account-settings") return '{"ok":true}';
    assert.equal(flag, "--web-account");
    return reply ? reply(input, signal) : JSON.stringify(profile);
  };
  const server = createServer();
  accountBridge({ invoke, timeout })[hook]({
    middlewares: { use(handler) { server.on("request", (req, res) => handler(req, res, () => {
      res.writeHead(404);
      res.end();
    })); } },
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());
  const origin = "http://127.0.0.1:" + server.address().port;
  const url = origin + "/__reflex/account";
  const post = (body, headers = {}) => fetch(url, {
    method: "POST", headers: { origin, "content-type": "application/json", ...headers },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
  return { post, calls, origin, url };
}

test("账号桥只用固定参数，设备标识、修订、修改和轮盘大整数均走原文", async t => {
  const slots = [
    { label: "复制", action: { kind: "send_shortcut", keys: [162, 67] } },
    { label: "本机操作", action: { kind: "desktop_reference", category: "command", index: "18446744073709551615" } },
  ];
  const app = { process: "chrome.exe", slots: [{ label: "文件", action: {
    kind: "plugin", pluginId: "eaclip", actionId: "file-menu", actionVersion: 1, parameters: {},
  } }] };
  const file = JSON.stringify({ ...wheel, file: { version: 8, wheels: [{ id: "abc", name: "常用", slots, app_overrides: [app] }] } })
    .replace('"18446744073709551615"', "18446744073709551615");
  for (const hook of ["configureServer", "configurePreviewServer"]) {
    const { post, calls } = await setup(t, { hook, reply: input => {
      const { op } = JSON.parse(input);
      if (op === "status") return JSON.stringify(profile);
      return op === "saveWheels" || op === "wheels" ? file : JSON.stringify(snapshot);
    } });
    for (const [body, expected] of [
      [{ op: "status" }, JSON.stringify(profile)], [{ op: "read", accountKey }, JSON.stringify(snapshot)],
      [save, JSON.stringify(snapshot)], [{ ...save, theme: null, enabled: {} }, JSON.stringify(snapshot)],
      [{ op: "wheels", accountKey }, file], [file.replace("{", '{"op":"saveWheels",'), file],
    ]) {
      const response = await post(body);
      assert.equal(response.status, 200);
      assert.equal(response.headers.get("cache-control"), "no-store");
      assert.equal(await response.text(), expected);
      assert.deepEqual(calls.slice(-2), [["--help", undefined], ["--web-account",
        typeof body === "string" ? body : JSON.stringify(body)]]);
    }
  }
});

test("请求必须来自本机实际端口且满足同源、POST、JSON 和长度要求", async t => {
  const { post, calls, url, origin } = await setup(t);
  const status = { op: "status" };
  assert.equal((await fetch(url)).status, 405);
  assert.equal((await fetch(url + "?path=x", { method: "POST" })).status, 404);
  for (const headers of [{ origin: "null" }, { origin: origin + "1" }, { origin: "https://example.org" },
    { "sec-fetch-site": "cross-site" }, { "sec-fetch-dest": "iframe" }]) {
    const res = await post(status, headers);
    assert.equal(res.status, 403);
    assert.equal(res.headers.get("cache-control"), "no-store");
  }
  const forged = await new Promise((resolve, reject) => {
    const req = request(url, { method: "POST", headers: {
      host: "127.0.0.1:1", origin: "http://127.0.0.1:1", "content-type": "application/json",
    } }, res => { res.resume(); resolve(res.statusCode); });
    req.on("error", reject);
    req.end(JSON.stringify(status));
  });
  assert.equal(forged, 403);
  assert.equal((await post(status, { "content-type": "text/plain" })).status, 415);
  assert.equal((await post(status, { "content-encoding": "gzip" })).status, 415);
  assert.equal((await post("")).status, 411);
  assert.equal((await post(" ".repeat(4 * 1024 * 1024 + 1))).status, 413);
  assert.deepEqual(calls, []);
});

test("拒绝路径、参数注入、跨操作字段和错误版本，校验失败不启动程序", async t => {
  const { post, calls } = await setup(t);
  for (const body of [
    "{", null, [], { op: "exec" }, { op: "status", path: "file" }, { op: "settings", args: ["--test-workspace"] },
    { op: "status", accountKey }, { op: "read" }, { op: "wheels", accountKey: accountKey.toUpperCase() },
    { op: "read", accountKey, command: "x" }, { op: "read", accountKey, revision: "0" },
    { ...save, revision: 1 }, { ...save, revision: "18446744073709551616" }, { ...save, enabled: { [id]: 1 } },
    { ...save, enabled: { invalid: true } }, { ...save, theme: undefined }, { ...save, theme: "bad" },
    { ...save, excluded: ["C:\\app.exe"] }, { ...save, file: wheel.file }, { ...save, op: "saveWheels" },
    { ...wheel, op: "saveWheels", path: "x" }, { ...wheel, op: "saveWheels", revision: "1" },
    { ...wheel, op: "saveWheels", file: { ...wheel.file, command: "x" } },
    { ...wheel, op: "saveWheels", file: { version: 8, wheels: [
      { slots: [{ action: { kind: "command", program: "x" } }] },
    ] } },
  ]) assert.equal((await post(body)).status, 400, JSON.stringify(body));
  assert.deepEqual(calls, []);
});

test("先查客户端能力，设置入口限频且无附加参数", async t => {
  const old = await setup(t, { help: "--web-account-old" });
  assert.equal((await old.post({ op: "settings" })).status, 503);
  assert.equal((await old.post({ op: "status" })).status, 503);
  assert.deepEqual(old.calls, [["--help", undefined], ["--help", undefined]]);
  const { post, calls } = await setup(t);
  assert.equal((await post({ op: "settings" })).status, 200);
  assert.equal((await post({ op: "settings" })).status, 429);
  assert.deepEqual(calls, [["--help", undefined], ["--account-settings", undefined]]);
});

test("保留中文业务错误，过滤系统诊断、令牌和其他账号的响应", async t => {
  const conflict = "云端已有更新，请刷新后再保存。";
  const queue = [{ error: conflict }, { error: "不能打开 C:\\secret" }, { error: "访问失败\nsecret" },
    { error: "登录错误 Bearer secret" }, { ...profile, token: "secret" }, { ...snapshot, accountKey: "f".repeat(64), name: "secret" }];
  const { post } = await setup(t, { reply: () => {
    if (queue.length) return JSON.stringify(queue.shift());
    throw new Error("C:\\secret");
  } });
  const read = { op: "read", accountKey };
  assert.deepEqual(await (await post(read)).json(), { error: conflict });
  for (let i = 0; i < 6; i++) {
    const response = await post(read);
    assert.ok(!response.ok);
    const result = await response.json();
    assert.match(result.error, /\p{Script=Han}/u);
    assert.doesNotMatch(JSON.stringify(result), /secret/);
  }
});

test("超出并发上限直接拒绝，完成后释放名额", { timeout: 10000 }, async t => {
  let started, finish;
  const active = new Promise(resolve => { started = resolve; });
  const wait = new Promise(resolve => { finish = resolve; });
  let count = 0;
  const { post } = await setup(t, { reply: async () => {
    if (++count === 2) started();
    await wait;
    return JSON.stringify(profile);
  } });
  t.after(finish);
  const status = { op: "status" };
  const requests = [post(status), post(status)];
  await active;
  assert.equal((await post(status)).status, 429);
  finish();
  for (const response of await Promise.all(requests)) assert.equal(response.status, 200);
  assert.equal((await post(status)).status, 200);
});

test("客户端超时会收到中止信号", async t => {
  let cancelled = false;
  const { post } = await setup(t, { timeout: 50, reply: (_, signal) =>
    new Promise(resolve => signal.addEventListener("abort", () => {
      cancelled = true;
      resolve("{}");
    }, { once: true })) });
  assert.equal((await post({ op: "status" })).status, 504);
  assert.equal(cancelled, true);
});

test("本机触发器只接受已有编号和开关，公开行与手势坐标严格受限", async t => {
  const max = "18446744073709551615";
  const revision = "b".repeat(64);
  const read = { op: "bindings", accountKey };
  const write = { op: "saveBindings", accountKey, revision, enabled: { [max]: false } };
  const row = {
    id: max, enabled: false, editable: true, portableGesture: true, name: "发送快捷键 · Ctrl+C", icon: "icons/keyboard.svg",
    tint: "ACCENT", caps: [{ label: "鼠标右键", mouse: true, prefix: false, arrow: null, title: null }],
    detail: "chrome", detail_color: "TEXT", text: "ctrl+c chrome", chord: [], prefix: "",
    facets: { input: "手势", action: "发送快捷键", scope: "应用", status: "已停用" },
    key_terminal: false, key_slots: [], held_slots: [], mouse_terminal: [], mouse_prefix: [],
    gesture: Array.from({ length: 32 }, (_, i) => [i * 60 - 1000, 25]),
  };
  let view = { accountKey, revision, rows: [row] };
  const { post, calls } = await setup(t, { reply: () => JSON.stringify(view) });
  for (const bad of [
    { ...read, revision }, { ...write, command: "abc" }, { ...write, revision: "1" },
    ...[{}, { [id]: true }, { "01": true }, { "18446744073709551616": true }, { [max]: 0 },
      { "-2": false }, { "1": { action: "command" } }].map(enabled => ({ ...write, enabled })),
  ]) assert.equal((await post(bad)).status, 400);
  assert.deepEqual(calls, []);
  for (const body of [read, write]) {
    const result = await post(body);
    assert.equal(result.status, 200);
    assert.deepEqual(await result.json(), view);
    assert.deepEqual(calls.at(-1), ["--web-account", JSON.stringify(body)]);
  }
  for (const bad of [
    { portableGesture: 1 }, { editable: false }, { gesture: null }, { id: 1 }, { action: { kind: "command" } }, { editable: 1 }, { caps: [{ ...row.caps[0], path: "secret" }] },
    { gesture: [[0, 1]] }, { gesture: row.gesture.map(() => [0, 1001]) }, { facets: { raw: "secret" } },
  ]) {
    view = { accountKey, revision, rows: [{ ...row, ...bad }] };
    const result = await post(read);
    assert.equal(result.status, 502);
    assert.doesNotMatch(await result.text(), /secret/);
  }
});

test("本机黑名单允许中文、完整名单和明确清空，保留已有长名称及原始输入", async t => {
  const revision = "b".repeat(64);
  const read = { op: "exclusions", accountKey };
  const write = { op: "saveExclusions", accountKey, revision };
  const long = "编".repeat(85) + "a";
  const full = ["中文 编辑器.EXE", long + ".exe", ...Array.from({ length: 62 }, (_, i) => "app" + i)];
  let view;
  const { post, calls } = await setup(t, { reply: () => JSON.stringify(view) });
  for (const [body, excluded] of [
    [read, ["记事本", "x".repeat(260)]],
    [{ ...write, excluded: full }, ["中文 编辑器", long, ...full.slice(2)]],
    [{ ...write, excluded: [] }, []],
  ]) {
    view = { accountKey, revision, excluded };
    const response = await post(body);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.deepEqual(await response.json(), view);
    assert.deepEqual(calls.slice(-2), [["--help", undefined], ["--web-account", JSON.stringify(body)]]);
  }
  assert.equal((await post({ ...save, excluded: ["x".repeat(257)] })).status, 400);
});

test("本机黑名单拒绝未指定名单、非法进程、重复名称、额外字段和错账号响应", async t => {
  const read = { op: "exclusions", accountKey };
  const revision = "b".repeat(64);
  const original = { accountKey, revision, excluded: ["editor"] };
  const write = { ...original, op: "saveExclusions" };
  let view;
  const { post, calls } = await setup(t, { reply: () => JSON.stringify(view) });
  for (const body of [
    { ...read, accountKey: "bad" }, { ...read, revision }, { ...read, excluded: [] },
    { ...write, revision: 1 }, { ...write, revision: "12" }, { ...write, revision: revision.toUpperCase() },
    { ...write, enabled: {} }, { ...write, theme: "dark" }, { ...write, path: "other.json" },
    ...[undefined, null, {}, "editor", [123], [null], [""], [".exe"], ["."], ["...EXE"],
      ["Chrome.exe", "CHROME"], ["编辑器.exe", "编辑器"], [" x"], ["x\u3000"], ["A\u0000B"],
      ["\ud800"], ["\u007f"], ["a;b"], ["C:\\app.exe"], ["folder/x.exe"], ["编".repeat(87)],
      Array.from({ length: 65 }, (_, i) => "game" + i),
    ].map(excluded => ({ ...write, excluded })),
  ]) assert.equal((await post(body)).status, 400, JSON.stringify(body));
  assert.deepEqual(calls, []);
  for (const invalid of [
    { accountKey: "f".repeat(64) }, { token: "secret" }, { revision: [revision] }, { revision: "12" },
    { excluded: ["C:\\secret"] }, { excluded: [{ raw: "secret" }] }, { excluded: null }, { excluded: undefined },
  ]) {
    view = { ...original, ...invalid };
    for (const body of [read, write]) {
      const response = await post(body);
      assert.equal(response.status, 502);
      assert.doesNotMatch(await response.text(), /secret/);
    }
  }
});

test("本机黑名单遇旧版提示升级，保留新版的版本冲突提示", async t => {
  const read = { op: "exclusions", accountKey };
  const write = { op: "saveExclusions", accountKey, revision: "b".repeat(64), excluded: [] };
  let error = "账号请求格式无效，请刷新后重试。";
  const { post } = await setup(t, { reply: () => JSON.stringify({ error }) });
  for (const body of [read, write]) {
    const response = await post(body);
    assert.equal(response.status, 503);
    assert.match((await response.json()).error, /更新本机 Reflex.*黑名单/);
  }
  error = "本机配置已变化，请重新载入后再编辑。";
  assert.deepEqual(await (await post(write)).json(), { error });
});

test("账号页只展示桌面手势开关，网页不能自行开启上传", async t => {
  const replies = [{ ...profile, gestureSync: true }, { ...snapshot, gestureSync: false }, { ...profile, gestureSync: "yes" }];
  const { post, calls } = await setup(t, { reply: () => JSON.stringify(replies.shift()) });
  for (const op of ["status", "read", "save", "saveBindings"]) {
    assert.equal((await post({ ...save, op, gestureSync: true })).status, 400);
  }
  assert.deepEqual(calls, []);
  assert.equal((await (await post({ op: "status" })).json()).gestureSync, true);
  assert.equal((await (await post({ op: "read", accountKey })).json()).gestureSync, false);
  assert.equal((await post({ op: "status" })).status, 502);
});

test("只读对账按当前账号返回三项状态，拒绝改动参数与未公开的字段", async t => {
  const body = { op: "progress", accountKey };
  let view = { accountKey, basic: "synced", gestures: "off", wheels: "unsupported" };
  const { post, calls } = await setup(t, { reply: () => JSON.stringify(view) });
  for (const bad of [
    { op: "progress" }, { ...body, accountKey: "x" }, { ...body, revision: "12" },
    { ...body, enabled: {} }, { ...body, wheelSync: true }, { ...body, gestures: "off" },
  ]) assert.equal((await post(bad)).status, 400);
  assert.deepEqual(calls, []);
  for (const result of [
    view, { accountKey, basic: "upload", gestures: "merge", wheels: "download" },
    { accountKey, basic: "conflict", gestures: "pending", wheels: "error" },
    { accountKey, basic: "synced", gestures: "pending", wheels: "review" },
  ]) {
    view = result;
    const response = await post(body);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.deepEqual(await response.json(), result);
    assert.deepEqual(calls.slice(-2), [["--help", undefined], ["--web-account", JSON.stringify(body)]]);
  }
  const valid = view;
  for (const invalid of [
    { accountKey: "b".repeat(64) }, { token: "secret" }, { basic: "secret" },
    { gestures: ["synced"] }, { wheels: true }, { basic: undefined }, { gestures: null },
  ]) {
    view = { ...valid, ...invalid };
    const response = await post(body);
    assert.equal(response.status, 502);
    assert.doesNotMatch(await response.text(), /secret/);
  }
});

test("旧版支持读取账号但无法对账时提示升级，不影响读取配置", async t => {
  const { post } = await setup(t, { reply: input => JSON.stringify(
    JSON.parse(input).op === "progress" ? { error: "账号请求格式无效，请刷新后重试。" } : snapshot,
  ) });
  const response = await post({ op: "progress", accountKey });
  assert.equal(response.status, 503);
  assert.match((await response.json()).error, /更新本机 Reflex/);
  assert.deepEqual(await (await post({ op: "read", accountKey })).json(), snapshot);
});

test("网页核对与本机编辑按顺序发送，丢弃过期账号请求且失败不阻塞后续操作", async t => {
  const vite = await createViteServer({
    root: fileURLToPath(new URL("..", import.meta.url)), configFile: false, envFile: false,
    server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true, include: [] }, appType: "custom",
  });
  t.after(() => vite.close());
  const { accountRequest, syncProgress } = await vite.ssrLoadModule("/src/account.ts");
  const { addNames } = await vite.ssrLoadModule("/src/exclusionNames.ts");
  const saved = ["editor"];
  assert.deepEqual(addNames(saved, "Chrome.exe; 记事本.EXE"), ["chrome", "editor", "记事本"]);
  for (const bad of ["x.exe.exe", "x .exe", "x;X.EXE", "EDITOR.exe", "x;" + "测".repeat(86)]) {
    assert.throws(() => addNames(saved, bad));
  }
  assert.deepEqual(saved, ["editor"]);
  const states = { basic: "synced", gestures: "review", wheels: "merge" };
  assert.deepEqual(syncProgress({ ...states, accountKey }, accountKey), states);
  assert.throws(() => syncProgress({ ...states, accountKey }, "b".repeat(64)));
  assert.throws(() => syncProgress({ ...states, accountKey, wheels: "toString" }, accountKey));

  const calls = [];
  let release;
  const waiting = new Promise(resolve => { release = resolve; });
  globalThis.window = { self: null, top: null };
  t.after(() => { delete globalThis.window; });
  t.mock.method(globalThis, "fetch", async (_url, init) => {
    const { op } = JSON.parse(init.body);
    calls.push(op);
    if (op === "progress") await waiting;
    return Response.json({ op });
  });
  let active = true;
  const checking = accountRequest({ op: "progress", accountKey });
  const edit = accountRequest(save, () => active);
  const reading = accountRequest({ op: "wheels", accountKey });
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls, ["progress"]);
  active = false;
  release();
  await checking;
  await assert.rejects(edit, /离开/);
  await reading;
  assert.deepEqual(calls, ["progress", "wheels"]);
});

test("不允许网页开启轮盘同步或伪造逐槽同步范围，拒绝数量错位和场景标记", async t => {
  const slot = { label: "复制", action: {kind:"send_shortcut",keys:[162,67]} };
  const file = {version:8,wheels:[{id:"main",name:"主轮盘",slots:[slot],
    app_overrides:[{process:"chrome.exe",slots:[slot,{...slot,scene:"web"}]}]}]};
  const flags = [true,true,false];
  const replies = [
    {...profile,wheelSync:true},{...profile,wheelSync:"enabled"},
    ...[flags,[true,true],[true,true,true],[true,0,false]].map(portable=>({...wheel,file,portable})),
  ];
  const {post,calls} = await setup(t,{reply:()=>JSON.stringify(replies.shift())});
  assert.equal((await post({op:"status",wheelSync:true})).status,400);
  assert.equal((await post({...wheel,op:"saveWheels",file,portable:flags})).status,400);
  assert.deepEqual(calls,[]);
  assert.equal((await (await post({op:"status"})).json()).wheelSync,true);
  assert.equal((await post({op:"status"})).status,502);
  const get = ()=>post({op:"wheels",accountKey});
  assert.deepEqual((await (await get()).json()).portable,flags);
  for(let i=0;i<3;i++) assert.equal((await get()).status,502);
});
