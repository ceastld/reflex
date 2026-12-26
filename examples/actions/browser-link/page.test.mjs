import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import url from './copy-url.mjs';
import markdown from './copy-markdown.mjs';
import titleUrl from './copy-title-url.mjs';

const profile = { browser_instance_id: 'work', session_id: 's-1' };
const target = { isForeground: true, processName: 'chrome.exe', processId: 12,
  windowRole: 'application', title: '参考资料 - Google Chrome' };
const win = { id: 4, focused: true, type: 'normal', incognito: false };
const page = { id: 5, windowId: 4, active: true, incognito: false, status: 'complete',
  title: '参考资料', url: 'https://example.test/p?q=one&lang=zh#part' };

function fixture({ input = {}, profiles = [profile], windows = [win], tabs = [page],
                   original = target, final = original, currentWindow = windows[0],
                   currentTab = tabs[0], write = () => ({ written: true, sequenceNumber: 1 }) } = {}) {
  const writes = [];
  const reads = [];
  let checks = 0;
  const ctx = {
    input,
    desktop: { target: async () => (++checks === 1 ? original : final) },
    browser: {
      profiles: async () => profiles,
      async call(method, args, options) {
        reads.push(method);
        if (options.profile === 'idle') {
          assert.equal(method, 'windows.getAll');
          assert.equal(options.expectedSessionId, 's-2');
          return [];
        }
        assert.deepEqual(options, { profile: 'work', expectedSessionId: 's-1' });
        switch (method) {
          case 'windows.getAll': assert.deepEqual(args, [{ windowTypes: ['normal'] }]); return windows;
          case 'tabs.query': assert.deepEqual(args, [{ windowId: 4, active: true }]); return tabs;
          case 'tabs.get': assert.deepEqual(args, [5]); return currentTab;
          case 'windows.get': assert.deepEqual(args, [4]); return currentWindow;
          default: assert.fail(method);
        }
      },
    },
    clipboard: { async writeText(text) { writes.push(text); return write(); } },
  };
  return { ctx, writes, reads };
}

test('三个清单入口默认可用，只复验原标签，结果不含网页内容', async () => {
  const read = file => JSON.parse(readFileSync(new URL(file, import.meta.url), 'utf8'));
  const manifest = read('action.json');
  assert.equal(manifest.actions.length, 3);
  for (const [file, format, expected] of [
    ['call.json', 'url', page.url],
    ['copy-markdown-call.json', 'markdown', '[参考资料](' + page.url + ')'],
    ['copy-title-url-call.json', 'title-url', '参考资料\r\n' + page.url],
  ]) {
    const call = read(file);
    const action = manifest.actions.find(a => a.id === call.action_id);
    assert.equal(call.package_id, manifest.id);
    assert.equal(call.action_version, action.version);
    assert.equal(action.runtime, 'node');
    const { default: main } = await import('./' + action.entry);
    const { ctx, writes, reads } = fixture({ input: call.input });
    assert.deepEqual(await main(ctx), { status: 'completed', format });
    assert.deepEqual(reads, ['windows.getAll', 'tabs.query', 'tabs.get', 'windows.get']);
    assert.deepEqual(writes, [expected]);
  }
});

test('保留原地址，规范标题空白，Markdown 转义标题和网址中的语法符号', async () => {
  const tabs = [{ ...page, title: '  章节\r\n[1] *A* \\ <B> 🧪  ', url: 'https://example.test/a(b)?x=1&amp;y=2' }];
  const lines = fixture({ tabs });
  await titleUrl(lines.ctx);
  assert.deepEqual(lines.writes, ['章节 [1] *A* \\ <B> 🧪\r\n' + tabs[0].url]);
  const link = fixture({ tabs });
  await markdown(link.ctx);
  assert.deepEqual(link.writes, ['[章节 \\[1\\] \\*A\\* \\\\ \\<B\\> 🧪](https://example.test/a\\(b\\)?x=1&amp;amp;y=2)']);
});

test('可以限制配置，其他连接仅查询普通窗口，不读取后台标签', async () => {
  const profiles = [{ browser_instance_id: 'idle', session_id: 's-2' }, profile];
  for (const input of [{}, { profile: 'work' }]) {
    const { ctx, writes, reads } = fixture({ input, profiles });
    await url(ctx);
    assert.deepEqual(writes, [page.url]);
    assert.equal(reads.filter(m => m === 'windows.getAll').length, input.profile ? 1 : 2);
  }
});

async function refused(config, code, run = url) {
  const { ctx, writes, reads } = fixture(config);
  await assert.rejects(run(ctx), { code, effectState: 'not_started' });
  assert.deepEqual(writes, []);
  return reads;
}

test('非原前台 Chrome、窗口不确定、无痕或会话缺失时不查询网页', async () => {
  for (const [config, code] of [
    [{ input: { url: page.url } }, 'invalid_input'],
    [{ input: { profile: 'missing' } }, 'profile_unavailable'],
    [{ profiles: [profile, profile] }, 'invalid_response'],
    [{ profiles: [{ ...profile, session_id: '' }] }, 'invalid_response'],
    [{ original: { ...target, isForeground: false } }, 'target_changed'],
    [{ original: { ...target, processName: 'other.exe' } }, 'target_changed'],
    [{ windows: [{ ...win, focused: false }] }, 'no_focused_window'],
    [{ windows: [win, { ...win, id: 2 }] }, 'ambiguous_window'],
    [{ windows: [{ ...win, incognito: true }] }, 'target_changed'],
    [{ windows: [{ ...win, type: 'popup' }] }, 'target_changed'],
  ]) assert.ok(!(await refused(config, code)).includes('tabs.query'));
});

test('切换目标、导航中或活动标签歧义都不写入', async () => {
  await refused({ tabs: [page, page] }, 'ambiguous_tab');
  for (const change of [{ id: 6 }, { windowId: 6 }, { active: false }, { incognito: true },
    { pendingUrl: page.url + '2' }, { status: 'loading' }, { url: page.url + '3' }, { title: '新标题' }]) {
    await refused({ currentTab: { ...page, ...change } }, 'target_changed');
  }
  await refused({ currentWindow: { ...win, focused: false } }, 'target_changed');
  await refused({ final: { ...target, isForeground: false } }, 'target_changed');
  await refused({ final: { ...target, processId: 13 } }, 'target_changed');
});

test('拒绝内部页、凭据、无效网址及过长结果，标题缺失时只能复制网址', async () => {
  for (const address of ['chrome://settings/', 'file:///a', 'javascript:alert(1)', 'https://a:b@example.test/',
    'https:///missing', 'https://example.test/a\nb', 'https://example.test\\a',
    'https://example.test:bad/', 'https://example.test:65536/']) {
    await refused({ tabs: [{ ...page, url: address }] }, 'unsupported_url');
  }
  await refused({ tabs: [{ ...page, url: undefined }] }, 'permission_required');
  await refused({ tabs: [{ ...page, url: page.url + 'x'.repeat(65536) }] }, 'invalid_text');
  const tabs = [{ ...page, title: '' }];
  for (const run of [markdown, titleUrl]) await refused({ tabs }, 'missing_title', run);
  const { ctx, writes } = fixture({ tabs });
  await url(ctx);
  assert.deepEqual(writes, [page.url]);
});

test('本机测试页保留 IPv6、端口、查询和锚点', async () => {
  const address = 'http://[::1]:8080/docs?q=1#here';
  const { ctx, writes } = fixture({ tabs: [{ ...page, url: address }] });
  await url(ctx);
  assert.deepEqual(writes, [address]);
});

test('异步读取失败时停止，拒绝将原始异常中的标题、网址和附加字段传到动作错误', async () => {
  for (const method of ['target', 'profiles', 'windows.getAll', 'tabs.query', 'tabs.get', 'windows.get']) {
    const { ctx, writes } = fixture();
    const call = ctx.browser.call;
    if (method === 'target') ctx.desktop.target = rejectSensitive;
    else if (method === 'profiles') ctx.browser.profiles = rejectSensitive;
    else ctx.browser.call = async (current, ...args) =>
      current === method ? rejectSensitive() : call(current, ...args);
    const code = method === 'target' ? 'target_unavailable' : 'browser_unavailable';
    await assert.rejects(markdown(ctx), sanitized(code, 'not_started'));
    assert.deepEqual(writes, []);
  }
});

async function rejectSensitive() {
  await Promise.resolve();
  throw Object.assign(new Error(page.title + page.url), {
    code: page.url, method: page.title, effectState: page.title, requiredPermissions: [page.url],
  });
}

function sanitized(code, effectState) {
  return error => {
    assert.equal(error.code, code);
    assert.equal(error.effectState, effectState);
    assert.deepEqual(Object.keys(error).sort(), ['code', 'effectState']);
    assert.equal(error.cause, undefined);
    for (const value of [page.title, page.url]) {
      assert.ok(!error.message.includes(value) && !error.stack.includes(value));
    }
    return true;
  };
}

test('取消后不发起剪贴板写入，复核窗口身份后仍检查取消状态', async () => {
  const { ctx, writes } = fixture();
  const controller = new AbortController();
  ctx.signal = controller.signal;
  const target = ctx.desktop.target;
  let count = 0;
  ctx.desktop.target = async () => {
    if (++count === 2) controller.abort();
    return target();
  };
  await assert.rejects(url(ctx), { code: 'cancelled', effectState: 'not_started' });
  assert.deepEqual(writes, []);
});

test('剪贴板写入回执不明或异步失败时保留未知状态，不重试，不泄露原文', async () => {
  for (const write of [async () => undefined, async () => ({ written: false }), rejectSensitive]) {
    const { ctx, writes } = fixture({ write });
    await assert.rejects(titleUrl(ctx), sanitized('write_unconfirmed', 'unknown'));
    assert.deepEqual(writes, [page.title + '\r\n' + page.url]);
  }
});
