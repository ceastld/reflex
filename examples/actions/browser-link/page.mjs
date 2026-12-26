// 只读取当前 Chrome 窗口的活动标签。动作结果不包含标题或网址。
function fail(code, message, effectState = 'not_started') {
  throw Object.assign(new Error(message), { code, effectState });
}

function identity(value) {
  return typeof value === 'string' && value.length > 0 && value.length <= 128 &&
    value.trim() === value && !/[\u0000-\u001f\u007f]/.test(value);
}

function validId(id) {
  return Number.isSafeInteger(id) && id >= 0 && id <= 2147483647;
}

async function checkTarget(desktop, previous) {
  let target;
  try {
    target = await desktop.target();
  } catch {
    fail('target_unavailable', '无法核对原前台窗口，请从 Chrome 网页触发。');
  }
  if (target?.isForeground !== true || target.windowRole !== 'application' ||
      !/^chrome\.exe$/i.test(target.processName) || !Number.isInteger(target.processId) ||
      target.processId <= 0 || typeof target.title !== 'string' ||
      (previous && (previous.processId !== target.processId || previous.title !== target.title))) {
    fail('target_changed', '请从 Chrome 网页触发，并保持原窗口在前台。');
  }
  return { processId: target.processId, title: target.title };
}

// 外部异常可能带有网址、窗口标题或请求参数，不转发异常正文和附加字段。
async function queryBrowser(read) {
  try {
    return await read();
  } catch {
    fail('browser_unavailable', '无法核对浏览器会话，请检查连接器和标签页权限。');
  }
}

async function focusedWindow(browser, profile) {
  const profiles = await queryBrowser(() => browser.profiles());
  if (!Array.isArray(profiles) || profiles.some(p => !identity(p?.browser_instance_id)) ||
      new Set(profiles.map(p => p.browser_instance_id)).size !== profiles.length) {
    fail('invalid_response', '无法确认浏览器配置身份。');
  }
  const candidates = profiles.filter(p => profile === undefined || p.browser_instance_id === profile);
  if (!candidates.length) fail('profile_unavailable', '请连接所需 Chrome 配置的浏览器扩展。');

  let selected;
  for (const { browser_instance_id, session_id } of candidates) {
    if (!identity(session_id)) fail('invalid_response', '浏览器连接缺少会话身份。');
    const options = Object.freeze({ profile: browser_instance_id, expectedSessionId: session_id });
    const call = (method, arg) => queryBrowser(() => browser.call(method, [arg], options));
    // 不使用 populate，避免从其他窗口取得标签页内容。
    const windows = await call('windows.getAll', { windowTypes: ['normal'] });
    if (!Array.isArray(windows) || windows.some(w => !validId(w?.id) || typeof w.focused !== 'boolean') ||
        new Set(windows.map(w => w.id)).size !== windows.length) {
      fail('invalid_response', '浏览器返回的窗口列表无效。');
    }
    for (const win of windows) {
      if (!win.focused) continue;
      if (selected) fail('ambiguous_window', '无法唯一确定前台浏览器窗口。');
      checkWindow(win, win.id);
      selected = { windowId: win.id, call };
    }
  }
  if (!selected) fail('no_focused_window', '请在 Chrome 的普通窗口中触发。');
  return selected;
}

function checkWindow(win, windowId) {
  if (win?.id !== windowId || win.focused !== true || win.type !== 'normal' ||
      win.incognito !== false || win.state === 'minimized') {
    fail('target_changed', '仅支持仍在前台的非无痕普通窗口。');
  }
}

function checkTab(tab, windowId) {
  if (!validId(tab?.id) || tab.windowId !== windowId || tab.active !== true ||
      tab.incognito !== false || tab.pendingUrl || (tab.status !== undefined && tab.status !== 'complete')) {
    fail('target_changed', '请等待网页加载完成，并保持原标签页处于活动状态。');
  }
  if (!tab.url) fail('permission_required', '无法读取当前网址，请检查浏览器扩展的标签页权限。');
  return { id: tab.id, url: tab.url, title: tab.title };
}

function formatPage({ url, title }, format) {
  // Chrome 提供已序列化的网址，保留查询参数和锚点，拒绝带凭据的地址。
  if (typeof url !== 'string' || !/^https?:\/\/[^/?#@]+(?:[/?#]|$)/i.test(url) ||
      /[\s\u0000-\u001f\u007f\\<>"]/.test(url) || !URL.canParse(url)) {
    fail('unsupported_url', '只能复制不带用户名和密码的 HTTP 或 HTTPS 网页地址。');
  }
  if (format === 'url') return url;
  if (typeof title !== 'string' || !title.trim()) fail('missing_title', '当前网页没有可用标题。');
  const line = title.trim().replace(/\s+/g, ' ');
  if (format === 'title-url') return line + '\r\n' + url;
  // 转义方括号、格式符与实体，避免网页标题改变链接结构。
  const label = line.replace(/[\\[\]\x60*_~|<>&]/g, '\\$&');
  const destination = url.replace(/[()]/g, '\\$&').replace(/&(?=#\d+;|#x[\da-f]+;|[a-z]\w*;)/gi, '&amp;');
  return '[' + label + '](' + destination + ')';
}

export async function copyPage(ctx, format) {
  const { input } = ctx;
  if (!input || typeof input !== 'object' || Array.isArray(input) ||
      Object.keys(input).some(k => k !== 'profile') ||
      (input.profile !== undefined && !identity(input.profile))) {
    fail('invalid_input', '参数应为 {} 或仅包含 profile 的对象。');
  }
  const { profile } = input;
  const original = await checkTarget(ctx.desktop);
  const { windowId, call } = await focusedWindow(ctx.browser, profile);
  const tabs = await call('tabs.query', { windowId, active: true });
  if (!Array.isArray(tabs) || tabs.length !== 1) fail('ambiguous_tab', '无法确认唯一活动标签页。');
  const page = checkTab(tabs[0], windowId);
  const text = formatPage(page, format);
  if (text.length > 65536 || /[\u0000\ud800-\udfff]/u.test(text)) {
    fail('invalid_text', '网页信息过长或含有无效字符。');
  }

  // 只复核原标签，不重新选择目标。所有浏览器调用都固定到首次取得的会话。
  const confirmed = checkTab(await call('tabs.get', page.id), windowId);
  if (page.id !== confirmed.id || page.url !== confirmed.url || page.title !== confirmed.title) {
    fail('target_changed', '网页标题或网址已变化，请重新触发。');
  }
  checkWindow(await call('windows.get', windowId), windowId);
  await checkTarget(ctx.desktop, original);
  if (ctx.signal?.aborted) fail('cancelled', '动作已取消。');
  try {
    const receipt = await ctx.clipboard.writeText(text);
    if (receipt?.written === true) return { status: 'completed', format };
  } catch {
    // 写入可能已生效，避免重试或回显剪贴板正文。
  }
  fail('write_unconfirmed', '未收到剪贴板写入确认。', 'unknown');
}
