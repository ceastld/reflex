import assert from 'node:assert/strict';
import test from 'node:test';
import {
  createElement as h, Fragment, jsx, jsxs, render, close, useState,
  Stack, Row, Card, CardHeader, CardBody, H1, H2, H3, Text, Code, Pill, Divider, Link, Checkbox, Button,
} from './ui.mjs';

function host(...events) {
  const frames = [], opened = [];
  return {
    frames, opened,
    async open(href) { opened.push(href); },
    ui: {async renderFrame(frame) {
      frames.push(structuredClone(frame));
      if (frame.close) return {status: 'closed'};
      const next = events.shift();
      if (typeof next === 'number') return {status: 'event', id: next};
      return next ? next(frame.root) : {status: 'cancelled'};
    }},
  };
}
const literal = text => ({kind: 'Literal', text});
const button = (label, onClick) => h(Button, {onClick}, label);

test('自动 JSX 运行时与普通组件混用，合并文本并在异步事件完成后更新', async () => {
  const ctx = host(1, 2);
  function App() {
    const [checked, setChecked] = useState(false);
    return jsxs(Stack, {gap: 12, children: [
      jsxs(H1, {children: ['已选 ', Number(checked), ' 项']}),
      jsx(Checkbox, {checked, label: '托管程序集', onChange: async next => {
        await Promise.resolve();
        setChecked(next);
      }}),
      checked && h(Text, {tone: 'muted'}, '查看详情'),
      button('完成', () => close({checked})),
    ]});
  }
  assert.deepEqual(await render(ctx, jsx(App, {}), {title: '检查'}), {checked: true});
  assert.deepEqual(ctx.frames[0], {title: '检查', root: {kind: 'Stack', gap: 12, children: [
    {kind: 'H1', children: [literal('已选 0 项')]},
    {kind: 'Checkbox', id: 1, checked: false, children: [literal('托管程序集')]},
    {kind: 'Button', id: 2, children: [literal('完成')]},
  ]}});
  const second = ctx.frames[1].root.children;
  assert.equal(second[0].children[0].text, '已选 1 项');
  assert.equal(second[1].checked, true);
  assert.deepEqual(second[2], {kind: 'Text', tone: 'muted', children: [literal('查看详情')]});
  assert.deepEqual(ctx.frames[2], {close: true});
});

test('列表重排保留各行状态，移除再插入时重新初始化，函数式更新按顺序生效', async () => {
  let created = 0;
  function Counter({name}) {
    const [count, setCount] = useState(() => { created++; return 0; });
    return button(name + count, () => { setCount(n => n + 1); setCount(n => n + 1); });
  }
  function List() {
    const [names, setNames] = useState(['甲', '乙']);
    return h(Fragment, null, [
      button('反转', () => setNames([...names].reverse())),
      button('切换', () => setNames(names.length === 2 ? ['乙'] : ['乙', '甲'])),
      names.map(name => jsx(Counter, {name}, name)),
    ]);
  }
  const ctx = host(3, 1, 2, 2);
  assert.equal(await render(ctx, h(List)), null);
  assert.deepEqual(ctx.frames.map(f => f.root.children.slice(2).map(row => row.children[0].text)),
    [['甲0', '乙0'], ['甲2', '乙0'], ['乙0', '甲2'], ['乙0'], ['乙0', '甲0']]);
  assert.deepEqual(ctx.frames.map(f => f.root.children.slice(2).map(row => row.id)),
    [[3, 4], [3, 4], [4, 3], [4], [4, 5]]);
  assert.equal(created, 3);
});

test('卡片与文本组件展开，链接仅在点击时打开，禁用项无事件编号', async () => {
  const href = 'https://example.org/docs';
  const ctx = host(1, 2);
  const tree = h(Card, null,
    h(CardHeader, null, h(Row, null, h(H2, null, '工具'), h(Pill, {tone: 'success'}, '开源'))),
    h(Divider), h(CardBody, null, h(H3, null, '用法'), h(Code, null, '--help'),
      h(Button, {disabled: true}, '不可用'), h(Link, {href}), h(Checkbox, null, '加入列表')));
  assert.equal(await render(ctx, tree), null);
  const body = index => ctx.frames[index].root.children.at(-1).children;
  assert.equal(body(0)[2].id, undefined);
  assert.equal(body(0)[3].id, 1);
  assert.equal(body(0)[4].checked, false);
  assert.equal(body(2)[4].checked, true);
  assert.deepEqual(ctx.opened, [href]);
  for (const target of ['file:///C:/x', 'javascript:alert(1)', 'https://', 'http://x\\y',
    'https://name@example.org', 'https://user:pw@example.org', href + 'x'.repeat(2048)]) {
    await assert.rejects(render(ctx, h(Link, {href: target})), {code: 'invalid_input'});
  }
  assert.equal(ctx.frames.length, 3);
});

test('多个并发界面的 useState 各自独立，初次传输被拒绝不会关闭别的窗口', async () => {
  function Item() {
    const [checked, update] = useState(false);
    return h(Checkbox, {checked, onCheckedChange: update}, '测试');
  }
  const a = host(1), b = host(1, 1);
  const app = h(Item);
  await Promise.all([render(a, app), render(b, app)]);
  assert.deepEqual(a.frames.map(f => f.root.checked), [false, true]);
  assert.deepEqual(b.frames.map(f => f.root.checked), [false, true, false]);
  const busy = host(() => { throw new Error('忙碌'); });
  await assert.rejects(render(busy, app), /忙碌/);
  assert.equal(busy.frames.length, 1);
});

test('同一动作的窗口不能在回调中重入，关闭后可重新打开', async () => {
  const ctx = host(1);
  const result = await render(ctx, button('提交', async () => {
    await assert.rejects(render(ctx, h(H1)), {code: 'ui_busy'});
    return close(0);
  }));
  assert.equal(result, 0);
  assert.equal(ctx.frames.length, 2);
  assert.equal(await render(ctx, h(Text, null, '下一次')), null);
});

test('等待回调期间关窗时丢弃迟到的确认值', async () => {
  const ctx = host(1);
  const send = ctx.ui.renderFrame;
  ctx.ui.renderFrame = frame => frame.close ? {status: 'cancelled'} : send(frame);
  assert.equal(await render(ctx, button('确认', async () => close('提交'))), null);
});

test('忽略无效事件并清理，清理错误不覆盖回调异常', async () => {
  const wrong = host(2);
  await assert.rejects(render(wrong, button('提交', assert.fail)), {code: 'invalid_response'});
  assert.deepEqual(wrong.frames.at(-1), {close: true});
  const ctx = host(1);
  const send = ctx.ui.renderFrame;
  ctx.ui.renderFrame = frame => {
    if (frame.close) throw new Error('关闭失败');
    return send(frame);
  };
  await assert.rejects(render(ctx, button('异常', async () => { throw new Error('回调异常'); })), /回调异常/);
  await assert.rejects(render(host(1, () => {throw new Error('更新失败');}), h(Checkbox)), /更新失败/);
});

test('拒绝错误的 hook 顺序、渲染期更新、重复 key 和递归组件', async () => {
  assert.throws(() => useState(1), /函数组件/);
  function Conditional() {
    const [shown, show] = useState(false);
    if (shown) useState(0);
    return button('改变', () => show(true));
  }
  const ctx = host(1);
  await assert.rejects(render(ctx, h(Conditional)), /相同顺序/);
  assert.deepEqual(ctx.frames.at(-1), {close: true});
  function Update() { useState(1)[1](2); }
  function Loop() { return h(Loop); }
  await assert.rejects(render(host(), h(Update)), /事件回调/);
  await assert.rejects(render(host(), [h(H1, {key: 1}), h(Text, {key: '1'})]), /key/);
  await assert.rejects(render(host(), h(Loop)), /递归/);
  await assert.rejects(render(host(), h(async () => {throw new Error('异步');})), /同步返回/);
  await assert.rejects(render(host(), h('div')), /只支持/);
});

test('不接受无效属性和含糊的事件处理器', async () => {
  const ctx = host();
  for (const node of [
    h(Stack, {gap: 49}), h(Card, {tone: 'success'}), h(Divider, null, '文字'),
    h(Text, {onClick: assert.fail}), h(Button, {onClick: 'x'}), h(Button),
    h(Checkbox, {label: '甲'}, '乙'), h(Checkbox, {checked: 1}),
    h(Checkbox, {onChange: assert.fail, onCheckedChange: assert.fail}),
  ]) {
    await assert.rejects(render(ctx, node), {code: 'invalid_input'});
  }
  assert.equal(ctx.frames.length, 0);
});
