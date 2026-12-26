import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import test from 'node:test';

// 只挂载仓库里的原生组件模块。桌面、窗口事件和打开请求全部使用合成数据。
const ui = new URL('../../../crates/omnitrigger-actions/runtime/ui.mjs', import.meta.url);
const hook = registerHooks({
  resolve(specifier, context, next) {
    return specifier === 'reflex/ui' ? { url: ui.href, shortCircuit: true } : next(specifier, context);
  },
});
const read = name => JSON.parse(readFileSync(new URL(name, import.meta.url), 'utf8'));
const manifest = read('action.json');
const call = read('call.json');
const [action] = manifest.actions;
const { default: main } = await import('./' + action.entry);
hook.deregister();

const one = 'https://a.test/x?q=PRIVATE#section';
const two = 'https://www.b.test/';
const three = 'http://c.test/p';

function fixture(text, events = []) {
  const opened = [], frames = [];
  const ctx = {
    input: call.input,
    desktop: {
      async readSelectionText(options) {
        assert.deepEqual(options, { maxUtf16Units: 8192, overflow: 'reject' });
        return { text, truncated: false };
      },
    },
    ui: {
      async renderFrame(frame) {
        if (frame.close) return { status: 'closed' };
        frames.push(frame);
        const [event, index] = events.shift() ?? ['dismiss'];
        if (event === 'dismiss') return { status: 'cancelled' };
        const node = frame.root.children.flatMap(n => n.kind === 'Row' ? n.children : [n])
          .filter(n => n.kind === event)[index];
        assert.ok(node.id);
        return { status: 'event', id: node.id };
      },
    },
    async open(url) { opened.push(url); return { submitted: true }; },
  };
  return { ctx, opened, frames, run: () => main(ctx) };
}

test('清单、调用与 Node 入口一致，单个链接去重后直接打开，结果不含选区', async () => {
  assert.equal(manifest.id, call.package_id);
  assert.equal(action.id, call.action_id);
  assert.equal(action.version, call.action_version);
  assert.equal(action.runtime, 'node');
  const f = fixture('参见（' + one + '）。 另见 ' + one + ',');
  assert.deepEqual(await f.run(), { status: 'completed', submitted: 1 });
  assert.deepEqual(f.opened, [one]);
  assert.deepEqual(f.frames, []);
});

test('普通句子里的链接首见顺序去重，取消勾选后仅按原文顺序提交', async () => {
  const f = fixture('地址：' + one + '。见www.b.test，或 (' + three + ') 和 ' + two,
    [['Checkbox', 2], ['Checkbox', 1], ['Checkbox', 0], ['Checkbox', 1], ['Button', 0]]);
  assert.deepEqual(await f.run(), { status: 'completed', submitted: 2 });
  assert.deepEqual(f.opened, [one, three]);
  assert.equal(f.frames[0].root.children.at(-1).children[0].disabled, true);
  assert.ok(!JSON.stringify(f.frames).includes('PRIVATE'));
  assert.equal(f.frames[0].root.children.filter(n => n.kind === 'Checkbox').length, 3);
});

test('保留路径中的成对圆括号，去掉配对引号与句末标点', async () => {
  const address = 'https://example.test/wiki/Item_(A)';
  for (const text of ['See "' + address + '".', '访问<' + address + '>。', '(' + address + ')']) {
    const f = fixture(text);
    await f.run();
    assert.deepEqual(f.opened, [address]);
  }
});

test('取消、关窗及 UI 不可用均不提交', async () => {
  for (const last of [['Button', 1], ['dismiss']]) {
    const f = fixture(one + '\n' + two, [['Checkbox', 0], last]);
    assert.deepEqual(await f.run(), { status: 'cancelled', submitted: 0 });
    assert.deepEqual(f.opened, []);
  }
  const f = fixture(one + '\n' + two);
  f.ctx.ui.renderFrame = async () => { throw Error(one); };
  await assert.rejects(f.run, { code: 'ui_unavailable', effectState: 'not_started' });
  assert.deepEqual(f.opened, []);
});

test('空选区、超限、部分结果及原窗口不可用不触发复制、搜索或打开', async () => {
  for (const [read, code] of [
    [async () => ({ text: ' ', truncated: false }), 'empty_selection'],
    [async () => ({ text: '无网址', truncated: false }), 'no_links'],
    [async () => ({ text: one, truncated: true }), 'invalid_selection'],
    [async () => ({ text: one + 'x'.repeat(8192), truncated: false }), 'invalid_selection'],
    [async () => ({ text: one + ' ' + three + '正文'.repeat(2000), truncated: false }), 'link_too_long'],
    [async () => { throw Object.assign(Error(one), { code: 'selection_too_long' }); }, 'selection_too_long'],
    [async () => { throw Error(one); }, 'selection_unavailable'],
  ]) {
    const f = fixture('');
    f.ctx.desktop.readSelectionText = read;
    await assert.rejects(f.run, error => error.code === code && !error.message.includes('PRIVATE'));
    assert.deepEqual(f.opened, []);
    assert.deepEqual(f.frames, []);
  }
});

test('发现路径、命令、凭据或歧义网址时整批停止，不提前打开第一项', async () => {
  for (const invalid of [
    'C:\\www.bad.test', '//www.bad.test', 'file:///www.bad.test', 'cmd /c start https://bad.test/',
    'javascript:alert("https://bad.test/")', 'ftp://bad.test', 'test@www.bad.test',
    'https://user:pass@bad.test/', "https://u'ser:pass@bad.test/", 'https://@bad.test/',
    'https:///bad.test/', 'http://', 'www.', 'https://bad.test/a)', 'https://bad.test/a"b',
    'https://127.1/', 'https://a.test:99999/', 'https://b.test/x,https://c.test/',
    'https://b.test/%xx', 'https://exam\u200bple.test/', 'https://b.test\\/x',
  ]) {
    const f = fixture(one + '\n' + invalid);
    await assert.rejects(f.run, { code: 'invalid_link', effectState: 'not_started' });
    assert.deepEqual(f.opened, []);
    assert.deepEqual(f.frames, []);
  }
});

test('八个链接可选择，第九个不同链接让整批停止', async () => {
  const eight = Array.from({ length: 8 }, (_, i) => 'https://example.test/' + i);
  const ok = fixture([...eight, eight[2]].join('\n'), [['Checkbox', 7], ['Button', 0]]);
  await ok.run();
  assert.deepEqual(ok.opened, [eight[7]]);
  const many = fixture([...eight, one].join('\n'));
  await assert.rejects(many.run, { code: 'too_many_links' });
  assert.deepEqual(many.frames, []);
  assert.deepEqual(many.opened, []);
});

test('中途打开失败只报告提交数量，丢弃敏感异常，不重试或继续', async () => {
  for (const state of ['unknown', 'not_started']) {
    const f = fixture([two, one, three].join(' '),
      [['Checkbox', 0], ['Checkbox', 1], ['Checkbox', 2], ['Button', 0]]);
    f.ctx.open = async address => {
      f.opened.push(address);
      if (address === one) throw Object.assign(Error(one), { effectState: state, code: one });
      return { submitted: true };
    };
    await assert.rejects(f.run, error => error.code === 'open_failed' && error.message.includes('1 / 3')
      && !error.stack.includes('PRIVATE') && error.effectState === (state === 'unknown' ? 'unknown' : 'partial'));
    assert.deepEqual(f.opened, [two, one]);
  }
});
