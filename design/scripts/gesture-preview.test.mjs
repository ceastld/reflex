import assert from "node:assert/strict";
import { createServer } from "node:http";
import test from "node:test";
import { gesturePreview } from "./gesture-preview.mjs";

async function endpoint(t, hook = "configureServer") {
  const plugin = gesturePreview();
  const server = createServer();
  plugin[hook]({ middlewares: { use: (handler) => server.on("request", handler) } });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(async () => {
    server.close();
    await plugin.closeBundle();
  });
  const origin = "http://127.0.0.1:" + server.address().port;
  return (body, headers) => fetch(origin + "/__reflex/gesture", {
    method: "POST",
    headers: { origin, "content-type": "application/json", ...headers },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
}

test("真实引擎按轨迹识别三个手势，保留纠偏和短笔判定", async (t) => {
  const post = await endpoint(t);
  for (const [points, match, score] of [
    [[[70, 8], [48, 0], [20, 6], [4, 27], [0, 50], [5, 77], [22, 95], [50, 100], [70, 92]], "copy", 1000],
    [[[0, 0], [50, 100], [100, 0]], "paste", 1000],
    [[[0, 0], [56, 60], [80, 21]], "paste", 700],
    [[[200, 100], [0, 100], [0, 0]], "backspace", 1000],
    [[[21, 10], [0, 10], [0, 0]], null, 0],
  ]) {
    const res = await post({ points });
    assert.equal(res.status, 200);
    const result = await res.json();
    assert.equal(result.match, match);
    assert.equal(result.score, score);
    assert.ok(result.reason);
  }
});

test("拒绝非同源、非 JSON、超限数据和额外参数", async (t) => {
  const post = await endpoint(t);
  const points = [[3, 5]];
  assert.equal((await post({ points }, { origin: "http://example.org" })).status, 403);
  assert.equal((await post({ points }, { "content-type": "text/plain" })).status, 415);
  assert.equal((await post(" ".repeat(65537))).status, 413);
  for (const body of ["{", { points, path: "x" }, { points: [] }, { points: [[1.2, 3]] },
    { points: [[0, 1048577]] }, { points: Array(2049).fill([1, 2]) }]) {
    assert.equal((await post(body)).status, 400);
  }
});

test("打包预览只返回不可用提示", async (t) => {
  const post = await endpoint(t, "configurePreviewServer");
  const response = await post({ points: [[0, 0]] });
  assert.equal(response.status, 503);
  assert.match((await response.json()).reason, /npm run dev/);
});
