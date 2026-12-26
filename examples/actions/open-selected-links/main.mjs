import { createElement as h, Stack, Row, H2, Text, Checkbox, Button, useState, render, close } from 'reflex/ui';

const limit = 8192;

function fail(code, message, effectState = 'not_started') {
  throw Object.assign(new Error(message), { code, effectState });
}

function ambiguous() {
  fail('invalid_link', '网址不完整或有歧义，请只选择明确的网页链接，用空格或换行分隔。');
}

function extract(text) {
  if (!text.trim()) fail('empty_selection', '请先选中包含网址的文字。');
  if (/[\p{Cf}\p{Cs}\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f\\]/u.test(text) ||
      /(?:^|\s)(?:(?:cmd|pwsh|powershell|explorer|start|curl|wget)(?:\.exe)?\s|[a-z]:\/|\.{1,2}\/)/i.test(text) ||
      /(?:^|[\s"'(])(?!(?:https?):\/\/)(?:[a-z][\w+.-]*:\/\/|file:|javascript:|data:|mailto:)/i.test(text)) ambiguous();

  const links = new Map();
  for (const token of text.split(/[\s，。；、：！？（）【】「」《》“”‘’]+/u)) {
    const at = token.search(/https?:|www\./i);
    if (at === -1) continue;
    // 兼容“见https://…”和括号；不把路径、邮件或命令参数中的片段当网址。
    const prefix = token.slice(0, at);
    if (!/^\p{Script=Han}*[(\[{<"'\x60]?$/u.test(prefix)) ambiguous();
    let raw = token.slice(at).replace(/[.,;!?]+$/u, '');
    const closing = { '(': ')', '[': ']', '{': '}', '<': '>', '"': '"', "'": "'", '\x60': '\x60' }[prefix.at(-1)];
    if (closing) {
      if (!raw.endsWith(closing)) ambiguous();
      raw = raw.slice(0, -1);
    }
    const bare = /^www\./i.test(raw);
    const address = bare ? 'https://' + raw : raw;
    const parts = /^https?:\/\/([^/?#@%]+)([/?#].*)?$/i.exec(address);
    if (!parts || parts[1].endsWith(':') || /[|^{}<>"'\x60]|%(?![\da-f]{2})/i.test(address) ||
        /https?:|www\./i.test(parts[2] ?? '') || raw.split('(').length !== raw.split(')').length) ambiguous();
    const url = URL.parse(address);
    if (!url || url.username || url.password || !url.hostname || url.hostname.length > 253) ambiguous();
    if (url.href.length > 32766) fail('link_too_long', '网址编码后超过系统打开上限，请缩短后重试。');
    if (!url.hostname.startsWith('[')) {
      const labels = url.hostname.split('.');
      if ((bare && labels.length < 3) || labels.some(label => !/^[a-z0-9-]{1,63}$/i.test(label) ||
          label.startsWith('-') || label.endsWith('-'))) ambiguous();
      // URL.parse 会把 127.1、十六进制等写法悄悄展开成另一个字符串。
      if (/^[\d.]+$/.test(url.hostname) && parts[1].split(':')[0] !== url.hostname) ambiguous();
    }
    links.set(url.href, url);
    if (links.size > 8) fail('too_many_links', '选区包含超过 8 个不同网址，请分批选择。');
  }
  if (!links.size) fail('no_links', '选区里没有 HTTP、HTTPS 或 www. 网址。');
  return [...links.values()];
}

function Picker({ links }) {
  const [chosen, setChosen] = useState(() => links.map(() => false));
  const count = chosen.filter(Boolean).length;
  return h(Stack, { gap: 14 },
    h(H2, null, '选择要打开的网页'),
    h(Text, { tone: 'muted' }, '按原文顺序打开。列表隐藏查询参数和页内锚点。'),
    links.map(({ origin, pathname, search, hash }, index) =>
      h(Checkbox, {
        key: index, checked: chosen[index],
        onChange: checked => setChosen(items => items.map((value, i) => i === index ? checked : value)),
      }, (index + 1) + '. ' + origin + (pathname.length > 96 ? pathname.slice(0, 96) + '…' : pathname)
        + (search ? '?…' : '') + (hash ? '#…' : ''))),
    h(Row, null,
      h(Button, { disabled: count === 0, onClick: () => close(chosen) }, '打开所选（' + count + '）'),
      h(Button, { tone: 'muted', onClick: () => close() }, '取消')));
}

export default async function main(ctx) {
  if (!ctx.input || typeof ctx.input !== 'object' || Array.isArray(ctx.input) || Object.keys(ctx.input).length) {
    fail('invalid_input', '这个动作只接受空参数 {}。');
  }
  let selection;
  try {
    selection = await ctx.desktop.readSelectionText({ overflow: 'reject', maxUtf16Units: limit });
  } catch (error) {
    if (error?.code === 'selection_too_long') fail('selection_too_long', '选区过长，请缩短后重试。');
    fail('selection_unavailable', '无法读取原窗口的选区，请在支持选区读取的控件中重试。');
  }
  if (typeof selection?.text !== 'string' || selection.truncated !== false || selection.text.length > limit) {
    fail('invalid_selection', '未能完整读取选区，请缩短后重试。');
  }
  const links = extract(selection.text);
  let selected = links;
  if (links.length > 1) {
    let chosen;
    try {
      chosen = await render(ctx, h(Picker, { links }), { title: '打开网页' });
    } catch {
      fail('ui_unavailable', '未能确认选择，未打开任何网页。');
    }
    if (!chosen) return { status: 'cancelled', submitted: 0 };
    selected = links.filter((_, i) => chosen[i]);
  }

  let submitted = 0;
  for (const link of selected) {
    if (ctx.signal?.aborted) return { status: 'cancelled', submitted };
    try {
      const receipt = await ctx.open(link.href);
      if (receipt?.submitted !== true) throw new Error();
    } catch (error) {
      const known = error?.effectState === 'not_started';
      const reason = known ? '下一项未提交。' : '下一项结果未知，请先核对浏览器。';
      fail('open_failed', '已确认提交 ' + submitted + ' / ' + selected.length + ' 个网页。' + reason,
        known ? (submitted ? 'partial' : 'not_started') : 'unknown');
    }
    submitted++;
  }
  return { status: 'completed', submitted };
}
