/** reflex/ui 与 reflex/ui/jsx-runtime 共用的动作界面声明。 */
declare const element: unique symbol;
declare const completion: unique symbol;
export interface UIElement {readonly [element]: true}
export type Child = UIElement | string | number | boolean | null | undefined | readonly Child[];
export type Key = string | number;
export type Component<Props> = (props: Props) => Child;
export type Tone = 'default' | 'muted' | 'accent' | 'success' | 'warning' | 'danger';

export namespace JSX {
  type Element = UIElement;
  type ElementType = Component<any>;
  interface ElementChildrenAttribute {children: {}}
  interface IntrinsicAttributes {key?: Key}
  interface IntrinsicElements {}
}
export function jsx<P>(type: Component<P>, props: P, key?: Key): UIElement;
export const jsxs: typeof jsx;
export function createElement<P>(type: Component<P>, props?: (P & {key?: Key}) | null, ...children: Child[]): UIElement;
export namespace createElement {
  namespace JSX {
    type Element = UIElement;
    type ElementType = Component<any>;
    interface ElementChildrenAttribute {children: {}}
    interface IntrinsicAttributes {key?: Key}
    interface IntrinsicElements {}
  }
}
export function Fragment(props: {children?: Child}): Child;

interface Content {children?: Child; tone?: Tone}
/** 子元素间距 0–48 像素。 */
interface Layout {children?: Child; gap?: number}
interface Interactive extends Content {disabled?: boolean}
type Change = (checked: boolean) => unknown;
type CheckboxProps = Interactive & {checked?: boolean}
  & ({children?: Child; label?: never} | {label: string; children?: never})
  & ({onChange?: Change; onCheckedChange?: never} | {onChange?: never; onCheckedChange: Change});
export function Stack(props: Layout): UIElement;
export function Row(props: Layout): UIElement;
export function Card(props: Layout): UIElement;
export function CardHeader(props: Layout): UIElement;
export function CardBody(props: Layout): UIElement;
export function H1(props: Content): UIElement;
export function H2(props: Content): UIElement;
export function H3(props: Content): UIElement;
export function Text(props: Content): UIElement;
export function Code(props: Content): UIElement;
export function Pill(props: Content): UIElement;
export function Divider(props: {children?: never}): UIElement;
/** 用户点击时通过 ctx.open 打开 HTTP(S) 网址。 */
export function Link(props: Interactive & {href: string}): UIElement;
/** 传 checked 时由调用方更新，省略时由组件记住勾选状态。 */
export function Checkbox(props: CheckboxProps): UIElement;
export function Button(props: Interactive & ({onClick: () => unknown} | {disabled: true})): UIElement;

/** 仅在同步函数组件顶层调用。事件回调完成时，统一以最新状态重绘。 */
export function useState<T>(initial: T | (() => T)): [T, (next: T | ((previous: T) => T)) => void];
/** 在事件回调中 return close(value)，关闭窗口并将 value 交还 render 调用者。 */
export function close<T = null>(value?: T): {readonly [completion]: true; readonly value: T};
/** 需要 Reflex 动作宿主的界面连接。关闭窗口或按 Esc 返回 null。 */
export function render<T = unknown>(
  ctx: {ui: object; open(target: string): unknown}, tree: Child, options?: {title?: string}
): Promise<T | null>;
