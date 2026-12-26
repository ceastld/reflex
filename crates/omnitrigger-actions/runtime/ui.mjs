// reflex/ui：组件、状态与事件回调留在动作进程中。窗口只接收当前帧的控件和事件编号。
const element = Symbol('element');
const completion = Symbol('completion');
const controls = new Map();
const active = new WeakSet();

function invalid(message) {
  throw Object.assign(new TypeError(message), {code: 'invalid_input'});
}

export function jsx(type, config, key) {
  const {key: embedded, ...props} = config ?? {};
  key = embedded ?? key;
  if (key != null && typeof key !== 'string' && typeof key !== 'number') invalid('key 必须是字符串或数字。');
  return {[element]: true, type, key: key == null ? null : String(key), props};
}
export const jsxs = jsx;
export function createElement(type, props, ...children) {
  const node = jsx(type, props);
  if (children.length) node.props.children = children.length === 1 ? children[0] : children;
  return node;
}
export function Fragment({children}) { return children; }
export function close(value = null) { return {[completion]: true, value}; }

function control(kind) {
  const Component = props => jsx(Component, props);
  controls.set(Component, kind);
  return Component;
}
export const Stack = control('Stack'), Row = control('Row'), Divider = control('Divider');
export const H1 = control('H1'), H2 = control('H2'), H3 = control('H3'), Text = control('Text');
export const Card = control('Card'), CardHeader = control('CardHeader'), CardBody = control('CardBody');
export const Pill = control('Pill'), Code = control('Code'), Link = control('Link');
export const Checkbox = control('Checkbox'), Button = control('Button');

// 只在同步执行组件函数期间绑定。不同 render 的等待与事件处理不共享状态。
let current;
export function useState(initial) {
  if (!current) invalid('useState 只能在函数组件渲染时调用。');
  const index = current.index++;
  const slot = current.slots[index] ??= {
    value: typeof initial === 'function' ? initial() : initial,
    set(next) {
      if (current) invalid('请在事件回调中更新状态。');
      slot.value = typeof next === 'function' ? next(slot.value) : next;
    },
  };
  return [slot.value, slot.set];
}

function invoke(type, props, instance, previous) {
  const outer = current;
  instance.slots = previous?.slots ?? [];
  const count = instance.slots.length;
  current = {slots: instance.slots, index: 0};
  try {
    const result = type(props);
    if (result instanceof Promise) {
      result.catch(() => {}); // 避免不受支持的异步组件另行触发未处理的拒绝。
      invalid('函数组件必须同步返回内容，等待操作请写在事件回调里。');
    }
    if (previous && current.index !== count) invalid('同一函数组件每次必须按相同顺序调用 useState。');
    return result;
  } finally {
    current = outer;
  }
}

function linkTarget(href) {
  const url = typeof href === 'string' && href.length <= 2048 && /^https?:\/\//i.test(href)
    && !/[\s\\\x00-\x1f\x7f]/.test(href) && URL.canParse(href) && new URL(href);
  if (!url || url.username || url.password) invalid('Link 需要 HTTP 或 HTTPS 绝对网址，不能含账号密码，最多 2048 个字符。');
  return href;
}

const layout = new Set(['Stack', 'Row', 'Card', 'CardHeader', 'CardBody']);
const interactive = new Set(['Button', 'Checkbox', 'Link']);
const tones = new Set(['default', 'muted', 'accent', 'success', 'warning', 'danger']);
function controlNode(kind, props, instance, previous, handlers, session) {
  const {tone, gap, disabled, checked, href, label, onClick, onChange, onCheckedChange, ...rest} = props;
  if (Object.keys(rest).some(key => key !== 'children')
      || (gap !== undefined && (!layout.has(kind) || !Number.isInteger(gap) || gap < 0 || gap > 48))
      || (tone !== undefined && (layout.has(kind) || kind === 'Divider' || !tones.has(tone)))
      || (kind === 'Divider' && rest.children != null)
      || (disabled !== undefined && (!interactive.has(kind) || typeof disabled !== 'boolean'))
      || (checked !== undefined && (kind !== 'Checkbox' || typeof checked !== 'boolean'))
      || (label !== undefined && (kind !== 'Checkbox' || typeof label !== 'string' || rest.children != null))
      || (href !== undefined && kind !== 'Link')
      || (onClick !== undefined && (kind !== 'Button' || typeof onClick !== 'function'))
      || (onChange !== undefined && (kind !== 'Checkbox' || typeof onChange !== 'function'))
      || (onCheckedChange !== undefined && (kind !== 'Checkbox' || typeof onCheckedChange !== 'function' || onChange))) {
    invalid(kind + ' 的属性无效或不受支持。');
  }
  const node = {kind};
  if (tone !== undefined) node.tone = tone;
  if (gap !== undefined) node.gap = gap;
  if (!interactive.has(kind)) return node;

  let handler = onClick;
  if (kind === 'Link') {
    node.href = linkTarget(href);
    handler = () => session.ctx.open(href);
  } else if (kind === 'Checkbox') {
    const change = onChange ?? onCheckedChange;
    instance.checked = node.checked = checked ?? previous?.checked ?? false;
    if (change || checked === undefined) {
      handler = () => {
        instance.checked = !node.checked;
        return change?.(instance.checked);
      };
    }
  } else if (!disabled && !handler) {
    invalid('Button 需要 onClick 回调。');
  }
  // 焦点随实例移动。已卸载的控件即使重新插入同一位置，也不能接收旧控件的事件。
  instance.id = previous?.id;
  if (disabled || !handler) node.disabled = true;
  else {
    node.id = instance.id ??= session.nextId++;
    handlers.set(node.id, handler);
  }
  return node;
}

function frame(session, elementTree) {
  const handlers = new Map();
  let visits = 0;
  // 按父实例、同级 key（缺省用位置）和组件类型复用状态。每帧只保留仍挂载的实例。
  function expand(children, old, output, depth) {
    const instances = new Map();
    const list = Array.isArray(children) ? children : [children];
    for (let index = 0; index < list.length; index++) {
      if (++visits > 4096 || depth > 64) invalid('组件展开超出限制，请检查递归或过长列表。');
      const child = list[index];
      if (child == null || typeof child === 'boolean') continue;
      if (typeof child === 'string' || typeof child === 'number') {
        const last = output.at(-1);
        if (last?.kind === 'Literal') last.text += String(child);
        else output.push({kind: 'Literal', text: String(child)});
        continue;
      }
      const item = Array.isArray(child) ? jsx(Fragment, {children: child}) : child;
      if (!item[element] || typeof item.type !== 'function') invalid('只支持 reflex/ui 组件和同步函数组件。');
      const {type, props} = item;
      const key = item.key ?? index;
      if (instances.has(key)) invalid('同级组件的 key 不可重复。');
      const candidate = old?.get(key);
      const prior = candidate?.type === type ? candidate : undefined;
      const instance = {type};
      instances.set(key, instance);
      const kind = controls.get(type);
      if (!kind) {
        const result = invoke(type, props, instance, prior);
        instance.children = expand(result, prior?.children, output, depth + 1);
      } else {
        const node = controlNode(kind, props, instance, prior, handlers, session);
        const content = [];
        instance.children = expand(props.children ?? props.label ?? props.href, prior?.children, content, depth + 1);
        if (content.length) node.children = content;
        output.push(node);
      }
    }
    return instances;
  }
  const children = [];
  session.previous = expand(elementTree, session.previous, children, 1);
  const root = children.length === 1 ? children[0] : {kind: 'Stack', children};
  return {root, handlers};
}

export async function render(ctx, tree, {title = 'Reflex'} = {}) {
  const {ui} = ctx;
  if (typeof ui?.renderFrame !== 'function') invalid('render 需要 Reflex 动作上下文。');
  if (active.has(ui)) throw Object.assign(new Error('当前动作已有交互窗口。'), {code: 'ui_busy'});
  active.add(ui);
  const session = {ctx, nextId: 1};
  let opened = false;
  try {
    for (;;) {
      const {root, handlers} = frame(session, tree);
      const event = await ui.renderFrame({title, root});
      if (event?.status === 'cancelled') return null;
      opened = true;
      const handler = handlers.get(event?.id);
      if (event?.status !== 'event' || !handler) {
        throw Object.assign(new Error('窗口返回了无效事件。'), {code: 'invalid_response'});
      }
      const result = await handler();
      if (result?.[completion]) {
        opened = false;
        const receipt = await ui.renderFrame({close: true});
        if (receipt?.status === 'cancelled') return null;
        if (receipt?.status !== 'closed') {
          throw Object.assign(new Error('窗口未确认关闭。'), {code: 'invalid_response'});
        }
        return result.value;
      }
    }
  } catch (error) {
    if (opened) {
      try { await ui.renderFrame({close: true}); } catch { /* 保留最初的错误。 */ }
    }
    throw error;
  } finally {
    active.delete(ui);
  }
}
